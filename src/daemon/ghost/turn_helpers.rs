//! Helper routines for `do_ghost_turn`: wrap-up message injection, working-set
//! compaction, AI stream collection and tool-event conversion, tool-batch
//! logging and execution, and seeded-step coverage nudging.

use super::*;
use crate::ai::CallKind;

const GHOST_TURN_TIMEOUT_SECS: u64 = 300;

/// Resolve the turn's model entry and build its AI client. `do_ghost_turn`'s
/// only model setup, pulled out to keep the turn loop under the size cap.
pub(super) fn resolve_ghost_client(
    config: &Config,
    ghost_active_model: Option<&str>,
    metrics: &mut RunMetrics,
    session_id: &str,
) -> (crate::config::ModelEntry, Arc<Box<dyn crate::ai::AiClient>>) {
    let model_entry = config.resolve_model(ghost_active_model);
    metrics.set_model(
        model_entry.provider.name().to_string(),
        model_entry.model.clone(),
    );
    let used_model = config.resolve_model_key(ghost_active_model);
    if let Some(warning) = model_fallback_warning(session_id, ghost_active_model, used_model) {
        log::warn!("{warning}");
    }
    log::info!("Ghost Shell {session_id}: using model '{used_model}'");
    let client: Arc<Box<dyn crate::ai::AiClient>> = Arc::new(make_client(
        model_entry.provider.name(),
        model_entry.resolve_api_key(),
        model_entry.model.clone(),
        model_entry.effective_base_url(),
        model_entry.effective_max_tokens(),
        model_entry.reasoning_effort,
    ));
    (model_entry.clone(), client)
}

/// Warn message when a ghost's requested model name is not configured and the
/// fallback entry is used instead. `None` when no lie would be logged.
pub(super) fn model_fallback_warning(
    session_id: &str,
    requested: Option<&str>,
    used: &str,
) -> Option<String> {
    let requested = requested?;
    if requested == used {
        return None;
    }
    Some(format!(
        "Ghost Shell {session_id}: requested model '{requested}' is not configured, using '{used}'"
    ))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn prepare_ghost_turn_step(
    runs: &RunRegistry,
    session_id: &str,
    sessions: &SessionStore,
    config: &Config,
    spend: &crate::daemon::spend::SpendLedger,
    run_id: &RunId,
    cancel: &crate::daemon::run::RunCancelSignal,
    max_ghost_turns: usize,
    turn: &mut usize,
    wrap_up_turn: &mut bool,
    outcome: &mut GhostLoopOutcome,
    metrics: &mut RunMetrics,
) -> bool {
    for notice in [
        park_while_paused(runs, run_id, cancel).await,
        typed_notice(runs, run_id),
    ]
    .into_iter()
    .flatten()
    {
        push_user_note(session_id, sessions, notice, *turn + 1);
    }
    if cancel.is_cancelled() {
        log::info!(
            "Ghost Shell {session_id}: cancelled, stopping before turn {}",
            *turn + 1
        );
        outcome.cancelled = true;
        return false;
    }
    if *wrap_up_turn {
        log::warn!(
            "Ghost Shell {}: wrap-up turn complete, stopping after {} turns (limit {})",
            session_id,
            *turn,
            max_ghost_turns
        );
        return false;
    }
    if *turn >= max_ghost_turns {
        inject_ghost_wrap_up_message(session_id, sessions, max_ghost_turns, *turn);
        *wrap_up_turn = true;
        outcome.budget_exhausted = true;
    }
    *turn += 1;
    outcome.turns = *turn as u32;
    metrics.record_turn();
    emit_turn_started(run_id, *turn);

    if let Err(message) = spend.cost_gate(config, crate::daemon::spend::SpendPath::Ghost) {
        log::warn!(
            "Ghost Shell {}: daily cost cap refuses turn {}: {message}",
            session_id,
            *turn
        );
        outcome.cost_refused = Some(message);
        return false;
    }

    log::info!(
        "Ghost Shell {}: starting turn {}/{}{}",
        session_id,
        *turn,
        max_ghost_turns,
        if *wrap_up_turn { " (wrap-up)" } else { "" }
    );
    true
}

pub(super) async fn finish_ghost_turn_loop(
    session_id: &str,
    turn: usize,
    ghost_config: &crate::ipc::GhostConfig,
    sessions: &SessionStore,
    config: &Config,
    spend: &crate::daemon::spend::SpendLedger,
) {
    log::info!("Ghost Shell {}: completed in {} turn(s)", session_id, turn);
    crate::daemon::utils::log_event(
        "ghost_complete",
        serde_json::json!({
            "session_id": session_id,
            "turns_used": turn,
            "spawn_depth": ghost_config.spawn_depth,
            "parent_job_id": ghost_config.parent_job_id.clone(),
        }),
    );

    if let Some(ref agent_name) = ghost_config.agent {
        crate::daemon::briefing::generate_and_save_briefing(
            agent_name, session_id, sessions, config, spend,
        )
        .await;
    }
}

fn inject_ghost_wrap_up_message(
    session_id: &str,
    sessions: &SessionStore,
    max_ghost_turns: usize,
    turn: usize,
) {
    log::warn!(
        "Ghost Shell {}: reached max turns ({}), running wrap-up turn",
        session_id,
        max_ghost_turns
    );
    let wrap_up = crate::ai::Message {
        role: "user".to_string(),
        content: format!(
            "[BUDGET EXHAUSTED — turn {0}/{0} reached. This is your final turn. \
             Summarize what was accomplished, record any critical state or follow-ups \
             to memory (add_memory), and stop. Do not call run_terminal_command, \
             edit_file, write_script, schedule_command, or spawn_ghost_shell in this turn.]",
            max_ghost_turns
        ),
        tool_calls: None,
        tool_results: None,
        turn: Some(turn + 1),
    };
    let pushed = with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.messages.push(wrap_up.clone());
            true
        } else {
            false
        }
    });
    if pushed {
        crate::daemon::session::append_session_message(session_id, &wrap_up);
    }
}

