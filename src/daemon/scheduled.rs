use crate::config::Config;
use crate::daemon::executor::ghost_remote::ShellRunOutcome;
use crate::daemon::ghost::spawn;
use crate::daemon::run::{Briefing, RunId, RunKind, RunLogGuard, RunState};
use crate::daemon::utils::*;
use crate::scheduler::{ActionOn, JobSandbox, JobStatus, ScheduleStore, ScheduledJob};
use crate::scripts;
use crate::shell::{Owner, ShellRegistry};
use std::sync::Arc;
use std::time::Duration;

/// The terminal [`RunState`] a scheduled job's run records, from the record
/// the store holds after the job ran. Pure: takes the record and the job
/// name, not the store, so its tests need no filesystem.
///
/// Note that a successful **`Every`** job does *not* read back as `Succeeded`:
/// the store's `mark_done` advances it and it returns to `Pending`. `Pending`
/// therefore maps to [`RunState::Complete`], not to "never finished". The same
/// is now true of a *failed* recurring run — `mark_done` reschedules it — so
/// the failure reaches this mapping through the job's `last_error`: a
/// `Pending` status with an error ends the run `HardFail` with that error as
/// the blocker, exactly as a `Failed` status would.
fn scheduled_terminal_state(
    record: Option<&(JobStatus, Option<String>)>,
    job_name: &str,
) -> RunState {
    let hard_fail = |blocker: String| {
        RunState::HardFail(Briefing::new(
            format!("scheduled job {job_name}"),
            None,
            Vec::new(),
            Vec::new(),
            Some(blocker),
            None,
        ))
    };
    let Some((status, last_error)) = record else {
        return hard_fail("the job left the store before it finished".to_string());
    };
    match status {
        // A successful recurring (`Every`/`Cron`) job lands here too, because
        // it reschedules itself back to Pending as soon as it is marked done.
        // A failed recurring run lands here *with* a `last_error`, and is
        // reported through it below rather than as a success.
        JobStatus::Pending | JobStatus::Succeeded => match last_error {
            Some(error) => hard_fail(error.clone()),
            None => RunState::Complete,
        },
        JobStatus::Failed(msg) => hard_fail(msg.clone()),
        JobStatus::Running => hard_fail("the job never recorded an outcome".to_string()),
        JobStatus::Cancelled => RunState::Cancelled {
            stage: "job_cancelled".into(),
            turns: 0,
        },
    }
}

/// The terminal [`RunState`] a scheduled job's run records: a watchdog
/// refusal (`Some`) ends the run `BudgetExceeded` with the message as the
/// blocker and the `Usd` dimension; without one (`None`) the job's record
/// alone decides. Pure — the shape [`run_scheduled_job`] applies, so its
/// test runs the same mapping the caller does.
fn scheduled_run_state(
    refusal: Option<String>,
    record: Option<&(JobStatus, Option<String>)>,
    job_name: &str,
) -> RunState {
    match refusal {
        Some(message) => RunState::BudgetExceeded(Briefing::new(
            format!("scheduled job {job_name}"),
            None,
            Vec::new(),
            Vec::new(),
            Some(message),
            Some(crate::daemon::run::BudgetDimension::Usd),
        )),
        None => scheduled_terminal_state(record, job_name),
    }
}

/// Why a `Command` job refuses to fire. One string, so the `log_event` field
/// and the failure notification name the same migration sentence.
const COMMAND_REFUSAL_REASON: &str =
    "ActionOn::Command is no longer supported; migrate the job to ActionOn::Script";

/// The failure reason a job records when its script cannot be resolved.
fn resolve_failure(job_name: &str, reason: &str) -> String {
    format!("Scheduled job '{job_name}' failed: {reason}")
}

/// Split a message into its first line and the rest: the notice's title and
/// body. The remaining lines keep their newlines.
fn split_first_line(text: &str) -> (String, String) {
    match text.split_once('\n') {
        Some((first, rest)) => (first.to_string(), rest.to_string()),
        None => (text.to_string(), String::new()),
    }
}

