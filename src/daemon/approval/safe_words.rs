//! Word-level expansion checks behind [`crate::daemon::approval::safe`] —
//! the amended Stage rule 3 of the safe-command classifier: line
//! continuations and the `$` forms bash expands without running code.

use super::safe::NotSafe;
use crate::daemon::utils::read_shell_word;

/// Remove backslash-newline line continuations the way bash does outside
/// single quotes: a `\` immediately followed by a newline (or `\r\n`)
/// joins the two lines into one. Inside single quotes bash keeps both
/// characters, so quoted spans are copied verbatim.
pub(crate) fn remove_line_continuations(stage: &str) -> String {
    let chars: Vec<char> = stage.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '\'' {
            let (_, next) = read_shell_word(&chars, i);
            out.extend(&chars[i..next]);
            i = next;
            continue;
        }
        if chars[i] == '\\' && chars.get(i + 1) == Some(&'\n') {
            i += 2;
            continue;
        }
        if chars[i] == '\\' && chars.get(i + 1) == Some(&'\r') && chars.get(i + 2) == Some(&'\n') {
            i += 3;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

/// Check one word's `$` expansions the way bash expands them: a `$`
/// outside single quotes is allowed only as `$NAME`, `${NAME}`, a
/// one-character special parameter, or a literal `$` at the end of a word
/// (or right before a closing `"`). Any other form — `${` with more after
/// the name, `$[`, `$'…'`, an unquoted `$"…"`, a `$NAME` with more text
/// after it that a parameter could join — makes the word a
/// `DeniedArgument` for `command`.
pub(crate) fn check_dollar_form(text: &str, command: &str) -> Result<(), NotSafe> {
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] != '$' {
            i += 1;
            continue;
        }
        i += 1;
        match bytes.get(i) {
            None => break, // a literal `$` at the end of the word
            Some('{') => {
                let mut j = i + 1;
                while j < bytes.len() && (bytes[j].is_alphanumeric() || bytes[j] == '_') {
                    j += 1;
                }
                if j == bytes.len() || bytes[j] != '}' {
                    return Err(denied(command, text));
                }
                i = j;
            }
            Some(c) if c.is_alphabetic() || *c == '_' => {
                let mut j = i;
                while j < bytes.len() && (bytes[j].is_alphanumeric() || bytes[j] == '_') {
                    j += 1;
                }
                if j != bytes.len() {
                    return Err(denied(command, text));
                }
                i = j;
            }
            Some('?' | '#' | '$' | '!' | '@' | '*' | '-' | '0'..='9') => {
                if i + 1 != bytes.len() {
                    return Err(denied(command, text));
                }
                i += 1;
            }
            Some(_) => return Err(denied(command, text)),
        }
    }
    Ok(())
}

fn denied(command: &str, word: &str) -> NotSafe {
    NotSafe::DeniedArgument {
        command: command.to_string(),
        word: word.to_string(),
    }
}
