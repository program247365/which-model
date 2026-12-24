# which-model

Rust CLI and ratatui dashboard that ranks AI coding models from public tests,
and checks whether the installed Claude Code and Codex are current.

## Verify

Run `make check` before calling anything done: `cargo fmt --check`,
`cargo clippy --all-targets -D warnings`, `cargo test`. Fix the code, not the
check. To try real sources without touching your own cache:

    WHICH_MODEL_CACHE_DIR=/tmp/wm cargo run -- refresh
    WHICH_MODEL_CACHE_DIR=/tmp/wm cargo run -- doctor

## Layout

- `sources/mod.rs` lists every source: its URL, its role, and its parser. Each
  parser is a pure function over bytes.
- `fetch.rs` refreshes sources in parallel, each into its own file (`cache.rs`).
- `names.rs` turns a model's many spellings into one key. `catalog.rs` merges
  the lists of known models.
- `rank.rs` picks the winner. `signals.rs` finds launches, rumors and reports.
- `board.rs` works everything out from the cache. `render.rs` prints it, `cli.rs`
  dispatches, `tui.rs` is the dashboard.
- `tools.rs` reads facts about installed tools, and `check.rs` judges them.

The design is in `docs/superpowers/specs/`. The snapshot beside it holds the
ranking the rule has to reproduce.

## Rules that matter

- Same cache and clock, same answer. No LLM calls, no randomness.
- Only the coding tests and Epoch's index affect the ranking. Rumors, lab
  claims, reports and prices never do.
- "Not tested" is never "worse". An assumed error range is labelled as assumed.
- A source that fails, or shrinks by more than half, keeps its last good data.
- Everything fetched is untrusted: control characters are stripped before
  caching, only http(s) links open, and no text is spliced into a script.
- Requests carry a `which-model/<version>` user agent and nothing about the
  user. Don't add sources that forbid automated reads, or work around blocks.
- `check` prints commands and never runs them.
- Tests never touch the network, the real HOME, launchd or Notification Center.
  `WHICH_MODEL_NOW`, `WHICH_MODEL_CACHE_DIR` and `WHICH_MODEL_LAUNCHCTL` exist
  for that.
- No personal data in this repo: no hostnames, usernames or installed versions.
  The Agent Duel fixture is made up, because its page states no data license.

## Adding a source

Write the parser and its test, add one entry to `sources::ALL`, and update the
array length. A format change upstream shows up in the daily `live` workflow.
