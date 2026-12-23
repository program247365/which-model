//! Arena's leaderboards (CC-BY), from the dataset they publish on Hugging Face.

use super::*;
use anyhow::{bail, Result};

#[derive(Deserialize)]
struct Page {
    rows: Vec<Wrapped>,
}

#[derive(Deserialize)]
struct Wrapped {
    row: Row,
}

#[derive(Deserialize)]
struct Row {
    model_name: String,
    organization: Option<String>,
    category: String,
    leaderboard_publish_date: Option<Date>,
    #[serde(alias = "index_score")]
    rating: Option<f64>,
    #[serde(alias = "index_score_ci_lower")]
    rating_lower: Option<f64>,
    #[serde(alias = "index_score_ci_upper")]
    rating_upper: Option<f64>,
}

pub fn parse_webdev(pages: &[Vec<u8>]) -> Result<Payload> {
    parse(pages, "overall")
}

pub fn parse_agent(pages: &[Vec<u8>]) -> Result<Payload> {
    parse(pages, "code")
}

fn parse(pages: &[Vec<u8>], category: &str) -> Result<Payload> {
    let mut set = ScoreSet::default();
    for page in pages {
        let page: Page = serde_json::from_slice(page)?;
        for Wrapped { row } in page.rows {
            let (Some(value), Some(low), Some(high)) =
                (row.rating, row.rating_lower, row.rating_upper)
            else {
                continue;
            };
            if row.category != category {
                continue;
            }
            let (name, effort) = crate::names::split_effort(&row.model_name);
            set.data_date = set.data_date.max(row.leaderboard_publish_date);
            set.rows.push(ScoreRow {
                name,
                slug: None,
                effort,
                score: Score { value, low, high },
                cost: None,
                time: None,
                released: None,
                org: row.organization,
                access: None,
            });
        }
    }
    if set.rows.is_empty() {
        bail!("no `{category}` rows");
    }
    Ok(Payload::Scores(set))
}

/// The pages after the first, which says how many rows there are.
pub fn more_pages(first_url: &str, first_body: &[u8]) -> Vec<String> {
    #[derive(Deserialize)]
    struct Total {
        num_rows_total: usize,
    }
    let total = serde_json::from_slice::<Total>(first_body).map_or(0, |t| t.num_rows_total);
    let base = first_url.trim_end_matches('0');
    // The cap only guards against a nonsense total.
    (100..total.min(5000))
        .step_by(100)
        .map(|offset| format!("{base}{offset}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(p: Payload) -> ScoreSet {
        match p {
            Payload::Scores(s) => s,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn webdev_uses_the_overall_category() {
        let s = rows(
            parse_webdev(&[include_bytes!("../../tests/fixtures/arena_webdev.json").to_vec()])
                .unwrap(),
        );
        assert_eq!(s.rows.len(), 6);
        let top = s.rows.iter().find(|r| r.key() == "gpt-6-3-astra").unwrap();
        assert_eq!(top.effort.as_deref(), Some("Max"));
        assert!(top.score.low < top.score.value && top.score.value < top.score.high);
        assert_eq!(s.data_date, Some(jiff::civil::date(2026, 12, 21)));
        assert!(s.rows.iter().any(|r| r.key() == "qwen-3-8-max-0902"));
    }

    #[test]
    fn agent_uses_the_code_category_and_index_score() {
        let page = include_bytes!("../../tests/fixtures/arena_agent_capability.json").to_vec();
        let s = rows(parse_agent(&[page]).unwrap());
        assert_eq!(s.rows.len(), 4);
        let fable = s.rows.iter().find(|r| r.key() == "fable-5-2").unwrap();
        assert!((fable.score.value - 1484.6).abs() < 0.1);
    }

    #[test]
    fn pages_follow_the_row_count() {
        let more = more_pages("https://x/rows?a=b&offset=0", br#"{"num_rows_total": 314}"#);
        assert_eq!(
            more,
            [
                "https://x/rows?a=b&offset=100",
                "https://x/rows?a=b&offset=200",
                "https://x/rows?a=b&offset=300"
            ]
        );
        assert!(more_pages("https://x/rows?offset=0", br#"{"num_rows_total": 100}"#).is_empty());
        assert!(more_pages("https://x/rows?offset=0", b"oops").is_empty());
    }

    #[test]
    fn no_rows_is_an_error() {
        assert!(parse_webdev(&[br#"{"rows":[]}"#.to_vec()]).is_err());
        assert!(parse_agent(&[b"<html>".to_vec()]).is_err());
    }
}
