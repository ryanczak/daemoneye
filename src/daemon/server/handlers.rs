use crate::agents::merge_runbook_ghost_config;
use crate::config::Config;
use crate::config::default_socket_path;
use crate::daemon::ghost::spawn;
use crate::daemon::run::RunId;
use crate::daemon::run::resume_plan;
use crate::daemon::session::*;
use crate::daemon::utils::*;
use crate::ipc::{DaemonStatusReport, Response};
use crate::runbook::load_runbook;
use anyhow::Result;
use libc;
// ── Quick-return request handlers ─────────────────────────────────────────────

pub(super) async fn handle_ping<W>(tx: &mut W) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    send_response_split(tx, Response::Ok).await?;
    Ok(())
}

/// Answer `Request::AlertList` with the state's active-alert snapshot (M37
/// phase 01). Worst severity first, TTL-pruned — the same ordering the
/// presence pushes carry.
pub async fn handle_alert_list<W>(tx: &mut W, state: &crate::daemon::DaemonState) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    send_response_split(
        tx,
        Response::AlertState {
            alerts: state.alerts.snapshot(),
        },
    )
    .await?;
    Ok(())
}

pub(super) async fn handle_shutdown<W>(tx: &mut W) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    send_response_split(tx, Response::Ok).await?;
    // SAFETY: Graceful self-signal to trigger the tokio signal handler. No safe
    // wrapper exists in the Rust stdlib for sending a signal to self.
    unsafe {
        libc::kill(libc::getpid(), libc::SIGTERM);
    }
    Ok(())
}

/// `Request::Restart` — the fail-closed handover (M46 08e1, in-flight
/// preconditions 08e2).
///
/// The config file on disk is checked first: any `Error` diagnostic refuses
/// with the reason and the daemon keeps running. Then the in-flight run
/// preconditions run against `state.runs`: a ghost run refuses unless
/// `cancel_running` was set, in which case each ghost run is cancelled
/// (`CancelReason::UserStop`) and waited for; every other run — a chat
/// turn, with or without a session — is waited for up to
/// `RUN_WAIT`, and a run still going at the bound refuses by name.
/// Otherwise the reply goes out naming this daemon's PID, the successor is
/// spawned detached, and the old daemon shuts itself down through the
/// normal SIGTERM path. A failed spawn refuses without shutting down.
pub(super) async fn handle_restart<W>(
    tx: &mut W,
    state: &crate::daemon::DaemonState,
    cancel_running: bool,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    if let Err(reason) = crate::daemon::restart::preflight(
        &state.runs,
        cancel_running,
        crate::daemon::restart::RUN_WAIT,
    )
    .await
    {
        log::info!("{reason}");
        send_response_split(tx, Response::Error(reason)).await?;
        return Ok(());
    }

    let pid = std::process::id();
    if let Err(e) = crate::daemon::restart::spawn_successor() {
        let reason = format!("restart refused: could not start the successor: {e}");
        log::error!("{reason}");
        send_response_split(tx, Response::Error(reason)).await?;
        return Ok(());
    }
    log::info!("restart: handing over from PID {pid} to the successor");
    // The successor is running and waits for this daemon's lock, so the
    // shutdown below must happen even when the client has hung up: a failed
    // reply is logged and returned after the signal.
    let replied = send_response_split(tx, Response::Restarting { pid }).await;
    if let Err(e) = &replied {
        log::warn!("restart: the Restarting reply did not reach the client: {e:#}");
    }
    crate::daemon::restart::signal_handover(
        pid,
        crate::config::pending_restart_keys(),
        state.presence.session_ids(),
    );
    replied?;
    Ok(())
}

/// `Request::ConfigRunning`: the running config's values for the keys
/// waiting for a restart, so a CLI reading config.toml can say what is in
/// force. Read off the runtime: `pending_restart_keys` loads the file.
pub(super) async fn handle_config_running<W>(tx: &mut W) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let values = tokio::task::spawn_blocking(|| {
        let text = std::fs::read_to_string(crate::config::config_path()).unwrap_or_default();
        let pending = crate::config::pending_restart_keys();
        crate::config::show::running_values(&crate::config::current(), &text, &pending)
            .into_iter()
            .map(|(path, value)| crate::ipc::RunningValue { path, value })
            .collect::<Vec<_>>()
    })
    .await
    .unwrap_or_default();
    send_response_split(tx, Response::ConfigRunning { values }).await?;
    Ok(())
}

