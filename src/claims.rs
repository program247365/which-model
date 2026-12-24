//! What a lab says about its own model: the summary and benchmark table of a
//! launch post. Always shown as the lab's claims, never used in the ranking.

use crate::cache::Cache;
use crate::fetch::Http;
use crate::sources::posts::{clean, strip_controls};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Claims {
    pub summary: Option<String>,
    pub table: Option<ClaimTable>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaimTable {
    pub models: Vec<String>,
    pub rows: Vec<ClaimRow>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ClaimRow {
    pub benchmark: String,
    pub values: Vec<String>,
}

/// Read once from a launch post, then kept. `http` is `None` when offline.
pub fn read(cache: &Cache, http: Option<&dyn Http>, url: &str) -> Claims {
    const STATE: &str = "claims";
    // A changelog page describes itself, not the model.
    if url.contains("release-notes") || url.contains("changelog") {
        return Claims::default();
    }
    let known: BTreeMap<String, Claims> = cache.read_state(STATE).unwrap_or_default();
    if let Some(claims) = known.get(url) {
        return claims.clone();
    }
    let Some(Ok(page)) = http.map(|h| h.get(url, None, Duration::from_secs(5))) else {
        return Claims::default();
    };
    let claims = match page.status {
        200 => parse(&String::from_utf8_lossy(&page.body)),
        // The lab refuses automated reads of its posts. Don't ask again.
        401 | 403 | 404 => Claims::default(),
        _ => return Claims::default(),
    };
    // Failing to save only means reading the post again next time.
    let _lock = cache.lock();
    let mut known: BTreeMap<String, Claims> = cache.read_state(STATE).unwrap_or_default();
    known.insert(url.to_string(), claims.clone());
    let _ = cache.write_state(STATE, &known);
    claims
}

pub fn parse(html: &str) -> Claims {
    let page = Html::parse_document(html);
    let css = |s: &str| Selector::parse(s).expect("valid selector");
    let summary = page
        .select(&css(
            r#"meta[name="description"], meta[property="og:description"]"#,
        ))
        .find_map(|m| m.attr("content"))
        .map(clean)
        .filter(|s| !s.is_empty());
    let (row, cell) = (css("tr"), css("th, td"));
    let table = page.select(&css("table")).find_map(|table| {
        let grid = table.select(&row).map(|r| {
            r.select(&cell)
                .map(|c| strip_controls(&c.text().collect::<Vec<_>>().join(" ")))
                .collect::<Vec<String>>()
        });
        benchmark_table(grid.collect())
    });
    Claims { summary, table }
}

/// A benchmark table has a model per column, and mostly numbers in it. Other
/// shapes are left out rather than guessed at.
fn benchmark_table(grid: Vec<Vec<String>>) -> Option<ClaimTable> {
    let mut rows = grid.into_iter();
    let models: Vec<String> = rows.next()?.into_iter().skip(1).collect();
    if models.is_empty() || models.iter().any(String::is_empty) {
        return None;
    }
    let has_digit = |s: &String| s.contains(|c: char| c.is_ascii_digit());
    if !models.iter().any(has_digit) {
        return None;
    }
    let rows: Vec<ClaimRow> = rows
        .filter(|r| r.len() == models.len() + 1 && r[1..].iter().any(has_digit))
        .map(|mut r| ClaimRow {
            benchmark: r.remove(0),
            values: r,
        })
        .collect();
    (!rows.is_empty()).then_some(ClaimTable { models, rows })
}

#[cfg(test)]
mod tests {
    use super::*;

    const POST: &str = r#"<html><head><meta name="description" content="More thorough models &amp; more."></head><body>
<table><tr><td>Plan</td><td>Notes</td></tr></table>
<table><thead><tr><td></td><th><span>Opus 5.6</span></th><th><span>GPT-6.3 Astra</span></th></tr></thead><tbody>
<tr><th><span>Agentic coding</span><span>FrontierCode</span></th><th colspan="2"></th></tr>
<tr><th><span>Agentic coding</span><span>FrontierCode</span></th><td><span>57.6%</span><span>Xhigh effort</span></td><td>44.1%</td></tr>
<tr><th>Legal work</th><td>2219</td><td>–</td></tr></tbody></table></body></html>"#;

    #[test]
    fn reads_the_benchmark_table() {
        let c = parse(POST);
        assert_eq!(c.summary.as_deref(), Some("More thorough models & more."));
        let t = c.table.unwrap();
        assert_eq!(t.models, ["Opus 5.6", "GPT-6.3 Astra"]);
        let rows: Vec<_> = t
            .rows
            .iter()
            .map(|r| (r.benchmark.as_str(), r.values.join("|")))
            .collect();
        assert_eq!(
            rows,
            [
                (
                    "Agentic coding FrontierCode",
                    "57.6% Xhigh effort|44.1%".to_string()
                ),
                ("Legal work", "2219|–".to_string())
            ]
        );
    }

    #[test]
    fn a_post_without_a_table_still_has_its_summary() {
        let c = parse(r#"<meta name="description" content="Fast."><p>no table</p>"#);
        assert_eq!((c.summary.as_deref(), c.table), (Some("Fast."), None));
        assert_eq!(parse("not html at all"), Claims::default());
    }
}