pub(super) fn load_and_compact_ghost_messages(
    session_id: &str,
    sessions: &SessionStore,
    context_window: u32,
    config: &Config,
) -> Option<(Vec<Message>, Vec<String>)> {
    let (messages, loaded_tools, token_scale, started_at) = with_sessions(sessions, |store| {
        let entry = store.get(session_id)?;
        Some((
            entry.history.messages.clone(),
            entry.loaded_tools.iter().cloned().collect::<Vec<String>>(),
            entry.ledger.token_scale,
            entry.persistence.started_at,
        ))
    })?;

    let (chat_messages, compacted) = crate::daemon::context::ghost_ws::enforce_ghost_working_set(
        session_id,
        messages,
        token_scale,
        started_at,
        context_window,
        config,
    );
    if compacted {
        with_sessions(sessions, |store| {
            if let Some(entry) = store.get_mut(session_id) {
                entry.history.messages = chat_messages.clone();
            }
        });
        write_session_file(session_id, &chat_messages);
    }
    Some((chat_messages, loaded_tools))
}

/// Convert a ghost stream [`AiEvent`] into a [`PendingCall`].
///
/// `AiEvent::ToolCall` (`run_terminal_command`) routes through
/// [`ghost_pending_for_tool_call`] because ghost shells are background-only
/// and refuse `interactive: true`. Every other tool event delegates to
/// [`PendingCall::from_tool_event`], keeping ghost tool collection in lockstep
/// with `run_conversation_loop`.
pub(crate) fn ghost_event_to_pending_call(ev: AiEvent) -> Option<PendingCall> {
    match ev {
        AiEvent::ToolCall {
            id,
            cmd: command,
            wait: _wait,
            interactive,
            thought_signature,
            shell: _shell,
            host,
            timeout_secs: _timeout_secs,
        } => Some(ghost_pending_for_tool_call(
            id,
            command,
            interactive,
            thought_signature,
            host,
        )),
        other => PendingCall::from_tool_event(other),
    }
}

