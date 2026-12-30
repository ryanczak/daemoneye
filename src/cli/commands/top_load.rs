//! `top`'s loaders and change fingerprint: the Runs, Budget, Shells and header reads, `take_snapshot`, `fingerprint`.

use super::factory::factory_panel;
use super::jobs::{failure_rows, spend_panel};
use super::*;

// ── Loaders ──────────────────────────────────────────────────────────────────

/// Build the Runs panel from the run cache: up to 20 rows, running first,
/// then the rest newest first. A finished run comes from the cache without
/// a file read; a running run is read again only when its log's mtime or
/// length moved (M52 09b2). The start instant and the mtime come from the
/// same read as the summary.
fn load_runs(
    run_rows: &[CachedRunRow],
    now: DateTime<Utc>,
    in_flight: Option<&[String]>,
) -> Vec<TopRunRow> {
    let mut rows: Vec<(TopRunRow, DateTime<Utc>, bool)> = Vec::new();
    for run in run_rows {
        let Some(started) = run.started else {
            continue;
        };
        let running = !run.state.is_terminal();
        let row = TopRunRow {
            id: run.id.as_str().to_string(),
            kind: run.kind.label().to_string(),
            subject: run_subject(&run.kind),
            state: state_word(&run.state),
            turns: run.turns,
            age_s: (now - started).num_seconds(),
            liveness: liveness(running, run.modified, now, in_flight, run.id.as_str()),
        };
        rows.push((row, started, running));
    }
    sort_rows(rows).into_iter().take(MAX_RUN_ROWS).collect()
}

/// What the run is, from the `RunStarted` kind: `chat:<8>`,
/// `<runbook> ← <trigger>`, `job:<job>` or `<agent> ← <8>`; a `40`-character
/// subject is cut to `32` with `…`; `-` is never a kind, so this is only
/// reached with a real one.
pub(super) fn run_subject(kind: &crate::daemon::run::RunKind) -> String {
    use crate::daemon::run::RunKind;
    const MAX_SUBJECT: usize = 32;
    let raw = match kind {
        RunKind::Chat { session } => format!("chat:{}", short_session(session)),
        RunKind::Ghost { runbook, trigger } => format!("{runbook} ← {trigger}"),
        RunKind::Scheduled { job } => format!("job:{job}"),
        RunKind::Delegated { agent, parent } => {
            format!("{agent} ← {}", short_session(parent.as_str()))
        }
    };
    if raw.chars().count() > MAX_SUBJECT {
        format!("{}…", raw.chars().take(MAX_SUBJECT).collect::<String>())
    } else {
        raw
    }
}

/// The state word the Runs panel prints for a summary, matching `run list`'s
/// table (`src/daemon/run/list.rs`).
pub(super) fn state_word(state: &crate::daemon::run::RunState) -> String {
    use crate::daemon::run::RunState;
    match state {
        RunState::Running => "running".to_string(),
        RunState::Complete => "complete".to_string(),
        RunState::HardFail(_) => "hard-fail".to_string(),
        RunState::BudgetExceeded(_) => "budget-exceeded".to_string(),
        RunState::Cancelled { .. } => "cancelled".to_string(),
    }
}

/// Running runs first, then the rest newest first. Pure: takes the rows with
/// their start instants and running flags, returns the order.
pub(super) fn sort_rows(mut rows: Vec<(TopRunRow, DateTime<Utc>, bool)>) -> Vec<TopRunRow> {
    // A dead run is not in flight however fresh its log looks: it sorts with
    // the finished ones, not with the running ones.
    let is_running = |(row, _, running): &(TopRunRow, DateTime<Utc>, bool)| {
        *running && row.liveness != Liveness::Dead
    };
    rows.sort_by(|a, b| match (is_running(a), is_running(b)) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => b.1.cmp(&a.1),
    });
    rows.into_iter().map(|(row, _, _)| row).collect()
}

/// Read today's event values for the Budget and Activity panels. Reads the
/// segments in the local-day window, like every other disk reader.
fn read_today_events() -> Vec<serde_json::Value> {
    let (from, to) = local_day_bounds(Local::now());
    let mut events = Vec::new();
    for_each_event_between(Some(from), Some(to), &mut |value| {
        events.push(value.clone());
    });
    events
}

