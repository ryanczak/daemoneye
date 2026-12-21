//! Which commands could end the shell they run in, and how to run one so it
//! does not: `make || exit 1` typed into a session's shell closes it, and the
//! directory, the variables and the sudo authorization go with it.

use super::sudo::{COMMAND_KEYWORDS, is_assignment, is_redirected_fd, read_shell_word};

/// What the words after the current command word mean.
#[derive(Clone, Copy, PartialEq)]
enum Args {
    Plain,
    /// After `exec`: any word that is not a redirection is a program.
    Exec,
    /// After `set`: its options.
    Set,
    /// After `set … -o` (true) or `+o` (false): an option's name.
    SetName(bool),
}

/// `cmd` as it is typed into a shell named `shell_name`: in a subshell when it
/// could end the shell, `None` when it runs as given. The closing parenthesis
/// is on its own line for the reason `wrap_command`'s brace is. fish and csh
/// have no such subshell.
pub fn in_subshell(cmd: &str, shell_name: &str) -> Option<String> {
    (crate::shell::exit_var(shell_name) == "$?" && can_end_shell(cmd))
        .then(|| format!("( {cmd}\n)"))
}

/// True when a command word of `cmd` is `exit` or `logout`, an `exec` of a
/// program, or a `set` that turns `errexit` or `nounset` on. An unset
/// variable under `nounset`, or a `${x:?}`, does not end an interactive shell
/// but drops the rest of the typed line, the end marker with it. What already runs in a
/// subshell or a substitution does not count, and neither does quoted text, a
/// comment or a heredoc's body.
///
/// It does not fail closed: a word it cannot resolve is not an `exit`. A
/// subshell loses the command's `cd`, so a wrong yes has a cost too.
pub fn can_end_shell(cmd: &str) -> bool {
    let chars: Vec<char> = cmd.chars().collect();
    let next = |i: usize| chars.get(i + 1).copied();
    let blanks = |i: usize| {
        i + chars[i.min(chars.len())..]
            .iter()
            .take_while(|c| matches!(c, ' ' | '\t'))
            .count()
    };
    let mut i = 0;
    let mut at_command = true;
    let mut args = Args::Plain;
    // One entry per open parenthesis: whether the word after it closes is a
    // command word.
    let mut open: Vec<bool> = Vec::new();
    let mut heredocs: Vec<(String, bool)> = Vec::new();

    while i < chars.len() {
        match chars[i] {
            '\n' => {
                (at_command, args) = (true, Args::Plain);
                i += 1;
                for (delimiter, tabs) in heredocs.drain(..) {
                    i = after_heredoc(&chars, i, &delimiter, tabs);
                }
            }
            ';' | '|' | '\r' => {
                (at_command, args) = (true, Args::Plain);
                i += 1;
            }
            ' ' | '\t' => i += 1,
            '\\' if next(i) == Some('\n') => i += 2,
            '&' if next(i) != Some('>') => {
                (at_command, args) = (true, Args::Plain);
                i += 1;
            }
            '#' => {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            }
            '<' if next(i) == Some('<') && next(i + 1) != Some('<') => {
                i += 2;
                let tabs = chars.get(i) == Some(&'-');
                let (word, end) = read_shell_word(&chars, blanks(i + usize::from(tabs)));
                heredocs.push((word.text, tabs));
                i = end;
            }
            // A redirection and its target are not words of the command.
            '&' | '<' | '>' => {
                i += 1;
                while matches!(chars.get(i), Some('<' | '>' | '&' | '|')) {
                    i += 1;
                }
                (_, i) = read_shell_word(&chars, blanks(i));
            }
            '`' => {
                if args == Args::Exec && open.is_empty() {
                    return true;
                }
                at_command &= i > 0 && chars[i - 1] == '=';
                i += 1;
                while i < chars.len() && chars[i] != '`' {
                    i += 1;
                }
                i += 1;
            }
            '$' | '(' if arithmetic_end(&chars, i).is_some() => {
                i = arithmetic_end(&chars, i).unwrap_or(chars.len());
            }
            '$' if next(i) == Some('(') => {
                if args == Args::Exec && open.is_empty() {
                    return true;
                }
                open.push(false);
                at_command = true;
                i += 2;
            }
            '(' => {
                // `x=$(…)`, `<(…)` and `a=(…)` are part of a word. After
                // `(…)` and `f()` a command can follow.
                let in_word = i > 0 && matches!(chars[i - 1], '$' | '<' | '>' | '=');
                open.push(at_command || !in_word);
                at_command = true;
                i += 1;
            }
            // With nothing open it ends a `case` pattern.
            ')' => {
                (at_command, args) = (open.pop().unwrap_or(true), Args::Plain);
                i += 1;
            }
            _ => {
                let (word, end) = read_shell_word(&chars, i);
                i = end;
                let text = word.text.as_str();
                let is_fd = matches!(chars.get(i), Some('<' | '>')) && is_redirected_fd(text);
                if is_fd || !open.is_empty() {
                    continue;
                }
                if text.contains("${") && text.contains(":?") {
                    return true;
                }
                match args {
                    Args::Exec => return true,
                    Args::SetName(on) => {
                        if on && matches!(text, "errexit" | "nounset") {
                            return true;
                        }
                        args = Args::Set;
                    }
                    Args::Set => {
                        let on = text.starts_with('-');
                        if text == "--" || !(on || text.starts_with('+')) {
                            args = Args::Plain;
                        } else if on && text.contains(['e', 'u']) {
                            return true;
                        } else if text.contains('o') {
                            args = Args::SetName(on);
                        }
                    }
                    Args::Plain if at_command => match text {
                        "exit" | "logout" => return true,
                        "exec" => (at_command, args) = (false, Args::Exec),
                        "set" => (at_command, args) = (false, Args::Set),
                        "builtin" | "command" | "time" => {}
                        _ => at_command = COMMAND_KEYWORDS.contains(&text) || is_assignment(text),
                    },
                    // `function die { exit 1; }`
                    Args::Plain => at_command = text == "{",
                }
            }
        }
    }
    false
}

