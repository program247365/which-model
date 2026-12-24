//! Fetching: one thread per source, each writing its own cache file, so a
//! slow or broken source never holds up the others.

use crate::cache::{Cache, Entry};
use crate::signals::Outlet;
use crate::sources::posts::strip_controls;
use crate::sources::{arena, hn, Payload, Post, Request, Role, Source};
use anyhow::{anyhow, bail, Context, Result};
use jiff::Timestamp;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const SOURCE_LIMIT: Duration = Duration::from_secs(15);
const FRESH_SECONDS: i64 = 6 * 3600;
const RETRY_SECONDS: i64 = 10 * 60;

pub struct Response {
    pub status: u16,
    pub etag: Option<String>,
    pub body: Vec<u8>,
}

pub trait Http: Send + Sync {
    fn get(&self, url: &str, etag: Option<&str>, limit: Duration) -> Result<Response>;
}

pub struct Done {
    pub source: &'static Source,
    pub error: Option<String>,
}

/// The real network. Plain GETs that say who is asking and nothing else.
pub struct Web(ureq::Agent);

impl Web {
    pub fn new() -> Web {
        let agent = ureq::Agent::config_builder()
            .user_agent(concat!("which-model/", env!("CARGO_PKG_VERSION")))
            .http_status_as_error(false)
            .build();
        Web(agent.new_agent())
    }
}

impl Default for Web {
    fn default() -> Self {
        Web::new()
    }
}

const BODY_LIMIT: u64 = 64 * 1024 * 1024;

impl Http for Web {
    fn get(&self, url: &str, etag: Option<&str>, limit: Duration) -> Result<Response> {
        let mut request = self.0.get(url);
        if let Some(etag) = etag {
            request = request.header("If-None-Match", etag);
        }
        let mut response = request
            .config()
            .timeout_global(Some(limit))
            .build()
            .call()?;
        let etag = response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let status = response.status().as_u16();
        let body = response.body_mut().with_config().limit(BODY_LIMIT);
        Ok(Response {
            status,
            etag,
            body: body.read_to_vec()?,
        })
    }
}

/// Good for six hours. A source that just failed counts as fresh for a few
/// minutes, so a broken one doesn't make every command wait.
pub fn is_fresh(entry: Option<&Entry>, now: Timestamp) -> bool {
    let Some(entry) = entry else { return false };
    let within =
        |at: Timestamp, seconds: i64| (-60..seconds).contains(&(now.as_second() - at.as_second()));
    entry.fetched_at.is_some_and(|at| within(at, FRESH_SECONDS))
        || (entry.error.is_some() && within(entry.attempted_at, RETRY_SECONDS))
}

enum Fetched {
    NotModified,
    Bodies(Vec<Vec<u8>>, Option<String>),
}

fn fetch(source: &Source, http: &dyn Http, etag: Option<&str>, now: Timestamp) -> Result<Fetched> {
    let deadline = Instant::now() + SOURCE_LIMIT;
    let get = |url: &str, etag: Option<&str>| {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("timed out");
        }
        http.get(url, etag, left)
    };
    let get_all = |urls: &[String]| -> Result<Vec<Vec<u8>>> {
        std::thread::scope(|s| {
            let get = &get;
            let threads: Vec<_> = urls
                .iter()
                .map(|url| s.spawn(move || ok(get(url, None)?).map(|r| r.body)))
                .collect();
            threads
                .into_iter()
                .map(|t| t.join().map_err(|_| anyhow!("fetch crashed"))?)
                .collect()
        })
    };
    match source.request {
        Request::One(url) => {
            let response = get(url, etag)?;
            if response.status == 304 && etag.is_some() {
                return Ok(Fetched::NotModified);
            }
            let response = ok(response)?;
            Ok(Fetched::Bodies(vec![response.body], response.etag))
        }
        Request::Paged(url) => {
            let first = ok(get(url, None)?)?.body;
            let rest = get_all(&arena::more_pages(url, &first))?;
            Ok(Fetched::Bodies([vec![first], rest].concat(), None))
        }
        Request::HackerNews => Ok(Fetched::Bodies(get_all(&hn::urls(now))?, None)),
    }
}