#[allow(clippy::too_many_arguments)]
fn record_ghost_turn_cost(
    session_id: &str,
    sessions: &SessionStore,
    ghost_config: &crate::ipc::GhostConfig,
    model_entry: &crate::config::ModelEntry,
    usage: &crate::ai::TokenBreakdown,
    run_id: &RunId,
    metrics: &mut RunMetrics,
    spend: &crate::daemon::spend::SpendLedger,
) {
    let attribution = crate::cost::CostAttribution::from_ghost_config(ghost_config);
    let record = crate::cost::emit_cost(crate::cost::CostCall {
        model_entry,
        usage,
        attribution: &attribution,
        session_id,
        run_id: run_id.as_str(),
        now: chrono::Utc::now(),
        spend,
    });
    metrics.record_model_call(
        model_entry.provider.name().to_string(),
        model_entry.model.clone(),
        usage,
        record.cost.total_cost_usd,
    );

    // Accumulate cost on the session entry.
    with_sessions(sessions, |store| {
        if let Some(l) = store.get_mut(session_id).map(|e| &mut e.ledger) {
            l.cost_usd += record.cost.total_cost_usd;
            *l.cost_by_agent
                .entry(record.agent_name.clone())
                .or_insert(0.0) += record.cost.total_cost_usd;
            if record.pricing_source == PricingSource::Unknown {
                l.has_untracked_cost = true;
            }
        }
    });
}

/// The ghost's in-flight model call. Dropping it aborts the task, so the
/// provider stream ends with the turn however the turn ends: `Done`, an
/// error, a closed stream, the timeout or a cancel.
pub(super) struct GhostChatTask(Option<tokio::task::JoinHandle<()>>);

impl Drop for GhostChatTask {
    fn drop(&mut self) {
        if let Some(handle) = self.0.take() {
            handle.abort();
        }
    }
}

/// Start one model call for a ghost turn. A `chat()` error is sent down the
/// stream as `AiEvent::Error` before the sender drops, so the collector
/// fails the turn with it rather than reading the closed channel.
pub(super) fn spawn_ghost_chat(
    client: Arc<Box<dyn crate::ai::AiClient>>,
    system: String,
    messages: Vec<Message>,
    tools: crate::ai::ToolSelection,
) -> (GhostChatTask, tokio::sync::mpsc::UnboundedReceiver<AiEvent>) {
    let (ai_tx, ai_rx) = tokio::sync::mpsc::unbounded_channel::<AiEvent>();
    let handle = tokio::spawn(async move {
        let err_tx = ai_tx.clone();
        if let Err(e) = client.chat(&system, messages, ai_tx, true, tools).await {
            log::error!("Ghost Shell AI error: {}", e);
            let _ = err_tx.send(AiEvent::Error(e.to_string()));
        }
    });
    (GhostChatTask(Some(handle)), ai_rx)
}

/// How one ghost turn's model stream ended, when it did not fail.
#[derive(Debug)]
pub(super) enum GhostStreamEnd {
    /// `Done` arrived: the turn's text and its tool calls.
    Finished {
        content: String,
        calls: Vec<PendingCall>,
    },
    /// The run was cancelled while the stream was open.
    Cancelled,
}