/// Read the disk panels: the Runs panel, the Budget panel and the Activity
/// rows. No daemon involved; `in_flight` is the daemon's answer about the
/// runs it holds (phase 09b2's dead-run rule), `None` when it did not answer.
pub fn disk_panels(
    cache: &mut RunCache,
    config_cap: f64,
    in_flight: Option<&[String]>,
) -> DiskPanels {
    let now = Utc::now();
    let events = read_today_events();
    let run_rows = cache.refresh();
    DiskPanels {
        runs: load_runs(&run_rows, now, in_flight),
        budget: fold_today(&events, now, config_cap),
        activity: last_activity(&events),
        jobs: job_rows(&run_rows, in_flight),
        failures: failure_rows(&run_rows, in_flight),
        spend: spend_panel(&events),
    }
}

/// Ask the daemon for its live PTY shells. One read-only `Request::ShellList`,
/// nothing written. A daemon that answers anything other than a shell list is
/// as good as a daemon that is not running: the panel says so either way.
/// Rows stamped `exited_unix` are dropped here, where the panel's rows are
/// built (M36 phase-21e): what the panel draws is what selection and
/// Enter-attach index into, so the panel never shows or attaches an exited
/// shell. The daemon's own `/shells` still shows them.
pub async fn shells_panel() -> ShellsPanel {
    match super::ipc_client::request_once(crate::ipc::Request::ShellList).await {
        Ok(crate::ipc::Response::ShellList { shells }) => ShellsPanel::Rows(panel_rows(shells)),
        _ => ShellsPanel::DaemonDown,
    }
}

/// The panel-row filter, the predicate the match arm above applies. A
/// separate function so tests drive the production one rather than a copy.
pub(crate) fn panel_rows(shells: Vec<crate::ipc::ShellInfo>) -> Vec<crate::ipc::ShellInfo> {
    shells
        .into_iter()
        .filter(|shell| shell.exited_unix.is_none())
        .collect()
}

/// Ask the daemon for the header facts: pid, uptime, provider and model. One
/// read-only `Request::Status`, nothing written. `None` when no daemon answers.
pub async fn daemon_header() -> Option<DaemonHeader> {
    match super::ipc_client::request_once(crate::ipc::Request::Status).await {
        Ok(crate::ipc::Response::DaemonStatus(s)) => Some(DaemonHeader {
            pid: s.pid,
            uptime_secs: s.uptime_secs,
            provider: s.provider,
            model: s.model,
        }),
        _ => None,
    }
}

/// Replace the model's Shells panel and daemon header with fresh answers
/// from the daemon: one read-only `Request::ShellList` and one
/// `Request::Status`, the header's facts on the same 2 s cadence as the
/// shells. The selection is kept by its `Target` (09d1): a shell that has
/// gone lets `after_refresh` land the selection on its neighbour. A test
/// drives it without a daemon behind the [`ShellFetcher`] seam.
pub(crate) async fn shells_refresh(
    model: &mut crate::cli::commands::top_tui::TopModel,
    fetch: &impl ShellFetcher,
) {
    model.snapshot.shells = fetch.shells().await;
    model.snapshot.alerts = fetch.alerts().await;
    model.snapshot.daemon = fetch.daemon().await;
    // The runs in flight decide which running runs are dead (09b2), so they
    // follow the daemon on every shells tick, with the chat rows.
    let (chats, in_flight_runs) = fetch.chats().await;
    model.snapshot.chats = chats;
    model.snapshot.in_flight_runs = in_flight_runs;
    model.snapshot.factory = fetch.factory().await;
    // The page counts its ages from here: the first frame's time would stand still.
    model.snapshot.taken_at = Utc::now();
    model.after_refresh(model.size);
}

/// The daemon answers the live loop asks for: its shells, its firing alerts,
/// the header's facts, and the chat rows with the runs in flight. The production impl calls the real IPC client;
/// tests install a fake, so the loop's tests stay hermetic.
pub(crate) trait ShellFetcher {
    fn shells(&self) -> impl Future<Output = ShellsPanel>;
    fn alerts(&self) -> impl Future<Output = AlertsPanel>;
    fn daemon(&self) -> impl Future<Output = Option<DaemonHeader>>;
    /// The chat rows and the runs in flight. A fetcher that does not name
    /// it answers as a daemon that is down.
    fn chats(&self) -> impl Future<Output = (ChatsPanel, Option<Vec<String>>)> {
        async { (ChatsPanel::DaemonDown, None) }
    }
    /// The factory's projects.
    fn factory(&self) -> impl Future<Output = Vec<crate::ipc::FactoryProject>> {
        async { Vec::new() }
    }
}

