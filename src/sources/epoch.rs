//! Epoch AI's downloads (CC-BY): CursorBench and the Epoch Capabilities Index.

use super::*;
use anyhow::{bail, Context, Result};
use std::io::Cursor;

/// CursorBench publishes no error range. This is our assumption, and it
/// matters, so everything that shows a CursorBench score says so.
pub const ASSUMED_MARGIN: f64 = 2.0;

#[derive(Deserialize)]
struct CursorRow {
    #[serde(rename = "Model version")]
    version: String,
    #[serde(rename = "Score")]
    score: Option<f64>,
    #[serde(rename = "Cost per task")]
    cost: Option<f64>,
    #[serde(rename = "Release date")]
    released: Option<Date>,
    #[serde(rename = "Organization")]
    org: Option<String>,
    #[serde(rename = "Name")]
    name: String,
}

pub fn parse_cursorbench(bodies: &[Vec<u8>]) -> Result<Payload> {
    let body = bodies.first().context("no response")?;
    let mut zip = zip::ZipArchive::new(Cursor::new(body))?;
    let file = zip.by_name("cursorbench_external.csv")?;
    let mut rows = Vec::new();
    for row in csv::Reader::from_reader(file).deserialize() {
        let row: CursorRow = row?;
        let Some(score) = row.score else { continue };
        let value = score * 100.0;
        // "gpt-6.3-astra_max" is the model and its effort level.
        let (slug, effort) = match row.version.split_once('_') {
            Some((slug, effort)) => (slug, Some(effort_name(effort))),
            None => (row.version.as_str(), None),
        };
        let name = effort
            .and_then(|e| row.name.strip_suffix(e))
            .unwrap_or(&row.name)
            .trim_end();
        rows.push(ScoreRow {
            name: name.to_string(),
            slug: Some(slug.to_string()),
            effort: effort.map(str::to_string),
            score: Score {
                value,
                low: value - ASSUMED_MARGIN,
                high: value + ASSUMED_MARGIN,
            },
            cost: row.cost.map(|c| format!("${c:.2}")),
            time: None,
            released: row.released,
            org: row.org,
            access: None,
        });
    }
    finish(rows)
}

fn effort_name(id: &str) -> &str {
    match id {
        "minimal" => "Minimal",
        "low" => "Low",
        "medium" => "Medium",
        "high" => "High",
        "xhigh" => "Extra High",
        "max" => "Max",
        other => other,
    }
}

#[derive(Deserialize)]
struct EciRow {
    #[serde(rename = "Display name")]
    name: String,
    eci: Option<f64>,
    eci_ci_low: Option<f64>,
    eci_ci_high: Option<f64>,
    date: Option<Date>,
    #[serde(rename = "Organization")]
    org: Option<String>,
    #[serde(rename = "Model accessibility")]
    access: Option<String>,
}

pub fn parse_eci(bodies: &[Vec<u8>]) -> Result<Payload> {
    let body = bodies.first().context("no response")?;
    let mut rows = Vec::new();
    for row in csv::Reader::from_reader(body.as_slice()).deserialize() {
        let row: EciRow = row?;
        let (Some(value), Some(low), Some(high)) = (row.eci, row.eci_ci_low, row.eci_ci_high)
        else {
            continue;
        };
        rows.push(ScoreRow {
            name: row.name,
            slug: None,
            effort: None,
            score: Score { value, low, high },
            cost: None,
            time: None,
            released: row.date,
            org: row.org,
            access: row.access,
        });
    }
    finish(rows)
}

/// These files carry no date of their own; the newest model in them is the
/// best evidence of how current they are.
fn finish(rows: Vec<ScoreRow>) -> Result<Payload> {
    if rows.is_empty() {
        bail!("no scores in the file");
    }
    let data_date = rows.iter().filter_map(|r| r.released).max();
    Ok(Payload::Scores(ScoreSet { rows, data_date }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn scores(p: Payload) -> ScoreSet {
        match p {
            Payload::Scores(s) => s,
            other => panic!("{other:?}"),
        }
    }

    fn zipped(csv: &str) -> Vec<Vec<u8>> {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        z.start_file(
            "cursorbench_external.csv",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        z.write_all(csv.as_bytes()).unwrap();
        vec![z.finish().unwrap().into_inner()]
    }

    #[test]
    fn cursorbench_scores_are_percent_with_an_assumed_margin() {
        let csv = include_str!("../../tests/fixtures/cursorbench.csv");
        let s = scores(parse_cursorbench(&zipped(csv)).unwrap());
        let row = s
            .rows
            .iter()
            .find(|r| r.name == "GPT-6.3 Astra" && r.effort.as_deref() == Some("Max"))
            .unwrap();
        assert_eq!(row.key(), "gpt-6-3-astra");
        assert!((row.score.value - 67.7).abs() < 1e-9);
        assert!((row.score.low - 65.7).abs() < 1e-9);
        assert!((row.score.high - 69.7).abs() < 1e-9);
        assert_eq!(row.cost.as_deref(), Some("$11.36"));
        assert_eq!(s.data_date, Some(jiff::civil::date(2026, 12, 21)));
        let ergo = s.rows.iter().find(|r| r.key() == "ergo").unwrap();
        assert_eq!((ergo.name.as_str(), &ergo.effort), ("Amazon Ergo", &None));
        let muse = s.rows.iter().find(|r| r.key() == "muse-spark-1-3").unwrap();
        assert_eq!(
            (muse.name.as_str(), muse.effort.as_deref()),
            ("Muse Spark 1.3", Some("Minimal"))
        );
    }

    #[test]
    fn eci_keeps_bounds_and_access() {
        let csv = include_bytes!("../../tests/fixtures/eci.csv").to_vec();
        let s = scores(parse_eci(&[csv]).unwrap());
        let ada = s.rows.iter().find(|r| r.name == "GPT-Ada").unwrap();
        assert_eq!(ada.access.as_deref(), Some("Limited access"));
        let opus = s.rows.iter().find(|r| r.key() == "opus-5-6").unwrap();
        assert_eq!(
            (opus.score.value, opus.score.low, opus.score.high),
            (174.7, 169.98, 180.18)
        );
        assert_eq!(s.data_date, Some(jiff::civil::date(2026, 12, 21)));
    }

    #[test]
    fn empty_input_is_an_error() {
        assert!(parse_eci(&[b"".to_vec()]).is_err());
        assert!(parse_cursorbench(&zipped("")).is_err());
        assert!(parse_cursorbench(&[b"<html>".to_vec()]).is_err());
    }
}
