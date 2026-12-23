use super::*;
use crate::cli::commands::top::{DaemonHeader, ShellFetcher, ShellsPanel, TopRunRow};
use chrono::{DateTime, Utc};
use std::cell::RefCell;
use std::collections::VecDeque;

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

// ── follow ──────────────────────────────────────────────────────────────

#[test]
fn follow_selects_the_newest_live_run() {
    let rows = vec![
        row("a", Liveness::Done),
        row("b", Liveness::Live),
        row("c", Liveness::Live),
    ];
    assert_eq!(follow_target(&rows), 1, "the first live row wins");
    let none = vec![row("a", Liveness::Done)];
    assert_eq!(follow_target(&none), 0, "no live row falls back to 0");
}

#[test]
fn scrolling_stops_follow_and_f_resumes_it() {
    let mut model = TopModel::new(snapshot(vec![
        row("a", Liveness::Live),
        row("b", Liveness::Done),
    ]));
    assert!(model.follow, "starts following");
    assert_eq!(model.selected, 0);
    press(&mut model, KeyCode::Down);
    assert!(!model.follow, "scrolling stops follow");
    assert_eq!(model.selected, 1);
    press(&mut model, KeyCode::Down);
    assert_eq!(model.selected, 1, "clamped at the last row");
    press(&mut model, KeyCode::Up);
    assert_eq!(model.selected, 0);
    press(&mut model, KeyCode::Up);
    assert_eq!(model.selected, 0, "clamped at the first row");
    press(&mut model, KeyCode::Char('f'));
    assert!(model.follow, "f resumes follow");
    assert_eq!(model.selected, 0, "follow snaps back to the live row");
}

pub(super) fn press(model: &mut TopModel, code: KeyCode) {
    model.handle_key(KeyEvent::new(code, KeyModifiers::NONE));
}

// ── filter editing ──────────────────────────────────────────────────────

#[test]
fn filter_keys_edit_the_activity_filter() {
    let mut model = TopModel::new(snapshot(vec![]));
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

// ── the screen ──────────────────────────────────────────────────────────

pub(super) fn snapshot(runs: Vec<TopRunRow>) -> crate::cli::commands::top::TopSnapshot {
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
        foreground: None,
        last_line: None,
        programs: Vec::new(),
        sandbox: None,
        profile: None,
    }
}

pub(super) fn snapshot_with(
    runs: Vec<TopRunRow>,
    activity: Vec<crate::cli::commands::top::ActivityRow>,
) -> crate::cli::commands::top::TopSnapshot {
    let taken_at: DateTime<Utc> = "2026-10-22T00:00:00Z".parse().expect("a fixed time");
    crate::cli::commands::top::TopSnapshot {
        taken_at,
        runs,
        budget: crate::cli::commands::top::BudgetPanel {
            ai_cost: 0.5,
            cap: 0.0,
            tokens: 100,
            refused: 0,
            tok_per_s: 0.0,
        },
        activity,
        shells: crate::cli::commands::top::ShellsPanel::DaemonDown,
        alerts: crate::cli::commands::top::AlertsPanel::DaemonDown,
        daemon: None,
        chats: crate::cli::commands::top::ChatsPanel::DaemonDown,
        in_flight_runs: None,
    }
}

pub(super) fn snapshot_with_shells(
    runs: Vec<TopRunRow>,
    shells: Vec<crate::ipc::ShellInfo>,
) -> crate::cli::commands::top::TopSnapshot {
    let mut snap = snapshot_with(runs, vec![]);
    snap.shells = crate::cli::commands::top::ShellsPanel::Rows(shells);
    snap
}

pub(super) fn snapshot_with_all(
    runs: Vec<TopRunRow>,
    activity: Vec<crate::cli::commands::top::ActivityRow>,
    shells: Vec<crate::ipc::ShellInfo>,
) -> crate::cli::commands::top::TopSnapshot {
    let mut snap = snapshot_with(runs, activity);
    snap.shells = crate::cli::commands::top::ShellsPanel::Rows(shells);
    snap
}

pub(super) fn activity_row(
    time: &str,
    name: &str,
    summary: &str,
) -> crate::cli::commands::top::ActivityRow {
    crate::cli::commands::top::ActivityRow {
        time: time.to_string(),
        name: name.to_string(),
        summary: summary.to_string(),
    }
}

#[test]
fn filtered_activity_collapses_repeats() {
    let activity: Vec<crate::cli::commands::top::ActivityRow> = (0..5)
        .map(|i| activity_row(&format!("09:00:0{i}"), "cache_refresh_error", "pane gone"))
        .collect();
    let model = TopModel::new(snapshot_with(vec![], activity));
    let out = model.filtered_activity();
    assert_eq!(
        out.len(),
        1,
        "five identical consecutive rows collapse: {out:?}"
    );
    assert_eq!(
        out.first().map(|r| r.summary.as_str()),
        Some("pane gone ×5"),
        "the single row is marked ×5 and keeps the last time: {out:?}"
    );
    assert_eq!(
        out.first().map(|r| r.time.as_str()),
        Some("09:00:04"),
        "the merged row keeps the last time of its run"
    );
}

/// The drawn screen as rows, one `String` per row, so a title needle is
/// matched within a single row and not across the whole screen.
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

/// Assert a title needle sits on one row, and no row carries a doubled
/// padding on either side of a title.
fn assert_title_rows(rows: &[String], needles: &[&str]) {
    for needle in needles {
        assert!(
            rows.iter().any(|row| row.contains(needle)),
            "a row contains {needle:?}: {rows:?}"
        );
    }
    for row in rows {
        assert!(
            !row.contains("╭  ") && !row.contains("  ─"),
            "no doubled padding on a title row: {row:?}"
        );
    }
}

#[test]
fn every_title_is_padded_once() {
    for (w, h) in [(80u16, 24u16), (160u16, 48u16)] {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        let model = TopModel::new(snapshot(vec![]));
        terminal.draw(|f| draw(f, &model)).unwrap();
        let rows = drawn_rows(&terminal);
        assert_title_rows(
            &rows,
            &[
                "╭ 1 Runs ─",
                "╭ 2 Budget ─",
                "╭ 3 Shells ─",
                "╭ 4 Activity ─",
            ],
        );
    }
}

#[test]
fn screen_draws_the_five_panels() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let model = TopModel::new(snapshot(vec![]));
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    for title in ["Runs", "Budget", "Shells", "Alerts", "Activity"] {
        assert!(
            text.contains(title),
            "the {title} title is on screen: {text:?}"
        );
    }
    assert!(
        text.contains("daemon not running"),
        "the daemon-down mark is in the Shells panel: {text:?}"
    );
    assert!(
        text.contains("following"),
        "the footer names the mode: {text:?}"
    );
}