/// The production fetcher: real read-only IPC, one round-trip per call.
pub(crate) struct IpcFetcher;

impl ShellFetcher for IpcFetcher {
    async fn shells(&self) -> ShellsPanel {
        shells_panel().await
    }

    async fn alerts(&self) -> AlertsPanel {
        alerts_panel().await
    }

    async fn daemon(&self) -> Option<DaemonHeader> {
        daemon_header().await
    }

    async fn chats(&self) -> (ChatsPanel, Option<Vec<String>>) {
        chats_panel().await
    }

    async fn factory(&self) -> Vec<crate::ipc::FactoryProject> {
        factory_panel().await
    }
}

/// Ask the daemon for its firing alerts: one read-only `Request::AlertList`.
/// The rows come back worst first, in the daemon's order. The daemon-down
/// mark when no daemon answers or the reply is not an `AlertState`.
pub async fn alerts_panel() -> AlertsPanel {
    match super::ipc_client::request_once(crate::ipc::Request::AlertList).await {
        Ok(crate::ipc::Response::AlertState { alerts }) => AlertsPanel::Rows(alerts),
        _ => AlertsPanel::DaemonDown,
    }
}

/// Ask the daemon for its live chat rows and the runs in flight. One
/// read-only `Request::TopState`, nothing written. A daemon that answers
/// anything other than a `TopState` is as good as a daemon that is not
/// running: the panel says so either way, and the runs in flight read as
/// `None`.
pub async fn chats_panel() -> (ChatsPanel, Option<Vec<String>>) {
    match super::ipc_client::request_once(crate::ipc::Request::TopState).await {
        Ok(crate::ipc::Response::TopState(state)) => {
            (ChatsPanel::Rows(state.chats), Some(state.in_flight_runs))
        }
        _ => (ChatsPanel::DaemonDown, None),
    }
}

/// Take one frame: the disk panels plus the Shells panel from the daemon.
pub async fn take_snapshot(cache: &mut RunCache, config_cap: f64) -> TopSnapshot {
    let now = Utc::now();
    let (shells, alerts, daemon, (chats, in_flight_runs), factory) = tokio::join!(
        shells_panel(),
        alerts_panel(),
        daemon_header(),
        chats_panel(),
        factory_panel()
    );
    let DiskPanels {
        runs,
        budget,
        activity,
        jobs,
        failures,
        spend,
    } = disk_panels(cache, config_cap, in_flight_runs.as_deref());
    TopSnapshot {
        taken_at: now,
        runs,
        budget,
        activity,
        shells,
        alerts,
        daemon,
        chats,
        in_flight_runs,
        jobs,
        failures,
        spend,
        factory,
    }
}

// ── Fingerprint ──────────────────────────────────────────────────────────────

/// The stats-only fingerprint the live loop re-reads on: the runs directory's
/// entry count and newest mtime, today's segment's length and mtime. Reads
/// no file contents, so it costs nothing to poll.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct TopFingerprint {
    /// Entries under `var/log/runs/`.
    pub runs_entries: u64,
    /// The newest entry's mtime, in seconds since the epoch; 0 when none.
    pub runs_newest_mtime_s: u64,
    /// Today's segment file's length in bytes; 0 when there is none.
    pub segment_len: u64,
    /// Today's segment file's mtime, in seconds since the epoch; 0 when none.
    pub segment_mtime_s: u64,
}

/// A segment file's length and mtime, or zeros when there is none.
fn file_stats(path: &std::path::Path) -> (u64, u64) {
    match std::fs::metadata(path) {
        Ok(meta) => (
            meta.len(),
            meta.modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_secs())
                .unwrap_or(0),
        ),
        Err(_) => (0, 0),
    }
}

/// Read the runs directory's stats only: how many entries it holds and the
/// newest entry's mtime. Never opens a file.
fn runs_dir_stats() -> (u64, u64) {
    let Ok(entries) = std::fs::read_dir(crate::config::runs_dir()) else {
        return (0, 0);
    };
    let mut count: u64 = 0;
    let mut newest: u64 = 0;
    for entry in entries.flatten() {
        count += 1;
        if let Ok(meta) = entry.metadata()
            && let Ok(m) = meta.modified()
            && let Ok(d) = m.duration_since(std::time::UNIX_EPOCH)
        {
            newest = newest.max(d.as_secs());
        }
    }
    (count, newest)
}

