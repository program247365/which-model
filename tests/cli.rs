mod common;

use common::*;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;
use which_model::cache::Cache;
use which_model::sources::Payload;

struct Home(TempDir);

impl Home {
    fn new() -> Home {
        Home(tempfile::tempdir().unwrap())
    }

    fn seeded() -> Home {
        let home = Home::new();
        seed(&home.cache());
        home
    }

    fn cache(&self) -> Cache {
        Cache::new(self.0.path().join("cache"))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_which-model"));
        c.args(args)
            .env_clear()
            .env("HOME", self.0.path())
            .env("PATH", self.0.path().join("bin"))
            .env("WHICH_MODEL_CACHE_DIR", self.0.path().join("cache"))
            .env("WHICH_MODEL_NOW", NOW);
        c
    }

    fn run(&self, args: &[&str]) -> (String, String, i32) {
        let Output {
            stdout,
            stderr,
            status,
        } = self.command(args).output().unwrap();
        (
            String::from_utf8(stdout).unwrap(),
            String::from_utf8(stderr).unwrap(),
            status.code().unwrap(),
        )
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        let (out, err, code) = self.run(&[args, &["--json", "--offline"]].concat());
        assert_eq!(code, 0, "{err}");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["schema_version"], 1);
        v
    }
}

#[test]
fn top_names_the_pick_with_evidence() {
    let (out, err, code) = Home::seeded().run(&["top", "--offline"]);
    assert_eq!((code, err.as_str()), (0, ""));
    let first = out.lines().next().unwrap();
    assert_eq!(
        first,
        "Best for coding: GPT-6.3 Astra (OpenAI, released Dec 11)"
    );
    assert!(
        out.contains("Highest score in 3 of 4 coding tests"),
        "{out}"
    );
    assert!(out.contains("Close: Claude Opus 5.6"), "{out}");
    let unwrapped = out.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        unwrapped.contains("Arena WebDev and Arena Agent (code) haven't scored it yet"),
        "{out}"
    );
    assert!(out.contains("±2 points is assumed"), "{out}");
    assert!(out.contains("Updated 12m ago"), "{out}");
    assert!(!out.contains('\u{1b}'), "no color when piped");
    assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
}

#[test]
fn no_arguments_and_no_terminal_prints_the_summary() {
    let home = Home::seeded();
    assert_eq!(
        home.run(&["--offline"]).0,
        home.run(&["top", "--offline"]).0
    );
}

#[test]
fn top_as_json() {
    let v = Home::seeded().json(&["top"]);
    assert_eq!(v["pick"]["name"], "GPT-6.3 Astra");
    assert_eq!(v["close"][0]["name"], "Claude Opus 5.6");
    assert_eq!(v["ranking"].as_array().unwrap().len(), 10);
    assert_eq!(v["ranking"][0]["scores"][0]["assumed_margin"], true);
    assert_eq!(v["sources"][0]["data_date"], "2026-12-21");
}

#[test]
fn top_limits_and_orders() {
    let home = Home::seeded();
    let v = home.json(&["top", "--limit", "3"]);
    assert_eq!(v["ranking"].as_array().unwrap().len(), 3);
    let (out, _, code) = home.run(&["top", "--for", "overall", "--offline"]);
    assert_eq!(code, 0);
    assert!(out.starts_with("Best overall: Claude Opus 5.6"), "{out}");
    let (out, _, _) = home.run(&["top", "--open", "--offline"]);
    assert!(
        out.starts_with("Best open-weights model for coding: ") || out.starts_with("No pick"),
        "{out}"
    );
}

