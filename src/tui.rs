//! The dashboard. It draws from the cache at once, and refreshes and checks
//! the installed tools in the background.

use crate::board::Board;
use crate::cache::Cache;
use crate::check::{self, Report, State};
use crate::claims::{self, Claims};
use crate::doctor;
use crate::fetch::{self, Done, Http};
use crate::render::{self, Style as Plain};
use crate::signals::REPORT_DAYS;
use crate::sources::{Source, ALL};
use crate::tools::{self, Env, ToolFacts};
use anyhow::Result;
use jiff::Timestamp;
use ratatui::crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, List, ListState, Paragraph};
use ratatui::Frame;
use std::collections::BTreeMap;
use std::sync::mpsc::{channel, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    None,
    Quit,
    Refresh,
    Open(String),
    /// Read the claims in this launch post, then hand them to `App::add_claims`.
    ReadClaims(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pane {
    Ranking,
    Tools,
    Launches,
    Reports,
}

const PANES: [Pane; 4] = [Pane::Ranking, Pane::Tools, Pane::Launches, Pane::Reports];

/// What the full-screen view is showing.
#[derive(Clone)]
enum Subject {
    Model(String),
    Tools,
}

struct Detail {
    subject: Subject,
    text: String,
    url: Option<String>,
    scroll: usize,
}

pub struct App {
    pub board: Board,
    pub report: Option<Report>,
    /// Sources finished and total, while a refresh runs.
    pub updating: Option<(usize, usize)>,
    pub now: Timestamp,
    reports: Vec<crate::signals::Report>,
    claims: BTreeMap<String, Claims>,
    color: bool,
    focus: usize,
    selected: [ListState; 4],
    detail: Option<Detail>,
}

impl App {
    pub fn new(board: Board, color: bool) -> App {
        let mut app = App {
            now: board.now,
            reports: Vec::new(),
            board,
            report: None,
            updating: None,
            claims: BTreeMap::new(),
            color,
            focus: 0,
            selected: Default::default(),
            detail: None,
        };
        app.board_changed();
        app
    }

    pub fn set_board(&mut self, board: Board) {
        self.now = board.now;
        self.board = board;
        self.board_changed();
    }

    fn board_changed(&mut self) {
        self.reports = self.board.reports(REPORT_DAYS);
        self.keep_selection_in_range();
        self.rebuild_detail();
    }

    pub fn set_report(&mut self, report: Report) {
        self.report = Some(report);
        self.keep_selection_in_range();
        self.rebuild_detail();
    }

    pub fn add_claims(&mut self, url: String, claims: Claims) {
        self.claims.insert(url, claims);
        self.rebuild_detail();
    }

    fn len(&self, pane: Pane) -> usize {
        match pane {
            Pane::Ranking => self.board.coding.ranking.len(),
            Pane::Tools => self.report.as_ref().map_or(0, |r| r.tools.len()),
            Pane::Launches => self.board.launches.len(),
            Pane::Reports => self.reports.len(),
        }
    }

    fn keep_selection_in_range(&mut self) {
        for (i, pane) in PANES.into_iter().enumerate() {
            let last = self.len(pane).checked_sub(1);
            let selected = self.selected[i].selected().unwrap_or(0);
            self.selected[i].select(last.map(|last| selected.min(last)));
        }
    }

    fn row(&self) -> Option<usize> {
        self.selected[self.focus].selected()
    }

    /// The link behind the selected row or the open details.
    fn url(&self) -> Option<String> {
        if let Some(detail) = &self.detail {
            return detail.url.clone();
        }
        let row = self.row()?;
        match PANES[self.focus] {
            Pane::Ranking => self.launch_url(&self.board.coding.ranking.get(row)?.key),
            Pane::Tools => None,
            Pane::Launches => Some(self.board.launches.get(row)?.url.clone()),
            Pane::Reports => Some(self.reports.get(row)?.url.clone()),
        }
    }

    fn launch_url(&self, key: &str) -> Option<String> {
        Some(self.board.launch_of(key)?.url.clone())
    }

    fn open_detail(&mut self) -> Action {
        let Some(row) = self.row() else {
            return Action::None;
        };
        let model = match PANES[self.focus] {
            Pane::Ranking => Some(self.board.coding.ranking[row].key.clone()),
            Pane::Tools => None,
            Pane::Launches => Some(self.board.launches[row].models[0].key.clone()),
            // A report is a post: reading it means opening it.
            Pane::Reports => return self.open_link(),
        };
        let url = model.as_deref().and_then(|key| self.launch_url(key));
        self.detail = Some(Detail {
            subject: model.map_or(Subject::Tools, Subject::Model),
            text: String::new(),
            url: url.clone(),
            scroll: 0,
        });
        self.rebuild_detail();
        match url {
            Some(url) if !self.claims.contains_key(&url) => Action::ReadClaims(url),
            _ => Action::None,
        }
    }

    fn rebuild_detail(&mut self) {
        let Some(mut detail) = self.detail.take() else {
            return;
        };
        let plain = Plain::default();
        let text = match &detail.subject {
            Subject::Tools => self
                .report
                .as_ref()
                .map(|r| render::check(r, &self.board, plain)),
            Subject::Model(key) => match self.board.catalog.get(key) {
                Some(model) => {
                    let launch = self.board.launch_of(key);
                    let claims = launch.and_then(|l| self.claims.get(&l.url));
                    Some(render::show(
                        &self.board,
                        model,
                        &self.board.row(model),
                        launch,
                        claims.unwrap_or(&Claims::default()),
                        &self.board.reports_on(key, REPORT_DAYS),
                        plain,
                    ))
                }
                None => Some("The lab has announced it, and no catalog lists it yet.".into()),
            },
        };
        detail.text = text.unwrap_or_default();
        self.detail = Some(detail);
    }

    fn open_link(&self) -> Action {
        // Links come from feeds, so nothing but a web page is ever opened.
        let is_web = |u: &String| u.starts_with("https://") || u.starts_with("http://");
        self.url().filter(is_web).map_or(Action::None, Action::Open)
    }

    fn step(&mut self, by: isize) {
        if let Some(detail) = &mut self.detail {
            detail.scroll = detail.scroll.saturating_add_signed(by);
            return;
        }
        let last = self.len(PANES[self.focus]).saturating_sub(1);
        let list = &mut self.selected[self.focus];
        if let Some(row) = list.selected() {
            list.select(Some(row.saturating_add_signed(by).min(last)));
        }
    }

    fn turn(&mut self, by: usize) {
        if self.detail.is_none() {
            self.focus = (self.focus + by) % PANES.len();
        }
    }

    pub fn on_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return Action::Quit
            }
            KeyCode::Esc | KeyCode::Backspace | KeyCode::Char('q') if self.detail.is_some() => {
                self.detail = None;
            }
            KeyCode::Char('q') | KeyCode::Esc => return Action::Quit,
            KeyCode::Down | KeyCode::Char('j') => self.step(1),
            KeyCode::Up | KeyCode::Char('k') => self.step(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.step(10),
            KeyCode::PageUp => self.step(-10),
            KeyCode::Tab | KeyCode::Right | KeyCode::Char('l') => self.turn(1),
            KeyCode::BackTab | KeyCode::Left | KeyCode::Char('h') => self.turn(PANES.len() - 1),
            KeyCode::Enter if self.detail.is_none() => return self.open_detail(),
            KeyCode::Char('o') => return self.open_link(),
            KeyCode::Char('r') => return Action::Refresh,
            _ => {}
        }
        Action::None
    }

    fn paint(&self, color: Color) -> Style {
        if self.color {
            Style::new().fg(color)
        } else {
            Style::new()
        }
    }

    fn block(&self, title: &str, focused: bool) -> Block<'static> {
        let border = if focused {
            self.paint(Color::Cyan)
        } else {
            self.paint(Color::DarkGray)
        };
        let kind = if focused {
            BorderType::Thick
        } else {
            BorderType::Rounded
        };
        let weight = if focused {
            Modifier::BOLD
        } else {
            Modifier::empty()
        };
        let title = Span::styled(format!(" {title} "), Style::new().add_modifier(weight));
        Block::bordered()
            .border_type(kind)
            .border_style(border)
            .title(title)
    }

    fn status(&self) -> String {
        if let Some((done, total)) = self.updating {
            return format!(" updating {done}/{total} ");
        }
        let sources = &self.board.sources;
        let failing = sources.iter().filter(|s| s.error.is_some()).count();
        let failing = match failing {
            0 => String::new(),
            n => format!(" · {n} failing"),
        };
        match sources.iter().filter_map(|s| s.fetched_at).max() {
            Some(at) => format!(" updated {}{failing} ", render::ago(at, self.now)),
            None => format!(" no data yet{failing} "),
        }
    }

    fn headline(&self) -> Vec<Line<'static>> {
        let bold = Style::new().add_modifier(Modifier::BOLD);
        let standings = &self.board.coding;
        let Some(pick) = &standings.pick else {
            let why = match (&self.updating, self.board.has_data()) {
                (Some(_), false) => "Fetching the first results…".to_string(),
                (None, false) => "Nothing fetched yet. Press r to try again.".to_string(),
                _ => format!(
                    "No pick: {}.",
                    standings.no_pick.clone().unwrap_or_default()
                ),
            };
            return vec![Line::from(why)];
        };
        let released = pick.released.map_or(String::new(), |d| {
            format!(" · {}", render::date(d, self.board.now))
        });
        let first = Line::from(vec![
            Span::styled("BEST FOR CODING  ", self.paint(Color::DarkGray)),
            Span::styled(pick.name.clone(), bold.patch(self.paint(Color::Green))),
            Span::raw(format!("   {}{released}", pick.vendor)),
        ]);
        let mut why = format!(
            "Highest score in {} of {} tests",
            pick.first_in, pick.voting_sources
        );
        for close in &standings.close {
            why += &format!(" · close: {}", close.name);
            if !close.pending.is_empty() {
                why += &format!(" (pending in {})", close.pending.len());
            }
        }
        vec![first, Line::from(why)]
    }

    fn lines(&self, pane: Pane, width: usize) -> Vec<Line<'static>> {
        let now = self.board.now;
        // Two columns go to the border and two to the selection mark.
        let width = width.saturating_sub(4);
        match pane {
            Pane::Ranking => {
                let tests = self.board.voting_tests();
                let name_width = width.saturating_sub(9).max(1);
                let rows = self.board.coding.ranking.iter().enumerate();
                rows.map(|(i, r)| {
                    let name = render::fit(&r.name, name_width);
                    let count = format!("{}/{tests}", r.coding_sources);
                    Line::from(format!("{:>2} {name:<name_width$} {count:>5}", i + 1))
                })
                .collect()
            }
            Pane::Tools => {
                let Some(report) = &self.report else {
                    return vec![Line::from("Checking…")];
                };
                if report.tools.is_empty() {
                    return vec![Line::from("No Claude Code or Codex found")];
                }
                let tools = report.tools.iter().map(|t| {
                    let (mark, _) = render::state(t.state);
                    let color = match t.state {
                        State::Behind => Color::Red,
                        State::Unknown => Color::Yellow,
                        _ => Color::Green,
                    };
                    Line::from(vec![
                        Span::styled(mark, self.paint(color)),
                        Span::raw(format!(" {} {}", t.tool, render::versions(t))),
                    ])
                });
                tools.collect()
            }
            Pane::Launches => {
                let launches = self.board.launches.iter().map(|l| {
                    let text = render::launched(l, &self.board);
                    let when = render::date(l.date, now);
                    Line::from(render::fit(&format!("{when:<6} {text}"), width))
                });
                launches.collect()
            }
            Pane::Reports => {
                let reports = self.reports.iter().map(|r| {
                    let from = match r.points {
                        Some(points) => format!("{points} pts"),
                        None => r.source.clone(),
                    };
                    let title_width = width.saturating_sub(7 + 17).max(1);
                    let title = render::fit(&r.title, title_width);
                    let when = render::day(r.at, now);
                    Line::from(format!("{when:<6} {title:<title_width$} {from:>16}"))
                });
                reports.collect()
            }
        }
    }

    fn draw_pane(&mut self, frame: &mut Frame, area: Rect, pane: Pane) {
        let title = match pane {
            Pane::Ranking => "Ranking",
            Pane::Tools => "Your tools",
            Pane::Launches => "Launches",
            Pane::Reports => "Hands-on",
        };
        let at = PANES.iter().position(|p| *p == pane).unwrap_or(0);
        let focused = at == self.focus;
        let highlight = if focused {
            Style::new().add_modifier(Modifier::BOLD | Modifier::REVERSED)
        } else {
            Style::new()
        };
        let list = List::new(self.lines(pane, area.width.into()))
            .block(self.block(title, focused))
            .highlight_symbol(if focused { "▸ " } else { "  " })
            .highlight_style(highlight);
        frame.render_stateful_widget(list, area, &mut self.selected[at]);
    }

    fn draw_detail(&mut self, frame: &mut Frame, area: Rect) {
        let block = self.block("Details", true);
        let inner = block.inner(area);
        let Some(detail) = &mut self.detail else {
            return;
        };
        let width = usize::from(inner.width).max(1);
        let lines: Vec<Line> = detail
            .text
            .lines()
            .flat_map(|line| chunks(line, width))
            .map(Line::from)
            .collect();
        let last = lines.len().saturating_sub(inner.height.into());
        detail.scroll = detail.scroll.min(last);
        let shown = lines.into_iter().skip(detail.scroll);
        let shown: Vec<Line> = shown.take(inner.height.into()).collect();
        frame.render_widget(Paragraph::new(shown).block(block), area);
    }
}

