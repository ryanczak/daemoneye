//! The chat turn's frame application as `apply_frame` implements it (M52
//! phase 01): every frame that draws lands after the model's held text, and
//! frames that arrive mid-line commit nothing.

use super::*;
use crate::cli::render_ratatui::test_support::{committed_rows, renderer};
use crate::ipc::ApprovalPromptFrame;

const WIDTH: usize = 80;

struct Harness {
    md: MarkdownRenderer,
    sb: crate::cli::status_bar::StatusModel,
    response_started: bool,
    pending_tool: Option<(String, Vec<String>)>,
    transcript: crate::cli::transcript::Transcript,
}

impl Harness {
    fn new() -> Self {
        Self {
            md: MarkdownRenderer::new(),
            sb: crate::cli::status_bar::StatusModel::default(),
            response_started: false,
            pending_tool: None,
            transcript: crate::cli::transcript::Transcript::new(),
        }
    }

    fn token(&mut self, r: &mut RatatuiRenderer<ratatui::backend::TestBackend>, text: &str) {
        apply_frame(
            Response::Token(text.to_string()),
            r,
            &mut self.transcript,
            &mut self.sb,
            &mut self.md,
            WIDTH,
            &mut self.response_started,
            &mut self.pending_tool,
        );
    }

    fn frame(
        &mut self,
        r: &mut RatatuiRenderer<ratatui::backend::TestBackend>,
        msg: Response,
    ) -> FrameOutcome {
        apply_frame(
            msg,
            r,
            &mut self.transcript,
            &mut self.sb,
            &mut self.md,
            WIDTH,
            &mut self.response_started,
            &mut self.pending_tool,
        )
    }

    fn rows(&self, r: &RatatuiRenderer<ratatui::backend::TestBackend>) -> Vec<String> {
        committed_rows(r)
    }
}

fn text_row_index(rows: &[String], needle: &str) -> usize {
    rows.iter()
        .position(|row| row.contains(needle))
        .unwrap_or_else(|| panic!("no row contains {needle:?}: {rows:?}"))
}

fn text_row_count(rows: &[String], needle: &str) -> usize {
    rows.iter().filter(|row| row.contains(needle)).count()
}

/// A `ToolStarted` frame for a read, so the flush order is visible.
fn tool_started() -> Response {
    Response::ToolStarted {
        id: "tc1".to_string(),
        tool: "read_file".to_string(),
        summary: "path=/etc/hostname".to_string(),
    }
}

#[test]
fn held_text_lands_before_every_frame_that_draws() {
    let drawing: Vec<Response> = vec![
        Response::Error("boom".to_string()),
        Response::SystemMsg("heads up".to_string()),
        Response::ToolFinished {
            id: "tc1".to_string(),
            ok: true,
            elapsed_ms: 5,
            detail: None,
        },
        Response::ToolResult {
            tool_call_id: "tc1".to_string(),
            output: "hello".to_string(),
        },
    ];
    for msg in drawing {
        let mut r = renderer(80, 24);
        let mut h = Harness::new();
        h.token(&mut r, "Let me check.");
        let label = format!("{msg:?}");
        h.frame(&mut r, msg);
        let rows = h.rows(&r);
        assert_eq!(
            text_row_count(&rows, "Let me check."),
            1,
            "{label}: committed exactly once: {rows:?}"
        );
        let text_at = text_row_index(&rows, "Let me check.");
        let drawn_at = match &label {
            _ if label.starts_with("Error") => text_row_index(&rows, "boom"),
            _ if label.starts_with("SystemMsg") => text_row_index(&rows, "heads up"),
            _ if label.starts_with("ToolFinished") => text_row_index(&rows, "─╯"),
            _ => text_row_index(&rows, "hello"),
        };
        assert!(
            text_at < drawn_at,
            "{label}: the text is above what the frame draws: {rows:?}"
        );
    }
}

#[test]
fn ok_and_tool_started_draw_nothing_but_the_text_shows() {
    for msg in [Response::Ok, tool_started()] {
        let mut r = renderer(80, 24);
        let mut h = Harness::new();
        h.token(&mut r, "Let me check.");
        let label = format!("{msg:?}");
        h.frame(&mut r, msg);
        let rows = h.rows(&r);
        assert_eq!(
            text_row_count(&rows, "Let me check."),
            1,
            "{label}: the held text is committed: {rows:?}"
        );
    }
}