/// The `Scheduler` notice the `ActionOn::Alert` arm publishes: `Warning`,
/// kind `alert`, title the message's first line, body the rest.
fn alert_job_notice(job: &ScheduledJob, msg: &str) -> crate::bus::Notice {
    let (title, body) = split_first_line(msg);
    crate::bus::Notice::new(
        crate::bus::Severity::Warning,
        crate::bus::Source::Scheduler,
        &job.name,
        title,
    )
    .source_id(&job.id)
    .body(body)
    .label("kind", "alert")
}

/// The `Scheduler` notice a script run publishes: `Info` on exit 0, `Error`
/// otherwise, kind `script`, title the `` `<script>` … (exit N) `` line,
/// body the `<output>` block.
fn script_job_notice(
    job: &ScheduledJob,
    script_name: &str,
    msg: &str,
    exit_code: i32,
) -> crate::bus::Notice {
    let severity = if exit_code == 0 {
        crate::bus::Severity::Info
    } else {
        crate::bus::Severity::Error
    };
    let (title, body) = split_first_line(msg);
    crate::bus::Notice::new(severity, crate::bus::Source::Scheduler, &job.name, title)
        .source_id(&job.id)
        .body(body)
        .label("kind", "script")
        .label("exit_code", exit_code.to_string())
        .label("script", script_name)
}

/// The `Scheduler` notice `fail_job` / `fail_job_terminal` publish: `Error`,
/// kind `failure`, an `action` label naming the job's action, title the
/// reason's first line, body the rest.
fn failure_notice(job: &ScheduledJob, reason: &str) -> crate::bus::Notice {
    let action = match &job.action {
        ActionOn::Script(_) => "script",
        ActionOn::Alert => "alert",
        ActionOn::Ghost { .. } => "ghost",
        ActionOn::Command(_) => "command",
    };
    let (title, body) = split_first_line(reason);
    crate::bus::Notice::new(
        crate::bus::Severity::Error,
        crate::bus::Source::Scheduler,
        &job.name,
        title,
    )
    .source_id(&job.id)
    .body(body)
    .label("kind", "failure")
    .label("action", action)
}

/// The `Watchdog` notice a runbook watchdog's response publishes: `Warning`,
/// kind `watchdog`, title `"[Watchdog] <name>: "` + the response's first
/// line, body the rest.
fn watchdog_notice(job: &ScheduledJob, response: &str) -> crate::bus::Notice {
    let (title, body) = split_first_line(response.trim());
    crate::bus::Notice::new(
        crate::bus::Severity::Warning,
        crate::bus::Source::Watchdog,
        &job.name,
        format!("[Watchdog] {}: {}", job.name, title),
    )
    .source_id(&job.id)
    .body(body)
    .label("kind", "watchdog")
}

/// Publish the job's result notice on the bus. The one notify tail a
/// scheduled job has, so the success, failure and refusal paths cannot
/// diverge on it. The bus fans the notice out to the sinks — the chat
/// notice, the command sink — each behind its own routes; delivering
/// to nobody is the normal no-chat case.
async fn notify_job_result(bus: &crate::bus::Bus, notice: crate::bus::Notice) {
    bus.publish(notice);
}

/// Mark the job failed, publish its failure notice, and return. The one
/// failure tail, shared by every path that cannot run the script.
async fn fail_job(
    job: &ScheduledJob,
    store: &Arc<ScheduleStore>,
    bus: &crate::bus::Bus,
    reason: String,
) {
    store.mark_done(&job.id, false, Some(reason.clone()));
    notify_job_result(bus, failure_notice(job, &reason)).await;
}

/// Mark the job failed terminally — it can never run, so it must not be
/// re-fired at every slot — then publish its failure notice and return.
async fn fail_job_terminal(
    job: &ScheduledJob,
    store: &Arc<ScheduleStore>,
    bus: &crate::bus::Bus,
    reason: String,
) {
    store.mark_failed_terminal(&job.id, reason.clone());
    notify_job_result(bus, failure_notice(job, &reason)).await;
}

