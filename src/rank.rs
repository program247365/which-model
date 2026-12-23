//! The pick: models compared pair by pair, only on tests that ran both.
//!
//! A source votes for a model when the two error ranges don't overlap. The
//! order is fewest pairs lost, because a model that was tested yesterday has
//! wide ranges and so few wins, but it should not rank low for being new.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Score {
    pub value: f64,
    pub low: f64,
    pub high: f64,
}

/// Model key to score, for one source.
pub type Table = BTreeMap<String, Score>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Pair {
    /// Sources whose ranges put the first model clearly ahead.
    pub wins: usize,
    pub losses: usize,
    pub shared: usize,
    /// Which model has the higher raw score in more sources: 1, 0 or -1.
    pub lead: i32,
}

impl Pair {
    pub fn outcome(&self) -> Ordering {
        self.wins.cmp(&self.losses)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ranked {
    pub key: String,
    pub lost: usize,
    pub led: usize,
    pub coding_sources: usize,
}

#[derive(Clone, Debug, Default)]
pub struct Ranking {
    pub ranked: Vec<Ranked>,
    /// Models that tie the winner.
    pub close: Vec<String>,
}

/// `None` means no source scored both, which is neither a loss nor a tie.
pub fn compare(coding: &[&Table], eci: &Table, a: &str, b: &str) -> Option<Pair> {
    let both = |t: &&Table| Some((*t.get(a)?, *t.get(b)?));
    let mut scores: Vec<(Score, Score)> = coding.iter().filter_map(both).collect();
    if scores.len() < 2 {
        scores.extend(both(&eci));
    }
    if scores.is_empty() {
        return None;
    }
    let count = |f: fn(&(Score, Score)) -> bool| scores.iter().filter(|s| f(s)).count();
    let ahead = count(|(a, b)| a.value > b.value);
    let behind = count(|(a, b)| b.value > a.value);
    Some(Pair {
        wins: count(|(a, b)| a.low > b.high),
        losses: count(|(a, b)| b.low > a.high),
        shared: scores.len(),
        lead: ahead.cmp(&behind) as i32,
    })
}

pub fn rank(coding: &[&Table], eci: &Table, eligible: impl Fn(&str) -> bool) -> Ranking {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for key in coding.iter().flat_map(|t| t.keys()) {
        *counts.entry(key).or_default() += 1;
    }
    counts.retain(|key, n| *n >= 2 && eligible(key));

    let mut ranked: Vec<Ranked> = counts
        .iter()
        .map(|(&key, &coding_sources)| {
            let pairs = counts
                .keys()
                .filter(|&&other| other != key)
                .filter_map(|other| compare(coding, eci, key, other));
            let (mut lost, mut led) = (0, 0);
            for pair in pairs {
                lost += usize::from(pair.outcome() == Ordering::Less);
                led += usize::from(pair.lead > 0);
            }
            Ranked {
                key: key.to_string(),
                lost,
                led,
                coding_sources,
            }
        })
        .collect();

    let overall = |key: &str| eci.get(key).map_or(0.0, |s| s.value);
    ranked.sort_by(|a, b| {
        a.lost
            .cmp(&b.lost)
            .then(b.led.cmp(&a.led))
            .then(overall(&b.key).total_cmp(&overall(&a.key)))
            .then(a.key.cmp(&b.key))
    });

    let close = match ranked.split_first() {
        Some((best, rest)) => rest
            .iter()
            .filter(|r| {
                compare(coding, eci, &best.key, &r.key)
                    .is_some_and(|p| p.outcome() == Ordering::Equal)
            })
            .map(|r| r.key.clone())
            .collect(),
        None => Vec::new(),
    };
    Ranking { ranked, close }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn table(rows: &[(&str, f64, f64, f64)]) -> Table {
        rows.iter()
            .map(|&(k, value, low, high)| (k.to_string(), Score { value, low, high }))
            .collect()
    }

    fn order(r: &Ranking) -> Vec<&str> {
        r.ranked.iter().map(|r| r.key.as_str()).collect()
    }

    fn snapshot() -> (BTreeMap<String, Table>, Vec<String>, Vec<String>) {
        let v: Value = serde_json::from_str(include_str!(
            "../docs/superpowers/specs/2026-12-23-ranking-snapshot.json"
        ))
        .unwrap();
        let tables = v["sources"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(source, models)| {
                let rows = models.as_object().unwrap().iter().map(|(k, s)| {
                    let n = |i: usize| s[i].as_f64().unwrap();
                    let score = Score {
                        value: n(0),
                        low: n(1),
                        high: n(2),
                    };
                    (k.clone(), score)
                });
                (source.clone(), rows.collect())
            })
            .collect();
        let names = |k: &str| serde_json::from_value(v[k].clone()).unwrap();
        (tables, names("expected_top10"), names("expected_close"))
    }

    fn coding(tables: &BTreeMap<String, Table>) -> Vec<&Table> {
        ["agent_capability", "cursor", "duel", "webdev"]
            .iter()
            .filter_map(|s| tables.get(*s))
            .collect()
    }

    #[test]
    fn snapshot_top10_and_close() {
        let (tables, top10, close) = snapshot();
        let r = rank(&coding(&tables), &tables["eci"], |_| true);
        assert_eq!(order(&r)[..10], top10);
        assert_eq!(r.close, close);
        let lost: Vec<usize> = r.ranked[..3].iter().map(|r| r.lost).collect();
        assert_eq!(lost, [0, 0, 1]);
    }

    #[test]
    fn winner_survives_losing_any_one_source() {
        let (tables, top10, _) = snapshot();
        for gone in ["agent_capability", "cursor", "duel", "webdev"] {
            let mut t = tables.clone();
            t.remove(gone);
            let r = rank(&coding(&t), &t["eci"], |_| true);
            assert_eq!(order(&r)[0], top10[0], "without {gone}");
        }
    }

    #[test]
    fn overlapping_ranges_tie() {
        let a = table(&[("x", 50.0, 48.0, 52.0), ("y", 47.0, 45.0, 49.0)]);
        let b = table(&[("x", 50.0, 49.0, 51.0), ("y", 40.0, 39.0, 41.0)]);
        let none = Table::new();
        let tie = compare(&[&a, &a], &none, "x", "y").unwrap();
        assert_eq!((tie.outcome(), tie.lead), (Ordering::Equal, 1));
        let win = compare(&[&a, &b], &none, "x", "y").unwrap();
        assert_eq!((win.outcome(), win.wins), (Ordering::Greater, 1));
        let loss = compare(&[&a, &b], &none, "y", "x").unwrap();
        assert_eq!((loss.outcome(), loss.lead), (Ordering::Less, -1));
    }

    #[test]
    fn no_shared_source_is_not_comparable() {
        let a = table(&[("x", 50.0, 48.0, 52.0)]);
        let b = table(&[("y", 90.0, 89.0, 91.0)]);
        assert_eq!(compare(&[&a, &b], &Table::new(), "x", "y"), None);
    }

    #[test]
    fn eci_joins_only_below_two_shared_sources() {
        let tie = table(&[("x", 50.0, 40.0, 60.0), ("y", 50.0, 40.0, 60.0)]);
        let eci = table(&[("x", 9.0, 8.5, 9.5), ("y", 5.0, 4.5, 5.5)]);
        let one = compare(&[&tie], &eci, "x", "y").unwrap();
        assert_eq!((one.shared, one.outcome()), (2, Ordering::Greater));
        let two = compare(&[&tie, &tie], &eci, "x", "y").unwrap();
        assert_eq!((two.shared, two.outcome()), (2, Ordering::Equal));
    }

    #[test]
    fn one_coding_source_is_not_ranked() {
        let a = table(&[("x", 50.0, 49.0, 51.0), ("solo", 99.0, 98.0, 100.0)]);
        let b = table(&[("x", 50.0, 49.0, 51.0)]);
        let r = rank(&[&a, &b], &Table::new(), |_| true);
        assert_eq!(order(&r), ["x"]);
        assert_eq!(r.ranked[0].lost, 0);
    }

    #[test]
    fn ineligible_models_do_not_affect_others() {
        let a = table(&[("x", 50.0, 49.0, 51.0), ("secret", 99.0, 98.0, 100.0)]);
        let r = rank(&[&a, &a], &Table::new(), |k| k != "secret");
        assert_eq!(order(&r), ["x"]);
        assert_eq!(r.ranked[0].lost, 0);
    }

    #[test]
    fn equal_models_order_by_eci_then_name() {
        let a = table(&[
            ("b", 5.0, 4.0, 6.0),
            ("a", 5.0, 4.0, 6.0),
            ("c", 5.0, 4.0, 6.0),
        ]);
        let eci = table(&[("c", 9.0, 8.0, 10.0)]);
        let r = rank(&[&a, &a], &eci, |_| true);
        assert_eq!(order(&r), ["c", "a", "b"]);
        assert_eq!(r.close, ["a", "b"]);
    }
}