#[test]
fn screen_draws_the_header_line() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut snap = snapshot(vec![]);
    snap.daemon = Some(crate::cli::commands::top::DaemonHeader {
        pid: 4242,
        uptime_secs: 95,
        provider: "anthropic".to_string(),
        model: "claude-opus-4-6".to_string(),
    });
    let model = TopModel::new(snap);
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(text.contains("pid 4242"), "row 0 names the pid: {text:?}");
    assert!(
        text.contains("up 1m 35s"),
        "row 0 names the uptime: {text:?}"
    );
    let mut snap = snapshot(vec![]);
    snap.daemon = None;
    let model = TopModel::new(snap);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        text.contains("daemon not running"),
        "a down daemon names itself in the header: {text:?}"
    );
}

#[test]
fn screen_colours_the_budget_bar() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut snap = snapshot(vec![]);
    snap.budget.ai_cost = 8.5;
    snap.budget.cap = 10.0;
    let model = TopModel::new(snap);
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    let (_, level) = budget_bar(8.5, 10.0, 20).expect("a bar at 85%");
    assert_eq!(level, BarLevel::Warn, "85% is a warn");
    let filled = text.matches('\u{2588}').count();
    let empty = text.matches('\u{2591}').count();
    assert!(
        filled > 0 && empty > 0,
        "the bar is on screen with both cells: filled {filled} empty {empty}"
    );
    let yellow = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .any(|c| c.fg == ratatui::style::Color::Yellow);
    assert!(yellow, "the bar draws yellow: {text:?}");
}

#[test]
fn screen_shows_the_budget_percentage() {
    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        let mut snap = snapshot(vec![]);
        snap.budget.ai_cost = 8.5;
        snap.budget.cap = 10.0;
        let model = TopModel::new(snap);
        terminal.draw(|f| draw(f, &model)).unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .flat_map(|c| c.symbol().chars())
            .collect();
        assert!(
            text.contains("85%"),
            "the drawn buffer holds 85% at {w}x{h}: {text:?}"
        );
    }
}

#[test]
fn screen_shows_the_percentage_over_the_cap() {
    for (w, h) in [(80u16, 24u16), (120u16, 40u16)] {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        let mut snap = snapshot(vec![]);
        snap.budget.ai_cost = 15.0;
        snap.budget.cap = 10.0;
        let model = TopModel::new(snap);
        terminal.draw(|f| draw(f, &model)).unwrap();
        let text: String = terminal
            .backend()
            .buffer()
            .content
            .iter()
            .flat_map(|c| c.symbol().chars())
            .collect();
        assert!(
            text.contains("150%"),
            "the drawn buffer holds 150% at {w}x{h}: {text:?}"
        );
    }
}

#[test]
fn screen_fades_with_more_runs_than_fit() {
    let runs: Vec<TopRunRow> = (0..20)
        .map(|i| {
            let mut r = row(&format!("r{i:02}"), Liveness::Done);
            if i % 2 == 1 {
                r = row(&format!("r{i:02}"), Liveness::Live);
                r.age_s = 10;
            } else {
                r.age_s = 600;
            }
            r
        })
        .collect();
    let done_ids: Vec<String> = (0..20).step_by(2).map(|i| format!("r{i:02}")).collect();
    let live_ids: Vec<String> = (1..20).step_by(2).map(|i| format!("r{i:02}")).collect();
    for selected in [0usize, 19] {
        let mut model = TopModel::new(snapshot(runs.clone()));
        model.follow = false;
        model.selected = selected;
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| draw(f, &model)).expect("a draw");
        let rows: Vec<Vec<(char, ratatui::style::Modifier)>> = (0..24)
            .map(|y| {
                (0..80)
                    .map(|x| {
                        let c = &terminal.backend().buffer().content[y * 80 + x];
                        (c.symbol().chars().next().unwrap_or(' '), c.modifier)
                    })
                    .collect()
            })
            .collect();
        let dimmed: Vec<String> = rows
            .iter()
            .filter(|r| {
                r.iter()
                    .any(|(_, m)| m.contains(ratatui::style::Modifier::DIM))
            })
            .map(|r| r.iter().map(|(c, _)| c).collect())
            .collect();
        assert!(
            !dimmed.is_empty(),
            "a visible finished run dims, selection {selected}"
        );
        for line in &dimmed {
            assert!(
                done_ids.iter().any(|id| line.contains(id)),
                "a dimmed line is a finished run's: {line:?}"
            );
            assert!(
                !line.contains("ID KIND"),
                "the column header never dims: {line:?}"
            );
            assert!(
                !live_ids.iter().any(|id| line.contains(id)),
                "a live run never dims: {line:?}"
            );
        }
    }
}

#[test]
fn screen_dims_only_finished_runs() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let live = row("aaaa", Liveness::Live);
    let mut done = row("dddd", Liveness::Done);
    done.age_s = 600;
    let model = TopModel::new(snapshot(vec![live, done]));
    terminal.draw(|f| draw(f, &model)).unwrap();
    let rows: Vec<Vec<(char, ratatui::style::Modifier)>> = (0..24)
        .map(|y| {
            (0..80)
                .map(|x| {
                    let c = &terminal.backend().buffer().content[y * 80 + x];
                    (c.symbol().chars().next().unwrap_or(' '), c.modifier)
                })
                .collect()
        })
        .collect();
    let dimmed: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(_, r)| {
            r.iter()
                .any(|(_, m)| m.contains(ratatui::style::Modifier::DIM))
        })
        .map(|(y, _)| y)
        .collect();
    assert!(!dimmed.is_empty(), "a finished run draws dim: {rows:?}");
    for y in &dimmed {
        let line: String = rows[*y].iter().map(|(c, _)| c).collect();
        assert!(
            line.contains("dddd") && !line.contains("ID KIND") && !line.contains("aaaa"),
            "only the finished run's line dims: {line:?}"
        );
    }
}

#[test]
fn screen_header_clock_is_the_draw_time() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut snap = snapshot(vec![]);
    snap.taken_at = "2026-10-22T00:00:00Z".parse().expect("a fixed time");
    let model = TopModel::new(snap);
    let draw_time = "2026-10-22T09:00:00+00:00"
        .parse::<DateTime<FixedOffset>>()
        .expect("a fixed time");
    terminal
        .draw(|f| draw_at(f, &model, draw_time))
        .expect("a draw");
    let header: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .take(80)
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        header.contains("09:00:00"),
        "the header names the draw time: {header:?}"
    );
    assert!(
        !header.contains("00:00:00"),
        "the header does not name taken_at's clock: {header:?}"
    );
}

