//! The apply-fit prompt (M49 phase 09b1): the chat client answers
//! `Response::ApplyFitPrompt` — name the fit target and every write and
//! grant the plan makes, and offer yes or no only. Applying is always
//! asked: nothing is written unless the user says yes.

use super::prompts::read_approval_input;
use super::*;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use tokio::net::unix::OwnedWriteHalf;

/// The answer line. No `[A]pprove`: a fit is never session-approved.
const APPLY_FIT_PROMPT: &str = "  Apply the fit? [Y]es  [N]o  › ";

/// The panel's header and body, before the answer line. The tests pin what
/// it names; keep the wording stable.
pub(super) fn apply_fit_prompt_lines(target: &str, lines: &[String]) -> Vec<String> {
    let mut out = vec![format!(
        "\n  ⧉ AI wants to apply a sandbox fit for {target}\n"
    )];
    out.push(
        "  always asked; nothing is written unless you say yes, and then all of it is\n"
            .to_string(),
    );
    if lines.is_empty() {
        out.push("  (the plan names nothing)\n".to_string());
    } else {
        out.extend(lines.iter().map(|l| format!("    {l}\n")));
    }
    out.push(if target.starts_with("runbook:") {
        "  every ghost run of the runbook uses this sandbox from now on\n".to_string()
    } else {
        "  scheduled runs of the job use this sandbox from now on\n".to_string()
    });
    out
}

/// Only `y` / `yes` approve; everything else, `a` included, is a no.
fn apply_fit_approved(input: &str) -> bool {
    matches!(input.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Show the panel, read one answer and send `Request::ApplyFitResponse`.
pub(super) async fn handle_apply_fit_prompt(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    sb: &mut crate::cli::status_bar::StatusModel,
    status: &crate::cli::program_status_emit::Emitter,
) -> anyhow::Result<()> {
    let Response::ApplyFitPrompt { id, target, lines } = msg else {
        return Ok(());
    };
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.prompt_opened();
    for line in apply_fit_prompt_lines(&target, &lines) {
        let _ = renderer.commit(&line);
    }
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let approved = match read_approval_input(renderer, stdin, APPLY_FIT_PROMPT, sb, deadline).await
    {
        Some(input) => apply_fit_approved(&input),
        None => {
            let _ = renderer.commit("  ⏱ approval timed out — nothing was written\n");
            false
        }
    };
    let _ = renderer.commit(if approved {
        "  ✓ approved — the fit is written now\n"
    } else {
        "  ✗ not applied\n"
    });
    super::super::ipc_client::send_request(tx, Request::ApplyFitResponse { id, approved }).await?;
    status.reply();
    sb.prompt_answered();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apply_fit_panel_names_the_target_and_each_line() {
        let lines = vec![
            "profile fit-job-a1: written to config.toml".to_string(),
            "grant: host: api.example.com".to_string(),
        ];
        let joined = apply_fit_prompt_lines("job:a1", &lines).join("");
        assert!(
            joined.contains("apply a sandbox fit for job:a1"),
            "{joined}"
        );
        assert!(joined.contains("always asked"), "{joined}");
        assert!(
            joined.contains("    profile fit-job-a1: written to config.toml\n"),
            "{joined}"
        );
        assert!(
            joined.contains("    grant: host: api.example.com\n"),
            "{joined}"
        );
        assert!(
            joined.contains("scheduled runs of the job use this sandbox"),
            "{joined}"
        );
    }

    #[test]
    fn a_runbook_apply_says_every_ghost_run_uses_the_sandbox() {
        let joined = apply_fit_prompt_lines("runbook:probe", &[]).join("");
        assert!(
            joined.contains("every ghost run of the runbook uses this sandbox"),
            "{joined}"
        );
        assert!(!joined.contains("scheduled runs"), "{joined}");
    }

    #[test]
    fn an_apply_fit_with_no_lines_says_so() {
        let joined = apply_fit_prompt_lines("job:a1", &[]).join("");
        assert!(joined.contains("(the plan names nothing)"), "{joined}");
    }

    #[test]
    fn only_yes_applies_a_fit() {
        assert!(apply_fit_approved("y"));
        assert!(apply_fit_approved("Y"));
        assert!(apply_fit_approved(" yes "));
        assert!(apply_fit_approved("YES"));
        for no in ["a", "n", "", "yess"] {
            assert!(!apply_fit_approved(no), "{no:?} must not apply");
        }
    }
}
