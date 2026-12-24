//! Tells you, once, about a new best model, a launch, or a tool that has
//! fallen behind.

use crate::board::Board;
use crate::cache::Cache;
use crate::check::{Report, State};
use crate::render;
use crate::signals::Launch;
use anyhow::Result;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::ffi::OsStr;
use std::process::{Command, Stdio};

/// What earlier runs have already seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    pub winner: Option<String>,
    pub launched: BTreeSet<String>,
    pub behind: BTreeSet<String>,
}

/// The messages to send, and what to remember. `unchecked` lists tools whose
/// state couldn't be read this time.
pub fn events(old: Option<&Seen>, new: Seen, unchecked: &[&str]) -> (Vec<String>, Seen) {
    let Some(old) = old else {
        return (Vec::new(), new);
    };
    let mut messages = Vec::new();
    if let (Some(now), Some(before)) = (&new.winner, &old.winner) {
        if now != before {
            messages.push(format!(
                "{now} is now the best model for coding. It was {before}."
            ));
        }
    }
    for model in new.launched.difference(&old.launched) {
        messages.push(format!("New model: {model}."));
    }
    for tool in new.behind.difference(&old.behind) {
        messages.push(format!("{tool} is behind. Run `which-model check`."));
    }
    let still_unknown = old
        .behind
        .iter()
        .filter(|tool| unchecked.contains(&tool.as_str()));
    let saved = Seen {
        // No pick means missing data, not that the winner lost.
        winner: new.winner.or_else(|| old.winner.clone()),
        launched: old.launched.union(&new.launched).cloned().collect(),
        behind: new.behind.iter().chain(still_unknown).cloned().collect(),
    };
    (messages, saved)
}

const LAUNCH_DAYS: i64 = 7;
const STATE: &str = "notified";

/// Compares now with the last run, sends what is new, and remembers it.
pub fn run(
    cache: &Cache,
    board: &Board,
    report: &Report,
    send: impl Fn(&str),
) -> Result<Vec<String>> {
    let _lock = cache.lock()?;
    let today = board.now.to_zoned_datetime(TimeZone::UTC).date();
    let recent = |l: &&Launch| today.duration_since(l.date).as_hours() / 24 <= LAUNCH_DAYS;
    let tools = |state: State| {
        let tools = report.tools.iter().filter(move |t| t.state == state);
        tools.map(|t| t.tool)
    };
    let new = Seen {
        winner: board.coding.pick.as_ref().map(|p| p.name.clone()),
        launched: board
            .launches
            .iter()
            .filter(recent)
            .flat_map(|l| l.models.iter().map(|m| render::availability(m, board)))
            .collect(),
        behind: tools(State::Behind).map(str::to_string).collect(),
    };
    let unchecked: Vec<&str> = tools(State::Unknown).collect();
    let old: Option<Seen> = cache.read_state(STATE);
    let (messages, seen) = events(old.as_ref(), new, &unchecked);
    // Saved first: a missed message beats the same one every six hours.
    cache.write_state(STATE, &seen)?;
    for message in &messages {
        send(message);
    }
    Ok(messages)
}

/// Shows a macOS notification. The text comes from the web, so it is passed
/// as an argument and never becomes part of the script.
pub fn send(osascript: &OsStr, message: &str) {
    let _ = Command::new(osascript)
        .args(["-e", "on run argv"])
        .args([
            "-e",
            "display notification (item 1 of argv) with title \"which-model\"",
        ])
        .args(["-e", "end run", message])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
