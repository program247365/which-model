//! A cache filled from the design's snapshot of 2026-12-23, so the binary and
//! the board can be tested without a network.
#![allow(dead_code)]

use jiff::{civil::date, Timestamp};
use std::collections::BTreeSet;
use which_model::cache::{Cache, Entry};
use which_model::names::key;
use which_model::rank::Score;
use which_model::sources::{self, CodexModel, Model, Payload, Post, ScoreRow, ScoreSet};

pub const NOW: &str = "2026-12-23T18:00:00Z";

pub fn now() -> Timestamp {
    NOW.parse().unwrap()
}

pub fn put(cache: &Cache, id: &str, payload: Payload) {
    let entry = Entry {
        fetched_at: Some("2026-12-23T17:48:00Z".parse().unwrap()),
        parsed_count: payload.count(),
        payload: Some(payload),
        ..Entry::new(now())
    };
    cache.store(id, &entry).unwrap();
}

pub fn row(name: &str, value: f64, low: f64, high: f64) -> ScoreRow {
    ScoreRow {
        name: name.into(),
        slug: None,
        effort: None,
        score: Score { value, low, high },
        cost: None,
        time: None,
        released: None,
        org: None,
        access: Some("API access".into()),
    }
}

pub fn post(title: &str, url: &str, at: &str, points: Option<u32>) -> Post {
    Post {
        title: title.into(),
        url: url.into(),
        at: format!("{at}T09:00:00Z").parse().unwrap(),
        summary: None,
        mentions: vec![],
        points,
        comments: points.map(|p| p / 2),
        discussion: points.map(|p| format!("https://news.ycombinator.com/item?id={p}")),
    }
}

pub fn scores(rows: Vec<ScoreRow>) -> Payload {
    Payload::Scores(ScoreSet {
        rows,
        data_date: Some(date(2026, 12, 21)),
    })
}

pub fn seed(cache: &Cache) {
    let text = include_str!("../../docs/superpowers/specs/2026-12-23-ranking-snapshot.json");
    let v: serde_json::Value = serde_json::from_str(text).unwrap();
    let mut keys = BTreeSet::new();
    for (theirs, ours) in [
        ("cursor", "cursorbench"),
        ("webdev", "arena-webdev"),
        ("agent_capability", "arena-agent"),
        ("duel", "agent-duel"),
        ("eci", "eci"),
    ] {
        let rows = v["sources"][theirs].as_object().unwrap();
        let rows = rows.iter().map(|(name, s)| {
            keys.insert(name.clone());
            let n = |i: usize| s[i].as_f64().unwrap();
            row(name, n(0), n(1), n(2))
        });
        put(cache, ours, scores(rows.collect()));
    }
    let fixture = include_bytes!("../fixtures/models_dev.json").to_vec();
    let Payload::Models(mut models) = sources::catalog::parse_models_dev(&[fixture]).unwrap()
    else {
        unreachable!()
    };
    let known: BTreeSet<String> = models.iter().map(|m| key(&m.id)).collect();
    models.extend(
        keys.into_iter()
            .filter(|k| !known.contains(&key(k)))
            .map(|k| Model {
                name: k.clone(),
                id: k,
                vendor: "Other".into(),
                released: Some(date(2026, 8, 1)),
                listed_at: None,
                input_price: None,
                output_price: None,
                context: None,
                general: true,
                open_weights: Some(false),
            }),
    );
    put(cache, "models-dev", Payload::Models(models));
    put(
        cache,
        "anthropic-news",
        Payload::Posts(vec![
            post(
                "Introducing Claude Opus 5.6 and Claude Sonnet 5.6",
                "https://www.anthropic.com/opus",
                "2026-12-21",
                None,
            ),
            post(
                "Updating our constitution",
                "https://www.anthropic.com/constitution",
                "2026-12-21",
                None,
            ),
        ]),
    );
    put(
        cache,
        "openai-news",
        Payload::Posts(vec![post(
            "Introducing GPT-6.3 Astra",
            "https://openai.com/index/astra",
            "2026-12-11",
            None,
        )]),
    );
    put(
        cache,
        "testingcatalog",
        Payload::Posts(vec![post(
            "Grok 4.8 teaser hints at a release date",
            "https://www.testingcatalog.com/grok",
            "2026-12-05",
            None,
        )]),
    );
    put(
        cache,
        "hacker-news",
        Payload::Posts(vec![
            post(
                "GPT-6.3 Astra is a beast at video creation",
                "https://example.com/beast",
                "2026-12-15",
                Some(953),
            ),
            post(
                "Opus 5.6 blocks any research in number theory",
                "https://example.com/numbers",
                "2026-12-21",
                Some(718),
            ),
        ]),
    );
    put(cache, "claude-code-npm", Payload::Latest("2.1.300".into()));
    put(cache, "codex-npm", Payload::Latest("0.180.0".into()));
    let codex = |slug: &str, min: &str| CodexModel {
        slug: slug.into(),
        min_version: min.into(),
    };
    put(
        cache,
        "codex-models",
        Payload::CodexModels(vec![
            codex("gpt-6.3-astra", "0.177.0"),
            codex("gpt-6.2-astra", "0.166.0"),
            codex("gpt-6-astra", "0.153.0"),
        ]),
    );
}
