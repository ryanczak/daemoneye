//! The one approval panel (M51 04b): the chat client answers an
//! `ApprovalPrompt` with a themed panel — the gate's title, where it runs,
//! the subject lines, the floor and not-safe lines, the diff — and reads one
//! answer through the same key reader every other approval uses. No session
//! state here: the daemon keeps the grants (phase 04a), so `[A]` only asks
//! for the offer the frame carries.

use super::prompts::parse_approval_response;
use super::*;

/// The panel's diff view: `Some` exactly when the frame carries a diff to
/// show (a `Some` but empty diff shows nothing and offers no Ctrl+O).
pub(super) fn panel_view(
    frame: &crate::ipc::ApprovalPromptFrame,
) -> Option<crate::cli::diff::DiffView> {
    let diff = frame.diff.as_deref().filter(|d| !d.is_empty())?;
    Some(crate::cli::diff::render_unified_text(diff))
}

/// The panel body committed above the answer line: the title, each body
/// line, the always-asked line on a floor gate, the not-safe reason. The
/// diff is not here — `prompt_approval_ratatui` commits it as styled rows.
pub(super) fn approval_panel_body(frame: &crate::ipc::ApprovalPromptFrame) -> String {
    let mut body = String::new();
    body.push_str(&format!("  {}\n", frame.title));
    for line in &frame.lines {
        body.push_str(&format!("  {line}\n"));
    }
    if frame.floor {
        body.push_str(
            "  ⚠ this gate is always asked — no [approvals] setting, grant or YOLO allows it\n",
        );
    }
    if let Some(reason) = &frame.not_safe {
        body.push_str(&format!("  not auto-approved: {reason}\n"));
    }
    body
}

