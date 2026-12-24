//! Are the installed tools up to date, and set to their best model?

use crate::board::Board;
use crate::names::key;
use crate::render::{ago, list, local_day};
use crate::tools::{is_older, Tool, ToolFacts};
use serde::Serialize;
use std::cmp::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    Current,
    Tied,
    NewOption,
    Behind,
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ToolReport {
    pub tool: &'static str,
    pub state: State,
    pub installed: Option<String>,
    pub latest: Option<String>,
    pub in_use: Option<String>,
    /// "set in settings" or "last used Dec 21".
    pub in_use_from: Option<String>,
    pub best: Option<String>,
    pub notes: Vec<String>,
    /// Commands or steps that would fix it. The app never runs them.
    pub fixes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub pick: Option<String>,
    /// Whether an installed tool can use the pick.
    pub overall: String,
    pub tools: Vec<ToolReport>,
}

impl Report {
    /// 1 when something is behind, 2 when something couldn't be checked.
    pub fn exit_code(&self) -> u8 {
        let any = |state| self.tools.iter().any(|t| t.state == state);
        if any(State::Behind) {
            1
        } else if any(State::Unknown) {
            2
        } else {
            0
        }
    }
}

pub fn evaluate(facts: &[ToolFacts], board: &Board) -> Report {
    let pick = board.coding.pick.as_ref();
    Report {
        pick: pick.map(|p| format!("{} ({})", p.name, p.vendor)),
        overall: overall(facts, board),
        tools: facts.iter().map(|f| tool(f, board)).collect(),
    }
}

/// Can an installed tool use the best model of any lab?
fn overall(facts: &[ToolFacts], board: &Board) -> String {
    let Some(pick) = &board.coding.pick else {
        let why = board.coding.no_pick.as_deref().unwrap_or("no data");
        return format!("There is no pick: {why}.");
    };
    if facts.is_empty() {
        return "Neither Claude Code nor Codex is installed here.".to_string();
    }
    let lab = board.catalog.get(&pick.key).and_then(|m| m.lab);
    let Some(f) = facts.iter().find(|f| Some(f.tool.lab()) == lab) else {
        return "No installed tool can use it.".to_string();
    };
    let tool = f.tool.name();
    let (installed, supports) = match (&f.installed, &f.supports) {
        (Ok(installed), Ok(supports)) => (installed, supports),
        (Err(why), _) | (_, Err(why)) => {
            return format!("Couldn't tell whether {tool} can use it: {why}.")
        }
    };
    match supports.get(&pick.key) {
        Some(Some(needs)) if is_older(installed, needs) => {
            format!("You can use it in {tool} after upgrading to {needs} or later.")
        }
        Some(_) => format!("You can use it in {tool}."),
        None => match &f.latest {
            Ok(latest) if is_older(installed, latest) => {
                format!("{tool} {installed} doesn't know it. Upgrading to {latest} may help.")
            }
            _ => format!("{tool} doesn't list it yet."),
        },
    }
}

const VERSION_DAYS: i64 = 7;

/// Why the newest version we know of may no longer be the newest.
fn outdated_check(tool: Tool, board: &Board) -> Option<String> {
    let id = match tool {
        Tool::ClaudeCode => "claude-code-npm",
        Tool::Codex => "codex-npm",
    };
    let checked = board.sources.iter().find(|s| s.id == id)?.fetched_at?;
    let age = board.now.as_second() - checked.as_second();
    (age > VERSION_DAYS * 86_400).then(|| {
        let ago = ago(checked, board.now);
        format!("the newest version was last checked {ago}")
    })
}

fn tool(f: &ToolFacts, board: &Board) -> ToolReport {
    let (mut notes, mut fixes) = (Vec::new(), Vec::new());
    let (mut behind, mut unknown, mut tied) = (false, false, false);
    let name = f.tool.name();

    match (&f.installed, &f.latest) {
        (Ok(installed), Ok(latest)) if is_older(installed, latest) => {
            behind = true;
            notes.push(format!("{latest} is available"));
            fixes.push(f.upgrade.clone());
        }
        (Ok(_), Ok(_)) => {
            if let Some(why) = outdated_check(f.tool, board) {
                unknown = true;
                notes.push(why);
            }
        }
        (Err(why), _) | (_, Err(why)) => {
            unknown = true;
            notes.push(why.clone());
        }
    }

    let of_lab = |key: &str| board.catalog.get(key).and_then(|m| m.lab) == Some(f.tool.lab());
    let best = board.coding.ranking.iter().find(|r| of_lab(&r.key));
    let used = f.in_use.as_ref().ok().map(|u| {
        let known = board.catalog.get(&key(&u.id));
        (key(&u.id), known.map_or(u.id.clone(), |m| m.name.clone()))
    });
    let is_too_new = |key: &str| board.too_new.iter().any(|r| r.key == key);
    match (&used, best) {
        // One early score is too little to send anyone back to an older model.
        (Some((used, used_name)), Some(best)) if is_too_new(used) => {
            notes.push(format!(
                "{used_name} is too new to compare with {}",
                best.name
            ));
        }
        (Some((used, _)), Some(best)) if *used == best.key => {}
        (Some((used, used_name)), Some(best)) => {
            match board.compare(&best.key, used).map(|pair| pair.outcome()) {
                Some(Ordering::Greater) => {
                    behind = true;
                    notes.push(format!("{} beats {used_name}", best.name));
                    fixes.push(match f.tool {
                        Tool::ClaudeCode => format!("run /model and choose {}", best.name),
                        Tool::Codex => format!("set model = \"{}\" in config.toml", best.id),
                    });
                }
                Some(_) => {
                    tied = true;
                    notes.push(format!("{used_name} ties with {}", best.name));
                }
                None => {
                    unknown = true;
                    notes.push(format!("no test compares {used_name} with {}", best.name));
                }
            }
        }
        (_, None) => {
            unknown = true;
            notes.push(format!("no {} model is ranked", f.tool.lab().name()));
        }
        (None, _) => {
            unknown = true;
            notes.extend(f.in_use.as_ref().err().cloned());
        }
    }

    let too_new: Vec<&str> = board
        .too_new
        .iter()
        .filter(|r| of_lab(&r.key))
        .filter(|r| used.as_ref().is_none_or(|(used, _)| *used != r.key))
        .map(|r| r.name.as_str())
        .collect();
    if !too_new.is_empty() {
        notes.push(format!("{} is out, but too new to rank", list(&too_new)));
    }
    let new = !too_new.is_empty() || used.as_ref().is_some_and(|(used, _)| is_too_new(used));

    ToolReport {
        tool: name,
        state: if behind {
            State::Behind
        } else if unknown {
            State::Unknown
        } else if new {
            State::NewOption
        } else if tied {
            State::Tied
        } else {
            State::Current
        },
        installed: f.installed.clone().ok(),
        latest: f.latest.clone().ok(),
        in_use: used.map(|(_, name)| name),
        in_use_from: f.in_use.as_ref().ok().map(|u| match u.last_used {
            Some(at) => format!("last used {}", local_day(at, board.now)),
            None => "set in settings".to_string(),
        }),
        best: best.map(|b| b.name.clone()),
        notes,
        fixes,
    }
}
