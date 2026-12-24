//! Launches, rumors and hands-on reports: posts sorted by what they tell you.
//! None of them affect the ranking.

use crate::catalog::{Catalog, Known, Lab};
use crate::names::{find_models, find_unknown, is_newer_than_known, key};
use crate::sources::Post;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use serde::Serialize;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum Outlet {
    LabNews(Lab),
    LabNotes(Lab),
    TestingCatalog,
    HackerNews,
    Writer(&'static str),
}

#[derive(Clone, Copy, Debug)]
pub struct Item<'a> {
    pub outlet: Outlet,
    pub post: &'a Post,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Named {
    pub key: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Launch {
    pub date: Date,
    pub lab: Lab,
    pub models: Vec<Named>,
    pub title: String,
    pub url: String,
    pub summary: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Stage {
    Rumor,
    Listed,
    Released,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Rumor {
    pub key: String,
    pub name: String,
    pub lab: Lab,
    pub stage: Stage,
    pub first_at: Timestamp,
    pub first_source: String,
    pub title: String,
    pub url: String,
    pub latest_at: Timestamp,
    pub posts: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Report {
    pub at: Timestamp,
    pub models: Vec<Named>,
    pub title: String,
    pub source: String,
    pub url: String,
    pub points: Option<u32>,
    pub comments: Option<u32>,
    pub discussion: Option<String>,
}

fn day_start(date: Date) -> Option<Timestamp> {
    Some(date.to_zoned_datetime(TimeZone::UTC).ok()?.timestamp())
}

fn utc_date(at: Timestamp) -> Date {
    at.to_zoned_datetime(TimeZone::UTC).date()
}

fn days_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_second() - from.as_second()).div_euclid(86_400)
}

fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    host.strip_prefix("www.").unwrap_or(host)
}

fn is_lab_site(url: &str) -> bool {
    const SITES: [&str; 8] = [
        "openai.com",
        "chatgpt.com",
        "anthropic.com",
        "claude.com",
        "claude.ai",
        "x.ai",
        "spacexsi.com",
        "mistral.ai",
    ];
    let host = host(url);
    host.contains("google")
        || SITES
            .iter()
            .any(|s| host == *s || host.ends_with(&format!(".{s}")))
}

/// Whether a post is dated close enough to a release to be its announcement.
/// Labs name their models in customer stories for months afterwards.
fn announces(item: &Item, released: Date) -> bool {
    let posted = utc_date(item.post.at);
    if item.outlet == Outlet::LabNotes(Lab::Xai) {
        // These notes are dated only by month.
        return posted.first_of_month() == released.first_of_month();
    }
    let days = posted.duration_since(released).as_hours() / 24;
    (-3..=14).contains(&days)
}

fn reads_like_an_announcement(title: &str, name: &str) -> bool {
    const OPENERS: [&str; 5] = [
        "introducing ",
        "announcing ",
        "we’ve launched ",
        "we've launched ",
        "meet ",
    ];
    let title = title.to_lowercase();
    let name = name.to_lowercase();
    let name = name.strip_prefix("claude ").unwrap_or(&name);
    OPENERS.iter().any(|o| title.starts_with(o))
        || title
            .strip_prefix("claude ")
            .unwrap_or(&title)
            .starts_with(name)
}

/// A marketplace listing says nothing about a release. The lab's own post does.
fn is_announced(m: &Known, item: &Item) -> bool {
    m.only_listed && m.general && reads_like_an_announcement(&item.post.title, &m.name)
}

/// One row per launch post, newest first. Each model appears once, under the
/// post that best announces it.
pub fn launches(items: &[Item], catalog: &Catalog) -> Vec<Launch> {
    struct Pick<'a> {
        rank: (bool, bool, Timestamp),
        date: Date,
        lab: Lab,
        named: Named,
        post: &'a Post,
    }
    let mut best: BTreeMap<String, Pick> = BTreeMap::new();
    for item in items {
        let (Outlet::LabNews(lab) | Outlet::LabNotes(lab)) = item.outlet else {
            continue;
        };
        let post = item.post;
        let in_text = find_models(&post.title, catalog)
            .into_iter()
            .chain(find_models(&post.url, catalog));
        let known = in_text.filter_map(|key| {
            let m = catalog.get(&key)?;
            let released = if is_announced(m, item) {
                utc_date(item.post.at)
            } else {
                m.released?
            };
            (m.lab == Some(lab) && m.general && announces(item, released))
                .then(|| (m.key.clone(), m.name.clone(), released))
        });
        let new = find_unknown(&post.title, catalog)
            .into_iter()
            .filter(|c| c.lab == lab && reads_like_an_announcement(&post.title, &c.name))
            .map(|c| (c.key, c.name, utc_date(post.at)));
        for (key, name, date) in known.chain(new) {
            let rank = (
                matches!(item.outlet, Outlet::LabNotes(_)),
                !reads_like_an_announcement(&post.title, &name),
                post.at,
            );
            if best.get(&key).is_none_or(|b| rank < b.rank) {
                let named = Named {
                    key: key.clone(),
                    name,
                };
                best.insert(
                    key,
                    Pick {
                        rank,
                        date,
                        lab,
                        named,
                        post,
                    },
                );
            }
        }
    }
    let mut rows: Vec<Launch> = Vec::new();
    for pick in best.into_values() {
        // Changelog entries of one day share a link but not a title.
        let same = |l: &&mut Launch| l.url == pick.post.url && l.title == pick.post.title;
        match rows.iter_mut().find(same) {
            Some(row) => {
                row.models.push(pick.named);
                row.date = row.date.max(pick.date);
            }
            None => rows.push(Launch {
                date: pick.date,
                lab: pick.lab,
                models: vec![pick.named],
                title: pick.post.title.clone(),
                url: pick.post.url.clone(),
                summary: pick.post.summary.clone(),
            }),
        }
    }
    rows.sort_by(|a, b| b.date.cmp(&a.date).then(a.title.cmp(&b.title)));
    rows
}