/// Log a turn-ending stream failure the way every failure arm does: a
/// `ghost_error` event and a backend error on the run's metrics.
fn record_stream_failure(session_id: &str, turn: usize, error: &str, metrics: &mut RunMetrics) {
    metrics.record_backend_error();
    crate::daemon::utils::log_event(
        "ghost_error",
        serde_json::json!({
            "session_id": session_id,
            "turn": turn,
            "error": error,
        }),
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn collect_ghost_stream_turn(
    session_id: &str,
    turn: usize,
    ai_rx: &mut tokio::sync::mpsc::UnboundedReceiver<AiEvent>,
    task: GhostChatTask,
    cancel: &crate::daemon::run::RunCancelSignal,
    sessions: &SessionStore,
    ghost_config: &crate::ipc::GhostConfig,
    model_entry: &crate::config::ModelEntry,
    run_id: &RunId,
    metrics: &mut RunMetrics,
    spend: &crate::daemon::spend::SpendLedger,
) -> Result<GhostStreamEnd> {
    // Held to the end of the turn: every return below drops it, aborting a
    // chat task that is still running.
    let _task = task;
    let mut cancel = cancel.clone();
    let mut assistant_content = String::new();
    let mut pending_calls = Vec::new();
    let deadline = tokio::time::Instant::now() + Duration::from_secs(GHOST_TURN_TIMEOUT_SECS);

    loop {
        let next = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                log::info!("Ghost Shell {session_id}: cancelled during turn {turn}");
                return Ok(GhostStreamEnd::Cancelled);
            }
            next = tokio::time::timeout_at(deadline, ai_rx.recv()) => next,
        };
        match next {
            Err(_elapsed) => {
                log::error!(
                    "Ghost Shell {}: turn {} timed out after {}s",
                    session_id,
                    turn,
                    GHOST_TURN_TIMEOUT_SECS
                );
                crate::daemon::utils::log_event(
                    "ghost_error",
                    serde_json::json!({
                        "session_id": session_id,
                        "turn": turn,
                        "error": format!("turn timed out after {}s", GHOST_TURN_TIMEOUT_SECS),
                    }),
                );
                anyhow::bail!("ghost turn timed out");
            }
            Ok(None) => {
                let error = "model stream ended without completing (no Done event)";
                log::error!("Ghost Shell {session_id}: turn {turn}: {error}");
                record_stream_failure(session_id, turn, error, metrics);
                anyhow::bail!("{error}");
            }
            Ok(Some(ev)) => match ev {
                AiEvent::Token(t) => {
                    assistant_content.push_str(&t);
                }
                AiEvent::Done(usage) => {
                    record_ghost_turn_cost(
                        session_id,
                        sessions,
                        ghost_config,
                        model_entry,
                        &usage,
                        run_id,
                        metrics,
                        spend,
                    );
                    break;
                }
                AiEvent::Error(e) => {
                    record_stream_failure(session_id, turn, &format!("AI error: {e}"), metrics);
                    anyhow::bail!("AI error: {}", e);
                }
                other => {
                    if let Some(c) = ghost_event_to_pending_call(other) {
                        pending_calls.push(c);
                    }
                }
            },
        }
    }

    Ok(GhostStreamEnd::Finished {
        content: assistant_content,
        calls: pending_calls,
    })
}

pub(super) fn log_ghost_tool_batch(session_id: &str, turn: usize, pending_calls: &[PendingCall]) {
    if pending_calls.is_empty() {
        return;
    }
    for call in pending_calls {
        let detail = match &call.kind {
            CallKind::Background { cmd, .. } => format!(": {}", cmd),
            _ => String::new(),
        };
        log::info!(
            "Ghost Shell {}: turn {} dispatching '{}'{detail}",
            session_id,
            turn,
            call.tool_name(),
        );
    }
    crate::daemon::utils::log_event(
        "ghost_turn",
        serde_json::json!({
            "session_id": session_id,
            "turn": turn,
            "tool_count": pending_calls.len(),
            "tools": pending_calls.iter().map(|c| {
                let mut obj = serde_json::Map::new();
                obj.insert("name".to_string(), serde_json::Value::String(c.tool_name().to_string()));
                if let CallKind::Background { cmd, .. } = &c.kind {
                    obj.insert("cmd".to_string(), serde_json::Value::String(cmd.clone()));
                }
                serde_json::Value::Object(obj)
            }).collect::<Vec<_>>(),
        }),
    );
}

