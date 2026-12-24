# which-model: design

Date: 2026-12-23. Status: approved.

## Intent

Kevin wants to always be using the most powerful model available. One fast
command should name it, show why, cover the launch news, and say whether the
installed Claude Code and Codex can use it and are using it.

It is also a public open-source repo, so it must work for someone who has
only one of those tools, or neither.

## Goals

- Name the best **coding-agent** model now, with evidence and honest ties.
- Open instantly from cache; refresh in parallel in the background.
- Deterministic: the same source data always gives the same answer. No LLM calls.
- Tell the user when Claude Code or Codex is outdated, or set to a weaker model.
- Surface models early: rumors first, then launch-day listings, then the lab's
  own confirmation, each clearly labeled.
- Show model launches from the labs, with each lab's own claims labeled as claims.
- Show what people report from actually using each model, as posts appear.
- Run unattended on a schedule.
- Ship an agent skill and an excellent README.

## Non-goals (v1)

- Running benchmarks ourselves.
- Changing the user's model settings or upgrading their tools. It prints the command.
- A server or hosted snapshot.
- Artificial Analysis (needs a key), pi and Gemini CLI checks, Linux scheduling.
- Cost-aware picks. Cost is displayed where a source has it, and never ranks.

## Anti-goals

- Presenting "not tested yet" as "worse".
- A confident answer from stale or missing data.
- Presenting a rumor as a release.
- Counting a lab's own benchmark claims in the ranking.
- Evading bot protection. We use sources that allow automated reads, with an
  honest `which-model/<version>` user agent.

## Approaches considered

- **A. Head-to-head across sources (chosen by Kevin).** Explainable and
  survives a dead source; costs more logic and a name-matching table.
- **B. One benchmark with a fallback.** Least code, but one stale or biased
  benchmark makes the whole answer wrong.
- **C. An LLM reads everything and decides.** Best with messy prose, but slow,
  paid, and not repeatable.

## Sources (all checked 2026-12-23)

### Ranking votes

| Source | URL | Notes |
|---|---|---|
| CursorBench | `https://epoch.ai/data/benchmark_data.zip`, `cursorbench_external.csv` | CC-BY via Epoch. No error range, so the app assumes ±2 points |
| Arena WebDev | HF dataset `lmarena-ai/leaderboard-dataset`, config `webdev`, split `latest`, category `overall` | CC-BY. Has bounds |
| Arena agent, code | same dataset, config `agent_capability`, category `code` | uses `index_score` and its bounds |
| Agent Duel | `https://agentduel.com/leaderboard` (HTML) | Has Elo, interval, cost, time |
| Epoch ECI | `https://epoch.ai/data/eci_scores.csv` | Overall capability. Has bounds |

Arena rows come from `https://datasets-server.huggingface.co/rows`, 100 per page.

### Launches and official model lists

| Lab | Source |
|---|---|
| OpenAI | `https://openai.com/news/rss.xml` |
| Anthropic | `https://www.anthropic.com/news` (HTML; no feed), `https://platform.claude.com/docs/en/release-notes/overview.md` |
| Google | `https://ai.google.dev/gemini-api/docs/changelog.md.txt`, `https://blog.google/products/gemini/rss/`, `https://deepmind.google/blog/rss.xml` |
| Mistral | `https://mistral.ai/rss.xml` |
| xAI | `https://spacexsi.com/news` (HTML), `https://docs.x.ai/developers/release-notes.md` |

`x.ai/news` returned 403 to our request. `spacexsi.com`, the domain named in
x.ai's own robots.txt sitemap line, serves the news normally and allows it.

Qwen's old feed stopped in September 2025, so Qwen, DeepSeek and other labs
appear through the catalog and leaderboards only.

### Early signals, in the order they are checked

Measured on 13 launches, July to December 2026 (last three each for OpenAI,
Anthropic, Google and xAI, plus Mistral 5):

| Stage | Source | Why this position |
|---|---|---|
| 1. Rumor | `https://www.testingcatalog.com/rss/` | Named 9 of the 13 before launch, by 11 hours to 49 days |
| 2. Rumor | Hacker News search, `https://hn.algolia.com/api/v1/search_by_date` | Carried Musk's Grok 4.5 post 10 days early, and the GPT-6.1 Terra leak 6 days early. Our only route to X posts |
| 3. Listed | `https://openrouter.ai/api/v1/models` | Its timestamps for GPT-6.3 Astra and Gemini 4 Neon are 5 and 8 hours before the first Hacker News post. We can't confirm the entries were public then |
| 3. Listed | unknown model ids in the installed Claude Code binary | Build 2.1.280 held Opus 5.5's id about 43 minutes before the first Hacker News post on the launch. One launch measured |
| 4. Released | the lab's own feed or docs, above | The only stage that confirms a release |