const RUMOR_DAYS: i64 = 60;
const RELEASED_DAYS: i64 = 7;

/// Models people are talking about before their lab does.
/// `in_binaries`: model ids found in an installed tool that no catalog has.
pub fn rumors(
    items: &[Item],
    catalog: &Catalog,
    in_binaries: &[(String, Timestamp)],
    now: Timestamp,
) -> Vec<Rumor> {
    let mut groups: BTreeMap<String, Rumor> = BTreeMap::new();
    let mut add = |sighting: Rumor| match groups.get_mut(&sighting.key) {
        None => {
            groups.insert(sighting.key.clone(), sighting);
        }
        Some(group) => {
            group.stage = group.stage.max(sighting.stage);
            group.posts += sighting.posts;
            group.latest_at = group.latest_at.max(sighting.latest_at);
            if sighting.first_at < group.first_at {
                group.first_at = sighting.first_at;
                group.first_source = sighting.first_source;
                group.title = sighting.title;
                group.url = sighting.url;
            }
        }
    };

    let mut confirmed: BTreeSet<String> = BTreeSet::new();
    for item in items {
        let post = item.post;
        let source = match item.outlet {
            Outlet::TestingCatalog => "TestingCatalog",
            Outlet::HackerNews if !is_lab_site(&post.url) => "Hacker News",
            Outlet::Writer(_) => continue,
            // The lab itself, or a story linking to it.
            _ => {
                confirmed.extend(
                    find_unknown(&post.title, catalog)
                        .into_iter()
                        .map(|c| c.key),
                );
                confirmed.extend(
                    find_models(&post.title, catalog)
                        .into_iter()
                        .filter(|key| catalog.get(key).is_some_and(|m| is_announced(m, item))),
                );
                continue;
            }
        };
        let unknown = find_unknown(&post.title, catalog)
            .into_iter()
            .map(|c| (c.key, c.name, c.lab, Stage::Rumor));
        let known = find_models(&post.title, catalog)
            .into_iter()
            .filter_map(|key| {
                let m = catalog.get(&key).filter(|m| m.general)?;
                let stage = if m.only_listed {
                    if days_between(m.listed_at?, now) > RUMOR_DAYS {
                        return None;
                    }
                    Stage::Listed
                } else {
                    let released = m.released?;
                    let recent = days_between(day_start(released)?, now) <= RELEASED_DAYS;
                    if !recent || post.at >= day_start(released)? {
                        return None;
                    }
                    Stage::Released
                };
                Some((key, m.name.clone(), m.lab?, stage))
            });
        for (key, name, lab, stage) in unknown.chain(known) {
            add(Rumor {
                key,
                name,
                lab,
                stage,
                first_at: post.at,
                first_source: source.to_string(),
                title: post.title.clone(),
                url: post.url.clone(),
                latest_at: post.at,
                posts: 1,
            });
        }
    }

    for (id, seen) in in_binaries {
        if !is_newer_than_known(id, catalog) {
            continue;
        }
        add(Rumor {
            key: key(id),
            name: name_from_id(id),
            lab: Lab::Anthropic,
            stage: Stage::Listed,
            first_at: *seen,
            first_source: "Claude Code binary".to_string(),
            title: format!("The installed Claude Code contains the id {id}"),
            url: "https://www.npmjs.com/package/@anthropic-ai/claude-code".to_string(),
            latest_at: *seen,
            posts: 0,
        });
    }

    // "opus-5-fast" is a variant of Opus 5, and so is a dated "opus-5-0801".
    // "opus-5-7" is a new model.
    let is_version = |word: &str| word.len() <= 2 && word.bytes().all(|b| b.is_ascii_digit());
    let variant_of_released = |key: &str| {
        catalog.iter().any(|m| {
            !m.only_listed
                && key
                    .strip_prefix(m.key.as_str())
                    .and_then(|rest| rest.strip_prefix('-'))
                    .is_some_and(|rest| !rest.split('-').next().is_some_and(is_version))
        })
    };
    for m in catalog.iter() {
        let (true, true, Some(lab), Some(listed)) = (m.only_listed, m.general, m.lab, m.listed_at)
        else {
            continue;
        };
        if variant_of_released(&m.key) {
            continue;
        }
        add(Rumor {
            key: m.key.clone(),
            name: m.name.clone(),
            lab,
            stage: Stage::Listed,
            first_at: listed,
            first_source: "OpenRouter".to_string(),
            title: format!("Listed on OpenRouter as {}", m.id),
            url: format!("https://openrouter.ai/{}", m.id),
            latest_at: listed,
            posts: 0,
        });
    }

    let mut rumors: Vec<Rumor> = groups
        .into_values()
        .filter(|r| !confirmed.contains(&r.key))
        .filter(|r| days_between(r.latest_at, now) <= RUMOR_DAYS)
        .collect();
    rumors.sort_by(|a, b| {
        let released = |r: &Rumor| r.stage == Stage::Released;
        released(a)
            .cmp(&released(b))
            .then(b.latest_at.cmp(&a.latest_at))
            .then(a.name.cmp(&b.name))
    });
    rumors
}

