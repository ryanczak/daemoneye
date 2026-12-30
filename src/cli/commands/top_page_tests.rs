//! The page's tests (M52 09c2): the header, the section order, the folding
//! and the tone colour. Every fold of `page` is pure, so the tests need no
//! HOME and no daemon: the snapshot is built by hand.

use std::time::Instant;

use super::page::{PageRow, once_text, page, section_page};
use super::screen::Section;
use crate::cli::commands::top::{
    ActivityRow, AlertsPanel, BudgetPanel, ChatsPanel, DaemonHeader, JobOutcome, JobRow,
    ShellsPanel, SpendPanel, TopRunRow, TopSnapshot,
};
use crate::cli::palette::{ColorDepth, Palette};
use crate::cli::status_glyphs::EMOJI;

/// The wall clock the tests' ages run from.
const NOW_UNIX: u64 = 1_800_000_000;

fn palette() -> Palette {
    Palette::for_depth(ColorDepth::Truecolor)
}

fn text_of(row: &PageRow) -> String {
    row.line.spans.iter().map(|s| s.content.clone()).collect()
}

fn run(id: &str, liveness: crate::cli::commands::top::Liveness) -> TopRunRow {
    TopRunRow {
        id: id.to_string(),
        kind: "job".to_string(),
        subject: format!("job:{id}"),
        state: "running".to_string(),
        turns: 1,
        age_s: 10,
        liveness,
    }
}

fn activity_row(time: &str, name: &str, summary: &str) -> ActivityRow {
    ActivityRow {
        time: time.to_string(),
        name: name.to_string(),
        summary: summary.to_string(),
    }
}

fn badge(severity: &str, name: &str, fingerprint: &str) -> crate::ipc::AlertBadge {
    crate::ipc::AlertBadge {
        fingerprint: fingerprint.to_string(),
        name: name.to_string(),
        severity: severity.to_string(),
        first_seen_unix: NOW_UNIX - 60,
        last_seen_unix: NOW_UNIX - 10,
    }
}

/// A snapshot with one of everything, so every section is shown.
fn full_snapshot() -> TopSnapshot {
    let taken_at = chrono::DateTime::from_timestamp(NOW_UNIX as i64, 0).expect("a fixed time");
    TopSnapshot {
        taken_at,
        runs: vec![run("r1", crate::cli::commands::top::Liveness::Live)],
        budget: BudgetPanel {
            ai_cost: 0.5,
            cap: 0.0,
            tokens: 100,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity: vec![activity_row("09:00:01", "cache_refresh", "ok")],
        shells: ShellsPanel::Rows(Vec::new()),
        alerts: AlertsPanel::Rows(vec![badge("critical", "DiskFull", "fp-1")]),
        daemon: Some(DaemonHeader {
            pid: 4242,
            uptime_secs: 95,
            provider: "anthropic".to_string(),
            model: "claude-opus-4-6".to_string(),
        }),
        chats: ChatsPanel::Rows(vec![chat_row()]),
        in_flight_runs: Some(Vec::new()),
        jobs: vec![JobRow {
            name: "weather".to_string(),
            next_run: Some(taken_at + chrono::Duration::hours(1)),
            last_error: None,
            history: vec![JobOutcome::Ok],
        }],
        failures: Vec::new(),
        spend: SpendPanel::default(),
        factory: Vec::new(),
    }
}

fn chat_row() -> crate::ipc::ChatRow {
    crate::ipc::ChatRow {
        session: "abcdefabcdefabcd".to_string(),
        model: "glm-5".to_string(),
        turn: 1,
        name: None,
        prompt_tokens: 0,
        context_window: 0,
        cost_usd: 0.1,
        has_untracked: false,
        busy: false,
        attached: false,
        started_unix: 0,
        shells: 0,
        background: 0,
        sandboxes: 0,
        approvals: crate::ipc::ApprovalState::default(),
    }
}

fn draw(snapshot: &TopSnapshot, height: Option<u16>, width: u16) -> Vec<PageRow> {
    page(
        snapshot,
        "",
        &EMOJI,
        &palette(),
        Instant::now(),
        width,
        height,
    )
}

#[test]
fn the_page_opens_with_the_header_then_sections_in_order() {
    let rows = draw(&full_snapshot(), None, 120);
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    assert!(
        texts[0].starts_with("daemoneye"),
        "row 0 is the header: {texts:?}"
    );
    for (needle, position) in [
        ("NEEDS YOU", 1),
        ("CHATS", 3),
        ("WORKING", 5),
        ("JOBS", 7),
        ("SPEND", 9),
        ("RECENT", 11),
    ] {
        assert!(
            texts.get(position).is_some_and(|t| t.contains(needle)),
            "{needle} is at row {position}: {texts:?}"
        );
    }
}

#[test]
fn an_empty_section_is_left_out() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(Vec::new());
    snap.failures = Vec::new();
    let rows = draw(&snap, None, 120);
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    assert!(
        !texts.iter().any(|t| t.contains("NEEDS YOU")),
        "no NEEDS YOU heading with no alerts and no failures: {texts:?}"
    );
    let mut snap = full_snapshot();
    snap.jobs = Vec::new();
    let rows = draw(&snap, None, 120);
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    assert!(
        !texts.iter().any(|t| t.contains("JOBS")),
        "no JOBS heading with no jobs: {texts:?}"
    );
}

