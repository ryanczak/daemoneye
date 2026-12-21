//! The lines a running command shows the user while it runs (M52 03a): a
//! pure cut of the command's raw output tail, safe to draw in the chat.

use crate::ai::filter::mask_sensitive;
use crate::daemon::utils::{normalize_output, strip_sudo_prompts, sudo_sentinel};
use crate::process::annotate_output;
use std::collections::BTreeSet;

/// At most this many lines go out in one tail.
const MAX_LINES: usize = 5;

/// Each line of a tail is cut to this many characters.
const MAX_LINE_CHARS: usize = 400;

/// The lines a running command shows the user, from the output the read loop
/// has published so far (whole lines, but for the last one).
///
/// Text counts once its `\n` or `\r` has come: half a secret does not match
/// the mask. A `\r` starts the line again, so a progress bar shows the last
/// state it finished drawing. sudo's prompts, escape sequences and control
/// characters go. The mask runs on all of it before the last lines are taken,
/// and a private key that has begun and not ended shows nothing after its
/// `BEGIN`, because the mask needs the `END`.
pub(crate) fn tail(raw: &[u8]) -> Vec<String> {
    let Some(end) = raw.iter().rposition(|b| matches!(b, b'\n' | b'\r')) else {
        return Vec::new();
    };
    let mut output = raw[..=end].to_vec();
    strip_prompts(&mut output);
    let drawn = last_state_of_each_line(&String::from_utf8_lossy(&output));
    let plain: String = annotate_output(&drawn)
        .chars()
        .filter(|c| matches!(c, '\n' | '\t') || !c.is_control())
        .collect();
    let mut text = mask_sensitive(&normalize_output(&plain));
    // A whole key is masked by now, so a header left over has lost its other
    // end: an `END` to the window's start, a `BEGIN` to what is yet to come.
    if let Some(ended) = key_headers(&text, "-----END ").last() {
        text.drain(..ended);
    }
    let open = key_headers(&text, "-----BEGIN ").next();
    text.truncate(open.unwrap_or(text.len()));
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(MAX_LINES)..]
        .iter()
        .map(|line| line.chars().take(MAX_LINE_CHARS).collect())
        .collect()
}

/// Take sudo's prompts out. The number in the sentinel is the run's, so it is
/// read from the output.
fn strip_prompts(output: &mut Vec<u8>) {
    const BEFORE: &str = "[de-sudo-prompt-";
    let text = String::from_utf8_lossy(output);
    let runs: BTreeSet<usize> = text
        .match_indices(BEFORE)
        .filter_map(|(at, _)| text[at + BEFORE.len()..].split_once(']')?.0.parse().ok())
        .collect();
    for run in runs {
        strip_sudo_prompts(output, &sudo_sentinel(run));
    }
}

/// Each line as a terminal shows it after its last `\r`. The `\r` before a
/// `\n` is the terminal's own.
fn last_state_of_each_line(text: &str) -> String {
    let lines: Vec<&str> = text
        .split('\n')
        .map(|line| {
            let line = line.trim_end_matches('\r');
            line.rsplit_once('\r').map_or(line, |(_, last)| last)
        })
        .collect();
    lines.join("\n")
}

/// Where each private key header that starts with `mark` ends.
fn key_headers<'t>(text: &'t str, mark: &'t str) -> impl Iterator<Item = usize> + 't {
    text.match_indices(mark).filter_map(move |(at, _)| {
        let kind = at + mark.len();
        let end = kind + text[kind..].find("-----")?;
        text[kind..end]
            .contains("PRIVATE KEY")
            .then_some(end + "-----".len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tail_is_the_last_whole_lines() {
        for (raw, shown) in [
            ("1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n", "3|4|5|6|7"),
            ("one\r\ntwo\r\nhalf", "one|two"),
            ("no newline yet", ""),
            ("", ""),
            ("a 10%\ra 90%\r\ndone\r\n", "a 90%|done"),
            // A bar that has printed no newline shows its last finished state.
            ("start\r\na 10%\ra 20%\ra 3", "start|a 20%"),
            ("\ra 10%\ra 20%", "a 10%"),
            ("crlf twice\r\r\nnext\r\n", "crlf twice|next"),
        ] {
            assert_eq!(tail(raw.as_bytes()).join("|"), shown, "{raw:?}");
        }
        let out = tail(format!("{}\r\n", "é".repeat(500)).as_bytes());
        assert_eq!(out, ["é".repeat(400)]);
    }

    #[test]
    fn a_tail_is_masked_before_it_is_cut() {
        const HALF: &str = "ghp_ABCDEFGHIJKLMNOPQRSTUVWXYZabcdef";
        let key = |kind: &str, end: &str| format!("-----BEGIN {kind}-----\r\nKEYBODY\r\n{end}");
        let open = key("OPENSSH PRIVATE KEY", "");
        let closed = "-----END RSA PRIVATE KEY-----\r\n";
        let long_key = format!(
            "-----BEGIN RSA PRIVATE KEY-----\r\n{}{closed}next\r\n",
            "KEYBODY\r\n".repeat(8)
        );
        let certificate = key("CERTIFICATE", "-----END CERTIFICATE-----\r\nafter\r\n");
        for (raw, secret, shown) in [
            (
                "password=hunter2secret\r\n".to_string(),
                "hunter2",
                "<REDACTED>",
            ),
            // Half a token matches no pattern, so only leaving it out hides it.
            (format!("ok\r\n{HALF}"), HALF, "ok"),
            // Its header is above the last five lines.
            (long_key, "KEYBODY", "<PRIVATE_KEY>|next"),
            (
                open.clone(),
                "KEYBODY",
                "-----BEGIN OPENSSH PRIVATE KEY-----",
            ),
            // Its header has left the window.
            (format!("KEYBODY\r\n{closed}next\r\n"), "KEYBODY", "|next"),
            // Another block after the open key.
            (
                format!("{open}{certificate}"),
                "KEYBODY",
                "-----BEGIN OPENSSH PRIVATE KEY-----",
            ),
            // Not a private key: it hides nothing.
            (
                certificate.clone(),
                "no secret",
                "-----BEGIN CERTIFICATE-----|KEYBODY|-----END CERTIFICATE-----|after",
            ),
        ] {
            let out = tail(raw.as_bytes()).join("|");
            assert!(!out.contains(secret), "{raw:?}: {out}");
            assert_eq!(out, shown, "{raw:?}");
        }
    }

    #[test]
    fn a_tail_holds_no_prompt_and_no_marker() {
        for (raw, shown) in [
            ("a\r\n[de-sudo-prompt-4] \r\nb\r\n", "a|b"),
            (
                "a\r\n[sudo: [de-sudo-prompt-4]] Password: \r\nreal line\r\n",
                "a|real line",
            ),
            ("[de-sudo-prompt-4]\r\n[de-sudo-prompt-31]\r\nb\r\n", "b"),
            // The prompt on screen has no newline yet.
            ("a\r\n[sudo: [de-sudo-prompt-4]] Password: ", "a"),
            // The command's own words stay.
            ("checking Password:\r\n", "checking Password:"),
            (
                "\x1b[31mfailed\x1b[0m\r\n\x1b]0;title\x07bo\x08dy\r\n",
                "[ERROR: failed]|body",
            ),
            // The marker's line has no newline when the read loop sees it.
            ("a\r\n\x1fDE_END de-abc 0", "a"),
        ] {
            assert_eq!(tail(raw.as_bytes()).join("|"), shown, "{raw:?}");
        }
    }
}