/// Jobs due this tick.
pub(crate) fn due_jobs_for_tick(store: &ScheduleStore) -> Vec<ScheduledJob> {
    store.take_due()
}

/// The `scheduled_job_finished` record one scheduled job's run emits, or
/// `None` when the job emits nothing: a `Ghost` job injects its own
/// lifecycle events, and a deprecated `Command` job is refused and never
/// runs. Pure: takes the job's name, action and terminal run state, so its
/// test needs no filesystem.
fn scheduled_finished_record(
    job_name: &str,
    action: &ActionOn,
    state: &RunState,
    not_started: bool,
) -> Option<serde_json::Value> {
    let action = match action {
        ActionOn::Script(_) => "script",
        ActionOn::Alert => "alert",
        ActionOn::Ghost { .. } | ActionOn::Command(_) => return None,
    };
    let outcome = if not_started {
        "not_started"
    } else if matches!(state, RunState::Complete) {
        "succeeded"
    } else {
        "failed"
    };
    Some(serde_json::json!({
        "job_name": job_name,
        "action": action,
        "outcome": outcome,
    }))
}

/// Run a single scheduled job.
///
/// - `ActionOn::Ghost`: spawns a full Ghost Shell session using the named runbook.
/// - `ActionOn::Alert`: emits a `SystemMsg` notification only.
/// - `ActionOn::Script`: runs the resolved script in a shell owned by
///   [`Owner::Scheduler`] on the daemon host — a PTY shell, no tmux — and
///   optionally runs watchdog analysis against a runbook.
/// - `ActionOn::Command` (removed): loads from old `schedules.json` files but
///   refuses to fire, with a logged reason and a failure notification.
pub async fn run_scheduled_job(
    job: ScheduledJob,
    state: &Arc<crate::daemon::DaemonState>,
) -> Result<(), String> {
    let job_id = job.id.clone();
    let job_name = job.name.clone();
    let action = job.action.clone();
    let mut run_log = RunLogGuard::start(
        RunId::new(),
        RunKind::Scheduled {
            job: job_name.clone(),
        },
    );
    // The config goes through the handle at each tick, so a reload follows
    // the next due job.
    let config = (*state.config.current()).clone();
    let (refusal, not_started) = run_scheduled_job_inner(job, state, config).await;
    let record = state
        .schedules
        .list()
        .into_iter()
        .find(|j| j.id == job_id)
        .map(|j| (j.status, j.last_error));
    // A refused watchdog analysis ends the scheduled run `BudgetExceeded` in
    // place of the state the job status alone would give — the job itself
    // still ran and is still marked done as now.
    let run_state = scheduled_run_state(refusal, record.as_ref(), &job_name);
    if not_started {
        // A job whose shell never started is not a failed script: the run
        // record carries its own class instead of the state's `other`.
        run_log.set_failure_class(crate::daemon::run::FailureClass::NotStarted);
    }
    if let Some(finished) = scheduled_finished_record(&job_name, &action, &run_state, not_started) {
        log_event("scheduled_job_finished", finished);
    }
    run_log.finish(run_state);
    Ok(())
}

