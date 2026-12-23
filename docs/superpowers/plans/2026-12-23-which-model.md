# which-model Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** One fast Rust command that names the best coding-agent model, shows the evidence, and says whether your installed Claude Code and Codex can and do use it.

**Architecture:** Every source is a pure `parse(&[Bytes]) -> Payload` function. A refresh engine fetches sources on threads and writes one cache file each. A pure `Board::build` turns cached payloads into the ranking, launches, rumors and reports; text, JSON and the ratatui dashboard only render a `Board`.

**Tech Stack:** Rust 2021 (MSRV 1.89, for `File::lock`), ratatui, clap, serde, ureq (rustls), feed-rs, scraper, csv, zip, jiff, regex, memmap2, toml, anyhow.

**Spec:** `docs/superpowers/specs/2026-12-23-which-model-design.md`, with `2026-12-23-ranking-snapshot.json` beside it.

**Execution:** Native, in one session, with one fresh reviewer at the end. The tasks share types closely, and Kevin asked for no pause to choose.

## Global Constraints

- No LLM calls; the same source data always gives the same answer.
- Plain GETs of public URLs, user agent `which-model/<version>`. Nothing about the user is sent.
- 15 s limit per source; full refresh under 10 s; first paint from cache under 50 ms.
- Cache fresh for 6 h. Stale: wait up to 5 s. No cache: wait up to 15 s. `--offline`: never wait. No background process left running.
- CursorBench margin is ±2 points, and is labelled "assumed" wherever that score is shown.
- A source stops voting when its data date is over 45 days old. The data date is never the fetch time.
- Every reading command takes `--json` (with `schema_version`) and `--offline`.
- Rumors say "unconfirmed" and link to a source. Lab claims appear under "Claimed by <lab>". Neither affects ranking or `check`.
- Status never relies on color alone; honor `NO_COLOR`; work at 80x24.
- Tests never touch the network, the real HOME, launchd or Notification Center.
- Public repo: no personal paths, versions or hostnames; no raw research; Agent Duel fixture is hand-made.
- Don't create the GitHub repo, push, or touch `~/.dotfiles`, the tap, `~/Library/LaunchAgents`, `~/.claude/skills` or `~/.codex/skills`.

## Review Focus

1. A cache file is truncated, or was written by another version → treated as absent and refetched, never a crash (Task 3).
2. A fetched title holds terminal escape codes → control characters are removed before caching (Task 5).
3. `claude` or `codex` on PATH hangs or prints something unexpected → that fact is "unknown" within 5 s (Task 8).
4. The terminal is tiny or resized mid-run → the dashboard draws something and never panics (Task 10).
5. Output is piped to `head` → quiet exit, no broken-pipe panic (Task 7).

## Files

| File | Responsibility |
|---|---|
| `src/main.rs`, `src/cli.rs` | argument parsing, dispatch, exit codes |
| `src/names.rs`, `aliases.toml` | name → key, alias lookup, finding model names in titles |
| `src/rank.rs` | the pick; pure |
| `src/cache.rs` | per-source cache envelope, atomic writes, state files |
| `src/fetch.rs` | HTTP and the parallel refresh engine |
| `src/sources/{mod,epoch,arena,duel,catalog,posts,labs,hn}.rs` | source registry and parsers |
| `src/catalog.rs` | merged model catalog |
| `src/signals.rs` | launches, rumors, hands-on reports; pure |
| `src/claims.rs` | summary and benchmark table from a launch post |
| `src/board.rs` | cache → `Board` |
| `src/tools.rs`, `src/check.rs` | facts about installed tools; states and exit code |
| `src/render.rs`, `src/json.rs` | text and JSON output |
| `src/tui.rs` | dashboard |
| `src/doctor.rs`, `src/schedule.rs`, `src/notify.rs`, `src/skill.rs` | the remaining commands |
| `skill/SKILL.md` | the bundled skill |
| `tests/cli.rs`, `tests/fixtures/` | runs the real binary with a temporary HOME and `--offline` |