#[test]
fn shells_refresh_replaces_the_daemon_header() {
    let mut model = TopModel::new(snapshot(vec![]));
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

struct FakeFetcher {
    daemon: Option<DaemonHeader>,
}

impl ShellFetcher for FakeFetcher {
    async fn shells(&self) -> ShellsPanel {
        ShellsPanel::DaemonDown
    }

    async fn alerts(&self) -> crate::cli::commands::top::AlertsPanel {
        crate::cli::commands::top::AlertsPanel::DaemonDown
    }

    async fn daemon(&self) -> Option<DaemonHeader> {
        self.daemon.clone()
    }
}

#[test]
fn activity_panel_shows_the_newest_rows() {
    let activity: Vec<_> = (1..=40)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let model = TopModel::new(snapshot_with(vec![], activity));
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        text.contains("model40"),
        "the newest row is on screen: {text:?}"
    );
    assert!(
        !text.contains("model01"),
        "the oldest row scrolled off: {text:?}"
    );
}

#[test]
fn selected_run_stays_on_screen() {
    let runs: Vec<_> = (1..=20)
        .rev()
        .map(|i| row(&format!("r{i:02}"), Liveness::Done))
        .collect();
    let mut model = TopModel::new(snapshot(runs));
    model.follow = false;
    model.selected = 19;
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        text.contains("r01"),
        "the selected id is on screen: {text:?}"
    );
    assert!(
        !text.contains("r20"),
        "the window scrolled past the newest row: {text:?}"
    );
    assert!(
        text.contains("ID"),
        "the header line stays visible: {text:?}"
    );
}

// ── focus ────────────────────────────────────────────────────────────────

#[test]
fn focus_cycles_with_tab_and_wraps() {
    let mut model = TopModel::new(snapshot(vec![]));
    assert_eq!(model.focus, Panel::Runs, "the screen starts on Runs");
    for want in [Panel::Budget, Panel::Shells, Panel::Activity, Panel::Runs] {
        press(&mut model, KeyCode::Tab);
        assert_eq!(model.focus, want, "Tab moves to the next panel");
    }
    press(&mut model, KeyCode::BackTab);
    assert_eq!(
        model.focus,
        Panel::Activity,
        "BackTab from Runs wraps to Activity"
    );
    press(&mut model, KeyCode::BackTab);
    assert_eq!(model.focus, Panel::Shells, "BackTab moves back one panel");
}

#[test]
fn number_keys_jump_focus() {
    let mut model = TopModel::new(snapshot(vec![]));
    press(&mut model, KeyCode::Char('3'));
    assert_eq!(model.focus, Panel::Shells, "3 jumps to Shells");
    press(&mut model, KeyCode::Char('1'));
    assert_eq!(model.focus, Panel::Runs, "1 jumps to Runs");
    press(&mut model, KeyCode::Char('4'));
    assert_eq!(model.focus, Panel::Activity, "4 jumps to Activity");
    press(&mut model, KeyCode::Char('2'));
    assert_eq!(model.focus, Panel::Budget, "2 jumps to Budget");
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
    assert_eq!(model.focus, Panel::Runs, "a digit leaves the focus");
}

// ── scroll keys act on the focused panel only ────────────────────────────

#[test]
fn arrows_move_only_the_focused_panel() {
    let activity: Vec<_> = (1..=30)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let shells: Vec<_> = (1..=10).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_all(
        vec![row("r01", Liveness::Live)],
        activity,
        shells,
    ));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    model.clamp_offsets();
    let selected = model.selected;
    let activity_top = model.activity_top;
    press(&mut model, KeyCode::Down);
    assert_eq!(
        model.shells_selected, 1,
        "↓ moves the Shells selection when Shells is focused"
    );
    assert_eq!(
        model.selected, selected,
        "the Runs selection does not move when Shells is focused"
    );
    assert!(model.follow, "the Runs follow does not stop");
    assert!(model.tailing, "Activity keeps tailing");
    assert_eq!(
        model.activity_top, activity_top,
        "the Activity offset does not move when Shells is focused"
    );
    for _ in 0..4 {
        press(&mut model, KeyCode::Down);
    }
    assert!(
        model.shells_top > 0,
        "the window follows the selection past its edge"
    );
    let (shells_top, shells_selected) = (model.shells_top, model.shells_selected);
    press(&mut model, KeyCode::Up);
    assert_eq!(
        model.shells_selected,
        shells_selected - 1,
        "↑ moves the Shells selection back one"
    );
    assert_eq!(
        model.shells_top, shells_top,
        "the window holds while the selection fits"
    );
    model.focus = Panel::Budget;
    for code in [
        KeyCode::Up,
        KeyCode::Down,
        KeyCode::PageUp,
        KeyCode::PageDown,
        KeyCode::Home,
        KeyCode::End,
    ] {
        press(&mut model, code);
        assert_eq!(
            model.shells_top, shells_top,
            "a scroll key on Budget leaves the Shells offset"
        );
        assert_eq!(
            model.shells_selected,
            shells_selected - 1,
            "a scroll key on Budget leaves the Shells selection"
        );
        assert!(model.follow, "a scroll key on Budget leaves the follow");
        assert!(model.tailing, "a scroll key on Budget leaves the tailing");
    }
}

#[test]
fn shells_scroll_clamps_at_both_ends() {
    let shells: Vec<_> = (1..=20).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    press(&mut model, KeyCode::Up);
    assert_eq!(
        model.shells_selected, 0,
        "↑ at the top stays on the first shell"
    );
    assert_eq!(model.shells_top, 0, "↑ at the top leaves the window");
    press(&mut model, KeyCode::End);
    assert_eq!(model.shells_selected, 19, "End selects the last shell");
    assert_eq!(
        model.shells_top, 14,
        "End shows the last full window: 20 - 6"
    );
    press(&mut model, KeyCode::Down);
    assert_eq!(model.shells_selected, 19, "↓ at the last shell stays");
    assert_eq!(model.shells_top, 14, "↓ at the bottom leaves the window");
    press(&mut model, KeyCode::Up);
    assert_eq!(
        model.shells_selected, 18,
        "one ↑ from the bottom moves one shell"
    );
    assert_eq!(
        model.shells_top, 14,
        "the window holds while the selection fits"
    );
    let shells: Vec<_> = (1..=3).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    press(&mut model, KeyCode::End);
    assert_eq!(model.shells_selected, 2, "End selects the last shell");
    assert_eq!(
        model.shells_top, 0,
        "End on content that fits stays at the top"
    );
}