pub(super) async fn handle_refresh<W>(tx: &mut W) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    match tokio::task::spawn_blocking(crate::sys_context::refresh_sys_context).await {
        Ok(_) => send_response_split(tx, Response::Ok).await?,
        Err(e) => {
            send_response_split(tx, Response::Error(format!("refresh failed: {e}"))).await?;
        }
    }
    Ok(())
}

// ── Model management handlers ────────────────────────────────────────────────

pub(super) async fn handle_set_model<W>(
    tx: &mut W,
    sessions: &SessionStore,
    config: &Config,
    session_id: String,
    model_name: String,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let available = config.available_models();
    if available.contains(&model_name.as_str()) {
        with_sessions(sessions, |store| {
            if let Some(entry) = store.get_mut(&session_id) {
                entry.active_model = Some(model_name.clone());
            }
        });
        send_response_split(tx, Response::ModelChanged { model: model_name }).await?;
    } else {
        let list = available.join(", ");
        send_response_split(
            tx,
            Response::Error(format!(
                "Unknown model '{model_name}'. Configured models: {list}"
            )),
        )
        .await?;
    }
    Ok(())
}

pub(super) async fn handle_list_models<W>(
    tx: &mut W,
    sessions: &SessionStore,
    config: &Config,
    session_id: String,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let models: Vec<(String, String)> = config
        .available_models()
        .into_iter()
        .map(|key| {
            let model_id = config.resolve_model(Some(key)).model.clone();
            (key.to_string(), model_id)
        })
        .collect();
    let active = with_sessions(sessions, |store| {
        if let Some(entry) = store.get(&session_id)
            && let Some(ref m) = entry.active_model
        {
            m.clone()
        } else {
            "default".to_string()
        }
    });
    send_response_split(tx, Response::ModelList { models, active }).await?;
    Ok(())
}

// ── Status / limits handlers ─────────────────────────────────────────────────

/// Sandbox health and the sandboxes this daemon owns. Collected off the
/// async runtime because it runs `sbx`.
pub(super) async fn handle_container_status<W>(tx: &mut W, config: &Config) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    // 08a: the SANDBOX section always reflects the sbx runtime — there is no
    // other runtime for an enabled sandbox to use.
    let program = crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string());
    let run = crate::shell::real_runner(program);
    let report =
        crate::daemon::executor::sbx_lifecycle::collect_sbx_status(&run, &config.sandbox).await;
    send_response_split(tx, Response::ContainerStatus { report }).await?;
    Ok(())
}

fn build_limits_summary(config: &Config) -> crate::ipc::LimitsSummary {
    let mut overrides: Vec<(String, u32)> = config
        .limits
        .per_tool
        .iter()
        .map(|(k, v)| (k.clone(), *v))
        .collect();
    overrides.sort_by(|a, b| a.0.cmp(&b.0));
    crate::ipc::LimitsSummary {
        per_tool_batch: config.limits.per_tool_batch,
        total_tool_calls_per_turn: config.limits.total_tool_calls_per_turn,
        tool_result_chars: config.limits.tool_result_chars,
        max_turns: config.limits.max_turns,
        max_tool_calls_per_session: config.limits.max_tool_calls_per_session,
        per_tool_overrides: overrides,
    }
}

struct SessionStatusSummary {
    active_sessions: usize,
    active_prompt_tokens: u32,
    total_turns: usize,
    active_model: Option<String>,
    session_costs: Vec<(String, f64)>,
    active_agents: Vec<(String, String)>,
}

