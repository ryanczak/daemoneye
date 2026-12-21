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
    running: Option<running_tool::RunningTool>,
    transcript: crate::cli::transcript::Transcript,
}

impl Harness {
    fn new() -> Self {
        Self {
            md: MarkdownRenderer::new(),
            sb: crate::cli::status_bar::StatusModel::default(),
            response_started: false,
            running: None,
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
            &mut self.running,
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
            &mut self.running,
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

fn started(id: &str, tool: &str, summary: &str) -> Response {
    Response::ToolStarted {
        id: id.to_string(),
        tool: tool.to_string(),
        summary: summary.to_string(),
    }
}

fn approved(id: &str, source: &str, where_label: &str, lines: &[&str]) -> Response {
    Response::ToolApproved {
        id: id.to_string(),
        source: source.to_string(),
        where_label: Some(where_label.to_string()),
        lines: lines.iter().map(|l| l.to_string()).collect(),
    }
}

fn finished(id: &str, ok: bool, elapsed_ms: u64) -> Response {
    Response::ToolFinished {
        id: id.to_string(),
        ok,
        elapsed_ms,
        detail: None,
    }
}

fn result(id: &str, output: &str) -> Response {
    Response::ToolResult {
        tool_call_id: id.to_string(),
        output: output.to_string(),
    }
}

/// Put the running call's start `secs` in the past.
fn started_ago(h: &mut Harness, secs: u64) {
    let tool = h.running.as_mut().expect("a tool is running");
    tool.started_at = std::time::Instant::now() - std::time::Duration::from_secs(secs);
}

/// The spinner row one tick draws, trailing blanks removed.
fn live_row(r: &mut RatatuiRenderer<ratatui::backend::TestBackend>, h: &mut Harness) -> String {
    draw_spinner_tick(r, &mut 0, "", &mut h.sb, h.running.as_ref());
    let live = crate::cli::render_ratatui::test_support::live_rows(r);
    live.first()
        .expect("the live region has a spinner row")
        .trim_end()
        .to_string()
}

fn approval_prompt(id: &str, command: &str) -> Response {
    Response::ApprovalPrompt(ApprovalPromptFrame {
        id: id.to_string(),
        gate: "commands".to_string(),
        tool: "shell".to_string(),
        title: "run a command".to_string(),
        where_label: None,
        lines: vec![command.to_string()],
        diff: None,
        floor: false,
        not_safe: None,
        session_offer: None,
    })
}

/// A `watch_shell` whose subject is a long command, for the live-region test.
fn watch_shell_started() -> Response {
    started("tc1", "watch_shell", "s3 60s")
}

#[test]
fn a_running_tool_shows_in_the_live_region() {
    use crate::cli::render_ratatui::test_support::live_rows;

    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, watch_shell_started());
    started_ago(&mut h, 75);
    draw_spinner_tick(&mut r, &mut 0, "", &mut h.sb, h.running.as_ref());
    let live = live_rows(&r);
    let row = live.iter().find(|row| row.contains("watch_shell"));
    let row = row.unwrap_or_else(|| panic!("no live row names the tool: {live:?}"));
    assert!(row.contains("s3 60s"), "the subject is shown: {row:?}");
    let age = row
        .trim()
        .rsplit(" · ")
        .next()
        .unwrap_or("")
        .trim()
        .to_string();
    assert_eq!(age, "1m", "the age is shown: {row:?}");
    assert!(!row.contains("scrying"), "the verb is replaced: {row:?}");

    h.frame(&mut r, finished("tc1", true, 1500));
    draw_spinner_tick(&mut r, &mut 0, "", &mut h.sb, h.running.as_ref());
    let live = live_rows(&r);
    assert!(
        !live.iter().any(|row| row.contains("watch_shell")),
        "the finished tool leaves the live region: {live:?}"
    );
}

#[test]
fn an_auto_approved_command_shows_above_its_output() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "Let me check.");
    h.frame(&mut r, started("tc1", "shell", "df -h"));
    h.frame(&mut r, approved("tc1", "safe", "matt@pinky:s0", &["df -h"]));
    h.frame(&mut r, result("tc1", "Filesystem  Size\n/dev 50G"));
    h.frame(&mut r, finished("tc1", true, 400));
    let rows = h.rows(&r);
    let text_at = text_row_index(&rows, "Let me check.");
    let host_at = text_row_index(&rows, "matt@pinky:s0");
    let cmd_at = text_row_index(&rows, "df -h");
    let auto_at = text_row_index(&rows, "auto-approved: safe");
    let out_at = text_row_index(&rows, "/dev 50G");
    assert!(text_at < host_at, "text above the panel: {rows:?}");
    assert!(host_at < cmd_at, "panel above its output: {rows:?}");
    assert!(cmd_at < auto_at, "one panel, in order: {rows:?}");
    assert!(auto_at < out_at, "the panel is above the output: {rows:?}");
    assert_eq!(text_row_count(&rows, "auto-approved: safe"), 1);
    let transcript = h.transcript.blocks();
    let kinds: Vec<&str> = transcript
        .iter()
        .map(|b| match b {
            crate::cli::transcript::Block::Assistant { .. } => "assistant",
            crate::cli::transcript::Block::ToolPanel { .. } => "panel",
            crate::cli::transcript::Block::Output { .. } => "output",
            _ => "other",
        })
        .collect();
    assert_eq!(
        kinds,
        vec!["assistant", "panel", "output"],
        "transcript order: {kinds:?}"
    );
}