pub(super) async fn execute_ghost_tool_batch(
    session_id: &str,
    turn: usize,
    pending_calls: &[PendingCall],
    state: &std::sync::Arc<crate::daemon::state::DaemonState>,
    config: &Config,
    metrics: &mut RunMetrics,
    cancel: &crate::daemon::run::RunCancelSignal,
) -> Result<Vec<ToolResult>> {
    let sessions = &state.sessions;
    // Ghost shells never have a real IPC client — `NoClient` discards every
    // frame and reads EOF (ghost policy bypasses all approval prompts anyway).
    let mut tool_results: Vec<ToolResult> = Vec::new();

    for call in pending_calls {
        let outcome = crate::daemon::executor::execute_tool_call(
            call,
            &mut crate::daemon::executor::client::NoClient,
            crate::daemon::executor::SessionCtx::new(
                Some(session_id),
                sessions,
                &state.shells,
                &state.bus,
                &state.sandboxes,
                &state.mcp,
                &state.runs,
                true,
            )
            .with_cancel(cancel)
            .with_daemon(state),
            &state.schedules,
        )
        .await?;

        crate::daemon::executor::tally_tool_outcome(metrics, call, &outcome);

        match outcome {
            crate::daemon::executor::ToolCallOutcome::Result(r) => {
                tool_results.push(ghost_tool_result(call, r));
            }
            crate::daemon::executor::ToolCallOutcome::SpawnGhostSession {
                session_id: ghost_sid,
                runbook_name,
                tool_result,
                job_id: _,
            } => {
                let config2 = config.clone();
                let nested_state = state.clone();
                let notices = spawn::NestedSpawnNotices {
                    bus: &state.bus,
                    runbook_name,
                    session_id: session_id.to_string(),
                    turn,
                };
                let _ = Box::pin(spawn::run_turn(
                    &ghost_sid,
                    &nested_state,
                    &config2,
                    &notices,
                ))
                .await;
                tool_results.push(ghost_tool_result(call, tool_result));
            }
            crate::daemon::executor::ToolCallOutcome::UserMessage(_) => {}
        }
    }

    if !tool_results.is_empty()
        && tool_results
            .iter()
            .all(|r| r.content.starts_with("Command denied by Ghost Policy"))
    {
        log::warn!(
            "Ghost Shell {}: all {} tool call(s) denied by ghost policy on turn {} — \
             runbook may need auto_approve_scripts (for sudo) or auto_approve_commands: true (for non-sudo investigation commands)",
            session_id,
            tool_results.len(),
            turn,
        );
    }

    Ok(tool_results)
}

pub(crate) fn persist_ghost_turn_message(
    session_id: &str,
    sessions: &SessionStore,
    assistant_content: String,
    pending_calls: &[PendingCall],
    tool_results: Vec<ToolResult>,
    turn: usize,
) {
    // A turn with tool calls is two messages, in the chat shape
    // (`conversation_helpers.rs`'s tool batch): the `assistant` message
    // carries the calls and the following `user` message carries the
    // results. One message carrying both makes every backend's converter
    // emit only the results and drop the calls (audit C1).
    let turn_msgs = if pending_calls.is_empty() {
        vec![Message {
            role: "assistant".to_string(),
            content: assistant_content,
            tool_calls: None,
            tool_results: None,
            turn: Some(turn),
        }]
    } else {
        let assistant_msg = Message {
            role: "assistant".to_string(),
            content: assistant_content,
            tool_calls: Some(pending_calls.iter().map(|c| c.to_tool_call()).collect()),
            tool_results: None,
            turn: Some(turn),
        };
        let mut gathered = tool_results;
        let mut results = Vec::with_capacity(pending_calls.len());
        for call in pending_calls {
            match gathered.iter().position(|r| r.tool_call_id == call.id()) {
                Some(at) => results.push(gathered.remove(at)),
                None => results.push(ghost_tool_result(
                    call,
                    format!(
                        "Error: this `{tool_name}` call produced no result. \
                         Nothing was run and no output came back; re-issue the \
                         call if the output is still needed.",
                        tool_name = call.tool_name()
                    ),
                )),
            }
        }
        results.extend(gathered);
        let user_msg = Message {
            role: "user".to_string(),
            content: String::new(),
            tool_calls: None,
            tool_results: Some(results),
            turn: Some(turn),
        };
        vec![assistant_msg, user_msg]
    };

    for msg in &turn_msgs {
        append_session_message(session_id, msg);
    }
    with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.messages.extend(turn_msgs);
            entry.persistence.last_accessed = Instant::now();
        }
    });
}