/// `running` names the sessions with a run in flight: a ghost session stays
/// in the store after its run ends, and only a running one is an active
/// agent.
fn collect_session_status_summary(
    sessions: &SessionStore,
    running: &[String],
) -> SessionStatusSummary {
    with_sessions(sessions, |store| {
        let active_sessions = store.len();
        let active_prompt_tokens = store
            .values()
            .map(|s| s.ledger.last_prompt_tokens)
            .sum::<u32>();
        let total_turns = store.values().map(|s| s.history.turn_count).sum::<usize>();
        let active_model = store
            .values()
            .filter(|s| !s.is_ghost())
            .max_by_key(|s| s.persistence.last_accessed)
            .and_then(|s| s.active_model.clone());
        let session_costs = store
            .iter()
            .map(|(id, entry)| (id.clone(), entry.ledger.cost_usd))
            .collect();
        let mut active_agents: Vec<(String, String)> = store
            .iter()
            .filter(|(id, _)| running.contains(id))
            .filter_map(|(_, entry)| {
                let g = entry.as_ghost()?;
                let agent_name = g.config.agent.as_ref()?;
                let job_id = g
                    .task_message
                    .as_deref()
                    .unwrap_or("unknown")
                    .chars()
                    .take(40)
                    .collect();
                Some((agent_name.clone(), job_id))
            })
            .collect();
        active_agents.sort_by(|a, b| a.0.cmp(&b.0));
        SessionStatusSummary {
            active_sessions,
            active_prompt_tokens,
            total_turns,
            active_model,
            session_costs,
            active_agents,
        }
    })
}

fn collect_global_memory_breakdown() -> std::collections::HashMap<String, usize> {
    let mut memory_breakdown = std::collections::HashMap::new();
    if let Ok(memories) = crate::memory::list_memories(None, &["global"]) {
        for (_, cat, _) in memories {
            *memory_breakdown.entry(cat).or_insert(0) += 1;
        }
    }
    memory_breakdown
}

/// The webhook address `status` shows: empty while the listener is off, so
/// the page leaves the line out.
fn status_webhook_url(webhook: &crate::config::WebhookConfig) -> String {
    if !webhook.enabled {
        return String::new();
    }
    format!("http://{}:{}/webhook", webhook.bind_addr, webhook.port)
}

/// Every field of `Response::DaemonStatus`, computed off the async workers:
/// `list_runbooks`, `list_scripts`, `compute_cost_today` (an event-segment
/// scan on a cache miss) and `collect_global_memory_breakdown` all do
/// blocking disk reads.
fn build_daemon_status(
    sessions: &SessionStore,
    schedule_count: usize,
    config: &Config,
    started_at: std::time::Instant,
    spend: &crate::daemon::spend::SpendLedger,
    mcp: Vec<crate::ipc::McpServerInfo>,
    running: &[String],
) -> Response {
    let uptime_secs = started_at.elapsed().as_secs();
    let pid = std::process::id();
    let sess = collect_session_status_summary(sessions, running);
    let webhook_url = status_webhook_url(&config.webhook);
    let runbook_count = crate::runbook::list_runbooks()
        .map(|v| v.len())
        .unwrap_or(0);
    let script_count = crate::scripts::list_scripts().map(|v| v.len()).unwrap_or(0);
    let active_entry = config.resolve_model(sess.active_model.as_deref());
    let cost_today = crate::daemon::stats::compute_cost_today();

    Response::DaemonStatus(DaemonStatusReport {
        uptime_secs,
        pid,
        active_sessions: sess.active_sessions,
        total_turns: sess.total_turns,
        provider: active_entry.provider.name().to_string(),
        model: active_entry.model.clone(),
        available_models: config
            .available_models()
            .into_iter()
            .map(|s| s.to_string())
            .collect(),
        socket_path: default_socket_path().display().to_string(),
        schedule_count,
        commands_fg_succeeded: crate::daemon::stats::get_commands_fg_succeeded(),
        commands_fg_failed: crate::daemon::stats::get_commands_fg_failed(),
        commands_fg_approved: crate::daemon::stats::get_commands_fg_approved(),
        commands_fg_denied: crate::daemon::stats::get_commands_fg_denied(),
        commands_bg_succeeded: crate::daemon::stats::get_commands_bg_succeeded(),
        commands_bg_failed: crate::daemon::stats::get_commands_bg_failed(),
        commands_bg_approved: crate::daemon::stats::get_commands_bg_approved(),
        commands_bg_denied: crate::daemon::stats::get_commands_bg_denied(),
        commands_sched_succeeded: crate::daemon::stats::get_commands_sched_succeeded(),
        commands_sched_failed: crate::daemon::stats::get_commands_sched_failed(),
        ghosts_launched: crate::daemon::stats::get_ghosts_launched(),
        ghosts_active: crate::daemon::stats::get_ghosts_active(),
        ghosts_completed: crate::daemon::stats::get_ghosts_completed(),
        ghosts_failed: crate::daemon::stats::get_ghosts_failed(),
        webhooks_received: crate::daemon::stats::get_webhooks_received(),
        webhooks_rejected: crate::daemon::stats::get_webhooks_rejected(),
        webhook_url,
        runbook_count,
        runbooks_created: crate::daemon::stats::get_runbooks_created(),
        runbooks_executed: crate::daemon::stats::get_runbooks_executed(),
        runbooks_deleted: crate::daemon::stats::get_runbooks_deleted(),
        script_count,
        scripts_created: crate::daemon::stats::get_scripts_created(),
        scripts_executed: crate::daemon::stats::get_scripts_executed(),
        scripts_deleted: crate::daemon::stats::get_scripts_deleted(),
        memories_created: crate::daemon::stats::get_memories_created(),
        memories_recalled: crate::daemon::stats::get_memories_recalled(),
        memories_deleted: crate::daemon::stats::get_memories_deleted(),
        schedules_created: crate::daemon::stats::get_schedules_created(),
        schedules_executed: crate::daemon::stats::get_schedules_executed(),
        schedules_deleted: crate::daemon::stats::get_schedules_deleted(),
        active_prompt_tokens: sess.active_prompt_tokens,
        context_window_tokens: active_entry.context_window(),
        recent_commands: crate::daemon::stats::get_recent_commands(),
        memory_breakdown: collect_global_memory_breakdown(),
        redaction_counts: crate::ai::filter::get_redaction_counts(),
        compactions: crate::daemon::stats::get_compactions(),
        compaction_ratio: crate::daemon::stats::get_compaction_ratio(),
        scripts_approved: crate::daemon::stats::get_scripts_approved(),
        scripts_denied: crate::daemon::stats::get_scripts_denied(),
        runbooks_approved: crate::daemon::stats::get_runbooks_approved(),
        runbooks_denied: crate::daemon::stats::get_runbooks_denied(),
        file_edits_approved: crate::daemon::stats::get_file_edits_approved(),
        file_edits_denied: crate::daemon::stats::get_file_edits_denied(),
        limits: build_limits_summary(config),
        active_agents: sess.active_agents,
        daemon_session_costs: sess.session_costs,
        daemon_total_cost_today_usd: cost_today.total_cost_usd,
        daemon_cost_by_provider: cost_today.cost_by_provider,
        daemon_cost_by_agent: cost_today.cost_by_agent,
        daemon_spend_today_usd: spend.spent_today(),
        daemon_cost_cap_usd: config.budget.max_cost_per_day,
        protocol: crate::ipc::PROTOCOL_VERSION,
        version: env!("CARGO_PKG_VERSION").to_string(),
        mcp,
        exe_replaced: crate::process::running_exe_is_replaced(),
    })
}

