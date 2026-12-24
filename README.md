# which-model

Which AI model is best for coding right now, and are your tools using it?

![The which-model dashboard: the best model for coding, the ranking behind it, whether Claude Code and Codex are up to date, recent launches, and posts from people using the models](docs/demo.gif)

New models arrive every couple of weeks, and every lab says its own is the
best. `which-model` compares independent coding tests, names a winner, and says
so when it's too close to call. Then it checks whether the Claude Code and
Codex on your machine are current and set to their best model.

- **Fast.** Opens from its cache in under 50 ms. Updating all 29 sources usually
  takes a few seconds.
- **Honest.** Ties are ties. "Not tested yet" never counts as "worse". A lab's
  claims about its own model never count at all.
- **Repeatable.** The same data always gives the same answer. No AI is involved
  in the ranking, and there are no API keys or accounts.
- **Private.** It sends plain requests for public pages, and nothing about you.

## Install

```sh
brew install program247365/tap/which-model
```

Or from source, with Rust 1.89 or later:

```sh
cargo install --git https://github.com/program247365/which-model
```

Then run `which-model`.

## Is my setup current?

```console
$ which-model check
Best for coding: GPT-6.3 Astra (OpenAI)
  You can use it in Codex after upgrading to 0.177.0 or later.

✓ Claude Code  2.1.300  up to date
    Model: Claude Opus 5.6 (last used Dec 23)
✗ Codex  0.170.0 → 0.180.0  behind
    Model: GPT-6.3 Astra (set in settings)
    0.180.0 is available.
    To fix: brew upgrade codex
```

Each tool is compared with the best model from its own lab. `check` never
changes anything: it prints the command, and you decide.

It exits 0 when everything is fine, 1 when something is behind, and 2 when it
couldn't tell, so it works in scripts:

```sh
which-model check > /dev/null || echo "Time to upgrade"
```

## Commands

| Command | What you get |
|---|---|
| `which-model` | The dashboard, or the `top` summary when piped |
| `which-model top` | The ranking and its evidence. `--open` for open weights, `--for overall` for general ability |
| `which-model check` | Are Claude Code and Codex current, and on their best model? |
| `which-model news` | Launches from OpenAI, Anthropic, Google, xAI and Mistral. `--all` adds their other posts |
| `which-model rumors` | Unreleased models, who reported each one first, and a link |
| `which-model reports [model]` | Posts from people using the models |
| `which-model show <model>` | One model: scores, price, launch post, the lab's claims, and reports |
| `which-model refresh` | Update now |
| `which-model schedule install` | Update every 6 hours, with notifications (macOS) |
| `which-model skill install` | Teach Claude Code and Codex to use this command |
| `which-model doctor` | Is every source working, and how old is its data? |

Reading commands take `--json` for scripts and `--offline` to skip the network.

In the dashboard: arrows move, `tab` changes pane, `enter` opens details, `o`
opens the post in your browser, `r` refreshes, and `q` quits.

## Run it on a schedule

```sh
which-model schedule install              # every 6 hours
which-model schedule install --every 1d
which-model schedule status
which-model schedule uninstall
```

You get a macOS notification when the best model changes, when a lab launches a
model, or when one of your tools falls behind. Each is sent once. Rumors don't
notify.

On Linux, use cron: `0 */6 * * * which-model refresh`.

## Let your coding agent ask

An agent's training data is older than the models you use, so it recommends old
ones. `which-model skill install` adds a skill to Claude Code and Codex. When
you ask "what's the best model for this?" or "is there anything new?", the
agent runs `which-model` and answers from today's data, with ties and data age.

## How the winner is chosen

Four public tests score models on coding work:

| Test | What it measures |
|---|---|
| [CursorBench](https://cursor.com/cursorbench) | Unclear, multi-file tasks from real Cursor sessions |
| [Arena WebDev](https://arena.ai/leaderboard) | People choosing the better of two web apps |
| [Arena Agent](https://arena.ai/leaderboard), code | Signals from real agent sessions, such as whether the task got done |
| [Agent Duel](https://agentduel.com/leaderboard) | People voting blind between two agents' work |

1. A model needs scores from **at least two** of them, and has to be available
   to everyone. A model still in limited release isn't ranked.
2. Every pair of models is compared on the tests they **both** took. A test
   votes for one only when the two error ranges don't overlap. Otherwise it's a
   tie.
3. If a pair shares fewer than two tests, the
   [Epoch Capabilities Index](https://epoch.ai/eci) gets a vote too.
4. The model beaten by the **fewest** others wins. Any model that ties with it
   is named beside it as close.

A test whose newest data is over 45 days old still shows, but stops voting. If
fewer than two tests are usable, there is no winner, and it says why.

CursorBench doesn't publish an error range, so `which-model` assumes ±2 points
and marks it as assumed. That number matters. On December 23, 2026, ±2 made
Claude Opus 5.6 "close" to GPT-6.3 Astra, and ±1 would have made it "beaten".

## Rumors, claims and opinions

These are shown because they're useful. They never affect the ranking.

- **Rumors** come from [TestingCatalog](https://www.testingcatalog.com), Hacker
  News, new listings on OpenRouter, and model names inside the Claude Code
  program itself. Each is marked unconfirmed, with a link. `doctor` keeps score
  of how many days early each source was.
- **Claims** are the lab's own numbers from its launch post, under "Claimed by".
- **Reports** are posts from Hacker News and seven writers who test models.
  They're individual experiences, and angry posts travel furthest.

## When something breaks

Sources change without warning. If one fails, or suddenly returns less than
half of what it did, `which-model` keeps its last good data, shows its age, and
carries on with the rest. `which-model doctor` shows what's wrong. It also lists
scored models whose names it couldn't match: if you recognize one, add a line to
[`aliases.toml`](aliases.toml) and open a pull request.

The cache is in `~/.cache/which-model`. It's safe to delete, though `doctor`
forgets its record of who was early.

## Privacy

`check` runs `claude --version` and `codex --version`, and reads their settings.
If no model is set there, it finds the model name in your latest session file.
All of that stays on your machine.

## Contributing

`make check` runs the formatter, linter and tests. Tests never use the network.
See [AGENTS.md](AGENTS.md) for how the code is laid out, and
[the design](docs/superpowers/specs/2026-12-23-which-model-design.md) for why.

## Credits

The scores are the work of others:

- [Epoch AI](https://epoch.ai/data) publishes the Epoch Capabilities Index and
  the CursorBench data, under [CC BY](https://creativecommons.org/licenses/by/4.0/).
- [Arena](https://arena.ai) publishes its
  [leaderboard dataset](https://huggingface.co/datasets/lmarena-ai/leaderboard-dataset),
  also under CC BY.
- [Agent Duel](https://agentduel.com) is by [micjm](https://micjm.com).
- [models.dev](https://models.dev) and [OpenRouter](https://openrouter.ai) list
  models, prices and release dates.

`which-model` combines these scores in its own way. None of these projects
endorse it.

MIT licensed. See [LICENSE](LICENSE).
