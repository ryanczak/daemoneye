//! The `top` chats panel's daemon side (M52 09b1): `build_top_state` turns
//! the daemon's live state into one `ChatRow` per interactive session,
//! newest first, plus the run ids in flight. Read-only; the client turns
//! each row into a `StatusModel` (phase 09c draws them).

use crate::config::Config;
use crate::daemon::approval::view::approval_state;
use crate::daemon::counters::counters_for_session;
use crate::daemon::run::RunRegistry;
use crate::daemon::session::{PresenceRegistry, SessionEntry, SessionStore, with_sessions};
use crate::daemon::utils::send_response_split;
use crate::ipc::{ChatRow, TopState};
use crate::metrics as stats;
use crate::shell::ShellRegistry;
use anyhow::Result;

/// What one session contributes to its row, copied out under the session
/// lock: everything `build_top_state` reads from the entry itself.
struct SessionFacts {
    session: String,
    model_override: Option<String>,
    turn: usize,
    name: Option<String>,
    prompt_tokens: u32,
    cost_usd: f64,
    has_untracked: bool,
    started_unix: u64,
    approvals: crate::ipc::ApprovalState,
}

/// `Request::TopState` — the daemon's live chat rows and the runs in
/// flight, for `top` (M52 09b1). The build runs in `spawn_blocking` the way
/// `handle_status`'s does, and answers with one `Response::TopState`.
pub(super) async fn handle_top_state<W>(
    tx: &mut W,
    state: &crate::daemon::DaemonState,
    config: &Config,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    let built = tokio::task::spawn_blocking({
        let sessions = state.sessions.clone();
        let shells = state.shells.clone();
        let runs = state.runs.clone();
        let presence = state.presence.clone();
        let config = config.clone();
        move || build_top_state(&sessions, &shells, &runs, &presence, &config)
    })
    .await;
    let response = match built {
        Ok(top_state) => crate::ipc::Response::TopState(top_state),
        Err(e) => crate::ipc::Response::Error(format!("top state failed: {e}")),
    };
    send_response_split(tx, response).await?;
    Ok(())
}

/// Build the daemon's live chat snapshot: the interactive sessions only (a
/// ghost is never a row), newest first, plus the run registry's in-flight
/// run ids. Pure over its inputs.
///
/// The session lock is never held while the shell or presence registry is
/// read: the session facts are copied out first, then the per-session shell
/// counters and the presence counts are taken from the registries.
pub fn build_top_state(
    sessions: &SessionStore,
    shells: &ShellRegistry,
    runs: &RunRegistry,
    presence: &PresenceRegistry,
    config: &Config,
) -> TopState {
    let mut facts: Vec<SessionFacts> = with_sessions(sessions, |store| {
        store
            .iter()
            .filter(|(_, entry)| !entry.is_ghost())
            .map(|(id, entry)| session_facts(id, entry, config))
            .collect()
    });
    facts.sort_by_key(|f| std::cmp::Reverse(f.started_unix));

    let ghost_count = stats::get_ghosts_active() as u32;
    // One snapshot of the runs in flight serves both the rows' `busy` and
    // `in_flight_runs`, so the two never disagree about a run that ends
    // between two reads.
    let in_flight = runs.in_flight();
    let busy_sessions: Vec<String> = in_flight
        .iter()
        .filter_map(|run| run.session.clone())
        .collect();

    let chats = facts
        .into_iter()
        .map(|f| {
            let counters = counters_for_session(shells, &f.session, ghost_count);
            let entry = config.resolve_model(f.model_override.as_deref());
            ChatRow {
                busy: busy_sessions.contains(&f.session),
                attached: presence.count(&f.session) > 0,
                session: f.session,
                name: f.name,
                model: entry.model.clone(),
                turn: f.turn,
                prompt_tokens: f.prompt_tokens,
                context_window: entry.context_window(),
                cost_usd: f.cost_usd,
                has_untracked: f.has_untracked,
                started_unix: f.started_unix,
                shells: counters.shells,
                background: counters.background,
                sandboxes: counters.sandboxes,
                approvals: f.approvals,
            }
        })
        .collect();

    TopState {
        chats,
        in_flight_runs: in_flight_run_ids(&in_flight),
    }
}

/// Every run the daemon is still running: the run logs it holds open (any
/// kind, `wait: false` commands and scheduled jobs included) and the runs
/// with a cancel handle, sorted and without repeats. `top` calls a running
/// run missing from this list dead (09b2).
fn in_flight_run_ids(in_flight: &[crate::daemon::run::InFlightRun]) -> Vec<String> {
    let mut ids: std::collections::BTreeSet<String> =
        crate::daemon::run::open_run_logs().into_iter().collect();
    ids.extend(in_flight.iter().map(|run| run.run_id.as_str().to_string()));
    ids.into_iter().collect()
}

fn session_facts(id: &str, entry: &SessionEntry, config: &Config) -> SessionFacts {
    SessionFacts {
        session: id.to_string(),
        model_override: entry.active_model.clone(),
        turn: entry.history.turn_count,
        name: entry.persistence.saved_name.clone(),
        prompt_tokens: entry.ledger.last_prompt_tokens,
        cost_usd: entry.ledger.cost_usd,
        has_untracked: entry.ledger.has_untracked_cost,
        started_unix: entry.persistence.started_at.timestamp().max(0) as u64,
        approvals: approval_state(&config.approvals, &entry.approvals),
    }
}

#[cfg(test)]
#[path = "top_tests.rs"]
mod tests;
