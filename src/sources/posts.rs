//! RSS and Atom feeds, and the text cleaning every post goes through.

use super::*;
use anyhow::{bail, Context, Result};
use regex::Regex;
use scraper::Html;
use std::collections::BTreeSet;
use std::sync::LazyLock;

pub fn parse_feed(bodies: &[Vec<u8>]) -> Result<Payload> {
    let body = bodies.first().context("no response")?;
    let feed = feed_rs::parser::parse(body.as_slice())?;
    let posts: Vec<Post> = feed
        .entries
        .into_iter()
        .filter_map(|e| {
            let at = e.published.or(e.updated)?;
            let link = e
                .links
                .iter()
                .find(|l| l.rel.as_deref().is_none_or(|r| r == "alternate"))?;
            let summary = e.summary.map(|s| s.content);
            let body = e.content.and_then(|c| c.body);
            Some(Post {
                title: clean(&e.title?.content),
                url: web_url(&link.href)?,
                at: at.into(),
                mentions: mentions(body.as_deref().or(summary.as_deref()).unwrap_or("")),
                summary: summary.map(|s| shorten(&clean(&s))),
                points: None,
                comments: None,
                discussion: None,
            })
        })
        .collect();
    if posts.is_empty() {
        bail!("no dated posts in the feed");
    }
    Ok(Payload::Posts(posts))
}

/// Only web links are ever kept, so nothing else can be opened later.
pub fn web_url(url: &str) -> Option<String> {
    let url = url.trim();
    let web = url.starts_with("https://") || url.starts_with("http://");
    (web && !url.contains(|c: char| c.is_whitespace() || c.is_control())).then(|| url.to_string())
}

pub fn shorten(text: &str) -> String {
    match text.char_indices().nth(300) {
        Some((at, _)) => format!("{}…", text[..at].trim_end()),
        None => text.to_string(),
    }
}

static BLOCK_END: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)</(p|div|li|h\d|tr|td|blockquote)>|<br").unwrap());
static TAG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

const FAMILIES: &str =
    "GPT|Opus|Sonnet|Haiku|Fable|Mythos|Gemini|Grok|Mistral|DeepSeek|Qwen|Kimi|GLM|MiniMax|Muse";
static MENTION: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r"\b(?:{FAMILIES})[-‑ ]?(?:[A-Z]\w*[-‑ ])?[A-Za-z]?\d[\w.‑-]*(?: [A-Z0-9][\w.‑-]*){{0,2}}|\b(?:GPT|Gemini|Muse)[-‑ ][A-Z][a-z]+"
    ))
    .unwrap()
});

/// Plain text from a fetched title or summary: no markup, no entities, and
/// nothing a terminal would act on.
pub fn clean(text: &str) -> String {
    let spaced = BLOCK_END.replace_all(text, " $0");
    let text: String = Html::parse_fragment(&spaced)
        .root_element()
        .text()
        .collect();
    strip_controls(&text)
}

/// Removes control, zero-width and direction-changing characters, and joins
/// runs of whitespace.
pub fn strip_controls(text: &str) -> String {
    let kept: String = text
        .chars()
        .filter(|c| c.is_whitespace() || !is_unprintable(*c))
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_unprintable(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
}

/// The parts of a body that might name a model.
pub fn mentions(body: &str) -> Vec<String> {
    let text = TAG.replace_all(body, " ");
    let text = strip_controls(&text);
    let found: BTreeSet<String> = MENTION
        .find_iter(&text)
        .map(|m| m.as_str().to_string())
        .collect();
    found.into_iter().take(60).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0" xmlns:content="http://purl.org/rss/1.0/modules/content/"><channel><title>T</title>
<item><title><![CDATA[ OpenAI tests &quot;Black Falcon&quot; ]]></title><link>https://example.com/a/</link>
<description>&lt;p&gt;Short &amp;amp; sweet&lt;/p&gt;</description><content:encoded><![CDATA[<p>We compared GPT-6.3 Astra with <b>Claude Opus 5.6</b>.</p>]]></content:encoded>
<pubDate>Mon, 21 Dec 2026 10:54:55 -0600</pubDate></item>
<item><title>No date</title><link>https://example.com/b/</link></item>
<item><title>Bad link</title><link>javascript:alert(1)</link><pubDate>Mon, 21 Dec 2026 10:54:55 -0600</pubDate></item>
</channel></rss>"#;

    const ATOM: &str = r#"<?xml version="1.0"?><feed xmlns="http://www.w3.org/2005/Atom"><title>T</title><id>x</id><updated>2026-12-23T10:29:47+00:00</updated>
<entry><title>Quoting someone</title><link href="https://example.com/c" rel="alternate"/><published>2026-12-23T10:29:47+00:00</published><updated>2026-12-23T11:00:00+00:00</updated><id>c</id><summary type="html">&lt;p&gt;Grok 4.7 is fast&lt;/p&gt;</summary></entry></feed>"#;

    fn posts(xml: &str) -> Vec<Post> {
        match parse_feed(&[xml.as_bytes().to_vec()]).unwrap() {
            Payload::Posts(p) => p,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn reads_rss() {
        let p = posts(RSS);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].title, "OpenAI tests \"Black Falcon\"");
        assert_eq!(p[0].url, "https://example.com/a/");
        assert_eq!(p[0].at.to_string(), "2026-12-21T16:54:55Z");
        assert_eq!(p[0].summary.as_deref(), Some("Short & sweet"));
        let found = p[0].mentions.join("|");
        assert!(found.contains("GPT-6.3 Astra") && found.contains("Opus 5.6"));
    }

    #[test]
    fn reads_atom_by_publish_date() {
        let p = posts(ATOM);
        assert_eq!(p[0].at.to_string(), "2026-12-23T10:29:47Z");
        assert!(p[0].mentions[0].starts_with("Grok 4.7"));
    }

    #[test]
    fn terminal_escapes_are_removed() {
        assert_eq!(
            clean("\u{1b}[31mred\u{7}\u{202e} text\n two"),
            "[31mred text two"
        );
        assert_eq!(strip_controls("a\u{9b}b\u{200b}c"), "abc");
        assert_eq!(clean("Tom &amp; <b>Jerry</b>"), "Tom & Jerry");
        assert_eq!(clean("1 < 2"), "1 < 2");
    }

    #[test]
    fn an_empty_feed_is_an_error() {
        assert!(parse_feed(&[b"<html></html>".to_vec()]).is_err());
        let empty = "<rss version=\"2.0\"><channel><title>T</title></channel></rss>";
        assert!(parse_feed(&[empty.as_bytes().to_vec()]).is_err());
    }
}