#[test]
fn a_prompted_call_is_not_drawn_twice() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "make install"));
    h.frame(
        &mut r,
        Response::ApprovalPrompt(ApprovalPromptFrame {
            id: "tc1".to_string(),
            gate: "commands".to_string(),
            tool: "shell".to_string(),
            title: "run a command".to_string(),
            where_label: None,
            lines: vec!["make install".to_string()],
            diff: None,
            floor: false,
            not_safe: None,
            session_offer: None,
        }),
    );
    h.frame(&mut r, result("tc1", "ok"));
    h.frame(&mut r, finished("tc1", true, 100));
    let rows = h.rows(&r);
    assert!(
        !rows.iter().any(|row| row.contains("▸ make install")),
        "the prompted call draws no second panel: {rows:?}"
    );
    assert!(
        !rows.iter().any(|row| row.contains("shell")),
        "no panel names the tool: {rows:?}"
    );

    // The same without a `ToolResult` commits nothing.
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc2", "shell", "make install"));
    h.frame(
        &mut r,
        Response::ApprovalPrompt(ApprovalPromptFrame {
            id: "tc2".to_string(),
            gate: "commands".to_string(),
            tool: "shell".to_string(),
            title: "run a command".to_string(),
            where_label: None,
            lines: vec!["make install".to_string()],
            diff: None,
            floor: false,
            not_safe: None,
            session_offer: None,
        }),
    );
    h.frame(&mut r, finished("tc2", true, 100));
    assert!(
        h.rows(&r).is_empty(),
        "an asked call commits nothing: {:?}",
        h.rows(&r)
    );
}

#[test]
fn a_quiet_tool_gets_one_panel_with_its_time() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "read_file", "path=/etc/hostname"));
    h.frame(&mut r, finished("tc1", true, 12));
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "/etc/hostname"),
        1,
        "one panel: {rows:?}"
    );
    assert!(
        rows.iter().any(|row| row.contains("✓ 0.0s")),
        "the time label: {rows:?}"
    );

    // With a `ToolApproved` of source `config` the label holds both parts.
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc2", "shell", "uptime"));
    h.frame(&mut r, approved("tc2", "config", "localhost", &["uptime"]));
    h.frame(&mut r, finished("tc2", true, 30));
    let rows = h.rows(&r);
    assert!(
        rows.iter()
            .any(|row| row.contains("auto-approved: config · ✓ 0.0s")),
        "both label parts: {rows:?}"
    );

    // With `ok: false` it holds the cross.
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc3", "read_file", "path=/nope"));
    h.frame(&mut r, finished("tc3", false, 5));
    let rows = h.rows(&r);
    assert!(
        rows.iter().any(|row| row.contains("✗ 0.0s")),
        "the cross on failure: {rows:?}"
    );
}

