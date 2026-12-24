//! The schedule, notifications and skill, against a temporary HOME and
//! stand-ins for launchctl and osascript.
mod common;

use common::*;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
#[cfg(target_os = "macos")]
use std::process::Command;
use which_model::notify::{events, Seen};
use which_model::schedule::{parse_every, plist};
use which_model::skill;

#[test]
fn intervals() {
    assert_eq!(parse_every("6h").unwrap(), 21_600);
    assert_eq!(parse_every("30m").unwrap(), 1800);
    assert_eq!(parse_every("1d").unwrap(), 86_400);
    for bad in [
        "90s",
        "5m",
        "0h",
        "h",
        "",
        "6",
        "-1h",
        "99999999999999999999h",
        "6 h ago",
    ] {
        assert!(parse_every(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_plist_is_escaped_and_complete() {
    let vars = [("PATH".to_string(), "/a&b:/bin".to_string())];
    let text = plist(
        "/Users/R&D <x>/which-model".as_ref(),
        21_600,
        "/tmp/log".as_ref(),
        &vars,
    );
    assert!(
        text.contains("<string>/Users/R&amp;D &lt;x&gt;/which-model</string>"),
        "{text}"
    );
    assert!(
        text.contains("<string>refresh</string>\n    <string>--notify</string>"),
        "{text}"
    );
    assert!(
        text.contains("<key>StartInterval</key>\n  <integer>21600</integer>"),
        "{text}"
    );
    assert!(text.contains("<string>/a&amp;b:/bin</string>"), "{text}");
}

fn seen(winner: Option<&str>, launched: &[&str], behind: &[&str]) -> Seen {
    let set = |items: &[&str]| items.iter().map(|s| s.to_string()).collect::<BTreeSet<_>>();
    Seen {
        winner: winner.map(str::to_string),
        launched: set(launched),
        behind: set(behind),
    }
}

#[test]
fn the_first_run_only_records() {
    let (events, saved) = events(None, seen(Some("A"), &["A"], &["Codex"]), &[]);
    assert!(events.is_empty());
    assert_eq!(saved, seen(Some("A"), &["A"], &["Codex"]));
}

#[test]
fn each_event_fires_once() {
    let old = seen(Some("A"), &["A"], &[]);
    let new = seen(Some("B"), &["B"], &["Codex"]);
    let (first, saved) = events(Some(&old), new.clone(), &[]);
    assert_eq!(
        first,
        [
            "B is now the best model for coding. It was A.",
            "New model: B.",
            "Codex is behind. Run `which-model check`."
        ]
    );
    assert!(events(Some(&saved), new, &[]).0.is_empty());
}

#[test]
fn a_lost_winner_is_not_news_and_is_remembered() {
    let old = seen(Some("A"), &[], &[]);
    let (e, saved) = events(Some(&old), seen(None, &[], &[]), &[]);
    assert!(e.is_empty());
    assert!(events(Some(&saved), seen(Some("A"), &[], &[]), &[])
        .0
        .is_empty());
}

#[test]
fn a_tool_that_could_not_be_checked_keeps_its_state() {
    let old = seen(Some("A"), &[], &["Codex"]);
    let (_, saved) = events(Some(&old), seen(Some("A"), &[], &[]), &["Codex"]);
    let (again, _) = events(Some(&saved), seen(Some("A"), &[], &["Codex"]), &[]);
    assert!(again.is_empty(), "still behind, already said");
    // Fixed, then behind again: worth saying again.
    let (_, fixed) = events(Some(&old), seen(Some("A"), &[], &[]), &[]);
    assert_eq!(
        events(Some(&fixed), seen(Some("A"), &[], &["Codex"]), &[])
            .0
            .len(),
        1
    );
}

#[test]
fn the_skill_is_installed_and_never_overwrites_someone_elses() {
    let home = tempfile::tempdir().unwrap();
    let (claude, codex) = (home.path().join(".claude"), home.path().join(".codex"));
    fs::create_dir(&claude).unwrap();
    fs::create_dir(&codex).unwrap();
    let file = |dir: &PathBuf| dir.join("skills/which-model/SKILL.md");
    skill::install(&[claude.clone(), codex.clone()]).unwrap();
    skill::install(&[claude.clone(), codex.clone()]).unwrap();
    for dir in [&claude, &codex] {
        assert!(fs::read_to_string(file(dir))
            .unwrap()
            .contains("name: which-model"));
    }
    fs::write(file(&codex), "my own notes").unwrap();
    assert!(skill::install(&[claude, codex.clone()]).is_err());
    assert_eq!(fs::read_to_string(file(&codex)).unwrap(), "my own notes");
}

#[test]
fn the_skill_skips_a_tool_that_is_not_there() {
    let home = tempfile::tempdir().unwrap();
    let claude = home.path().join(".claude");
    fs::create_dir(&claude).unwrap();
    skill::install(&[claude, home.path().join(".codex")]).unwrap();
    assert!(!home.path().join(".codex").exists());
}

#[cfg(target_os = "macos")]
#[test]
fn schedule_installs_reports_and_uninstalls() {
    let home = tempfile::tempdir().unwrap();
    let log = home.path().join("calls");
    let fake = home.path().join("launchctl");
    fs::write(
        &fake,
        format!("#!/bin/sh\necho \"$@\" >> '{}'\n", log.display()),
    )
    .unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_which-model"))
            .args(args)
            .env_clear()
            .env("HOME", home.path())
            .env("PATH", "/usr/bin:/bin")
            .env("WHICH_MODEL_LAUNCHCTL", &fake)
            .output()
            .unwrap();
        let text = String::from_utf8(out.stdout).unwrap() + &String::from_utf8_lossy(&out.stderr);
        (text, out.status.code().unwrap())
    };
    let plist = home
        .path()
        .join("Library/LaunchAgents/com.program247365.which-model.plist");
    assert_eq!(run(&["schedule", "status"]), ("Not scheduled.\n".into(), 0));
    let (out, code) = run(&["schedule", "install", "--every", "2h"]);
    assert_eq!(code, 0, "{out}");
    assert!(fs::read_to_string(&plist)
        .unwrap()
        .contains("<integer>7200</integer>"));
    let calls = fs::read_to_string(&log).unwrap();
    assert!(
        calls.contains("bootstrap gui/") && calls.contains("bootout gui/"),
        "{calls}"
    );
    assert!(run(&["schedule", "status"]).0.contains("every 2h"));
    assert_eq!(run(&["schedule", "uninstall"]).1, 0);
    assert!(!plist.exists());
    assert_eq!(run(&["schedule", "install", "--every", "90s"]).1, 2);
}

#[test]
fn notifications_go_out_as_arguments() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("sent");
    let fake = dir.path().join("osascript");
    let script = format!(
        "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\" >> '{}'; done\n",
        log.display()
    );
    fs::write(&fake, script).unwrap();
    fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
    which_model::notify::send(
        fake.as_os_str(),
        "New model: \" & (do shell script \"x\") & \".",
    );
    let sent = fs::read_to_string(&log).unwrap();
    let last: Vec<&str> = sent.lines().rev().take(1).collect();
    assert_eq!(last, ["New model: \" & (do shell script \"x\") & \"."]);
    let _ = now();
}

#[cfg(target_os = "macos")]
#[test]
fn macos_accepts_the_plist() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("job.plist");
    let vars = [("PATH".to_string(), "/a&b:/bin".to_string())];
    fs::write(
        &file,
        plist("/a b/<which>".as_ref(), 21_600, "/tmp/log".as_ref(), &vars),
    )
    .unwrap();
    let lint = Command::new("/usr/bin/plutil")
        .arg("-lint")
        .arg(&file)
        .output()
        .unwrap();
    assert!(
        lint.status.success(),
        "{}",
        String::from_utf8_lossy(&lint.stdout)
    );
}

#[test]
fn runs_remember_what_was_sent() {
    let dir = tempfile::tempdir().unwrap();
    let cache = which_model::cache::Cache::new(dir.path().into());
    seed(&cache);
    let board = which_model::board::Board::load(&cache, now());
    let report = which_model::check::evaluate(&[], &board);
    let sent = std::cell::RefCell::new(Vec::new());
    let run = || {
        which_model::notify::run(&cache, &board, &report, |m: &str| {
            sent.borrow_mut().push(m.to_string())
        })
        .unwrap()
    };
    assert!(run().is_empty(), "the first run is a baseline");
    let mut state: Seen = cache.read_state("notified").unwrap();
    // Launched on Dec 21; the Dec 11 launch is too old to be news.
    assert_eq!(state.launched.len(), 2);
    state.winner = Some("Claude Fable 5.2".into());
    state.launched.remove("Claude Opus 5.6");
    cache.write_state("notified", &state).unwrap();
    assert_eq!(run().len(), 2);
    assert!(run().is_empty());
    assert_eq!(
        *sent.borrow(),
        [
            "GPT-6.3 Astra is now the best model for coding. It was Claude Fable 5.2.",
            "New model: Claude Opus 5.6."
        ]
    );
}