fn ok(response: Response) -> Result<Response> {
    match response.status {
        200..=299 => Ok(response),
        status => bail!("HTTP {status}"),
    }
}

/// Removes terminal control characters from every string in a payload.
fn sanitize(payload: Payload) -> Result<Payload> {
    fn walk(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::String(s) => {
                if s.chars().any(char::is_control) {
                    *s = strip_controls(s);
                }
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(walk),
            serde_json::Value::Object(fields) => fields.values_mut().for_each(walk),
            _ => {}
        }
    }
    let mut value = serde_json::to_value(payload)?;
    walk(&mut value);
    Ok(serde_json::from_value(value)?)
}

const KEEP_FETCHED_POSTS_DAYS: i64 = 400;
const KEEP_OLDER_POSTS_DAYS: i64 = 90;

/// Most feeds show only their latest posts, so earlier fetches are kept too.
fn accumulate(new: Vec<Post>, old: Option<&Payload>, now: Timestamp) -> Vec<Post> {
    let within = |p: &Post, days: i64| now.as_second() - p.at.as_second() <= days * 86_400;
    let mut posts = new;
    if let Some(Payload::Posts(old)) = old {
        let known: std::collections::HashSet<(String, String)> = posts
            .iter()
            .map(|p| (p.url.clone(), p.title.clone()))
            .collect();
        let missing = old.iter().filter(|p| {
            within(p, KEEP_OLDER_POSTS_DAYS) && !known.contains(&(p.url.clone(), p.title.clone()))
        });
        posts.extend(missing.cloned());
    }
    posts.retain(|p| within(p, KEEP_FETCHED_POSTS_DAYS));
    posts.sort_by_key(|p| std::cmp::Reverse(p.at));
    posts
}

fn refresh_one(
    source: &Source,
    old: Option<&Entry>,
    http: &dyn Http,
    now: Timestamp,
    force: bool,
) -> Result<Entry> {
    let etag = old
        .filter(|e| e.payload.is_some())
        .and_then(|e| e.etag.as_deref());
    let (bodies, etag) = match (fetch(source, http, etag, now)?, old) {
        (Fetched::Bodies(bodies, etag), _) => (bodies, etag),
        (Fetched::NotModified, Some(old)) => {
            return Ok(Entry {
                fetched_at: Some(now),
                attempted_at: now,
                error: None,
                ..old.clone()
            })
        }
        (Fetched::NotModified, None) => bail!("nothing cached to renew"),
    };
    let payload = (source.parse)(&bodies).context("couldn't read the response")?;
    let mut payload = sanitize(payload)?;
    let parsed_count = payload.count();
    let before = old.map_or(0, |e| e.parsed_count);
    if parsed_count == 0 || (parsed_count * 2 < before && !force) {
        bail!("only {parsed_count} rows, down from {before}");
    }
    if source.role != Role::Posts(Outlet::HackerNews) {
        if let Payload::Posts(posts) = payload {
            let old = old.and_then(|e| e.payload.as_ref());
            payload = Payload::Posts(accumulate(posts, old, now));
        }
    }
    Ok(Entry {
        fetched_at: Some(now),
        etag,
        parsed_count,
        payload: Some(payload),
        ..Entry::new(now)
    })
}

/// Fetches in the background. Each source reports once, when its cache file
/// is written.
pub fn start(
    cache: &Cache,
    http: Arc<dyn Http>,
    sources: Vec<&'static Source>,
    now: Timestamp,
    force: bool,
) -> Receiver<Done> {
    let (send, done) = channel();
    for source in sources {
        let (cache, http, send) = (cache.clone(), http.clone(), send.clone());
        std::thread::spawn(move || {
            let old = cache.load(source.id);
            let result = refresh_one(source, old.as_ref(), &*http, now, force);
            // A parser's error can quote the page.
            let mut error = result
                .as_ref()
                .err()
                .map(|e| strip_controls(&format!("{e:#}")));
            let entry = result.unwrap_or_else(|_| Entry {
                attempted_at: now,
                error: error.clone(),
                ..old.unwrap_or_else(|| Entry::new(now))
            });
            if let Err(e) = cache.store(source.id, &entry) {
                error = Some(format!("{e:#}"));
            }
            // Nobody listening just means the command has already finished.
            let _ = send.send(Done { source, error });
        });
    }
    done
}

