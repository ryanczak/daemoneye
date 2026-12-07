use crate::ai::Message;
use crate::ai::filter::mask_sensitive;
use crate::config::{Config, load_named_prompt};
use crate::cost::CostAttribution;
use crate::daemon::prompt::PromptCtx;
use crate::daemon::session::*;
use crate::daemon::stream;
use crate::daemon::utils::*;
use crate::ipc::Response;
use anyhow::Result;
use tokio::io::{AsyncBufRead, AsyncWrite};

#[path = "ask_helpers.rs"]
mod helpers;
use helpers::*;

// ── Ask handler ──────────────────────────────────────────────────────────────

#[derive(Clone)]
pub(super) struct AskRequest {
    pub query: String,
    pub session_id: Option<String>,
    pub prompt_override: Option<String>,
    pub chat_width: Option<usize>,
}

pub(super) struct AskContext<'a> {
    pub state: &'a std::sync::Arc<crate::daemon::state::DaemonState>,
    pub config: &'a Config,
}

pub(super) async fn handle_ask<W, R>(
    req: AskRequest,
    ctx: AskContext<'_>,
    tx: &mut W,
    rx: &mut R,
) -> Result<()>
where
    W: AsyncWrite + Unpin + Send,
    R: AsyncBufRead + Unpin + Send,
{
    let AskContext { state, config } = ctx;
    let sessions = &state.sessions;

    let AskSessionState {
        mut messages,
        session_cost_usd,
        has_untracked_cost,
        session_active_model,
        effective_prompt_tokens,
        session_token_scale,
        inbox_guard,
    } = upsert_ask_session_and_load_state(req.session_id.as_ref(), sessions);
    let _inbox_guard = inbox_guard;

    let compaction = apply_turn_compaction_ladder(
        &mut messages,
        req.session_id.as_ref(),
        sessions,
        config,
        session_active_model.as_deref(),
        effective_prompt_tokens,
        session_token_scale,
        &state.spend,
    )
    .await;

    let is_first_turn = messages.is_empty();

    let this_turn_count = req
        .session_id
        .as_ref()
        .map(|id| {
            with_sessions(sessions, |store| {
                if let Some(entry) = store.get_mut(id) {
                    entry.history.turn_count += 1;
                    entry.history.turn_count
                } else {
                    1
                }
            })
        })
        .unwrap_or(1);

    let is_ghost_session = req
        .session_id
        .as_ref()
        .and_then(|id| with_sessions(sessions, |store| store.get(id).map(|e| e.is_ghost())))
        .unwrap_or(false);
    if !is_ghost_session
        && let Some(turn_limit) = crate::config::LimitsConfig::cap_usize(config.limits.max_turns)
        && this_turn_count > turn_limit
    {
        send_response_split(
            tx,
            Response::Error(format!(
                "Session turn limit ({turn_limit}) reached. \
                 Start a new session to continue."
            )),
        )
        .await?;
        return Ok(());
    }

    let history_count = messages.len();
    let AssembledAskPrompts {
        user_prompt,
        sys_prompt,
        is_ghost_session,
        cost_attribution,
    } = match assemble_ask_prompts_off_runtime(
        &req,
        sessions,
        config,
        state.shells.clone(),
        is_first_turn,
        is_ghost_session,
        effective_prompt_tokens,
        history_count,
        this_turn_count,
    )
    .await
    {
        Ok(prompts) => prompts,
        Err(e) => {
            send_response_split(tx, Response::Error(e.to_string())).await?;
            return Ok(());
        }
    };

    messages.push(Message {
        role: "user".to_string(),
        content: user_prompt,
        tool_calls: None,
        tool_results: None,
        turn: Some(this_turn_count),
    });

    send_pre_turn_session_notices(
        tx,
        req.session_id.as_ref(),
        sessions,
        history_count,
        this_turn_count,
        session_cost_usd,
        has_untracked_cost,
        &compaction,
    )
    .await?;

    let restart_session = req.session_id.clone();
    let ctx = stream::ConversationLoopCtx {
        session_id: req.session_id,
        messages,
        sys_prompt,
        session_active_model,
        is_ghost_session,
        this_turn_count,
        post_trim_len: compaction.post_trim_len,
        needs_compaction: compaction.needs_compaction,
        wants_background_compaction: compaction.wants_background_compaction,
        config,
        state: state.clone(),
        cost_attribution,
    };
    let result = stream::run_conversation_loop(ctx, tx, rx).await;
    // Only now, with the loop returned and its run guards gone: started
    // inside the turn, the restart would wait on the asking turn and refuse.
    restart_after_turn(state, restart_session.as_deref());
    result
}

/// Start the restart `restart_daemon` recorded for this session, if any,
/// in its own task (`daemon::restart::after_turn_restart`).
fn restart_after_turn(
    state: &std::sync::Arc<crate::daemon::state::DaemonState>,
    session_id: Option<&str>,
) {
    let Some(cancel_running) = take_restart_intent(&state.sessions, session_id) else {
        return;
    };
    let state = state.clone();
    tokio::spawn(async move {
        let _ = crate::daemon::restart::after_turn_restart(
            &state.runs,
            &state.presence,
            cancel_running,
            crate::daemon::restart::RUN_WAIT,
        )
        .await;
    });
}

/// Take the restart intent `restart_daemon` recorded for `session_id`,
/// leaving none behind, so one approval restarts at most once.
fn take_restart_intent(sessions: &SessionStore, session_id: Option<&str>) -> Option<bool> {
    let sid = session_id?;
    with_sessions(sessions, |store| {
        store.get_mut(sid).and_then(|e| e.pending_restart.take())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_restart_intent_is_taken_once() {
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            let mut entry = SessionEntry::new_interactive();
            entry.pending_restart = Some(true);
            store.insert("s1".to_string(), entry);
        });
        assert_eq!(take_restart_intent(&sessions, None), None);
        assert_eq!(take_restart_intent(&sessions, Some("other")), None);
        assert_eq!(take_restart_intent(&sessions, Some("s1")), Some(true));
        assert_eq!(
            take_restart_intent(&sessions, Some("s1")),
            None,
            "the intent is gone once taken"
        );
    }
}