#[test]
fn a_prompt_frame_flushes_then_hands_the_prompt_back() {
    for msg in [
        Response::ApprovalPrompt(ApprovalPromptFrame {
            id: "ap1".to_string(),
            gate: "scripts".to_string(),
            tool: "run".to_string(),
            title: "run a script".to_string(),
            where_label: None,
            lines: vec!["echo hi".to_string()],
            diff: None,
            floor: false,
            not_safe: None,
            session_offer: None,
        }),
        Response::CredentialPrompt {
            id: "cp1".to_string(),
            prompt: "password:".to_string(),
        },
    ] {
        let mut r = renderer(80, 24);
        let mut h = Harness::new();
        h.token(&mut r, "Let me check.");
        let label = format!("{msg:?}");
        let outcome = h.frame(&mut r, msg);
        let rows = h.rows(&r);
        assert_eq!(
            text_row_count(&rows, "Let me check."),
            1,
            "{label}: the held text is committed before the prompt: {rows:?}"
        );
        match outcome {
            FrameOutcome::OpenPrompt(returned) => {
                let id = match (&label, &returned) {
                    _ if label.starts_with("ApprovalPrompt") => match &*returned {
                        Response::ApprovalPrompt(a) => {
                            assert_eq!(a.id, "ap1", "the prompt id is unchanged");
                            a.id.clone()
                        }
                        other => panic!("a different frame came back: {other:?}"),
                    },
                    _ => match &*returned {
                        Response::CredentialPrompt { id, .. } => {
                            assert_eq!(id, "cp1", "the prompt id is unchanged");
                            id.clone()
                        }
                        other => panic!("a different frame came back: {other:?}"),
                    },
                };
                assert!(!id.is_empty());
            }
            other => panic!("{label}: the prompt is handed back, got {other:?}"),
        }
    }
}

#[test]
fn a_keep_alive_does_not_split_a_line() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "Let me check.");
    for msg in [
        Response::KeepAlive,
        Response::UsageUpdate {
            prompt_tokens: 10,
            output_tokens: 5,
        },
        Response::SessionInfo {
            message_count: 1,
            turn_count: 1,
            session_cost_usd: 0.0,
            has_untracked_cost: false,
        },
    ] {
        h.frame(&mut r, msg);
    }
    assert!(
        h.rows(&r).is_empty(),
        "a mid-line frame commits nothing: {:?}",
        h.rows(&r)
    );
    h.token(&mut r, " Done.");
    h.frame(&mut r, Response::Ok);
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "Let me check. Done."),
        1,
        "one line holds both calls' text: {rows:?}"
    );
}

#[test]
fn held_code_keeps_its_block_open() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "```sh\n");
    h.token(&mut r, "# one");
    h.frame(&mut r, Response::SystemMsg("mid-block".to_string()));
    h.token(&mut r, "# two\n");
    let rows = h.rows(&r);
    let code_rows: Vec<&String> = rows
        .iter()
        .filter(|row| row.contains("echo") || row.contains("#"))
        .collect();
    let one = rows
        .iter()
        .position(|row| row.contains("# one"))
        .expect("# one is committed: {rows:?}");
    let two = rows
        .iter()
        .position(|row| row.contains("# two"))
        .expect("# two is committed: {rows:?}");
    assert!(
        one < two,
        "the block's rows stay in order: {rows:?} ({code_rows:?})"
    );
}

#[test]
fn the_final_answer_lands_before_a_system_message() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "It is fine.");
    h.frame(
        &mut r,
        Response::SystemMsg("name this session?".to_string()),
    );
    h.frame(&mut r, Response::Ok);
    let rows = h.rows(&r);
    let answer = text_row_index(&rows, "It is fine.");
    let question = text_row_index(&rows, "name this session?");
    assert!(
        answer < question,
        "the answer is above the auto-name suggestion: {rows:?}"
    );
    assert_eq!(
        text_row_count(&rows, "It is fine."),
        1,
        "committed once: {rows:?}"
    );
}