---

### Task 1: Scaffold and names

**Files:** Create `Cargo.toml`, `Makefile`, `.gitignore`, `LICENSE`, `aliases.toml`, `src/main.rs`, `src/names.rs`.

**Interfaces — Produces:**
- `names::key(&str) -> String`: lowercase, drop `vendor/` and `Vendor: ` prefixes and a leading `claude`, drop parentheses unless they hold only digits, turn `20YYMMDD` into `MMDD`, join with `-`, apply aliases.
- `names::split_effort(&str) -> (String, Option<String>)`: splits a trailing `(Max)`-style effort.

- [ ] **Step 1: Failing tests** in `names.rs`
```rust
assert_eq!(key("Claude Opus 5.6"), "opus-5-6");
assert_eq!(key("anthropic/claude-opus-5.6"), "opus-5-6");
assert_eq!(key("OpenAI: GPT-6.3 Astra"), "gpt-6-3-astra");
assert_eq!(key("Qwen3.8-Max (0902)"), "qwen3-8-max-0902");
assert_eq!(key("Qwen 4 Max"), key("Qwen4-Max"));          // Max is a name here, not an effort
assert_eq!(key("DeepSeek-V4.1-Flash-20261017"), key("DeepSeek V4.1 Flash 1017"));
assert_ne!(key("DeepSeek-V4.1-Flash-20261017"), key("DeepSeek-V4.1-Flash-20261214"));
assert_eq!(key("Gemini Carbon"), "gemini-4-carbon");
assert_eq!(key("Gemini 4 Helium"), "gemini-helium");
assert_eq!(split_effort("GPT-6.3 Astra (Max)"), ("GPT-6.3 Astra".into(), Some("Max".into())));
assert_eq!(split_effort("Qwen3.8-Max (0902)").1, None);
```
- [ ] **Step 2:** `cargo test names` → fails to compile.
- [ ] **Step 3:** Implement. `aliases.toml` is a flat `"from-key" = "to-key"` table, embedded with `include_str!`.
- [ ] **Step 4:** `make check` (fmt, clippy `-D warnings`, test, as in agentd) → passes.
- [ ] **Step 5:** `git init`, commit the docs, then commit this task.

### Task 2: Ranking

**Files:** Create `src/rank.rs`; test reads the snapshot from `docs/`.

**Interfaces — Produces:**
```rust
pub struct Score { pub value: f64, pub low: f64, pub high: f64 }
pub type Table = BTreeMap<String, Score>;               // model key -> score
pub struct Pair { pub wins: usize, pub losses: usize, pub shared: usize, pub lead: i32 }  // lead: raw-score majority, -1/0/1
impl Pair { pub fn outcome(&self) -> Ordering }          // Greater = first model won
pub struct Ranked { pub key: String, pub lost: usize, pub led: usize, pub coding_sources: usize }
pub struct Ranking { pub ranked: Vec<Ranked>, pub close: Vec<String> }
pub fn compare(coding: &[&Table], eci: &Table, a: &str, b: &str) -> Option<Pair>;  // None = not comparable
pub fn rank(coding: &[&Table], eci: &Table, eligible: impl Fn(&str) -> bool) -> Ranking;
```

- [ ] **Step 1: Failing tests:** `snapshot_top10_and_close` (order equals `expected_top10`, `close == expected_close`, losses of the first three are 0, 0, 1); `winner_survives_losing_any_one_source`; `overlapping_ranges_tie`; `no_shared_source_is_not_comparable`; `eci_joins_only_below_two_shared_sources`; `one_coding_source_is_not_ranked`; `ineligible_models_do_not_affect_others`; `equal_models_order_by_name`.
- [ ] **Step 2:** Run → fail. **Step 3:** Implement rules 2–6 of the spec. **Step 4:** Run → pass. **Step 5:** Commit.

