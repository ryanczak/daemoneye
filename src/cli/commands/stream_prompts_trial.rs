//! The trial prompt (M49 phase 07b1): the chat client answers
//! `Response::TrialPrompt` — name the fit target and the draft's grants,
//! and offer yes or no only. There is no session approval: the first trial
//! of a target in a session asks, later ones do not.

use super::prompts::read_approval_input;
use super::*;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use tokio::net::unix::OwnedWriteHalf;

/// The answer line. No `[A]pprove`: a trial is never session-approved.
const TRIAL_PROMPT: &str = "  Run the trial? [Y]es  [N]o  › ";

/// The panel's header and body, before the answer line. The tests pin what
/// it names; keep the wording stable.
pub(super) fn trial_prompt_lines(target: &str, grants: &[String]) -> Vec<String> {
    let mut lines = vec![format!("\n  ⧉ AI wants to trial a sandbox for {target}\n")];
    lines.push(
        "  asked once for this target in this session; later trials run without asking\n"
            .to_string(),
    );
    if grants.is_empty() {
        lines.push("  the draft grants nothing beyond its workload\n".to_string());
    } else {
        lines.push("  the draft grants:\n".to_string());
        lines.extend(grants.iter().map(|g| format!("    {g}\n")));
    }
    lines.push(
        "  the target runs once in a throwaway sandbox, which is removed afterwards\n".to_string(),
    );
    lines
}

/// Only `y` / `yes` approve; everything else, `a` included, is a no.
fn trial_approved(input: &str) -> bool {
    matches!(input.trim().to_lowercase().as_str(), "y" | "yes")
}

/// Show the panel, read one answer and send `Request::TrialResponse`.
pub(super) async fn handle_trial_prompt(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    sb: &mut crate::cli::status_bar::StatusModel,
    status: &crate::cli::program_status_emit::Emitter,
) -> anyhow::Result<()> {
    let Response::TrialPrompt { id, target, grants } = msg else {
        return Ok(());
    };
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.prompt_opened();
    for line in trial_prompt_lines(&target, &grants) {
        let _ = renderer.commit(&line);
    }
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let approved = match read_approval_input(renderer, stdin, TRIAL_PROMPT, sb, deadline).await {
        Some(input) => trial_approved(&input),
        None => {
            let _ = renderer.commit("  ⏱ approval timed out — the trial did not run\n");
            false
        }
    };
    let _ = renderer.commit(if approved {
        "  ✓ approved — the trial runs now\n"
    } else {
        "  ✗ not run\n"
    });
    super::super::ipc_client::send_request(tx, Request::TrialResponse { id, approved }).await?;
    status.reply();
    sb.prompt_answered();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_trial_panel_names_the_target_and_each_grant() {
        let grants = vec![
            "host: api.example.com:443".to_string(),
            "mount: /srv/data at /data, read-only".to_string(),
        ];
        let lines = trial_prompt_lines("job:a1", &grants);
        assert!(lines[0].contains("trial a sandbox for job:a1"), "{lines:?}");
        for wanted in [
            "    host: api.example.com:443\n",
            "    mount: /srv/data at /data, read-only\n",
        ] {
            assert!(lines.iter().any(|l| l == wanted), "{wanted:?} in {lines:?}");
        }

        let bare = trial_prompt_lines("job:a1", &[]);
        assert!(
            bare.iter()
                .any(|l| l == "  the draft grants nothing beyond its workload\n"),
            "{bare:?}"
        );
        assert!(
            !bare.iter().any(|l| l == "  the draft grants:\n"),
            "{bare:?}"
        );
    }

    #[test]
    fn the_trial_panel_offers_no_session_approval() {
        assert!(TRIAL_PROMPT.contains("[Y]es") && TRIAL_PROMPT.contains("[N]o"));
        assert!(!TRIAL_PROMPT.contains("[A]"), "{TRIAL_PROMPT}");
        assert!(trial_approved("y") && trial_approved(" YES "));
        for no in ["a", "A", "n", "", "run it"] {
            assert!(!trial_approved(no), "{no:?} must not approve");
        }
    }
}
