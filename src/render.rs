//! Plain text for people. JSON comes straight from the board's own types.

use crate::board::{is_available, Board, Cell, Row, Standings};
use crate::catalog::{Known, Lab};
use crate::check::{Report as CheckReport, State, ToolReport};
use crate::claims::{ClaimTable, Claims};
use crate::doctor::Diagnosis;
use crate::rank::Score;
use crate::signals::{Launch, Named, Report, Rumor, Stage};
use crate::sources::Post;
use crate::tools::is_older;
use jiff::civil::Date;
use jiff::tz::TimeZone;
use jiff::Timestamp;
use std::collections::BTreeMap;
use std::fmt::Write;

/// Bold and dim, when the output is a terminal that wants them.
#[derive(Clone, Copy, Debug, Default)]
pub struct Style {
    pub on: bool,
}

impl Style {
    fn wrap(self, code: &str, text: &str) -> String {
        if self.on {
            format!("\u{1b}[{code}m{text}\u{1b}[0m")
        } else {
            text.to_string()
        }
    }

    pub fn bold(self, text: &str) -> String {
        self.wrap("1", text)
    }

    pub fn dim(self, text: &str) -> String {
        self.wrap("2", text)
    }
}

pub fn date(date: Date, now: Timestamp) -> String {
    let this_year = now.to_zoned_datetime(TimeZone::UTC).year() == date.year();
    let format = if this_year { "%b %-d" } else { "%b %-d, %Y" };
    date.strftime(format).to_string()
}

/// The day something was published. Many sources give only a date, which
/// reads as midnight UTC, so a local time zone would show the day before.
pub fn day(at: Timestamp, now: Timestamp) -> String {
    day_in(at, now, TimeZone::UTC)
}

/// The day of something that happened on this machine.
pub fn local_day(at: Timestamp, now: Timestamp) -> String {
    day_in(at, now, TimeZone::system())
}

fn day_in(at: Timestamp, now: Timestamp, zone: TimeZone) -> String {
    date(at.to_zoned_datetime(zone).date(), now)
}

/// "just now", "12m", "3h" or "5d".
pub fn age(at: Timestamp, now: Timestamp) -> String {
    match (now.as_second() - at.as_second()) / 60 {
        ..1 => "just now".to_string(),
        minutes @ 1..60 => format!("{minutes}m"),
        minutes @ 60..2880 => format!("{}h", minutes / 60),
        minutes => format!("{}d", minutes / 1440),
    }
}

pub fn ago(at: Timestamp, now: Timestamp) -> String {
    match age(at, now).as_str() {
        "just now" => "just now".to_string(),
        age => format!("{age} ago"),
    }
}

pub fn fit(text: &str, width: usize) -> String {
    if text.chars().count() <= width {
        return text.to_string();
    }
    let cut: String = text.chars().take(width.saturating_sub(1)).collect();
    format!("{}…", cut.trim_end())
}

