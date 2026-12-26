//! The ratatui approval primitives and prompt functions: reading an
//! approval, and the tool-call, credential, pane, yes/no, write and
//! edit-file prompts.

use super::*;

// ── Ratatui interactive approval primitives ──────────────────────────────────

/// The sentinel `read_approval_input_with` returns on a Ctrl+O first key:
/// not an answer, a request to open the viewer.
pub(super) const VIEW_SIGNAL: &str = "\u{0f}";

/// What one key does to the approval line or the credential value. Pure
/// step functions the tests drive with `Key` sequences; the async readers
/// only loop `read_key` → step → redraw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ApprovalStep {
    /// Keep editing: nothing to submit yet.
    Pending,
    /// Submit this text (empty for a deny).
    Done(String),
    /// Open the transcript viewer (Ctrl+O where viewing is offered).
    View,
}

/// One key against the approval line (PE decision 2026-11-01: y/n/a take
/// effect on Enter). Every key edits the line and only Enter submits it, so
/// a redirect typed as `abort that` never approves. The submitted text goes
/// to `parse_approval_response` unchanged. A paste is one value whose CR/LF
/// become spaces; it never submits. Ctrl+C and a bare Escape submit the
/// empty line. `offered` is whether Ctrl+O opens the diff viewer (the write
/// and edit prompts).
pub(super) fn approval_step(
    line: &mut crate::cli::input::InputLine,
    key: &Key,
    offered: bool,
) -> ApprovalStep {
    match key {
        Key::Enter => ApprovalStep::Done(line.as_str()),
        Key::Char('\x1b') | Key::CtrlC => {
            line.clear();
            ApprovalStep::Done(String::new())
        }
        Key::CtrlO if offered => ApprovalStep::View,
        Key::Char(c) if !c.is_control() => {
            line.insert(*c);
            ApprovalStep::Pending
        }
        Key::Backspace => {
            line.backspace();
            ApprovalStep::Pending
        }
        Key::Paste(text) => {
            let flat: String = text
                .chars()
                .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                .collect();
            line.insert_str(&flat);
            ApprovalStep::Pending
        }
        _ => ApprovalStep::Pending,
    }
}

/// One key against the credential value: a printable `Char` or a paste (its
/// CR/LF removed) appends, Backspace removes one char, Enter submits,
/// Ctrl+C and a bare Escape clear the value and submit it empty. Everything
/// else is ignored. No deadline: the prompt has none today and gets none.
pub(super) fn credential_step(value: &mut String, key: &Key) -> ApprovalStep {
    match key {
        Key::Enter => ApprovalStep::Done(std::mem::take(value)),
        Key::Char('\x1b') | Key::CtrlC => {
            value.clear();
            ApprovalStep::Done(String::new())
        }
        Key::Char(c) if !c.is_control() => {
            value.push(*c);
            ApprovalStep::Pending
        }
        Key::Backspace => {
            value.pop();
            ApprovalStep::Pending
        }
        Key::Paste(text) => {
            value.extend(text.chars().filter(|&c| c != '\n' && c != '\r'));
            ApprovalStep::Pending
        }
        _ => ApprovalStep::Pending,
    }
}

/// Map a key event to a stream outcome the interrupt filter must not
/// swallow. FocusGained (ESC [ I) means the user switched back to this
/// pane and the viewport may need re-pinning; Ctrl+O opens the transcript
/// viewer mid-turn (the transcript holds everything up to this moment).
pub(super) fn key_outcome(key: &Key) -> Option<StreamOutcome> {
    match key {
        Key::FocusGained => Some(StreamOutcome::Reanchor),
        Key::CtrlO => Some(StreamOutcome::OpenViewer),
        Key::CtrlB => Some(StreamOutcome::HandOffNow),
        _ => None,
    }
}

/// Bottom-border label for a finished tool: "✓ 1.2s" / "✗ 0.5s".
pub(super) fn tool_runtime_label(ok: bool, elapsed_ms: u64) -> String {
    let status = if ok { "✓" } else { "✗" };
    format!("{status} {:.1}s", elapsed_ms as f64 / 1000.0)
}

pub(super) fn parse_approval_response(input: &str) -> (bool, bool, Option<String>) {
    let trimmed = input.trim();
    let lower = trimmed.to_lowercase();
    match lower.as_str() {
        "y" | "yes" => (true, false, None),
        "n" | "no" | "" => (false, false, None),
        "a" => (true, true, None),
        _ => (false, false, Some(trimmed.to_string())),
    }
}