### Task 3: Cache

**Files:** Create `src/cache.rs`.

**Interfaces — Produces:**
```rust
pub struct Entry { schema: u32, fetched_at: Option<Timestamp>, attempted_at: Timestamp, error: Option<String>,
                   etag: Option<String>, parsed_count: usize, payload: Option<Payload> }
pub struct Cache { dir: PathBuf }   // WHICH_MODEL_CACHE_DIR, else $XDG_CACHE_HOME/which-model, else ~/.cache/which-model
impl Cache { fn load(&self, id: &str) -> Option<Entry>; fn store(&self, id: &str, &Entry) -> Result<()>;
             fn read_state<T>(&self, name: &str) -> Option<T>; fn write_state<T>(&self, name: &str, &T) -> Result<()>;
             fn lock(&self) -> Result<File>; }
pub enum Payload { Scores(ScoreSet), Models(Vec<Model>), Posts(Vec<Post>), Release(ToolRelease), Trending(Vec<Trend>) }
```

- [ ] **Step 1: Failing tests:** `round_trips`; `truncated_file_is_absent`; `other_schema_is_absent`; `store_leaves_no_temp_files`.
- [ ] **Steps 2–5:** fail, implement (write to a temp file, then rename), pass, commit.

### Task 4: Score sources and catalog

**Files:** Create `src/sources/{mod,epoch,arena,duel,catalog}.rs`, `src/catalog.rs`, fixtures.

**Interfaces — Produces:**
```rust
pub struct ScoreRow { name: String, slug: Option<String>, effort: Option<String>, score: Score, cost: Option<String>, time: Option<String>,
                      released: Option<Date>, org: Option<String>, access: Option<String> }
pub struct ScoreSet { rows: Vec<ScoreRow>, data_date: Option<Date> }
pub struct Model { id, name, vendor: String, released: Option<Date>, input_price: Option<f64>, output_price: Option<f64>, context: Option<u64>, general: bool, listed_at: Option<Timestamp> }
pub struct Source { id: &'static str, title: &'static str, kind: Kind, urls: fn() -> Vec<String>, parse: fn(&[Vec<u8>]) -> Result<Payload> }
pub fn all() -> &'static [Source];
impl Catalog { fn build(models_dev, openrouter, eci) -> Catalog; fn get(&self, key: &str) -> Option<&Known>; }
```

- [ ] **Step 1: Failing tests**, one fixture each: CursorBench in a zip built by the test (GPT-6.3 Astra Max `67.7`, low `65.7`, high `69.7`); ECI (data date is the newest model date; `Limited access` kept in `access`); Arena (only `overall` / `code` rows, effort split, publish date); Agent Duel (hand-made page: slug from the link, `+40/−38` → 1066..1144, `dateModified`); models.dev (`claude-opus-5-6`, price, vendor; `-healthcare`, image and speech models are not `general`); OpenRouter (`:batch` variants dropped, `created` kept). Each parser returns an error on an empty page.
- [ ] **Steps 2–5:** fail, implement, pass, commit.

### Task 5: Posts — labs, writers, Hacker News

**Files:** Create `src/sources/{posts,labs,hn}.rs`, `src/signals.rs`, fixtures.

**Interfaces — Produces:**
```rust
pub struct Post { title, url: String, at: Timestamp, source: String, lab: Option<Lab>, body_names: Vec<String>, summary: Option<String>, points: Option<u32>, comments: Option<u32> }
names::find_models(title: &str, catalog: &Catalog) -> Vec<String>;                 // catalog keys named in a title
names::find_unknown(title: &str, catalog: &Catalog) -> Vec<Candidate>;             // Candidate { key, name, lab }
signals::launches(..) -> Vec<Launch>;  signals::rumors(..) -> Vec<Rumor>;  signals::reports(..) -> Vec<Report>;
```

