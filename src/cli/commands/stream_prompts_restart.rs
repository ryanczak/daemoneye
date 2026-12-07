//! The daemon restart prompt (M46 08f1): the chat client answers
//! `Response::RestartPrompt` — name the keys the restart applies and the
//! ghost runs it cancels, and offer yes or no only. There is no session
//! approval: the user is asked every time.

use super::prompts::read_approval_input;
use super::*;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use tokio::net::unix::OwnedWriteHalf;

/// The answer line. No `[A]pprove`: a restart is never session-approved.
const RESTART_PROMPT: &str = "  Restart the daemon? [Y]es  [N]o  › ";

/// The panel's header and body, before the answer line. The tests pin what
/// it names; keep the wording stable.
pub(super) fn restart_prompt_lines(
    restart_required: &[String],
    cancel_runs: &[String],
) -> Vec<String> {
    let mut lines = vec!["\n  ⟳ AI wants to restart the daemon\n".to_string()];
    if restart_required.is_empty() {
        lines.push("  no keys are waiting; the daemon restarts as is\n".to_string());
    } else {
        lines.push("  the restart applies:\n".to_string());
        lines.extend(restart_required.iter().map(|k| format!("    {k}\n")));
    }
    if !cancel_runs.is_empty() {
        lines.push("  ⚠ these ghost runs are cancelled first:\n".to_string());
        lines.extend(cancel_runs.iter().map(|r| format!("    {r}\n")));
    }
    lines.push("  the chat reconnects by itself after the restart\n".to_string());
    lines
}

/// Only `y` / `yes` approve; everything else, `a` included, is a no.
fn restart_approved(input: &str) -> bool {
    matches!(input.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Show the panel, read one answer and send `Request::RestartResponse`.
pub(super) async fn handle_restart_prompt(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    sb: &mut crate::cli::status_bar::StatusModel,
    status: &crate::cli::program_status_emit::Emitter,
) -> anyhow::Result<()> {
    let Response::RestartPrompt {
        id,
        restart_required,
        cancel_runs,
    } = msg
    else {
        return Ok(());
    };
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.prompt_opened();
    for line in restart_prompt_lines(&restart_required, &cancel_runs) {
        let _ = renderer.commit(&line);
    }
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let approved = match read_approval_input(renderer, stdin, RESTART_PROMPT, sb, deadline).await {
        Some(input) => restart_approved(&input),
        None => {
            let _ = renderer.commit("  ⏱ approval timed out — the daemon was not restarted\n");
            false
        }
    };
    let _ = renderer.commit(if approved {
        "  ✓ approved — the daemon restarts after this answer\n"
    } else {
        "  ✗ not restarted\n"
    });
    super::super::ipc_client::send_request(tx, Request::RestartResponse { id, approved }).await?;
    status.reply();
    sb.prompt_answered();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_panel_names_each_waiting_key_and_each_run_to_cancel() {
        let keys = vec!["sandbox.enabled".to_string(), "webhook.port".to_string()];
        let runs = vec!["r-1 (ghost-a)".to_string()];
        let lines = restart_prompt_lines(&keys, &runs);
        assert!(lines[0].contains("restart the daemon"), "{lines:?}");
        for wanted in [
            "    sandbox.enabled\n",
            "    webhook.port\n",
            "    r-1 (ghost-a)\n",
        ] {
            assert!(lines.iter().any(|l| l == wanted), "{wanted:?} in {lines:?}");
        }
        assert!(
            !lines.iter().any(|l| l.contains("no keys are waiting")),
            "{lines:?}"
        );

        let bare = restart_prompt_lines(&[], &[]);
        assert!(
            bare.iter().any(|l| l.contains("no keys are waiting")),
            "nothing waiting says so: {bare:?}"
        );
        assert!(
            !bare.iter().any(|l| l.contains("cancelled")),
            "no runs, no cancel line: {bare:?}"
        );
    }

    #[test]
    fn the_panel_offers_no_session_approval() {
        assert!(RESTART_PROMPT.contains("[Y]es") && RESTART_PROMPT.contains("[N]o"));
        assert!(!RESTART_PROMPT.contains("[A]"), "{RESTART_PROMPT}");
        assert!(restart_approved("y") && restart_approved(" YES "));
        for no in ["a", "A", "n", "", "restart it please"] {
            assert!(!restart_approved(no), "{no:?} must not approve");
        }
    }
}
