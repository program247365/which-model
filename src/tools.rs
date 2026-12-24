//! Facts about the installed coding tools. Everything is read locally: session
//! files are opened for the model name only, and nothing leaves the machine.

use crate::board::BINARY_IDS;
use crate::cache::Cache;
use crate::catalog::Lab;
use crate::names::key;
use crate::sources::Payload;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use std::time::{Duration, SystemTime};

/// A fact, or why it couldn't be read.
pub type Fact<T> = Result<T, String>;

pub struct Env {
    pub path: OsString,
    pub claude_dir: PathBuf,
    pub codex_dir: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    ClaudeCode,
    Codex,
}

#[derive(Clone, Debug)]
pub struct InUse {
    /// The id as written in the setting or session.
    pub id: String,
    /// When the session that used it ran, or `None` when it is a setting.
    pub last_used: Option<Timestamp>,
}

#[derive(Clone, Debug)]
pub struct ToolFacts {
    pub tool: Tool,
    /// The command that upgrades it, given how it was installed.
    pub upgrade: String,
    pub installed: Fact<String>,
    pub latest: Fact<String>,
    /// Model keys, each with the lowest tool version that supports it where
    /// that is published.
    pub supports: Fact<BTreeMap<String, Option<String>>>,
    pub in_use: Fact<InUse>,
}

impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "Claude Code",
            Tool::Codex => "Codex",
        }
    }

    /// The lab whose models it runs.
    pub fn lab(self) -> Lab {
        match self {
            Tool::ClaudeCode => Lab::Anthropic,
            Tool::Codex => Lab::OpenAI,
        }
    }

    fn command(self) -> &'static str {
        match self {
            Tool::ClaudeCode => "claude",
            Tool::Codex => "codex",
        }
    }
}

const VERSION_LIMIT: Duration = Duration::from_secs(5);
const SESSION_DAYS: u64 = 14;

/// The facts about each tool that is on the path.
pub fn inspect(env: &Env, cache: &Cache, now: Timestamp) -> Vec<ToolFacts> {
    std::thread::scope(|s| {
        let threads: Vec<_> = [Tool::ClaudeCode, Tool::Codex]
            .into_iter()
            .filter_map(|tool| Some((tool, find_on_path(tool.command(), &env.path)?)))
            .map(|(tool, path)| s.spawn(move || facts(tool, &path, env, cache, now)))
            .collect();
        threads.into_iter().filter_map(|t| t.join().ok()).collect()
    })
}

fn facts(tool: Tool, path: &Path, env: &Env, cache: &Cache, now: Timestamp) -> ToolFacts {
    let real = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    let latest = |source: &str| match cache.load(source).and_then(|e| e.payload) {
        Some(Payload::Latest(version)) => Ok(version),
        _ => Err("the newest version hasn't been fetched".to_string()),
    };
    let (latest, supports, in_use) = match tool {
        Tool::ClaudeCode => (
            latest("claude-code-npm"),
            ids_in_binary(&real, cache, now)
                .map(|ids| ids.iter().map(|id| (key(id), None)).collect()),
            claude_model(&env.claude_dir, now),
        ),
        Tool::Codex => (
            latest("codex-npm"),
            match cache.load("codex-models").and_then(|e| e.payload) {
                Some(Payload::CodexModels(models)) => Ok(models
                    .into_iter()
                    .map(|m| (key(&m.slug), Some(m.min_version)))
                    .collect()),
                _ => Err("its model list hasn't been fetched".to_string()),
            },
            codex_model(&env.codex_dir, now),
        ),
    };
    ToolFacts {
        tool,
        upgrade: upgrade_command(tool, &real),
        installed: installed_version(path),
        latest,
        supports,
        in_use,
    }
}

fn find_on_path(name: &str, path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}

fn upgrade_command(tool: Tool, real: &Path) -> String {
    let parts: Vec<_> = real.iter().filter_map(OsStr::to_str).collect();
    let package = parts
        .iter()
        .position(|p| *p == "Caskroom" || *p == "Cellar")
        .and_then(|at| parts.get(at + 1));
    match package {
        Some(package) => format!("brew upgrade {package}"),
        None => format!("{} update", tool.command()),
    }
}