/// The index after `$((…))` or `((…))` when one starts at `i`: its `<<` is a
/// shift, not a heredoc.
fn arithmetic_end(chars: &[char], i: usize) -> Option<usize> {
    let start = i + usize::from(chars[i] == '$');
    if chars.get(start..start + 2) != Some(&['(', '(']) {
        return None;
    }
    let inner = chars[start..].windows(2).position(|w| w == [')', ')'])?;
    Some(start + inner + 2)
}

/// The index after a heredoc's delimiter line, the body starting at `i`.
fn after_heredoc(chars: &[char], mut i: usize, delimiter: &str, tabs: bool) -> usize {
    while i < chars.len() {
        let len = chars[i..].iter().take_while(|c| **c != '\n').count();
        let line: String = chars[i..i + len].iter().collect();
        i = (i + len + 1).min(chars.len());
        let line = if tabs {
            line.trim_start_matches('\t')
        } else {
            &line
        };
        if line == delimiter {
            // Its newline ended the command line before it, so what follows
            // starts a command, as the caller already has it.
            break;
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_that_can_end_the_shell_is_recognised() {
        for cmd in [
            "exit",
            "exit 3",
            "logout",
            "make || exit 1",
            "make && \\\n  exit 1",
            "cd /x && ./run; exit $?",
            "set -euo pipefail\nmake",
            "set -x -e; make",
            "set -o errexit; x",
            "set -u; echo $NOPE",
            "set -o nounset; echo $NOPE",
            "echo \"${NOPE:?missing}\"",
            "if ! x; then exit 2; fi",
            "false || { echo no; exit 1; }",
            "die() { echo no; exit 1; }; die",
            "function die { exit 1; }; die",
            "case $x in a) exit 1;; esac",
            "exec ls",
            "exec 2>&1 ls",
            "X=$(date) exit 1",
            "> /tmp/out exit 1",
            "echo $((1<<2))\nexit 1",
            "cat <<EOF\nbody\nEOF\nexit 4",
            "(cd /x); exit 1",
        ] {
            assert!(can_end_shell(cmd), "{cmd:?}");
        }
        for cmd in [
            "echo exit",
            "echo $(date) exit",
            "grep 'set -e' f",
            "git log --exit-code",
            "bash -c 'exit 3'",
            "trap 'rm f' EXIT",
            "set -x",
            "set +e",
            "set +u",
            "set -o pipefail; a | b",
            "echo ${X:-?}",
            "set -- -e",
            "exec 3>log",
            "exec > /tmp/log 2>&1",
            "exec {fd}>log",
            "systemctl status exit.service",
            "(exit 3)",
            "x=$(false || exit 1)",
            "x=`exit 1`",
            "cd /x # exit 1",
            "cat > s.sh <<'EOF'\n#!/bin/sh\nset -e\nexit 1\nEOF\ncd /x",
            "cat <<-E\n\texit\n\tE",
            "command -v exit",
        ] {
            assert!(!can_end_shell(cmd), "{cmd:?}");
        }
    }

    #[test]
    fn only_a_shell_with_subshells_gets_one() {
        assert_eq!(
            in_subshell("exit 3", "bash").as_deref(),
            Some("( exit 3\n)")
        );
        assert_eq!(in_subshell("exit 3", "/usr/bin/fish"), None);
        assert_eq!(in_subshell("cd /x", "bash"), None);
    }
}
