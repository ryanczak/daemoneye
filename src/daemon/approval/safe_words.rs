//! Text- and word-level checks behind [`crate::daemon::approval::safe`]:
//! how an interactive bash reads the command text before it parses it
//! (line continuations, history expansion, comments, quotes, control
//! characters), and the `$` forms bash expands without running code.

use super::safe::NotSafe;

/// Read `cmd` the way an interactive bash reads it before parsing, and
/// return the text every later rule reads (Global rule 0). Bash removes a
/// backslash-newline outside single quotes before it reads anything else,
/// so this does too. A single-quoted span runs from an unquoted,
/// unescaped `'` to the next `'`; a `'` inside double quotes or after a
/// backslash is not a quote; `$'…'` is an ANSI-C quote whose backslash
/// escapes a `'`.
///
/// It fails closed on what the PTY's interactive bash may read differently
/// from the classifier:
/// - a `!` outside single quotes, or inside a single-quoted span that
///   crosses a line, and a `^` at the start of a line — history expansion
///   rewrites them before the line is parsed, and an unquoted `$"…"`, whose
///   translation bash expands again → `Substitution`;
/// - a comment (an unquoted `#` starting a word): bash ends it at the
///   newline even after a backslash, and quote characters inside it would
///   change how the rest is read → `Unreadable`;
/// - an unclosed quote, a trailing backslash, or a backslash-newline inside
///   `$'…'` → `Unreadable`.
pub(crate) fn read_command_text(cmd: &str) -> Result<String, NotSafe> {
    let chars: Vec<char> = cmd.chars().collect();
    if chars
        .iter()
        .enumerate()
        .any(|(i, c)| *c == '^' && (i == 0 || chars[i - 1] == '\n'))
    {
        return Err(NotSafe::Substitution);
    }
    let mut out = String::new();
    let mut quote = Quote::None;
    let mut single_crossed_a_line = false;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        match quote {
            Quote::Single => {
                match c {
                    '\'' => quote = Quote::None,
                    '\n' => single_crossed_a_line = true,
                    '!' if single_crossed_a_line => return Err(NotSafe::Substitution),
                    _ => {}
                }
                out.push(c);
                i += 1;
                continue;
            }
            Quote::AnsiC => {
                match (c, next) {
                    ('\\', Some('\n')) | ('\\', None) => return Err(NotSafe::Unreadable),
                    ('\\', Some(n)) => {
                        out.push(c);
                        out.push(n);
                        i += 2;
                        continue;
                    }
                    ('\'', _) => quote = Quote::None,
                    ('!', _) => return Err(NotSafe::Substitution),
                    _ => {}
                }
                out.push(c);
                i += 1;
                continue;
            }
            Quote::None | Quote::Double => {}
        }
        match (c, next) {
            ('\\', Some('\n')) => {
                i += 2;
                continue;
            }
            ('\\', Some(n)) => {
                out.push(c);
                out.push(n);
                i += 2;
                continue;
            }
            ('\\', None) => return Err(NotSafe::Unreadable),
            ('!', _) => return Err(NotSafe::Substitution),
            _ => {}
        }
        if let Quote::Double = quote {
            if c == '"' {
                quote = Quote::None;
            }
            out.push(c);
            i += 1;
            continue;
        }
        match (c, next) {
            // bash re-expands a `$"…"` locale translation as a double-quoted
            // string, so its text is not what the classifier reads.
            ('$', Some('"')) => return Err(NotSafe::Substitution),
            ('$', Some('\'')) => {
                quote = Quote::AnsiC;
                out.push_str("$'");
                i += 2;
                continue;
            }
            ('\'', _) => {
                quote = Quote::Single;
                single_crossed_a_line = false;
            }
            ('"', _) => quote = Quote::Double,
            ('#', _) if starts_a_word(out.chars().last()) => return Err(NotSafe::Unreadable),
            _ => {}
        }
        out.push(c);
        i += 1;
    }
    match quote {
        Quote::None => Ok(out),
        _ => Err(NotSafe::Unreadable),
    }
}

/// True when a character after `prev` starts a new shell word: at the
/// start of the text, or after whitespace or a metacharacter.
fn starts_a_word(prev: Option<char>) -> bool {
    match prev {
        None => true,
        Some(p) => p.is_whitespace() || matches!(p, ';' | '&' | '|' | '(' | ')' | '<' | '>'),
    }
}

/// True when `cmd` holds a control character other than a newline. The
/// command is typed into an interactive bash through a PTY, where readline
/// acts on them: a tab completes, a carriage return accepts the line, an
/// escape starts a key binding.
pub(crate) fn has_control_character(cmd: &str) -> bool {
    cmd.chars().any(|c| c.is_control() && c != '\n')
}

/// True when an input-redirection target may open a network connection:
/// bash itself treats `/dev/tcp/…` and `/dev/udp/…` as sockets, so a
/// `/dev/` target with a `$` in it is refused too.
pub(crate) fn is_network_target(target: &str) -> bool {
    target.starts_with("/dev/tcp/")
        || target.starts_with("/dev/udp/")
        || (target.starts_with("/dev/") && target.contains('$'))
}

#[derive(Clone, Copy)]
enum Quote {
    None,
    Single,
    Double,
    AnsiC,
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
