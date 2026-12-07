//! The restart handover: the fail-closed decision, the in-flight run
//! preconditions, the successor exe path, the spawn, and the
//! `var/run/restart-failed` record.

use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::daemon::run::InFlightRun;

/// How long a restart waits for in-flight chat turns and cancelled ghost
/// runs to end, before refusing by name.
pub const RUN_WAIT: Duration = Duration::from_secs(30);

/// How often the in-flight wait polls the run registry.
const RUN_POLL: Duration = Duration::from_millis(100);

/// How long the successor waits for the old daemon's instance `flock`: the
/// old daemon's shutdown includes the MCP supervisor's 15 s stop.
pub const SUCCESSOR_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The decision a `Request::Restart` arrives at from the config check.
#[derive(Debug, PartialEq, Eq)]
pub enum RestartDecision {
    /// Go: reply `Restarting`, spawn the successor, then SIGTERM to self.
    Go,
    /// Refuse and keep running; the string is the user-facing reason.
    Refuse(String),
}

/// The fail-closed rule: any `Error` diagnostic in the config check refuses
/// the restart and names each error; `Warning`s and a clean file go.
pub fn decide(errors: &[String]) -> RestartDecision {
    if errors.is_empty() {
        RestartDecision::Go
    } else {
        RestartDecision::Refuse(format!(
            "restart refused: config.toml has errors — {}",
            errors.join("\n")
        ))
    }
}

/// What the in-flight-run preconditions decide for one restart: refuse with
/// a reason, or go once the runs named in `wait_for` have ended (a ghost
/// run named there has already been cancelled).
#[derive(Debug, PartialEq, Eq)]
pub enum InFlightDecision {
    /// Nothing stands in the way; the restart goes on at once.
    Go,
    /// Cancel the named ghost runs (with `CancelReason::UserStop`), then
    /// wait for these runs to end before the restart proceeds.
    CancelAndWaitThenGo(Vec<InFlightRun>),
    /// Refuse and keep running; the string is the user-facing reason.
    Refuse(String),
}

/// The pure part of the in-flight-run preconditions: map the runs seen in
/// flight and `cancel_running` to refuse / cancel-and-wait / go. The
/// caller supplies the runs — one snapshot, so a run that started after it
/// is never waited for.
pub fn decide_in_flight(in_flight: &[InFlightRun], cancel_running: bool) -> InFlightDecision {
    let ghosts: Vec<&InFlightRun> = in_flight.iter().filter(|r| is_ghost_run(r)).collect();
    if !ghosts.is_empty() && !cancel_running {
        return InFlightDecision::Refuse(format!(
            "restart refused: ghost runs in flight: {} — run \
             \"daemoneye restart --cancel-running\" to cancel them first",
            describe(ghosts)
        ));
    }
    if in_flight.is_empty() {
        return InFlightDecision::Go;
    }
    InFlightDecision::CancelAndWaitThenGo(in_flight.to_vec())
}

/// A ghost run is one whose session is a ghost session (`ghost-…`); every
/// other run, a session-less one included, is a chat turn.
fn is_ghost_run(run: &InFlightRun) -> bool {
    run.session
        .as_deref()
        .is_some_and(crate::daemon::is_ghost_session_id)
}

/// The in-flight-run preconditions of a restart, end to end: snapshot
/// `registry`, decide, cancel every ghost run with `CancelReason::UserStop`
/// when the decision says so, then wait up to `bound` for the snapshot's
/// runs to end. `Err` is the user-facing refusal; the daemon keeps running.
/// `handle_restart` calls this with the daemon's registry and [`RUN_WAIT`].
pub async fn check_in_flight(
    registry: &crate::daemon::run::RunRegistry,
    cancel_running: bool,
    bound: Duration,
) -> Result<(), String> {
    match decide_in_flight(&registry.in_flight(), cancel_running) {
        InFlightDecision::Go => Ok(()),
        InFlightDecision::Refuse(reason) => Err(reason),
        InFlightDecision::CancelAndWaitThenGo(waiting) => {
            for run in waiting.iter().filter(|r| is_ghost_run(r)) {
                log::info!(
                    "restart: cancelling ghost run {} ({}) before the handover",
                    run.run_id,
                    describe_session(run)
                );
                registry.cancel_run(&run.run_id, crate::daemon::run::CancelReason::UserStop);
            }
            let still = wait_for_runs(registry, waiting, bound).await;
            if still.is_empty() {
                Ok(())
            } else {
                Err(still_running_message(&still))
            }
        }
    }
}