#[test]
fn a_short_page_folds_each_section_to_a_more_line() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(
        (0..5)
            .map(|i| badge("critical", &format!("A{i}"), &format!("fp-{i}")))
            .collect(),
    );
    snap.jobs = (0..5)
        .map(|i| JobRow {
            name: format!("job-{i}"),
            next_run: None,
            last_error: None,
            history: vec![JobOutcome::Ok],
        })
        .collect();
    snap.activity = (0..20)
        .map(|i| activity_row(&format!("09:{i:02}:00"), "cache_refresh", "ok"))
        .collect();
    let rows = draw(&snap, Some(12), 120);
    assert!(
        rows.len() <= 12,
        "the page holds at most 12 rows: {}",
        rows.len()
    );
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    for needle in ["NEEDS YOU", "JOBS"] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "{needle} kept its heading: {texts:?}"
        );
    }
    for needle in ["A0", "job-0"] {
        assert!(
            texts.iter().any(|t| t.contains(needle)),
            "every shown section shows at least one item ({needle}): {texts:?}"
        );
    }
    assert!(
        texts.iter().any(|t| t.contains("… ") && t.contains("more")),
        "at least one section ends with a more row: {texts:?}"
    );
    // Every more row's N is the items its section does not show.
    let alerts_shown = texts
        .iter()
        .filter(|t| t.trim_start().starts_with(EMOJI.alert_critical))
        .count();
    if let Some(more) = texts
        .iter()
        .skip_while(|t| !t.contains("NEEDS YOU"))
        .find(|t| t.contains(" more"))
    {
        assert!(
            more.contains(&format!("… {} more", 5 - alerts_shown)),
            "N counts every hidden alert ({alerts_shown} shown): {texts:?}"
        );
    }
    for row in &rows {
        assert!(
            unicode_width::UnicodeWidthStr::width(text_of(row).as_str()) <= 120,
            "no row is wider than the page: {:?}",
            text_of(row)
        );
    }
}

#[test]
fn recent_keeps_its_newest_rows() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(Vec::new());
    snap.chats = ChatsPanel::Rows(Vec::new());
    snap.jobs = Vec::new();
    snap.runs = Vec::new();
    snap.activity = (0..20)
        .map(|i| {
            activity_row(
                &format!("09:{i:02}:00"),
                "cache_refresh",
                &format!("row {i}"),
            )
        })
        .collect();
    // Header + SPEND heading and line + RECENT heading + 3 rows, with every
    // earlier section gone: two activity rows and the more row.
    let rows = draw(&snap, Some(7), 120);
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    let shown: Vec<&String> = texts.iter().filter(|t| t.contains("row ")).collect();
    assert_eq!(
        shown.len(),
        2,
        "two activity rows and a more row: {texts:?}"
    );
    assert!(
        shown.iter().any(|t| t.contains("row 19")) && shown.iter().any(|t| t.contains("row 18")),
        "the newest rows win: {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("… 18 more")),
        "the folded rows are counted: {texts:?}"
    );
    assert!(
        !shown.iter().any(|t| t.contains("row 0")),
        "the oldest row is folded away: {texts:?}"
    );
}

#[test]
fn a_bad_line_is_drawn_red() {
    let rows = draw(&full_snapshot(), None, 120);
    let red = palette().red();
    let item = &rows[2];
    assert!(
        text_of(item).contains("DiskFull"),
        "the critical alert's row is the one checked: {:?}",
        text_of(item)
    );
    assert!(
        item.line.style.fg == Some(red),
        "the critical alert's line draws the palette's red: {:?}",
        item.line
    );
}

