//! Four of `run_conversation_loop`'s terminal replies: the turn timeout,
//! the backend error, the stream that kept ending early, and the client that
//! disappeared mid tool call. Each finishes the run log; the first three also
//! send their frame. A child module of `src/daemon/stream.rs`.

use super::*;

/// The tool-result content a pending call gets when the chat client
/// disconnected before the call finished. Names what `list_shells` and
/// `read_shell` will find, so the model can recover the output it never
/// received.
fn client_gone_result_content(tool_name: &str) -> String {
    format!(
        "Error: the chat client disconnected while this `{tool_name}` call was \
         still running, so no result ever reached it. The command may still be \
         running — list_shells shows the shells that are live and read_shell \
         reads what one has produced. The conversation was persisted up to \
         this point; resume with `chat --resume`."
    )
}

/// One complete tool-results list for a turn that ended with the client gone:
/// the results gathered so far (in call order), then a synthetic result for
/// every pending call that has none. The assistant message listing the calls
/// is already in the history, so after this every `tool_call` id has exactly
/// one result and `chat --resume` sends a valid history. Pure — no tx, no
/// store, no clock.
fn complete_results_for_pending_calls(
    pending_calls: &[PendingCall],
    gathered: Vec<ToolResult>,
) -> Vec<ToolResult> {
    complete_results_with_filler(pending_calls, gathered, |call| {
        client_gone_result_content(call.tool_name())
    })
}

/// One result per pending call, in call order: each gathered result
/// unchanged, every call without one filled by `filler`.
fn complete_results_with_filler(
    pending_calls: &[PendingCall],
    mut gathered: Vec<ToolResult>,
    filler: impl Fn(&PendingCall) -> String,
) -> Vec<ToolResult> {
    let mut results = Vec::with_capacity(pending_calls.len());
    for call in pending_calls {
        match gathered.iter().position(|r| r.tool_call_id == call.id()) {
            Some(at) => {
                results.push(gathered.remove(at));
            }
            None => results.push(ToolResult {
                tool_call_id: call.id().to_string(),
                tool_name: call.wire_name().to_string(),
                content: filler(call),
            }),
        }
    }
    results
}

/// The tool-result content for a call that never ran because the user
/// redirected the turn at an earlier call's approval prompt.
fn redirect_not_run_content(call: &PendingCall) -> String {
    format!(
        "Not run — not run because the user redirected the turn while {} \
         was waiting for approval; this call and any after it were skipped.",
        call.tool_name()
    )
}

/// Apply a user redirect that arrived mid tool batch.
///
/// With at least one gathered result, the assistant message holding the tool
/// calls stays, a results message follows it (one result per pending call),
/// and the redirect text comes last — so every `tool_use` in history keeps
/// exactly one paired result. With nothing gathered the chain is dropped as
/// before: the assistant message is popped and only the text is pushed.
pub(super) fn redirect_history_after_user_message(
    messages: &mut Vec<Message>,
    pending_calls: &[PendingCall],
    gathered: Vec<ToolResult>,
    text: String,
    turn: usize,
    cap: Option<usize>,
) {
    if gathered.is_empty() {
        messages.pop();
    } else {
        let results =
            complete_results_with_filler(pending_calls, gathered, redirect_not_run_content);
        let results = super::truncate_tool_results(results, cap);
        messages.push(Message {
            role: "user".to_string(),
            content: String::new(),
            tool_calls: None,
            tool_results: Some(results),
            turn: Some(turn),
        });
    }
    messages.push(Message {
        role: "user".to_string(),
        content: text,
        tool_calls: None,
        tool_results: None,
        turn: Some(turn),
    });
}

/// What one client-gone ending needs about the turn, so `end_client_gone`
/// keeps a short parameter list. `session_id` is `None` for a ghost or ask
/// session, whose history is not persisted.
pub(super) struct ClientGoneTurn<'a> {
    pub session_id: Option<&'a str>,
    pub post_trim_len: usize,
    pub this_turn_count: usize,
    pub tool_name: &'static str,
    pub error: &'a anyhow::Error,
}

/// The loop state the ending reads and mutates.
pub(super) struct ClientGoneState<'m, 's> {
    pub messages: &'m mut Vec<Message>,
    pub pending_calls: &'m [PendingCall],
    pub tool_results: Vec<ToolResult>,
    pub result_char_cap: Option<usize>,
    pub sessions: &'s SessionStore,
}

