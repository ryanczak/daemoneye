use super::*;
use crate::cli::commands::top::{
    ActivityRow, AlertsPanel, BudgetPanel, ChatsPanel, DaemonHeader, Liveness, ShellFetcher,
    ShellsPanel, SpendPanel, TopRunRow, TopSnapshot,
};
use chrono::{DateTime, Utc};
use ratatui::backend::TestBackend;

pub(super) fn row(id: &str, l: Liveness) -> TopRunRow {
    TopRunRow {
        id: id.to_string(),
        kind: "ghost".to_string(),
        subject: "disk-full-l4 ← webhook".to_string(),
        state: if l == Liveness::Done {
            "complete"
        } else {
            "running"
        }
        .to_string(),
        turns: 2,
        age_s: 10,
        liveness: l,
    }
}

fn fp(len: u64) -> TopFingerprint {
    TopFingerprint {
        runs_entries: 1,
        runs_newest_mtime_s: 2,
        segment_len: len,
        segment_mtime_s: 3,
    }
}

// ── plan_refresh ────────────────────────────────────────────────────────

#[test]
fn plan_refresh_rereads_disk_only_on_change_or_age() {
    let f = fp(10);
    // No last fingerprint: the first tick reads.
    assert!(
        plan_refresh(
            None,
            f,
            Duration::from_secs(0),
            Duration::from_secs(0),
            false
        )
        .disk
    );
    // Same fingerprint at 1 s: nothing moved on disk, skip the read.
    assert!(
        !plan_refresh(
            Some(f),
            f,
            Duration::from_secs(1),
            Duration::from_secs(1),
            false
        )
        .disk
    );
    // Changed fingerprint at 1 s: read.
    assert!(
        plan_refresh(
            Some(f),
            fp(11),
            Duration::from_secs(1),
            Duration::from_secs(1),
            false
        )
        .disk
    );
    // Same fingerprint at 5 s: ages and the liveness window moved, read.
    assert!(plan_refresh(Some(f), f, DISK_MAX_AGE, Duration::from_secs(5), false).disk);
}

#[test]
fn plan_refresh_asks_for_shells_every_two_seconds() {
    let f = fp(10);
    assert!(
        !plan_refresh(Some(f), f, Duration::ZERO, Duration::from_secs(1), false).shells,
        "shells are not re-read before 2 s"
    );
    assert!(
        plan_refresh(Some(f), f, Duration::ZERO, Duration::from_secs(2), false).shells,
        "shells are re-read at 2 s"
    );
}

// ── the screen ──────────────────────────────────────────────────────────

pub(super) fn snapshot(runs: Vec<TopRunRow>) -> TopSnapshot {
    snapshot_with(runs, vec![])
}

pub(super) fn shell(id: &str) -> crate::ipc::ShellInfo {
    crate::ipc::ShellInfo {
        id: id.to_string(),
        host: "local".to_string(),
        owner: format!("chat:{id}{id}"),
        started_unix: 0,
        dedicated: false,
        exited_unix: None,
        last_command: None,
        foreground: Some("running cargo test".to_string()),
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
        where_label: None,
    }
}

pub(super) fn snapshot_with(
    runs: Vec<TopRunRow>,
    activity: Vec<crate::cli::commands::top::ActivityRow>,
) -> TopSnapshot {
    let taken_at: DateTime<Utc> = "2026-10-22T00:00:00Z".parse().expect("a fixed time");
    TopSnapshot {
        taken_at,
        runs,
        budget: BudgetPanel {
            ai_cost: 0.5,
            cap: 0.0,
            tokens: 100,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity,
        shells: ShellsPanel::DaemonDown,
        alerts: AlertsPanel::DaemonDown,
        daemon: None,
        chats: ChatsPanel::DaemonDown,
        in_flight_runs: None,
        jobs: Vec::new(),
        failures: Vec::new(),
        spend: SpendPanel::default(),
        factory: Vec::new(),
    }
}

pub(super) fn snapshot_with_shells(
    runs: Vec<TopRunRow>,
    shells: Vec<crate::ipc::ShellInfo>,
) -> TopSnapshot {
    snapshot_with_all(runs, vec![], shells)
}

pub(super) fn snapshot_with_all(
    runs: Vec<TopRunRow>,
    activity: Vec<ActivityRow>,
    shells: Vec<crate::ipc::ShellInfo>,
) -> TopSnapshot {
    let mut snap = snapshot_with(runs, activity);
    snap.shells = ShellsPanel::Rows(shells);
    snap
}

pub(super) fn activity_row(time: &str, name: &str, summary: &str) -> ActivityRow {
    ActivityRow {
        time: time.to_string(),
        name: name.to_string(),
        summary: summary.to_string(),
    }
}

/// A firing alert badge for the `NeedsYou` section, seen `60 s` ago.
pub(super) fn badge(severity: &str, name: &str, fingerprint: &str) -> crate::ipc::AlertBadge {
    crate::ipc::AlertBadge {
        fingerprint: fingerprint.to_string(),
        name: name.to_string(),
        severity: severity.to_string(),
        first_seen_unix: 0,
        last_seen_unix: 0,
    }
}

/// A job row for the `Jobs` section, next due in an hour from `taken_at`.
pub(super) fn job(name: &str) -> crate::cli::commands::top::JobRow {
    let taken_at: DateTime<Utc> = "2026-10-22T00:00:00Z".parse().expect("a fixed time");
    crate::cli::commands::top::JobRow {
        name: name.to_string(),
        next_run: Some(taken_at + chrono::Duration::hours(1)),
        last_error: None,
        history: vec![crate::cli::commands::top::JobOutcome::Ok],
    }
}

/// The page's rows as text, one `String` per row.
pub(super) fn drawn_rows(terminal: &Terminal<ratatui::backend::TestBackend>) -> Vec<String> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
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
        .collect()
}

