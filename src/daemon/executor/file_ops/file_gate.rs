//! `edit_file` through the one gate (M51 05b1). Builds a [`GateCall`] for
//! one file operation — edit, create, delete, copy; local or `host`, with
//! or without `sudo` — and asks [`run_gate`]. Ghosts never reach here: the
//! `~/.daemoneye` and ghost refusals run ahead of the gate.

use super::super::ToolCallOutcome;
use crate::daemon::approval::ask::{GateCall, GateOutcome, run_gate};
use crate::daemon::approval::gate::{Gate, GateRequest};
use crate::daemon::executor::client::ToolClient;
use crate::daemon::executor::command_gate::approvals_config;
use crate::daemon::session::SessionStore;

/// Where a call applies, as the gate keys the grant and the panel names it:
/// the path, or `"<host>:<path>"` on a named host so a grant on one host
/// never covers another.
fn scope_for(host: &crate::host::HostId, path: &str) -> String {
    match host {
        crate::host::HostId::Local => path.to_string(),
        crate::host::HostId::Named(name) => format!("{name}:{path}"),
    }
}

/// A unified diff of the two texts, in the shape the config editor's panel
/// shows: unified, three lines of context, headers naming the file.
fn render_diff(path: &str, old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }
    Some(
        similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header(path, path)
            .to_string(),
    )
}

/// The diff for an edit: the unified diff of `old_string` → `new_string`.
pub(super) fn edit_diff(path: &str, old_string: &str, new_string: &str) -> Option<String> {
    render_diff(path, old_string, new_string)
}

/// The diff for a create: the unified diff of the empty text → `content`.
pub(super) fn create_diff(path: &str, content: &str) -> Option<String> {
    render_diff(path, "", content)
}

/// The one panel a file operation shows: what happens to which file, the
/// facts a person needs (the copy's source and destination, the sudo fact)
/// and, for an edit or a create, the diff.
pub(super) struct FileOpPanel {
    pub title: &'static str,
    /// The file the call writes — the grant's scope and the panel's
    /// where-label. A copy's destination, not its source.
    pub path: String,
    pub lines: Vec<String>,
    pub diff: Option<String>,
}

/// Build the panel for one file operation. `path` is the file the call
/// writes; `transfer` is the copy's `(source, destination)` pair, shown as
/// one line; a sudo call adds its root line.
pub(super) fn file_op_panel(
    _host: &crate::host::HostId,
    title: &'static str,
    path: &str,
    transfer: Option<(&str, &str)>,
    sudo: bool,
    diff: Option<String>,
) -> FileOpPanel {
    let mut lines = Vec::new();
    if let Some((src, dst)) = transfer {
        lines.push(format!("{src} → {dst}"));
    }
    if sudo {
        lines.push("as root via sudo".to_string());
    }
    FileOpPanel {
        title,
        path: path.to_string(),
        lines,
        diff,
    }
}

/// Ask the one gate about one file operation and map the outcome to the
/// tool's result, bumping the same counters `await_edit_file_response`
/// bumps today. `session_id` ties the call — and any `Session` grant — to
/// the chat session; `human` is the turn's no-human signal.
#[allow(clippy::too_many_arguments)] // 8 params: the one gate call's facts, each named by the phase spec
pub(super) async fn ask_file_gate<C: ToolClient>(
    id: &str,
    session_id: Option<&str>,
    host: &crate::host::HostId,
    sudo: bool,
    panel: FileOpPanel,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<Result<(), ToolCallOutcome>> {
    let gate = if sudo {
        Gate::SudoFileEdits
    } else {
        Gate::FileEdits
    };
    let scope = (!sudo).then(|| scope_for(host, &panel.path));
    let call = GateCall {
        id: id.to_string(),
        tool: "edit_file".to_string(),
        session_id: session_id.map(str::to_string),
        request: GateRequest {
            gate,
            scope,
            command: None,
            key_paths: Vec::new(),
        },
        title: panel.title.to_string(),
        where_label: Some(scope_for(host, &panel.path)),
        lines: panel.lines,
        diff: panel.diff,
        subject: panel.path,
        human,
    };
    match run_gate(&approvals_config(), sessions, &call, client).await? {
        GateOutcome::Approved(_) => {
            crate::daemon::stats::inc_file_edits_approved();
            Ok(Ok(()))
        }
        GateOutcome::Refused(text) => {
            crate::daemon::stats::inc_file_edits_denied();
            Ok(Err(ToolCallOutcome::Result(text)))
        }
        GateOutcome::Redirect(text) => {
            crate::daemon::stats::inc_file_edits_denied();
            Ok(Err(ToolCallOutcome::UserMessage(text)))
        }
    }
}

#[cfg(test)]
#[path = "file_gate_tests.rs"]
mod tests;
