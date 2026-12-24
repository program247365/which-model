//! The labs' own pages that have no feed: two news pages and three changelogs.

use super::posts::{shorten, strip_controls, web_url};
use super::*;
use anyhow::{bail, Context, Result};
use jiff::tz::TimeZone;
use regex::Regex;
use scraper::{ElementRef, Html, Selector};
use std::sync::LazyLock;

const ANTHROPIC: &str = "https://www.anthropic.com";
const XAI: &str = "https://spacexsi.com";

pub fn parse_anthropic_news(bodies: &[Vec<u8>]) -> Result<Payload> {
    news_page(bodies, ANTHROPIC)
}

pub fn parse_xai_news(bodies: &[Vec<u8>]) -> Result<Payload> {
    news_page(bodies, XAI)
}

fn css(selector: &str) -> Selector {
    Selector::parse(selector).expect("valid selector")
}

fn text_of(e: ElementRef) -> String {
    strip_controls(&e.text().collect::<Vec<_>>().join(" "))
}

/// Both pages mark each post up as a card holding one heading, one date and a
/// link. The class names are generated, so this goes by structure: from each
/// heading, climb to the smallest box that also holds a date and a link.
fn news_page(bodies: &[Vec<u8>], base: &str) -> Result<Payload> {
    let text = String::from_utf8_lossy(bodies.first().context("no response")?);
    let page = Html::parse_document(&text);
    let (heading, time, link, para) = (css("h2, h3"), css("time"), css("a[href]"), css("p"));
    let mut posts: Vec<Post> = Vec::new();
    let mut add = |title: String, href: &str, at: Timestamp, summary: Option<String>| {
        let url = if href.starts_with('/') {
            format!("{base}{href}")
        } else {
            href.to_string()
        };
        let Some(url) = web_url(&url) else { return };
        if !title.is_empty() && !posts.iter().any(|p| p.url == url) {
            posts.push(post(title, url, at, summary));
        }
    };

    for h in page.select(&heading) {
        let title = text_of(h);
        let boxes = || h.ancestors().filter_map(ElementRef::wrap);
        let card = boxes()
            .take_while(|b| b.select(&heading).all(|other| text_of(other) == title))
            .find(|b| b.select(&time).next().is_some() && b.select(&link).next().is_some());
        let Some(card) = card else { continue };
        let own_link = boxes().find(|b| b.value().name() == "a");
        let Some(href) = own_link
            .or_else(|| card.select(&link).next())
            .and_then(|a| a.attr("href"))
        else {
            continue;
        };
        let Some(at) = card.select(&time).find_map(time_of) else {
            continue;
        };
        let summary = own_link
            .and_then(|a| a.select(&para).next())
            .map(|p| shorten(&text_of(p)));
        add(title, href, at, summary);
    }

    // A timeline entry is a link around a name and a date, with no heading.
    for a in page.select(&link) {
        let Some(date) = a.select(&time).next() else {
            continue;
        };
        let Some(at) = time_of(date) else { continue };
        let title = text_of(a).replace(&text_of(date), "").trim().to_string();
        add(title, a.attr("href").unwrap_or_default(), at, None);
    }

    if posts.is_empty() {
        bail!("no posts on the page");
    }
    Ok(Payload::Posts(posts))
}

fn post(title: String, url: String, at: Timestamp, summary: Option<String>) -> Post {
    Post {
        title,
        url,
        at,
        summary,
        mentions: Vec::new(),
        points: None,
        comments: None,
        discussion: None,
    }
}

fn midnight(date: Date) -> Option<Timestamp> {
    Some(date.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp())
}

fn time_of(e: ElementRef) -> Option<Timestamp> {
    let attr = e.attr("datetime").and_then(|d| d.get(..10)?.parse().ok());
    midnight(attr.or_else(|| Date::strptime("%b %d, %Y", text_of(e)).ok())?)
}

static DAY: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^#{2,3} ([A-Z][a-z]+ \d{1,2}, \d{4})").unwrap());
static BOLD_ENTRY: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\*\s+\*\*(.+?)\*\*").unwrap());
static MD_LINK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[([^\]]*)\]\([^)]*\)").unwrap());

fn plain_markdown(md: &str) -> String {
    strip_controls(&MD_LINK.replace_all(md, "$1").replace(['*', '`', '\\'], ""))
}