Decisions:
- **Launch:** the title or URL names a model, and the post is dated within 3 days before to 14 days after that model's release (or names an unlisted version). One row per model per lab, preferring news posts over changelogs, then titles starting "Introducing" or with the model's name, then the earliest. Everything else shows under `--all`. Why: OpenAI's feed is mostly customer stories that name models.
- **Unknown name:** a tracked family with a version above the family's newest catalog version; `Gemini 4 <Word>`, `GPT-<Word>` or `<Claude family> Next` when the codename isn't in the catalog, the title isn't in Title Case, and the word isn't a product word (Live, Image, API…).
- Hacker News: one query per family, titles only, 60 days, 3+ points. Reports take the 35-day, 20+ point subset.
- Rumor posts accumulate across refreshes for 60 days, because TestingCatalog's feed is a short window.

- [ ] **Step 1: Failing tests:** each parser on a trimmed fixture; `strips_control_characters`; launches: `customer_story_is_not_a_launch`, `two_models_in_one_post`, `changelog_and_news_merge`; rumors: `GPT-6.4` and `Gemini 4 Krypton` found, `GPT-4.5`, `Gemini 4 Live`, `Gemini 4 Helium` and a Title Case headline not found, grouping keeps the earliest, listed and released stages, gone after 60 days; reports: labs' domains and TestingCatalog excluded, same link once, newest first.
- [ ] **Steps 2–5:** fail, implement, pass, commit.

### Task 6: Refresh engine

**Files:** Create `src/fetch.rs`.

**Interfaces — Produces:**
```rust
pub trait Http: Sync { fn get(&self, url: &str, etag: Option<&str>) -> Result<Response>; }   // Response { status, etag, body }
pub fn refresh(cache: &Cache, http: &'static dyn Http, now: Timestamp, force: bool) -> Receiver<Done>;   // Done { id, result }
pub fn ensure(cache: &Cache, http, now, offline: bool) -> Result<()>;    // applies the 0 / 5 / 15 s waits
```
Rules: 304 renews `fetched_at`. Zero rows, or under half of `parsed_count`, is a failure that keeps the old payload; `--force` accepts a smaller non-empty result, which is how a source that really shrank recovers. A source that failed under 10 minutes ago isn't waited on again. ETags only for single-URL sources.

- [ ] **Step 1: Failing tests** with a fake `Http`: `failure_keeps_last_good`; `half_the_rows_is_a_failure`; `force_accepts_fewer_rows_but_not_zero`; `not_modified_renews`; `one_slow_source_does_not_block_ensure`; `recent_failure_is_not_retried`; `offline_never_fetches`; `posts_accumulate_and_expire`.
- [ ] **Steps 2–5:** fail, implement, pass, then a live `cargo run -- refresh`, commit.

### Task 7: Board and reading commands

**Files:** Create `src/{board,render,json,claims,cli}.rs`, `tests/cli.rs`.

**Interfaces — Produces:** `Board::build(&Cache, now) -> Board { pick: Result<Pick, String>, ranking, overall, close, too_new, launches, rumors, reports, sources: Vec<SourceHealth>, unmatched }`; commands `top`, `news`, `reports`, `rumors`, `show`, `refresh`.

- [ ] **Step 1: Failing tests:** board: stale source doesn't vote but still shows; under two usable coding sources → no pick, with the reason and the overall ranking; too-new model listed apart; unmatched names reported. Claims: Anthropic table → rows and columns with the hidden duplicate rows skipped; a page without a table → summary only. CLI, offline with a seeded cache: `top` names GPT-6.3 Astra and marks CursorBench "assumed"; `top --json` has `schema_version`; no cache and `--offline` exits 2 with a plain message; `show nonsense` exits 2 and suggests names; piping into a closed reader doesn't panic.
- [ ] **Steps 2–5:** fail, implement, pass, commit.

### Task 8: `check`

**Files:** Create `src/{tools,check}.rs`.