#[test]
fn a_credential_prompt_shows_the_command_first() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "sudo apt update"));
    h.frame(
        &mut r,
        approved("tc1", "session", "matt@pinky:s0", &["sudo apt update"]),
    );
    let outcome = h.frame(
        &mut r,
        Response::CredentialPrompt {
            id: "cp1".to_string(),
            prompt: "password:".to_string(),
        },
    );
    let rows_after_prompt = h.rows(&r);
    assert!(
        rows_after_prompt
            .iter()
            .any(|row| row.contains("sudo apt update")),
        "the panel is committed before the prompt: {rows_after_prompt:?}"
    );
    assert!(
        rows_after_prompt
            .iter()
            .any(|row| row.contains("auto-approved: session")),
        "the label: {rows_after_prompt:?}"
    );
    h.frame(&mut r, finished("tc1", true, 200));
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "sudo apt update"),
        1,
        "the panel is not drawn again: {rows:?}"
    );
    assert!(
        matches!(outcome, FrameOutcome::OpenPrompt(_)),
        "the prompt is handed back: {outcome:?}"
    );
}

#[test]
fn an_interrupt_shows_the_running_tool() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "Let me check.");
    h.frame(&mut r, started("tc1", "watch_shell", "s3 60s"));
    let mut md = MarkdownRenderer::new();
    flush_held_text(&mut md, &mut r, WIDTH);
    commit_running_tool_panel(&mut h.running, &mut r, &mut h.transcript);
    let rows = h.rows(&r);
    let text_at = text_row_index(&rows, "Let me check.");
    let tool_at = text_row_index(&rows, "s3 60s");
    assert!(text_at < tool_at, "the text, then the panel: {rows:?}");

    // With an asked call, only the text.
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.token(&mut r, "Let me check.");
    h.frame(&mut r, started("tc2", "shell", "make install"));
    h.frame(
        &mut r,
        Response::ApprovalPrompt(ApprovalPromptFrame {
            id: "tc2".to_string(),
            gate: "commands".to_string(),
            tool: "shell".to_string(),
            title: "run a command".to_string(),
            where_label: None,
            lines: vec!["make install".to_string()],
            diff: None,
            floor: false,
            not_safe: None,
            session_offer: None,
        }),
    );
    let mut md = MarkdownRenderer::new();
    flush_held_text(&mut md, &mut r, WIDTH);
    commit_running_tool_panel(&mut h.running, &mut r, &mut h.transcript);
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "make install"),
        0,
        "an asked call draws no panel: {rows:?}"
    );
}

#[test]
fn the_running_line_fits_every_width() {
    let t = running_tool::RunningTool::new(
        "tc1".to_string(),
        "shell".to_string(),
        format!("cmd {}", "x".repeat(300)),
    );
    let cjk = running_tool::RunningTool::new(
        "tc2".to_string(),
        "shell".to_string(),
        "漢字漢字漢字漢字漢字".to_string(),
    );
    let wide = running_tool::RunningTool::new(
        "tc3".to_string(),
        "shell".to_string(),
        ".cmd ".to_string() + &"漢".repeat(150),
    );
    for width in [20usize, 40, 80, 200] {
        for tool in [&t, &cjk, &wide] {
            let line = tool.live_line(std::time::Instant::now(), width);
            let w = crate::cli::render_ratatui::display_width(&line);
            assert!(w <= width, "width {width}: the line is {w} wide: {line:?}");
            let age = line.rsplit(" · ").next().unwrap_or("");
            assert!(
                !age.contains('…'),
                "width {width}: the age is whole: {line:?}"
            );
            assert!(
                line.ends_with("s") || age.is_empty(),
                "width {width}: the line ends with the age: {line:?}"
            );
        }
    }
}

