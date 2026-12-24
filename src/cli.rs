//! Commands, their options, and exit codes.

use crate::board::{Board, Standings};
use crate::cache::Cache;
use crate::catalog::{Catalog, Known, Lab};
use crate::check;
use crate::claims::{self, Claims};
use crate::doctor;
use crate::fetch::{self, Http, Web};
use crate::names::key;
use crate::render::{self, Style};
use crate::signals::REPORT_DAYS;
use crate::sources::ALL;
use crate::tools::{self, Env};
use anyhow::{anyhow, bail, Context as _, Result};
use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::Timestamp;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

const SCHEMA_VERSION: u32 = 1;

#[derive(Parser)]
#[command(
    version,
    about = "Which AI coding model is best right now, and are your tools using it?",
    after_help = "With no command: a dashboard on a terminal, the `top` summary otherwise."
)]
struct Cli {
    #[command(flatten)]
    read: Read,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Args, Clone, Copy, Default)]
struct Read {
    /// Print JSON
    #[arg(long)]
    json: bool,
    /// Use only what is already cached
    #[arg(long)]
    offline: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Purpose {
    Coding,
    Overall,
}

#[derive(Clone, Copy, ValueEnum)]
enum LabName {
    Openai,
    Anthropic,
    Google,
    Xai,
    Mistral,
}

impl From<LabName> for Lab {
    fn from(name: LabName) -> Lab {
        match name {
            LabName::Openai => Lab::OpenAI,
            LabName::Anthropic => Lab::Anthropic,
            LabName::Google => Lab::Google,
            LabName::Xai => Lab::Xai,
            LabName::Mistral => Lab::Mistral,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// The best model, the runners-up, and the evidence
    Top {
        /// Rank for coding agents, or by Epoch's overall index
        #[arg(long = "for", value_enum, default_value = "coding")]
        purpose: Purpose,
        /// Only models with open weights
        #[arg(long)]
        open: bool,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[command(flatten)]
        read: Read,
    },
    /// Are Claude Code and Codex current, and set to their best model?
    ///
    /// Exits 1 if one is behind, 2 if something couldn't be checked.
    Check {
        #[command(flatten)]
        read: Read,
    },
    /// Model launches from the labs
    News {
        #[arg(long, value_enum)]
        lab: Option<LabName>,
        /// Include the labs' other posts
        #[arg(long)]
        all: bool,
        #[arg(long, default_value_t = 15)]
        limit: usize,
        #[command(flatten)]
        read: Read,
    },
    /// What people say after using the models
    Reports {
        /// Only posts about this model
        model: Option<String>,
        #[arg(long, default_value_t = REPORT_DAYS)]
        days: i64,
        #[arg(long, default_value_t = 20)]
        limit: usize,
        #[command(flatten)]
        read: Read,
    },
    /// Unreleased models people are talking about
    Rumors {
        #[command(flatten)]
        read: Read,
    },
    /// Everything about one model
    Show {
        model: String,
        #[command(flatten)]
        read: Read,
    },
    /// Update the cache now
    Refresh {
        /// Accept a source even if it lost most of its rows
        #[arg(long)]
        force: bool,
    },
    /// Each source's health and age, and names that match no known model
    ///
    /// Exits 1 if a source is failing.
    Doctor {
        #[command(flatten)]
        read: Read,
    },
}

/// What a command prints, and the code it exits with.
struct Done {
    text: String,
    code: u8,
}

impl From<String> for Done {
    fn from(text: String) -> Done {
        Done { text, code: 0 }
    }
}

struct Context {
    cache: Cache,
    now: Timestamp,
    read: Read,
    style: Style,
}

pub fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli) {
        Ok(done) => {
            // The reader may have left early, as `head` does. That's fine.
            let _ = std::io::stdout().write_all(done.text.as_bytes());
            ExitCode::from(done.code)
        }
        Err(e) => {
            eprintln!("which-model: {e:#}");
            ExitCode::from(2)
        }
    }
}

fn home() -> Result<PathBuf> {
    std::env::home_dir().context("HOME isn't set")
}

/// Set in tests, and to replay a past day's cache.
fn clock() -> Result<Timestamp> {
    match std::env::var("WHICH_MODEL_NOW") {
        Ok(at) => at.parse().context("WHICH_MODEL_NOW isn't a timestamp"),
        Err(_) => Ok(Timestamp::now()),
    }
}

fn run(cli: Cli) -> Result<Done> {
    let dir = match std::env::var_os("WHICH_MODEL_CACHE_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => home()?.join(".cache/which-model"),
    };
    let no_color = std::env::var_os("NO_COLOR").is_some_and(|v| !v.is_empty());
    let mut ctx = Context {
        cache: Cache::new(dir),
        now: clock()?,
        read: cli.read,
        style: Style {
            on: std::io::stdout().is_terminal() && !no_color,
        },
    };
    let command = cli.command.unwrap_or(Command::Top {
        purpose: Purpose::Coding,
        open: false,
        limit: 10,
        read: cli.read,
    });
    let mut with = |read: Read| {
        ctx.read.json |= read.json;
        ctx.read.offline |= read.offline;
    };
    match command {
        Command::Top {
            purpose,
            open,
            limit,
            read,
        } => {
            with(read);
            top(&ctx, purpose, open, limit)
        }
        Command::Check { read } => {
            with(read);
            check(&ctx)
        }
        Command::News {
            lab,
            all,
            limit,
            read,
        } => {
            with(read);
            news(&ctx, lab.map(Lab::from), all, limit)
        }
        Command::Reports {
            model,
            days,
            limit,
            read,
        } => {
            with(read);
            reports(&ctx, model.as_deref(), days, limit)
        }
        Command::Rumors { read } => {
            with(read);
            let board = ctx.board()?;
            ctx.print(&board, json!({ "rumors": board.rumors }), |b, style| {
                render::rumors(&b.rumors, b, style)
            })
        }
        Command::Show { model, read } => {
            with(read);
            show(&ctx, &model)
        }
        Command::Refresh { force } => refresh(&ctx, force),
        Command::Doctor { read } => {
            with(read);
            let board = ctx.board()?;
            let diagnosis = doctor::examine(&ctx.cache, &board);
            let done = ctx.print(&board, serde_json::to_value(&diagnosis)?, |b, style| {
                render::doctor(&diagnosis, b, style)
            })?;
            Ok(Done {
                code: diagnosis.exit_code(),
                ..done
            })
        }
    }
}

impl Context {
    /// The board, refreshed first if it is stale and we're allowed to wait.
    fn board(&self) -> Result<Board> {
        if !self.read.offline {
            let stale = ALL
                .iter()
                .any(|s| !fetch::is_fresh(self.cache.load(s.id).as_ref(), self.now));
            if stale {
                let terminal = std::io::stderr().is_terminal();
                if terminal {
                    eprint!("Updating…");
                }
                fetch::ensure(&self.cache, Arc::new(Web::new()), &ALL, self.now);
                if terminal {
                    eprint!("\r\u{1b}[K");
                }
                let board = Board::load(&self.cache, self.now);
                doctor::record_first_seen(&self.cache, &board)?;
            }
        }
        let board = Board::load(&self.cache, self.now);
        if !board.has_data() {
            bail!("no data yet, and none could be fetched. Try `which-model refresh` when you're online.");
        }
        Ok(board)
    }