/// `<run_id> (<session or "no session">)`, comma-joined, in the given order.
fn describe(runs: Vec<&InFlightRun>) -> String {
    runs.iter()
        .map(|r| format!("{} ({})", r.run_id, describe_session(r)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// The run's session, or `no session` when it has none.
fn describe_session(run: &InFlightRun) -> String {
    run.session.as_deref().unwrap_or("no session").to_string()
}

/// The refusal naming the runs still in flight after the wait gave up.
pub fn still_running_message(runs: &[InFlightRun]) -> String {
    format!(
        "restart refused: still running after {} s: {}",
        RUN_WAIT.as_secs(),
        describe(runs.iter().collect())
    )
}

/// Wait until every run in `waiting` has left the registry, polling every
/// [`RUN_POLL`], for up to `bound`. Returns the runs still in flight at the
/// bound — empty when the restart may go on. A run not in `waiting` is
/// ignored, so a run that started after the snapshot never delays or
/// refuses the restart.
///
/// `registry` and `bound` are parameters, so a test drives this without a
/// daemon and with paused time.
pub async fn wait_for_runs(
    registry: &crate::daemon::run::RunRegistry,
    waiting: Vec<InFlightRun>,
    bound: Duration,
) -> Vec<InFlightRun> {
    let waiting_ids: Vec<String> = waiting.iter().map(|r| r.run_id.to_string()).collect();
    let deadline = tokio::time::Instant::now() + bound;
    loop {
        let still: Vec<InFlightRun> = registry
            .in_flight()
            .into_iter()
            .filter(|r| waiting_ids.contains(&r.run_id.to_string()))
            .collect();
        if still.is_empty() {
            return Vec::new();
        }
        if tokio::time::Instant::now() >= deadline {
            return still;
        }
        tokio::time::sleep(RUN_POLL).await;
    }
}

/// The errors of a config check, in report order, as their `Display` form.
/// The daemon calls this with `Config::check_file()`; a parameter keeps the
/// decision pure and unit-testable.
pub fn restart_errors(diagnostics: &[crate::config::diagnostic::Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .map(|d| d.to_string())
        .collect()
}

/// The successor's exe path: `current_exe()` with the `" (deleted)"` suffix
/// an upgraded binary leaves on `/proc/self/exe` stripped, so the successor
/// is the installed binary and the restart picks up an upgrade.
pub fn successor_exe() -> Result<PathBuf, std::io::Error> {
    let exe = std::env::current_exe()?;
    Ok(strip_deleted_suffix(&exe))
}

/// Strip a trailing `" (deleted)"` from an exe path. Pure — unit-tested.
pub fn strip_deleted_suffix(exe: &Path) -> PathBuf {
    let s = exe.to_string_lossy();
    match s.strip_suffix(" (deleted)") {
        Some(stripped) if !stripped.is_empty() => PathBuf::from(stripped),
        _ => exe.to_path_buf(),
    }
}

/// The path of the restart-failure record: `var/run/restart-failed`.
pub fn failure_record_path() -> PathBuf {
    crate::config::var_run_dir().join("restart-failed")
}

/// Write the one-line failure record: `<unix-ts> <reason>`. Called by a
/// successor that could not start, before it exits non-zero.
pub fn record_failure(reason: &str) {
    let path = failure_record_path();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Err(e) = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))) {
        log::warn!(
            "could not create {} for the restart-failure record: {e}",
            path.display()
        );
        return;
    }
    if let Err(e) = std::fs::write(&path, format!("{ts} {reason}\n")) {
        log::warn!(
            "could not write the restart-failure record {}: {e}",
            path.display()
        );
    }
}

/// Remove the failure record. Called by a successor once its socket is bound.
pub fn clear_failure_record() {
    let path = failure_record_path();
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not remove {}: {e}", path.display()),
    }
}

/// The `last restart failed: <reason>` line `daemoneye status` prints, or
/// `None` when there is no record. A record that does not parse is reported
/// with its raw contents.
pub fn failure_record_line() -> Option<String> {
    let text = std::fs::read_to_string(failure_record_path()).ok()?;
    let reason = match text.trim().split_once(' ') {
        Some((ts, rest)) if ts.chars().all(|c| c.is_ascii_digit()) && !ts.is_empty() => {
            rest.to_string()
        }
        _ => text.trim().to_string(),
    };
    Some(format!("last restart failed: {reason}"))
}