/// The clock is the tool's, not the user's: the prompt's arrival leaves it
/// alone, and the answer restarts it.
#[test]
fn the_clock_restarts_when_the_user_answers() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "make install"));
    started_ago(&mut h, 60);
    h.frame(&mut r, approval_prompt("tc1", "make install"));
    let row = live_row(&mut r, &mut h);
    assert!(row.ends_with(" · 1m"), "the prompt is no answer: {row:?}");

    prompt_answered(&mut h.running, std::time::Instant::now());
    let row = live_row(&mut r, &mut h);
    assert!(row.ends_with(" · 0s"), "the answer restarts it: {row:?}");
}

/// The row as drawn, spinner included: a subject too long for it is cut and
/// the age stays whole.
#[test]
fn the_live_row_keeps_its_age_when_cut() {
    for subject in ["x".repeat(300), "漢".repeat(150)] {
        for width in [20u16, 40, 80, 120, 200] {
            for (secs, age) in [(75, " · 1m"), (12, " · 12s")] {
                let mut r = renderer(width, 24);
                let mut h = Harness::new();
                h.frame(&mut r, started("tc1", "shell", &subject));
                started_ago(&mut h, secs);
                let row = live_row(&mut r, &mut h);
                assert!(row.contains('…'), "width {width}: cut: {row:?}");
                assert!(row.ends_with(age), "width {width}: ends {age:?}: {row:?}");
            }
        }
    }
}

#[test]
fn a_multi_line_command_shows_its_first_line() {
    let script = "sleep 5\necho hi";
    for from_approval in [true, false] {
        let mut r = renderer(80, 24);
        let mut h = Harness::new();
        if from_approval {
            h.frame(&mut r, started("tc1", "shell", "a script"));
            h.frame(&mut r, approved("tc1", "safe", "matt@pinky:s0", &[script]));
        } else {
            h.frame(&mut r, started("tc1", "shell", script));
        }
        let row = live_row(&mut r, &mut h);
        assert!(row.contains("sleep 5 …"), "the first line, marked: {row:?}");
        assert!(!row.contains("echo hi"), "no later line: {row:?}");
    }
}

#[test]
fn a_finish_for_another_call_leaves_the_running_tool() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("a", "watch_shell", "s3 60s"));
    h.frame(&mut r, finished("b", true, 5));
    assert!(
        h.rows(&r).is_empty(),
        "nothing is committed: {:?}",
        h.rows(&r)
    );
    assert!(h.running.is_some(), "the tool is still running");
    assert_eq!(h.running.as_ref().map(|t| t.id.as_str()), Some("a"));
    h.frame(&mut r, finished("a", true, 900));
    let rows = h.rows(&r);
    assert!(
        rows.iter().any(|row| row.contains("✓ 0.9s")),
        "the panel commits on its own finish: {rows:?}"
    );
}

// ── M52 03b: the live lines ────────────────────────────────────────────

fn tool_output(id: &str, lines: &[&str]) -> Response {
    Response::ToolOutput {
        tool_call_id: id.to_string(),
        lines: lines.iter().map(|l| l.to_string()).collect(),
    }
}

/// The live region's six rows for a tick drawn with `h`'s state.
fn ticked_region(
    r: &mut RatatuiRenderer<ratatui::backend::TestBackend>,
    h: &mut Harness,
) -> Vec<String> {
    draw_spinner_tick(r, &mut 0, "", &mut h.sb, h.running.as_ref());
    crate::cli::render_ratatui::test_support::viewport_rows(r)
}