TestingCatalog's lead by model: GPT-6.3 Astra 5 days, GPT-6.2 Astra 15, GPT-6.1
Terra 6, Opus 5.6 about 25, Fable 5.2 49, Opus 5.5 1, Gemini Helium 17, Gemini 4
Neon 11 hours, Grok 4.5 1 day. It had nothing earlier that we found for Gemini 4
Hydrogen, Grok 4.6, Grok 4.7 or Mistral 5.

The app records when each source first showed each model (`first_seen.json`).
`doctor` reports the measured lead times, so this order can be corrected later.

### Hands-on reports (no vote)

People using or independently testing released models:

- **Hacker News search** (same API as above): stories from the last 35 days with
  20 or more points whose title names a catalog model, minus the labs' own
  domains and TestingCatalog. On 2026-12-23 this filter, before removing
  TestingCatalog, returned 25 posts, mostly real use or outside testing.
- **Writers' feeds**, matched on title or body: Simon Willison
  (`https://simonwillison.net/atom/everything/`), micjm
  (`https://micjm.com/index.xml`, whose author builds Agent Duel), Latent Space
  (`https://www.latent.space/feed`), Zvi (`https://thezvi.substack.com/feed`),
  One Useful Thing (`https://www.oneusefulthing.org/feed`), Interconnects
  (`https://www.interconnects.ai/feed`), and METR (`https://metr.org/feed.xml`).

Reddit's feeds refused our requests (404 and 429), so Reddit and X posts appear
only when they reach Hacker News.

### Catalog and context (no vote)

- `https://models.dev/api.json`: canonical model ids, release dates, prices.
- `https://huggingface.co/api/models?sort=trendingScore`: trending open models.
  Hugging Face's benchmark leaderboards are excluded from voting: the top
  entries we checked were unverified.

## How the pick works

1. **One score per model per source.** Where a source lists several effort
   levels, use the best and record which.
2. **Ranked models** are released, available through an API (not Epoch's
   `Limited access`), and scored by at least two of the four coding sources.
3. **Compare each pair** only on coding sources that scored both. If fewer than
   two did, ECI joins as one more vote. A source votes for a model when the two
   error ranges don't overlap; otherwise it's a tie. More votes wins the pair.
4. **No shared source** means the pair is not comparable. It counts as neither
   a loss nor a tie.
5. **Order** by fewest pairs lost, then most pairs led on raw score, then ECI,
   then name.
6. **Close:** a ranked model that is comparable with the winner and ties it is
   named beside it. Coding sources that haven't scored it show as "pending".
7. **Too new to call:** models released in the last 30 days by a tracked lab
   with fewer than two coding sources. They are listed apart from the ranking,
   with any scores they have, and don't affect other models' results.
8. If fewer than two coding sources are usable, there is no headline pick. Say
   why and show the overall ranking instead.

Why fewest losses: on live data, wins-minus-losses put the two-day-old Opus 5.6
16th, because wide early error ranges turn its wins into ties.

**Acceptance test.** `2026-12-23-ranking-snapshot.json`, beside this file, holds
the day's normalized scores and expected top 10. The rule must give GPT-6.3
Astra (0 losses), Opus 5.6 (0, shown as close), Fable 5.2 (1), and GPT-6.3 Astra
must stay 1st with any one coding source removed.

CursorBench's ±2 is our assumption, not a published figure, and it matters: at
±1, CursorBench alone would turn Opus 5.6 from "close" into "beaten". The app
labels the margin as assumed wherever it shows that score.

**Staleness.** A source stops voting when its data date is over 45 days old, and
still displays. The data date is never the fetch time:

| Source | Data date |
|---|---|
| CursorBench, ECI | newest model release date in the file |
| Arena | `leaderboard_publish_date` |
| Agent Duel | `dateModified` in the page's metadata |

## Matching model names

Normalize names (case, punctuation, vendor prefix, effort suffix), then look
them up in the catalog, then in an alias table in the repo (`aliases.toml`).
Unmatched names are never dropped silently: `doctor` lists them. Date-suffixed
versions stay separate models. Known alias: Agent Duel's `Gemini Carbon` is
`Gemini 4 Carbon`.

