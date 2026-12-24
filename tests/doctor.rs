mod common;

use common::*;
use which_model::board::Board;
use which_model::cache::{Cache, Entry};
use which_model::doctor::{examine, record_first_seen};
use which_model::sources::{Payload, ALL};

fn seeded() -> (tempfile::TempDir, Cache) {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into());
    seed(&cache);
    for s in &ALL {
        if cache.load(s.id).is_none() {
            put(&cache, s.id, Payload::Posts(vec![]));
        }
    }
    (dir, cache)
}

#[test]
fn healthy_sources_exit_0() {
    let (_d, cache) = seeded();
    let r = examine(&cache, &Board::load(&cache, now()));
    assert!(r.failing.is_empty(), "{:?}", r.failing);
    assert_eq!(r.exit_code(), 0);
}

#[test]
fn failing_source_exits_1() {
    let (_d, cache) = seeded();
    let mut e: Entry = cache.load("metr").unwrap();
    e.error = Some("HTTP 503".into());
    cache.store("metr", &e).unwrap();
    let r = examine(&cache, &Board::load(&cache, now()));
    assert_eq!((r.failing.clone(), r.exit_code()), (vec!["METR"], 1));
}

#[test]
fn lists_unmatched_names() {
    let (_d, cache) = seeded();
    put(
        &cache,
        "agent-duel",
        scores(vec![row("Mystery 9", 1.0, 0.0, 2.0)]),
    );
    let r = examine(&cache, &Board::load(&cache, now()));
    assert_eq!(r.unmatched, [("Mystery 9".to_string(), "Agent Duel")]);
}

#[test]
fn lead_time_is_release_minus_first_mention() {
    let (_d, cache) = seeded();
    let tc = |title: &str, day: &str| post(title, &format!("https://tc.com/{day}"), day, None);
    let first = vec![
        tc("Early outputs: Claude Opus 5.6 on Arena", "2026-11-25"),
        tc("Claude Opus 5.6 is here", "2026-12-22"),
        tc("GPT-6.3 Astra is out", "2026-12-12"),
    ];
    put(&cache, "testingcatalog", Payload::Posts(first));
    record_first_seen(&cache, &Board::load(&cache, now())).unwrap();
    // The feed has moved on, and the record remembers.
    put(
        &cache,
        "testingcatalog",
        Payload::Posts(vec![tc("Opus 5.6 tips", "2026-12-23")]),
    );
    record_first_seen(&cache, &Board::load(&cache, now())).unwrap();
    let r = examine(&cache, &Board::load(&cache, now()));
    let opus = r
        .leads
        .iter()
        .find(|l| l.model == "Claude Opus 5.6")
        .unwrap();
    assert_eq!(opus.days_early, [("TestingCatalog".to_string(), 26)]);
    // Named only after its release: no lead to report.
    assert!(
        r.leads.iter().all(|l| l.model != "GPT-6.3 Astra"),
        "{:?}",
        r.leads
    );
}