pub(super) async fn handle_status<W>(
    tx: &mut W,
    state: &crate::daemon::DaemonState,
    config: &Config,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let schedule_count = state.schedules.list().len();
    let mcp = super::mcp::servers_info(&state.mcp);
    let running: Vec<String> = state
        .runs
        .in_flight()
        .into_iter()
        .filter_map(|run| run.session)
        .collect();
    let status = tokio::task::spawn_blocking({
        let sessions = state.sessions.clone();
        let config = config.clone();
        let started_at = state.started_at;
        let spend = state.spend.clone();
        move || {
            build_daemon_status(
                &sessions,
                schedule_count,
                &config,
                started_at,
                &spend,
                mcp,
                &running,
            )
        }
    })
    .await;
    let response = match status {
        Ok(status) => status,
        Err(e) => Response::Error(format!("status failed: {e}")),
    };
    send_response_split(tx, response).await?;
    Ok(())
}

pub(super) async fn handle_query_limits<W>(
    tx: &mut W,
    sessions: &SessionStore,
    config: &Config,
    session_id: String,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let (turn_count, tool_calls_this_session, history_len) = with_sessions(sessions, |store| {
        if let Some(entry) = store.get(&session_id) {
            (
                entry.history.turn_count,
                entry.ledger.tool_calls_this_session,
                entry.history.messages.len(),
            )
        } else {
            (0, 0, 0)
        }
    });
    send_response_split(
        tx,
        Response::LimitsInfo {
            limits: build_limits_summary(config),
            turn_count,
            tool_calls_this_session,
            history_len,
        },
    )
    .await?;
    Ok(())
}

// ── Run resume handler ───────────────────────────────────────────────────────