pub(crate) fn press(model: &mut TopModel, code: KeyCode) {
    model.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

/// A 100×30 terminal drawn on `TestBackend`, the size the draw tests use.
pub(super) fn drawn(model: &TopModel) -> Terminal<ratatui::backend::TestBackend> {
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal.draw(|f| draw(f, model)).unwrap();
    terminal
}

// ── selection ───────────────────────────────────────────────────────────

#[test]
fn down_and_up_move_the_selection_across_sections() {
    let mut snap = snapshot(vec![row("r01", Liveness::Live)]);
    snap.alerts = AlertsPanel::Rows(vec![badge("critical", "DiskFull", "fp-1")]);
    snap.shells = ShellsPanel::Rows(vec![shell("s1")]);
    snap.jobs = vec![job("weather")];
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    assert_eq!(
        model.selected,
        Some(Target::Alert("fp-1".to_string())),
        "the first selection is the alert"
    );
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, Some(Target::Run("r01".to_string())));
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, Some(Target::Shell("s1".to_string())));
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, Some(Target::Job("weather".to_string())));
    press(&mut model, KeyCode::Down);
    assert_eq!(
        model.selected,
        Some(Target::Job("weather".to_string())),
        "the selection stops at the last item"
    );
    press(&mut model, KeyCode::Up);
    assert_eq!(model.selected, Some(Target::Shell("s1".to_string())));
    press(&mut model, KeyCode::Up);
    assert_eq!(model.selected, Some(Target::Run("r01".to_string())));
    press(&mut model, KeyCode::Up);
    assert_eq!(model.selected, Some(Target::Alert("fp-1".to_string())));
    press(&mut model, KeyCode::Up);
    assert_eq!(
        model.selected,
        Some(Target::Alert("fp-1".to_string())),
        "the selection stops at the first item"
    );
    press(&mut model, KeyCode::End);
    assert_eq!(
        model.selected,
        Some(Target::Job("weather".to_string())),
        "End selects the last item"
    );
    press(&mut model, KeyCode::Home);
    assert_eq!(
        model.selected,
        Some(Target::Alert("fp-1".to_string())),
        "Home selects the first item"
    );
    press(&mut model, KeyCode::PageDown);
    assert_eq!(
        model.selected,
        Some(Target::Job("weather".to_string())),
        "PageDown acts as End: the page always fits"
    );
    press(&mut model, KeyCode::PageUp);
    assert_eq!(
        model.selected,
        Some(Target::Alert("fp-1".to_string())),
        "PageUp acts as Home"
    );
}

#[test]
fn the_selection_follows_its_item_across_a_refresh() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Down);
    assert_eq!(
        model.selected,
        Some(Target::Shell("s1".to_string())),
        "setup: the shell is selected"
    );
    // Two alerts arrive above the shell; the shell's row moves down.
    model.snapshot.alerts = AlertsPanel::Rows(vec![
        badge("critical", "DiskFull", "fp-1"),
        badge("warning", "HighMem", "fp-2"),
    ]);
    model.after_refresh(model.size);
    assert_eq!(
        model.selected,
        Some(Target::Shell("s1".to_string())),
        "the same shell stays selected across the refresh"
    );
}

#[test]
fn a_vanished_selection_lands_on_its_neighbour() {
    let mut model = TopModel::new(snapshot_with(vec![], vec![]));
    model.snapshot.jobs = vec![job("a"), job("b"), job("c")];
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, Some(Target::Job("b".to_string())));
    // The selected job vanishes: the job now at the same position is picked.
    model.snapshot.jobs = vec![job("a"), job("c")];
    model.after_refresh(model.size);
    assert_eq!(
        model.selected,
        Some(Target::Job("c".to_string())),
        "the job now at the old position is selected"
    );
    // With rows below the vanished one, the row now at its position wins,
    // not the last.
    model.snapshot.jobs = vec![job("a"), job("b"), job("c"), job("d")];
    model.after_refresh(model.size);
    press(&mut model, KeyCode::Home);
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, Some(Target::Job("b".to_string())));
    model.snapshot.jobs = vec![job("a"), job("c"), job("d")];
    model.after_refresh(model.size);
    assert_eq!(
        model.selected,
        Some(Target::Job("c".to_string())),
        "the neighbour below, not the last row"
    );
    // Everything selectable goes: the selection is None.
    model.snapshot.jobs = Vec::new();
    model.snapshot.activity = Vec::new();
    model.after_refresh(model.size);
    assert_eq!(model.selected, None, "no selectable rows, no selection");
    // A key with nothing selectable does nothing and does not panic.
    press(&mut model, KeyCode::Down);
    press(&mut model, KeyCode::Home);
    press(&mut model, KeyCode::End);
    assert_eq!(model.selected, None);
}

#[test]
fn the_first_frame_selects_the_first_selectable_row() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1"), shell("s2")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    assert_eq!(
        model.selected,
        Some(Target::Shell("s1".to_string())),
        "the first selectable row is selected"
    );
}

// ── Enter ───────────────────────────────────────────────────────────────

#[test]
fn enter_on_a_shell_requests_the_attach() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1"), shell("s2")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    // The first selection is the first shell.
    press(&mut model, KeyCode::Enter);
    assert_eq!(
        model.attach_candidate(),
        Some("s1".to_string()),
        "Enter on a shell names it"
    );
    assert!(model.attach_requested, "the key asked for the open");
    assert!(model.attach.is_none(), "the loop opens it, not the key");
    model.attach_requested = false;
    press(&mut model, KeyCode::Char('a'));
    assert!(model.attach_requested, "'a' asks for the open too");
    // A run selected: no attach is asked, and Enter opens the detail below.
    // The id must parse as a RunId for the detail to open; the log may be
    // gone, the view opens either way.
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Live)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    assert_eq!(model.selected, Some(Target::Run(DETAIL_ID.to_string())));
    press(&mut model, KeyCode::Enter);
    assert!(
        !model.attach_requested,
        "Enter on a run never asks for the attach"
    );
    assert!(model.detail.is_some(), "Enter on a run opens its detail");
    // Editing the filter: keys are text.
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Char('/'));
    assert!(model.editing, "setup: the filter is being edited");
    assert_eq!(
        model.attach_candidate(),
        None,
        "editing the filter, Enter is text, not an open"
    );
}

