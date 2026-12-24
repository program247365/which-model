//! Everything the app knows, worked out from the cache. Pure: the same cache
//! and clock always give the same board.

use crate::cache::Cache;
use crate::catalog::{Catalog, Known, Lab};
use crate::names::key;
use crate::rank::{self, Pair, Score, Table};
use crate::signals::{self, Item, Launch, Outlet, Report, Rumor};
use crate::sources::{Payload, Post, Role, ScoreRow, Source, Trend, ALL};
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Cell {
    pub source: &'static str,
    pub title: &'static str,
    pub score: Score,
    pub effort: Option<String>,
    pub cost_per_task: Option<String>,
    pub time_per_task: Option<String>,
    /// The error range is this app's assumption, not the source's.
    pub assumed_margin: bool,
    /// Too old to vote, or not a coding test.
    pub votes: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    pub key: String,
    pub id: String,
    pub name: String,
    pub vendor: String,
    pub released: Option<Date>,
    /// Ranked models that beat it, when it is ranked.
    pub lost: usize,
    pub coding_sources: usize,
    pub scores: Vec<Cell>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Close {
    pub key: String,
    pub name: String,
    /// Voting sources that haven't scored it yet.
    pub pending: Vec<&'static str>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Pick {
    pub key: String,
    pub name: String,
    pub vendor: String,
    pub released: Option<Date>,
    /// Voting sources in which it has the highest score of the ranked models.
    pub first_in: usize,
    pub scored_by: usize,
    pub voting_sources: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Standings {
    pub pick: Option<Pick>,
    /// Why there is no pick.
    pub no_pick: Option<String>,
    pub close: Vec<Close>,
    pub ranking: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Health {
    pub id: &'static str,
    pub title: &'static str,
    pub fetched_at: Option<Timestamp>,
    pub error: Option<String>,
    pub data_date: Option<Date>,
    pub rows: usize,
    /// `None` for sources that never vote.
    pub votes: Option<bool>,
    pub note: Option<String>,
}

/// A test that runs coding agents, with the best result per model.
struct CodingSource {
    source: &'static Source,
    best: BTreeMap<String, ScoreRow>,
    votes: bool,
}

impl CodingSource {
    fn table(&self) -> Table {
        self.best
            .iter()
            .map(|(k, r)| (k.clone(), r.score))
            .collect()
    }
}

pub struct Board {
    pub now: Timestamp,
    pub catalog: Catalog,
    pub coding: Standings,
    pub too_new: Vec<Row>,
    pub launches: Vec<Launch>,
    pub rumors: Vec<Rumor>,
    pub trending: Vec<Trend>,
    pub sources: Vec<Health>,
    /// Scored names that no catalog knows, with the source that used them.
    pub unmatched: Vec<(String, &'static str)>,
    /// The unmatched names that would rank in the top ten. Without a catalog
    /// entry, nothing shows that they are released.
    pub unlisted: Vec<String>,
    tests: Vec<CodingSource>,
    eci: BTreeMap<String, ScoreRow>,
    eci_votes: bool,
    posts: Vec<(Outlet, Post)>,
    in_binary: Vec<(String, Timestamp)>,
}

/// Ids found in an installed Claude Code that weren't in any catalog, with
/// when they were first seen.
pub const BINARY_IDS: &str = "binary-ids";

const STALE_DAYS: i64 = 45;
const TOO_NEW_DAYS: i64 = 30;

fn age_in_days(date: Date, now: Timestamp) -> i64 {
    let today = now.to_zoned_datetime(TimeZone::UTC).date();
    today.duration_since(date).as_hours() / 24
}

/// Open to anyone with an API key or the weights, and actually released.
pub fn is_available(m: &Known, now: Timestamp) -> bool {
    let closed = ["Limited access", "Unreleased", "Hosted access (no API)"];
    let rumored = m.only_listed && m.lab.is_some();
    !rumored
        && m.access.as_deref().is_none_or(|a| !closed.contains(&a))
        && m.released.is_none_or(|d| age_in_days(d, now) >= 0)
}

/// Sources list a model once per effort level. Its best level stands for it.
fn best_per_model(rows: Vec<ScoreRow>) -> BTreeMap<String, ScoreRow> {
    let mut best: BTreeMap<String, ScoreRow> = BTreeMap::new();
    for row in rows {
        let key = row.key();
        if best
            .get(&key)
            .is_none_or(|b| row.score.value > b.score.value)
        {
            best.insert(key, row);
        }
    }
    best
}

impl Board {
    pub fn load(cache: &Cache, now: Timestamp) -> Board {
        let mut sources = Vec::new();
        let (mut tests, mut posts) = (Vec::new(), Vec::new());
        let (mut makers, mut marketplace) = (Vec::new(), Vec::new());
        let (mut trending, mut eci, mut eci_votes) = (Vec::new(), BTreeMap::new(), false);

        for source in &ALL {
            let entry = cache.load(source.id);
            let mut health = Health {
                id: source.id,
                title: source.title,
                fetched_at: entry.as_ref().and_then(|e| e.fetched_at),
                error: entry.as_ref().and_then(|e| e.error.clone()),
                data_date: None,
                rows: entry.as_ref().map_or(0, |e| e.parsed_count),
                votes: matches!(source.role, Role::Coding | Role::Overall).then_some(false),
                note: None,
            };
            match (source.role, entry.and_then(|e| e.payload)) {
                (Role::Coding | Role::Overall, Some(Payload::Scores(set))) => {
                    let age = set.data_date.map(|d| age_in_days(d, now));
                    let votes = age.is_some_and(|days| days <= STALE_DAYS);
                    health.data_date = set.data_date;
                    health.votes = Some(votes);
                    health.note = match age {
                        _ if votes => None,
                        Some(days) => Some(format!("data is {days} days old, so it doesn't vote")),
                        None => Some("no data date, so it doesn't vote".to_string()),
                    };
                    let best = best_per_model(set.rows);
                    if source.role == Role::Overall {
                        (eci, eci_votes) = (best, votes);
                    } else {
                        tests.push(CodingSource {
                            source,
                            best,
                            votes,
                        });
                    }
                }
                (Role::Makers, Some(Payload::Models(m))) => makers = m,
                (Role::Marketplace, Some(Payload::Models(m))) => marketplace = m,
                (Role::Trending, Some(Payload::Trending(t))) => trending = t,
                (Role::Posts(outlet), Some(Payload::Posts(p))) => {
                    posts.extend(p.into_iter().map(|p| (outlet, p)));
                }
                _ => {}
            }
            sources.push(health);
        }

        let eci_rows: Vec<ScoreRow> = eci.values().cloned().collect();
        let in_binary: BTreeMap<String, Timestamp> =
            cache.read_state(BINARY_IDS).unwrap_or_default();
        let mut board = Board {
            now,
            catalog: Catalog::build(&makers, &marketplace, &eci_rows),
            coding: Standings::default(),
            too_new: Vec::new(),
            launches: Vec::new(),
            rumors: Vec::new(),
            trending,
            sources,
            unmatched: Vec::new(),
            unlisted: Vec::new(),
            tests,
            eci,
            eci_votes,
            posts,
            in_binary: in_binary.into_iter().collect(),
        };
        board.coding = board.standings(false);
        board.too_new = board.find_too_new();
        board.unmatched = board
            .tests
            .iter()
            .flat_map(|t| t.best.iter().map(|(key, row)| (t.source.title, key, row)))
            .filter(|(_, key, _)| board.catalog.get(key).is_none())
            .map(|(title, _, row)| (row.name.clone(), title))
            .collect();
        board.unlisted = board.find_unlisted();
        let items = board.items();
        // Both read through a thousand titles, and this is all the user waits for.
        let (launches, rumors) = std::thread::scope(|s| {
            let launches = s.spawn(|| signals::launches(&items, &board.catalog));
            let rumors = signals::rumors(&items, &board.catalog, &board.in_binary, now);
            (launches.join().expect("no panic in launches"), rumors)
        });
        (board.launches, board.rumors) = (launches, rumors);
        board
    }

    /// Whether anything at all has been fetched.
    pub fn has_data(&self) -> bool {
        self.sources.iter().any(|s| s.fetched_at.is_some())
    }

    fn items(&self) -> Vec<Item<'_>> {
        self.posts
            .iter()
            .map(|(outlet, post)| Item {
                outlet: *outlet,
                post,
            })
            .collect()
    }

    pub fn reports(&self, days: i64) -> Vec<Report> {
        signals::reports(&self.items(), &self.catalog, self.now, days)
    }

    /// Reports on one model, most discussed first.
    pub fn reports_on(&self, key: &str, days: i64) -> Vec<Report> {
        let mut reports = self.reports(days);
        reports.retain(|r| r.models.iter().any(|m| m.key == key));
        reports.sort_by(|a, b| b.points.cmp(&a.points).then(b.at.cmp(&a.at)));
        reports
    }

    pub fn launch_of(&self, key: &str) -> Option<&Launch> {
        let names = |l: &&Launch| l.models.iter().any(|m| m.key == key);
        self.launches.iter().find(names)
    }

    /// How many coding tests have a vote today.
    pub fn voting_tests(&self) -> usize {
        self.voting().len()
    }

    /// Every sighting of a tracked lab's model by a source that can beat the lab
    /// to it: model key, source, time.
    pub fn first_mentions(&self) -> Vec<(String, &'static str, Timestamp)> {
        let mut found = signals::mentions(&self.items(), &self.catalog);
        for m in self.catalog.iter().filter(|m| m.lab.is_some()) {
            if let Some(at) = m.listed_at {
                found.push((m.key.clone(), "OpenRouter", at));
            }
        }
        for (id, at) in &self.in_binary {
            found.push((key(id), "Claude Code binary", *at));
        }
        found
    }

    /// Every post from the labs, launches or not, newest first.
    pub fn lab_posts(&self) -> Vec<(Lab, &Post)> {
        let mut posts: Vec<_> = self
            .posts
            .iter()
            .filter_map(|(outlet, post)| match outlet {
                Outlet::LabNews(lab) | Outlet::LabNotes(lab) => Some((*lab, post)),
                _ => None,
            })
            .collect();
        posts.sort_by_key(|(_, p)| std::cmp::Reverse(p.at));
        posts
    }

    fn voting(&self) -> Vec<&CodingSource> {
        self.tests.iter().filter(|t| t.votes).collect()
    }

    fn eci_table(&self) -> Table {
        if !self.eci_votes {
            return Table::new();
        }
        self.eci.iter().map(|(k, r)| (k.clone(), r.score)).collect()
    }

    /// How two models did against each other. `None`: no test ran both.
    pub fn compare(&self, a: &str, b: &str) -> Option<Pair> {
        let tables: Vec<Table> = self.voting().iter().map(|t| t.table()).collect();
        rank::compare(&tables.iter().collect::<Vec<_>>(), &self.eci_table(), a, b)
    }

    /// The best coding agent, among all models or only those with open weights.
    pub fn standings(&self, open_only: bool) -> Standings {
        let voting = self.voting();
        if voting.len() < 2 {
            return Standings {
                no_pick: Some(format!(
                    "only {} of {} coding tests have usable data, and a pick needs two",
                    voting.len(),
                    ALL.iter().filter(|s| s.role == Role::Coding).count()
                )),
                ..Standings::default()
            };
        }
        let tables: Vec<Table> = voting.iter().map(|t| t.table()).collect();
        let result = rank::rank(
            &tables.iter().collect::<Vec<_>>(),
            &self.eci_table(),
            |key| self.is_candidate(key, open_only),
        );
        let ranking: Vec<Row> = result
            .ranked
            .iter()
            .filter_map(|r| {
                let mut row = self.row(self.catalog.get(&r.key)?);
                row.lost = r.lost;
                Some(row)
            })
            .collect();
        let pick = ranking.first().map(|row| {
            let score = |t: &Table, key: &str| t.get(key).map(|s| s.value);
            let is_first = |t: &&Table| {
                let mine = score(t, &row.key);
                mine.is_some() && ranking.iter().all(|other| score(t, &other.key) <= mine)
            };
            Pick {
                key: row.key.clone(),
                name: row.name.clone(),
                vendor: row.vendor.clone(),
                released: row.released,
                first_in: tables.iter().filter(is_first).count(),
                scored_by: row.coding_sources,
                voting_sources: voting.len(),
            }
        });
        let close = result
            .close
            .iter()
            .filter_map(|key| {
                Some(Close {
                    key: key.clone(),
                    name: self.catalog.get(key)?.name.clone(),
                    pending: voting
                        .iter()
                        .filter(|t| !t.best.contains_key(key))
                        .map(|t| t.source.title)
                        .collect(),
                })
            })
            .collect();
        Standings {
            no_pick: pick
                .is_none()
                .then(|| "no model has been scored by two coding tests".to_string()),
            pick,
            close,
            ranking,
        }
    }

    /// The order by Epoch's overall index alone.
    pub fn overall(&self, open_only: bool) -> Standings {
        let mut ranking: Vec<Row> = self
            .eci
            .keys()
            .filter(|key| self.is_candidate(key, open_only))
            .filter_map(|key| Some(self.row(self.catalog.get(key)?)))
            .collect();
        let eci = |key: &str| self.eci[key].score;
        ranking.sort_by(|a, b| {
            let by_score = eci(&b.key).value.total_cmp(&eci(&a.key).value);
            by_score.then(a.key.cmp(&b.key))
        });
        let Some((best, rest)) = ranking.split_first() else {
            return Standings {
                no_pick: Some("the overall index has no data yet".to_string()),
                ..Standings::default()
            };
        };
        let close = rest
            .iter()
            .filter(|r| eci(&r.key).high >= eci(&best.key).low)
            .map(|r| Close {
                key: r.key.clone(),
                name: r.name.clone(),
                pending: Vec::new(),
            })
            .collect();
        let pick = Pick {
            key: best.key.clone(),
            name: best.name.clone(),
            vendor: best.vendor.clone(),
            released: best.released,
            first_in: 1,
            scored_by: 1,
            voting_sources: 1,
        };
        Standings {
            pick: Some(pick),
            no_pick: None,
            close,
            ranking,
        }
    }

    fn is_candidate(&self, key: &str, open_only: bool) -> bool {
        self.catalog.get(key).is_some_and(|m| {
            is_available(m, self.now) && (!open_only || m.open_weights == Some(true))
        })
    }

    pub fn row(&self, m: &Known) -> Row {
        let cell = |source: &'static Source, r: &ScoreRow, votes: bool| Cell {
            source: source.id,
            title: source.title,
            score: r.score,
            effort: r.effort.clone(),
            cost_per_task: r.cost.clone(),
            time_per_task: r.time.clone(),
            assumed_margin: source.id == "cursorbench",
            votes,
        };
        let coding = self
            .tests
            .iter()
            .filter_map(|t| Some(cell(t.source, t.best.get(&m.key)?, t.votes)));
        let overall = ALL
            .iter()
            .find(|s| s.role == Role::Overall)
            .and_then(|s| Some(cell(s, self.eci.get(&m.key)?, self.eci_votes)));
        Row {
            key: m.key.clone(),
            id: m.id.clone(),
            name: m.name.clone(),
            vendor: m.vendor.clone(),
            released: m.released,
            lost: 0,
            coding_sources: self
                .voting()
                .iter()
                .filter(|t| t.best.contains_key(&m.key))
                .count(),
            scores: coding.chain(overall).collect(),
        }
    }

    fn find_unlisted(&self) -> Vec<String> {
        let voting = self.voting();
        let tables: Vec<Table> = voting.iter().map(|t| t.table()).collect();
        let result = rank::rank(
            &tables.iter().collect::<Vec<_>>(),
            &self.eci_table(),
            |key| self.catalog.get(key).is_none() || self.is_candidate(key, false),
        );
        let name = |key: &str| {
            voting
                .iter()
                .find_map(|t| Some(t.best.get(key)?.name.clone()))
        };
        result
            .ranked
            .iter()
            .take(10)
            .filter(|r| self.catalog.get(&r.key).is_none())
            .filter_map(|r| name(&r.key))
            .collect()
    }

    fn find_too_new(&self) -> Vec<Row> {
        let ranked: BTreeSet<&str> = self.coding.ranking.iter().map(|r| r.key.as_str()).collect();
        let mut rows: Vec<Row> = self
            .catalog
            .iter()
            .filter(|m| m.lab.is_some() && m.general && is_available(m, self.now))
            .filter(|m| {
                m.released
                    .is_some_and(|d| age_in_days(d, self.now) <= TOO_NEW_DAYS)
            })
            .filter(|m| !ranked.contains(m.key.as_str()))
            .map(|m| self.row(m))
            .filter(|r| r.coding_sources < 2)
            .collect();
        rows.sort_by(|a, b| b.released.cmp(&a.released).then(a.name.cmp(&b.name)));
        rows
    }
}