/// `Request::ResumeRun` — restart a finished ghost run from the briefing it
/// recorded and a fresh directive. Every refusal path replies with one
/// `Response::Error` carrying the reason and returns; none aborts the
/// connection. The client surfaces it and exits non-zero.
///
/// Once the session has started, the replies are sent, the first AI turn is
/// spawned regardless of whether the sends succeed (the turn releases the
/// concurrency slot, so a failed send must not leave it held), and the first
/// send error, if any, is returned. The reply going out **before** the turn
/// is spawned is about not waiting on the turn: `trigger_ghost_turn` runs a
/// whole AI loop and the client is waiting for its `Ok`.
pub(super) async fn handle_resume_run<W>(
    tx: &mut W,
    state: &std::sync::Arc<crate::daemon::DaemonState>,
    config: &Config,
    run_id: &str,
    directive: &str,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let id = match RunId::parse(run_id) {
        Ok(id) => id,
        Err(e) => {
            return send_response_split(
                tx,
                Response::Error(format!("resume: not a run id: {run_id} — {e}")),
            )
            .await;
        }
    };
    let plan = match resume_plan(&id, directive) {
        Ok(plan) => plan,
        Err(e) => {
            return send_response_split(tx, Response::Error(format!("resume: {e}"))).await;
        }
    };
    let notices = spawn::ResumeNotices {
        bus: &state.bus,
        run_id: id.to_string(),
        runbook_name: plan.runbook.clone(),
    };
    let Some(slot) = spawn::reserve(config, &notices) else {
        return send_response_split(
            tx,
            Response::Error("resume: ghost concurrency limit reached".to_string()),
        )
        .await;
    };
    let rb = match load_runbook(&plan.runbook) {
        Ok(rb) => rb,
        Err(e) => {
            return send_response_split(
                tx,
                Response::Error(format!("resume: runbook '{}' is gone — {e}", plan.runbook)),
            )
            .await;
        }
    };
    let merged = merge_runbook_ghost_config(&rb);
    let started = spawn::start(
        state.sessions.clone(),
        spawn::StartArgs {
            runbook: &rb,
            ghost_config: &merged,
            message: &plan.seed,
            trigger: crate::daemon::GhostTrigger::Interactive,
            ghost_commands_default: config.approvals.ghost_commands,
        },
        slot,
        &notices,
    )
    .await;
    let sid = started.session_id;
    log::info!(
        "resume of run {id} started ghost session {sid} (runbook: {})",
        plan.runbook
    );
    let replies = vec![
        Response::SystemMsg(format!(
            "Resumed run {id} as ghost session {sid} (runbook: {}). First turn is starting.",
            plan.runbook
        )),
        Response::Ok,
    ];
    let state2 = state.clone();
    let config = config.clone();
    let turn = async move {
        let turn_notices = spawn::ResumeNotices {
            bus: &state2.bus,
            run_id: id.to_string(),
            runbook_name: plan.runbook.clone(),
        };
        let _ = spawn::run_turn(&sid, &state2, &config, &turn_notices).await;
    };
    reply_then_run(tx, replies, turn).await
}