#[test]
fn enter_does_nothing_while_editing_or_with_no_selection() {
    let mut model = TopModel::new(snapshot(vec![]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Enter);
    assert!(model.detail.is_none(), "no selectable rows, no detail");
    press(&mut model, KeyCode::Char('/'));
    press(&mut model, KeyCode::Enter);
    assert!(
        !model.editing && model.detail.is_none(),
        "Enter ends the edit and opens nothing"
    );
}

/// Enter on an alert, a job or a chat opens its detail with the matching
/// title; after a refresh that removes the item, the open detail reads
/// `is gone`.
#[test]
fn enter_on_an_alert_a_job_or_a_chat_opens_its_detail() {
    // Alert.
    let mut snap = snapshot(vec![]);
    snap.alerts = AlertsPanel::Rows(vec![badge("critical", "DiskFull", "fp-1")]);
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    assert_eq!(model.selected, Some(Target::Alert("fp-1".to_string())));
    press(&mut model, KeyCode::Enter);
    let detail = model.detail.as_ref().expect("the alert's detail opened");
    assert_eq!(detail.title(), " Alert DiskFull ", "the alert's title");
    assert!(
        detail.text().contains("fingerprint: fp-1"),
        "the text names the alert's facts: {}",
        detail.text()
    );

    // Job.
    let mut snap = snapshot(vec![]);
    snap.jobs = vec![job("weather")];
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Enter);
    let detail = model.detail.as_ref().expect("the job's detail opened");
    assert_eq!(detail.title(), " Job weather ", "the job's title");
    assert!(detail.text().contains("name: weather"), "{}", detail.text());

    // Chat: an unnamed chat titles by its session.
    let mut snap = snapshot(vec![]);
    snap.chats = ChatsPanel::Rows(vec![crate::ipc::ChatRow {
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
    }]);
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Enter);
    let detail = model.detail.as_ref().expect("the chat's detail opened");
    assert_eq!(
        detail.title(),
        " Chat abcdefabcdefabcd ",
        "an unnamed chat titles by session"
    );
    assert!(
        detail
            .text()
            .contains("daemoneye chat --resume abcdefabcdefabcd"),
        "{}",
        detail.text()
    );

    // A refresh that removes the item: the open detail reads `is gone`.
    model.snapshot.chats = ChatsPanel::Rows(Vec::new());
    model.reload_detail();
    let detail = model.detail.as_ref().expect("the detail stays open");
    assert!(
        detail.text().contains("chat abcdefabcdefabcd is gone"),
        "the gone item's detail says so: {}",
        detail.text()
    );
}

// ── drawing ─────────────────────────────────────────────────────────────

#[test]
fn the_live_screen_draws_the_page() {
    let mut snap = snapshot(vec![row("r01", Liveness::Live)]);
    snap.alerts = AlertsPanel::Rows(vec![badge("critical", "DiskFull", "fp-1")]);
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    let terminal = drawn(&model);
    let rows = drawn_rows(&terminal);
    assert!(
        rows[0].starts_with("daemoneye"),
        "row 0 opens with the header: {:?}",
        rows[0]
    );
    assert!(
        rows.iter().any(|r| r.contains("NEEDS YOU")),
        "a NEEDS YOU heading is on screen: {rows:?}"
    );
    assert!(
        rows.last().expect("the footer row").contains("q quit"),
        "the last row is the footer: {:?}",
        rows.last()
    );
}

#[test]
fn the_selected_row_is_drawn_reversed() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    let terminal = drawn(&model);
    let buffer = terminal.backend().buffer();
    let rows: Vec<(String, bool)> = (0..buffer.area.height)
        .map(|y| {
            let mut text = String::new();
            let mut reversed = false;
            for x in 0..buffer.area.width {
                let cell = &buffer[(x, y)];
                text.push_str(cell.symbol());
                reversed |= cell.modifier.contains(Modifier::REVERSED);
            }
            (text, reversed)
        })
        .collect();
    let reversed_rows: Vec<&String> = rows.iter().filter(|(_, r)| *r).map(|(t, _)| t).collect();
    assert_eq!(
        reversed_rows.len(),
        1,
        "exactly one row is reversed: {rows:?}"
    );
    assert!(
        reversed_rows[0].contains("s1"),
        "the selected shell's row is the reversed one: {:?}",
        reversed_rows[0]
    );
    let y = rows.iter().position(|(_, r)| *r).expect("a reversed row");
    assert!(
        (0..buffer.area.width).all(|x| buffer[(x, y as u16)].modifier.contains(Modifier::REVERSED)),
        "the reverse runs across the whole row"
    );
    assert!(
        rows.iter()
            .filter(|(t, _)| t.contains("WORKING") || t.contains("JOBS") || t.contains("SPEND"))
            .all(|(_, r)| !r),
        "a heading's row is never reversed: {rows:?}"
    );
}

