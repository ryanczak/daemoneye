use crate::ai::Message;
use crate::ai::filter::mask_sensitive;
use crate::config::Config;
use crate::cost::CostAttribution;
use crate::daemon::auto_turn::{TurnDecision, count_ask_turn, refusal_message};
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

#[path = "ask_skill.rs"]
mod skill;
use skill::{AskSkillOutcome, resolve_ask_skill};

// ── Ask handler ──────────────────────────────────────────────────────────────

#[derive(Clone)]
pub(super) struct AskRequest {
    /// The user message this turn runs with: the typed query, or (for a
    /// `/skill` invocation) the activation text the resolver injected.
    pub effective_query: String,
    pub session_id: Option<String>,
    pub prompt_override: Option<String>,
    pub chat_width: Option<usize>,
    pub skill: Option<crate::ipc::SkillInvocation>,
    /// The turn is automatic: a wake the daemon sent after a background
    /// task finished, submitted by the client (M48 phase 10a). An older
    /// client leaves it false, which reads as a typed turn.
    pub auto: bool,
    /// The turn has no human attached (`daemoneye ask --raw`): the gate
    /// never prompts, an ask becomes the no-human refusal. An older
    /// client leaves it false, which reads as attended.
    pub unattended: bool,
}

impl AskRequest {
    /// The ask a `Request::Ask` carries, as the handler runs it; `None`
    /// for any other request.
    pub(super) fn from_request(request: crate::ipc::Request) -> Option<Self> {
        let crate::ipc::Request::Ask {
            query,
            session_id,
            prompt,
            chat_width,
            skill,
            auto,
            unattended,
            ..
        } = request
        else {
            return None;
        };
        Some(Self {
            effective_query: query,
            session_id,
            prompt_override: prompt,
            chat_width,
            skill,
            auto,
            unattended,
        })
    }

    /// Whether a human is attached to the turn this request opens: false
    /// only for an unattended (`ask --raw`) request.
    pub(super) fn human(&self) -> bool {
        !self.unattended
    }
}

pub(super) struct AskContext<'a> {
    pub state: &'a std::sync::Arc<crate::daemon::state::DaemonState>,
    pub config: &'a Config,
}

/// Whether an interactive session has passed its configured turn cap. A
/// ghost's budget is enforced in the loop, not here.
fn is_over_turn_limit(is_ghost: bool, this_turn_count: usize, config: &Config) -> bool {
    !is_ghost
        && crate::config::LimitsConfig::cap_usize(config.limits.max_turns)
            .is_some_and(|turn_limit| this_turn_count > turn_limit)
}

/// Resolve `req.skill`, when the request carries one: `Some` outcome means
/// the caller handles the refusal or takes the injected query.
fn resolve_skill_outcome(req: &AskRequest, sessions: &SessionStore) -> Option<AskSkillOutcome> {
    req.skill
        .as_ref()
        .map(|invocation| resolve_ask_skill(invocation, req.session_id.as_deref(), sessions))
}

/// Bump the session's turn count for one incoming ask and return it (1
/// when the session is not in the store).
fn bump_turn_count(sessions: &SessionStore, session_id: &str) -> usize {
    with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.turn_count += 1;
            entry.history.turn_count
        } else {
            1
        }
    })
}

/// The cap the counter decision applies, read at run time so a live
/// `[chat] max_auto_turns` change lands on the next turn.
fn auto_turn_cap() -> u32 {
    crate::config::current().chat.max_auto_turns
}

/// The turn-limit refusal: the cap the config names, with the remedy.
async fn send_turn_limit_error<W>(tx: &mut W, config: &crate::config::Config) -> anyhow::Result<()>
where
    W: tokio::io::AsyncWrite + Unpin,
{
    send_response_split(
        tx,
        Response::Error(format!(
            "Session turn limit ({}) reached. Start a new session to continue.",
            crate::config::LimitsConfig::cap_usize(config.limits.max_turns).unwrap_or_default()
        )),
    )
    .await
}

pub(super) async fn handle_ask<W, R>(
    mut req: AskRequest,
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

    // A `/skill` invocation is resolved before any session state is touched:
    // every refusal must leave the session unchanged (no upsert, no turn).
    if let Some(outcome) = resolve_skill_outcome(&req, sessions) {
        match outcome {
            AskSkillOutcome::Refusal(reason) => {
                send_response_split(tx, Response::Error(reason)).await?;
                return Ok(());
            }
            AskSkillOutcome::Injected(text) => req.effective_query = text,
        }
    }

    // A capped auto turn is refused before any state is touched too: no
    // upsert, no compaction, no model call (M48 10a, bug-10a-2).
    if let Some(id) = req.session_id.as_deref()
        && count_ask_turn(sessions, id, req.auto, auto_turn_cap()) == TurnDecision::Refuse
    {
        send_response_split(tx, Response::Error(refusal_message())).await?;
        return Ok(());
    }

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
        .map(|id| bump_turn_count(sessions, id))
        .unwrap_or(1);

    let is_ghost_session = req
        .session_id
        .as_ref()
        .and_then(|id| with_sessions(sessions, |store| store.get(id).map(|e| e.is_ghost())))
        .unwrap_or(false);
    if is_over_turn_limit(is_ghost_session, this_turn_count, config) {
        send_turn_limit_error(tx, config).await?;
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
        state.mcp.snapshot(),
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
        human: req.human(),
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
    push_after_turn(state, restart_session.as_deref());
    // Only now, with the loop returned and its run guards gone: started
    // inside the turn, the restart would wait on the asking turn and refuse.
    restart_after_turn(state, restart_session.as_deref());
    result
}

/// Push the session's approval state (M51 07c): a prompt answer may have
/// recorded a grant, so the bar redraws from the fresh state.
fn push_after_turn(
    state: &std::sync::Arc<crate::daemon::state::DaemonState>,
    session_id: Option<&str>,
) {
    if let Some(id) = session_id {
        crate::daemon::server::approvals::push_approval_state(state, id);
    }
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

    fn wire_ask(unattended: bool) -> crate::ipc::Request {
        crate::ipc::Request::Ask {
            query: "q".to_string(),
            session_id: Some("s1".to_string()),
            prompt: None,
            chat_width: None,
            skill: None,
            protocol: crate::ipc::PROTOCOL_VERSION,
            auto: false,
            unattended,
        }
    }

    #[test]
    fn an_unattended_request_makes_a_turn_without_a_human() {
        let raw = AskRequest::from_request(wire_ask(true)).expect("an Ask request");
        assert!(raw.unattended, "the wire flag reaches the handler");
        assert!(
            !raw.human(),
            "an unattended request opens a turn with no human"
        );

        let chat = AskRequest::from_request(wire_ask(false)).expect("an Ask request");
        assert!(
            chat.human(),
            "an attended request opens a turn with a human"
        );
        assert_eq!(chat.session_id.as_deref(), Some("s1"));
        assert_eq!(chat.effective_query, "q");

        assert!(
            AskRequest::from_request(crate::ipc::Request::Ping).is_none(),
            "only an Ask request is an ask"
        );
    }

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
