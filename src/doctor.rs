//! Is the data healthy, and which sources hear about models first?

use crate::board::{Board, Health};
use crate::cache::Cache;
use anyhow::Result;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Lead {
    pub model: String,
    /// Each source that named it before its release, with how many days before.
    pub days_early: Vec<(String, i64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Diagnosis {
    pub sources: Vec<Health>,
    pub failing: Vec<&'static str>,
    pub unmatched: Vec<(String, &'static str)>,
    pub leads: Vec<Lead>,
}

/// Model key, then source, then when that source first named it.
type FirstSeen = BTreeMap<String, BTreeMap<String, Timestamp>>;

const STATE: &str = "first_seen";

impl Diagnosis {
    pub fn exit_code(&self) -> u8 {
        u8::from(!self.failing.is_empty())
    }
}

pub fn examine(cache: &Cache, board: &Board) -> Diagnosis {
    let seen: FirstSeen = cache.read_state(STATE).unwrap_or_default();
    let mut leads: Vec<(Date, Lead)> = seen
        .iter()
        .filter_map(|(key, sources)| {
            let model = board.catalog.get(key)?;
            let released = model.released?;
            let mut days_early: Vec<(String, i64)> = sources
                .iter()
                .map(|(source, at)| {
                    let named = at.to_zoned_datetime(TimeZone::UTC).date();
                    let days = released.duration_since(named).as_hours() / 24;
                    (source.clone(), days)
                })
                .filter(|(_, days)| *days > 0)
                .collect();
            days_early.sort_by_key(|(_, days)| Reverse(*days));
            let lead = Lead {
                model: model.name.clone(),
                days_early,
            };
            (!lead.days_early.is_empty()).then_some((released, lead))
        })
        .collect();
    leads.sort_by_key(|(released, _)| Reverse(*released));
    Diagnosis {
        failing: board
            .sources
            .iter()
            .filter(|s| s.error.is_some() || s.fetched_at.is_none())
            .map(|s| s.title)
            .collect(),
        sources: board.sources.clone(),
        unmatched: board.unmatched.clone(),
        leads: leads.into_iter().map(|(_, lead)| lead).collect(),
    }
}

/// Remembers the earliest mention of each model by each source, because feeds
/// drop old posts. Run after every refresh.
pub fn record_first_seen(cache: &Cache, board: &Board) -> Result<()> {
    let _lock = cache.lock()?;
    let mut seen: FirstSeen = cache.read_state(STATE).unwrap_or_default();
    let before = seen.clone();
    for (key, source, at) in board.first_mentions() {
        let first = seen
            .entry(key)
            .or_default()
            .entry(source.to_string())
            .or_insert(at);
        *first = at.min(*first);
    }
    if seen != before {
        cache.write_state(STATE, &seen)?;
    }
    Ok(())
}