#[test]
fn once_prints_the_page_as_plain_text() {
    let snapshot = full_snapshot();
    let text = once_text(&snapshot, "", &EMOJI, 100);
    let escaped = crate::cli::render::escape_controls(&text);
    assert!(
        !escaped.bytes().any(|b| b == 0x1b || b == 0x07),
        "the --once text holds no ESC or BEL byte: {escaped:?}"
    );
    assert!(
        escaped.starts_with("daemoneye"),
        "the text opens with the header: {escaped:?}"
    );
    assert!(
        escaped.contains("NEEDS YOU") && escaped.contains("DiskFull"),
        "the heading and the alert's name are in the text: {escaped:?}"
    );
}

/// A ghost the daemon no longer holds is not counted in the header, and a
/// missing daemon shows the daemon-down glyph.
#[test]
fn the_header_counts_live_ghosts_and_marks_a_missing_daemon() {
    let mut snap = full_snapshot();
    let mut ghost = run("g1", crate::cli::commands::top::Liveness::Live);
    ghost.kind = "ghost".to_string();
    let mut dead = run("g2", crate::cli::commands::top::Liveness::Dead);
    dead.kind = "ghost".to_string();
    snap.runs = vec![ghost, dead];
    let rows = draw(&snap, None, 120);
    assert!(
        text_of(&rows[0]).contains("1 ghosts"),
        "only the live ghost: {:?}",
        text_of(&rows[0])
    );
    snap.daemon = None;
    let rows = draw(&snap, None, 120);
    assert!(text_of(&rows[0]).contains(EMOJI.daemon_down));
    assert!(
        draw(&snap, Some(0), 120).is_empty(),
        "a zero height draws nothing"
    );
}

/// Items are indented two columns, so they are built two narrower: no row,
/// indent included, is wider than the page.
#[test]
fn no_row_is_wider_than_the_page() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(vec![badge(
        "critical",
        "AnAlertNameLongEnoughToFillTheWholeLine",
        "fp-9",
    )]);
    for width in [30u16, 44] {
        for row in draw(&snap, None, width) {
            let w = unicode_width::UnicodeWidthStr::width(text_of(&row).as_str());
            assert!(
                w <= width as usize,
                "a row is {w} wide at {width}: {:?}",
                text_of(&row)
            );
        }
    }
}