#[test]
fn the_footer_names_enter_attach_on_a_shell() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    let rows = drawn_rows(&drawn(&model));
    let footer = rows.last().expect("the footer row");
    assert!(
        footer.contains("enter attach"),
        "a shell selected names the attach: {footer:?}"
    );
    // With a run selected the hint reads `enter open`, and the footer still
    // fits its width without dropping `q quit`.
    let mut model = TopModel::new(snapshot(vec![row("r01", Liveness::Live)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    let rows = drawn_rows(&drawn(&model));
    let footer = rows.last().expect("the footer row");
    assert!(
        footer.contains("enter open") && footer.contains("q quit"),
        "a run selected names the open: {footer:?}"
    );
}

#[test]
fn the_footer_shows_the_attach_note_and_the_filter() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    model.attach_note = Some("no live shell s9".to_string());
    let footer = drawn_rows(&drawn(&model)).last().cloned().unwrap();
    assert!(
        footer.contains("no live shell s9"),
        "the footer names the failure: {footer:?}"
    );
    model.filter = "cache".to_string();
    let footer = drawn_rows(&drawn(&model)).last().cloned().unwrap();
    assert!(
        footer.contains("filter: cache"),
        "the footer shows the filter text: {footer:?}"
    );
}

#[test]
fn a_narrow_footer_never_drops_q_quit() {
    let mut model = TopModel::new(snapshot_with_shells(vec![], vec![shell("s1")]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 20, 10)));
    model.attach_note = Some("no live shell s9".to_string());
    let mut terminal = Terminal::new(TestBackend::new(30, 10)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let footer = drawn_rows(&terminal).last().cloned().unwrap();
    assert!(
        footer.starts_with("q quit"),
        "the narrow footer keeps `q quit` first: {footer:?}"
    );
    assert!(
        footer.contains("no live shell s9"),
        "and the newest hint, the note: {footer:?}"
    );
}

#[test]
fn the_screen_draws_at_tiny_sizes_without_panicking() {
    for (w, h) in [(1u16, 1u16), (20u16, 3u16), (40u16, 6u16)] {
        let model = TopModel::new(snapshot(vec![row("r01", Liveness::Live)]));
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| draw(f, &model))
            .unwrap_or_else(|_| panic!("the screen draws at {w}x{h}"));
    }
}

// ── the detail view ─────────────────────────────────────────────────────

use crate::daemon::run::{RunId, TurnLogEvent, TurnLogRecord, turn_log_file};

/// RAII-guarded HOME pointing at a fresh tempdir, so a detail test that
/// loads from disk never touches the developer's real `~/.daemoneye`.
struct HomeGuard {
    _lock: crate::TestHomeGuard,
    _tmp: tempfile::TempDir,
}

impl HomeGuard {
    fn new() -> Self {
        let _lock = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("a tempdir");
        unsafe { std::env::set_var("HOME", tmp.path()) };
        HomeGuard { _lock, _tmp: tmp }
    }
}

const DETAIL_ID: &str = "7eb9151d45fa49f1";

fn detail_id() -> RunId {
    RunId::parse(DETAIL_ID).expect("a valid fixture id")
}

fn write_detail_log(notes: usize) {
    let id = detail_id();
    crate::daemon::run::append_turn_event(&TurnLogRecord {
        timestamp: "2026-10-25T09:00:00Z".to_string(),
        run_id: id.clone(),
        event: TurnLogEvent::RunStarted {
            kind: crate::daemon::run::RunKind::Ghost {
                runbook: "disk-full-l4".into(),
                trigger: "webhook".into(),
            },
        },
    });
    for i in 0..notes {
        crate::daemon::run::append_turn_event(&TurnLogRecord {
            timestamp: "2026-10-25T09:00:01Z".to_string(),
            run_id: id.clone(),
            event: TurnLogEvent::Note {
                text: format!("note-{i:03}"),
            },
        });
    }
}

fn select_run(model: &mut TopModel, id: &str) {
    model.selected = Some(Target::Run(id.to_string()));
}

#[test]
fn enter_on_a_run_opens_its_detail() {
    let _g = HomeGuard::new();
    write_detail_log(2);
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    select_run(&mut model, DETAIL_ID);
    press(&mut model, KeyCode::Enter);
    let detail = model.detail.as_ref().expect("the detail opened");
    assert_eq!(
        detail.title(),
        format!(" Run {} ", detail_id()),
        "the detail names the selected run"
    );
    assert!(
        detail.text().contains(DETAIL_ID),
        "the heading names the run: {:?}",
        detail.title()
    );
    assert!(
        detail.text().contains("note-000") && detail.text().contains("note-001"),
        "the log tail is in the text: {:?}",
        detail.title()
    );
    assert_eq!(model.detail_top, 0, "the view opens at the top");
}

#[test]
fn the_detail_draws_inside_its_border_above_the_footer() {
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    model.detail = Some(OpenDetail::Run {
        id: detail_id(),
        text: format!("{DETAIL_ID}  ghost  disk-full-l4\nstatus: running"),
    });
    let rows = drawn_rows(&drawn(&model));
    assert!(
        rows.iter()
            .any(|row| row.contains(&format!("╭ Run {DETAIL_ID} ─"))),
        "a row carries the padded detail title: {rows:?}"
    );
    assert!(
        rows.last().expect("the footer").contains("esc back")
            || rows.last().expect("the footer").contains("q quit"),
        "the footer is on the last row: {:?}",
        rows.last()
    );
    let text: String = rows
        .iter()
        .map(|r| r.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("status: running"),
        "the detail text is inside the border: {text}"
    );
}

#[test]
fn detail_scroll_clamps_at_both_ends() {
    let text = (0..50)
        .map(|i| format!("line-{i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    model.detail = Some(OpenDetail::Run {
        id: detail_id(),
        text,
    });
    // The inner height is the stored height minus the footer, inside the
    // border: 30 - 1 footer - 2 border = 27.
    let inner = model.detail_height();
    assert_eq!(inner, 27, "the detail's inner height is the body height");
    model.detail_top = 5;
    press(&mut model, KeyCode::End);
    assert_eq!(
        model.detail_top, 23,
        "End stops at the last full window: 50 - 27"
    );
    press(&mut model, KeyCode::Down);
    assert_eq!(model.detail_top, 23, "↓ past the end stays");
    press(&mut model, KeyCode::Up);
    assert_eq!(model.detail_top, 22, "one ↑ moves one line back");
    model.detail = Some(OpenDetail::Run {
        id: detail_id(),
        text: "one\ntwo\nthree".to_string(),
    });
    press(&mut model, KeyCode::End);
    assert_eq!(
        model.detail_top, 0,
        "three lines in a 27-line window: End is 0"
    );
}