/// Send the resume replies, then spawn the turn.
async fn reply_then_run<W, F>(tx: &mut W, replies: Vec<Response>, turn: F) -> anyhow::Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
    F: std::future::Future<Output = ()> + Send + 'static,
{
    for reply in replies {
        if let Err(e) = send_response_split(tx, reply).await {
            tokio::spawn(turn);
            return Err(e);
        }
    }
    tokio::spawn(turn);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::Response;

    /// A writer whose every write fails — the "client went away" case.
    struct BrokenWriter;
    impl tokio::io::AsyncWrite for BrokenWriter {
        fn poll_write(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            _buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            std::task::Poll::Ready(Err(std::io::Error::other("client went away")))
        }
        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    #[tokio::test]
    async fn a_resume_whose_reply_fails_still_runs_its_turn() {
        let (done_tx, done_rx) = tokio::sync::oneshot::channel::<()>();
        let turn = async move {
            let _ = done_tx.send(());
        };
        let result = reply_then_run(&mut BrokenWriter, vec![Response::Ok, Response::Ok], turn)
            .await
            .expect_err("a failed write is an error");
        assert!(
            result.to_string().contains("client went away"),
            "the send error must name the write failure: {result}"
        );
        tokio::time::timeout(std::time::Duration::from_secs(5), done_rx)
            .await
            .expect("the turn must still run within 5s")
            .expect("the turn's signal fires");
    }

    #[tokio::test]
    async fn a_resume_with_a_bad_run_id_replies_one_error() {
        let mut tx: Vec<u8> = Vec::new();
        handle_resume_run(
            &mut tx,
            &crate::daemon::state::DaemonState::new_for_test(Config::default()),
            &Config::default(),
            "not-a-run",
            "keep going",
        )
        .await
        .expect("handler runs");
        let text = String::from_utf8(tx).expect("reply is utf-8");
        let replies: Vec<Response> = text
            .split('\n')
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("each line parses as a Response"))
            .collect();
        assert_eq!(
            replies.len(),
            1,
            "expected exactly one reply line, got: {text}"
        );
        match &replies[0] {
            Response::Error(msg) => assert!(
                msg.contains("not a run id"),
                "error text should name the bad id, got: {msg}"
            ),
            other => panic!("expected Response::Error, got: {other:?}"),
        }
    }

    #[tokio::test]
    async fn status_uptime_comes_from_started_at() {
        let mut config = Config::default();
        config.webhook.port = 0;
        let state = crate::daemon::DaemonState::new_for_test(config);
        let with_history = crate::daemon::DaemonState {
            config: state.config.clone(),
            sessions: state.sessions.clone(),
            presence: crate::daemon::session::PresenceRegistry::new(),
            shells: Default::default(),
            schedules: state.schedules.clone(),
            bus: state.bus.clone(),
            alerts: state.alerts.clone(),
            runs: state.runs.clone(),
            metrics: state.metrics.clone(),
            spend: state.spend.clone(),
            sandboxes: state.sandboxes.clone(),
            mcp: state.mcp.clone(),
            counters: std::sync::Mutex::new(crate::daemon::counters::CountersTracker::default()),
            started_at: state.started_at - std::time::Duration::from_secs(5),
            restart_notice: std::sync::Mutex::new(None),
            factory: Default::default(),
        };

        let mut tx: Vec<u8> = Vec::new();
        handle_status(&mut tx, &with_history, &state.config.current())
            .await
            .expect("handler runs");
        let text = String::from_utf8(tx).expect("reply is utf-8");
        let replies: Vec<Response> = text
            .split('\n')
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("each line parses as a Response"))
            .collect();
        let Response::DaemonStatus(status) = &replies[0] else {
            panic!("expected Response::DaemonStatus, got: {replies:?}");
        };
        assert!(
            status.uptime_secs >= 5,
            "uptime must come from started_at (5s in the past), got {}",
            status.uptime_secs
        );
    }

    /// `status` shows the webhook address only while the listener is on:
    /// the live close printed it with `[webhook] enabled = false`.
    #[test]
    fn status_leaves_out_a_disabled_webhook() {
        let mut webhook = crate::config::WebhookConfig {
            port: 9393,
            ..crate::config::WebhookConfig::default()
        };
        assert_eq!(status_webhook_url(&webhook), "", "off: no address");
        webhook.enabled = true;
        let on = status_webhook_url(&webhook);
        assert!(on.ends_with(":9393/webhook"), "on: the address: {on:?}");
    }

    /// A ghost session stays in the store after its run ends; its agent is
    /// active only while that session has a run in flight.
    #[test]
    fn a_finished_ghost_leaves_its_agent_idle() {
        let sessions = SessionStore::new();
        let gc = crate::ipc::GhostConfig {
            agent: Some("reviewer".to_string()),
            ..crate::ipc::GhostConfig::default()
        };
        let entry = crate::daemon::session::SessionEntry::new_ghost(
            "review",
            gc,
            crate::daemon::GhostTrigger::Interactive,
            Vec::new(),
        );
        with_sessions(&sessions, |store| {
            store.insert("ghost-review-1".to_string(), entry);
        });
        let finished = collect_session_status_summary(&sessions, &[]);
        assert!(
            finished.active_agents.is_empty(),
            "a finished ghost's agent is not active: {:?}",
            finished.active_agents
        );
        let running = collect_session_status_summary(&sessions, &["ghost-review-1".to_string()]);
        assert_eq!(running.active_agents.len(), 1, "a running ghost's agent is");
        assert_eq!(running.active_agents[0].0, "reviewer");
    }
}