    fn print(
        &self,
        board: &Board,
        fields: Value,
        text: impl FnOnce(&Board, Style) -> String,
    ) -> Result<Done> {
        if !self.read.json {
            return Ok(text(board, self.style).into());
        }
        let mut out = json!({
            "schema_version": SCHEMA_VERSION,
            "generated_at": board.now,
            "updated_at": board.sources.iter().filter_map(|s| s.fetched_at).max(),
        });
        if let (Value::Object(out), Value::Object(fields)) = (&mut out, fields) {
            out.extend(fields);
        }
        Ok(format!("{}\n", serde_json::to_string_pretty(&out)?).into())
    }
}

fn top(ctx: &Context, purpose: Purpose, open: bool, limit: usize) -> Result<Done> {
    let board = ctx.board()?;
    let mut standings: Standings = match (purpose, open) {
        (Purpose::Coding, false) => board.coding.clone(),
        (Purpose::Coding, true) => board.standings(true),
        (Purpose::Overall, _) => board.overall(open),
    };
    let mut what = match (purpose, open) {
        (Purpose::Coding, false) => "for coding",
        (Purpose::Coding, true) => "open-weights model for coding",
        (Purpose::Overall, false) => "overall",
        (Purpose::Overall, true) => "open-weights model overall",
    };
    let mut fallback = None;
    if purpose == Purpose::Coding && standings.pick.is_none() {
        // Too little to call a coding winner. The overall index still helps.
        fallback = standings.no_pick.clone();
        standings = board.overall(open);
        what = if open {
            "open-weights model overall"
        } else {
            "overall"
        };
    }
    standings.ranking.truncate(limit);
    if ctx.read.json && fallback.is_some() {
        standings.pick = None;
        standings.close.clear();
        standings.no_pick = fallback.clone();
    }
    let fields = json!({
        "for": if purpose == Purpose::Coding { "coding" } else { "overall" },
        "open_weights_only": open,
        "pick": standings.pick,
        "no_pick": standings.no_pick,
        "close": standings.close,
        "ranking": standings.ranking,
        "ranked_by": if fallback.is_some() || purpose == Purpose::Overall { "overall" } else { "coding" },
        "too_new": board.too_new,
        "unlisted": board.unlisted,
        "sources": board.sources.iter().filter(|s| s.votes.is_some()).collect::<Vec<_>>(),
    });
    ctx.print(&board, fields, |b, style| {
        let reason = fallback.map_or(String::new(), |why| format!("No pick for coding: {why}.\n"));
        reason + &render::top(b, &standings, what, limit, style)
    })
}

/// Where the tools keep their settings, honoring the variables that move them.
fn environment() -> Result<Env> {
    let dir = |variable: &str, default: &str| -> Result<PathBuf> {
        match std::env::var_os(variable).filter(|v| !v.is_empty()) {
            Some(dir) => Ok(dir.into()),
            None => Ok(home()?.join(default)),
        }
    };
    Ok(Env {
        path: std::env::var_os("PATH").unwrap_or_default(),
        claude_dir: dir("CLAUDE_CONFIG_DIR", ".claude")?,
        codex_dir: dir("CODEX_HOME", ".codex")?,
    })
}

fn check(ctx: &Context) -> Result<Done> {
    let board = ctx.board()?;
    let facts = tools::inspect(&environment()?, &ctx.cache, ctx.now);
    let report = check::evaluate(&facts, &board);
    let done = ctx.print(&board, serde_json::to_value(&report)?, |b, style| {
        render::check(&report, b, style)
    })?;
    Ok(Done {
        code: report.exit_code(),
        ..done
    })
}

fn news(ctx: &Context, lab: Option<Lab>, all: bool, limit: usize) -> Result<Done> {
    let board = ctx.board()?;
    let wanted = |l: Lab| lab.is_none_or(|lab| lab == l);
    if all {
        let mut posts = board.lab_posts();
        posts.retain(|(lab, _)| wanted(*lab));
        posts.truncate(limit);
        let fields: Vec<Value> = posts
            .iter()
            .map(|(lab, p)| json!({ "lab": lab, "at": p.at, "title": p.title, "url": p.url }))
            .collect();
        return ctx.print(&board, json!({ "posts": fields }), |b, style| {
            render::posts(&posts, b, style)
        });
    }
    let launches = board.launches.iter().filter(|l| wanted(l.lab));
    let launches: Vec<_> = launches.take(limit).collect();
    ctx.print(&board, json!({ "launches": launches }), |b, style| {
        render::news(&launches, b, style)
    })
}

fn reports(ctx: &Context, model: Option<&str>, days: i64, limit: usize) -> Result<Done> {
    let board = ctx.board()?;
    let mut reports = board.reports(days);
    if let Some(model) = model {
        let wanted = &find(model, &board)?.key;
        reports.retain(|r| r.models.iter().any(|m| m.key == *wanted));
    }
    reports.truncate(limit);
    let fields = json!({ "note": render::INDIVIDUAL, "reports": reports });
    ctx.print(&board, fields, |b, style| {
        render::reports(&reports, b, style)
    })
}

fn show(ctx: &Context, query: &str) -> Result<Done> {
    let board = ctx.board()?;
    let model = find(query, &board)?;
    let row = board.row(model);
    let launch = board
        .launches
        .iter()
        .find(|l| l.models.iter().any(|m| m.key == model.key));
    let claims = launch.map_or(Claims::default(), |l| read_claims(ctx, &l.url));
    let mut reports = board.reports(REPORT_DAYS);
    reports.retain(|r| r.models.iter().any(|m| m.key == model.key));
    reports.sort_by(|a, b| b.points.cmp(&a.points).then(b.at.cmp(&a.at)));
    let fields = json!({
        "model": model,
        "place": board.coding.ranking.iter().position(|r| r.key == model.key).map(|p| p + 1),
        "scores": row.scores,
        "launch": launch,
        "claimed_by_lab": claims,
        "reports": reports,
    });
    ctx.print(&board, fields, |b, style| {
        render::show(b, model, &row, launch, &claims, &reports, style)
    })
}

/// The lab's own numbers, read once from its launch post and then cached.
fn read_claims(ctx: &Context, url: &str) -> Claims {
    // A changelog page describes itself, not the model.
    if url.contains("release-notes") || url.contains("changelog") {
        return Claims::default();
    }
    const STATE: &str = "claims";
    let mut known: BTreeMap<String, Claims> = ctx.cache.read_state(STATE).unwrap_or_default();
    if let Some(claims) = known.get(url) {
        return claims.clone();
    }
    if ctx.read.offline {
        return Claims::default();
    }
    let Ok(page) = Web::new().get(url, None, Duration::from_secs(5)) else {
        return Claims::default();
    };
    let claims = match page.status {
        200 => claims::parse(&String::from_utf8_lossy(&page.body)),
        // OpenAI refuses automated reads of its posts. Don't ask again.
        400..=499 => Claims::default(),
        _ => return Claims::default(),
    };
    known.insert(url.to_string(), claims.clone());
    let _ = ctx.cache.write_state(STATE, &known);
    claims
}

fn find<'a>(query: &str, board: &'a Board) -> Result<&'a Known> {
    let wanted = key(query);
    if let Some(model) = board.catalog.get(&wanted) {
        return Ok(model);
    }
    if let Some(r) = board.rumors.iter().find(|r| r.key == wanted) {
        bail!("{} is unconfirmed. See `which-model rumors`.", r.name);
    }
    let close = suggestions(&wanted, &board.catalog);
    Err(if close.is_empty() {
        anyhow!("no model is called \"{query}\"")
    } else {
        anyhow!(
            "no model is called \"{query}\". Did you mean {}?",
            close.join(", ")
        )
    })
}