/// Cuts a line to the screen's width, so that every row scrolls as one.
fn chunks(line: &str, width: usize) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars.chunks(width).map(|c| c.iter().collect()).collect()
}

const WIDE: u16 = 60;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let [header, body, keys] = Layout::vertical([
        Constraint::Length(4),
        Constraint::Min(0),
        Constraint::Length(1),
    ])
    .areas(area);

    let status = Line::from(app.status()).alignment(Alignment::Right);
    let block = app.block("which-model", false).title(status);
    frame.render_widget(Paragraph::new(app.headline()).block(block), header);

    if app.detail.is_some() {
        app.draw_detail(frame, body);
    } else if area.width < WIDE || body.height < 12 {
        app.draw_pane(frame, body, PANES[app.focus]);
    } else {
        let tools = 2 + app.lines(Pane::Tools, 80).len() as u16;
        let [upper, reports] =
            Layout::vertical([Constraint::Percentage(62), Constraint::Percentage(38)]).areas(body);
        let [ranking, right] =
            Layout::horizontal([Constraint::Percentage(46), Constraint::Percentage(54)])
                .areas(upper);
        let [tools, launches] =
            Layout::vertical([Constraint::Length(tools), Constraint::Min(0)]).areas(right);
        app.draw_pane(frame, ranking, Pane::Ranking);
        app.draw_pane(frame, tools, Pane::Tools);
        app.draw_pane(frame, launches, Pane::Launches);
        app.draw_pane(frame, reports, Pane::Reports);
    }

    let help = if app.detail.is_some() {
        " ↑↓ scroll  o open post  esc back"
    } else {
        " ↑↓ move  ⏎ details  o open post  r refresh  tab pane  q quit"
    };
    frame.render_widget(Paragraph::new(help).style(app.paint(Color::DarkGray)), keys);
}

