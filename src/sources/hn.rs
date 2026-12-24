//! Hacker News stories, through Algolia's public search. It is also the only
//! route by which X and Reddit posts reach the app.

use super::posts::{strip_controls, web_url};
use super::*;
use anyhow::{bail, Result};
use std::collections::HashSet;

/// Any one of the words has to match. Two broad searches rather than one per
/// family: response times vary from half a second to ten, so fewer is faster.
const SEARCHES: [&str; 2] = [
    "GPT%20Opus%20Sonnet%20Haiku%20Fable%20Gemini%20Grok%20Mistral",
    "DeepSeek%20Kimi%20Qwen%20GLM%20MiniMax%20Muse",
];

/// Stories from the last 60 days with 3 or more points. The floor drops the
/// posts nobody else thought worth a vote.
pub fn urls(now: Timestamp) -> Vec<String> {
    let since = now.as_second() - 60 * 86_400;
    SEARCHES
        .iter()
        .map(|words| {
            format!(
                "https://hn.algolia.com/api/v1/search_by_date?query={words}&optionalWords={words}\
                 &tags=story&hitsPerPage=1000&typoTolerance=false\
                 &restrictSearchableAttributes=title&attributesToHighlight=\
                 &attributesToRetrieve=title,url,points,num_comments,created_at_i\
                 &numericFilters=created_at_i%3E{since},points%3E%3D3"
            )
        })
        .collect()
}

#[derive(Deserialize)]
struct Hits {
    hits: Vec<Hit>,
}

#[derive(Deserialize)]
struct Hit {
    #[serde(rename = "objectID")]
    id: String,
    title: Option<String>,
    url: Option<String>,
    points: Option<u32>,
    num_comments: Option<u32>,
    created_at_i: i64,
}

pub fn parse(bodies: &[Vec<u8>]) -> Result<Payload> {
    let mut seen = HashSet::new();
    let mut posts = Vec::new();
    for body in bodies {
        let page: Hits = serde_json::from_slice(body)?;
        for hit in page.hits {
            let (Some(title), Ok(at)) = (hit.title, Timestamp::from_second(hit.created_at_i))
            else {
                continue;
            };
            let numeric = hit.id.bytes().all(|b| b.is_ascii_digit());
            if !numeric || !seen.insert(hit.id.clone()) {
                continue;
            }
            let thread = format!("https://news.ycombinator.com/item?id={}", hit.id);
            posts.push(Post {
                title: strip_controls(&title),
                url: hit
                    .url
                    .and_then(|u| web_url(&u))
                    .unwrap_or_else(|| thread.clone()),
                at,
                summary: None,
                mentions: Vec::new(),
                points: hit.points,
                comments: hit.num_comments,
                discussion: Some(thread),
            });
        }
    }
    if posts.is_empty() {
        bail!("no stories found");
    }
    Ok(Payload::Posts(posts))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stories_are_merged_across_queries() {
        let a = r#"{"hits":[{"objectID":"1","title":"GPT-6.3 Astra is a beast","url":"https://example.com/x","points":953,"num_comments":400,"created_at_i":1797000000},
{"objectID":"2","title":"Ask HN: Opus 5.6?","url":null,"points":30,"num_comments":2,"created_at_i":1797000001}]}"#;
        let b = r#"{"hits":[{"objectID":"2","title":"Ask HN: Opus 5.6?","points":30,"num_comments":2,"created_at_i":1797000001}]}"#;
        let Payload::Posts(p) = parse(&[a.into(), b.into()]).unwrap() else {
            panic!()
        };
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].points, p[0].comments), (Some(953), Some(400)));
        assert_eq!(
            p[0].discussion.as_deref(),
            Some("https://news.ycombinator.com/item?id=1")
        );
        assert_eq!(p[1].url, "https://news.ycombinator.com/item?id=2");
        assert!(parse(&[br#"{"hits":[]}"#.to_vec()]).is_err());
    }

    #[test]
    fn queries_cover_every_tracked_family() {
        let urls = urls("2026-12-23T00:00:00Z".parse().unwrap());
        for family in ["GPT", "Opus", "Gemini", "Grok", "Mistral", "DeepSeek"] {
            assert!(urls.iter().any(|u| u.contains(family)), "{family}");
        }
        for url in &urls {
            let words = |field: &str| url.split(field).nth(1).unwrap().split('&').next();
            assert_eq!(words("?query="), words("&optionalWords="));
        }
        assert!(urls
            .iter()
            .all(|u| u.contains("points%3E%3D3") && !u.contains(' ')));
    }
}