/// Dated headings with a bullet per change. `title` picks an entry's title
/// from its line, or skips the line.
fn changelog(
    bodies: &[Vec<u8>],
    url: impl Fn(Date) -> String,
    title: impl Fn(&str) -> Option<String>,
) -> Result<Payload> {
    let text = String::from_utf8_lossy(bodies.first().context("no response")?);
    let mut day = None;
    let mut posts = Vec::new();
    for line in text.lines() {
        if let Some(c) = DAY.captures(line) {
            day = Date::strptime("%B %d, %Y", &c[1]).ok();
        } else if let (Some(day), Some(title)) = (day, title(line)) {
            posts.extend(midnight(day).map(|at| post(title, url(day), at, None)));
        }
    }
    if posts.is_empty() {
        bail!("no dated entries");
    }
    Ok(Payload::Posts(posts))
}

pub fn parse_gemini_notes(bodies: &[Vec<u8>]) -> Result<Payload> {
    changelog(
        bodies,
        |day| {
            let anchor = day.strftime("%m-%d-%Y");
            format!("https://ai.google.dev/gemini-api/docs/changelog#{anchor}")
        },
        |line| Some(plain_markdown(&BOLD_ENTRY.captures(line)?[1])),
    )
}

pub fn parse_anthropic_notes(bodies: &[Vec<u8>]) -> Result<Payload> {
    changelog(
        bodies,
        |day| {
            let anchor = day.strftime("%B-%-d-%Y").to_string().to_lowercase();
            format!("https://platform.claude.com/docs/en/release-notes/overview#{anchor}")
        },
        |line| {
            let entry = plain_markdown(line.strip_prefix("* ")?);
            let end = entry.find(". ").map_or(entry.len(), |i| i + 1);
            Some(shorten(&entry[..end]))
        },
    )
}

pub fn parse_xai_notes(bodies: &[Vec<u8>]) -> Result<Payload> {
    let text = String::from_utf8_lossy(bodies.first().context("no response")?);
    xai_notes(
        &text,
        Timestamp::now().to_zoned_datetime(TimeZone::UTC).date(),
    )
}