// ── Activity tailing ─────────────────────────────────────────────────────

#[test]
fn activity_tails_until_scrolled() {
    let activity: Vec<_> = (1..=30)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with(vec![], activity));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Activity;
    model.clamp_offsets();
    assert!(model.tailing, "the panel starts tailing");
    assert_eq!(
        model.activity_top, 20,
        "tailing shows the newest rows: 30 - 10"
    );
    // A refresh that adds rows moves the window with them.
    let more: Vec<_> = (1..=35)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    model.snapshot.activity = more;
    model.clamp_offsets();
    assert!(model.tailing, "new rows do not stop the tail");
    assert_eq!(
        model.activity_top, 25,
        "tailing shows the newest rows after the refresh"
    );
    press(&mut model, KeyCode::Up);
    assert!(!model.tailing, "↑ stops tailing");
    let frozen = model.activity_top;
    let still: Vec<_> = (1..=40)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    model.snapshot.activity = still;
    model.clamp_offsets();
    assert!(!model.tailing, "a refresh does not resume tailing");
    assert_eq!(
        model.activity_top, frozen,
        "new rows arriving leave the top row fixed"
    );
}

#[test]
fn activity_scrolling_to_the_bottom_resumes_tailing() {
    let activity: Vec<_> = (1..=30)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with(vec![], activity));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Activity;
    model.clamp_offsets();
    press(&mut model, KeyCode::Up);
    assert!(!model.tailing, "↑ stops tailing");
    // Twenty presses move the window back to its bottom.
    for _ in 0..20 {
        press(&mut model, KeyCode::Down);
    }
    assert!(
        model.tailing,
        "scrolling until the newest row is visible resumes tailing"
    );
    press(&mut model, KeyCode::Up);
    press(&mut model, KeyCode::End);
    assert!(model.tailing, "End resumes tailing");
}

#[test]
fn f_resumes_follow_and_tailing() {
    let activity: Vec<_> = (1..=30)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let shells: Vec<_> = (1..=20).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_all(
        vec![row("r01", Liveness::Live)],
        activity,
        shells,
    ));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Runs;
    press(&mut model, KeyCode::Down);
    assert!(!model.follow, "scrolling Runs stops the follow");
    model.focus = Panel::Shells;
    for _ in 0..7 {
        press(&mut model, KeyCode::Down);
    }
    let (shells_top, shells_selected) = (model.shells_top, model.shells_selected);
    assert!(shells_top > 0, "the Shells window followed the selection");
    assert_eq!(shells_selected, 7, "the Shells selection moved to s7");
    assert!(!model.follow, "the Runs follow stopped");
    assert!(model.tailing, "Activity still tails until it is scrolled");
    model.focus = Panel::Activity;
    press(&mut model, KeyCode::Up);
    assert!(!model.tailing, "Activity stopped tailing");
    model.focus = Panel::Shells;
    press(&mut model, KeyCode::Char('f'));
    assert!(model.follow, "f resumes the Runs follow");
    assert!(model.tailing, "f resumes Activity tailing");
    assert_eq!(
        model.shells_selected, shells_selected,
        "f leaves the Shells selection where it was"
    );
    assert_eq!(
        model.shells_top, shells_top,
        "f leaves the Shells scroll where it was"
    );
}

#[test]
fn page_and_home_keys_move_by_a_page() {
    let activity: Vec<_> = (1..=100)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with(vec![], activity));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Activity;
    model.clamp_offsets();
    assert!(model.tailing, "the panel starts tailing");
    press(&mut model, KeyCode::Home);
    assert!(!model.tailing, "Home stops tailing");
    assert_eq!(model.activity_top, 0, "Home shows row 0 at the top");
    press(&mut model, KeyCode::PageDown);
    assert_eq!(
        model.activity_top, 9,
        "PageDown moves the top by the page: 10 - 1"
    );
    press(&mut model, KeyCode::End);
    assert!(model.tailing, "End resumes tailing");
    // The tail's top is 90 (100 - 10); one PageUp of 9 lands on 81.
    press(&mut model, KeyCode::PageUp);
    assert_eq!(
        model.activity_top, 81,
        "PageUp moves up a page from the tail"
    );
}

#[test]
fn empty_panels_ignore_scroll_keys() {
    let mut model = TopModel::new(snapshot_with(vec![], vec![]));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    for focus in [Panel::Runs, Panel::Budget, Panel::Shells, Panel::Activity] {
        model.focus = focus;
        for code in [
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::PageUp,
            KeyCode::PageDown,
            KeyCode::Home,
            KeyCode::End,
        ] {
            press(&mut model, code);
            assert_eq!(
                model.shells_top, 0,
                "a scroll key on {focus:?} leaves the Shells offset at 0"
            );
            assert_eq!(
                model.activity_top, 0,
                "a scroll key on {focus:?} leaves the Activity offset at 0"
            );
            assert_eq!(
                model.selected, 0,
                "a scroll key on {focus:?} leaves the Runs selection at 0"
            );
        }
    }
}

