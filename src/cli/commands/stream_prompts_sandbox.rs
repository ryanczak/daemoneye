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

/// The panel's body for a `run_sandbox` prompt (M50 04b): the header names
/// the run, the command comes first, then the same grant lines.
pub(super) fn sandbox_run_prompt_lines(command: &str, lines: &[String]) -> Vec<String> {
    let mut out = vec![
        "\n  ⧉ AI wants to run a command in a new sandbox\n".to_string(),
        format!("    command: {command}\n"),
    ];
    out.extend(lines.iter().map(|l| format!("    {l}\n")));
    out
}

/// The panel's body for a port-tool prompt (M50 09c): the header names the
/// change (`action`), then any extra lines (publish warns about reachability).
pub(super) fn sandbox_action_prompt_lines(action: &str, lines: &[String]) -> Vec<String> {
    let mut out = vec!["\n  ⧉ AI wants to ".to_string() + action + "\n"];
    out.extend(lines.iter().map(|l| format!("    {l}\n")));
    out
}

/// One decision for the sandbox-shell panel, pure over the input so the
/// tests drive it without a renderer. `input` is the read answer, or `None`
/// at the deadline. Returns `(approved, user_message)` for
/// `Request::SandboxShellResponse` and the commit lines in order. A session
/// that already holds the profile approves without reading, so `input` is
/// ignored entirely; a timeout (`None` otherwise) declines. With `command`
/// (`run_sandbox`) the ask-every-time rule applies: the session grant is
/// neither consulted nor written, `y`/`yes` and `a` approve this call only,
/// and a timeout declines.
pub(super) fn decide_sandbox_shell(
    profile: &str,
    input: Option<&str>,
    command: Option<&str>,
    approval: &mut super::approval::SessionApproval,
) -> (bool, Option<String>, Vec<String>) {
    if command.is_none() && approval.sandbox_profiles.contains(profile) {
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
            vec![if command.is_some() {
                "  ⏱ approval timed out — nothing was run\n".to_string()
            } else {
                "  ⏱ approval timed out — no shell was opened\n".to_string()
            }],
        );
    };
    let (approved, is_session, user_msg) = parse_approval_response(input);
    if approved {
        if is_session && command.is_none() {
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

/// The handler's two wiring decisions, pure so a test reaches them: whether
/// to read an answer (a profile prompt the session already granted does
/// not; a run or an action prompt always does), and what
/// `decide_sandbox_shell` takes as its ask-every-time `command` (the run's
/// command, else the action), so neither prompt reads or writes the grant.
pub(super) fn prompt_plan<'a>(
    command: Option<&'a str>,
    action: Option<&'a str>,
    profile: &str,
    approval: &super::approval::SessionApproval,
) -> (bool, Option<&'a str>) {
    let granted =
        command.is_none() && action.is_none() && approval.sandbox_profiles.contains(profile);
    (!granted, command.or(action))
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
    let Response::SandboxShellPrompt {
        id,
        profile,
        lines,
        command,
        action,
    } = msg
    else {
        return Ok(());
    };
    status.blocked(crate::shell::program_status::Kind::Permission);
    sb.grants = approval.summary();
    sb.prompt_opened();
    let panel_lines = match (&command, &action) {
        (Some(command), _) => sandbox_run_prompt_lines(command, &lines),
        (None, Some(action)) => sandbox_action_prompt_lines(action, &lines),
        (None, None) => sandbox_prompt_lines(&lines),
    };
    for line in panel_lines {
        let _ = renderer.commit(&line);
    }
    let prompt_text = match (&command, &action) {
        (Some(_), _) => "  Run it? [Y]es  [N]o  or type a message › ".to_string(),
        (None, Some(_)) => "  Allow it? [Y]es  [N]o  or type a message › ".to_string(),
        (None, None) => build_approval_prompt("this profile", true),
    };
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let (read, once) = prompt_plan(command.as_deref(), action.as_deref(), &profile, approval);
    let input = if read {
        read_approval_input(renderer, stdin, &prompt_text, sb, deadline).await
    } else {
        None
    };
    let (approved, user_message, commit_lines) =
        decide_sandbox_shell(&profile, input.as_deref(), once, approval);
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
        let (approved, msg, lines) =
            super::decide_sandbox_shell("p", Some("a"), None, &mut approval);
        assert!(approved, "a approves: {approved}");
        assert_eq!(msg, None);
        assert_eq!(
            lines,
            vec!["  ✓ approved — profile p auto-approved for this session\n".to_string()]
        );
        assert!(approval.sandbox_profiles.contains("p"), "p is granted");

        let (approved, msg, lines) = super::decide_sandbox_shell("p", None, None, &mut approval);
        assert!(approved, "the grant covers a later open without reading");
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ auto-approved (session)\n".to_string()]);

        let (approved, msg, lines) = super::decide_sandbox_shell("q", None, None, &mut approval);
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
            super::decide_sandbox_shell("p", Some("use the default profile"), None, &mut approval);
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
        let (approved, msg, lines) =
            super::decide_sandbox_shell("p", Some("y"), None, &mut approval);
        assert!(approved);
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ approved\n".to_string()]);
        assert!(
            !approval.sandbox_profiles.contains("p"),
            "Y approves this open only"
        );
    }
}