#[test]
fn detail_refresh_keeps_the_scroll_and_survives_a_vanished_run() {
    let _g = HomeGuard::new();
    write_detail_log(30);
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Live)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    select_run(&mut model, DETAIL_ID);
    press(&mut model, KeyCode::Enter);
    press(&mut model, KeyCode::End);
    let top = model.detail_top;
    assert!(top > 0, "setup: 30 notes overflow the detail window");

    write_detail_log(40);
    model.reload_detail();
    model.after_refresh(model.size);
    assert_eq!(
        model.detail_top, top,
        "a refresh that grew the log keeps the scroll offset"
    );

    std::fs::remove_file(turn_log_file(&detail_id())).expect("removing the log");
    model.reload_detail();
    let detail = model.detail.as_ref().expect("the detail stays open");
    assert!(
        detail
            .text()
            .contains(&format!("run {DETAIL_ID} is no longer on disk")),
        "a vanished run draws the message, not a panic: {}",
        detail.text()
    );
    let mut terminal = Terminal::new(TestBackend::new(100, 30)).unwrap();
    terminal
        .draw(|f| draw(f, &model))
        .expect("the vanished run still draws");
}

#[test]
fn panel_keys_do_nothing_in_the_detail() {
    let mut model = TopModel::new(snapshot(vec![
        row("r01", Liveness::Live),
        row("r02", Liveness::Done),
    ]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    model.detail = Some(OpenDetail::Run {
        id: detail_id(),
        text: "heading\nbody".to_string(),
    });
    let filter = model.filter.clone();
    for code in [
        KeyCode::Tab,
        KeyCode::Char('3'),
        KeyCode::Char('f'),
        KeyCode::Char('/'),
    ] {
        press(&mut model, code);
    }
    assert_eq!(model.filter, filter, "'f' and '/' leave the filter alone");
    assert!(!model.editing, "'/' does not start editing in the detail");
    assert!(
        !model.attach_requested,
        "Enter's neighbours do not ask for the attach in the detail"
    );
}

#[test]
fn esc_closes_the_detail_and_keeps_the_selection() {
    let _g = HomeGuard::new();
    write_detail_log(1);
    let mut model = TopModel::new(snapshot_with_shells(
        vec![row(DETAIL_ID, Liveness::Done)],
        vec![shell("s1")],
    ));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    select_run(&mut model, DETAIL_ID);
    press(&mut model, KeyCode::Enter);
    assert!(model.detail.is_some(), "setup: the detail opened");
    press(&mut model, KeyCode::Esc);
    assert!(model.detail.is_none(), "Esc closes the detail");
    assert_eq!(
        model.selected,
        Some(Target::Run(DETAIL_ID.to_string())),
        "the selection is kept"
    );
}

#[test]
fn the_detail_view_draws_at_tiny_sizes_without_panicking() {
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.detail = Some(OpenDetail::Run {
        id: detail_id(),
        text: format!("{DETAIL_ID}  ghost  disk-full-l4\nno run record yet"),
    });
    for (w, h) in [(40u16, 6u16), (1u16, 1u16)] {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| draw(f, &model))
            .unwrap_or_else(|_| panic!("the detail draws at {w}x{h}"));
    }
}

// ── the filter ──────────────────────────────────────────────────────────

#[test]
fn filter_keys_edit_the_activity_filter() {
    let mut model = TopModel::new(snapshot(vec![]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Char('/'));
    assert!(model.editing, "/ starts editing");
    for code in [KeyCode::Char('e'), KeyCode::Char('q'), KeyCode::Char('x')] {
        press(&mut model, code);
    }
    press(&mut model, KeyCode::Backspace);
    press(&mut model, KeyCode::Enter);
    assert_eq!(model.filter, "eq", "the q typed while editing is kept");
    assert!(!model.editing, "Enter stops editing");
    assert!(!model.quit, "a q typed into the filter never quits");
    press(&mut model, KeyCode::Char('/'));
    press(&mut model, KeyCode::Esc);
    assert_eq!(model.filter, "", "Esc clears the text");
    assert!(!model.editing, "Esc stops editing");
}

#[test]
fn q_and_ctrl_c_quit() {
    let mut model = TopModel::new(snapshot(vec![]));
    press(&mut model, KeyCode::Char('q'));
    assert!(model.quit, "q quits when not editing");
    let mut model = TopModel::new(snapshot(vec![]));
    press(&mut model, KeyCode::Char('/'));
    model.handle_key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL));
    assert!(model.quit, "Ctrl-C quits even while editing");
    let mut model = TopModel::new(snapshot(vec![]));
    model.handle_key(KeyEvent::new_with_kind(
        KeyCode::Char('q'),
        KeyModifiers::NONE,
        KeyEventKind::Release,
    ));
    assert!(!model.quit, "a release event is ignored");
}

#[test]
fn number_keys_type_into_the_filter_while_editing() {
    let mut model = TopModel::new(snapshot(vec![]));
    press(&mut model, KeyCode::Char('/'));
    press(&mut model, KeyCode::Char('3'));
    assert_eq!(
        model.filter, "3",
        "a digit typed while editing goes to the filter"
    );
}

// ── refresh plumbing ────────────────────────────────────────────────────

struct FakeFetcher {
    daemon: Option<DaemonHeader>,
}

impl ShellFetcher for FakeFetcher {
    async fn shells(&self) -> ShellsPanel {
        ShellsPanel::DaemonDown
    }

    async fn alerts(&self) -> AlertsPanel {
        AlertsPanel::DaemonDown
    }

    async fn daemon(&self) -> Option<DaemonHeader> {
        self.daemon.clone()
    }
}

