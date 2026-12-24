//! Agent Duel: blind votes between coding agents, read from its leaderboard page.

use super::*;
use anyhow::{bail, Context, Result};
use regex::Regex;
use scraper::{Html, Selector};
use std::sync::LazyLock;

static MODIFIED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""dateModified":\s*"(\d{4}-\d{2}-\d{2})"#).unwrap());

pub fn parse(bodies: &[Vec<u8>]) -> Result<Payload> {
    let text = String::from_utf8_lossy(bodies.first().context("no response")?);
    let page = Html::parse_document(&text);
    let css = |s: &str| Selector::parse(s).expect("valid selector");
    let (row, link) = (css("div.rating"), css("a.model-link"));
    let (org, elo) = (css(".org"), css(".elo"));
    let (reach, figure) = (css(".reach"), css(".figure-value"));
    let pending = css(".rating-pending");

    let mut rows = Vec::new();
    for row in page.select(&row) {
        let text = |s: &Selector| {
            row.select(s)
                .next()
                .map(|e| e.text().collect::<String>().trim().to_string())
        };
        let Some(model) = row.select(&link).next() else {
            continue;
        };
        // Listed, but without enough votes for a rating yet.
        if row.select(&pending).next().is_some() {
            continue;
        }
        let name = text(&link).unwrap_or_default();
        let value: f64 = text(&elo).context("no Elo")?.parse()?;
        let reach = text(&reach).context("no interval")?;
        let (up, down) = reach.split_once('/').context("odd interval")?;
        let mut figures = row
            .select(&figure)
            .map(|e| e.text().collect::<String>().trim().to_string());
        rows.push(ScoreRow {
            name,
            slug: model
                .attr("href")
                .and_then(|h| h.split_once("/models/"))
                .map(|(_, slug)| slug.to_string()),
            effort: None,
            score: Score {
                value,
                low: value - number(down)?,
                high: value + number(up)?,
            },
            cost: figures.next(),
            time: figures.next(),
            released: None,
            org: text(&org),
            access: None,
        });
    }
    if rows.is_empty() {
        bail!("no ratings on the page");
    }
    let data_date = MODIFIED.captures(&text).and_then(|c| c[1].parse().ok());
    Ok(Payload::Scores(ScoreSet { rows, data_date }))
}

/// "+40" or "−38", with a typographic minus.
fn number(signed: &str) -> Result<f64> {
    Ok(signed.trim_matches(|c: char| !c.is_ascii_digit()).parse()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_elo_interval_cost_and_time() {
        let page = include_bytes!("../../tests/fixtures/agentduel.html").to_vec();
        let Payload::Scores(s) = parse(&[page]).unwrap() else {
            panic!()
        };
        assert_eq!(s.data_date, Some(jiff::civil::date(2026, 12, 20)));
        assert_eq!(s.rows.len(), 2);
        let top = &s.rows[0];
        assert_eq!(top.name, "GPT-6.3 Astra");
        assert_eq!(
            top.score,
            Score {
                value: 1100.0,
                low: 1062.0,
                high: 1140.0
            }
        );
        assert_eq!(
            (top.cost.as_deref(), top.time.as_deref()),
            (Some("$2.00"), Some("4.0 min"))
        );
        assert_eq!(top.org.as_deref(), Some("OpenAI"));
        assert_eq!(s.rows[1].key(), "gemini-4-carbon");
    }

    #[test]
    fn a_rated_row_without_its_elo_is_an_error() {
        let page = include_str!("../../tests/fixtures/agentduel.html");
        let renamed = page.replace("class=\"elo\"", "class=\"score\"");
        assert!(parse(&[renamed.into_bytes()]).is_err());
    }

    #[test]
    fn a_page_without_the_table_is_an_error() {
        assert!(parse(&[b"<html><body>Moved</body></html>".to_vec()]).is_err());
    }
}