/// What the dashboard needs from the command line.
pub struct Session {
    pub cache: Cache,
    pub http: Arc<dyn Http>,
    pub env: Env,
    pub clock: fn() -> Timestamp,
    pub offline: bool,
    pub color: bool,
}

enum News {
    Facts(Vec<ToolFacts>),
    Claims(String, Claims),
}

pub fn run(session: Session) -> Result<()> {
    let board = Board::load(&session.cache, (session.clock)());
    let mut terminal = ratatui::try_init()?;
    let result = events(&mut terminal, session, board);
    ratatui::restore();
    result
}

fn events(terminal: &mut ratatui::DefaultTerminal, session: Session, board: Board) -> Result<()> {
    let Session {
        cache,
        http,
        env,
        clock,
        offline,
        color,
    } = session;
    let env = Arc::new(env);
    let (send, news) = channel::<News>();
    let check_tools = || {
        let (send, env, cache, now) = (send.clone(), env.clone(), cache.clone(), clock());
        std::thread::spawn(move || {
            let _ = send.send(News::Facts(tools::inspect(&env, &cache, now)));
        });
    };
    let stale = |cache: &Cache| -> Vec<&'static Source> {
        let fresh = |s: &&Source| fetch::is_fresh(cache.load(s.id).as_ref(), clock());
        ALL.iter().filter(|s| !fresh(s)).collect()
    };

    let mut app = App::new(board, color);
    let mut facts: Vec<ToolFacts> = Vec::new();
    let mut refresh: Option<Receiver<Done>> = None;
    let mut to_fetch = if offline { Vec::new() } else { stale(&cache) };
    check_tools();

    loop {
        if refresh.is_none() && !to_fetch.is_empty() {
            let sources = std::mem::take(&mut to_fetch);
            app.updating = Some((0, sources.len()));
            refresh = Some(fetch::start(&cache, http.clone(), sources, clock(), false));
        }
        app.now = clock();
        terminal.draw(|frame| draw(frame, &mut app))?;

        if event::poll(Duration::from_millis(100))? {
            let action = match event::read()? {
                Event::Key(key) if key.kind != KeyEventKind::Release => app.on_key(key),
                _ => Action::None,
            };
            match action {
                Action::None => {}
                Action::Quit => return Ok(()),
                Action::Refresh if refresh.is_none() => to_fetch = ALL.iter().collect(),
                Action::Refresh => {}
                Action::Open(url) => open(&url),
                Action::ReadClaims(url) => {
                    let (send, cache, http) = (send.clone(), cache.clone(), http.clone());
                    std::thread::spawn(move || {
                        let http = (!offline).then_some(&*http);
                        let claims = claims::read(&cache, http, &url);
                        let _ = send.send(News::Claims(url, claims));
                    });
                }
            }
        }

        while let Ok(news) = news.try_recv() {
            match news {
                News::Facts(new) => {
                    app.set_report(check::evaluate(&new, &app.board));
                    facts = new;
                }
                News::Claims(url, claims) => app.add_claims(url, claims),
            }
        }

        let mut finished = false;
        if let Some(done) = &refresh {
            loop {
                match done.try_recv() {
                    Ok(_) => {
                        if let Some((n, _)) = &mut app.updating {
                            *n += 1;
                        }
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        finished = true;
                        break;
                    }
                }
            }
        }
        if finished {
            refresh = None;
            app.updating = None;
            let board = Board::load(&cache, clock());
            // Only `doctor` reads this, so it mustn't take the dashboard down.
            let _ = doctor::record_first_seen(&cache, &board);
            app.set_board(board);
            app.set_report(check::evaluate(&facts, &app.board));
            check_tools();
        }
    }
}

fn open(url: &str) {
    let opener = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let _ = std::process::Command::new(opener)
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}