/// One bounded read: `None` at the deadline, `None` at EOF, `Some(v)` when a
/// value arrives in time. The deadline seam behind the approval reads
/// (F7); named for its original byte reader. Generic over the read's
/// `Option` payload so both the byte-level and key-level readers share it.
pub(crate) async fn read_byte_by<F, T>(deadline: tokio::time::Instant, fut: F) -> Option<T>
where
    F: std::future::Future<Output = Option<T>>,
{
    tokio::time::timeout_at(deadline, fut).await.ok().flatten()
}

/// One bounded key read: `None` at the deadline, `None` at EOF, `Some(k)`
/// when a key arrives in time. Wraps the generic [`read_byte_by`] seam.
async fn read_key_by(deadline: tokio::time::Instant, stdin: &AsyncStdin) -> Option<Key> {
    read_byte_by(deadline, read_key(stdin)).await
}

/// Read the approval line through `read_key`, rendering the panel and input
/// in the live region (not scrollback). Bounded by `deadline`: past it the
/// function returns `None` (F7) so the caller commits the timeout and its
/// denial reaches a daemon still waiting, and the next line typed never
/// fails `Broken pipe`. `offered` is whether Ctrl+O opens the diff viewer:
/// a press returns [`VIEW_SIGNAL`] instead of an answer.
pub(super) async fn read_approval_input_panel(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    title: &str,
    session_label: &str,
    status: &crate::cli::status_bar::StatusModel,
    deadline: tokio::time::Instant,
    offered: bool,
) -> Option<String> {
    read_approval_input_with(renderer, stdin, deadline, offered, |r, line| {
        let _ = r.draw_approval_panel(title, session_label, line, status);
    })
    .await
}

/// The approval reader both prompt shapes share: loop `read_key` →
/// [`approval_step`] → redraw. `redraw` paints the current input; it runs
/// once on entry and after every edit. Returns the submitted text — the
/// empty string on Ctrl+C, a bare Escape or Enter on an empty line — and
/// `None` when the deadline passes. A `ApprovalStep::View` is not returned
/// here: `viewing` is false for both shapes that call this, so Ctrl+O is
/// ignored.
async fn read_approval_input_with(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    deadline: tokio::time::Instant,
    viewing: bool,
    redraw: impl Fn(
        &mut crate::cli::render_ratatui::RatatuiRendererStdout,
        &crate::cli::input::InputLine,
    ),
) -> Option<String> {
    use crate::cli::input::InputLine;

    // Initial draw with empty input.
    let mut line = InputLine::new();
    redraw(renderer, &line);

    loop {
        let key = read_key_by(deadline, stdin).await?;
        match approval_step(&mut line, &key, viewing) {
            ApprovalStep::Pending => redraw(renderer, &line),
            ApprovalStep::Done(text) => return Some(text),
            ApprovalStep::View => return Some(String::from(VIEW_SIGNAL)),
        }
    }
}

/// The credential reader: loop `read_key` over [`credential_step`], returning
/// the submitted value or `None` at EOF. A Ctrl+O is ignored: a credential
/// is never an answer that opens the viewer.
pub(super) async fn read_credential_with(
    stdin: &AsyncStdin,
    mut redraw: impl FnMut(&str),
) -> Option<String> {
    let mut value = String::new();
    redraw(&value);

    loop {
        let key = read_key(stdin).await?;
        match credential_step(&mut value, &key) {
            ApprovalStep::Pending => redraw(&value),
            ApprovalStep::Done(text) => return Some(text),
            ApprovalStep::View => {}
        }
    }
}

pub(super) async fn prompt_credential_ratatui(
    renderer: &mut crate::cli::render_ratatui::RatatuiRendererStdout,
    stdin: &AsyncStdin,
    status: &crate::cli::status_bar::StatusModel,
    prompt: &str,
) -> String {
    let _ = renderer.commit(&format!("\n⚠ {}\n", prompt));

    // Read the credential in the live region, showing one • per char: the
    // display is rebuilt from the real value on every edit, so a paste that
    // changes the length cannot desync the mask.
    let prompt_text = "  Password: ";
    let mut cred_display = crate::cli::input::InputLine::new();
    let credential = read_credential_with(stdin, |value| {
        cred_display.clear();
        for _ in 0..value.chars().count() {
            cred_display.insert('•');
        }
        let _ = renderer.draw_credential_panel("sudo password", prompt, &cred_display, status);
    })
    .await
    .unwrap_or_default();

    // Commit the final masked line to scrollback.
    let _ = renderer.commit(&format!("{}\n", prompt_text));
    credential
}