/// Read the fingerprint from disk: stats only, never file contents.
pub fn fingerprint() -> TopFingerprint {
    let (runs_entries, runs_newest_mtime_s) = runs_dir_stats();
    let (segment_len, segment_mtime_s) = file_stats(&crate::config::current_event_segment_path());
    TopFingerprint {
        runs_entries,
        runs_newest_mtime_s,
        segment_len,
        segment_mtime_s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::ipc::ShellInfo;

    /// A `ShellInfo` row: id, and an exit stamp only when `exited`.
    fn shell_row(id: &str, exited: bool) -> ShellInfo {
        ShellInfo {
            id: id.to_string(),
            host: "local".to_string(),
            owner: "chat:deadbeef".to_string(),
            started_unix: 0,
            dedicated: false,
            exited_unix: exited.then_some(42),
            last_command: None,
            foreground: None,
            last_line: None,
            programs: Vec::new(),
            sandbox: None,
            profile: None,
            where_label: None,
        }
    }

    /// The panel-row filter under test is the production `panel_rows`
    /// (brought in by `use super::*`), not a copy: a copy would pass while
    /// the production arm drifted.

    #[test]
    fn shells_panel_omits_exited_rows() {
        let rows = panel_rows(vec![shell_row("s1", false), shell_row("s2", true)]);
        assert_eq!(
            rows.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(),
            ["s1"],
            "the exited row is dropped where the panel's rows are built"
        );
    }

    /// A fetcher whose daemon holds one run in flight.
    struct InFlightFetcher;

    impl ShellFetcher for InFlightFetcher {
        async fn shells(&self) -> ShellsPanel {
            ShellsPanel::Rows(Vec::new())
        }
        async fn alerts(&self) -> AlertsPanel {
            AlertsPanel::Rows(Vec::new())
        }
        async fn daemon(&self) -> Option<DaemonHeader> {
            None
        }
        async fn chats(&self) -> (ChatsPanel, Option<Vec<String>>) {
            (
                ChatsPanel::Rows(Vec::new()),
                Some(vec!["run-new".to_string()]),
            )
        }
        async fn factory(&self) -> Vec<crate::ipc::FactoryProject> {
            vec![crate::ipc::FactoryProject {
                name: "shop".to_string(),
                repo: "/shop".to_string(),
                present: true,
                run: Some(crate::ipc::FactoryRunSummary {
                    state_word: "parked".to_string(),
                    park_gate: Some("blocker".to_string()),
                    since: Some(Utc::now().timestamp() - 150),
                    ..Default::default()
                }),
            }]
        }
    }

    /// M52 09b2: the runs in flight decide which running runs are dead, so
    /// the live loop's shells tick refreshes them. A list kept from the first
    /// frame would call every run started since then dead.
    #[test]
    fn shells_refresh_follows_the_runs_in_flight() {
        let snapshot = TopSnapshot {
            taken_at: Utc::now() - chrono::Duration::minutes(5),
            runs: Vec::new(),
            budget: BudgetPanel {
                ai_cost: 0.0,
                tokens: 0,
                cap: 0.0,
                refused: 0,
                tok_per_s: 0.0,
            },
            activity: Vec::new(),
            shells: ShellsPanel::DaemonDown,
            alerts: AlertsPanel::DaemonDown,
            daemon: None,
            chats: ChatsPanel::DaemonDown,
            in_flight_runs: Some(Vec::new()),
            jobs: Vec::new(),
            failures: Vec::new(),
            spend: SpendPanel::default(),
            factory: Vec::new(),
        };
        let mut model = crate::cli::commands::top_tui::TopModel::new(snapshot);
        tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap()
            .block_on(shells_refresh(&mut model, &InFlightFetcher));
        assert_eq!(
            model.snapshot.in_flight_runs,
            Some(vec!["run-new".to_string()]),
            "the tick replaces the first frame's list"
        );
        assert_eq!(model.snapshot.chats, ChatsPanel::Rows(Vec::new()));
        assert_eq!(model.snapshot.factory[0].name, "shop", "and the projects");
        model.after_refresh(Some(ratatui::layout::Rect::new(0, 0, 100, 30)));
        let shown = crate::cli::commands::rows_to_plain_text(&model.page_rows());
        assert!(
            shown.contains("shop") && shown.contains("blocker 2m"),
            "its age is that of now, not of the first frame: {shown}"
        );
    }
}
