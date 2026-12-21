//! The lines a running command shows the user while it runs (M52 03a): a
//! pure cut of the command's raw output tail, safe to draw in the chat.

use crate::ai::filter::mask_sensitive;
use crate::daemon::utils::{normalize_output, strip_sudo_prompts};
use crate::process::annotate_output;

/// At most this many lines go out in one tail.
const MAX_LINES: usize = 5;

/// Each line of a tail is cut to this many characters.
const MAX_LINE_CHARS: usize = 400;

/// The most bytes of raw output a tail is cut from. The read loop publishes
/// the last window of the command's output; anything older than this is not
/// what the user is looking at.
const WINDOW_BYTES: usize = 64 * 1024;

/// The lines a running command shows the user, from the raw bytes the read
/// loop has published so far.
///
/// The rules, in order: the window is cut to whole lines — the unfinished
/// last line is left out, because half a secret does not match the mask, and
/// the first line of a cut window is left out for the same reason. A `\r`
/// inside a line starts it again, so a progress bar shows its newest state.
/// Escape sequences and other control characters are annotated away
/// ([`annotate_output`]) and the result normalized ([`normalize_output`]).
/// sudo's own prompts go: the sentinel carries a number per run that this
/// tail does not know, so any `[de-sudo-prompt-N]` in the text is found and
/// [`strip_sudo_prompts`] takes the prompt out. [`mask_sensitive`] then runs
/// on the whole window, before the last [`MAX_LINES`] lines are taken — an
/// open private-key block that has not reached its `END` line cannot be
/// masked, so it is dropped: nothing after a begun `BEGIN` line shows. The
/// end marker never shows: it is `\x1f`-framed and gone before this runs, and
/// a caller passes only bytes this command printed.
pub fn tail(raw: &[u8]) -> Vec<String> {
    let window = &raw[raw.len().saturating_sub(WINDOW_BYTES)..];
    let whole = match window.iter().rposition(|b| *b == b'\n') {
        Some(at) => &window[..=at],
        None => return Vec::new(),
    };
    // The first line of a byte-cut window may be half a line; when the cut
    // landed mid-line, drop it.
    let cut = raw.len() > WINDOW_BYTES;
    let started = whole
        .iter()
        .position(|b| *b == b'\n')
        .map_or(whole.len(), |at| {
            if cut && at < whole.len() && at < whole.len() - 1 {
                at + 1
            } else {
                0
            }
        });
    let body = &whole[started..];
    let body = String::from_utf8_lossy(body).into_owned();
    let body = restart_at_carriage_returns(&body);
    let annotated = normalize_output(&annotate_output(&body));
    let mut text = annotated;
    if let Some(at) = text.find("[de-sudo-prompt-")
        && let Some(end) = text[at..].find(']')
    {
        let sentinel = text[at..=at + end].to_string();
        strip_sudo_prompts_str(&mut text, &sentinel);
    }
    let masked = mask_sensitive(&text);
    // A prompt strip leaves sudo's `[sudo: ] Password: ` shell behind, and
    // blank lines it made; neither is the command's output. Any line that
    // still reads as a password prompt goes whole.
    let lines: Vec<&str> = masked
        .lines()
        .filter(|l| {
            (!l.contains("Password:") || l.contains("SUDO_PROMPT")) && !l.contains('\u{1f}')
        })
        .collect();
    let masked = normalize_output(&lines.join("\n"));
    let mut lines: Vec<&str> = masked.lines().collect();
    // An open private-key block has no END line for the mask to close on:
    // nothing after its BEGIN line shows.
    if let Some(began) = lines.iter().rposition(|l| l.contains("-----BEGIN")) {
        lines.truncate(began + 1);
    }
    let start = lines.len().saturating_sub(MAX_LINES);
    lines[start..]
        .iter()
        .map(|l| cut_chars(l, MAX_LINE_CHARS))
        .collect()
}

/// Fold each line at its last `\r`: the text after it replaces what came
/// before, the way a terminal redraws a progress bar in place. A `\r`
/// immediately before the line's `\n` is the CRLF the PTY adds, not a
/// redraw, so it is trimmed before the fold.
fn restart_at_carriage_returns(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split('\n') {
        if !out.is_empty() {
            out.push('\n');
        }
        let line = line.strip_suffix('\r').unwrap_or(line);
        match line.rfind('\r') {
            Some(at) => out.push_str(&line[at + 1..]),
            None => out.push_str(line),
        }
    }
    out
}

/// [`strip_sudo_prompts`] works on bytes; the tail's text is already a
/// `String`, so run it through the byte form and take the text back.
fn strip_sudo_prompts_str(text: &mut String, sentinel: &str) {
    let mut bytes = std::mem::take(text).into_bytes();
    strip_sudo_prompts(&mut bytes, sentinel);
    *text = String::from_utf8_lossy(&bytes).into_owned();
}