pub fn list(items: &[&str]) -> String {
    match items {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Fits the dashboard's details box on an 80-column terminal.
const WIDTH: usize = 78;

/// Wraps at `WIDTH`, starting every line with the same indent.
fn wrap(text: &str, indent: &str) -> String {
    let mut out = String::new();
    let mut width = 0;
    for word in text.split_whitespace() {
        let len = word.chars().count();
        if width > 0 && indent.len() + width + 1 + len > WIDTH {
            out.push('\n');
            width = 0;
        }
        if width == 0 {
            out.push_str(indent);
        } else {
            out.push(' ');
            width += 1;
        }
        out.push_str(word);
        width += len;
    }
    out.push('\n');
    out
}

/// What the numbers mean for the pick, in a sentence or two.
pub fn evidence(standings: &Standings) -> Vec<String> {
    let mut lines = Vec::new();
    let Some(pick) = &standings.pick else {
        return lines;
    };
    if pick.voting_sources > 1 {
        let mut line = format!(
            "Highest score in {} of {} coding tests.",
            pick.first_in, pick.voting_sources
        );
        if pick.scored_by < pick.voting_sources {
            write!(line, " Scored by {}.", pick.scored_by).unwrap();
        }
        lines.push(line);
    }
    for close in &standings.close {
        lines.push(if close.pending.is_empty() {
            format!("Close: {}. Their scores overlap.", close.name)
        } else {
            let verb = if close.pending.len() == 1 {
                "hasn't"
            } else {
                "haven't"
            };
            format!(
                "Close: {}. Their scores overlap, and {} {verb} scored it yet.",
                close.name,
                list(&close.pending)
            )
        });
    }
    lines
}

const COLUMNS: [(&str, &str); 5] = [
    ("cursorbench", "Cursor*"),
    ("arena-webdev", "WebDev"),
    ("arena-agent", "Agent"),
    ("agent-duel", "Duel"),
    ("eci", "Overall"),
];

pub fn number(source: &str, value: f64) -> String {
    if source == "cursorbench" || source == "eci" {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    }
}

pub fn top(
    board: &Board,
    standings: &Standings,
    what: &str,
    limit: usize,
    open: bool,
    style: Style,
) -> String {
    let mut out = String::new();
    match &standings.pick {
        Some(pick) => {
            let released = pick.released.map_or(String::new(), |d| {
                format!(", released {}", date(d, board.now))
            });
            writeln!(
                out,
                "Best {what}: {} ({}{released})",
                style.bold(&pick.name),
                pick.vendor
            )
            .unwrap();
        }
        None => {
            let why = standings.no_pick.as_deref().unwrap_or_default();
            out.push_str(&wrap(&format!("No pick: {why}."), ""));
        }
    }
    for line in evidence(standings) {
        out.push_str(&wrap(&line, "  "));
    }

    let rows = &standings.ranking[..limit.min(standings.ranking.len())];
    if !rows.is_empty() {
        let mut header = format!("{:>3} {:<24} {:>5} {:>4}", "#", "Model", "Tests", "Lost");
        for (_, title) in COLUMNS {
            write!(header, " {title:>7}").unwrap();
        }
        writeln!(out, "\n{}", style.dim(&header)).unwrap();
    }
    let voting = board.voting_tests();
    for (i, row) in rows.iter().enumerate() {
        write!(
            out,
            "{:>3} {:<24} {:>5} {:>4}",
            i + 1,
            fit(&row.name, 24),
            format!("{}/{voting}", row.coding_sources),
            row.lost
        )
        .unwrap();
        for (id, _) in COLUMNS {
            let score = row.scores.iter().find(|c| c.source == id);
            let text = score.map_or("-".to_string(), |c| {
                let n = number(id, c.score.value);
                if c.votes {
                    n
                } else {
                    format!("({n})")
                }
            });
            write!(out, " {text:>7}").unwrap();
        }
        out.push('\n');
    }
    if !rows.is_empty() {
        out.push('\n');
        let mut notes = vec![
            "Tests: coding tests that scored it. Lost: ranked models that beat it.".to_string(),
        ];
        notes.push("* CursorBench publishes no error range, so ±2 points is assumed.".to_string());
        for s in &board.sources {
            if let (Some(false), Some(note)) = (s.votes, &s.note) {
                notes.push(format!("({}: {note}.)", s.title));
            }
        }
        for note in notes {
            out.push_str(&style.dim(wrap(&note, "").trim_end()));
            out.push('\n');
        }
    }
    let is_open = |key: &str| {
        let model = board.catalog.get(key);
        model.is_some_and(|m| m.open_weights == Some(true))
    };
    let too_new = board.too_new.iter().filter(|r| !open || is_open(&r.key));
    let too_new: Vec<&Row> = too_new.collect();
    if !too_new.is_empty() {
        let names: Vec<String> = too_new
            .iter()
            .map(|r| {
                let released = r.released.map_or(String::new(), |d| date(d, board.now));
                let tests = count(r.coding_sources, "test", "tests");
                format!("{} ({released}, {tests})", r.name)
            })
            .collect();
        let names: Vec<&str> = names.iter().map(String::as_str).collect();
        out.push_str(&wrap(&format!("Too new to call: {}.", list(&names)), ""));
    }
    if !open && !board.unlisted.is_empty() {
        let names: Vec<&str> = board.unlisted.iter().map(String::as_str).collect();
        out.push_str(&wrap(
            &format!(
                "Scores well, but no catalog shows it is released: {}.",
                list(&names)
            ),
            "",
        ));
    }
    if open && !board.trending.is_empty() {
        let names: Vec<&str> = board.trending.iter().map(|t| t.id.as_str()).collect();
        let names = names[..names.len().min(5)].join(", ");
        out.push_str(&wrap(&format!("Trending on Hugging Face: {names}."), ""));
    }
    out.push_str(&freshness(board, style));
    out
}

/// When the data was fetched, and what couldn't be.
pub fn freshness(board: &Board, style: Style) -> String {
    let newest = board.sources.iter().filter_map(|s| s.fetched_at).max();
    let mut text = match newest {
        Some(at) => format!("Updated {}.", ago(at, board.now)),
        None => "Nothing fetched yet.".to_string(),
    };
    let failing: Vec<String> = board
        .sources
        .iter()
        .filter(|s| s.error.is_some() || s.fetched_at.is_none())
        .map(|s| match s.fetched_at {
            Some(at) => format!("{} (from {})", s.title, ago(at, board.now)),
            None => format!("{} (never)", s.title),
        })
        .collect();
    if !failing.is_empty() && newest.is_some() {
        let shown: Vec<&str> = failing.iter().take(4).map(String::as_str).collect();
        write!(text, " Couldn't update {}", shown.join(", ")).unwrap();
        if failing.len() > 4 {
            write!(text, " and {} more", failing.len() - 4).unwrap();
        }
        text.push_str(". See `which-model doctor`.");
    }
    style.dim(wrap(&text, "").trim_end()) + "\n"
}

pub fn names(models: &[Named]) -> String {
    let names: Vec<&str> = models.iter().map(|m| m.name.as_str()).collect();
    names.join(", ")
}

/// The model's name, saying so if the public can't use it.
pub fn availability(m: &Named, board: &Board) -> String {
    match board.catalog.get(&m.key) {
        // A marketplace listing alone doesn't tell who can use it.
        Some(known) if !known.only_listed && !is_available(known, board.now) => {
            format!("{} (not generally available)", m.name)
        }
        _ => m.name.clone(),
    }
}

/// The models in a launch, saying which of them the public can't use.
pub fn launched(launch: &Launch, board: &Board) -> String {
    launch
        .models
        .iter()
        .map(|m| availability(m, board))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn news(launches: &[&Launch], board: &Board, style: Style) -> String {
    let mut out = String::new();
    for l in launches {
        writeln!(
            out,
            "{:<7} {}  {}",
            date(l.date, board.now),
            style.bold(&launched(l, board)),
            style.dim(l.lab.name())
        )
        .unwrap();
        writeln!(out, "        {}\n        {}", l.title, l.url).unwrap();
    }
    if launches.is_empty() {
        out.push_str("No launches found.\n");
    }
    out + &freshness(board, style)
}

pub fn posts(posts: &[(Lab, &Post)], board: &Board, style: Style) -> String {
    let mut out = String::new();
    for (lab, p) in posts {
        let when = day(p.at, board.now);
        writeln!(out, "{when:<7} {}  {}", style.dim(lab.name()), p.title).unwrap();
        writeln!(out, "        {}", p.url).unwrap();
    }
    if posts.is_empty() {
        out.push_str("No posts found.\n");
    }
    out + &freshness(board, style)
}

pub const INDIVIDUAL: &str =
    "These are individual experiences, and loud posts skew negative. They don't affect the ranking.";

fn report(r: &Report, now: Timestamp, style: Style) -> String {
    let mut about = r.source.clone();
    if let Some(points) = r.points {
        write!(about, " · {}", count(points as usize, "point", "points")).unwrap();
    }
    if let Some(comments) = r.comments {
        write!(
            about,
            ", {}",
            count(comments as usize, "comment", "comments")
        )
        .unwrap();
    }
    if r.models.len() <= 3 {
        write!(about, " · {}", names(&r.models)).unwrap();
    } else {
        write!(about, " · mentions {} models", r.models.len()).unwrap();
    }
    let mut out = format!("{:<7} {}\n", day(r.at, now), style.bold(&r.title));
    writeln!(out, "        {}\n        {}", style.dim(&about), r.url).unwrap();
    if let Some(discussion) = r.discussion.as_ref().filter(|d| **d != r.url) {
        writeln!(out, "        {discussion}").unwrap();
    }
    out
}

pub fn reports(reports: &[Report], board: &Board, style: Style) -> String {
    let mut out = wrap(INDIVIDUAL, "");
    out.push('\n');
    for r in reports {
        out.push_str(&report(r, board.now, style));
    }
    if reports.is_empty() {
        out.push_str("No reports found.\n");
    }
    out + &freshness(board, style)
}

pub fn stage(stage: Stage) -> &'static str {
    match stage {
        Stage::Rumor => "unconfirmed",
        Stage::Listed => "listed, unconfirmed by the lab",
        Stage::Released => "released",
    }
}

pub fn rumors(rumors: &[Rumor], board: &Board, style: Style) -> String {
    let mut out = String::new();
    for r in rumors {
        writeln!(
            out,
            "{} ({}): {}",
            style.bold(&r.name),
            r.lab.name(),
            stage(r.stage)
        )
        .unwrap();
        let more = match r.posts {
            0 | 1 => String::new(),
            n => format!(", {n} posts so far"),
        };
        let first = format!(
            "First seen {} by {}{more}",
            day(r.first_at, board.now),
            r.first_source
        );
        writeln!(out, "  {}\n  {}\n  {}", style.dim(&first), r.title, r.url).unwrap();
    }
    if rumors.is_empty() {
        out.push_str("No rumors in the last 60 days.\n");
    }
    out + &freshness(board, style)
}

/// A mark and a word for each state, so color is never needed.
pub fn state(state: State) -> (&'static str, &'static str) {
    match state {
        State::Current => ("✓", "up to date"),
        State::Tied => ("✓", "fine: tied with the best"),
        State::NewOption => ("✓", "fine: something new is out"),
        State::Behind => ("✗", "behind"),
        State::Unknown => ("?", "couldn't fully check"),
    }
}

/// "0.170.0 → 0.180.0", or just the version when it is the newest.
pub fn versions(t: &ToolReport) -> String {
    match (&t.installed, &t.latest) {
        (Some(installed), Some(latest)) if is_older(installed, latest) => {
            format!("{installed} → {latest}")
        }
        (Some(installed), _) => installed.clone(),
        (None, _) => "version unknown".to_string(),
    }
}

pub fn check(report: &CheckReport, board: &Board, style: Style) -> String {
    let mut out = String::new();
    if let Some(pick) = &report.pick {
        writeln!(out, "Best for coding: {}", style.bold(pick)).unwrap();
    }
    out.push_str(&wrap(
        &report.overall,
        if report.pick.is_some() { "  " } else { "" },
    ));
    out.push('\n');
    for t in &report.tools {
        let (mark, word) = state(t.state);
        let name = style.bold(t.tool);
        writeln!(out, "{mark} {name}  {}  {word}", versions(t)).unwrap();
        if let Some(model) = &t.in_use {
            let from = t.in_use_from.as_deref().unwrap_or_default();
            writeln!(out, "    Model: {model} ({from})").unwrap();
        }
        for note in &t.notes {
            out.push_str(&wrap(&format!("{}.", capitalized(note)), "    "));
        }
        for fix in &t.fixes {
            writeln!(out, "    To fix: {}", style.bold(fix)).unwrap();
        }
    }
    if !report.tools.is_empty() {
        out.push('\n');
    }
    out + &freshness(board, style)
}

fn capitalized(text: &str) -> String {
    let mut chars = text.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn price(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("${value:.0}")
    } else {
        format!("${value:.2}")
    }
}

fn range(cell: &Cell) -> String {
    let Score { value, low, high } = cell.score;
    let n = |v: f64| number(cell.source, v);
    if cell.assumed_margin {
        format!("{} ±2 (assumed)", n(value))
    } else {
        format!("{} ({} to {})", n(value), n(low), n(high))
    }
}

/// Three models fit in 80 columns. `--json` has every column in full.
fn claims_table(table: &ClaimTable, style: Style) -> String {
    let columns = table.models.len().min(3);
    let line = |first: &str, cells: Vec<&str>| {
        let mut line = format!("  {:<34}", fit(first, 34));
        for c in cells {
            write!(line, " {:>13}", fit(c, 13)).unwrap();
        }
        line + "\n"
    };
    let short = |m: &'_ String| m.strip_prefix("Claude ").unwrap_or(m).to_string();
    let models: Vec<String> = table.models[..columns].iter().map(short).collect();
    let header = line("", models.iter().map(String::as_str).collect());
    let mut out = style.dim(header.trim_end()) + "\n";
    for r in &table.rows {
        // "57.6% Xhigh effort": the number is what fits.
        let number = |v: &'_ String| v.split_whitespace().next().unwrap_or("–").to_string();
        let values: Vec<String> = r.values[..columns].iter().map(number).collect();
        out.push_str(&line(
            &r.benchmark,
            values.iter().map(String::as_str).collect(),
        ));
    }
    let more = table.models.len() - columns;
    if more > 0 {
        let more = count(more, "more column", "more columns");
        writeln!(out, "  {}", style.dim(&format!("{more} in --json"))).unwrap();
    }
    out
}

/// Where the model stands, or why it isn't ranked.
fn standing(row: &Row, model: &Known, board: &Board) -> String {
    let place = board.coding.ranking.iter().position(|r| r.key == row.key);
    if let Some(place) = place {
        let lost = board.coding.ranking[place].lost;
        let of = board.coding.ranking.len();
        let beaten = match lost {
            0 => "no ranked model beats it".to_string(),
            n => count(n, "ranked model beats it", "ranked models beat it"),
        };
        return format!("#{} of {of} for coding; {beaten}.", place + 1);
    }
    let access = model.access.as_deref().unwrap_or_default();
    if model.only_listed && board.launch_of(&model.key).is_some() {
        "Not ranked: announced, but only OpenRouter lists it so far.".to_string()
    } else if model.only_listed {
        "Not ranked: listed on OpenRouter only, so unconfirmed.".to_string()
    } else if ["Limited access", "Unreleased", "Hosted access (no API)"].contains(&access) {
        format!(
            "Not ranked: not generally available ({}).",
            access.to_lowercase()
        )
    } else {
        let tests = count(row.coding_sources, "coding test has", "coding tests have");
        format!("Not ranked: {tests} scored it, and ranking needs two.")
    }
}

pub fn show(
    board: &Board,
    model: &Known,
    row: &Row,
    launch: Option<&Launch>,
    claims: &Claims,
    reports: &[Report],
    style: Style,
) -> String {
    let mut out = format!("{}\n", style.bold(&model.name));
    let mut facts = vec![model.vendor.clone()];
    facts.extend(
        model
            .released
            .map(|d| format!("released {}", date(d, board.now))),
    );
    if let (Some(input), Some(output)) = (model.input_price, model.output_price) {
        facts.push(format!(
            "{} in, {} out per million tokens",
            price(input),
            price(output)
        ));
    }
    facts.extend(model.context.map(|c| match c {
        1_000_000.. => format!("{}M context", c / 1_000_000),
        _ => format!("{}K context", c / 1000),
    }));
    if model.open_weights == Some(true) {
        facts.push("open weights".to_string());
    }
    out.push_str(&wrap(&facts.join(" · "), ""));
    writeln!(out, "id {}\n\n{}", model.id, standing(row, model, board)).unwrap();

    for cell in &row.scores {
        let mut extra: Vec<String> = Vec::new();
        extra.extend(cell.effort.iter().map(|e| format!("{e} effort")));
        let per_task = [&cell.cost_per_task, &cell.time_per_task];
        let per_task: Vec<&str> = per_task.into_iter().flatten().map(String::as_str).collect();
        if !per_task.is_empty() {
            extra.push(format!("{} a task", per_task.join(" and ")));
        }
        if !cell.votes {
            extra.push("too old to count".to_string());
        }
        let line = format!(
            "  {:<25} {:<21} {}",
            cell.title,
            range(cell),
            extra.join(", ")
        );
        writeln!(out, "{}", line.trim_end()).unwrap();
    }

    if let Some(l) = launch {
        writeln!(
            out,
            "\n{} {}  {}\n  {}",
            style.bold("Launch"),
            date(l.date, board.now),
            l.title,
            l.url
        )
        .unwrap();
        let summary = claims.summary.as_ref().or(l.summary.as_ref());
        if summary.is_some() || claims.table.is_some() {
            let label = format!("Claimed by {}", l.lab.name());
            writeln!(out, "\n{} (not used in the ranking)", style.bold(&label)).unwrap();
        }
        if let Some(summary) = summary {
            out.push_str(&wrap(summary, "  "));
        }
        if let Some(table) = &claims.table {
            out.push_str(&claims_table(table, style));
        }
    }

    if !reports.is_empty() {
        writeln!(
            out,
            "\n{}, most discussed first",
            style.bold("Hands-on reports")
        )
        .unwrap();
        out.push_str(&style.dim(wrap(INDIVIDUAL, "").trim_end()));
        out.push('\n');
        for r in reports.iter().take(10) {
            out.push_str(&report(r, board.now, style));
        }
    }
    out.push('\n');
    out + &freshness(board, style)
}

pub fn doctor(d: &Diagnosis, board: &Board, style: Style) -> String {
    let mut out = String::new();
    let header = format!(
        "  {:<30} {:>5}  {:<9} Data from",
        "Source", "Rows", "Fetched"
    );
    writeln!(out, "{}", style.dim(&header)).unwrap();
    for s in &d.sources {
        let failing = s.error.is_some() || s.fetched_at.is_none();
        let fetched = s
            .fetched_at
            .map_or("never".to_string(), |at| age(at, board.now));
        let mut line = format!(
            "{} {:<30} {:>5}  {fetched:<9}",
            if failing { "✗" } else { "✓" },
            s.title,
            s.rows
        );
        if let Some(data) = s.data_date {
            let votes = if s.votes == Some(true) {
                "votes"
            } else {
                "doesn't vote"
            };
            write!(line, " {}, {votes}", date(data, board.now)).unwrap();
        }
        writeln!(out, "{}", line.trim_end()).unwrap();
        for why in [&s.error, &s.note].into_iter().flatten() {
            out.push_str(&wrap(&format!("{}.", capitalized(why)), "    "));
        }
    }
    if !d.unmatched.is_empty() {
        writeln!(out, "\n{}", style.bold("Names no catalog knows")).unwrap();
        out.push_str(&wrap(
            "These scores don't count. If one is a known model, add it to aliases.toml.",
            "  ",
        ));
        let mut by_source: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, source) in &d.unmatched {
            by_source.entry(source).or_default().push(name);
        }
        for (source, names) in by_source {
            out.push_str(&wrap(&format!("{source}: {}", names.join(", ")), "  "));
        }
    }
    if !d.leads.is_empty() {
        writeln!(out, "\n{}", style.bold("Named before release, in days")).unwrap();
        for lead in d.leads.iter().take(12) {
            let sources: Vec<String> = lead
                .days_early
                .iter()
                .map(|(source, days)| format!("{source} {days}"))
                .collect();
            writeln!(out, "  {:<24} {}", fit(&lead.model, 24), sources.join(", ")).unwrap();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::claims::{ClaimRow, ClaimTable};

    #[test]
    fn a_claims_table_fits_80_columns_and_keeps_its_numbers() {
        let text = |s: &[&str]| s.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let table = ClaimTable {
            models: text(&[
                "Opus 5.6",
                "Claude Sonnet 5.6",
                "GPT-6.3 Astra",
                "Gemini 4 Neon",
            ]),
            rows: vec![ClaimRow {
                benchmark: "Agentic coding FrontierCode 2.0, a very long description".into(),
                values: text(&[
                    "57.6% Xhigh effort",
                    "2,219 $4.40",
                    "–",
                    "46.2% High effort",
                ]),
            }],
        };
        let out = claims_table(&table, Style::default());
        assert!(out.lines().all(|l| l.chars().count() <= 80), "{out}");
        for part in [
            "Opus 5.6",
            "Sonnet 5.6",
            "GPT-6.3 Astra",
            " 57.6%",
            " 2,219",
            "–",
            "1 more column",
        ] {
            assert!(out.contains(part), "{part}\n{out}");
        }
        assert!(!out.contains("Xhigh"), "{out}");
    }

    #[test]
    fn the_users_own_times_are_local() {
        let at = "2026-12-24T01:30:00Z".parse().unwrap();
        let zone = TimeZone::fixed(jiff::tz::offset(-6));
        assert_eq!(day_in(at, at, zone), "Dec 23");
    }

    #[test]
    fn ages_read_naturally() {
        let now: Timestamp = "2026-12-23T12:00:00Z".parse().unwrap();
        let at = |minutes: i64| Timestamp::from_second(now.as_second() - minutes * 60).unwrap();
        let ages: Vec<_> = [0, 12, 61, 47 * 60, 49 * 60]
            .map(|m| age(at(m), now))
            .into();
        assert_eq!(ages, ["just now", "12m", "1h", "47h", "2d"]);
        assert_eq!(date("2025-03-04".parse().unwrap(), now), "Mar 4, 2025");
    }
}