/// Runs `--version`, giving up on a tool that hangs.
fn installed_version(path: &Path) -> Fact<String> {
    let mut child = Command::new(path)
        .arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("it didn't start: {e}"))?;
    let mut stdout = child.stdout.take().expect("stdout is piped");
    let (send, output) = channel();
    std::thread::spawn(move || {
        let mut text = Vec::new();
        let _ = stdout.by_ref().take(64 * 1024).read_to_end(&mut text);
        let _ = send.send(text);
    });
    let text = output.recv_timeout(VERSION_LIMIT);
    let _ = child.kill();
    let _ = child.wait();
    let text = text.map_err(|_| "`--version` didn't answer within 5 seconds".to_string())?;
    String::from_utf8_lossy(&text)
        .split_whitespace()
        .find(|word| parse_version(word).is_some())
        .map(str::to_string)
        .ok_or_else(|| "`--version` printed no version".to_string())
}

/// "0.150.2" or "0.150.2-beta.2", as numbers to compare.
fn parse_version(text: &str) -> Option<Vec<u64>> {
    let release = text.split(['-', '+']).next()?;
    let numbers: Option<Vec<u64>> = release.split('.').map(|n| n.parse().ok()).collect();
    numbers.filter(|n| n.len() >= 2)
}

pub fn is_older(version: &str, than: &str) -> bool {
    match (parse_version(version), parse_version(than)) {
        (Some(version), Some(than)) => version < than,
        _ => false,
    }
}

/// Claude ids such as "claude-opus-5-6", without dates or anything stuck to
/// the end: strings in a binary run into each other.
fn claude_ids(bytes: &[u8]) -> BTreeSet<String> {
    const TIERS: [&str; 5] = ["opus-", "sonnet-", "haiku-", "fable-", "mythos-"];
    let number = |rest: &[u8]| -> Option<usize> {
        let digits = rest.iter().take_while(|b| b.is_ascii_digit()).count();
        (1..=2).contains(&digits).then_some(digits)
    };
    let mut ids = BTreeSet::new();
    for at in memchr::memmem::find_iter(bytes, b"claude-") {
        let id = &bytes[at..bytes.len().min(at + 64)];
        let Some(tier) = TIERS.iter().find(|t| id[7..].starts_with(t.as_bytes())) else {
            continue;
        };
        let mut end = 7 + tier.len();
        let Some(major) = number(&id[end..]) else {
            continue;
        };
        end += major;
        if id.get(end) == Some(&b'-') {
            end += number(&id[end + 1..]).map_or(0, |minor| minor + 1);
        }
        ids.insert(String::from_utf8_lossy(&id[..end]).into_owned());
    }
    ids
}

#[derive(Serialize, Deserialize)]
struct Scan {
    path: PathBuf,
    size: u64,
    modified: Option<SystemTime>,
    ids: BTreeSet<String>,
}

/// Claude Code carries the ids it knows. Reading 300 MB takes a moment, so
/// the result is kept until the file changes.
fn ids_in_binary(path: &Path, cache: &Cache, now: Timestamp) -> Fact<BTreeSet<String>> {
    const STATE: &str = "claude-binary";
    let unreadable = |e: std::io::Error| format!("its program file couldn't be read: {e}");
    let meta = path.metadata().map_err(unreadable)?;
    let (size, modified) = (meta.len(), meta.modified().ok());
    if let Some(scan) = cache.read_state::<Scan>(STATE) {
        if scan.path == path && scan.size == size && scan.modified == modified {
            return Ok(scan.ids);
        }
    }
    let file = File::open(path).map_err(unreadable)?;
    // Safety: read-only, and an upgrade replaces the file rather than writing into it.
    let bytes = unsafe { memmap2::Mmap::map(&file) }.map_err(unreadable)?;
    let ids = claude_ids(&bytes);
    if ids.is_empty() {
        return Err("no model ids were found in its program file".to_string());
    }
    let _lock = cache.lock();
    let mut seen: BTreeMap<String, Timestamp> = cache.read_state(BINARY_IDS).unwrap_or_default();
    for id in &ids {
        seen.entry(id.clone()).or_insert(now);
    }
    // Failing to save only means scanning again next time.
    let _ = cache.write_state(BINARY_IDS, &seen);
    let scan = Scan {
        path: path.to_path_buf(),
        size,
        modified,
        ids,
    };
    let _ = cache.write_state(STATE, &scan);
    Ok(scan.ids)
}