/// Which models the rumor sources named, and when. Unknown names count too:
/// they are the ones a later release makes interesting.
pub fn mentions(items: &[Item], catalog: &Catalog) -> Vec<(String, &'static str, Timestamp)> {
    let mut found = Vec::new();
    for item in items {
        let source = match item.outlet {
            Outlet::TestingCatalog => "TestingCatalog",
            Outlet::HackerNews if !is_lab_site(&item.post.url) => "Hacker News",
            _ => continue,
        };
        let title = &item.post.title;
        let known = find_models(title, catalog)
            .into_iter()
            .filter(|key| catalog.get(key).is_some_and(|m| m.lab.is_some()));
        let unknown = find_unknown(title, catalog).into_iter().map(|c| c.key);
        found.extend(known.chain(unknown).map(|key| (key, source, item.post.at)));
    }
    found
}

/// "claude-opus-5-7" reads "Claude Opus 5.7".
fn name_from_id(id: &str) -> String {
    let mut name = String::new();
    let mut after_number = false;
    for word in id.split('-') {
        let number = word.bytes().all(|b| b.is_ascii_digit());
        if !name.is_empty() {
            name.push(if number && after_number { '.' } else { ' ' });
        }
        let mut chars = word.chars();
        name.extend(chars.next().map(|c| c.to_ascii_uppercase()));
        name.push_str(chars.as_str());
        after_number = number;
    }
    name
}