#[test]
fn a_running_command_shows_its_last_lines() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "cargo test"));
    h.frame(&mut r, tool_output("tc1", &["a", "b", "c", "d", "e"]));
    let region = ticked_region(&mut r, &mut h);
    let spinner = &region[0];
    assert!(
        spinner.contains("cargo test"),
        "the spinner row still names the command: {spinner:?}"
    );
    let shown: Vec<&str> = region[1..5]
        .iter()
        .map(|row| row.trim_end())
        .filter(|row| !row.trim().is_empty())
        .map(|row| row.trim())
        .collect();
    assert_eq!(
        shown,
        vec!["b", "c", "d", "e"],
        "the four newest lines, in order: {region:?}"
    );

    // A second `ToolOutput` replaces them.
    h.frame(&mut r, tool_output("tc1", &["x", "y"]));
    let region = ticked_region(&mut r, &mut h);
    let shown: Vec<&str> = region[1..5]
        .iter()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(
        shown,
        vec!["x", "y"],
        "the new tail replaces the old: {region:?}"
    );

    // Two lines: the other rows are blank.
    let blanks = region[3..5]
        .iter()
        .filter(|row| row.trim().is_empty())
        .count();
    assert_eq!(blanks, 2, "rows past the tail are blank: {region:?}");
}

#[test]
fn typing_ahead_brings_the_input_box_back() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "cargo test"));
    h.frame(&mut r, tool_output("tc1", &["a", "b", "c", "d", "e"]));

    let mut sb = std::mem::take(&mut h.sb);
    draw_spinner_tick(&mut r, &mut 0, "stop", &mut sb, h.running.as_ref());
    let region = crate::cli::render_ratatui::test_support::viewport_rows(&mut r);
    assert!(
        region.iter().any(|row| row.contains("stop")),
        "the box holds the typed text: {region:?}"
    );
    assert!(
        !region.iter().any(|row| row.trim() == "e"),
        "no live line while text is typed: {region:?}"
    );

    draw_spinner_tick(&mut r, &mut 0, "", &mut sb, h.running.as_ref());
    let region = crate::cli::render_ratatui::test_support::viewport_rows(&mut r);
    assert!(
        region[1..5].iter().any(|row| row.contains('e')),
        "the lines are back when the text is gone: {region:?}"
    );
    h.sb = sb;
}

#[test]
fn the_result_takes_the_place_of_the_live_lines() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "cargo test"));
    h.frame(&mut r, tool_output("tc1", &["test a ... ok"]));
    h.frame(&mut r, result("tc1", "test a ... ok\n"));
    // Before the `ToolFinished`: a tick shows the box, not the lines.
    draw_spinner_tick(&mut r, &mut 0, "", &mut h.sb, h.running.as_ref());
    let region = crate::cli::render_ratatui::test_support::viewport_rows(&mut r);
    assert!(
        region.iter().any(|row| row.contains('─')),
        "the box is back before the finish: {region:?}"
    );
    assert!(
        !region[1..5].iter().any(|row| row.contains("test a")),
        "the lines are gone: {region:?}"
    );

    h.frame(&mut r, finished("tc1", true, 500));
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "test a ... ok"),
        1,
        "the output is committed once: {rows:?}"
    );
    let transcript = h.transcript.blocks();
    let committed: Vec<String> = transcript
        .iter()
        .flat_map(|b| match b {
            crate::cli::transcript::Block::Output { full, .. } => {
                full.lines().map(String::from).collect()
            }
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(
        committed,
        vec!["test a ... ok"],
        "only the result's output is in the transcript: {committed:?}"
    );
}

#[test]
fn live_lines_of_another_call_are_not_shown() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "cargo test"));
    h.frame(&mut r, tool_output("other", &["not mine", "nor this"]));
    let region = ticked_region(&mut r, &mut h);
    assert!(
        !region
            .iter()
            .any(|row| row.contains("not mine") || row.contains("nor this")),
        "another call's lines are not drawn: {region:?}"
    );
    assert!(
        region[1..5].iter().any(|row| row.contains('─')),
        "the box is drawn instead: {region:?}"
    );
}