#[cfg(test)]
mod run_tests {
    use super::super::approval::SessionApproval;
    use crate::config::SandboxProfile;
    use crate::config::sandbox_shell_lines::sandbox_run_lines;

    /// A `run_sandbox` prompt is asked every time: with `p` already granted
    /// for the session the decision still reads, and a timeout declines with
    /// the run's own line — the grant is not consulted.
    #[test]
    fn the_run_panel_is_asked_every_time() {
        let mut approval = SessionApproval::default();
        approval.sandbox_profiles.insert("p".to_string());
        let (approved, msg, lines) =
            super::decide_sandbox_shell("p", None, Some("echo hi"), &mut approval);
        assert!(!approved, "the session grant does not cover a run");
        assert_eq!(msg, None);
        assert_eq!(
            lines,
            vec!["  ⏱ approval timed out — nothing was run\n".to_string()]
        );
        assert!(
            approval.sandbox_profiles.contains("p"),
            "the pre-existing grant is untouched"
        );

        let (approved, msg, lines) =
            super::decide_sandbox_shell("p", Some("a"), Some("echo hi"), &mut approval);
        assert!(approved, "a approves this run");
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ approved\n".to_string()]);
        assert_eq!(
            approval.sandbox_profiles.len(),
            1,
            "the fresh approval grants nothing: the set is unchanged"
        );
    }

    /// The run panel's body: the header, then the command first, then the
    /// same grant lines as the open panel.
    #[test]
    fn the_run_panel_shows_the_command_first() {
        let lines = sandbox_run_lines("p", &SandboxProfile::default());
        assert_eq!(
            super::sandbox_run_prompt_lines("echo hi", &lines),
            vec![
                "\n  ⧉ AI wants to run a command in a new sandbox\n".to_string(),
                "    command: echo hi\n".to_string(),
                "    profile: p\n".to_string(),
                "    workload: shell\n".to_string(),
                "    network: none (no host is reachable)\n".to_string(),
                "    the sandbox is removed when the command ends\n".to_string(),
            ]
        );
    }
}

#[cfg(test)]
mod action_tests {
    use super::super::approval::SessionApproval;

    /// The action panel's body: the header names the change, then each
    /// extra line indented four spaces.
    #[test]
    fn an_action_prompt_shows_the_action_and_lines() {
        assert_eq!(
            super::sandbox_action_prompt_lines(
                "publish port 8080 from sandbox m50-probe-ports (shell s3)",
                &["reachable from this machine only (127.0.0.1)".to_string()],
            ),
            vec![
                "\n  ⧉ AI wants to publish port 8080 from sandbox m50-probe-ports (shell s3)\n"
                    .to_string(),
                "    reachable from this machine only (127.0.0.1)\n".to_string(),
            ]
        );
    }

    /// A port tool is asked every time: the session grant is neither read
    /// nor written, so `a` approves this call only and leaves an existing
    /// grant untouched.
    #[test]
    fn an_action_prompt_never_uses_the_session_grant() {
        let mut approval = SessionApproval::default();
        approval.sandbox_profiles.insert("web".to_string());
        let (approved, msg, lines) = super::decide_sandbox_shell(
            "web",
            Some("a"),
            Some("publish port 8080 from sandbox m50-probe-ports (shell s3)"),
            &mut approval,
        );
        assert!(approved, "a approves this call: {approved}");
        assert_eq!(msg, None);
        assert_eq!(lines, vec!["  ✓ approved\n".to_string()]);
        assert_eq!(
            approval.sandbox_profiles,
            std::iter::once("web".to_string()).collect(),
            "the grant set is unchanged"
        );
    }

    /// The handler's wiring for an action prompt (M50 09c, bug-09c-3): with
    /// the prompt's profile already granted, an action prompt is still read,
    /// it hands the action on as the ask-every-time command, and its `a`
    /// approves this call only — the grant set is unchanged.
    #[test]
    fn an_action_prompt_is_asked_even_with_the_profile_granted() {
        let mut approval = SessionApproval::default();
        approval.sandbox_profiles.insert("web".to_string());
        let action = "publish port 8080 from sandbox de-shell-s3 (shell s3)";

        assert_eq!(
            super::prompt_plan(None, None, "web", &approval),
            (false, None),
            "a plain open on a granted profile skips the read"
        );
        let plan = super::prompt_plan(None, Some(action), "web", &approval);
        assert_eq!(plan, (true, Some(action)));

        let decided = super::decide_sandbox_shell("web", Some("a"), plan.1, &mut approval);
        assert_eq!(decided, (true, None, vec!["  ✓ approved\n".to_string()]));
        assert_eq!(
            approval.sandbox_profiles,
            std::collections::HashSet::from(["web".to_string()])
        );
    }
}