#[test]
fn open_weights_come_with_what_is_trending() {
    let home = Home::seeded();
    let fixture = include_bytes!("fixtures/hf_trending.json").to_vec();
    let trending = which_model::sources::catalog::parse_trending(&[fixture]).unwrap();
    let Payload::Trending(first) = &trending else {
        panic!()
    };
    let first = first[0].id.clone();
    put(&home.cache(), "hf-trending", trending);
    let (out, _, _) = home.run(&["top", "--open", "--offline"]);
    assert!(out.contains("Trending on Hugging Face"), "{out}");
    assert!(out.contains(&first), "{out}");
    assert_eq!(home.json(&["top", "--open"])["trending"][0]["id"], first);
    assert!(!home.run(&["top", "--offline"]).0.contains("Trending"));
    // Kimi scores well and isn't catalogued. Whether it is open is unknown.
    let Some(Payload::Models(mut m)) = home.cache().load("models-dev").unwrap().payload else {
        panic!()
    };
    m.retain(|m| m.id != "kimi-k3-2-flash");
    put(&home.cache(), "models-dev", Payload::Models(m));
    assert!(home
        .run(&["top", "--offline"])
        .0
        .contains("kimi-k3-2-flash"));
    assert!(!home
        .run(&["top", "--open", "--offline"])
        .0
        .contains("kimi-k3-2-flash"));
}

#[test]
fn nothing_cached_and_offline_says_so() {
    for command in ["top", "news", "reports", "rumors"] {
        let (out, err, code) = Home::new().run(&[command, "--offline"]);
        assert_eq!((out.as_str(), code), ("", 2), "{command}");
        assert!(err.contains("which-model refresh"), "{err}");
    }
}

#[test]
fn stale_data_in_a_folder_we_cannot_write_is_still_shown() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::seeded();
    let allow = |mode| {
        std::fs::set_permissions(home.cache().dir, std::fs::Permissions::from_mode(mode)).unwrap()
    };
    allow(0o555);
    let out = home
        .command(&["top", "--json"])
        .env("WHICH_MODEL_NOW", "2026-12-24T03:00:00Z")
        // Nothing listens here, so no request leaves the machine.
        .env("ALL_PROXY", "http://127.0.0.1:1")
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .output()
        .unwrap();
    allow(0o755);
    let err = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(0), "{err}");
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(v["updated_at"], "2026-12-23T17:48:00Z");
}

#[test]
fn a_launch_that_only_a_marketplace_lists_is_not_called_closed() {
    let home = Home::seeded();
    let Some(Payload::Models(m)) = home.cache().load("models-dev").unwrap().payload else {
        panic!()
    };
    let mut new = m
        .iter()
        .find(|m| m.id == "claude-opus-5-6")
        .unwrap()
        .clone();
    new.id = "anthropic/claude-opus-5.7".into();
    new.name = "Claude Opus 5.7".into();
    new.released = None;
    new.listed_at = Some(now());
    put(&home.cache(), "openrouter", Payload::Models(vec![new]));
    let news = post(
        "Introducing Claude Opus 5.7",
        "https://www.anthropic.com/57",
        "2026-12-23",
        None,
    );
    put(&home.cache(), "anthropic-news", Payload::Posts(vec![news]));
    let (out, _, _) = home.run(&["news", "--offline"]);
    assert!(out.contains("Claude Opus 5.7"), "{out}");
    assert!(!out.contains("not generally available"), "{out}");
    let (out, _, _) = home.run(&["show", "opus 5.7", "--offline"]);
    assert!(!out.contains("unconfirmed"), "{out}");
}

#[test]
fn news_lists_launches_and_all_posts() {
    let home = Home::seeded();
    let (out, _, code) = home.run(&["news", "--offline"]);
    assert_eq!(code, 0);
    assert!(out.contains("Claude Opus 5.6, Claude Sonnet 5.6"), "{out}");
    assert!(out.contains("https://openai.com/index/astra"), "{out}");
    assert!(!out.contains("constitution"), "{out}");
    let (out, _, _) = home.run(&["news", "--all", "--lab", "anthropic", "--offline"]);
    assert!(
        out.contains("constitution") && !out.contains("astra"),
        "{out}"
    );
    assert_eq!(home.run(&["news", "--lab", "acme", "--offline"]).2, 2);
}