#[test]
fn offsets_clamp_when_content_or_size_shrinks() {
    let activity: Vec<_> = (1..=100)
        .map(|i| activity_row("12:00:00", "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with(vec![], activity));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Activity;
    model.clamp_offsets();
    press(&mut model, KeyCode::Home);
    press(&mut model, KeyCode::PageDown);
    model.activity_top = 80;
    model.clamp_offsets();
    assert_eq!(
        model.activity_top, 80,
        "a top of 80 of 100 rows with height 10 stays: 100 - 10 = 90 >= 80"
    );
    // A filter that leaves 5 rows clamps the offset back inside. The
    // filter keeps every `ai_cost` row, so 100 rows stay; the point is
    // that the clamp sees the filtered count.
    model.filter = "ai_cost".to_string();
    model.clamp_offsets();
    let top = model.activity_top;
    let total = activity_text(&model.filtered_activity()).lines().count();
    assert_eq!(total, 100, "the filter keeps every ai_cost row");
    assert!(
        top + model.heights.activity <= total,
        "the window lies inside the filtered content: top {top} + 10 <= {total}"
    );
    // A filter that leaves fewer rows than the panel shows clamps the
    // offset to 0.
    model.filter = "model01".to_string();
    model.clamp_offsets();
    let top = model.activity_top;
    assert_eq!(top, 0, "a window taller than the content clamps to 0");
    // Halved heights clamp the offset again.
    model.filter = "ai_cost".to_string();
    model.heights.activity = 5;
    model.clamp_offsets();
    let top = model.activity_top;
    let total = activity_text(&model.filtered_activity()).lines().count();
    assert!(
        top + model.heights.activity <= total,
        "the window lies inside the content at the smaller height"
    );
    assert!(top <= total.saturating_sub(model.heights.activity));
}

// ── visible_range ────────────────────────────────────────────────────────

#[test]
fn visible_range_never_leaves_the_content() {
    assert!(
        visible_range(0, 10, 0).is_empty(),
        "no content gives an empty range"
    );
    assert_eq!(
        visible_range(5, 10, 0),
        0..5,
        "content under the height shows all of it"
    );
    assert_eq!(
        visible_range(20, 10, 15),
        10..20,
        "a top past the last window clamps to the last window"
    );
    assert!(
        visible_range(5, 0, 0).is_empty(),
        "a zero height shows nothing"
    );
    for total in [0usize, 1, 5, 20] {
        for inner_h in [0usize, 1, 6, 10] {
            for top in [0usize, 3, 15, 100] {
                let range = visible_range(total, inner_h, top);
                assert!(
                    range.start <= range.end && range.end <= total,
                    "the range lies inside 0..{total}: {range:?}"
                );
            }
        }
    }
}

// ── screen ───────────────────────────────────────────────────────────────

#[test]
fn screen_names_the_focused_panel() {
    let mut model = TopModel::new(snapshot(vec![]));
    model.focus = Panel::Shells;
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let buffer = terminal.backend().buffer().content.clone();
    let cells_at = |y: u16| {
        (0..80)
            .map(|x| &buffer[y as usize * 80 + x as usize])
            .collect::<Vec<_>>()
    };
    let title_row_of = |needle: &str| {
        (0..24u16)
            .find(|y| {
                cells_at(*y)
                    .iter()
                    .map(|c| c.symbol())
                    .collect::<String>()
                    .contains(needle)
            })
            .expect("the title row")
    };
    let shells_row = title_row_of(" 3 Shells ");
    let runs_row = title_row_of(" 1 Runs ");
    let shells_cyan = cells_at(shells_row)
        .iter()
        .filter(|c| c.fg == ratatui::style::Color::Cyan)
        .count();
    assert!(
        shells_cyan >= 9,
        "the focused Shells title is cyan: {shells_cyan} cells"
    );
    let runs_cyan = cells_at(runs_row)
        .iter()
        .filter(|c| c.fg == ratatui::style::Color::Cyan)
        .count();
    assert_eq!(runs_cyan, 0, "the unfocused Runs title is not cyan");
    let footer = cells_at(23).iter().map(|c| c.symbol()).collect::<String>();
    assert!(
        footer.contains("focus: Shells"),
        "the footer names the focus: {footer:?}"
    );
}

#[test]
fn screen_draws_scrolled_shells() {
    let shells: Vec<_> = (1..=10).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.shells_top = 2;
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let text: String = terminal
        .backend()
        .buffer()
        .content
        .iter()
        .flat_map(|c| c.symbol().chars())
        .collect();
    assert!(
        text.contains("s3 chat"),
        "the third shell is the first body row at offset 2: {text:?}"
    );
    assert!(
        !text.contains("s1 chat"),
        "the first shell scrolled off: {text:?}"
    );
    assert!(
        !text.contains("s2 chat"),
        "the second shell scrolled off with it: {text:?}"
    );
}

// ── bounce 1: stored heights and the sliding Activity window ─────────────

/// The heights `draw_at` lays out, computed here from the drawn text so a
/// drift in the input convention between drawing and measuring fails.
fn drawn_heights(model: &TopModel, size: ratatui::layout::Rect) -> PanelHeights {
    let now_unix = model.snapshot.taken_at.timestamp().max(0) as u64;
    let rects = plan_layout(
        size,
        runs_text(&model.snapshot.runs).lines().count(),
        budget_text(&model.snapshot.budget).lines().count()
            + usize::from(model.snapshot.budget.cap > 0.0),
        shells_text(&model.snapshot.shells).lines().count(),
        alerts_lines(&model.snapshot.alerts, now_unix),
    );
    PanelHeights {
        runs: inner_height(rects.runs),
        shells: inner_height(rects.shells),
        activity: inner_height(rects.activity),
        detail: inner_height(detail_rect(&rects, size)),
    }
}

#[test]
fn stored_heights_match_the_drawn_layout() {
    let size = ratatui::layout::Rect::new(0, 0, 80, 24);
    for cap in [0.0, 10.0] {
        let mut model = TopModel::new(snapshot_with_all(
            vec![row("r01", Liveness::Live), row("r02", Liveness::Done)],
            vec![],
            vec![shell("s1")],
        ));
        model.snapshot.budget.cap = cap;
        model.after_refresh(Some(size));
        assert_eq!(
            model.heights,
            drawn_heights(&model, size),
            "the stored heights match the drawn layout at cap {cap}"
        );
        // The content grows; no resize in between.
        model.snapshot.shells =
            ShellsPanel::Rows((1..=10).map(|i| shell(&format!("s{i}"))).collect());
        model.snapshot.runs = (1..=20)
            .map(|i| row(&format!("r{i:02}"), Liveness::Done))
            .collect();
        model.after_refresh(Some(size));
        assert_eq!(
            model.heights,
            drawn_heights(&model, size),
            "the stored heights follow the grown content at cap {cap}"
        );
    }
}

/// The loop's refresh path — `after_refresh`, never `refresh_heights` on
/// its own — re-measures the stored heights after any content refresh,
/// with no resize in between.
#[test]
fn content_refresh_re_measures_heights() {
    let size = ratatui::layout::Rect::new(0, 0, 80, 24);
    let mut model = TopModel::new(snapshot_with_all(
        vec![row("r01", Liveness::Live), row("r02", Liveness::Done)],
        vec![],
        vec![shell("s1")],
    ));
    model.after_refresh(Some(size));
    let before = model.heights;

    // A disk refresh grows the runs from 2 to 20.
    model.snapshot.runs = (1..=20)
        .map(|i| row(&format!("r{i:02}"), Liveness::Done))
        .collect();
    model.after_refresh(Some(size));
    assert_ne!(
        model.heights, before,
        "a run refresh moves the heights: {} -> {:?}",
        before.runs, model.heights.runs
    );
    assert_eq!(
        model.heights,
        drawn_heights(&model, size),
        "the stored heights match the drawn layout after the run refresh"
    );

    // A shells refresh grows the shells from 1 to 10.
    model.snapshot.shells = ShellsPanel::Rows((1..=10).map(|i| shell(&format!("s{i}"))).collect());
    model.after_refresh(Some(size));
    assert_eq!(
        model.heights,
        drawn_heights(&model, size),
        "the stored heights match the drawn layout after the shells refresh"
    );
}

#[test]
fn scrolled_activity_holds_its_rows_as_the_window_slides() {
    let activity: Vec<_> = (1..=50)
        .map(|i| activity_row(&format!("12:{i:02}:00"), "ai_cost", &format!("model{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with(vec![], activity));
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 8,
        detail: 0,
    };
    // The Alerts panel now takes the rows Shells used to leave it: shrink
    // the panel's own expectation, not the screen.
    model.heights.activity = 5;
    model.focus = Panel::Activity;
    model.clamp_offsets();
    for _ in 0..10 {
        press(&mut model, KeyCode::Up);
    }
    assert!(!model.tailing, "scrolled up 10, the panel stopped tailing");
    assert_eq!(model.activity_top, 35, "the tail top is 45; 10 up is 35");
    let panel_text = |terminal: &Terminal<ratatui::backend::TestBackend>| -> Vec<String> {
        (0..24u16)
            .map(|y| {
                (0..80u16)
                    .map(|x| terminal.backend().buffer().content[(y * 80 + x) as usize].symbol())
                    .collect::<String>()
            })
            .filter(|l| l.contains("model"))
            .collect()
    };
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).expect("a draw");
    let before = panel_text(&terminal);
    assert_eq!(
        before.len(),
        5,
        "the panel's rows are on screen: {before:?}"
    );
    // A refresh drops the five oldest rows and lands five new ones: the
    // window slides under a fixed index.
    let mut fresh: Vec<_> = (6..=50)
        .map(|i| activity_row(&format!("12:{i:02}:00"), "ai_cost", &format!("model{i:02}")))
        .collect();
    fresh.extend(
        (51..=55)
            .map(|i| activity_row(&format!("12:{i:02}:00"), "ai_cost", &format!("model{i:02}"))),
    );
    model.snapshot.activity = fresh;
    model.hold_activity();
    model.clamp_offsets();
    terminal.draw(|f| draw(f, &model)).expect("a draw");
    let after = panel_text(&terminal);
    assert_eq!(
        before, after,
        "the visible rows hold still as the window slides"
    );
    press(&mut model, KeyCode::End);
    terminal.draw(|f| draw(f, &model)).expect("a draw");
    let end = panel_text(&terminal);
    assert!(
        end.iter().any(|l| l.contains("model55")),
        "End shows the newest row: {end:?}"
    );
    assert!(
        !end.iter().any(|l| l.contains("model05")),
        "End left the scrolled window: {end:?}"
    );
}

// ── run detail ───────────────────────────────────────────────────────────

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

fn open_detail_on(model: &mut TopModel) {
    model.open_detail(detail_id());
}

#[test]
fn enter_opens_the_selected_runs_detail() {
    let _g = HomeGuard::new();
    write_detail_log(2);
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.selected = 0;
    press(&mut model, KeyCode::Enter);
    let detail = model.detail.as_ref().expect("the detail opened");
    assert_eq!(detail.id, detail_id(), "the detail names the selected run");
    assert!(
        detail.text.contains(DETAIL_ID),
        "the heading names the run: {:?}",
        detail.id
    );
    assert!(
        detail.text.contains("note-000") && detail.text.contains("note-001"),
        "the log tail is in the text: {:?}",
        detail.id
    );
    assert_eq!(model.detail_top, 0, "the view opens at the top");
}

#[test]
fn enter_does_nothing_off_runs_with_no_runs_or_while_editing() {
    let mut model = TopModel::new(snapshot(vec![]));
    model.selected = 0;
    press(&mut model, KeyCode::Enter);
    assert!(model.detail.is_none(), "no runs, no detail");

    let mut model = TopModel::new(snapshot(vec![
        row("r01", Liveness::Live),
        row("r02", Liveness::Done),
    ]));
    model.focus = Panel::Shells;
    press(&mut model, KeyCode::Enter);
    assert!(model.detail.is_none(), "Enter off Runs does nothing");

    model.focus = Panel::Runs;
    press(&mut model, KeyCode::Char('/'));
    assert!(model.editing, "setup: the filter is being edited");
    press(&mut model, KeyCode::Enter);
    assert!(
        model.detail.is_none() && !model.editing,
        "while editing, Enter ends editing and opens nothing"
    );
}

#[test]
fn esc_restores_focus_selection_and_offsets() {
    let _g = HomeGuard::new();
    write_detail_log(1);
    let activity: Vec<crate::cli::commands::top::ActivityRow> = (0..30)
        .map(|i| activity_row(&format!("09:00:{i:02}"), "event", &format!("row-{i:02}")))
        .collect();
    let mut model = TopModel::new(snapshot_with_all(
        vec![row("r01", Liveness::Live), row("r02", Liveness::Done)],
        activity,
        vec![shell("s1"), shell("s2"), shell("s3")],
    ));
    model.focus = Panel::Shells;
    model.selected = 1;
    model.heights = PanelHeights {
        runs: 3,
        shells: 2,
        activity: 10,
        detail: 4,
    };
    model.activity_top = 2;
    model.tailing = false;
    model.clamp_offsets();
    model.shells_top = 1;
    let (focus, selected, shells_top, activity_top) = (
        model.focus,
        model.selected,
        model.shells_top,
        model.activity_top,
    );
    assert_eq!(activity_top, 2, "setup: the Activity window sat at row 2");
    open_detail_on(&mut model);
    assert!(model.detail.is_some(), "setup: the detail opened");
    press(&mut model, KeyCode::Esc);
    assert!(model.detail.is_none(), "Esc closes the detail");
    assert_eq!(model.focus, focus, "Esc restores the focus");
    assert_eq!(model.selected, selected, "Esc restores the selection");
    assert_eq!(model.shells_top, shells_top, "Esc restores Shells' offset");
    assert_eq!(
        model.activity_top, activity_top,
        "Esc restores Activity's offset"
    );
}

#[test]
fn detail_scroll_clamps_at_both_ends() {
    let text = (0..50)
        .map(|i| format!("line-{i:02}"))
        .collect::<Vec<_>>()
        .join("\n");
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.detail = Some(OpenDetail {
        id: detail_id(),
        text,
    });
    model.heights = PanelHeights {
        runs: 3,
        shells: 4,
        activity: 10,
        detail: 10,
    };
    model.detail_top = 5;
    press(&mut model, KeyCode::End);
    assert_eq!(model.detail_top, 40, "End stops at the last full window");
    press(&mut model, KeyCode::Down);
    assert_eq!(model.detail_top, 40, "↓ past the end stays 40");
    press(&mut model, KeyCode::Up);
    assert_eq!(model.detail_top, 39, "one ↑ moves one line back");

    model.detail = Some(OpenDetail {
        id: detail_id(),
        text: "one\ntwo\nthree".to_string(),
    });
    press(&mut model, KeyCode::End);
    assert_eq!(
        model.detail_top, 0,
        "three lines in a ten-line window: End is 0"
    );
}

#[test]
fn detail_refresh_keeps_the_scroll_and_survives_a_vanished_run() {
    let _g = HomeGuard::new();
    let size = ratatui::layout::Rect::new(0, 0, 80, 24);
    write_detail_log(30);
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Live)]));
    open_detail_on(&mut model);
    model.after_refresh(Some(size));
    press(&mut model, KeyCode::End);
    let top = model.detail_top;
    assert!(top > 0, "setup: 30 notes overflow a 20-line panel");

    write_detail_log(40);
    model.reload_detail();
    model.after_refresh(Some(size));
    assert_eq!(
        model.detail_top, top,
        "a refresh that grew the log keeps the scroll offset"
    );

    std::fs::remove_file(turn_log_file(&detail_id())).expect("removing the log");
    model.reload_detail();
    let detail = model.detail.as_ref().expect("the detail stays open");
    assert!(
        detail
            .text
            .contains(&format!("run {DETAIL_ID} is no longer on disk")),
        "a vanished run draws the message, not a panic: {}",
        detail.text
    );
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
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
    model.focus = Panel::Shells;
    model.detail = Some(OpenDetail {
        id: detail_id(),
        text: "heading\nbody".to_string(),
    });
    let (focus, filter, follow, tailing) = (
        model.focus,
        model.filter.clone(),
        model.follow,
        model.tailing,
    );
    for code in [
        KeyCode::Tab,
        KeyCode::Char('3'),
        KeyCode::Char('f'),
        KeyCode::Char('/'),
    ] {
        press(&mut model, code);
    }
    assert_eq!(
        model.focus, focus,
        "Tab does not move the focus in the detail"
    );
    assert_eq!(model.filter, filter, "'f' and '/' leave the filter alone");
    assert!(!model.editing, "'/' does not start editing in the detail");
    assert_eq!(
        model.follow, follow,
        "'f' does not change follow in the detail"
    );
    assert_eq!(
        model.tailing, tailing,
        "'f' does not change tailing in the detail"
    );
}

