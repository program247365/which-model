mod common;

use common::*;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use which_model::board::Board;
use which_model::cache::Cache;
use which_model::check::{Report, State, ToolReport};
use which_model::tui::{draw, Action, App};

fn tool(name: &'static str, state: State, installed: &str, latest: &str) -> ToolReport {
    ToolReport {
        tool: name,
        state,
        installed: Some(installed.into()),
        latest: Some(latest.into()),
        in_use: Some("GPT-6.3 Astra".into()),
        in_use_from: Some("set in settings".into()),
        best: None,
        notes: vec![],
        fixes: vec![],
    }
}

fn app() -> App {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into());
    seed(&cache);
    let mut app = App::new(Board::load(&cache, now()), false);
    app.report = Some(Report {
        pick: None,
        overall: "You can use it in Codex.".into(),
        tools: vec![
            tool("Claude Code", State::Current, "2.1.300", "2.1.300"),
            tool("Codex", State::Behind, "0.170.0", "0.180.0"),
        ],
    });
    app
}

fn screen(app: &mut App, width: u16, height: u16) -> String {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|f| draw(f, app)).unwrap();
    terminal.backend().to_string()
}

fn press(app: &mut App, code: KeyCode) -> Action {
    app.on_key(KeyEvent::new(code, KeyModifiers::NONE))
}

#[test]
fn everything_fits_in_80_by_24() {
    let s = screen(&mut app(), 80, 24);
    for part in [
        "BEST FOR CODING",
        "GPT-6.3 Astra",
        "OpenAI · Dec 11",
        "Highest score in 3 of 4 tests",
        "Claude Opus 5.6",
        "updated 12m ago",
        " Ranking ",
        " Your tools ",
        "✗ Codex 0.170.0 → 0.180.0",
        "✓ Claude Code 2.1.300",
        " Launches ",
        "Dec 21 Claude Opus 5.6",
        " Hands-on ",
        "953 pts",
        "q quit",
    ] {
        assert!(s.contains(part), "missing {part}\n{s}");
    }
}

#[test]
fn any_size_draws() {
    let mut a = app();
    for detail in [false, true] {
        if detail {
            press(&mut a, KeyCode::Enter);
        }
        for width in [1, 2, 5, 20, 39, 40, 59, 60, 79, 80, 200] {
            for height in 1..=60 {
                screen(&mut a, width, height);
            }
        }
    }
}

#[test]
fn a_narrow_terminal_still_names_the_pick() {
    assert!(screen(&mut app(), 40, 12).contains("GPT-6.3 Astra"));
}

#[test]
fn arrows_move_and_enter_opens_details() {
    let mut a = app();
    press(&mut a, KeyCode::Down);
    press(&mut a, KeyCode::Enter);
    let s = screen(&mut a, 100, 40);
    assert!(s.contains("id claude-opus-5-6"), "{s}");
    assert!(s.contains("±2 (assumed)"), "{s}");
    let s = screen(&mut a, 80, 40);
    let broken = |l: &str| {
        let inner = l.trim_matches(['"', '┃', ' ']);
        !inner.is_empty() && inner.chars().count() < 6
    };
    assert!(!s.lines().skip(5).any(broken), "a word spilled over\n{s}");
    press(&mut a, KeyCode::Esc);
    assert!(screen(&mut a, 100, 40).contains(" Hands-on "));
    for _ in 0..500 {
        press(&mut a, KeyCode::Down);
    }
    press(&mut a, KeyCode::Up);
    screen(&mut a, 80, 24);
}

#[test]
fn details_scroll_no_further_than_the_end() {
    let mut a = app();
    press(&mut a, KeyCode::Enter);
    for _ in 0..500 {
        press(&mut a, KeyCode::Down);
        screen(&mut a, 80, 12);
    }
    let end = screen(&mut a, 80, 12);
    press(&mut a, KeyCode::Up);
    assert_ne!(screen(&mut a, 80, 12), end, "one press up moves at once");
}

#[test]
fn o_opens_the_selected_post() {
    let mut a = app();
    press(&mut a, KeyCode::Tab);
    press(&mut a, KeyCode::Tab);
    let url = "https://www.anthropic.com/opus".to_string();
    assert_eq!(press(&mut a, KeyCode::Char('o')), Action::Open(url));
    press(&mut a, KeyCode::Tab);
    let url = "https://example.com/numbers".to_string();
    assert_eq!(press(&mut a, KeyCode::Char('o')), Action::Open(url));
}

#[test]
fn only_web_links_open() {
    let dir = tempfile::tempdir().unwrap();
    let cache = Cache::new(dir.path().into());
    seed(&cache);
    let bad = post(
        "GPT-6.3 Astra rocks",
        "file:///etc/passwd",
        "2026-12-22",
        Some(99),
    );
    put(
        &cache,
        "hacker-news",
        which_model::sources::Payload::Posts(vec![bad]),
    );
    let mut a = App::new(Board::load(&cache, now()), false);
    for _ in 0..3 {
        press(&mut a, KeyCode::Tab);
    }
    assert_eq!(press(&mut a, KeyCode::Char('o')), Action::None);
}

#[test]
fn keys_quit_and_refresh() {
    let mut a = app();
    assert_eq!(press(&mut a, KeyCode::Char('r')), Action::Refresh);
    assert_eq!(press(&mut a, KeyCode::Char('q')), Action::Quit);
    let ctrl_c = KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert_eq!(a.on_key(ctrl_c), Action::Quit);
}

#[test]
fn an_empty_board_says_it_is_fetching() {
    let dir = tempfile::tempdir().unwrap();
    let mut a = App::new(Board::load(&Cache::new(dir.path().into()), now()), false);
    a.updating = Some((3, 29));
    let s = screen(&mut a, 80, 24);
    assert!(s.contains("updating 3/29"), "{s}");
    for code in [
        KeyCode::Down,
        KeyCode::Enter,
        KeyCode::Char('o'),
        KeyCode::Tab,
    ] {
        press(&mut a, code);
        screen(&mut a, 80, 24);
    }
}