#[test]
fn shells_refresh_replaces_the_daemon_header() {
    let mut model = TopModel::new(snapshot(vec![]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    assert!(model.snapshot.daemon.is_none(), "no daemon at first");
    let fetch = FakeFetcher {
        daemon: Some(DaemonHeader {
            pid: 4242,
            uptime_secs: 90,
            provider: "openai".to_string(),
            model: "gpt-5".to_string(),
        }),
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(shells_refresh(&mut model, &fetch));
    let daemon = model.snapshot.daemon.expect("the header was replaced");
    assert_eq!(daemon.pid, 4242, "the refresh replaced the header");
    assert_eq!(daemon.model, "gpt-5", "the refresh replaced the header");
}

#[test]
fn plan_refresh_holds_disk_while_one_is_in_flight() {
    let f = fp(10);
    // A changed fingerprint while one is in flight asks for nothing.
    assert!(
        !plan_refresh(
            Some(f),
            fp(11),
            Duration::from_secs(1),
            Duration::from_secs(1),
            true
        )
        .disk,
        "a changed fingerprint does not queue a second disk refresh"
    );
    // An aged snapshot while one is in flight asks for nothing.
    assert!(
        !plan_refresh(Some(f), f, DISK_MAX_AGE, Duration::from_secs(5), true).disk,
        "an aged snapshot does not queue a second disk refresh"
    );
    // The first read is held too: at most one in flight.
    assert!(
        !plan_refresh(None, f, Duration::ZERO, Duration::ZERO, true).disk,
        "no last fingerprint does not queue a second disk refresh"
    );
    // The same asks land once the refresh has come back.
    assert!(
        plan_refresh(
            Some(f),
            fp(11),
            Duration::from_secs(1),
            Duration::from_secs(1),
            false
        )
        .disk,
        "a changed fingerprint asks once the refresh landed"
    );
    assert!(
        plan_refresh(Some(f), f, DISK_MAX_AGE, Duration::from_secs(5), false).disk,
        "an aged snapshot asks once the refresh landed"
    );
    assert!(
        plan_refresh(None, f, Duration::ZERO, Duration::ZERO, false).disk,
        "the first read asks once the refresh landed"
    );
}

#[test]
fn apply_disk_keeps_taken_at_follow_and_the_selection() {
    let _g = HomeGuard::new();
    write_detail_log(1);
    let mut model = TopModel::new(snapshot(vec![row("r01", Liveness::Live)]));
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    select_run(&mut model, DETAIL_ID);
    press(&mut model, KeyCode::Enter);
    assert!(model.detail.is_some(), "setup: the detail is open");
    write_detail_log(3);
    let disk = crate::cli::commands::top::DiskPanels {
        runs: vec![row("r02", Liveness::Done), row(DETAIL_ID, Liveness::Live)],
        budget: BudgetPanel {
            ai_cost: 1.5,
            cap: 10.0,
            tokens: 200,
            refused: 1,
            tok_per_s: 0.0,
        },
        activity: vec![activity_row("10:00:00", "ai_cost", "model01")],
        jobs: Vec::new(),
        failures: Vec::new(),
        spend: SpendPanel {
            by_hour: [1.0; 24],
            by_kind: Vec::new(),
        },
    };
    model.apply_disk(disk);
    assert_eq!(
        model.snapshot.budget.ai_cost, 1.5,
        "the Budget panel is replaced"
    );
    assert_eq!(
        model.snapshot.activity.len(),
        1,
        "the Activity panel is replaced"
    );
    assert_eq!(model.snapshot.runs.len(), 2, "the Runs panel is replaced");
    assert_eq!(
        model.snapshot.spend.by_hour[0], 1.0,
        "the Spend panel is replaced"
    );
    // A job and a failure the disk read carries are copied too.
    let disk = crate::cli::commands::top::DiskPanels {
        runs: Vec::new(),
        budget: BudgetPanel {
            ai_cost: 0.0,
            cap: 0.0,
            tokens: 0,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity: Vec::new(),
        jobs: vec![job("weather")],
        failures: vec![crate::cli::commands::top::FailureRow {
            id: "aaaa".to_string(),
            subject: "weather-digest".to_string(),
            outcome: "hard-fail".to_string(),
            summary: None,
        }],
        spend: SpendPanel::default(),
    };
    model.apply_disk(disk);
    assert_eq!(model.snapshot.jobs.len(), 1, "the Jobs panel is replaced");
    assert_eq!(
        model.snapshot.failures.len(),
        1,
        "the Failures panel is replaced"
    );
    let detail = model.detail.as_ref().expect("the detail stays open");
    assert!(
        detail.text().contains("note-002"),
        "the open detail reloaded from disk: {}",
        detail.text()
    );
}

#[test]
fn enter_on_a_project_opens_its_page() {
    let project = |state: &str| crate::ipc::FactoryProject {
        name: "shop".to_string(),
        repo: "/src/shop".to_string(),
        present: true,
        run: Some(crate::ipc::FactoryRunSummary {
            run: "r1".to_string(),
            state_word: state.to_string(),
            ..Default::default()
        }),
    };
    let page = |state: &str| {
        Ok(Box::new(crate::ipc::FactoryView {
            worktree: None,
            project: project(state),
            goal: Some("sell things to people".to_string()),
            phases: Vec::new(),
            history: Vec::new(),
            ask: None,
            others: Vec::new(),
        }))
    };
    let text = |model: &TopModel| model.detail.as_ref().expect("a detail").text().to_string();
    let mut snap = snapshot(vec![]);
    snap.factory = vec![project("running")];
    let mut model = TopModel::new(snap);
    let size = |width| Some(ratatui::layout::Rect::new(0, 0, width, 30));
    model.after_refresh(size(100));
    assert_eq!(model.project_due(), None, "nothing is open");
    press(&mut model, KeyCode::Enter);
    assert!(model.project_opened());
    assert_eq!(text(&model), "asking the daemon…");
    let footer = drawn_rows(&drawn(&model)).last().cloned();
    assert_eq!(footer.unwrap().trim(), "q quit · esc back · ↑↓ scroll");
    assert_eq!(model.project_due().as_deref(), Some("shop"));

    // An answer for a project that was open before is not this one's.
    model.apply_project("other", page("running"));
    assert!(model.project_opened());
    model.apply_project("shop", page("running"));
    assert_eq!(
        model.detail.as_ref().expect("open").title(),
        " Project shop "
    );
    assert!(text(&model).contains("sell things to people"));
    assert_eq!(model.project_due(), None, "the page is current");
    model.after_refresh(size(34));
    assert!(!text(&model).contains("sell things to people"), "narrower");

    // The run moves, so the page is read again; a refusal is shown and retried.
    model.snapshot.factory = vec![project("parked")];
    assert_eq!(model.project_due().as_deref(), Some("shop"));
    model.apply_project("shop", Err("gone\u{1b}".to_string()));
    assert!(text(&model).starts_with("gone") && !text(&model).contains('\u{1b}'));
    assert!(!model.project_opened() && model.project_due().is_some());
    press(&mut model, KeyCode::Esc);
    assert!(model.detail.is_none());
}

/// `top` with the page of a project open that asks something.
fn asking() -> TopModel {
    let project = crate::ipc::FactoryProject {
        name: "shop".to_string(),
        repo: "/src/shop".to_string(),
        present: true,
        run: Some(crate::ipc::FactoryRunSummary {
            run: "r1".to_string(),
            state_word: "parked".to_string(),
            park: Some("park-3".to_string()),
            ..Default::default()
        }),
    };
    let mut snap = snapshot(vec![]);
    snap.factory = vec![project.clone()];
    let mut model = TopModel::new(snap);
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
    press(&mut model, KeyCode::Enter);
    let view = crate::ipc::FactoryView {
        worktree: None,
        project,
        goal: None,
        phases: Vec::new(),
        history: Vec::new(),
        ask: Some(crate::ipc::FactoryAsk {
            evidence: Vec::new(),
            approve: "the change stays".to_string(),
            reject: "the change goes".to_string(),
            stop: "the run ends".to_string(),
        }),
        others: Vec::new(),
    };
    model.apply_project("shop", Ok(Box::new(view)));
    model
}

fn sent(model: &mut TopModel) -> Option<serde_json::Value> {
    let request = model.to_send.take()?;
    Some(serde_json::to_value(request).expect("json")["FactoryAnswer"].take())
}

#[test]
fn an_answer_is_sent_only_after_its_effect_was_shown() {
    for (key, word, effect) in [
        ('a', "approve", "the change stays"),
        ('r', "reject", "the change goes"),
        ('s', "stop", "the run ends"),
    ] {
        let mut model = asking();
        let footer = drawn_rows(&drawn(&model)).last().cloned().unwrap();
        assert!(footer.contains("a approve · r reject · s stop"), "{footer}");
        press(&mut model, KeyCode::Char(key));
        assert!(sent(&mut model).is_none(), "one key sends nothing");
        let rows = drawn_rows(&drawn(&model));
        let at = rows
            .iter()
            .position(|row| row.contains(&format!(" {word}? ")));
        let boxed = &rows[at.expect("the box")..];
        assert!(boxed[1].contains(effect), "{boxed:?}");
        for c in "use q".chars() {
            press(&mut model, KeyCode::Char(c));
        }
        press(&mut model, KeyCode::Backspace);
        assert!(!model.quit, "q is a letter of the note");
        assert!(
            drawn_rows(&drawn(&model))
                .iter()
                .any(|row| row.contains("note (optional): use"))
        );
        press(&mut model, KeyCode::Enter);
        let request = sent(&mut model).expect("an answer");
        assert_eq!(request["run"], "r1");
        assert_eq!(request["park"], "park-3");
        assert_eq!(request["answer"], word);
        assert_eq!(request["note"], "use ");
        assert!(model.answering.is_none() && model.detail.is_some());
    }
}

#[test]
fn an_answer_that_is_left_is_not_sent() {
    let mut model = asking();
    press(&mut model, KeyCode::Char('a'));
    press(&mut model, KeyCode::Esc);
    assert!(sent(&mut model).is_none() && model.answering.is_none());
    assert!(model.detail.is_some(), "the page stays");
    // Without a note there is none, and not an empty one.
    press(&mut model, KeyCode::Char('a'));
    press(&mut model, KeyCode::Enter);
    assert!(sent(&mut model).expect("an answer")["note"].is_null());
}

#[test]
fn pasted_text_is_no_key() {
    let mut model = asking();
    model.handle_paste("approve\n");
    assert!(model.answering.is_none() && sent(&mut model).is_none());
    press(&mut model, KeyCode::Char('r'));
    model.handle_paste("one\ntwo");
    model.handle_paste(&"x".repeat(3000));
    assert!(sent(&mut model).is_none(), "a line break sends nothing");
    press(&mut model, KeyCode::Enter);
    let request = sent(&mut model).expect("an answer");
    let note = request["note"].as_str().expect("a note");
    assert!(note.starts_with("one two"), "{note}");
    assert_eq!(note.chars().count(), 2000);
}

#[test]
fn a_page_that_asks_nothing_takes_no_answer() {
    let mut model = asking();
    if let Some(OpenDetail::Project {
        view: Some(Ok(view)),
        ..
    }) = &mut model.detail
    {
        view.ask = None;
    }
    for key in ['a', 'r', 's'] {
        press(&mut model, KeyCode::Char(key));
        assert!(model.answering.is_none());
    }
    assert!(
        !drawn_rows(&drawn(&model))
            .last()
            .unwrap()
            .contains("approve")
    );
}

#[test]
fn the_end_of_a_long_note_stays_in_sight() {
    let mut model = asking();
    press(&mut model, KeyCode::Char('a'));
    model.handle_paste(&format!("{}END", "x".repeat(200)));
    let rows = drawn_rows(&drawn(&model));
    assert!(
        rows.iter().any(|row| row.contains("xEND\u{2588}")),
        "{rows:?}"
    );
    model.handle_paste(&format!("{}FIN", "\u{26a0}\u{fe0f}".repeat(100)));
    let rows = drawn_rows(&drawn(&model));
    assert!(
        rows.iter().any(|row| row.contains("FIN\u{2588}")),
        "{rows:?}"
    );
}

#[test]
fn the_answers_box_draws_at_any_size() {
    for width in 1..40 {
        for height in 1..8 {
            let mut model = asking();
            press(&mut model, KeyCode::Char('a'));
            model.handle_paste("日本語 a note that is longer than the row");
            let size = ratatui::layout::Rect::new(0, 0, width, height);
            model.after_refresh(Some(size));
            let backend = ratatui::backend::TestBackend::new(width, height);
            let mut terminal = ratatui::Terminal::new(backend).expect("a terminal");
            terminal.draw(|frame| draw(frame, &model)).expect("drawn");
        }
    }
}

fn told(taken: bool, words: &str) -> Told {
    let words = words.to_string();
    Told { taken, words }
}

fn drawn_at(model: &mut TopModel, width: u16, height: u16) -> Vec<String> {
    model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, width, height)));
    let backend = ratatui::backend::TestBackend::new(width, height);
    let mut terminal = ratatui::Terminal::new(backend).expect("a terminal");
    terminal.draw(|frame| draw(frame, model)).expect("drawn");
    drawn_rows(&terminal)
}

/// It has a box of its own there, over the page, broken to the width.
#[test]
fn a_refusal_is_in_the_footer_at_any_width() {
    let refused = "\"approve\" to run r20261230-085102-0a31 was refused: park \"park-1\" is not \
                   run r20261230-085102-0a31's open park (park-2) END";
    let failed = "\"approve\" to run r20261230-085102-0a31 was not answered, so it may not have \
                  been taken: Failed to connect to daemon at /home/me/.daemoneye/var/run/x.sock END";
    for (width, filter) in [(80, ""), (40, ""), (100, "webhook_received")] {
        for (words, must) in [(refused, "refused"), (failed, "not answered")] {
            let mut model = asking();
            model.filter = filter.to_string();
            model.told = vec![told(false, words)];
            let all = drawn_at(&mut model, width, 30).join(" ").replace('│', " ");
            let all = all.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(all.contains(must) && all.contains("END"), "{width}: {all}");
            // It stays for a key that was meant for the page, and goes with Esc,
            // which leaves the page open.
            press(&mut model, KeyCode::Down);
            assert_eq!(model.told.len(), 1);
            press(&mut model, KeyCode::Esc);
            assert!(model.told.is_empty() && model.detail.is_some());
        }
    }
}

#[test]
fn a_reply_with_emoji_is_whole() {
    let mut model = asking();
    model.told = vec![told(
        false,
        &format!("{}END", "\u{26a0}\u{fe0f}".repeat(120)),
    )];
    let all = drawn_at(&mut model, 100, 40).join("");
    assert_eq!(all.matches('\u{26a0}').count(), 120);
    assert!(all.contains("END"));
}

#[test]
fn a_reply_that_comes_while_a_box_is_open_is_not_lost() {
    for taken in [true, false] {
        let mut model = asking();
        press(&mut model, KeyCode::Char('r'));
        model.told.push(told(taken, "the reply"));
        press(&mut model, KeyCode::Char('x'));
        assert_eq!(model.answering.as_ref().expect("the box").note, "x");
        press(&mut model, KeyCode::Esc);
        let rows = drawn_at(&mut model, 100, 30);
        assert!(rows.iter().any(|row| row.contains("the reply")), "{rows:?}");
        press(&mut model, KeyCode::Down);
        assert_eq!(
            model.told.is_empty(),
            taken,
            "only good news goes by itself"
        );
    }
}

#[test]
fn every_answer_on_its_way_is_waited_for() {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .start_paused(true)
        .build();
    rt.expect("a runtime").block_on(async {
        let after = |secs, reply| async move {
            tokio::time::sleep(Duration::from_secs(secs)).await;
            reply
        };
        let message = "taken".to_string();
        let mut sending = Sending::default();
        sending.send("one".into(), after(2, Err(anyhow::anyhow!("no socket"))));
        sending.send(
            "two".into(),
            after(1, Ok(Response::FactoryDone { message })),
        );
        sending.send("three".into(), after(3, Ok(Response::Error("late".into()))));
        sending.send("four".into(), after(60, Ok(Response::Ok)));
        let words = sending.finish(LEAVE_WAIT).await;
        assert_eq!(words[0], told(true, "taken"));
        assert!(words[1].words.starts_with("one was not answered") && !words[1].taken);
        assert_eq!(words[2], told(false, "three was refused: late"));
        assert!(words[3].words.contains("did not say in time") && !words[3].taken);
        assert_eq!(words.len(), 4);
    });
}

#[test]
fn a_row_with_emoji_is_whole() {
    let mut model = asking();
    let line = format!("+{}END", "\u{26a0}\u{fe0f}".repeat(60));
    if let Some(OpenDetail::Project {
        view: Some(Ok(view)),
        ..
    }) = &mut model.detail
    {
        view.ask.as_mut().expect("asks").evidence = vec![crate::ipc::FactoryEvidence {
            title: "the change".to_string(),
            text: line,
        }];
    }
    let all = drawn_at(&mut model, 100, 40).join("");
    assert_eq!(all.matches('\u{26a0}').count(), 60);
    assert!(all.contains("END"));
}

#[test]
fn the_box_names_the_question_and_a_note_that_was_cut() {
    let mut model = asking();
    press(&mut model, KeyCode::Char('a'));
    let title = |model: &TopModel| drawn_rows(&drawn(model)).join("\n");
    assert!(title(&model).contains("approve? · no gate, park-3"));
    model.handle_paste(&"x".repeat(2000));
    assert!(title(&model).contains("optional"), "all of it fits");
    model.handle_paste("y");
    assert!(title(&model).contains("cut at 2000"));
}