#[test]
fn the_detail_title_is_padded_once() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut model = TopModel::new(snapshot(vec![
        row("r01", Liveness::Live),
        row("r02", Liveness::Done),
    ]));
    model.detail = Some(OpenDetail {
        id: detail_id(),
        text: "7eb9151d45fa49f1  ghost  disk-full-l4 ← webhook  hard-fail  2m".to_string(),
    });
    terminal.draw(|f| draw(f, &model)).unwrap();
    let rows = drawn_rows(&terminal);
    assert!(
        rows.iter()
            .any(|row| row.contains(&format!("╭ Run {} ─", DETAIL_ID))),
        "a row contains the padded detail title: {rows:?}"
    );
    for row in &rows {
        assert!(
            !row.contains("╭  Run"),
            "no doubled padding before the detail title: {row:?}"
        );
    }
}

#[test]
fn screen_draws_the_detail_view() {
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    let mut model = TopModel::new(snapshot(vec![
        row("r01", Liveness::Live),
        row("r02", Liveness::Done),
    ]));
    model.detail = Some(OpenDetail {
        id: detail_id(),
        text: "7eb9151d45fa49f1  ghost  disk-full-l4 ← webhook  hard-fail  2m\nstatus: hard_fail"
            .to_string(),
    });
    let draw_time = "2026-10-22T09:00:00+00:00"
        .parse::<DateTime<FixedOffset>>()
        .expect("a fixed time");
    terminal
        .draw(|f| draw_at(f, &model, draw_time))
        .expect("a draw");
    let text: String = terminal
        .backend()
        .to_string()
        .lines()
        .map(|l| format!("{l}\n"))
        .collect();
    assert!(
        text.contains(&format!("╭ Run {DETAIL_ID} ─")),
        "the panel is titled with the run id: {text}"
    );
    assert!(
        text.contains("esc back"),
        "the footer names esc back: {text}"
    );
    assert!(
        !text.contains(" 1 Runs "),
        "the panels are not drawn behind the detail: {text}"
    );
}