#[test]
fn a_launch_nobody_can_use_says_so() {
    let home = Home::seeded();
    let cache = home.cache();
    let Some(Payload::Scores(mut s)) = cache.load("eci").unwrap().payload else {
        panic!()
    };
    let mut ada = row("GPT-Ada", 180.0, 175.0, 185.0);
    ada.access = Some("Limited access".into());
    ada.org = Some("OpenAI".into());
    ada.released = Some("2026-12-21".parse().unwrap());
    s.rows.push(ada);
    put(&cache, "eci", Payload::Scores(s));
    let ada = post(
        "Introducing GPT-Ada",
        "https://openai.com/ada",
        "2026-12-21",
        None,
    );
    put(&cache, "openai-news", Payload::Posts(vec![ada]));
    let (out, _, _) = home.run(&["news", "--offline"]);
    assert!(out.contains("GPT-Ada (not generally available)"), "{out}");
    assert!(!out.contains("Claude Opus 5.6 (not"), "{out}");
}

#[test]
fn reports_are_labelled_as_individual_experiences() {
    let home = Home::seeded();
    let (out, _, _) = home.run(&["reports", "--offline"]);
    assert!(out.contains("individual experiences"), "{out}");
    assert!(out.contains("953 points, 476 comments"), "{out}");
    let (out, _, _) = home.run(&["reports", "opus 5.6", "--offline"]);
    assert!(
        out.contains("number theory") && !out.contains("beast"),
        "{out}"
    );
}

#[test]
fn rumors_say_unconfirmed_and_link() {
    let (out, _, _) = Home::seeded().run(&["rumors", "--offline"]);
    assert!(
        out.contains("Grok 4.8") && out.contains("unconfirmed"),
        "{out}"
    );
    assert!(out.contains("https://www.testingcatalog.com/grok"), "{out}");
}

#[test]
fn show_gathers_everything_about_one_model() {
    let home = Home::seeded();
    let (out, _, code) = home.run(&["show", "gpt-6.3-astra", "--offline"]);
    assert_eq!(code, 0);
    for part in [
        "GPT-6.3 Astra",
        "CursorBench",
        "±2 (assumed)",
        "Introducing GPT-6.3 Astra",
        "beast at video",
    ] {
        assert!(out.contains(part), "{part}: {out}");
    }
    let v = home.json(&["show", "opus 5.6"]);
    assert_eq!(v["model"]["id"], "claude-opus-5-6");
    let (_, err, code) = home.run(&["show", "opus 5.9", "--offline"]);
    assert_eq!(code, 2);
    assert!(err.contains("Claude Opus 5.6"), "{err}");
    assert_eq!(home.run(&["show", "nonsense", "--offline"]).2, 2);
}

#[test]
fn a_closed_pipe_is_not_a_crash() {
    let home = Home::seeded();
    let mut child = home
        .command(&["top", "--limit", "500", "--json", "--offline"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn check_reports_each_tool_and_exits_1_when_behind() {
    use std::os::unix::fs::PermissionsExt;
    let home = Home::seeded();
    assert_eq!(
        home.run(&["check", "--offline"]).2,
        0,
        "no tools, no problem"
    );
    let bin = home.0.path().join("bin");
    std::fs::create_dir(&bin).unwrap();
    let tool = |name: &str, script: &str| {
        let path = bin.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    tool("codex", "echo codex-cli 0.170.0");
    tool("claude", "echo '2.1.300 (Claude Code)' # claude-opus-5-6");
    let set = |file: &str, text: &str| {
        let path = home.0.path().join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    };
    set(".codex/config.toml", "model = \"gpt-6.3-astra\"");
    set(".claude/settings.json", r#"{"model":"claude-opus-5-6"}"#);
    let (out, err, code) = home.run(&["check", "--offline"]);
    assert_eq!((code, err.as_str()), (1, ""), "{out}");
    for part in [
        "Best for coding: GPT-6.3 Astra (OpenAI)",
        "after upgrading to 0.177.0 or later",
        "✗ Codex",
        "0.170.0 → 0.180.0",
        "codex update",
        "✓ Claude Code",
    ] {
        assert!(out.contains(part), "{part}\n{out}");
    }
    let (out, _, code) = home.run(&["check", "--json", "--offline"]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, &v["schema_version"]), (1, &1.into()));
    assert_eq!(v["tools"][1]["state"], "behind");
}
