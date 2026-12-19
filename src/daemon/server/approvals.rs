//! The `/approvals` handler (M51 07a): `Request::Approvals` runs the
//! command interpreter on one session's `SessionGrants`, under the session
//! store's lock, against the running config's `[approvals]`.

use anyhow::Result;

use crate::daemon::approval::command::run_approvals_command;
use crate::daemon::state::DaemonState;
use crate::daemon::utils::send_response_split;
use crate::ipc::Response;

/// Build the session's current approval view and push it to the session's
/// presence connections (M51 07c). An unknown session or a ghost id pushes
/// nothing.
pub(crate) fn push_approval_state(state: &crate::daemon::state::DaemonState, session_id: &str) {
    if crate::daemon::is_ghost_session_id(session_id) {
        return;
    }
    let cfg = crate::config::current();
    // Built under the session lock, pushed after it is released. A session
    // the store does not hold gets nothing: a default state would draw as
    // gated commands on a client that never asked for it.
    let view = crate::daemon::session::with_sessions(&state.sessions, |store| {
        store.get(session_id).map(|entry| {
            crate::daemon::approval::view::approval_state(&cfg.approvals, &entry.approvals)
        })
    });
    let Some(view) = view else {
        return;
    };
    crate::daemon::counters::presence_push_to_session(
        &state.presence,
        session_id,
        &Response::ApprovalState { state: view },
    );
}

pub(super) async fn handle_approvals<W>(
    tx: &mut W,
    state: &DaemonState,
    session_id: &str,
    args: &str,
) -> Result<()>
where
    W: tokio::io::AsyncWriteExt + Unpin,
{
    if crate::daemon::is_ghost_session_id(session_id) {
        let reply = Response::Approvals {
            lines: vec![format!(
                "Error: {session_id} is a Ghost Shell session — /approvals acts on a chat session"
            )],
            state: crate::ipc::ApprovalState::default(),
        };
        return send_response_split(tx, reply).await;
    }

    let (lines, approval_state) = {
        let cfg = crate::config::current();
        let sessions = state.sessions.clone();
        let session_id = session_id.to_string();
        let args = args.to_string();
        tokio::task::spawn_blocking(move || {
            crate::daemon::session::with_sessions(&sessions, |store| {
                match store.get_mut(&session_id) {
                    None => (
                        vec!["Error: no such session".to_string()],
                        crate::ipc::ApprovalState::default(),
                    ),
                    Some(entry) => {
                        let outcome =
                            run_approvals_command(&cfg.approvals, &mut entry.approvals, &args);
                        let state = crate::daemon::approval::view::approval_state(
                            &cfg.approvals,
                            &entry.approvals,
                        );
                        (outcome.lines, state)
                    }
                }
            })
        })
        .await
        .unwrap_or_else(|e| {
            (
                vec![format!("Error: {e}")],
                crate::ipc::ApprovalState::default(),
            )
        })
    };

    send_response_split(
        tx,
        Response::Approvals {
            lines,
            state: approval_state,
        },
    )
    .await?;
    push_approval_state(state, session_id);
    Ok(())
}

#[cfg(test)]
#[path = "approvals_tests.rs"]
mod tests;
