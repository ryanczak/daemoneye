//! The sandbox-shell prompt (M50 03a): the chat client answers
//! `Response::SandboxShellPrompt` — show the profile's plain-language
//! grants and offer Y / A-for-this-profile / N / a typed message. The
//! session grant is per profile name; a granted profile auto-approves
//! later shell opens in the same session.

use super::prompts::{build_approval_prompt, parse_approval_response, read_approval_input};
use super::*;
use crate::cli::render_ratatui::RatatuiRendererStdout;
use tokio::net::unix::OwnedWriteHalf;

/// The panel's header and body, before the answer line: the header, then
/// each grant line indented four spaces. The tests pin every line; keep the
/// wording stable.
/// The lines already name the profile first (`sandbox_shell_lines`), so the
/// panel adds only the header.
pub(super) fn sandbox_prompt_lines(lines: &[String]) -> Vec<String> {
    let mut out = vec!["\n  ⧉ AI wants to open a shell in a new sandbox\n".to_string()];
    out.extend(lines.iter().map(|l| format!("    {l}\n")));
    out
}

/// One decision for the sandbox-shell panel, pure over the input so the
/// tests drive it without a renderer. `input` is the read answer, or `None`
/// at the deadline. Returns `(approved, user_message)` for
/// `Request::SandboxShellResponse` and the commit lines in order. A session
/// that already holds the profile approves without reading, so `input` is
/// ignored entirely; a timeout (`None` otherwise) declines.
pub(super) fn decide_sandbox_shell(
    profile: &str,
    input: Option<&str>,
    approval: &mut super::approval::SessionApproval,
) -> (bool, Option<String>, Vec<String>) {
    if approval.sandbox_profiles.contains(profile) {
        return (
            true,
            None,
            vec!["  ✓ auto-approved (session)\n".to_string()],
        );
    }
    let Some(input) = input else {
        return (
            false,
            None,
            vec!["  ⏱ approval timed out — no shell was opened\n".to_string()],
        );
    };
    let (approved, is_session, user_msg) = parse_approval_response(input);
    if approved {
        if is_session {
            approval.sandbox_profiles.insert(profile.to_string());
            return (
                true,
                None,
                vec![format!(
                    "  ✓ approved — profile {profile} auto-approved for this session\n"
                )],
            );
        }
        return (true, None, vec!["  ✓ approved\n".to_string()]);
    }
    (false, user_msg, vec!["  ✗ not approved\n".to_string()])
}

/// Show the panel, decide, and send `Request::SandboxShellResponse`.
pub(super) async fn handle_sandbox_shell_prompt(
    msg: Response,
    tx: &mut OwnedWriteHalf,
    renderer: &mut RatatuiRendererStdout,
    stdin: &AsyncStdin,
    sb: &mut crate::cli::status_bar::StatusModel,
    approval: &mut super::approval::SessionApproval,
    status: &crate::cli::program_status_emit::Emitter,
) -> anyhow::Result<()> {
    let Response::SandboxShellPrompt { id, profile, lines } = msg else {
        return Ok(());
    };
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.grants = approval.summary();
    sb.prompt_opened();
    for line in sandbox_prompt_lines(&lines) {
        let _ = renderer.commit(&line);
    }
    let prompt_text = build_approval_prompt("this profile", true);
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let input = if approval.sandbox_profiles.contains(&profile) {
        None
    } else {
        read_approval_input(renderer, stdin, &prompt_text, sb, deadline).await
    };
    let (approved, user_message, commit_lines) =
        decide_sandbox_shell(&profile, input.as_deref(), approval);
    for line in commit_lines {
        let _ = renderer.commit(&line);
    }
    super::super::ipc_client::send_request(
        tx,
        Request::SandboxShellResponse {
            id,
            approved,
            user_message,
        },
    )
    .await?;
    status.reply();
    sb.prompt_answered();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::super::approval::SessionApproval;
    use crate::config::SandboxProfile;
    use crate::config::sandbox_shell_lines::sandbox_shell_lines;

    /// The panel is the header, then each line once, indented four spaces;
    /// the lines already carry the `profile:` line.
    #[test]
    fn the_sandbox_panel_shows_each_line_once() {
        let lines = sandbox_shell_lines("p", &SandboxProfile::default(), None);
        assert_eq!(
            super::sandbox_prompt_lines(&lines),
            vec![
                "\n  ⧉ AI wants to open a shell in a new sandbox\n".to_string(),
                "    profile: p\n".to_string(),
                "    workload: shell\n".to_string(),
                "    network: none (no host is reachable)\n".to_string(),
                "    the sandbox is removed when the shell closes\n".to_string(),
            ]
        );
    }

    /// The session grant short-circuits the read: a second decision on a
    /// granted profile approves with no input, where `None` on an ungranted
    /// profile is a timeout decline.
    #[test]
    fn the_sandbox_panel_grants_the_profile_for_the_session() {
        let mut approval = SessionApproval::default();
        let (approved, msg, lines) = super::decide_sandbox_shell("p", Some("a"), &mut approval);
        assert!(approved, "a approves: {approved}");
        assert_eq!(msg, None);
        assert_eq!(
            lines,
            vec!["  ✓ approved — profile p auto-approved for this session\n".to_string()]
        );
        assert!(approval.sandbox_profiles.contains("p"), "p is granted");

        let (approved, msg, lines) = super::decide_sandbox_shell("p", None, &mut approval);
        assert!(approved, "the grant covers a later open without reading");
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ auto-approved (session)\n".to_string()]);

        let (approved, msg, lines) = super::decide_sandbox_shell("q", None, &mut approval);
        assert!(!approved, "q is not granted, so None is a timeout");
        assert_eq!(msg, None);
        assert_eq!(
            lines,
            vec!["  ⏱ approval timed out — no shell was opened\n".to_string()]
        );
        assert!(
            !approval.sandbox_profiles.contains("q"),
            "a timeout grants nothing"
        );
    }

    #[test]
    fn the_sandbox_panel_redirects_a_typed_message() {
        let mut approval = SessionApproval::default();
        let (approved, msg, lines) =
            super::decide_sandbox_shell("p", Some("use the default profile"), &mut approval);
        assert!(!approved);
        assert_eq!(msg, Some("use the default profile".to_string()));
        assert_eq!(lines, vec!["  ✗ not approved\n".to_string()]);
        assert!(
            approval.sandbox_profiles.is_empty(),
            "a redirect grants nothing"
        );
    }

    #[test]
    fn a_bare_yes_approves_once_without_a_grant() {
        let mut approval = SessionApproval::default();
        let (approved, msg, lines) = super::decide_sandbox_shell("p", Some("y"), &mut approval);
        assert!(approved);
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ approved\n".to_string()]);
        assert!(
            !approval.sandbox_profiles.contains("p"),
            "Y approves this open only"
        );
    }
}