async fn run_scheduled_job_inner(
    job: ScheduledJob,
    state: &Arc<crate::daemon::DaemonState>,
    config: Config,
) -> (Option<String>, bool) {
    crate::daemon::stats::inc_schedules_executed();

    // Ghost-mode: hand off entirely to the ghost shell infrastructure.
    if let ActionOn::Ghost { runbook: rb_name } = &job.action {
        run_scheduled_ghost_job(&job, rb_name, state, &config).await;
        return (None, false);
    }

    if matches!(job.action, ActionOn::Script(_)) {
        crate::daemon::stats::inc_scripts_executed();
    }

    match &job.action {
        ActionOn::Alert => {
            // Pure alert: no command to run.
            state.schedules.mark_done(&job.id, true, None);
            let msg = format!("Watchdog alert: {}", job.name);
            notify_job_result(&state.bus, alert_job_notice(&job, &msg)).await;
            (None, false)
        }
        ActionOn::Command(_) => {
            // Removed: the job still loads from old schedules.json files but
            // never fires. The reason is logged and notified so the operator
            // sees why the job now fails.
            log::warn!(
                "Scheduled job '{}' refused to fire: {}",
                job.name,
                COMMAND_REFUSAL_REASON
            );
            log_event(
                "scheduled_job_refused",
                serde_json::json!({
                    "job_id": job.id,
                    "job_name": job.name,
                    "reason": COMMAND_REFUSAL_REASON,
                }),
            );
            fail_job_terminal(
                &job,
                &state.schedules,
                &state.bus,
                format!("refused: {}", COMMAND_REFUSAL_REASON),
            )
            .await;
            (None, false)
        }
        ActionOn::Script(s) => {
            let host_path = match scripts::resolve_script(s) {
                Ok(path) => path,
                Err(e) => {
                    let msg = resolve_failure(&job.name, &format!("{e:#}"));
                    log::error!("{}", msg);
                    fail_job(&job, &state.schedules, &state.bus, msg).await;
                    return (None, false);
                }
            };
            run_script_job(
                &job,
                &host_path.to_string_lossy(),
                &state.schedules,
                &config,
                &state.bus,
                &state.shells,
                &state.sandboxes,
                &state.spend,
            )
            .await
        }
        ActionOn::Ghost { .. } => (None, false),
    }
}

/// Run a scheduled `ActionOn::Ghost` job synchronously under the schedule
/// runner's `RunLogGuard`, publishing `Ghost` lifecycle notices and marking
/// the schedule entry done.
async fn run_scheduled_ghost_job(
    job: &ScheduledJob,
    rb_name: &str,
    state: &Arc<crate::daemon::DaemonState>,
    config: &Config,
) {
    let store = &state.schedules;
    let sessions = &state.sessions;
    let bus = &state.bus;
    let notices = spawn::ScheduledNotices {
        bus,
        job_name: &job.name,
    };
    let Some(slot) = spawn::reserve(config, &notices) else {
        store.mark_done(
            &job.id,
            false,
            Some("ghost concurrency limit reached".to_string()),
        );
        return;
    };

    let alert_msg = format!(
        "Scheduled job '{}' fired ({})",
        job.name,
        job.kind.describe()
    );
    let rb = match crate::runbook::load_runbook(rb_name) {
        Ok(rb) => rb,
        Err(e) => {
            let msg = format!(
                "Scheduled ghost job '{}': failed to load runbook '{}': {}",
                job.name, rb_name, e
            );
            log::error!("{}", msg);
            store.mark_done(&job.id, false, Some(msg));
            return;
        }
    };

    let merged_config = crate::agents::merge_runbook_ghost_config(&rb);
    let started = spawn::start(
        sessions.clone(),
        spawn::StartArgs {
            runbook: &rb,
            ghost_config: &merged_config,
            message: &alert_msg,
            trigger: crate::daemon::GhostTrigger::Scheduled,
            ghost_commands_default: config.approvals.ghost_commands,
        },
        slot,
        &notices,
    )
    .await;
    match spawn::run_turn(&started.session_id, state, config, &notices).await {
        Ok(()) => {
            store.mark_done(&job.id, true, None);
        }
        Err(e) => {
            store.mark_done(&job.id, false, Some(format!("ghost error: {}", e)));
        }
    }
}