/// Spawn the successor: the same binary with `daemon --successor`, detached
/// into its own process group, stdio to null. Never waited; the old daemon
/// is gone by the time the fork-parent exits.
pub fn spawn_successor() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = successor_exe()?;
    let child = std::process::Command::new(exe)
        .args(["daemon", "--successor"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()?;
    log::info!("restart: spawned successor PID {}", child.id());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Diagnostic, KeyPath, Severity};

    fn diag(severity: Severity, message: &str) -> Diagnostic {
        Diagnostic::new(severity, KeyPath::new(), "config.toml", message.to_string())
    }

    #[test]
    fn an_error_refuses_and_names_the_error() {
        let errors = restart_errors(&[
            diag(Severity::Error, "unknown key: models.bogus"),
            diag(Severity::Warning, "stale: ignored"),
        ]);
        assert_eq!(
            decide(&errors),
            RestartDecision::Refuse(
                "restart refused: config.toml has errors — \
             config.toml: error: unknown key: models.bogus"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_warning_only_config_goes() {
        let errors = restart_errors(&[diag(Severity::Warning, "resolves no pricing")]);
        assert_eq!(decide(&errors), RestartDecision::Go);
    }

    #[test]
    fn a_clean_config_goes() {
        assert_eq!(decide(&[]), RestartDecision::Go);
    }

    #[test]
    fn deleted_suffix_is_stripped_when_present() {
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye (deleted)")),
            PathBuf::from("/usr/local/bin/daemoneye")
        );
    }

    #[test]
    fn deleted_suffix_is_left_alone_when_absent() {
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye")),
            PathBuf::from("/usr/local/bin/daemoneye")
        );
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye (moved)")),
            PathBuf::from("/usr/local/bin/daemoneye (moved)")
        );
    }

    // ── In-flight run preconditions (08e2) ────────────────────────────────

    use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
    use crate::daemon::run::{CancelReason, RunId, RunRegistry};

    /// A ghost run in flight, registered the way `register_ghost_run` does:
    /// cancel handle plus an active session starting `ghost-`. Returns the
    /// guards — dropping them deregisters the run.
    fn ghost_in_flight(
        runs: &RunRegistry,
        run_id: &RunId,
    ) -> (
        crate::daemon::run::RunCancelGuard,
        crate::daemon::run::ActiveRunGuard,
    ) {
        let (cancel_guard, _signal) = runs.register_run(run_id);
        let active_guard = runs.register_active(&format!("ghost-{run_id}"), run_id);
        (cancel_guard, active_guard)
    }

    #[test]
    fn a_ghost_run_without_cancel_running_refuses_naming_the_run() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let ghost = fresh_run_id();
        let (_cancel_guard, _active_guard) = ghost_in_flight(&runs, &ghost);

        let in_flight = runs.in_flight();
        assert_eq!(
            decide_in_flight(&in_flight, false),
            InFlightDecision::Refuse(format!(
                "restart refused: ghost runs in flight: {ghost} (ghost-{ghost}) — run \
                 \"daemoneye restart --cancel-running\" to cancel them first"
            )),
            "the refusal must name the run id, its session, and the escape hatch"
        );
        assert!(
            runs.in_flight().len() == 1,
            "the refusal must not have cancelled anything"
        );
    }

    #[test]
    fn a_sessionless_run_is_a_chat_turn_not_a_ghost() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let run_id = fresh_run_id();
        let _guard = runs.register_run(&run_id);

        let in_flight = runs.in_flight();
        assert_eq!(
            decide_in_flight(&in_flight, false),
            InFlightDecision::CancelAndWaitThenGo(vec![InFlightRun {
                run_id: run_id.clone(),
                session: None,
            }]),
            "a run with no session is waited for, never cancelled"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn cancel_running_cancels_ghost_runs_and_waits_for_their_guards() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let ghost = fresh_run_id();
        let (cancel_guard, mut signal) = runs.register_run(&ghost);
        let active_guard = runs.register_active(&format!("ghost-{ghost}"), &ghost);

        // The ghost run ends the way a real one does: it sees the cancel,
        // then drops its guards.
        let run = tokio::spawn(async move {
            let reason = signal.cancelled().await;
            drop(cancel_guard);
            drop(active_guard);
            reason
        });

        let outcome = check_in_flight(&runs, true, Duration::from_secs(5)).await;
        assert_eq!(outcome, Ok(()), "the cancelled ghost run ended, so go");
        assert_eq!(
            run.await.expect("the ghost run task"),
            CancelReason::UserStop,
            "the restart cancels the ghost run with UserStop"
        );
        assert!(runs.in_flight().is_empty());
    }

    #[tokio::test(start_paused = true)]
    async fn check_in_flight_refuses_a_ghost_run_without_cancel_running() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let ghost = fresh_run_id();
        let (_cancel_guard, signal) = runs.register_run(&ghost);
        let _active_guard = runs.register_active(&format!("ghost-{ghost}"), &ghost);

        let reason = check_in_flight(&runs, false, Duration::from_secs(5))
            .await
            .expect_err("a ghost run in flight refuses");
        assert!(
            reason.contains(&ghost.to_string()),
            "names the run: {reason}"
        );
        assert!(
            reason.contains("--cancel-running"),
            "names the flag: {reason}"
        );
        assert_eq!(signal.reason(), None, "a refusal cancels nothing");
    }

    #[tokio::test(start_paused = true)]
    async fn a_chat_turn_whose_guards_drop_lets_the_restart_go() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let run_id = fresh_run_id();
        let (cancel_guard, _signal) = runs.register_run(&run_id);
        let active_guard = runs.register_active("chat-turn-goes-session", &run_id);

        let waiting = match decide_in_flight(&runs.in_flight(), false) {
            InFlightDecision::CancelAndWaitThenGo(w) => w,
            other => panic!("expected CancelAndWaitThenGo, got {other:?}"),
        };
        let waiter = tokio::spawn({
            let runs = runs.clone();
            async move { wait_for_runs(&runs, waiting, Duration::from_secs(5)).await }
        });
        tokio::time::advance(Duration::from_millis(100)).await;
        assert!(
            !waiter.is_finished(),
            "the wait must still be running while the turn holds its guards"
        );
        drop(cancel_guard);
        drop(active_guard);
        tokio::time::advance(Duration::from_millis(100)).await;
        let still = waiter.await.expect("the waiter task joins");
        assert!(still.is_empty(), "a dropped turn must end the wait");
    }

    #[tokio::test(start_paused = true)]
    async fn a_chat_turn_still_running_at_the_bound_refuses_naming_it() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let run_id = fresh_run_id();
        let (_cancel_guard, _signal) = runs.register_run(&run_id);
        let _active_guard = runs.register_active("chat-turn-bound-session", &run_id);

        let waiting = match decide_in_flight(&runs.in_flight(), false) {
            InFlightDecision::CancelAndWaitThenGo(w) => w,
            other => panic!("expected CancelAndWaitThenGo, got {other:?}"),
        };
        let still = wait_for_runs(&runs, waiting, Duration::from_millis(500)).await;
        assert_eq!(
            still,
            vec![InFlightRun {
                run_id: run_id.clone(),
                session: Some("chat-turn-bound-session".to_string()),
            }],
            "the wait must return the run still going at the bound"
        );
        let message = still_running_message(&still);
        assert!(
            message.contains(&run_id.to_string()),
            "the refusal must name the run id: {message}"
        );
        assert!(
            message.contains("still running after 30 s"),
            "the refusal must name the bound: {message}"
        );
        assert!(
            message.contains("chat-turn-bound-session"),
            "the refusal must name the session: {message}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_run_that_started_after_the_snapshot_is_not_waited_for() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let waiting_run = fresh_run_id();
        let (_cancel_guard, _signal) = runs.register_run(&waiting_run);
        let _active_guard = runs.register_active("snapshot-session", &waiting_run);

        let waiting = match decide_in_flight(&runs.in_flight(), false) {
            InFlightDecision::CancelAndWaitThenGo(w) => w,
            other => panic!("expected CancelAndWaitThenGo, got {other:?}"),
        };
        // The snapshot's run ends; a different run starts after it.
        drop(_cancel_guard);
        drop(_active_guard);
        let late = fresh_run_id();
        let (_late_cancel, _late_signal) = runs.register_run(&late);

        let still = wait_for_runs(&runs, waiting, Duration::from_millis(500)).await;
        assert!(
            still.is_empty(),
            "a run that started after the snapshot must not delay or refuse the restart"
        );
    }

    #[test]
    fn nothing_in_flight_goes_with_no_wait() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        assert_eq!(
            decide_in_flight(&runs.in_flight(), false),
            InFlightDecision::Go,
            "an empty registry must go at once"
        );
        assert_eq!(
            decide_in_flight(&runs.in_flight(), true),
            InFlightDecision::Go,
            "cancel_running with nothing in flight must also go at once"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn the_wait_polls_until_the_bound_and_then_returns_the_runs() {
        let _home = HomeGuard::new();
        let runs = RunRegistry::default();
        let run_id = fresh_run_id();
        let (_cancel_guard, _signal) = runs.register_run(&run_id);
        let waiting = vec![InFlightRun {
            run_id: run_id.clone(),
            session: None,
        }];
        let started = tokio::time::Instant::now();
        let still = wait_for_runs(&runs, waiting, Duration::from_secs(30)).await;
        assert_eq!(still.len(), 1, "the run never ended, so it is still there");
        assert_eq!(
            tokio::time::Instant::now().duration_since(started),
            Duration::from_secs(30),
            "with paused time, the bound must be reached exactly"
        );
    }
}
