//! The script, runbook and agent tools through the one gate (M51 05b2):
//! `write_script`, `write_runbook`, `create_agent` and the three deletes
//! each build one [`GateCall`] here and ask [`run_gate`]. Ghosts never reach
//! here: each tool refuses a ghost ahead of the gate.

use super::super::ToolCallOutcome;
use crate::daemon::approval::ask::{GateCall, GateOutcome, run_gate};
use crate::daemon::approval::gate::{Gate, GateRequest};
use crate::daemon::executor::client::ToolClient;
use crate::daemon::executor::command_gate::approvals_config;
use crate::daemon::session::SessionStore;

/// Who is asking: the tool call id, its chat session, and whether a person
/// can answer this turn.
#[derive(Clone, Copy)]
pub(in crate::daemon::executor) struct Asker<'a> {
    pub id: &'a str,
    pub session_id: Option<&'a str>,
    pub human: bool,
}

/// One artifact call's gate request and panel. `scope` is what a session
/// grant is keyed on: the name for a writer, the category for a delete;
/// `name` is the artifact the call writes or removes.
pub(in crate::daemon::executor) fn gate_call(
    who: Asker<'_>,
    tool: &str,
    gate: Gate,
    scope: &str,
    title: &str,
    name: &str,
    where_label: String,
) -> GateCall {
    GateCall {
        id: who.id.to_string(),
        tool: tool.to_string(),
        session_id: who.session_id.map(str::to_string),
        request: GateRequest {
            scope: Some(scope.to_string()),
            ..GateRequest::new(gate)
        },
        title: title.to_string(),
        where_label: Some(where_label),
        lines: Vec::new(),
        diff: None,
        subject: name.to_string(),
        human: who.human,
    }
}

/// Ask the gate. `Ok(())` runs the call; `Err` is the outcome to return
/// instead — the refusal text, or the user's redirect message.
pub(in crate::daemon::executor) async fn ask<C: ToolClient>(
    call: &GateCall,
    sessions: &SessionStore,
    client: &mut C,
) -> anyhow::Result<Result<(), ToolCallOutcome>> {
    Ok(
        match run_gate(&approvals_config(), sessions, call, client).await? {
            GateOutcome::Approved(_) => Ok(()),
            GateOutcome::Refused(text) => Err(ToolCallOutcome::Result(text)),
            GateOutcome::Redirect(text) => Err(ToolCallOutcome::UserMessage(text)),
        },
    )
}

/// Ask the gate and bump the file-edit counters on the answer — the same
/// counting the pre-M51 `EditFileResponse` reader did for the panel this
/// replaces.
pub(in crate::daemon::executor) async fn ask_counted<C: ToolClient>(
    call: &GateCall,
    sessions: &SessionStore,
    client: &mut C,
) -> anyhow::Result<Result<(), ToolCallOutcome>> {
    let outcome = ask(call, sessions, client).await?;
    match &outcome {
        Ok(()) => crate::daemon::stats::inc_file_edits_approved(),
        Err(_) => crate::daemon::stats::inc_file_edits_denied(),
    }
    Ok(outcome)
}

/// A writer's diff: the existing text → the new text (empty → new for a
/// new file); `None` when nothing changes.
pub(in crate::daemon::executor) fn writer_diff(
    label: &str,
    old: Option<&str>,
    new: &str,
) -> Option<String> {
    let old = old.unwrap_or("");
    if old == new {
        return None;
    }
    Some(
        similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header(label, label)
            .to_string(),
    )
}