/// The full id in the user settings. An alias such as "opus" means whatever
/// Claude Code decides, so the last session answers instead.
fn claude_model(dir: &Path, now: Timestamp) -> Fact<InUse> {
    #[derive(Deserialize)]
    struct Settings {
        model: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Line {
        #[serde(default)]
        is_sidechain: bool,
        message: Option<Message>,
    }
    #[derive(Deserialize)]
    struct Message {
        model: Option<String>,
    }
    let setting = std::fs::read(dir.join("settings.json"))
        .ok()
        .and_then(|text| serde_json::from_slice::<Settings>(&text).ok()?.model)
        .and_then(|model| claude_ids(model.as_bytes()).pop_first());
    if let Some(id) = setting {
        return Ok(InUse {
            id,
            last_used: None,
        });
    }
    let sessions = children(&dir.join("projects"))
        .iter()
        .flat_map(|project| children(project))
        .collect();
    last_used(sessions, now, |file| {
        last_line(file, |line| {
            let line: Line = serde_json::from_str(line).ok()?;
            let model = line.message?.model.filter(|_| !line.is_sidechain)?;
            claude_ids(model.as_bytes()).pop_first()
        })
    })
}

fn codex_model(dir: &Path, now: Timestamp) -> Fact<InUse> {
    let config: Option<toml::Table> = std::fs::read_to_string(dir.join("config.toml"))
        .ok()
        .and_then(|text| text.parse().ok());
    let setting = config.and_then(|c| {
        let profile = c
            .get("profile")
            .and_then(|p| c.get("profiles")?.get(p.as_str()?)?.get("model"));
        Some(profile.or(c.get("model"))?.as_str()?.to_string())
    });
    if let Some(id) = setting {
        return Ok(InUse {
            id,
            last_used: None,
        });
    }
    // sessions/2026/12/23/*.jsonl
    let mut files = vec![dir.join("sessions")];
    for _ in 0..4 {
        files = files.iter().flat_map(|d| children(d)).collect();
    }
    last_used(files, now, |file| {
        if is_codex_subagent(file) {
            return None;
        }
        last_line(file, |line| {
            let line: serde_json::Value = serde_json::from_str(line).ok()?;
            (line["type"] == "turn_context").then_some(())?;
            Some(line["payload"]["model"].as_str()?.to_string())
        })
    })
}

fn is_codex_subagent(file: &Path) -> bool {
    let mut first = String::new();
    let read = File::open(file).map(|f| BufReader::new(f).read_line(&mut first));
    let meta: serde_json::Value = match read {
        Ok(Ok(_)) => serde_json::from_str(&first).unwrap_or_default(),
        _ => return false,
    };
    let meta = &meta["payload"];
    meta["thread_source"] == "subagent" || meta["source"].get("subagent").is_some()
}

fn children(dir: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(dir).into_iter().flatten();
    entries.filter_map(|e| Some(e.ok()?.path())).collect()
}

/// The model in the newest session file that names one.
fn last_used(
    files: Vec<PathBuf>,
    now: Timestamp,
    model: impl Fn(&Path) -> Option<String>,
) -> Fact<InUse> {
    let oldest = now.as_second() - (SESSION_DAYS * 86_400) as i64;
    let mut recent: Vec<(Timestamp, PathBuf)> = files
        .into_iter()
        .filter(|f| f.extension().is_some_and(|e| e == "jsonl"))
        .filter_map(|f| {
            let modified = f.metadata().ok()?.modified().ok()?;
            Some((Timestamp::try_from(modified).ok()?, f))
        })
        .filter(|(at, _)| at.as_second() >= oldest)
        .collect();
    recent.sort_by(|a, b| b.cmp(a));
    recent
        .iter()
        .take(50)
        .find_map(|(at, file)| {
            Some(InUse {
                id: model(file)?,
                last_used: Some(*at),
            })
        })
        .ok_or_else(|| {
            format!("no model is set, and no session in the last {SESSION_DAYS} days names one")
        })
}

/// Searches a session file from its end, since only the latest model matters
/// and these files grow large.
fn last_line(file: &Path, find: impl Fn(&str) -> Option<String>) -> Option<String> {
    let mut file = File::open(file).ok()?;
    let size = file.metadata().ok()?.len();
    let mut tail = 256 * 1024;
    loop {
        let start = size.saturating_sub(tail);
        file.seek(SeekFrom::Start(start)).ok()?;
        let mut bytes = Vec::new();
        file.by_ref().take(tail).read_to_end(&mut bytes).ok()?;
        let text = String::from_utf8_lossy(&bytes);
        let found = text
            .lines()
            .rev()
            .filter(|line| line.contains("\"model\""))
            .find_map(&find);
        if found.is_some() || start == 0 {
            return found;
        }
        tail *= 8;
    }
}