/// The ghost turn loop's `ToolResult`s: the tool-name field takes
/// `wire_name()`, not the budget bucket `tool_name()`, so a Gemini replay
/// names the real tool.
fn ghost_tool_result(call: &PendingCall, output: String) -> ToolResult {
    ToolResult {
        tool_call_id: call.id().to_string(),
        tool_name: call.wire_name().to_string(),
        content: output,
    }
}

pub(super) fn maybe_nudge_uncovered_steps(
    session_id: &str,
    sessions: &SessionStore,
    step_count: usize,
    turn: usize,
) -> bool {
    if step_count == 0 {
        return false;
    }
    let transcript = with_sessions(sessions, |store| {
        store
            .get(session_id)
            .map(|entry| {
                entry
                    .history
                    .messages
                    .iter()
                    .filter(|m| m.role == "assistant")
                    .map(|m| m.content.clone())
                    .collect::<Vec<String>>()
                    .join("\n")
            })
            .unwrap_or_default()
    });
    let uncovered = uncovered_steps(&transcript, step_count);
    if uncovered.is_empty() {
        return false;
    }
    let names: Vec<String> = uncovered.iter().map(|n| n.to_string()).collect();
    let nudge = crate::ai::Message {
        role: "user".to_string(),
        content: format!(
            "[SEEDED STEPS INCOMPLETE — steps {} have no {} <n>: DONE or \
             {} <n>: SKIPPED <reason> line. Emit one for each, then finish. \
             Do not re-run work already done.]",
            names.join(", "),
            STEP_MARKER_PREFIX,
            STEP_MARKER_PREFIX
        ),
        tool_calls: None,
        tool_results: None,
        turn: Some(turn + 1),
    };
    append_session_message(session_id, &nudge);
    with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.messages.push(nudge);
            entry.persistence.last_accessed = Instant::now();
        }
    });
    log::warn!(
        "Ghost Shell {}: steps {} uncovered, nudging instead of completing",
        session_id,
        names.join(", ")
    );
    true
}

#[cfg(test)]
mod tests {

    static TEST_LEDGER: std::sync::LazyLock<crate::daemon::spend::SpendLedger> =
        std::sync::LazyLock::new(crate::daemon::spend::SpendLedger::default);