## `check`

For each tool found on PATH, four facts:

| | Claude Code | Codex |
|---|---|---|
| Installed | `claude --version` | `codex --version` |
| Latest | npm `@anthropic-ai/claude-code` | npm `@openai/codex` |
| Newest model supported | model ids found in the binary | `models.json` in the openai/codex repo: `minimal_client_version` per model |
| Model in use | `model` in settings, else the newest session's model | `model` in `config.toml`, else the newest session's model |

**Model in use** means the user's global default, not the current project. A full
model id in the user settings wins. An alias such as `opus`, or no setting, uses
the newest main session from the last 14 days (subagents ignored), shown as
"last used". Otherwise it's unknown.

Each tool is compared with the best ranked model **from its own vendor**. That
sets its state and the exit code.

`check` always opens with the **overall winner** across all vendors, and says
which installed tool can run it, or what upgrade would let it. If no installed
tool can, it says that. This line never changes the exit code.

| State | When | Exit |
|---|---|---|
| Current | latest version, best vendor model in use | 0 |
| Tied | the model in use ties the vendor's best | 0, mentioned |
| New option | a vendor model is too new to call | 0, mentioned |
| Behind | outdated version, or a model that loses to the vendor's best | 1 |
| Unknown | a fact couldn't be read | 2, unless something is behind |

Example (tool versions are illustrative):

```
Best for coding: GPT-6.3 Astra (OpenAI)
  You can use it in Codex after upgrading to 0.177.0 or later.

Codex        0.170.0  →  0.180.0 available
Claude Code  2.1.300  current, supports Opus 5.6
```

Privacy: session files are read locally for the model name only. Nothing about
the user is ever sent; requests are plain GETs of public URLs.

## Commands

| Command | Does |
|---|---|
| `which-model` | Dashboard on a terminal; the plain `top` summary when piped |
| `top [--for coding\|overall] [--open] [--limit n]` | Ranking and evidence. `overall` orders by ECI alone |
| `check` | Are my tools current? |
| `news [--lab x] [--all]` | Model launches from the labs; `--all` includes their other posts |
| `reports [<model>] [--days n]` | Hands-on posts from people using the models |
| `rumors` | Unreleased models, by stage, with who reported it first and a link |
| `show <model>` | Scores by source, price, release, launch post, lab claims, hands-on reports |
| `refresh [--force]` | Update the cache now |
| `schedule install [--every 6h]` / `status` / `uninstall` | launchd agent |
| `doctor` | Per-source health, data age, unmatched names |
| `skill install` | Copy the bundled skill into `~/.claude/skills` and `~/.codex/skills` |

All reading commands take `--json` (with a `schema_version`) and `--offline`.

## Dashboard

```
┌ which-model ─────────────────────────────── updated 12m ago ⟳ ┐
│  BEST FOR CODING   GPT-6.3 Astra            OpenAI · Dec 11    │
│  first in 3 of 4 coding sources · Opus 5.6 pending in 2        │
├ Ranking ───────────────────┬ Your tools ───────────────────────┤
│ 1 GPT-6.3 Astra    4/4     │ ✗ Codex 0.170.0 → 0.180.0         │
│ 2 Claude Opus 5.6  2/4     │ ✓ Claude Code 2.1.300             │
│ 3 Claude Fable 5.2 4/4     ├ Launches ─────────────────────────┤
│ 4 Claude Opus 5.5  4/4     │ Dec 21 Claude Opus 5.6            │
│                            │ Dec 18 Gemini Helium              │
├ Hands-on ──────────────────┴───────────────────────────────────┤
│ Dec 15 GPT-6.3 Astra is a beast at video creation…   953 pts   │
│ Dec 21 Opus 5.6 blocks any research in number the…   718 pts   │
└ ↑↓ move  ⏎ details  o open post  r refresh  tab pane  q quit ──┘
```

Status never relies on color alone. It works at 80x24 and respects `NO_COLOR`.

## Rumors

An item becomes a rumor when its title names a tracked model family with a
version or codename that isn't in the catalog (for example `GPT-6.4` or
`Gemini 4 <Word>`). Items about the same name are grouped, keeping the earliest.
Every rumor says "unconfirmed" and links to its source. A rumor becomes "listed"
or "released" when a later stage shows the model, and disappears after 60 days
without a new mention. Rumors never affect the ranking or `check`.