#[test]
fn screen_detail_on_a_tiny_terminal() {
    let mut model = TopModel::new(snapshot(vec![row(DETAIL_ID, Liveness::Done)]));
    model.detail = Some(OpenDetail {
        id: detail_id(),
        text: "7eb9151d45fa49f1  ghost  disk-full-l4\nno run record yet".to_string(),
    });
    for (w, h) in [(40u16, 6u16), (1u16, 1u16)] {
        let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(w, h)).unwrap();
        terminal
            .draw(|f| draw(f, &model))
            .unwrap_or_else(|_| panic!("the detail draws at {w}x{h}"));
    }
}

// ── Shells selection (M36 phase-04a) ─────────────────────────────────────

/// Each drawn row as `(text, any cell reversed)`.
fn drawn_rows_reversed(terminal: &Terminal<ratatui::backend::TestBackend>) -> Vec<(String, bool)> {
    let buffer = terminal.backend().buffer();
    (0..buffer.area.height)
        .map(|y| {
            let mut text = String::new();
            let mut reversed = false;
            for x in 0..buffer.area.width {
                let cell = &buffer[(x, y)];
                text.push_str(cell.symbol());
                reversed |= cell.modifier.contains(ratatui::style::Modifier::REVERSED);
            }
            (text, reversed)
        })
        .collect()
}

/// A `SeqFetcher` answers the refreshes with its queued `ShellsPanel`s
/// in order, then `DaemonDown`.
struct SeqFetcher {
    shells: RefCell<VecDeque<ShellsPanel>>,
}