    fn test_ledger() -> &'static crate::daemon::spend::SpendLedger {
        &TEST_LEDGER
    }

    use super::*;
    use crate::ai::AiEvent;

    struct Fixture {
        _home: crate::TestHomeGuard,
        _tmp: tempfile::TempDir,
        sessions: SessionStore,
        model_entry: crate::config::ModelEntry,
        run_id: RunId,
        metrics: RunMetrics,
    }

    const SESSION: &str = "ghost-stream-test";

    fn fixture() -> Fixture {
        let home = crate::test_home_guard();
        let tmp = tempfile::tempdir().expect("tempdir");
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().expect("ensure dirs");
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert(
                SESSION.to_string(),
                SessionEntry::new_ghost(
                    "stream-test",
                    crate::ipc::GhostConfig::default(),
                    GhostTrigger::Webhook,
                    Vec::new(),
                ),
            );
        });
        Fixture {
            _home: home,
            _tmp: tmp,
            sessions,
            model_entry: crate::config::ModelEntry {
                provider: crate::config::parse_provider("anthropic"),
                model: "test".into(),
                ..Default::default()
            },
            run_id: RunId::new(),
            metrics: RunMetrics::default(),
        }
    }

    /// Run the collector over `rx` with this fixture.
    async fn collect(
        f: &mut Fixture,
        rx: &mut tokio::sync::mpsc::UnboundedReceiver<AiEvent>,
        task: GhostChatTask,
        cancel: &crate::daemon::run::RunCancelSignal,
    ) -> Result<GhostStreamEnd> {
        collect_ghost_stream_turn(
            SESSION,
            1,
            rx,
            task,
            cancel,
            &f.sessions,
            &crate::ipc::GhostConfig::default(),
            &f.model_entry,
            &f.run_id,
            &mut f.metrics,
            test_ledger(),
        )
        .await
    }

    /// Sets its flag when dropped, which is when an aborted task's future
    /// is torn down.
    struct DropFlag(Arc<std::sync::atomic::AtomicBool>);

    impl Drop for DropFlag {
        fn drop(&mut self) {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    /// A model double: `chat()` either fails at once with `fail`, or holds
    /// a `DropFlag` and never finishes.
    struct DoubleClient {
        fail: Option<&'static str>,
        dropped: Arc<std::sync::atomic::AtomicBool>,
    }

    #[async_trait::async_trait]
    impl crate::ai::AiClient for DoubleClient {
        async fn chat(
            &self,
            _system_prompt: &str,
            _messages: Vec<Message>,
            _tx: tokio::sync::mpsc::UnboundedSender<AiEvent>,
            _use_tools: bool,
            _loaded_tools: crate::ai::ToolSelection,
        ) -> Result<()> {
            if let Some(msg) = self.fail {
                anyhow::bail!("{msg}");
            }
            let _flag = DropFlag(Arc::clone(&self.dropped));
            std::future::pending::<()>().await;
            Ok(())
        }
    }

    fn double(
        fail: Option<&'static str>,
    ) -> (
        Arc<Box<dyn crate::ai::AiClient>>,
        Arc<std::sync::atomic::AtomicBool>,
    ) {
        let dropped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let client: Box<dyn crate::ai::AiClient> = Box::new(DoubleClient {
            fail,
            dropped: Arc::clone(&dropped),
        });
        (Arc::new(client), dropped)
    }

    #[tokio::test]
    async fn ghost_stream_closed_without_done_fails_the_turn() {
        let mut f = fixture();
        let (_handle, cancel) = crate::daemon::run::RunCancelSignal::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AiEvent>();
        tx.send(AiEvent::Token("partial".into())).expect("send");
        drop(tx);
        let result = collect(&mut f, &mut rx, GhostChatTask(None), &cancel).await;
        let err = result.expect_err("a stream without Done must fail the turn");
        assert!(
            err.to_string().contains("without completing"),
            "unexpected error: {err}"
        );
        assert_eq!(f.metrics.backend_errors, 1);
    }

    #[tokio::test]
    async fn ghost_chat_error_reaches_the_turn_as_an_error() {
        let mut f = fixture();
        let (_handle, cancel) = crate::daemon::run::RunCancelSignal::new();
        let (client, _) = double(Some("boom"));
        let (task, mut rx) = spawn_ghost_chat(
            client,
            String::new(),
            Vec::new(),
            crate::ai::ToolSelection::default(),
        );
        let err = collect(&mut f, &mut rx, task, &cancel)
            .await
            .expect_err("a chat() error must fail the turn");
        assert!(err.to_string().contains("boom"), "unexpected error: {err}");
        assert_eq!(f.metrics.backend_errors, 1);
    }

    #[tokio::test]
    async fn ghost_chat_task_is_aborted_when_the_turn_ends() {
        let mut f = fixture();
        let (handle, cancel) = crate::daemon::run::RunCancelSignal::new();
        let (client, dropped) = double(None);
        let (task, mut rx) = spawn_ghost_chat(
            client,
            String::new(),
            Vec::new(),
            crate::ai::ToolSelection::default(),
        );
        // Let the task start and park inside chat(): still running.
        for _ in 0..10 {
            tokio::task::yield_now().await;
        }
        assert!(
            !dropped.load(std::sync::atomic::Ordering::SeqCst),
            "the chat task must be running before the turn ends"
        );
        handle.cancel(crate::daemon::run::CancelReason::UserStop);
        let end = collect(&mut f, &mut rx, task, &cancel)
            .await
            .expect("cancel is not an error");
        assert!(matches!(end, GhostStreamEnd::Cancelled), "got {end:?}");
        let aborted = tokio::time::timeout(Duration::from_secs(5), async {
            while !dropped.load(std::sync::atomic::Ordering::SeqCst) {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert!(aborted.is_ok(), "the chat task outlived its turn");
    }

    #[tokio::test]
    async fn ghost_cancel_during_streaming_ends_the_turn_cancelled() {
        let mut f = fixture();
        let (handle, cancel) = crate::daemon::run::RunCancelSignal::new();
        // The sender stays alive: the stream is open and silent.
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AiEvent>();
        tx.send(AiEvent::Token("thinking".into())).expect("send");
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            handle.cancel(crate::daemon::run::CancelReason::UserStop);
        });
        let started = std::time::Instant::now();
        let end = tokio::time::timeout(
            Duration::from_secs(10),
            collect(&mut f, &mut rx, GhostChatTask(None), &cancel),
        )
        .await
        .expect("a cancel must end the turn well before the 300 s timeout")
        .expect("a cancel is not an error");
        assert!(matches!(end, GhostStreamEnd::Cancelled), "got {end:?}");
        assert!(started.elapsed() < Duration::from_secs(10));
        assert_eq!(f.metrics.backend_errors, 0);
        drop(tx);
    }

    #[tokio::test]
    async fn ghost_healthy_stream_turn_is_unchanged() {
        let mut f = fixture();
        let (_handle, cancel) = crate::daemon::run::RunCancelSignal::new();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<AiEvent>();
        for ev in [
            AiEvent::Token("hello ".into()),
            AiEvent::Token("world".into()),
            AiEvent::ToolCall {
                id: "tc_1".into(),
                cmd: "df -h".into(),
                wait: Some(false),
                interactive: false,
                thought_signature: None,
                shell: None,
                host: None,
                timeout_secs: None,
            },
            AiEvent::Done(crate::ai::TokenBreakdown::default()),
        ] {
            tx.send(ev).expect("send");
        }
        let end = collect(&mut f, &mut rx, GhostChatTask(None), &cancel)
            .await
            .expect("a healthy turn succeeds");
        let GhostStreamEnd::Finished { content, calls } = end else {
            panic!("a healthy turn finishes, got {end:?}");
        };
        assert_eq!(content, "hello world");
        assert_eq!(calls.len(), 1);
        assert_eq!(f.metrics.model_calls, 1, "cost is recorded once");
        assert_eq!(f.metrics.backend_errors, 0);
        drop(tx);
    }

    #[test]
    fn ghost_model_fallback_is_warned() {
        let warning = model_fallback_warning("ghost-1", Some("badkey"), "default");
        let warning = warning.expect("an unknown requested model is warned");
        assert!(warning.contains("ghost-1"), "names the session: {warning}");
        assert!(warning.contains("badkey"), "names the request: {warning}");
        assert!(warning.contains("not configured"));
        assert!(
            warning.contains("default"),
            "names the model used: {warning}"
        );

        assert!(model_fallback_warning("ghost-1", Some("big"), "big").is_none());
        assert!(model_fallback_warning("ghost-1", None, "default").is_none());
    }
}