/// Refreshes what is stale, waiting only briefly: 5 seconds, or 15 when there
/// is nothing to show yet. Whatever hasn't arrived by then keeps its data, and
/// is marked as tried so that the next command doesn't wait for it again.
pub fn ensure(cache: &Cache, http: Arc<dyn Http>, sources: &'static [Source], now: Timestamp) {
    let entries: Vec<_> = sources.iter().map(|s| (s, cache.load(s.id))).collect();
    let nothing_yet = !entries
        .iter()
        .any(|(_, e)| e.as_ref().is_some_and(|e| e.payload.is_some()));
    let stale: Vec<&'static Source> = entries
        .iter()
        .filter(|(_, e)| !is_fresh(e.as_ref(), now))
        .map(|(s, _)| *s)
        .collect();
    if stale.is_empty() {
        return;
    }
    let limit = if nothing_yet { 15 } else { 5 };
    let deadline = Instant::now() + Duration::from_secs(limit);
    let mut waiting: Vec<&str> = stale.iter().map(|s| s.id).collect();
    let done = start(cache, http, stale, now, false);
    while !waiting.is_empty() {
        let left = deadline.saturating_duration_since(Instant::now());
        match done.recv_timeout(left) {
            Ok(d) => waiting.retain(|id| *id != d.source.id),
            Err(_) => break,
        }
    }
    for id in waiting {
        let old = cache.load(id);
        if old.as_ref().is_some_and(|e| e.attempted_at == now) {
            continue; // It finished just now.
        }
        let tried = Entry {
            attempted_at: now,
            error: Some(format!("no answer within {limit} s")),
            ..old.unwrap_or_else(|| Entry::new(now))
        };
        // Without a cache to write to, the next command simply waits again.
        let _ = cache.store(id, &tried);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sources::ALL;
    use std::collections::HashMap;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        pages: Mutex<HashMap<String, (u16, String)>>,
        asked: Mutex<Vec<(String, Option<String>)>>,
        slow: Option<&'static str>,
    }

    impl Fake {
        fn set(&self, url: &str, status: u16, body: &str) {
            let page = (status, body.to_string());
            self.pages.lock().unwrap().insert(url.to_string(), page);
        }
    }

    impl Http for Fake {
        fn get(&self, url: &str, etag: Option<&str>, _limit: Duration) -> Result<Response> {
            let asked = (url.to_string(), etag.map(str::to_string));
            self.asked.lock().unwrap().push(asked);
            if self.slow == Some(url) {
                std::thread::sleep(Duration::from_secs(30));
            }
            let (status, body) = self
                .pages
                .lock()
                .unwrap()
                .get(url)
                .cloned()
                .ok_or_else(|| anyhow!("no route"))?;
            Ok(Response {
                status,
                etag: Some("v1".into()),
                body: body.into_bytes(),
            })
        }
    }

    fn source(id: &str) -> &'static Source {
        ALL.iter().find(|s| s.id == id).unwrap()
    }

    fn at(time: &str) -> Timestamp {
        format!("2026-12-23T{time}:00Z").parse().unwrap()
    }

    fn run(
        cache: &Cache,
        http: &Arc<Fake>,
        id: &str,
        now: Timestamp,
        force: bool,
    ) -> Option<String> {
        let done = start(cache, http.clone(), vec![source(id)], now, force);
        done.recv_timeout(Duration::from_secs(5)).unwrap().error
    }

    fn setup() -> (tempfile::TempDir, Cache, Arc<Fake>) {
        let dir = tempfile::tempdir().unwrap();
        let cache = Cache::new(dir.path().into());
        (dir, cache, Arc::new(Fake::default()))
    }

    const DUEL: &str = "https://agentduel.com/leaderboard";
    const TRENDING: &str = "https://huggingface.co/api/models?sort=trendingScore&limit=20";
    const TC: &str = "https://www.testingcatalog.com/rss/";

    fn trending(n: usize) -> String {
        let rows: Vec<String> = (0..n).map(|i| format!(r#"{{"id":"m/{i}"}}"#)).collect();
        format!("[{}]", rows.join(","))
    }

    fn feed(items: &[(&str, &str)]) -> String {
        let items: String = items
            .iter()
            .map(|(name, date)| format!("<item><title>{name}</title><link>https://tc/{name}</link><pubDate>{date} 10:00:00 GMT</pubDate></item>"))
            .collect();
        format!("<rss version=\"2.0\"><channel><title>T</title>{items}</channel></rss>")
    }

    #[test]
    fn success_is_cached() {
        let (_d, cache, http) = setup();
        http.set(TRENDING, 200, &trending(10));
        assert_eq!(run(&cache, &http, "hf-trending", at("10:00"), false), None);
        let e = cache.load("hf-trending").unwrap();
        assert_eq!(
            (e.parsed_count, e.fetched_at, e.error),
            (10, Some(at("10:00")), None)
        );
    }

    #[test]
    fn failure_keeps_the_last_good_data() {
        let (_d, cache, http) = setup();
        http.set(TRENDING, 200, &trending(10));
        run(&cache, &http, "hf-trending", at("10:00"), false);
        for (status, body) in [
            (500, "oops".to_string()),
            (200, "<html>".to_string()),
            (200, trending(4)),
            (200, trending(0)),
        ] {
            http.set(TRENDING, status, &body);
            assert!(
                run(&cache, &http, "hf-trending", at("17:00"), false).is_some(),
                "{status} {body}"
            );
            let e = cache.load("hf-trending").unwrap();
            assert_eq!((e.parsed_count, e.fetched_at), (10, Some(at("10:00"))));
            assert_eq!(e.attempted_at, at("17:00"));
            assert!(e.error.is_some() && e.payload.is_some());
        }
    }

    #[test]
    fn force_accepts_fewer_rows_but_not_none() {
        let (_d, cache, http) = setup();
        http.set(TRENDING, 200, &trending(10));
        run(&cache, &http, "hf-trending", at("10:00"), false);
        http.set(TRENDING, 200, &trending(0));
        assert!(run(&cache, &http, "hf-trending", at("11:00"), true).is_some());
        http.set(TRENDING, 200, &trending(3));
        assert_eq!(run(&cache, &http, "hf-trending", at("12:00"), true), None);
        assert_eq!(cache.load("hf-trending").unwrap().parsed_count, 3);
    }

    #[test]
    fn not_modified_renews_without_a_body() {
        let (_d, cache, http) = setup();
        http.set(TRENDING, 200, &trending(10));
        run(&cache, &http, "hf-trending", at("10:00"), false);
        http.set(TRENDING, 304, "");
        assert_eq!(run(&cache, &http, "hf-trending", at("17:00"), false), None);
        assert_eq!(http.asked.lock().unwrap()[1].1.as_deref(), Some("v1"));
        let e = cache.load("hf-trending").unwrap();
        assert_eq!((e.fetched_at, e.parsed_count), (Some(at("17:00")), 10));
    }

    #[test]
    fn posts_accumulate_and_expire() {
        let (_d, cache, http) = setup();
        http.set(
            TC,
            200,
            &feed(&[("old", "Mon, 21 Sep 2026"), ("a", "Tue, 22 Dec 2026")]),
        );
        run(&cache, &http, "testingcatalog", at("01:00"), false);
        http.set(TC, 200, &feed(&[("b", "Wed, 23 Dec 2026")]));
        run(&cache, &http, "testingcatalog", at("10:00"), false);
        let Some(Payload::Posts(p)) = cache.load("testingcatalog").unwrap().payload else {
            panic!()
        };
        let titles: Vec<_> = p.iter().map(|p| p.title.as_str()).collect();
        assert_eq!(titles, ["b", "a"]);
    }

    #[test]
    fn escape_codes_never_reach_the_cache() {
        let (_d, cache, http) = setup();
        http.set(
            TRENDING,
            200,
            r#"[{"id":"evil\u001b]0;pwned\u0007/model"}]"#,
        );
        run(&cache, &http, "hf-trending", at("10:00"), false);
        let Some(Payload::Trending(t)) = cache.load("hf-trending").unwrap().payload else {
            panic!()
        };
        assert_eq!(t[0].id, "evil]0;pwned/model");
    }

    #[test]
    fn paged_sources_fetch_every_page() {
        let (_d, cache, http) = setup();
        let Request::Paged(first) = source("arena-webdev").request else {
            panic!()
        };
        let page = |name: &str| {
            format!(
                r#"{{"num_rows_total":101,"rows":[{{"row":{{"model_name":"{name}","category":"overall","rating":1,"rating_lower":0,"rating_upper":2}}}}]}}"#
            )
        };
        http.set(first, 200, &page("A 1"));
        http.set(&first.replace("offset=0", "offset=100"), 200, &page("B 2"));
        assert_eq!(run(&cache, &http, "arena-webdev", at("10:00"), false), None);
        assert_eq!(cache.load("arena-webdev").unwrap().parsed_count, 2);
    }

    #[test]
    fn freshness_and_retry_pause() {
        let mut e = Entry::new(at("10:00"));
        assert!(!is_fresh(None, at("10:00")));
        e.fetched_at = Some(at("10:00"));
        assert!(is_fresh(Some(&e), at("15:59")));
        assert!(!is_fresh(Some(&e), at("16:01")));
        // It failed five minutes ago: don't make the user wait for it again.
        e.attempted_at = at("16:00");
        e.error = Some("HTTP 500".into());
        assert!(is_fresh(Some(&e), at("16:05")));
        assert!(!is_fresh(Some(&e), at("16:11")));
        // A clock set back must not freeze the cache.
        e.error = None;
        e.fetched_at = Some(at("23:00"));
        assert!(!is_fresh(Some(&e), at("10:00")));
    }

    #[test]
    fn one_slow_source_does_not_hold_up_the_rest() {
        let (_d, cache, _) = setup();
        let http = Arc::new(Fake {
            slow: Some(DUEL),
            ..Fake::default()
        });
        http.set(TRENDING, 200, &trending(2));
        let mut e = Entry::new(at("01:00"));
        e.payload = Some(Payload::Latest("1".into()));
        cache.store("agent-duel", &e).unwrap();
        let began = Instant::now();
        ensure(&cache, http, &ALL, at("10:00"));
        assert!(began.elapsed() < Duration::from_secs(8));
        assert_eq!(cache.load("hf-trending").unwrap().parsed_count, 2);
        // It is marked as tried, so that the next command doesn't wait again.
        let slow = cache.load("agent-duel").unwrap();
        assert_eq!(slow.error.as_deref(), Some("no answer within 5 s"));
        assert!(slow.payload.is_some() && is_fresh(Some(&slow), at("10:05")));
    }

    #[test]
    fn escape_codes_in_an_error_are_removed() {
        let (_d, cache, http) = setup();
        http.set(
            TC,
            200,
            "<rss><channel></\u{1b}]0;pwned\u{7}></channel></rss>",
        );
        let shown = run(&cache, &http, "testingcatalog", at("10:00"), false).unwrap();
        let stored = cache.load("testingcatalog").unwrap().error.unwrap();
        for error in [shown, stored] {
            assert!(error.contains("pwned"), "{error:?}");
            assert!(!error.contains(['\u{1b}', '\u{7}']), "{error:?}");
        }
    }
}