/// xAI's headings are months without a year, newest first. The first is the
/// latest such month that has begun; a later month below it is a year older.
fn xai_notes(text: &str, today: Date) -> Result<Payload> {
    let mut month: Option<Date> = None;
    let mut posts = Vec::new();
    for line in text.lines() {
        if let Some(name) = line.strip_prefix("## ") {
            let latest = month.unwrap_or(today);
            let named =
                |year: i16| Date::strptime("%B %d %Y", format!("{} 1 {year}", name.trim())).ok();
            month = named(latest.year())
                .filter(|d| *d <= latest)
                .or_else(|| named(latest.year() - 1))
                .or(month);
        } else if let (Some(title), Some(at)) =
            (line.strip_prefix("### "), month.and_then(midnight))
        {
            let url = "https://docs.x.ai/developers/release-notes".to_string();
            posts.push(post(plain_markdown(title), url, at, None));
        }
    }
    if posts.is_empty() {
        bail!("no dated entries");
    }
    Ok(Payload::Posts(posts))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn posts(p: Result<Payload>) -> Vec<Post> {
        match p.unwrap() {
            Payload::Posts(p) => p,
            other => panic!("{other:?}"),
        }
    }

    fn day(p: &Post) -> String {
        p.at.to_string()[..10].to_string()
    }

    #[test]
    fn anthropic_news_cards_and_rows() {
        let html = r#"<main><article><header><p><a href="/news/announcements">Announcements</a></p><time>Dec 21, 2026</time></header>
<figure><a href="/claude-opus-5-6-and-sonnet-5-6"><img alt="x"></a></figure>
<a href="/claude-opus-5-6-and-sonnet-5-6"><h2>Introducing Claude Opus 5.6 and Claude Sonnet 5.6</h2><p>More intelligent models.</p></a></article>
<ul><li><div><a href="/news/speed-limit"><h3>Piloting a speed limit</h3></a></div><div><a href="/news/policy">Policy</a></div><div><time>Dec 20, 2026</time></div>
<div><a href="/news/speed-limit"><h3>Piloting a speed limit</h3></a></div></li>
<li><div><a href="/news/other"><h3>Other news</h3></a></div><div><time>Nov 2, 2026</time></div></li></ul>
<h2>Undated heading</h2></main>"#;
        let p = posts(parse_anthropic_news(&[html.as_bytes().to_vec()]));
        let got: Vec<_> = p
            .iter()
            .map(|p| (p.title.as_str(), p.url.as_str(), day(p)))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "Introducing Claude Opus 5.6 and Claude Sonnet 5.6",
                    "https://www.anthropic.com/claude-opus-5-6-and-sonnet-5-6",
                    "2026-12-21".to_string()
                ),
                (
                    "Piloting a speed limit",
                    "https://www.anthropic.com/news/speed-limit",
                    "2026-12-20".to_string()
                ),
                (
                    "Other news",
                    "https://www.anthropic.com/news/other",
                    "2026-11-02".to_string()
                ),
            ]
        );
        assert_eq!(p[0].summary.as_deref(), Some("More intelligent models."));
    }

    #[test]
    fn xai_news_heading_beside_its_link() {
        let html = r#"<div><p>News</p><h1>Latest</h1><article><div><p><span>Product</span><time dateTime="2026-09-21">Sep 21, 2026</time></p>
<h2>Introducing Grok 4.7</h2><div><a href="/news/grok-4-7"><span>Read post</span></a></div></div></article>
<ol><li><a href="/news/grok-4-6"><span>Grok 4.6</span><time dateTime="2026-08-12">Aug 2026</time></a></li></ol></div>"#;
        let p = posts(parse_xai_news(&[html.as_bytes().to_vec()]));
        assert_eq!(p[0].title, "Introducing Grok 4.7");
        assert_eq!(p[0].url, "https://spacexsi.com/news/grok-4-7");
        assert_eq!(day(&p[0]), "2026-09-21");
        assert_eq!(
            (p[1].title.as_str(), day(&p[1])),
            ("Grok 4.6", "2026-08-12".to_string())
        );
    }

    #[test]
    fn gemini_changelog_entries() {
        let md = "# Release notes\n\n## December 18, 2026 {#12-18-2026}\n\n*   **Gemini Helium (`gemini-helium`) generally available (GA)**: Released\n    [Gemini Helium](/docs/x).\n\n*   **Automatic (`AUTO`) video processing mode**: Added\n\n## December 16, 2026 {#12-16-2026}\n\n*   **Gemini Live 1**: Released\n";
        let p = posts(parse_gemini_notes(&[md.as_bytes().to_vec()]));
        assert_eq!(p.len(), 3);
        assert_eq!(
            p[0].title,
            "Gemini Helium (gemini-helium) generally available (GA)"
        );
        assert_eq!(
            p[0].url,
            "https://ai.google.dev/gemini-api/docs/changelog#12-18-2026"
        );
        assert_eq!(
            (day(&p[0]), day(&p[2])),
            ("2026-12-18".into(), "2026-12-16".into())
        );
    }

    #[test]
    fn anthropic_release_notes_entries() {
        let md = "### December 21, 2026\n\n* We’ve launched **[Claude Opus 5.6](https://x/y)** (`claude-opus-5-6`), built for coding. It costs $4.\n* Second thing\n\n### December 17, 2026\n* Older thing\n";
        let p = posts(parse_anthropic_notes(&[md.as_bytes().to_vec()]));
        assert_eq!(
            p[0].title,
            "We’ve launched Claude Opus 5.6 (claude-opus-5-6), built for coding."
        );
        assert_eq!((p.len(), day(&p[2])), (3, "2026-12-17".into()));
        assert_eq!(
            p[0].url,
            "https://platform.claude.com/docs/en/release-notes/overview#december-21-2026"
        );
    }

    #[test]
    fn xai_release_notes_infer_the_year() {
        let md = "# Release notes\n\n## January\n\n### New year\n\ntext\n\n## December\n\n### Ramp limits\n\nEnds January 5, 2027.\n\n## September\n\n### Grok 4.7\n\ntext\n";
        let p = posts(xai_notes(md, jiff::civil::date(2027, 1, 10)));
        let got: Vec<_> = p.iter().map(|p| (p.title.as_str(), day(p))).collect();
        assert_eq!(
            got,
            [
                ("New year", "2027-01-01".to_string()),
                ("Ramp limits", "2026-12-01".to_string()),
                ("Grok 4.7", "2026-09-01".to_string())
            ]
        );
    }

    #[test]
    fn pages_without_posts_are_errors() {
        let junk = [b"<html><body>Attention Required!</body></html>".to_vec()];
        assert!(parse_anthropic_news(&junk).is_err());
        assert!(parse_xai_news(&junk).is_err());
        assert!(parse_gemini_notes(&junk).is_err());
        assert!(parse_anthropic_notes(&junk).is_err());
        assert!(parse_xai_notes(&junk).is_err());
    }
}