/// A tool call failed because the client is gone (its transport closed — the
/// failure surfaces as an error out of `execute_tool_call`). There is nobody
/// to send a frame to, so nothing is written; the turn is instead **kept**:
/// the messages so far are persisted with one result for every tool call, and
/// the run log records why it ended. Returns `Ok(())`, as the bare `return
/// Ok(())` it replaces did.
pub(super) async fn end_client_gone<W>(
    tx: &mut W,
    turn: ClientGoneTurn<'_>,
    state: ClientGoneState<'_, '_>,
    run_log: &mut crate::daemon::run::RunLogGuard,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let ClientGoneTurn {
        session_id,
        post_trim_len,
        this_turn_count,
        tool_name,
        error,
    } = turn;
    let ClientGoneState {
        messages,
        pending_calls,
        tool_results,
        result_char_cap,
        sessions,
    } = state;
    log::warn!(
        "tool call to a disconnected client: tool {tool_name} errored for \
         session {}: {error:#}; keeping and persisting the turn",
        session_id.unwrap_or("(ghost)"),
    );

    let results = truncate_tool_results(
        complete_results_for_pending_calls(pending_calls, tool_results),
        result_char_cap,
    );
    debug_assert_eq!(
        results.len(),
        pending_calls.len(),
        "one result per pending call"
    );
    messages.push(Message {
        role: "user".to_string(),
        content: String::new(),
        tool_calls: None,
        tool_results: Some(results),
        turn: Some(this_turn_count),
    });

    // The same persistence the cancel arm does: the store entry, `dirty`, and
    // the archive append for everything past the trim point.
    if let Some(id) = session_id {
        with_sessions(sessions, |store| {
            if let Some(entry) = store.get_mut(id) {
                entry.finish_turn(messages.clone());
                entry.persistence.dirty = true;
            }
        });
        for msg in &messages[post_trim_len..] {
            append_session_message(id, msg);
        }
    }
    let _ = tx;

    run_log.finish(crate::daemon::run::RunState::HardFail(
        crate::daemon::run::Briefing::new(
            "chat turn",
            None,
            Vec::new(),
            Vec::new(),
            Some(format!(
                "the chat client disconnected while the {tool_name} tool call was \
                 running: {error:#}. The turn was persisted with a result for every \
                 tool call; `chat --resume` continues it."
            )),
            None,
        ),
    ));
    Ok(())
}

/// The turn ran past `[limits] turn_timeout`.
pub(super) async fn end_turn_timeout<W>(
    tx: &mut W,
    config: &Config,
    run_log: &mut crate::daemon::run::RunLogGuard,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    let timeout = config.limits.turn_timeout.get();
    send_response_split(
        tx,
        Response::Error(format!(
            "Turn exceeded [limits] turn_timeout ({}) — aborting.",
            crate::config::ConfigDuration::from_secs(timeout.as_secs())
        )),
    )
    .await?;
    run_log.finish(crate::daemon::run::RunState::BudgetExceeded(
        crate::daemon::run::Briefing::new(
            "chat turn",
            None,
            Vec::new(),
            Vec::new(),
            Some(format!(
                "the turn exceeded [limits] turn_timeout ({}) and was aborted",
                crate::config::ConfigDuration::from_secs(timeout.as_secs())
            )),
            None,
        ),
    ));
    Ok(())
}

/// The AI backend reported an error.
pub(super) async fn end_backend_error<W>(
    tx: &mut W,
    run_log: &mut crate::daemon::run::RunLogGuard,
    e: String,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    run_log.metrics_mut().record_backend_error();
    send_response_split(tx, Response::Error(e.clone())).await?;
    run_log.finish(crate::daemon::run::RunState::HardFail(
        crate::daemon::run::Briefing::new(
            "chat turn",
            None,
            Vec::new(),
            Vec::new(),
            Some(format!("the AI backend reported an error: {e}")),
            None,
        ),
    ));
    Ok(())
}