#[test]
fn live_lines_after_an_answered_prompt() {
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", "make install"));
    h.frame(&mut r, approval_prompt("tc1", "make install"));
    h.frame(&mut r, tool_output("tc1", &["compiling", "linking"]));
    prompt_answered(&mut h.running, std::time::Instant::now());
    let region = ticked_region(&mut r, &mut h);
    let shown: Vec<&str> = region[1..5]
        .iter()
        .map(|row| row.trim())
        .filter(|row| !row.is_empty())
        .collect();
    assert_eq!(
        shown,
        vec!["compiling", "linking"],
        "the lines show after the answer: {region:?}"
    );
    let rows = h.rows(&r);
    assert_eq!(
        text_row_count(&rows, "make install"),
        0,
        "the command's panel is not committed a second time: {rows:?}"
    );
}

#[test]
fn live_lines_fit_every_width() {
    let long = format!("{}·END", "x".repeat(200));
    let cjk = format!("漢{}漢", "y".repeat(100));
    let tabbed = "col1\tcol2\tend";
    for width in [20u16, 21, 39, 40, 41, 79, 80, 81, 119, 120] {
        for line in [&long, &cjk, &tabbed.to_string()] {
            let mut r = renderer(width, 24);
            let mut h = Harness::new();
            h.frame(&mut r, started("tc1", "shell", "w"));
            h.frame(&mut r, tool_output("tc1", &[line]));
            draw_spinner_tick(&mut r, &mut 0, "", &mut h.sb, h.running.as_ref());
            let region = crate::cli::render_ratatui::test_support::viewport_rows(&mut r);
            for (i, row) in region[1..5].iter().enumerate() {
                // A wide glyph occupies two buffer cells; the second reads as
                // a plain cell and inflates a naive string width. Skip the
                // cell after any wide glyph, as the terminal does.
                let mut row_width = 0usize;
                let mut skip = false;
                for ch in row.trim_end().chars() {
                    if skip {
                        skip = false;
                        continue;
                    }
                    let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
                    row_width += w;
                    skip = w > 1;
                }
                assert!(
                    row_width <= width as usize,
                    "width {width}: row {i} is too wide ({row_width}): {row:?}"
                );
                assert!(
                    !row.contains('\t'),
                    "width {width}: the tab is spaces: {row:?}"
                );
            }
            let body = region[1..5].join("");
            if line == &tabbed {
                assert!(
                    body.contains("col1    "),
                    "the tab expanded to the next 8-column stop: {body:?}"
                );
            }
        }
    }
}

#[test]
fn an_approved_command_is_shown_as_typed() {
    let command = "c".repeat(35);
    let mut r = renderer(80, 24);
    let mut h = Harness::new();
    h.frame(&mut r, started("tc1", "shell", &command));
    h.frame(&mut r, approval_prompt("tc1", &command));
    started_ago(&mut h, 5);
    let row = live_row(&mut r, &mut h);
    assert!(
        row.contains(&format!("\"{command}\"")),
        "the 35-character command whole, quoted, under the 40-column cut: {row:?}"
    );
}

#[test]
fn a_running_command_shows_a_cut_command_whole_at_40() {
    let command = "c".repeat(60);
    let mut t =
        running_tool::RunningTool::new("tc1".to_string(), "shell".to_string(), command.clone());
    t.asked = true;
    t.lines = vec![command];
    let line = t.live_line(std::time::Instant::now(), 80);
    assert!(line.contains("…"), "a longer command is cut: {line}");
    assert!(
        !line.contains(&"c".repeat(50)),
        "nothing past the cut: {line}"
    );
}
