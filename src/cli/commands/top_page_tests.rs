//! The page's tests (M52 09c2): the header, the section order, the folding
//! and the tone colour. Every fold of `page` is pure, so the tests need no
//! HOME and no daemon: the snapshot is built by hand.

use std::time::Instant;

use super::page::{PageRow, page};
use crate::cli::commands::top::{
    ActivityRow, AlertsPanel, BudgetPanel, ChatsPanel, DaemonHeader, FailureRow, JobOutcome,
    JobRow, ShellsPanel, SpendPanel, TopRunRow, TopSnapshot,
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
    let taken_at: chrono::DateTime<chrono::Utc> =
        "2026-10-22T00:00:00Z".parse().expect("a fixed time");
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
        NOW_UNIX,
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
    // Header + SPEND + RECENT heading + 3 rows, with every earlier section
    // gone.
    let rows = draw(&snap, Some(7), 120);
    let texts: Vec<String> = rows.iter().map(text_of).collect();
    let shown: Vec<&String> = texts.iter().filter(|t| t.contains("row ")).collect();
    assert_eq!(shown.len(), 3, "three activity rows fit: {texts:?}");
    assert!(
        shown.iter().any(|t| t.contains("row 19")),
        "the newest row is shown: {texts:?}"
    );
    assert!(
        shown.iter().any(|t| t.contains("row 18")) && shown.iter().any(|t| t.contains("row 17")),
        "the newest rows win: {texts:?}"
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
    let rows = draw(&snapshot, None, 100);
    let text: String = rows
        .iter()
        .map(|row| {
            row.line
                .spans
                .iter()
                .map(|s| s.content.clone())
                .collect::<String>()
        })
        .collect::<Vec<String>>()
        .join("\n");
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
