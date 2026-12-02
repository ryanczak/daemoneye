//! `do_ghost_turn`, the ghost run's turn loop: the model call, the tool
//! calls, the wrap-up turn and the completion bookkeeping. A child module
//! of `src/daemon/ghost.rs`.

use super::*;

#[path = "turn_helpers.rs"]
mod helpers;
#[cfg(test)]
pub(super) use helpers::ghost_event_to_pending_call;
#[cfg(test)]
pub(crate) use helpers::persist_ghost_turn_message;
use helpers::*;

pub(super) async fn do_ghost_turn(
    session_id: &str,
    state: &std::sync::Arc<crate::daemon::state::DaemonState>,
    config: &Config,
    run_id: &RunId,
    cancel: &crate::daemon::run::RunCancelSignal,
    outcome: &mut GhostLoopOutcome,
    metrics: &mut RunMetrics,
) -> Result<()> {
    let sessions = &state.sessions;
    let Some((ghost_config, ghost_active_model)) = with_sessions(sessions, |store| {
        let entry = store.get(session_id)?;
        let g = entry.as_ghost()?;
        Some((g.config.clone(), entry.active_model.clone()))
    }) else {
        anyhow::bail!("Ghost Shell '{}' not found", session_id);
    };

    let prompt::GhostPrompt {
        system,
        max_ghost_turns,
        steps,
    } = tokio::task::spawn_blocking({
        let session_id = session_id.to_string();
        let sessions = sessions.clone();
        let config = config.clone();
        move || prompt::build_ghost_prompt(&session_id, &sessions, &config)
    })
    .await
    .map_err(|e| anyhow::anyhow!("ghost session {session_id}: prompt build failed: {e}"))?;

    let model_entry = config.resolve_model(ghost_active_model.as_deref());
    metrics.set_model(model_entry.provider.clone(), model_entry.model.clone());
    let used_model = config.resolve_model_key(ghost_active_model.as_deref());
    if let Some(warning) =
        helpers::model_fallback_warning(session_id, ghost_active_model.as_deref(), used_model)
    {
        log::warn!("{warning}");
    }
    log::info!("Ghost Shell {}: using model '{}'", session_id, used_model);
    let client: Arc<Box<dyn crate::ai::AiClient>> = Arc::new(make_client(
        &model_entry.provider,
        model_entry.resolve_api_key(),
        model_entry.model.clone(),
        model_entry.effective_base_url(),
        model_entry.effective_max_tokens(),
    ));

    let mut turn = 0usize;
    let mut wrap_up_turn = false;
    loop {
        if !prepare_ghost_turn_step(
            &state.runs,
            session_id,
            sessions,
            config,
            &state.spend,
            run_id,
            cancel,
            max_ghost_turns,
            &mut turn,
            &mut wrap_up_turn,
            outcome,
            metrics,
        )
        .await
        {
            break;
        }

        let Some((chat_messages, loaded_tools)) = load_and_compact_ghost_messages(
            session_id,
            sessions,
            model_entry.context_window(),
            config,
        ) else {
            break;
        };

        let (task, mut ai_rx) = spawn_ghost_chat(
            Arc::clone(&client),
            system.clone(),
            chat_messages,
            crate::ai::ToolSelection {
                loaded: loaded_tools,
                dynamic: state
                    .mcp
                    .catalog()
                    .allowed_for_ghost(ghost_config.tool_policy.as_ref()),
            },
        );

        let stream_end = collect_ghost_stream_turn(
            session_id,
            turn,
            &mut ai_rx,
            task,
            cancel,
            sessions,
            &ghost_config,
            model_entry,
            run_id,
            metrics,
            &state.spend,
        )
        .await?;
        let (assistant_content, pending_calls) = match stream_end {
            GhostStreamEnd::Finished { content, calls } => (content, calls),
            // A cancel is not an error: `ghost_terminal_state` would record
            // an `Err` as `Failed`, ahead of `cancelled`.
            GhostStreamEnd::Cancelled => {
                outcome.cancelled = true;
                break;
            }
        };

        log_ghost_tool_batch(session_id, turn, &pending_calls);
        let tool_results =
            execute_ghost_tool_batch(session_id, turn, &pending_calls, state, config, metrics)
                .await?;

        persist_ghost_turn_message(
            session_id,
            sessions,
            assistant_content,
            &pending_calls,
            tool_results,
            turn,
        );

        if pending_calls.is_empty() {
            if maybe_nudge_uncovered_steps(session_id, sessions, steps.len(), turn) {
                continue;
            }
            break;
        }
    }

    finish_ghost_turn_loop(
        session_id,
        turn,
        &ghost_config,
        sessions,
        config,
        &state.spend,
    )
    .await;
    Ok(())
}