/// Twenty jobs on a 100×12 page fold behind a more row; Enter on it opens the
/// section view, whose selection reaches every job and whose drawing keeps
/// the selected row on screen; Esc returns to the page.
#[test]
fn a_more_row_opens_the_whole_section() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(Vec::new());
    snap.chats = ChatsPanel::Rows(Vec::new());
    snap.jobs = (0..20)
        .map(|i| JobRow {
            name: format!("job-{i}"),
            next_run: None,
            last_error: None,
            history: vec![JobOutcome::Ok],
        })
        .collect();
    let mut model = crate::cli::commands::top_tui::TopModel::new(snap.clone());
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 12)));
    // Folded: the page shows the heading, at most one job and the more row.
    let page = model.page_rows();
    let texts: Vec<String> = page
        .iter()
        .map(|r| r.line.spans.iter().map(|s| s.content.clone()).collect())
        .collect();
    assert!(
        texts.iter().any(|t| t.contains("more")),
        "twenty jobs fold on a 12-row screen: {texts:?}"
    );
    // Select the more row and press Enter: the section view opens.
    let more = page
        .iter()
        .find(|r| {
            matches!(
                r.target,
                Some(crate::cli::commands::top::screen::Target::Section(_))
            )
        })
        .expect("the more row is selectable");
    model.selected = more.target.clone();
    crate::cli::commands::top_tui::tests::press(&mut model, crossterm::event::KeyCode::Enter);
    assert!(
        model.section.is_some(),
        "Enter on the more row opens the view"
    );
    let section = model.page_rows();
    let section_texts: Vec<String> = section
        .iter()
        .map(|r| r.line.spans.iter().map(|s| s.content.clone()).collect())
        .collect();
    for i in 0..20 {
        assert!(
            section_texts
                .iter()
                .any(|t| t.contains(&format!("job-{i}"))),
            "every job is in the section view (missing job-{i}): {section_texts:?}"
        );
    }
    assert!(
        !section_texts.iter().any(|t| t.contains("more")),
        "the section view folds nothing: {section_texts:?}"
    );
    // Down walks the selection through every job, to the last; the last
    // is drawn on a 100×12 TestBackend, which needs the view scrolled.
    let mut seen = std::collections::BTreeSet::new();
    if let Some(crate::cli::commands::top::screen::Target::Job(name)) = &model.selected {
        seen.insert(name.clone());
    }
    for _ in 0..25 {
        crate::cli::commands::top_tui::tests::press(&mut model, crossterm::event::KeyCode::Down);
        if let Some(crate::cli::commands::top::screen::Target::Job(name)) = &model.selected {
            seen.insert(name.clone());
        }
    }
    assert_eq!(seen.len(), 20, "Down reaches every job: {seen:?}");
    assert_eq!(
        model.selected,
        Some(crate::cli::commands::top::screen::Target::Job(
            "job-19".to_string()
        ))
    );
    let mut terminal = ratatui::Terminal::new(ratatui::backend::TestBackend::new(100, 12))
        .expect("a test backend");
    terminal
        .draw(|f| crate::cli::commands::top_tui::draw(f, &model))
        .expect("a draw");
    let buffer = terminal.backend().buffer();
    let drawn: Vec<String> = (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| {
                    buffer
                        .cell((x, y))
                        .map(|c| c.symbol().to_string())
                        .unwrap_or_default()
                })
                .collect::<String>()
        })
        .collect();
    assert!(
        drawn.iter().any(|r| r.contains("job-19")),
        "the last job is drawn when selected: {drawn:?}"
    );
    // Esc returns to the page, from the section's first job, which the page
    // still shows: the more row is selected all the same.
    crate::cli::commands::top_tui::tests::press(&mut model, crossterm::event::KeyCode::Home);
    crate::cli::commands::top_tui::tests::press(&mut model, crossterm::event::KeyCode::Esc);
    assert!(model.section.is_none(), "Esc closes the view");
    assert!(
        matches!(
            model.selected,
            Some(crate::cli::commands::top::screen::Target::Section(_))
        ),
        "back on the page, the section's more row is selected: {:?}",
        model.selected
    );
    let back = model.page_rows();
    let back_texts: Vec<String> = back
        .iter()
        .map(|r| r.line.spans.iter().map(|s| s.content.clone()).collect())
        .collect();
    assert!(
        back_texts.iter().any(|t| t.contains("more")),
        "the page folds again behind its more row: {back_texts:?}"
    );
}

/// 25 activity rows: the Recent section view holds all 25 with no cap.
#[test]
fn the_section_view_shows_every_recent_row() {
    let mut snap = full_snapshot();
    snap.alerts = AlertsPanel::Rows(Vec::new());
    snap.chats = ChatsPanel::Rows(Vec::new());
    snap.jobs = Vec::new();
    snap.runs = Vec::new();
    snap.activity = (0..25)
        .map(|i| {
            activity_row(
                &format!("09:{i:02}:00"),
                "cache_refresh",
                &format!("row {i}"),
            )
        })
        .collect();
    let rows = section_page(
        &snap,
        "",
        &EMOJI,
        &palette(),
        Instant::now(),
        120,
        Section::Recent,
    );
    let texts: Vec<String> = rows
        .iter()
        .map(|r| r.line.spans.iter().map(|s| s.content.clone()).collect())
        .collect();
    for i in 0..25 {
        assert!(
            texts.iter().any(|t| t.contains(&format!("row {i}"))),
            "all 25 rows are in the view (missing row {i}): {} rows total",
            texts.len()
        );
    }
    assert_eq!(
        texts.len(),
        27,
        "the header, the heading and 25 rows: {texts:?}"
    );
}

/// The header counts the chats a client is attached to, as `status` does:
/// a detached session keeps its row but is not counted (the live close
/// read `2 chats` beside `status`'s one attached chat).
#[test]
fn the_header_counts_attached_chats() {
    let mut snap = full_snapshot();
    let mut attached = chat_row();
    attached.attached = true;
    let mut gone = chat_row();
    gone.session = "bbbbbbbbbbbbbbbb".to_string();
    snap.chats = ChatsPanel::Rows(vec![attached, gone]);
    let text: String = super::page::header(&snap, &EMOJI, 160)
        .spans
        .iter()
        .map(|s| s.content.clone())
        .collect();
    assert!(text.contains("1 chat"), "one attached chat: {text:?}");
    assert!(!text.contains("1 chats"), "singular for one: {text:?}");
    assert!(
        !text.contains("2 chats"),
        "the detached row is not counted: {text:?}"
    );
}