## Hands-on reports

Each report shows the date, model, title, source, link, and points and comments
where there are any. Newest first; `show <model>` lists the most discussed
first. The same link from two sources appears once. Titles are quoted as
written, with no sentiment score or summary, because both would need judgment
the app can't make repeatably. Loud posts skew negative, so the section says
these are individual experiences. They never affect the ranking. The skill can
have an agent read and summarize them on request.

## Launch posts

A post counts as a launch when its title or URL names a catalog model or
matches the lab's model-name pattern. `show` extracts the summary and any
benchmark table from the post, under "Claimed by <lab>". If a post can't be
parsed, show its title, date and link rather than guess.

## Speed and failure

- First paint from cache under 50 ms; full refresh under 10 s, with a 15 s
  limit per source. METR's feed took 13 s once, so nothing waits on one source.
- The dashboard refreshes in the background. Other commands print at once if the
  cache is fresh; if it's over 6 hours old they wait up to 5 s for updates, then
  print what they have with each source's age. With no cache they wait up to 15 s.
  `--offline` never waits. No background process is left running.
- Cache: one file per source in `~/.cache/which-model/`, holding parsed data,
  fetch time and ETag, written atomically.
- A failed source keeps its last good data, marked with its age.
- A source that parses to zero rows, or under half its previous count, is a
  failure, not an update.
- With no cache and no network, it says so and exits 2.

## Schedule

`schedule install` writes a LaunchAgent that runs `refresh --notify`. It sends
a macOS notification only when the winner changes, a tracked lab launches a
model, or a tool falls behind. Each event notifies once, and the first run only
records a baseline. Rumors and reports don't
notify.

## Skill

`which-model`, bundled in the repo. It tells agents to run `top --json` or
`check --json` before recommending a model or answering "what's the best or
latest model", to state ties and data age, to never
present a rumor as a release, and never to change settings or
upgrade tools without asking.

## Technical choices (Claude's calls)

- Rust, ratatui (Kevin's choice), clap, serde. Blocking HTTP on threads rather
  than an async runtime: about 20 requests don't need one.
- One crate. Each source is a module with a pure `parse(bytes)` function, tested
  against a saved fixture, so tests never touch the network.
- Ranking is a pure function with tests for ties, missing sources, too-new
  models, and the live data from 2026-12-23.
- `make check` runs format, clippy and tests, as in agentd. GitHub Actions runs
  the same, plus a daily live-source check, so a changed page is noticed.
- MIT license. README credits Epoch AI and Arena, as CC-BY requires.

## Where it lives

- Repo: public at `github.com/program247365/which-model`.
- Dotfiles: a Brewfile line and `which-model/install.darwin.sh`, following
  agentd: skip if missing, otherwise run `schedule install` and `skill install`.
- Release through the existing `program247365/tap`.

Creating the public repo, pushing, and changing the tap or dotfiles each wait
for Kevin's go-ahead.

## Left to the builder

Module layout, crate versions, colors, exact wording, HTML selectors, and the
README's structure (it must open with a real recording of the dashboard).

## Changes made while building

- **Hacker News is searched twice, not once per model family.** Each request
  took anywhere from half a second to eleven, so fourteen of them nearly always
  included a slow one. Two combined searches return the same stories.
- **A model no catalog lists isn't ranked.** The snapshot has Kimi K3.2 Flash in
  8th place, but neither its maker's list nor OpenRouter has it, so nothing
  shows that it is available. `top` names such a model below the ranking.
- **Launches must fall near the release.** A post counts as a launch only from
  3 days before the model's release date to 14 days after. Labs name their
  models in customer stories for months.
- **A launch nobody can use says so**, for example a limited-access model.
- **Posts are kept for 90 days** after they leave a feed, because several feeds
  show only their latest few.
- **An unranked model in use is "unknown", not "behind"**, when no test compares
  it with its lab's best.
- **`skill install` skips a tool whose settings folder doesn't exist**, and
  leaves alone a skill file it didn't write.
- **The LaunchAgent keeps the PATH from install time**, because launchd's own
  doesn't include the folder where Claude Code is often installed.
- **A lab's own post outranks a marketplace listing.** A model that only
  OpenRouter lists counts as launched once its lab announces it.
- **Using a model too new to rank is fine.** `check` doesn't compare it, because
  one early score is too little to send anyone back to an older model.
- **"Up to date" needs a version check from the last 7 days.** Older than that,
  `check` says it couldn't tell.