impl ShellFetcher for SeqFetcher {
    async fn shells(&self) -> ShellsPanel {
        self.shells
            .borrow_mut()
            .pop_front()
            .unwrap_or(ShellsPanel::DaemonDown)
    }

    async fn alerts(&self) -> crate::cli::commands::top::AlertsPanel {
        crate::cli::commands::top::AlertsPanel::DaemonDown
    }

    async fn daemon(&self) -> Option<DaemonHeader> {
        None
    }
}

#[test]
fn shells_selection_moves_follows_and_survives_refresh() {
    let shells: Vec<_> = (1..=20).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    assert_eq!(
        model.shells_selected, 0,
        "the panel starts on the first shell"
    );
    press(&mut model, KeyCode::Down);
    assert_eq!(model.shells_selected, 1, "↓ moves the selection");
    assert_eq!(
        model.shells_top, 0,
        "the window holds while the selection fits"
    );
    for _ in 0..6 {
        press(&mut model, KeyCode::Down);
    }
    assert_eq!(model.shells_selected, 7, "six more ↓ move six shells");
    assert_eq!(model.shells_top, 2, "the window follows: 7 + 1 - 6");
    press(&mut model, KeyCode::Up);
    assert_eq!(model.shells_selected, 6, "↑ moves the selection back one");
    assert_eq!(
        model.shells_top, 2,
        "the window holds while the selection fits"
    );
    press(&mut model, KeyCode::End);
    assert_eq!(model.shells_selected, 19, "End selects the last shell");
    assert_eq!(
        model.shells_top, 14,
        "the window shows the last full window"
    );
    press(&mut model, KeyCode::Down);
    assert_eq!(model.shells_selected, 19, "↓ at the last shell stays");
    press(&mut model, KeyCode::Home);
    assert_eq!(model.shells_selected, 0, "Home selects the first shell");
    assert_eq!(model.shells_top, 0, "the window follows Home");
    press(&mut model, KeyCode::PageDown);
    assert_eq!(model.shells_selected, 5, "PageDown moves a page: 6 - 1");

    // A shells refresh keeps the selection on the same shell id.
    let shells: Vec<_> = (1..=10).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    for _ in 0..4 {
        press(&mut model, KeyCode::Down);
    }
    assert_eq!(model.shells_selected, 4, "setup: s5 is selected");
    let fetch = SeqFetcher {
        shells: RefCell::new(VecDeque::from(vec![ShellsPanel::Rows(vec![
            shell("s9"),
            shell("s5"),
            shell("s7"),
        ])])),
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(shells_refresh(&mut model, &fetch));
    assert_eq!(
        model.shells_selected, 1,
        "the refresh keeps the selection on s5"
    );
    // The selected shell is gone: the selection clamps into the new list.
    let fetch = SeqFetcher {
        shells: RefCell::new(VecDeque::from(vec![ShellsPanel::Rows(vec![
            shell("s9"),
            shell("s7"),
        ])])),
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(shells_refresh(&mut model, &fetch));
    assert_eq!(
        model.shells_selected, 1,
        "a gone shell's selection clamps into the new rows"
    );
    // No rows: the keys do nothing.
    let fetch = SeqFetcher {
        shells: RefCell::new(VecDeque::from(vec![ShellsPanel::Rows(vec![])])),
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(shells_refresh(&mut model, &fetch));
    press(&mut model, KeyCode::Down);
    assert_eq!(model.shells_selected, 0, "an empty panel ignores ↓");
    assert_eq!(model.shells_top, 0, "an empty panel leaves the window");
    let fetch = SeqFetcher {
        shells: RefCell::new(VecDeque::from(vec![ShellsPanel::DaemonDown])),
    };
    tokio::runtime::Runtime::new()
        .expect("a runtime")
        .block_on(shells_refresh(&mut model, &fetch));
    press(&mut model, KeyCode::End);
    assert_eq!(model.shells_selected, 0, "daemon down, the keys do nothing");
}

#[test]
fn shells_selection_draws_reversed() {
    let shells: Vec<_> = (1..=3).map(|i| shell(&format!("s{i}"))).collect();
    let mut model = TopModel::new(snapshot_with_shells(vec![], shells));
    model.heights = PanelHeights {
        runs: 3,
        shells: 6,
        activity: 10,
        detail: 0,
    };
    model.focus = Panel::Shells;
    press(&mut model, KeyCode::Down);
    let mut terminal = Terminal::new(ratatui::backend::TestBackend::new(80, 24)).unwrap();
    terminal.draw(|f| draw(f, &model)).unwrap();
    let rows = drawn_rows_reversed(&terminal);
    let reversed_rows = |needle: &str| {
        rows.iter()
            .filter(|(t, r)| *r && t.contains(needle))
            .count()
    };
    assert_eq!(
        reversed_rows("s2 "),
        1,
        "the selected shell's row is reversed: {rows:?}"
    );
    assert_eq!(
        reversed_rows("s1 "),
        0,
        "an unselected shell's row is not reversed: {rows:?}"
    );
    assert_eq!(
        reversed_rows("s3 "),
        0,
        "an unselected shell's row is not reversed: {rows:?}"
    );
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
fn apply_disk_keeps_taken_at_follow_and_detail() {
    let _g = HomeGuard::new();
    write_detail_log(1);
    let mut model = TopModel::new(snapshot(vec![row("r01", Liveness::Live)]));
    let taken = model.snapshot.taken_at;
    open_detail_on(&mut model);
    assert!(model.detail.is_some(), "setup: the detail is open");
    write_detail_log(3);
    let disk = crate::cli::commands::top::DiskPanels {
        runs: vec![row("r02", Liveness::Done), row(DETAIL_ID, Liveness::Live)],
        budget: crate::cli::commands::top::BudgetPanel {
            ai_cost: 1.5,
            cap: 10.0,
            tokens: 200,
            refused: 1,
            tok_per_s: 0.0,
        },
        activity: vec![activity_row("10:00:00", "ai_cost", "model01")],
    };
    model.apply_disk(disk);
    assert_eq!(
        model.snapshot.taken_at, taken,
        "the frame's taken_at is kept"
    );
    assert!(model.follow, "the apply does not touch follow");
    assert_eq!(model.selected, 1, "follow re-targets the fresh live row");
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
    let detail = model.detail.as_ref().expect("the detail stays open");
    assert!(
        detail.text.contains("note-002"),
        "the open detail reloaded from disk: {}",
        detail.text
    );
}