/// The AI event channel closed without `Done` or `Error` more than
/// `MAX_CHANNEL_CLOSED_RETRIES` times.
pub(super) async fn end_stream_closed<W>(
    tx: &mut W,
    run_log: &mut crate::daemon::run::RunLogGuard,
    channel_closed_retries: u32,
    cause: String,
) -> Result<()>
where
    W: AsyncWrite + Unpin,
{
    run_log.metrics_mut().record_backend_error();
    log::error!(
        "AI event channel closed without Done/Error, giving up after \
         {MAX_CHANNEL_CLOSED_RETRIES} retries: {cause}"
    );
    send_response_split(
        tx,
        Response::Error(format!(
            "AI backend ended the stream without completing \
             (after {} attempts): {cause}",
            channel_closed_retries
        )),
    )
    .await?;
    run_log.finish(crate::daemon::run::RunState::HardFail(
        crate::daemon::run::Briefing::new(
            "chat turn",
            None,
            Vec::new(),
            Vec::new(),
            Some(format!(
                "the AI backend ended the stream without completing \
                 (after {channel_closed_retries} attempts): {cause}"
            )),
            None,
        ),
    ));
    Ok(())
}

#[cfg(test)]
mod client_gone_tests {
    use super::*;
    use crate::ai::AnthropicClient;
    use crate::ai::CallKind;
    use crate::ai::types::ToolCall;

    /// Two pending `run_terminal_command` calls, ids `a` and `b`.
    fn two_calls() -> Vec<PendingCall> {
        vec![
            PendingCall {
                id: "a".to_string(),
                thought_signature: None,
                kind: CallKind::Foreground {
                    cmd: "sleep 30".to_string(),
                    shell: None,
                    host: None,
                    timeout_secs: Some(60),
                    interactive: false,
                },
            },
            PendingCall {
                id: "b".to_string(),
                thought_signature: None,
                kind: CallKind::Foreground {
                    cmd: "echo hi".to_string(),
                    shell: None,
                    host: None,
                    timeout_secs: Some(60),
                    interactive: false,
                },
            },
        ]
    }

    fn gathered_a() -> Vec<ToolResult> {
        vec![ToolResult {
            tool_call_id: "a".to_string(),
            tool_name: "run_terminal_command".to_string(),
            content: "a's own output".to_string(),
        }]
    }

    #[test]
    fn client_gone_persists_the_turn_with_a_result_for_every_call() {
        let results = complete_results_for_pending_calls(&two_calls(), gathered_a());
        assert_eq!(results.len(), 2, "one result per pending call");
        assert_eq!(results[0].tool_call_id, "a", "call order preserved");
        assert_eq!(
            results[0].content, "a's own output",
            "a's gathered result is unchanged"
        );
        assert_eq!(results[1].tool_call_id, "b");
        assert!(
            results[1].content.contains("disconnected"),
            "b's synthetic result names the disconnect: {}",
            results[1].content
        );
        assert!(
            results[1].content.contains("list_shells"),
            "b's synthetic result names where the output can be found: {}",
            results[1].content
        );
    }

    #[test]
    fn with_no_gathered_results_every_call_gets_a_synthetic_one() {
        let results = complete_results_for_pending_calls(&two_calls(), Vec::new());
        assert_eq!(results.len(), 2, "one result per pending call");
        for (call, result) in two_calls().iter().zip(results.iter()) {
            assert_eq!(result.tool_call_id, call.id(), "call order preserved");
            assert!(
                result.content.contains("disconnected"),
                "every call without a result gets the disconnect text: {}",
                result.content
            );
        }
    }

    /// History `[user "do it", assistant with calls a, b]`.
    fn redirect_history() -> Vec<Message> {
        vec![
            Message {
                role: "user".to_string(),
                content: "do it".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: Some(1),
            },
            Message {
                role: "assistant".to_string(),
                content: String::new(),
                tool_calls: Some(vec![
                    ToolCall {
                        id: "a".to_string(),
                        name: "run_terminal_command".to_string(),
                        arguments: r#"{"cmd":"sleep 30"}"#.to_string(),
                        thought_signature: None,
                    },
                    ToolCall {
                        id: "b".to_string(),
                        name: "run_terminal_command".to_string(),
                        arguments: r#"{"cmd":"echo hi"}"#.to_string(),
                        thought_signature: None,
                    },
                ]),
                tool_results: None,
                turn: Some(1),
            },
        ]
    }

