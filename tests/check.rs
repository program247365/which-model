mod common;

use common::*;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};
use tempfile::TempDir;
use which_model::board::Board;
use which_model::cache::Cache;
use which_model::check::{evaluate, Report, State};
use which_model::sources::{Model, Payload};
use which_model::tools::{inspect, Env};

struct Machine {
    dir: TempDir,
    cache: Cache,
}

const ALL_IDS: &str = "claude-opus-5-5 claude-sonnet-5-6tier claude-opus-5-6original";

impl Machine {
    fn new() -> Machine {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("bin")).unwrap();
        let cache = Cache::new(dir.path().join("cache"));
        seed(&cache);
        Machine { dir, cache }
    }

    fn path(&self, path: &str) -> PathBuf {
        self.dir.path().join(path)
    }

    fn write(&self, path: &str, text: &str) -> PathBuf {
        let path = self.path(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    fn tool(self, name: &str, script: &str) -> Machine {
        let path = self.write(&format!("bin/{name}"), &format!("#!/bin/sh\n{script}\n"));
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        self
    }

    fn claude(self, version: &str, ids: &str) -> Machine {
        self.tool(
            "claude",
            &format!("echo '{version} (Claude Code)'\n# {ids}"),
        )
    }

    fn codex(self, version: &str) -> Machine {
        self.tool("codex", &format!("echo 'codex-cli {version}'"))
    }

    fn claude_uses(self, model: &str) -> Machine {
        self.write(
            ".claude/settings.json",
            &format!(r#"{{"model":"{model}"}}"#),
        );
        self
    }

    fn codex_uses(self, model: &str) -> Machine {
        let text = format!("model = \"{model}\"\n[profiles.x]\nmodel = \"other\"\n");
        self.write(".codex/config.toml", &text);
        self
    }

    fn env(&self) -> Env {
        Env {
            path: self.path("bin").into(),
            claude_dir: self.path(".claude"),
            codex_dir: self.path(".codex"),
        }
    }

    fn check(&self) -> Report {
        let facts = inspect(&self.env(), &self.cache, now());
        evaluate(&facts, &Board::load(&self.cache, now()))
    }
}

fn states(r: &Report) -> Vec<State> {
    r.tools.iter().map(|t| t.state).collect()
}

#[test]
fn current() {
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("claude-opus-5-6[1m]")
        .codex("0.180.0")
        .codex_uses("gpt-6.3-astra");
    let r = m.check();
    assert_eq!(states(&r), [State::Current, State::Current]);
    assert_eq!(r.exit_code(), 0);
    assert_eq!(r.overall, "You can use it in Codex.");
    assert_eq!(r.tools[1].in_use.as_deref(), Some("GPT-6.3 Astra"));
}

#[test]
fn outdated_is_behind_and_says_how_to_upgrade() {
    let m = Machine::new().codex("0.170.0").codex_uses("gpt-6.3-astra");
    let r = m.check();
    assert_eq!((states(&r), r.exit_code()), (vec![State::Behind], 1));
    assert_eq!(
        r.overall,
        "You can use it in Codex after upgrading to 0.177.0 or later."
    );
    assert_eq!(r.tools[0].latest.as_deref(), Some("0.180.0"));
    assert_eq!(r.tools[0].fixes, ["codex update"]);
}

#[test]
fn a_weaker_model_is_behind() {
    let m = Machine::new().codex("0.180.0").codex_uses("gpt-6-astra");
    let r = m.check();
    assert_eq!((states(&r), r.exit_code()), (vec![State::Behind], 1));
    assert!(
        r.tools[0].notes.join(" ").contains("GPT-6.3 Astra"),
        "{r:?}"
    );
}

#[test]
fn a_tie_is_mentioned_but_fine() {
    // Give Opus 5.5 the same scores as Opus 5.6.
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("claude-opus-5-5");
    for id in ["cursorbench", "agent-duel", "eci"] {
        let Some(Payload::Scores(mut s)) = m.cache.load(id).unwrap().payload else {
            panic!()
        };
        let find = |k: &str| s.rows.iter().position(|r| r.key() == k).unwrap();
        let (new, old) = (find("opus-5-6"), find("opus-5-5"));
        s.rows[old].score = s.rows[new].score;
        put(&m.cache, id, Payload::Scores(s));
    }
    let r = m.check();
    assert_eq!((states(&r), r.exit_code()), (vec![State::Tied], 0));
}

#[test]
fn a_new_model_is_an_option_not_a_fault() {
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("claude-opus-5-6");
    let Some(Payload::Models(mut models)) = m.cache.load("models-dev").unwrap().payload else {
        panic!()
    };
    let opus = models.iter().find(|m| m.id == "claude-opus-5-6").unwrap();
    models.push(Model {
        id: "claude-opus-5-7".into(),
        name: "Claude Opus 5.7".into(),
        released: Some("2026-12-23".parse().unwrap()),
        ..opus.clone()
    });
    put(&m.cache, "models-dev", Payload::Models(models));
    let r = m.check();
    assert_eq!((states(&r), r.exit_code()), (vec![State::NewOption], 0));
    assert!(r.tools[0].notes.join(" ").contains("Claude Opus 5.7"));
}

#[test]
fn using_a_model_too_new_to_rank_is_fine() {
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("claude-opus-5-7");
    let Some(Payload::Models(mut models)) = m.cache.load("models-dev").unwrap().payload else {
        panic!()
    };
    let opus = models.iter().find(|m| m.id == "claude-opus-5-6").unwrap();
    models.push(Model {
        id: "claude-opus-5-7".into(),
        name: "Claude Opus 5.7".into(),
        released: Some("2026-12-23".parse().unwrap()),
        ..opus.clone()
    });
    put(&m.cache, "models-dev", Payload::Models(models));
    let fine = || {
        let r = m.check();
        assert_eq!((states(&r), r.exit_code()), (vec![State::NewOption], 0));
        assert_eq!(
            r.tools[0].notes,
            ["Claude Opus 5.7 is too new to compare with Claude Opus 5.6"]
        );
        assert!(r.tools[0].fixes.is_empty());
    };
    fine();
    // One low score is too little to send anyone back to an older model.
    let Some(Payload::Scores(mut s)) = m.cache.load("cursorbench").unwrap().payload else {
        panic!()
    };
    s.rows.push(row("claude-opus-5-7", 20.0, 18.0, 22.0));
    put(&m.cache, "cursorbench", Payload::Scores(s));
    fine();
}

#[test]
fn an_old_version_check_does_not_prove_a_tool_is_current() {
    let check = |installed: &str| {
        let m = Machine::new().codex(installed).codex_uses("gpt-6.3-astra");
        let mut entry = m.cache.load("codex-npm").unwrap();
        entry.fetched_at = Some("2026-12-13T12:00:00Z".parse().unwrap());
        m.cache.store("codex-npm", &entry).unwrap();
        m.check()
    };
    let r = check("0.180.0");
    assert_eq!((states(&r), r.exit_code()), (vec![State::Unknown], 2));
    assert_eq!(
        r.tools[0].notes,
        ["the newest version was last checked 10d ago"]
    );
    // Behind an old version is still behind.
    assert_eq!(states(&check("0.170.0")), [State::Behind]);
}

#[test]
fn unknown_exits_2_unless_something_is_behind() {
    let m = Machine::new().claude("2.1.300", ALL_IDS);
    let r = m.check();
    assert_eq!((states(&r), r.exit_code()), (vec![State::Unknown], 2));
    let r = m.codex("0.170.0").check();
    assert_eq!(states(&r), [State::Unknown, State::Behind]);
    assert_eq!(r.exit_code(), 1);
}

#[test]
fn no_tools_is_fine() {
    let r = Machine::new().check();
    assert!(r.tools.is_empty());
    assert_eq!(r.exit_code(), 0);
    assert_eq!(r.pick.as_deref(), Some("GPT-6.3 Astra (OpenAI)"));
    assert!(
        r.overall.contains("Neither Claude Code nor Codex"),
        "{}",
        r.overall
    );
}

#[test]
fn the_winner_may_be_out_of_reach() {
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("claude-opus-5-6");
    assert_eq!(m.check().overall, "No installed tool can use it.");
}

#[test]
fn a_tool_that_hangs_is_unknown() {
    let m = Machine::new().tool("claude", "/bin/sleep 60");
    let began = Instant::now();
    let r = m.check();
    assert!(began.elapsed() < Duration::from_secs(8));
    assert_eq!(r.tools[0].state, State::Unknown);
    assert_eq!(r.tools[0].installed, None);
}

#[test]
fn gibberish_is_not_a_version() {
    let r = Machine::new()
        .tool("codex", "echo 'dyld: bad 1.x thing'")
        .check();
    assert_eq!(r.tools[0].installed, None);
    assert_eq!(r.exit_code(), 2);
}

fn age(path: &Path, days: u64) {
    let now = SystemTime::UNIX_EPOCH + Duration::from_secs(now().as_second() as u64);
    let file = fs::File::options().append(true).open(path).unwrap();
    file.set_modified(now - Duration::from_secs(days * 86_400))
        .unwrap();
}

#[test]
fn an_alias_falls_back_to_the_last_session() {
    let m = Machine::new()
        .claude("2.1.300", ALL_IDS)
        .claude_uses("opus");
    let line = |model: &str, side: bool| {
        format!(
            r#"{{"isSidechain":{side},"type":"assistant","message":{{"model":"{model}","content":"secret"}}}}"#
        )
    };
    let recent = m.write(
        ".claude/projects/a/1.jsonl",
        &[
            line("claude-sonnet-5-6", false),
            line("claude-opus-5-6", false),
            line("claude-haiku-4-5", true),
            line("<synthetic>", false),
            r#"{"type":"user","message":{"content":"set \"model\":\"claude-opus-4\" please"}}"#
                .to_string(),
            "{\"cut off".to_string(),
        ]
        .join("\n"),
    );
    age(&recent, 2);
    let agent = m.write(
        ".claude/projects/a/1/subagents/x.jsonl",
        &line("claude-opus-5-5", false),
    );
    age(&agent, 0);
    let r = m.check();
    assert_eq!(r.tools[0].in_use.as_deref(), Some("Claude Opus 5.6"));
    assert_eq!(r.tools[0].in_use_from.as_deref(), Some("last used Dec 21"));
    assert_eq!(r.tools[0].state, State::Current);
    age(&recent, 15);
    assert_eq!(m.check().tools[0].in_use, None);
}

#[test]
fn codex_sessions_skip_subagents_and_profiles_win() {
    let m = Machine::new().codex("0.180.0");
    let meta =
        |source: &str| format!(r#"{{"type":"session_meta","payload":{{"source":{source}}}}}"#);
    let turn =
        |model: &str| format!(r#"{{"type":"turn_context","payload":{{"model":"{model}"}}}}"#);
    let main = [
        meta(r#""cli""#),
        turn("gpt-6.2-astra"),
        turn("gpt-6.3-astra"),
    ]
    .join("\n");
    let sub = [meta(r#"{"subagent":"review"}"#), turn("gpt-6-astra")].join("\n");
    age(&m.write(".codex/sessions/2026/12/22/a.jsonl", &main), 1);
    age(&m.write(".codex/sessions/2026/12/23/b.jsonl", &sub), 0);
    assert_eq!(m.check().tools[0].in_use.as_deref(), Some("GPT-6.3 Astra"));

    m.write(
        ".codex/config.toml",
        "model = \"gpt-6.3-astra\"\nprofile = \"old\"\n[profiles.old]\nmodel = \"gpt-6.2-astra\"\n",
    );
    assert_eq!(m.check().tools[0].in_use.as_deref(), Some("GPT-6.2 Astra"));
}

#[test]
fn unseen_ids_in_the_binary_become_listed_rumors() {
    let m = Machine::new()
        .claude(
            "2.1.300",
            &format!("{ALL_IDS} claude-opus-5-7 claude-opus-4-20250514"),
        )
        .claude_uses("claude-opus-5-6");
    m.check();
    let board = Board::load(&m.cache, now());
    let rumor = board
        .rumors
        .iter()
        .find(|r| r.name == "Claude Opus 5.7")
        .unwrap();
    assert_eq!(rumor.first_source, "Claude Code binary");
}