**Interfaces — Produces:**
```rust
pub struct ToolFacts { tool: Tool, installed: Fact<String>, latest: Fact<String>, supports: Fact<Vec<String>>, in_use: Fact<InUse> }  // Fact<T> = Result<T, String>
pub fn inspect(env: &Env, cache: &Cache) -> Vec<ToolFacts>;   // Env { home, path, claude_dir, codex_dir }
pub fn evaluate(facts: &[ToolFacts], board: &Board) -> Report;   // states, overall line, exit_code()
```
`--version` runs with a 5 s limit. The binary scan is cached by path, size and modified time. `[1m]`-style suffixes are ignored. Session files are read from the end, and only the model name is kept.

- [ ] **Step 1: Failing tests:** one per state in the spec's table with its exit code (0, 0, 0, 1, 2, and behind beats unknown); no tools → exit 0; overall line for "can use it", "after upgrading to 0.177.0", "no installed tool can"; a hanging fake `claude` → unknown within the limit; alias `opus` falls back to the newest session, labelled "last used"; subagent and 15-day-old sessions ignored.
- [ ] **Steps 2–5:** fail, implement, pass, commit.

### Task 9: `doctor`

**Files:** Create `src/doctor.rs`. Shows each source's status, fetch age, data date, row count and whether it votes; unmatched names; and rumor lead times from `first_seen.json`. Exits 1 if any source is failing.

- [ ] **Steps:** tests `failing_source_exits_1`, `lists_unmatched_names`, `lead_time_is_release_minus_first_mention`; fail, implement, pass, commit.

### Task 10: Dashboard

**Files:** Create `src/tui.rs`.

**Interfaces — Produces:** `App::new(board, tools)`, `App::on_key(KeyEvent) -> Action`, `draw(&mut Frame, &App)`, `run()`. Draws from cache first; refresh and tool checks report over a channel.

- [ ] **Step 1: Failing tests** with ratatui's `TestBackend`: 80x24 shows the pick, all four panes and the key line; every size from 1x1 to 200x60 draws without panic; tab and arrows move; enter opens and esc closes details; `o` returns the selected http(s) URL only; `✓`/`✗` appear without color.
- [ ] **Steps 2–5:** fail, implement, pass, measure first paint, run it for real in a terminal, commit.

### Task 11: Schedule, notifications, skill

**Files:** Create `src/{schedule,notify,skill}.rs`, `skill/SKILL.md`.

- [ ] **Step 1: Failing tests:** the plist escapes paths, runs `refresh --notify` and has the interval; `--every 90s` is refused and `6h` is 21600; `notify::events(old, new)`: first run is empty, winner change / new launch / tool falling behind each fire once, and an unavailable winner fires nothing; `skill install` writes both files under a temporary HOME and leaves a file it didn't write alone.
- [ ] **Steps 2–5:** fail, implement, pass, commit. `WHICH_MODEL_LAUNCHCTL` replaces `launchctl` in tests.

### Task 12: Public repo

**Files:** Create `README.md`, `AGENTS.md`, `.github/workflows/{ci,live}.yml`, `docs/demo.*`; modify the design.

- [ ] Record the real dashboard and open the README with it. Credit Epoch AI and Arena (CC-BY).
- [ ] CI runs `make check`; the daily job runs `refresh --force` and `doctor`.
- [ ] Remove personal details from `docs/`; record every deviation in the design.
- [ ] Search the whole repo and its history for home paths, usernames, hostnames and tokens.

### Task 13: Verify

- [ ] `make check`; live run of every command; timings against the budgets; schedule and skill against a temporary HOME; confirm the real HOME is untouched.
- [ ] A fresh reviewer reads the whole repo against the design. Fix what holds up, re-run `make check`.
- [ ] Ask Kevin, together, about: the GitHub repo and push, the tap, the dotfiles, and the real schedule and skill install.