    #[test]
    fn a_redirect_after_a_run_tool_keeps_its_result() {
        let mut messages = redirect_history();
        redirect_history_after_user_message(
            &mut messages,
            &two_calls(),
            gathered_a(),
            "stop, do X instead".to_string(),
            2,
            None,
        );
        assert_eq!(messages.len(), 4, "assistant, results, redirect text");
        assert_eq!(
            messages[1].role, "assistant",
            "[1] is the assistant message with the tool calls"
        );
        let calls = messages[1].tool_calls.as_deref().expect("calls kept");
        assert_eq!(calls.len(), 2, "both calls stay on the assistant message");
        assert_eq!(calls[0].id, "a");
        assert_eq!(calls[1].id, "b");
        let results = messages[2].tool_results.as_deref().expect("results pushed");
        assert_eq!(results.len(), 2, "one result per pending call");
        assert_eq!(results[0].tool_call_id, "a", "call order preserved");
        assert_eq!(
            results[0].content, "a's own output",
            "a's gathered result is unchanged"
        );
        assert_eq!(results[1].tool_call_id, "b");
        assert!(
            results[1].content.contains("not run"),
            "b's synthetic result says it was not run: {}",
            results[1].content
        );
        assert!(
            results[1].content.contains("redirect"),
            "b's synthetic result names the redirect: {}",
            results[1].content
        );
        assert_eq!(messages[3].role, "user", "[3] is the redirect text");
        assert_eq!(messages[3].content, "stop, do X instead");
        assert!(messages[3].tool_calls.is_none() && messages[3].tool_results.is_none());
    }

    #[test]
    fn a_redirect_history_pairs_every_tool_use_for_anthropic() {
        let mut messages = redirect_history();
        redirect_history_after_user_message(
            &mut messages,
            &two_calls(),
            gathered_a(),
            "stop, do X instead".to_string(),
            2,
            None,
        );
        let client = AnthropicClient::new("key".to_string(), "claude-sonnet-4-5".to_string(), 1024);
        let converted = client.convert_messages(messages);
        let assistant = &converted[1];
        assert_eq!(assistant["role"], "assistant");
        let tool_use_ids: Vec<&str> = assistant["content"]
            .as_array()
            .expect("assistant content array")
            .iter()
            .filter(|b| b["type"] == "tool_use")
            .map(|b| b["id"].as_str().expect("tool_use id"))
            .collect();
        assert_eq!(
            tool_use_ids,
            vec!["a", "b"],
            "the assistant message carries both tool_use blocks"
        );
        let results_msg = &converted[2];
        assert_eq!(results_msg["role"], "user");
        let blocks = results_msg["content"].as_array().expect("results array");
        let tool_result_ids: Vec<&str> = blocks
            .iter()
            .filter(|b| b["type"] == "tool_result")
            .map(|b| b["tool_use_id"].as_str().expect("tool_use_id"))
            .collect();
        assert_eq!(
            tool_result_ids.len(),
            tool_use_ids.len(),
            "one tool_result per tool_use"
        );
        for id in &tool_use_ids {
            assert_eq!(
                tool_result_ids.iter().filter(|r| *r == id).count(),
                1,
                "tool_use {id} appears exactly once as a tool_use_id"
            );
        }
        let first_text = blocks
            .iter()
            .position(|b| b["type"] == "text")
            .unwrap_or(blocks.len());
        assert!(
            blocks
                .iter()
                .take(first_text)
                .all(|b| b["type"] == "tool_result"),
            "every tool_result block comes before any text: {blocks:?}"
        );
    }

    #[test]
    fn a_redirect_before_any_tool_ran_replaces_the_call() {
        let mut messages = redirect_history();
        redirect_history_after_user_message(
            &mut messages,
            &two_calls(),
            Vec::new(),
            "stop, do X instead".to_string(),
            2,
            None,
        );
        assert_eq!(messages.len(), 2, "nothing gathered: the chain is omitted");
        assert_eq!(messages[0].content, "do it");
        assert_eq!(messages[1].role, "user");
        assert_eq!(messages[1].content, "stop, do X instead");
        assert!(
            messages.iter().all(|m| m.tool_calls.is_none()),
            "no tool calls remain"
        );
        assert!(
            messages.iter().all(|m| m.tool_results.is_none()),
            "no tool results remain"
        );
    }
}