pub const REPORT_DAYS: i64 = 35;
const REPORT_POINTS: u32 = 20;

/// Posts by people using or independently testing released models, newest first.
pub fn reports(items: &[Item], catalog: &Catalog, now: Timestamp, days: i64) -> Vec<Report> {
    let mut by_link: BTreeMap<String, Report> = BTreeMap::new();
    for item in items {
        let post = item.post;
        if days_between(post.at, now) > days {
            continue;
        }
        let source = match item.outlet {
            Outlet::Writer(name) => name,
            Outlet::HackerNews
                if post.points >= Some(REPORT_POINTS)
                    && !is_lab_site(&post.url)
                    && host(&post.url) != "testingcatalog.com" =>
            {
                "Hacker News"
            }
            _ => continue,
        };
        let models: Vec<Named> = std::iter::once(&post.title)
            .chain(&post.mentions)
            .flat_map(|text| find_models(text, catalog))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|key| {
                let m = catalog.get(&key)?;
                (!m.only_listed).then(|| Named {
                    key,
                    name: m.name.clone(),
                })
            })
            .collect();
        if models.is_empty() {
            continue;
        }
        let report = Report {
            at: post.at,
            models,
            title: post.title.clone(),
            source: source.to_string(),
            url: post.url.clone(),
            points: post.points,
            comments: post.comments,
            discussion: post.discussion.clone(),
        };
        match by_link.entry(link_key(&post.url)) {
            Entry::Vacant(slot) => {
                slot.insert(report);
            }
            Entry::Occupied(mut slot) => {
                let old = slot.get().clone();
                let (mut kept, other) = if source == "Hacker News" {
                    (old, report)
                } else {
                    (report, old)
                };
                kept.points = kept.points.max(other.points);
                kept.comments = kept.comments.max(other.comments);
                kept.discussion = kept.discussion.or(other.discussion);
                slot.insert(kept);
            }
        }
    }
    let mut reports: Vec<Report> = by_link.into_values().collect();
    reports.sort_by(|a, b| b.at.cmp(&a.at).then(a.url.cmp(&b.url)));
    reports
}