/// Models sharing the most words with the query, newest first.
fn suggestions(wanted: &str, catalog: &Catalog) -> Vec<String> {
    let words: Vec<&str> = wanted.split('-').collect();
    let mut scored: Vec<(usize, &Known)> = catalog
        .iter()
        .filter(|m| m.key.split('-').any(|w| words[0] == w))
        .map(|m| {
            let shared = m.key.split('-').filter(|w| words.contains(w)).count();
            (shared, m)
        })
        .collect();
    scored.sort_by(|(a, x), (b, y)| b.cmp(a).then(y.released.cmp(&x.released)));
    let mut names: Vec<String> = scored.into_iter().map(|(_, m)| m.name.clone()).collect();
    names.dedup();
    names.truncate(5);
    names
}

fn refresh(ctx: &Context, force: bool) -> Result<Done> {
    let started = std::time::Instant::now();
    let sources = ALL.iter().collect();
    let done = fetch::start(&ctx.cache, Arc::new(Web::new()), sources, ctx.now, force);
    let mut failed: Vec<String> = Vec::new();
    for d in done {
        if let Some(error) = d.error {
            failed.push(format!("  {}: {error}", d.source.title));
        }
    }
    let board = Board::load(&ctx.cache, ctx.now);
    doctor::record_first_seen(&ctx.cache, &board)?;
    let updated = ALL.len() - failed.len();
    let mut text = format!(
        "Updated {updated} of {} sources in {:.1} s.\n",
        ALL.len(),
        started.elapsed().as_secs_f32()
    );
    if !failed.is_empty() {
        failed.sort();
        text += &format!("These kept their last good data:\n{}\n", failed.join("\n"));
    }
    Ok(Done {
        text,
        code: if updated == 0 { 2 } else { 0 },
    })
}
