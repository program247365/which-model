mod common;

use common::*;
use jiff::civil::date;
use which_model::board::Board;
use which_model::cache::Cache;
use which_model::sources::{Payload, ScoreSet};

fn seeded() -> (tempfile::TempDir, Cache) {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into());
    seed(&cache);
    (dir, cache)
}

#[test]
fn picks_the_expected_winner_and_names_what_is_close() {
    let (_d, cache) = seeded();
    let b = Board::load(&cache, now());
    let pick = b.coding.pick.as_ref().unwrap();
    assert_eq!(
        (pick.name.as_str(), pick.vendor.as_str()),
        ("GPT-6.3 Astra", "OpenAI")
    );
    assert_eq!(
        (pick.first_in, pick.scored_by, pick.voting_sources),
        (3, 4, 4)
    );
    assert_eq!(b.coding.close.len(), 1);
    assert_eq!(b.coding.close[0].name, "Claude Opus 5.6");
    assert_eq!(
        b.coding.close[0].pending,
        ["Arena WebDev", "Arena Agent (code)"]
    );
    let cursor = &b.coding.ranking[0].scores[0];
    assert!(cursor.source == "cursorbench" && cursor.assumed_margin);
    assert!(!b.coding.ranking[0].scores[1].assumed_margin);
    assert!(b.unmatched.is_empty());
}

fn age(cache: &Cache, id: &str, day: jiff::civil::Date) {
    let Some(Payload::Scores(s)) = cache.load(id).unwrap().payload else {
        panic!()
    };
    put(
        cache,
        id,
        Payload::Scores(ScoreSet {
            data_date: Some(day),
            ..s
        }),
    );
}

#[test]
fn a_stale_source_shows_but_does_not_vote() {
    let (_d, cache) = seeded();
    age(&cache, "cursorbench", date(2026, 11, 8)); // 45 days: still votes
    assert_eq!(
        Board::load(&cache, now())
            .coding
            .pick
            .unwrap()
            .voting_sources,
        4
    );
    age(&cache, "cursorbench", date(2026, 11, 7));
    let b = Board::load(&cache, now());
    assert_eq!(b.coding.pick.as_ref().unwrap().voting_sources, 3);
    let cell = &b.coding.ranking[0].scores[0];
    assert!(cell.source == "cursorbench" && !cell.votes);
    let health = b.sources.iter().find(|s| s.id == "cursorbench").unwrap();
    assert_eq!(health.votes, Some(false));
    assert!(health.note.as_ref().unwrap().contains("46 days old"));
}

#[test]
fn one_usable_source_means_no_pick() {
    let (_d, cache) = seeded();
    for id in ["cursorbench", "arena-webdev", "agent-duel"] {
        age(&cache, id, date(2026, 6, 1));
    }
    let b = Board::load(&cache, now());
    assert_eq!(b.coding.pick, None);
    assert!(b.coding.no_pick.as_ref().unwrap().contains("1 of 4"));
    let overall = b.overall(false);
    assert_eq!(overall.ranking[0].name, "Claude Opus 5.6");
    assert!(overall.ranking.len() > 20);
}

#[test]
fn limited_access_models_are_never_ranked() {
    let (_d, cache) = seeded();
    for id in ["cursorbench", "agent-duel", "eci"] {
        let Some(Payload::Scores(mut s)) = cache.load(id).unwrap().payload else {
            panic!()
        };
        let mut ada = row("GPT-Ada", 9999.0, 9998.0, 10000.0);
        ada.access = Some("Limited access".into());
        ada.org = Some("OpenAI".into());
        ada.released = Some(date(2026, 12, 21));
        s.rows.push(ada);
        put(&cache, id, Payload::Scores(s));
    }
    let b = Board::load(&cache, now());
    assert_eq!(b.coding.pick.as_ref().unwrap().name, "GPT-6.3 Astra");
    assert_eq!(b.coding.pick.as_ref().unwrap().first_in, 3);
    assert_ne!(b.overall(false).ranking[0].name, "GPT-Ada");
    assert!(b.too_new.iter().all(|r| r.name != "GPT-Ada"));
}

#[test]
fn a_brand_new_model_is_listed_apart() {
    let (_d, cache) = seeded();
    let Some(Payload::Models(mut m)) = cache.load("models-dev").unwrap().payload else {
        panic!()
    };
    let mut new = m.iter().find(|m| m.id == "grok-4.7").unwrap().clone();
    (new.id, new.name, new.released) = (
        "grok-4.8".into(),
        "Grok 4.8".into(),
        Some(date(2026, 12, 23)),
    );
    m.push(new);
    put(&cache, "models-dev", Payload::Models(m));
    let before = Board::load(&seeded().1, now()).coding;
    let b = Board::load(&cache, now());
    assert!(b
        .too_new
        .iter()
        .any(|r| r.name == "Grok 4.8" && r.scores.is_empty()));
    assert_eq!(b.coding.ranking.len(), before.ranking.len());
}

#[test]
fn unknown_names_are_reported() {
    let (_d, cache) = seeded();
    put(
        &cache,
        "agent-duel",
        scores(vec![row("Mystery 9", 1.0, 0.0, 2.0)]),
    );
    let b = Board::load(&cache, now());
    assert_eq!(b.unmatched, [("Mystery 9".to_string(), "Agent Duel")]);
}

#[test]
fn a_strong_model_no_catalog_lists_is_named_not_ranked() {
    let (_d, cache) = seeded();
    assert!(Board::load(&cache, now()).unlisted.is_empty());
    let Some(Payload::Models(mut m)) = cache.load("models-dev").unwrap().payload else {
        panic!()
    };
    m.retain(|m| m.id != "kimi-k3-2-flash");
    put(&cache, "models-dev", Payload::Models(m));
    let b = Board::load(&cache, now());
    assert_eq!(b.unlisted, ["kimi-k3-2-flash"]);
    assert!(b.coding.ranking.iter().all(|r| r.key != "kimi-k3-2-flash"));
}

#[test]
fn an_empty_cache_is_an_empty_board() {
    let dir = tempfile::tempdir().unwrap();
    let b = Board::load(&Cache::new(dir.path().into()), now());
    assert!(!b.has_data());
    assert!(b.coding.pick.is_none() && b.launches.is_empty());
}

#[test]
fn posts_become_launches_rumors_and_reports() {
    let (_d, cache) = seeded();
    let b = Board::load(&cache, now());
    let launches: Vec<_> = b.launches.iter().map(|l| l.models.len()).collect();
    assert_eq!(launches, [2, 1]);
    assert_eq!(b.rumors[0].name, "Grok 4.8");
    assert_eq!(b.reports(35).len(), 2);
    assert_eq!(b.reports(5).len(), 1);
}