/// The viewer transcript's text for a diff view: each row's spans joined,
/// with only the row's one `INDENT` stripped so a content line keeps its
/// own indentation. Pure, so the tests read it directly.
pub(super) fn viewer_text(view: &crate::cli::diff::DiffView) -> String {
    view.full
        .iter()
        .map(|line| {
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            text.strip_prefix(crate::cli::diff::INDENT)
                .unwrap_or(&text)
                .to_string()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Open the transcript viewer on a transcript holding only the diff (one
/// `Block::Output`, uncapped). The viewer runs expanded, is not capped at 80
/// rows, and its teardown re-pins the inline viewport.
async fn open_diff_viewer(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    view: &crate::cli::diff::DiffView,
) {
    let full_text = viewer_text(view);
    let mut transcript = crate::cli::transcript::Transcript::new();
    transcript.push(crate::cli::transcript::Block::Output {
        tool_call_id: String::new(),
        full: full_text,
        shown: 0,
    });
    match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change()) {
        Ok(mut sigwinch) => {
            if let Err(e) = crate::cli::viewer::run_transcript_viewer(
                stdin,
                &mut sigwinch,
                renderer,
                &transcript,
            )
            .await
            {
                let _ = renderer.commit(&format!("  ✗ viewer: {e}\n"));
            }
        }
        Err(e) => {
            let _ = renderer.commit(&format!("  ✗ viewer unavailable (sigwinch: {e})\n"));
        }
    }
}

/// Map a typed answer (or `None` at the deadline / EOF) to the reply. `a`
/// means the session grant only when the frame offers one.
pub(super) fn approval_answer(
    input: Option<&str>,
    frame: &crate::ipc::ApprovalPromptFrame,
) -> crate::ipc::ApprovalAnswer {
    let Some(input) = input else {
        return crate::ipc::ApprovalAnswer::Deny;
    };
    let (approved, is_session, user_msg) = parse_approval_response(input);
    match (approved, is_session, user_msg) {
        (false, false, Some(text)) => crate::ipc::ApprovalAnswer::Redirect { text },
        (true, true, _) if frame.session_offer.is_some() => crate::ipc::ApprovalAnswer::Session,
        (true, ..) => crate::ipc::ApprovalAnswer::Once,
        _ => crate::ipc::ApprovalAnswer::Deny,
    }
}

/// The outcome sentence a session approval commits. The daemon's whole-gate
/// offer is already the phrase `this session`; appending the usual
/// `this session` tail would say it twice, so for that offer the tail is
/// the sentence. A scope offer keeps it: `<gate> approved for <scope> this
/// session`.
fn approved_session_sentence(gate: &str, offer: &str) -> String {
    if offer == "this session" {
        format!("  ✓ approved — {gate} approved for this session\n")
    } else {
        format!("  ✓ approved — {gate} approved for {offer} this session\n")
    }
}

/// The panel flow: commit the body, read one answer, commit the outcome
/// line, return the answer. Holds no session state — the daemon keeps the
/// grants, so this never auto-approves.
pub(super) async fn prompt_approval_ratatui(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    status: &crate::cli::status_bar::StatusModel,
    frame: &crate::ipc::ApprovalPromptFrame,
) -> crate::ipc::ApprovalAnswer {
    let where_label = frame.where_label.as_deref().unwrap_or(frame.gate.as_str());
    let body: Vec<String> = approval_panel_body(frame)
        .lines()
        .map(str::to_string)
        .collect();
    let _ = renderer.commit_panel(where_label, &body, false);
    let view = panel_view(frame);
    if let Some(view) = &view {
        let width = renderer.width();
        let rows: Vec<ratatui::text::Line<'static>> = view
            .rows
            .iter()
            .flat_map(|line| crate::cli::render::wrap_line(line.clone(), width))
            .collect();
        let _ = renderer.commit_styled(&rows);
    }

    let session_label = frame.session_offer.as_deref().unwrap_or("");
    let deadline = tokio::time::Instant::now() + CLIENT_APPROVAL_TIMEOUT;
    let input = loop {
        let input = prompts::read_approval_input_panel(
            renderer,
            stdin,
            frame.gate.as_str(),
            session_label,
            status,
            deadline,
            view.is_some(),
        )
        .await;
        if input.as_deref() == Some(prompts::VIEW_SIGNAL) {
            if let Some(view) = &view {
                open_diff_viewer(renderer, stdin, view).await;
            }
            continue;
        }
        break input;
    };

    match input.as_deref() {
        None => {
            let _ = renderer.commit("  ⏱ approval timed out — the call was not run\n");
        }
        Some(text) => match approval_answer(Some(text), frame) {
            crate::ipc::ApprovalAnswer::Session => {
                let _ = renderer.commit(&approved_session_sentence(&frame.gate, session_label));
            }
            crate::ipc::ApprovalAnswer::Once => {
                let _ = renderer.commit("  ✓ approved\n");
            }
            crate::ipc::ApprovalAnswer::Redirect { .. } => {
                let _ = renderer.commit("  ↩ redirecting agent with your message…\n");
            }
            crate::ipc::ApprovalAnswer::Deny => {
                let _ = renderer.commit("  ✗ declined\n");
            }
        },
    }
    approval_answer(input.as_deref(), frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(offer: Option<&str>) -> crate::ipc::ApprovalPromptFrame {
        crate::ipc::ApprovalPromptFrame {
            id: "t1".into(),
            gate: "file_edits".into(),
            tool: "edit_file".into(),
            title: "edit src/main.rs".into(),
            where_label: Some("user@host:s0".into()),
            lines: vec!["replace main with a stub".into(), "12 lines change".into()],
            diff: Some("--- a/src/main.rs\n+++ b/src/main.rs\n".into()),
            floor: true,
            not_safe: Some("sudo edit".into()),
            session_offer: offer.map(str::to_string),
        }
    }

    #[test]
    fn the_panel_body_carries_every_part() {
        let body = approval_panel_body(&frame(Some("file_edits")));
        assert!(body.contains("edit src/main.rs"), "title: {body}");
        assert!(body.contains("replace main with a stub"), "line 1: {body}");
        assert!(body.contains("12 lines change"), "line 2: {body}");
        assert!(body.contains("[approvals]"), "floor line: {body}");
        assert!(
            body.contains("not auto-approved: sudo edit"),
            "not_safe line: {body}"
        );
        assert!(
            !body.contains("--- a/src/main.rs") && !body.contains("+++ b/src/main.rs"),
            "the body carries no diff lines: {body}"
        );
        let view = panel_view(&frame(Some("file_edits"))).expect("a diff frame gives a view");
        let text: Vec<String> = view
            .rows
            .iter()
            .map(|r| r.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(
            text.iter().any(|t| t.contains("--- a/src/main.rs")),
            "the view rows carry the diff: {text:?}"
        );
        assert!(
            text.iter().any(|t| t.contains("+++ b/src/main.rs")),
            "the view rows carry the diff: {text:?}"
        );
    }

    /// The frame a floor ask sends carries no offer, and its body promises
    /// none: it names `[approvals]` and says nothing of `[A]` or a grant.
    #[test]
    fn a_floor_body_offers_no_session_grant() {
        let mut floor = frame(None);
        floor.not_safe = None;
        floor.diff = None;
        let body = approval_panel_body(&floor);
        assert!(body.contains("[approvals]"), "floor line: {body}");
        assert!(!body.contains("[A]"), "no [A] on the floor: {body}");
        assert!(!body.contains("this session"), "no session grant: {body}");
    }

    #[test]
    fn a_plain_frame_body_has_no_floor_or_not_safe_line() {
        let mut plain = frame(None);
        plain.floor = false;
        plain.not_safe = None;
        plain.diff = None;
        let body = approval_panel_body(&plain);
        assert!(!body.contains("[approvals]"), "floor line: {body}");
        assert!(!body.contains("not auto-approved"), "not_safe line: {body}");
    }

    #[test]
    fn the_panel_offers_ctrl_o_only_with_a_diff() {
        assert!(
            panel_view(&frame(Some("file_edits"))).is_some(),
            "a diff frame offers Ctrl+O"
        );
        let mut no_diff = frame(None);
        no_diff.diff = None;
        assert!(
            panel_view(&no_diff).is_none(),
            "a frame without a diff offers none"
        );
        let mut empty_diff = frame(None);
        empty_diff.diff = Some(String::new());
        assert!(
            panel_view(&empty_diff).is_none(),
            "an empty diff offers none"
        );
    }

    #[test]
    fn the_answer_follows_the_offer() {
        let with = frame(Some("file_edits"));
        let without = frame(None);
        for f in [&with, &without] {
            assert_eq!(
                approval_answer(Some("y"), f),
                crate::ipc::ApprovalAnswer::Once,
                "y with offer {:?}",
                f.session_offer
            );
        }
        assert_eq!(
            approval_answer(Some("a"), &with),
            crate::ipc::ApprovalAnswer::Session,
            "a with an offer grants the session"
        );
        assert_eq!(
            approval_answer(Some("a"), &without),
            crate::ipc::ApprovalAnswer::Once,
            "a without an offer approves once"
        );
        for input in ["n", ""] {
            for f in [&with, &without] {
                assert_eq!(
                    approval_answer(Some(input), f),
                    crate::ipc::ApprovalAnswer::Deny,
                    "'{input}' denies"
                );
            }
        }
        for f in [&with, &without] {
            assert_eq!(
                approval_answer(None, f),
                crate::ipc::ApprovalAnswer::Deny,
                "timeout denies"
            );
        }
        for f in [&with, &without] {
            assert_eq!(
                approval_answer(Some("use ls instead"), f),
                crate::ipc::ApprovalAnswer::Redirect {
                    text: "use ls instead".into()
                },
                "typed text redirects"
            );
        }
    }

    #[test]
    fn a_session_approval_says_this_session_once() {
        // The whole-gate offer is already the phrase, so the sentence says
        // it once; a scope offer keeps the usual tail.
        assert_eq!(
            approved_session_sentence("file_edits", "this session"),
            "  ✓ approved — file_edits approved for this session\n"
        );
        assert_eq!(
            approved_session_sentence("file_edits", "file_edits"),
            "  ✓ approved — file_edits approved for file_edits this session\n"
        );
    }

    #[test]
    fn the_viewer_keeps_a_context_lines_own_indent() {
        let diff = "--- a\n+++ a\n@@ -1,2 +1,2 @@\n     indented\n";
        let view = crate::cli::diff::render_unified_text(diff);
        let text = viewer_text(&view);
        assert!(
            text.contains("\n     indented"),
            "the context line keeps all five leading spaces: {text:?}"
        );
    }
}
