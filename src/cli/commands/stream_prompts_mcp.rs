//! The MCP call prompt (M44 06b): the chat client answers
//! `Response::McpCallPrompt` — show the server, tool, hints and masked
//! arguments; offer Y / A-for-this-tool / N / a typed message. The session
//! grant is per `<server>/<tool>`.

use super::prompts::{build_approval_prompt, parse_approval_response, read_approval_input};
use super::*;

/// The prompt's header and body, before the `Approve?` line. The tests pin
/// every line; keep the wording stable.
pub(super) fn mcp_prompt_lines(
    server: &str,
    tool: &str,
    arguments: &str,
    read_only_hint: Option<bool>,
    destructive_hint: Option<bool>,
) -> Vec<String> {
    let mut lines = vec![format!(
        "\n  🔌 AI wants to call MCP tool {tool} on server {server}\n"
    )];
    if destructive_hint == Some(true) {
        lines.push("  ⚠ the server marks this tool destructive\n".to_string());
    }
    if read_only_hint == Some(true) {
        lines
            .push("  the server marks this tool read-only (a hint, not a guarantee)\n".to_string());
    }
    for arg_line in arguments.lines() {
        lines.push(format!("    {arg_line}\n"));
    }
    lines
}

/// Does this session already hold the `<server>/<tool>` MCP grant?
fn mcp_auto_approved(
    approval: &super::approval::SessionApproval,
    server: &str,
    tool: &str,
) -> bool {
    approval
        .mcp_tools
        .contains(&super::approval::SessionApproval::mcp_key(server, tool))
}

/// The MCP call prompt: commit the header and body, auto-approve on an
/// existing session grant, else read one answer. Returns `(approved,
/// user_message)` for `Request::McpCallResponse`.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn prompt_mcp_call_ratatui(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    status: &crate::cli::status_bar::StatusModel,
    approval: &mut super::approval::SessionApproval,
    server: &str,
    tool: &str,
    arguments: &str,
    read_only_hint: Option<bool>,
    destructive_hint: Option<bool>,
) -> (bool, Option<String>) {
    for line in mcp_prompt_lines(server, tool, arguments, read_only_hint, destructive_hint) {
        let _ = renderer.commit(&line);
    }

    if mcp_auto_approved(approval, server, tool) {
        let _ = renderer.commit("  ✓ auto-approved (session)\n");
        return (true, None);
    }

    let prompt_text = build_approval_prompt("this tool", true);
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let Some(input) = read_approval_input(renderer, stdin, &prompt_text, status, deadline).await
    else {
        let _ = renderer.commit("  ⏱ approval timed out — the tool was not called\n");
        return (false, None);
    };
    let (approved, is_session, user_msg) = parse_approval_response(&input);

    if approved {
        if is_session {
            approval
                .mcp_tools
                .insert(super::approval::SessionApproval::mcp_key(server, tool));
            let _ = renderer.commit(&format!(
                "  ✓ approved — {server}/{tool} auto-approved for this session\n"
            ));
        } else {
            let _ = renderer.commit("  ✓ approved\n");
        }
        (true, None)
    } else {
        (false, user_msg)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_prompt_lines_name_the_tool_server_and_hints() {
        let base = mcp_prompt_lines("srv", "echo", "{\n  \"msg\": \"hi\"\n}", None, None);
        assert!(
            base[0].contains("echo") && base[0].contains("srv"),
            "the header names the tool and the server: {:?}",
            base[0]
        );
        assert!(
            !base.iter().any(|l| l.contains("destructive")),
            "no hint, no hint line: {base:?}"
        );
        assert!(
            !base.iter().any(|l| l.contains("read-only")),
            "no hint, no read-only line: {base:?}"
        );
        for arg_line in ["    {", "      \"msg\": \"hi\"", "    }"] {
            assert!(
                base.iter().any(|l| l.trim_end() == arg_line),
                "each argument line is indented four spaces, wanted {arg_line:?} in {base:?}"
            );
        }

        let destructive = mcp_prompt_lines("srv", "echo", "{}", None, Some(true));
        assert!(
            destructive
                .iter()
                .any(|l| l.contains("⚠ the server marks this tool destructive")),
            "a destructive hint adds its line: {destructive:?}"
        );
        assert!(
            !destructive.iter().any(|l| l.contains("read-only")),
            "destructive only, no read-only line: {destructive:?}"
        );

        let read_only = mcp_prompt_lines("srv", "echo", "{}", Some(true), None);
        assert!(
            read_only
                .iter()
                .any(|l| l.contains("marks this tool read-only")),
            "a read-only hint adds its line: {read_only:?}"
        );
        assert!(
            !read_only.iter().any(|l| l.contains("destructive")),
            "read-only only, no destructive line: {read_only:?}"
        );
    }

    #[test]
    fn the_session_grant_check_uses_the_server_and_tool_key() {
        let mut approval = super::super::approval::SessionApproval::default();
        approval
            .mcp_tools
            .insert(super::super::approval::SessionApproval::mcp_key(
                "srv", "echo",
            ));
        assert!(
            mcp_auto_approved(&approval, "srv", "echo"),
            "the granted server/tool key approves"
        );
        assert!(
            !mcp_auto_approved(&approval, "srv", "fail"),
            "srv/echo does not cover srv/fail"
        );
        assert!(
            !mcp_auto_approved(&approval, "other", "echo"),
            "srv/echo does not cover other/echo"
        );
    }
}