/// The same page linked with and without "www.", a slash or tracking.
fn link_key(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.strip_prefix("www.").unwrap_or(rest);
    let end = rest
        .find("?utm_")
        .or_else(|| rest.find('#'))
        .unwrap_or(rest.len());
    rest[..end].trim_end_matches('/').to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::names::tests::catalog;
    use crate::sources::Model;

    fn post(title: &str, url: &str, at: &str) -> Post {
        Post {
            title: title.into(),
            url: url.into(),
            at: format!("{at}T12:00:00Z").parse().unwrap(),
            summary: None,
            mentions: vec![],
            points: None,
            comments: None,
            discussion: None,
        }
    }

    fn items(posts: &[(Outlet, Post)]) -> Vec<Item<'_>> {
        posts
            .iter()
            .map(|(outlet, post)| Item {
                outlet: *outlet,
                post,
            })
            .collect()
    }

    const NOW: &str = "2026-12-23T12:00:00Z";

    fn now() -> Timestamp {
        NOW.parse().unwrap()
    }

    const OPENAI: Outlet = Outlet::LabNews(Lab::OpenAI);
    const ANTHROPIC: Outlet = Outlet::LabNews(Lab::Anthropic);
    const TC: Outlet = Outlet::TestingCatalog;
    const HN: Outlet = Outlet::HackerNews;

    #[test]
    fn a_customer_story_is_not_a_launch() {
        let p = [
            (
                OPENAI,
                post(
                    "Mozilla found bugs with GPT-6.3 Astra",
                    "https://openai.com/index/mozilla",
                    "2026-12-11",
                ),
            ),
            (
                OPENAI,
                post(
                    "Introducing GPT-6.3 Astra",
                    "https://openai.com/index/gpt-6-3-astra",
                    "2026-12-12",
                ),
            ),
            (
                OPENAI,
                post(
                    "Hebbia grows with GPT-6 Astra",
                    "https://openai.com/index/hebbia",
                    "2026-12-20",
                ),
            ),
        ];
        let l = launches(&items(&p), &catalog());
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].title, "Introducing GPT-6.3 Astra");
        assert_eq!(l[0].date, jiff::civil::date(2026, 12, 11));
    }

    #[test]
    fn two_models_in_one_post_share_a_row() {
        let p = [(
            ANTHROPIC,
            post(
                "Introducing Claude Opus 5.6 and Claude Sonnet 5.6",
                "https://a/x",
                "2026-12-21",
            ),
        )];
        let l = launches(&items(&p), &catalog());
        assert_eq!(l.len(), 1);
        let names: Vec<_> = l[0].models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["Claude Opus 5.6", "Claude Sonnet 5.6"]);
    }

    #[test]
    fn changelog_and_news_merge_and_news_wins() {
        let p = [
            (
                Outlet::LabNotes(Lab::Google),
                post(
                    "Gemini Helium (gemini-helium) generally available (GA)",
                    "https://notes",
                    "2026-12-18",
                ),
            ),
            (
                Outlet::LabNews(Lab::Google),
                post(
                    "Gemini Helium: our fastest model",
                    "https://news",
                    "2026-12-18",
                ),
            ),
        ];
        let l = launches(&items(&p), &catalog());
        assert_eq!((l.len(), l[0].url.as_str()), (1, "https://news"));
    }

    #[test]
    fn a_launch_the_catalog_has_not_caught_up_with() {
        let p = [(
            ANTHROPIC,
            post("Introducing Claude Opus 5.7", "https://a/57", "2026-12-23"),
        )];
        let l = launches(&items(&p), &catalog());
        assert_eq!(
            (l[0].models[0].key.as_str(), l[0].models[0].name.as_str()),
            ("opus-5-7", "Claude Opus 5.7")
        );
    }

    #[test]
    fn rumors_group_and_keep_the_earliest() {
        let p = [
            (
                HN,
                post(
                    "Grok 4.8 will be released next week",
                    "https://x.com/1",
                    "2026-12-18",
                ),
            ),
            (
                TC,
                post(
                    "Grok 4.8 teaser hints at a date",
                    "https://tc/1",
                    "2026-12-05",
                ),
            ),
        ];
        let r = rumors(&items(&p), &catalog(), &[], now());
        assert_eq!(r.len(), 1);
        assert_eq!(
            (r[0].name.as_str(), r[0].stage, r[0].posts),
            ("Grok 4.8", Stage::Rumor, 2)
        );
        assert_eq!(
            (r[0].first_source.as_str(), r[0].url.as_str()),
            ("TestingCatalog", "https://tc/1")
        );
        assert_eq!(r[0].latest_at.to_string(), "2026-12-18T12:00:00Z");
    }

    #[test]
    fn rumors_expire_after_60_days() {
        let p = [(TC, post("Grok 4.8 teaser", "https://tc/1", "2026-10-20"))];
        assert!(rumors(&items(&p), &catalog(), &[], now()).is_empty());
    }

    #[test]
    fn a_rumor_becomes_listed_then_released() {
        let seen = [("claude-opus-5-7".to_string(), now())];
        let p = [(
            TC,
            post("Claude Opus 5.7 is on Arena", "https://tc/1", "2026-12-20"),
        )];
        let r = rumors(&items(&p), &catalog(), &seen, now());
        assert_eq!(
            (r.len(), r[0].stage, r[0].first_source.as_str()),
            (1, Stage::Listed, "TestingCatalog")
        );

        let alone = rumors(&[], &catalog(), &seen, now());
        assert_eq!(
            (alone[0].name.as_str(), alone[0].stage),
            ("Claude Opus 5.7", Stage::Listed)
        );

        // Released two days ago, first named by TestingCatalog in November.
        let p = [(
            TC,
            post(
                "Anthropic is A/B testing Claude Opus 5.6",
                "https://tc/2",
                "2026-11-26",
            ),
        )];
        let r = rumors(&items(&p), &catalog(), &[], now());
        assert_eq!(
            (r[0].name.as_str(), r[0].stage),
            ("Claude Opus 5.6", Stage::Released)
        );
        // Neon came out weeks ago: no longer news.
        let p = [(
            TC,
            post("Gemini 4 Neon spotted", "https://tc/3", "2026-11-17"),
        )];
        assert!(rumors(&items(&p), &catalog(), &[], now()).is_empty());
    }

    #[test]
    fn a_name_the_lab_has_announced_is_not_a_rumor() {
        let p = [
            (
                TC,
                post(
                    "OpenAI prepares GPT-Ada model",
                    "https://tc/1",
                    "2026-12-20",
                ),
            ),
            (
                OPENAI,
                post(
                    "Animating worlds with GPT-Ada",
                    "https://openai.com/index/worlds",
                    "2026-12-21",
                ),
            ),
            (
                HN,
                post(
                    "Gemini 5 is here",
                    "https://blog.google/gemini-5",
                    "2026-12-21",
                ),
            ),
        ];
        assert!(rumors(&items(&p), &catalog(), &[], now()).is_empty());
    }

    #[test]
    fn a_marketplace_listing_is_a_stage_of_its_own() {
        let mut listed = Model {
            id: "x-ai/grok-4.8".into(),
            name: "Grok 4.8".into(),
            vendor: "xAI".into(),
            released: None,
            listed_at: Some("2026-12-22T00:00:00Z".parse().unwrap()),
            input_price: None,
            output_price: None,
            context: None,
            general: true,
            open_weights: None,
        };
        let c = |m: &Model| Catalog::build(&[], std::slice::from_ref(m), &[]);
        let r = rumors(&[], &c(&listed), &[], now());
        assert_eq!(
            (r[0].stage, r[0].first_source.as_str()),
            (Stage::Listed, "OpenRouter")
        );
        // Talk about a model that has been listed for months isn't a rumor.
        let talk = [(HN, post("Grok 4.8 is odd", "https://a.com/1", "2026-12-20"))];
        assert_eq!(rumors(&items(&talk), &c(&listed), &[], now()).len(), 1);
        listed.listed_at = Some("2026-01-01T00:00:00Z".parse().unwrap());
        assert!(rumors(&items(&talk), &c(&listed), &[], now()).is_empty());
        // Nor is a music or image model a coding model.
        listed.listed_at = Some("2026-12-22T00:00:00Z".parse().unwrap());
        listed.general = false;
        assert!(rumors(&items(&talk), &c(&listed), &[], now()).is_empty());
    }

    fn listed(id: &str, name: &str) -> Model {
        Model {
            id: id.into(),
            name: name.into(),
            vendor: "Anthropic".into(),
            released: None,
            listed_at: Some("2026-12-22T00:00:00Z".parse().unwrap()),
            input_price: None,
            output_price: None,
            context: None,
            general: true,
            open_weights: None,
        }
    }

    fn released(id: &str, name: &str) -> Model {
        Model {
            released: Some(jiff::civil::date(2026, 7, 1)),
            listed_at: None,
            ..listed(id, name)
        }
    }

    #[test]
    fn a_listed_point_release_is_news_but_a_variant_is_not() {
        let makers = [released("claude-opus-5", "Claude Opus 5")];
        let market = [
            listed("anthropic/claude-opus-5.7", "Claude Opus 5.7"),
            listed("anthropic/claude-opus-5-turbo", "Claude Opus 5 Turbo"),
        ];
        let c = Catalog::build(&makers, &market, &[]);
        let names: Vec<_> = rumors(&[], &c, &[], now())
            .into_iter()
            .map(|r| r.name)
            .collect();
        assert_eq!(names, ["Claude Opus 5.7"]);
    }

    #[test]
    fn a_listing_does_not_hide_the_labs_own_announcement() {
        let makers = [released("claude-opus-5", "Claude Opus 5")];
        let market = [listed("anthropic/claude-opus-5.7", "Claude Opus 5.7")];
        let c = Catalog::build(&makers, &market, &[]);
        let p = [
            (
                ANTHROPIC,
                post("Introducing Claude Opus 5.7", "https://a/57", "2026-12-23"),
            ),
            (
                TC,
                post("Claude Opus 5.7 spotted", "https://tc/1", "2026-12-20"),
            ),
        ];
        let l = launches(&items(&p), &c);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].models[0].name, "Claude Opus 5.7");
        assert_eq!(l[0].date, jiff::civil::date(2026, 12, 23));
        assert!(rumors(&items(&p), &c, &[], now()).is_empty());
        // A customer story is no announcement.
        let p = [(
            ANTHROPIC,
            post(
                "How Acme uses Claude Opus 5.7",
                "https://a/acme",
                "2026-12-23",
            ),
        )];
        assert!(launches(&items(&p), &c).is_empty());
        assert_eq!(rumors(&items(&p), &c, &[], now()).len(), 1);
    }

    #[test]
    fn reports_come_from_people_not_labs() {
        let hn = |title: &str, url: &str, at: &str, points: u32| {
            let mut p = post(title, url, at);
            p.points = Some(points);
            p.comments = Some(1);
            (HN, p)
        };
        let mut essay = post(
            "There is no reason to use it",
            "https://micjm.com/blog/a/",
            "2026-12-20",
        );
        essay.mentions = vec!["Opus 5.5 is".into(), "Fable 5.2".into()];
        let p = [
            hn(
                "GPT-6.3 Astra is a beast",
                "https://example.com/beast",
                "2026-12-15",
                953,
            ),
            hn(
                "Opus 5.6 is out",
                "https://www.anthropic.com/x",
                "2026-12-21",
                900,
            ),
            hn("Gemini Helium", "https://blog.google/x", "2026-12-18", 829),
            hn(
                "Opus 5.6 tested",
                "https://www.testingcatalog.com/x",
                "2026-12-21",
                50,
            ),
            hn(
                "Opus 5.6, quietly",
                "https://example.com/quiet",
                "2026-12-21",
                19,
            ),
            hn(
                "Gemini 4 Neon, old",
                "https://example.com/old",
                "2026-11-17",
                99,
            ),
            hn(
                "No reason to use Opus 5.5",
                "http://www.micjm.com/blog/a",
                "2026-12-21",
                40,
            ),
            (Outlet::Writer("micjm"), essay),
        ];
        let r = reports(&items(&p), &catalog(), now(), REPORT_DAYS);
        let got: Vec<_> = r
            .iter()
            .map(|r| (r.source.as_str(), r.title.as_str(), r.points))
            .collect();
        assert_eq!(
            got,
            [
                ("micjm", "There is no reason to use it", Some(40)),
                ("Hacker News", "GPT-6.3 Astra is a beast", Some(953)),
            ]
        );
        assert_eq!(r[0].models.len(), 2);
    }
}