/// Cut to at most `max` `char`s, keeping the head: a progress bar's newest
/// state and a log line's start are what names the line.
fn cut_chars(line: &str, max: usize) -> String {
    if line.chars().count() <= max {
        return line.to_string();
    }
    line.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tail_text(raw: &[u8]) -> String {
        tail(raw).join("\n")
    }

    #[test]
    fn a_tail_is_the_last_whole_lines() {
        let mut raw = Vec::new();
        for i in 0..7 {
            raw.extend_from_slice(format!("line-{i}\r\n").as_bytes());
        }
        assert_eq!(
            tail_text(&raw),
            "line-2\nline-3\nline-4\nline-5\nline-6",
            "only the last five whole lines show"
        );
        // The unfinished last line is left out: half a secret would not match
        // the mask.
        let mut raw = b"one\r\ntwo\r\nhalf".to_vec();
        assert_eq!(tail_text(&raw), "one\ntwo");
        // A long line is cut to 400 characters.
        let long = "x".repeat(500);
        raw.clear();
        raw.extend_from_slice(long.as_bytes());
        raw.extend_from_slice(b"\r\n");
        let out = tail(&raw);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].chars().count(), 400, "the line is cut to 400");
        // At most five lines even when more whole lines exist.
        let many = "a\r\n".repeat(40);
        assert_eq!(tail(many.as_bytes()).len(), 5);
        // A `\r` inside a line starts it again: a progress bar shows its
        // newest state.
        let bar = b"downloading 10%\rdownloading 90%\r\n".to_vec();
        assert_eq!(tail_text(&bar), "downloading 90%");
        // No output, no lines.
        assert!(tail(b"").is_empty());
        assert!(tail(b"no newline yet").is_empty());
    }

    #[test]
    fn a_tail_is_masked_before_it_is_cut() {
        // A secret on a shown line is masked.
        let raw = b"api_key=sk-abcdefghijklmnopqrstuvwx\r\n".to_vec();
        let out = tail_text(&raw);
        assert!(
            out.contains("<REDACTED>") && !out.contains("sk-abcdefghijklmnopqrstuvwx"),
            "the secret on a shown line is masked: {out:?}"
        );
        // A secret split over the unfinished last line does not show. The
        // half token matches no masking pattern alone (the `key=` form and
        // the 36-char `ghp_` form both need what the unfinished line cut
        // off), so only its absence keeps it out.
        let raw = b"token=ghp_123456789012345678901234567890123456\r\nghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdef".to_vec();
        let out = tail_text(&raw);
        assert!(
            !out.contains("ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdef"),
            "the unfinished last line never shows, so its half-secret cannot: {out:?}"
        );
        // An open private-key block shows nothing of the key: the mask needs
        // the END line.
        let raw = b"-----BEGIN OPENSSH PRIVATE KEY-----\r\nb3BlbnNzaC1rZXktdjEAAAAA\r\n".to_vec();
        let out = tail_text(&raw);
        assert!(
            !out.contains("b3BlbnNzaC1rZXktdjE"),
            "an open key block shows nothing of the key: {out:?}"
        );
        assert!(
            out.contains("-----BEGIN OPENSSH PRIVATE KEY-----"),
            "the BEGIN line itself still shows: {out:?}"
        );
        // The mask runs on the whole window, before the last five lines are
        // taken: masking after the cut would leave a half-secret on the first
        // shown line when the cut lands inside the masked form. A long
        // prefix of clean lines, then a secret line: both must read masked.
        let mut raw = b"clean\r\n".repeat(6);
        raw.extend_from_slice(b"password=hunter2secret\r\n");
        let out = tail_text(&raw);
        assert!(
            out.contains("<REDACTED>") && !out.contains("hunter2secret"),
            "a secret on the last line is masked: {out:?}"
        );
    }

    #[test]
    fn a_tail_holds_no_prompt_and_no_marker() {
        // sudo's own prompt goes: the sentinel's number is found in the text
        // and `strip_sudo_prompts` takes the prompt out, sudo and sudo-rs
        // forms both.
        let printed = "\r\n[de-sudo-prompt-4] \r\n".as_bytes();
        let mut raw = b"before\r\n".to_vec();
        raw.extend_from_slice(printed);
        let out = tail_text(&raw);
        assert!(
            !out.contains("[de-sudo-prompt-4]") && !out.contains("Password"),
            "sudo's own prompt never shows: {out:?}"
        );
        assert_eq!(out, "before", "the prompt's line goes whole");
        // sudo-rs prints the sentinel (which itself carries brackets) inside
        // its own: `[sudo: [de-sudo-prompt-4]] Password: `. The strip leaves
        // the outer `[sudo: ] Password: ` shell behind; the tail takes the
        // whole prompt line away instead — the prompt's line is never
        // the command's output.
        let sudo_rs = "\r\n[sudo: [de-sudo-prompt-4]] Password: \r\n".as_bytes();
        let mut raw = b"before\r\n".to_vec();
        raw.extend_from_slice(sudo_rs);
        let out = tail_text(&raw);
        assert!(
            !out.contains("Password") && !out.contains("de-sudo-prompt"),
            "sudo-rs' bracketed prompt never shows either: {out:?}"
        );
        assert_eq!(out, "before", "the prompt's line goes whole: {out:?}");
        // Escape sequences and other control characters go.
        let raw = b"\x1b[31mfailed\x1b[0m\r\n\x1b]0;title\x07body\r\n".to_vec();
        let out = tail_text(&raw);
        assert!(
            !out.contains('\x1b') && !out.contains('\x07'),
            "no escape or control characters survive: {out:?}"
        );
        assert!(
            out.contains("failed"),
            "the annotated text keeps the words: {out:?}"
        );
        // The end marker never shows: the read loop has taken it out of the
        // window before this runs, and the marker's `\x1f` framing never
        // survives annotate_output.
        let raw = b"done\r\n\x1fDE_END de-abc 0\x1f\r\n".to_vec();
        let out = tail_text(&raw);
        assert!(
            !out.contains("DE_END") && !out.contains('\x1f'),
            "the end marker never shows: {out:?}"
        );
    }
}