/// Run an `ActionOn::Script` job: resolve, then run the script in a
/// scheduler-owned PTY shell on the daemon host — inside a sandbox when
/// `[sandbox] enabled` — and record the job's result from the real exit code
/// the PTY gives back.
#[allow(clippy::too_many_arguments)]
async fn run_script_job(
    job: &ScheduledJob,
    host_path: &str,
    store: &Arc<ScheduleStore>,
    config: &Config,
    bus: &crate::bus::Bus,
    shells: &crate::shell::ShellRegistry,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    spend: &crate::daemon::spend::SpendLedger,
) -> (Option<String>, bool) {
    let owner = Owner::Scheduler(job.id.clone());
    let reg = shells;
    let script_name = std::path::Path::new(host_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(host_path)
        .to_string();

    let cmd_id = crate::daemon::stats::start_command(host_path, "scheduled");
    let placement = script_job_placement(&job.sandbox, config);
    let outcome = match &placement {
        ScriptPlacement::Host => run_script_on_host(reg, owner.clone(), host_path).await,
        ScriptPlacement::Sandbox(profile) => {
            let run = sandboxes.sbx_runner();
            let profile = profile.as_deref();
            run_script_in_sandbox(
                sandboxes,
                reg,
                job,
                host_path,
                &script_name,
                config,
                profile,
                run,
            )
            .await
        }
    };
    script_job_bookkeeping(
        job,
        &script_name,
        store,
        bus,
        reg,
        config,
        spend,
        cmd_id,
        outcome,
        sandboxes,
        placement,
    )
    .await
}

/// Where one script job runs: the host, or the sandbox under a profile name
/// (`None` = the daemon-wide default). Decided once, from the job's
/// `sandbox` field, and handed to both the runner and the teardown so the
/// two cannot disagree.
///
/// With the sandbox disabled every job runs on the host, whatever its
/// field says.
pub(crate) fn script_job_placement(sandbox: &JobSandbox, config: &Config) -> ScriptPlacement {
    if !config.sandbox.enabled {
        return ScriptPlacement::Host;
    }
    match sandbox {
        JobSandbox::Host => ScriptPlacement::Host,
        JobSandbox::Inherit => ScriptPlacement::Sandbox(config.sandbox.script_profile.clone()),
        JobSandbox::Profile(name) => ScriptPlacement::Sandbox(Some(name.clone())),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ScriptPlacement {
    Host,
    /// `None` = the daemon-wide default profile.
    Sandbox(Option<String>),
}

/// The post-run tail of a script job — the shell/sandbox teardown, the store
/// mark, the notice, the command accounting and the watchdog — applied to
/// the outcome the runner handed back. Split from [`run_script_job`] so a
/// test can drive the bookkeeping with a canned outcome.
#[allow(clippy::too_many_arguments)]
async fn script_job_bookkeeping(
    job: &ScheduledJob,
    script_name: &str,
    store: &Arc<ScheduleStore>,
    bus: &crate::bus::Bus,
    reg: &crate::shell::ShellRegistry,
    config: &Config,
    spend: &crate::daemon::spend::SpendLedger,
    cmd_id: usize,
    outcome: ShellRunOutcome,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    placement: ScriptPlacement,
) -> (Option<String>, bool) {
    let output = outcome.text;
    let exit_code = outcome.exit_code;
    if outcome.not_started {
        // The shell never started: nothing ran, so this is not a failed
        // script. The job is rescheduled with the cause recorded and the
        // in-flight command is discarded without counting.
        crate::daemon::stats::discard_command(cmd_id);
        teardown_job_run(job, reg, sandboxes, placement).await;
        let cause = first_line(&output);
        store.mark_done(&job.id, false, Some(format!("not started: {cause}")));
        notify_job_result(bus, not_started_notice(job, script_name, &output)).await;
        return (None, true);
    }
    crate::daemon::stats::finish_command(cmd_id, exit_code);

    teardown_job_run(job, reg, sandboxes, placement).await;

    let normalized = normalize_output(&output);
    let success = exit_code == 0;
    let watchdog_refusal = run_watchdog(job, &normalized, config, bus, spend).await;
    store.mark_done(
        &job.id,
        success,
        if success {
            None
        } else {
            Some(format!("exit code {}", exit_code))
        },
    );
    let status_word = if success { "succeeded" } else { "failed" };
    let msg = format!(
        "`{}` {} (exit {})\n<output>\n{}\n</output>",
        script_name, status_word, exit_code, normalized
    );
    notify_job_result(bus, script_job_notice(job, script_name, &msg, exit_code)).await;
    (watchdog_refusal.err(), false)
}

/// The job's shells and sandbox die with the run, as a ghost's do — a run
/// whose shell never started included: a busy or capped scheduler shell
/// left open would refuse every later run, and a sandbox created before a
/// refusal would leak (billed, when the script profile is cloud). The
/// sandbox is torn down only for a run that went to one (`placement`), so
/// a `host` job with the sandbox enabled has nothing to tear down.
async fn teardown_job_run(
    job: &ScheduledJob,
    reg: &crate::shell::ShellRegistry,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    placement: ScriptPlacement,
) {
    let closed = crate::daemon::executor::knowledge::close_owner_shells(
        reg,
        &Owner::Scheduler(job.id.clone()),
        Duration::from_secs(5),
    )
    .await;
    if !closed.is_empty() {
        log_event(
            "scheduled_shells_closed",
            serde_json::json!({
                "job_id": job.id,
                "shells": closed.iter().map(|(id, _)| id).collect::<Vec<_>>(),
            }),
        );
    }
    if let ScriptPlacement::Sandbox(_) = placement {
        let name = crate::daemon::executor::ghost_sandbox::run_sandbox_name(sandboxes, &job.id);
        let run = sandboxes.sbx_runner();
        // Before the teardown: the egress log is the sandbox's own until then.
        crate::daemon::executor::ghost_sandbox::record_egress(sandboxes, &run, &name).await;
        let outcome =
            crate::daemon::executor::ghost_sandbox::forget_and_teardown(sandboxes, &run, &name)
                .await;
        log_event(
            "scheduled_sandbox_teardown",
            serde_json::json!({
                "job_id": job.id,
                "outcome": format!("{outcome:?}"),
            }),
        );
    }
}

/// The first line of a multi-line error text, for a `last_error`.
fn first_line(text: &str) -> &str {
    text.lines().next().unwrap_or(text)
}

/// The `Scheduler` notice a not-started script run publishes: `Warning`,
/// kind `not_started`, title `` `<script>` did not start ``, body the whole
/// error text with its chain.
fn not_started_notice(
    job: &ScheduledJob,
    script_name: &str,
    error_text: &str,
) -> crate::bus::Notice {
    crate::bus::Notice::new(
        crate::bus::Severity::Warning,
        crate::bus::Source::Scheduler,
        &job.name,
        format!("`{script_name}` did not start"),
    )
    .source_id(&job.id)
    .body(error_text.to_string())
    .label("kind", "not_started")
    .label("script", script_name)
}

/// The PTY run: the resolved script in the job's own shell on the daemon
/// host, with the ghost helper's shape — reuse the owner's shell, real exit
/// code back. [`run_script_on_host_with`] is the seam the tests drive;
/// [`run_script_on_host`] is the production call.
///
/// The host path is [`run_ghost_remote`] with `HostId::Local`: a **host**
/// shell's `sandbox` stays `None`, so the marker protocol uses the login
/// shell's exit-variable syntax rather than a sandbox's pinned `sh`. An
/// empty sandbox name through [`run_ghost_in_sandbox`] would register the
/// shell as `sandbox: Some("")` and get the wrong marker shell — bug-02-1.
async fn run_script_on_host_with<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    cmd: &str,
    spawn: F,
) -> ShellRunOutcome
where
    F: FnOnce(crate::shell::ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    crate::daemon::executor::ghost_remote::run_ghost_remote(
        reg,
        owner,
        crate::host::HostId::Local,
        cmd,
        "scheduled",
        spawn,
    )
    .await
}

/// The production PTY run: a detached `daemoneye shell-host` (the same spawn
/// `run_background`'s local-ghost PTY branch passes) in the job's own shell.
/// `spawn_detached_host` resolves `current_exe()`, so it cannot run under a
/// test — the seam is what makes the host path testable at all.
async fn run_script_on_host(reg: &ShellRegistry, owner: Owner, cmd: &str) -> ShellRunOutcome {
    run_script_on_host_with(reg, owner, cmd, |shell_id| {
        let (rows, cols) = crate::shell::spawn_size();
        crate::shell::spawn_detached_host(shell_id, &[], rows, cols)
    })
    .await
}

/// A sandbox refusal (no sandbox, or the script not staged) as the outcome:
/// nothing ran, so `not_started`, the reason its whole text. One builder.
fn sandbox_refusal_outcome(reason: String) -> ShellRunOutcome {
    ShellRunOutcome {
        text: reason,
        exit_code: 1,
        not_started: true,
    }
}

/// The sandboxed run: the ghost sandbox lifecycle, keyed by the job id, with
/// the resolved script staged in and the reason carried on failure. `run` is
/// the `sbx` runner every sbx call goes through (the test seam). `profile`
/// names the `[sandbox.profile.*]` the sandbox is created from; `None`
/// means the daemon-wide default (the fail-closed `profile_for` fallback
/// applies to an unknown name, as to an unset one).
#[allow(clippy::too_many_arguments)]
async fn run_script_in_sandbox(
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    reg: &ShellRegistry,
    job: &ScheduledJob,
    host_path: &str,
    script_name: &str,
    config: &Config,
    profile: Option<&str>,
    run: crate::shell::SbxRunner,
) -> ShellRunOutcome {
    let ensured = crate::daemon::executor::ghost_sandbox::ensure_sandbox(
        sandboxes,
        &run,
        &config.sandbox,
        crate::daemon::executor::sbx::SandboxKind::Ghost,
        &job.id,
        profile,
        None,
    )
    .await;
    let sandbox = match ensured {
        Ok(name) => name,
        Err(reason) => return sandbox_refusal_outcome(reason),
    };
    if let Err(reason) =
        crate::daemon::executor::ghost_sandbox::stage_script(&run, &sandbox, script_name, host_path)
            .await
    {
        return sandbox_refusal_outcome(reason);
    }
    let cmd_to_run = crate::daemon::executor::sbx::staged_script_command(script_name, "");
    crate::daemon::executor::ghost_sandbox::run_ghost_in_sandbox(
        reg,
        Owner::Scheduler(job.id.clone()),
        &sandbox,
        &cmd_to_run,
        "scheduled",
        |shell_id| {
            let (rows, cols) = crate::shell::spawn_size();
            let s = sandbox.clone();
            let exec = crate::shell::sbx::ExecOpts::for_profile_name(&config.sandbox, profile);
            async move { crate::shell::spawn_sbx_host(shell_id, &s, None, &exec, rows, cols).await }
        },
    )
    .await
}
/// The job's runbook watchdog analysis, on the PTY output instead of a
/// captured pane. Unchanged from the window path except for its input.
///
/// The daily-cap gate runs before the model call: over
/// `[budget] max_cost_per_day` the analysis is skipped and logged, the job
/// itself still runs and is still marked done, and the caller ends the
/// scheduled run `BudgetExceeded` in place of the state
/// [`scheduled_terminal_state`] would give.
async fn run_watchdog(
    job: &ScheduledJob,
    output: &str,
    config: &Config,
    bus: &crate::bus::Bus,
    spend: &crate::daemon::spend::SpendLedger,
) -> Result<(), String> {
    let Some(rb_name) = job.runbook.as_ref() else {
        return Ok(());
    };
    let Ok(rb) = crate::runbook::load_runbook(rb_name) else {
        return Ok(());
    };
    if let Err(message) = spend.cost_gate(config, crate::daemon::spend::SpendPath::Scheduled) {
        log::warn!(
            "Scheduled job '{}': watchdog analysis skipped — daily cost cap: {message}",
            job.name
        );
        return Err(message);
    }
    let wd = crate::daemon::webhook::run_watchdog_query(
        config,
        &rb,
        format!("Command output:\n```\n{output}\n```"),
        spend,
    )
    .await;
    log::info!(
        "Scheduler watchdog for '{}': should_act={} reason='{}'",
        job.name,
        wd.should_act,
        wd.trigger_reason
    );
    if wd.should_act {
        notify_job_result(bus, watchdog_notice(job, &wd.response)).await;
    }
    Ok(())
}

#[cfg(test)]
#[path = "scheduled_tests.rs"]
mod tests;
