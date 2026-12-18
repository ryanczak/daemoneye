//! The read-only command classifier behind `[approvals] commands = "safe"`.
//!
//! `classify_command` decides whether a command string is safe to run
//! without asking: read-only commands run, everything else asks. It fails
//! closed — anything it cannot read for certain is not safe, because a
//! command wrongly called safe runs with no prompt while a command wrongly
//! called not safe only asks.
//!
//! The classifier is pure and host-agnostic. Phase 02 adds the
//! `safe_commands` config, phase 03 the policy engine, phase 05a the
//! caller in `run_terminal_command`.

use std::fmt;

use super::safe_words::{check_dollar_form, remove_line_continuations};
use crate::daemon::utils::{
    ShellWord, is_assignment, is_elevator, is_word_delimiter, read_shell_word,
};

#[path = "safe_table.rs"]
mod table;
use table::{
    DMESG_DENIED, DOCKER_SUBCOMMANDS, FIND_DENIED, GIT_SUBCOMMANDS, IP_OBJECTS, IP_VALUELESS,
    JOURNALCTL_DENIED, KUBECTL_SUBCOMMANDS, PLAIN, SYSTEMCTL_SUBCOMMANDS, SYSTEMCTL_VALUELESS,
};

/// Why a command is not safe to run without asking.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotSafe {
    /// The command string is empty or whitespace only.
    Empty,
    /// Command substitution: `$(`, a backtick, `<(` or `>(` anywhere.
    Substitution,
    /// A redirection outside the allowed forms.
    Redirection,
    /// A lone `&` running the command in the background.
    Background,
    /// A shell keyword or grouping in command position.
    Compound,
    /// A leading `NAME=value` assignment.
    Assignment,
    /// A command word containing `/` — only bare names are looked up.
    Path,
    /// A command word the reader cannot resolve (a `$`, glob or brace
    /// expansion).
    Unresolvable,
    /// The command elevates (`sudo`, `su`, `doas`, …), including inside
    /// quoted text.
    Elevation,
    /// The command is not in the built-in table: `<command>` for a plain
    /// command, `<command> <subcommand>` for a subcommand table.
    NotListed(String),
    /// A word an otherwise-listed command refuses: `-exec` for `find`,
    /// an output file for `uniq`, and so on.
    DeniedArgument {
        /// The command whose argument was denied.
        command: String,
        /// The offending word.
        word: String,
    },
}

impl fmt::Display for NotSafe {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => write!(f, "the command is empty"),
            Self::Substitution => {
                write!(f, "command substitution is not read-only")
            }
            Self::Redirection => {
                write!(f, "this redirection is not read-only")
            }
            Self::Background => {
                write!(f, "background commands are not read-only")
            }
            Self::Compound => {
                write!(f, "shell keywords and grouping are not read-only")
            }
            Self::Assignment => {
                write!(f, "environment assignments are not read-only")
            }
            Self::Path => {
                write!(f, "only commands looked up by bare name can be read-only")
            }
            Self::Unresolvable => {
                write!(
                    f,
                    "the command word cannot be resolved, so it is not known to be read-only"
                )
            }
            Self::Elevation => {
                write!(f, "elevating commands are not read-only")
            }
            Self::NotListed(command) => {
                write!(f, "not listed as safe: {command}")
            }
            Self::DeniedArgument { command, word } => {
                write!(f, "{word} is not read-only for {command}")
            }
        }
    }
}

/// Is `cmd` a read-only command? `add` lists commands (one or more words
/// each) that are safe with any arguments; `remove` lists commands or
/// `command subcommand` prefixes to take out of the safe set. `remove`
/// wins over `add` and over the built-in table.
pub fn is_safe_command(cmd: &str, add: &[String], remove: &[String]) -> bool {
    classify_command(cmd, add, remove).is_ok()
}

/// Classify `cmd`, returning `Ok(())` when it is read-only and the reason
/// it is not otherwise. Stages are checked in order and the first stage
/// that fails gives the reason.
pub fn classify_command(cmd: &str, add: &[String], remove: &[String]) -> Result<(), NotSafe> {
    if cmd.trim().is_empty() {
        return Err(NotSafe::Empty);
    }
    if ["$(", "`", "<(", ">("].iter().any(|m| cmd.contains(m)) {
        return Err(NotSafe::Substitution);
    }
    if has_background(cmd) {
        return Err(NotSafe::Background);
    }

    let mut ran_a_stage = false;
    for stage in split_stages(cmd) {
        if stage.trim().is_empty() {
            continue;
        }
        ran_a_stage = true;
        check_stage(&stage, add, remove)?;
    }
    if !ran_a_stage {
        return Err(NotSafe::Empty);
    }

    if crate::daemon::utils::command_has_sudo(cmd) {
        return Err(NotSafe::Elevation);
    }
    Ok(())
}

/// True when `cmd` contains a lone `&` — one that is not part of `&&` and
/// not part of a `&>`/`>>&` redirection. A quoted `&` is not a separator;
/// the stage splitter's reader knows, so ask it: count the `&` characters
/// the reader would treat as separators.
fn has_background(cmd: &str) -> bool {
    let chars: Vec<char> = cmd.chars().collect();
    let mut i = 0;
    let mut prev_sep: Option<char> = None;
    while i < chars.len() {
        if chars[i] == '\'' || chars[i] == '"' || chars[i] == '\\' {
            let (_, next) = read_shell_word(&chars, i);
            i = next;
            continue;
        }
        if chars[i] == '&' {
            let doubled = i + 1 < chars.len() && chars[i + 1] == '&';
            // bash has no `&<` operator: only `&>` and `&>>` are
            // redirections, so an `&` before `<` is a lone background
            // separator and what follows it is a second command.
            let next_is_redirect = i + 1 < chars.len() && chars[i + 1] == '>';
            let redirect = matches!(prev_sep, Some('<' | '>')) || next_is_redirect;
            if doubled {
                i += 1;
            } else if !redirect {
                return true;
            }
        }
        if is_word_delimiter(chars[i]) {
            prev_sep = Some(chars[i]);
        } else {
            prev_sep = None;
        }
        i += 1;
    }
    false
}

/// Split `cmd` into stages at unquoted `|`, `||`, `&&`, `;` and newlines.
/// Stage text keeps everything else — redirections included — for the
/// stage rules and the redirection check.
fn split_stages(cmd: &str) -> Vec<String> {
    let chars: Vec<char> = cmd.chars().collect();
    let mut stages = vec![String::new()];
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' {
            let (_, next) = read_shell_word(&chars, i);
            let quoted: String = chars[i..next].iter().collect();
            if let Some(stage) = stages.last_mut() {
                stage.push_str(&quoted);
            }
            i = next;
            continue;
        }
        if c == '\\' {
            let escaped: String = chars[i..(i + 2).min(chars.len())].iter().collect();
            if let Some(stage) = stages.last_mut() {
                stage.push_str(&escaped);
            }
            i += 2;
            continue;
        }
        if c == '|' || c == '&' || c == ';' || c == '\n' || c == '\r' {
            if c == '&' && i + 1 < chars.len() && chars[i + 1] == '&' {
                stages.push(String::new());
                i += 2;
                continue;
            }
            if c == '&' {
                // A lone `&` was already rejected as Background before the
                // split, and `&>` / `>>&` are redirections the stage check
                // sees; keep the character so `2>&1` stays in its stage.
                if let Some(stage) = stages.last_mut() {
                    stage.push(c);
                }
                i += 1;
                continue;
            }
            stages.push(String::new());
            i += if c == '|' && i + 1 < chars.len() && chars[i + 1] == '|' {
                2
            } else {
                1
            };
            continue;
        }
        if let Some(stage) = stages.last_mut() {
            stage.push(c);
        }
        i += 1;
    }
    stages
}

/// Read a stage's words the way bash passes them to the command: quoted
/// words dequoted, redirection operators and targets left out, and any
/// unquoted parenthesis a compound the classifier refuses.
fn scan_stage(stage: &str) -> Result<Vec<ShellWord>, NotSafe> {
    let chars: Vec<char> = stage.chars().collect();
    let mut words: Vec<ShellWord> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '(' || c == ')' {
            return Err(NotSafe::Compound);
        }
        if c.is_ascii_digit() {
            let after = skip_fd_digit(&chars, i);
            if after != i {
                if words.is_empty() {
                    return Err(NotSafe::Redirection);
                }
                i = check_redirection(&chars, after)?;
                continue;
            }
        }
        if c == '<' || c == '>' {
            if words.is_empty() {
                return Err(NotSafe::Redirection);
            }
            i = check_redirection(&chars, i)?;
            continue;
        }
        if is_word_delimiter(c) {
            i += 1;
            continue;
        }
        let (word, next) = read_shell_word(&chars, i);
        words.push(word);
        i = next;
    }
    Ok(words)
}

/// Check one stage: redirections, then the command word against `remove`,
/// `add` and the built-in table.
fn check_stage(stage: &str, add: &[String], remove: &[String]) -> Result<(), NotSafe> {
    let stage = remove_line_continuations(stage);
    let words = scan_stage(&stage)?;

    let command_word = match words.first() {
        Some(w) if !is_assignment(&w.text) => w,
        Some(_) => return Err(NotSafe::Assignment),
        None => return Err(NotSafe::Empty),
    };

    if is_compound(&command_word.text) {
        return Err(NotSafe::Compound);
    }
    if command_word.unresolvable {
        return Err(NotSafe::Unresolvable);
    }
    if command_word.text.contains('/') {
        return Err(NotSafe::Path);
    }
    if is_elevator(&command_word.text) {
        return Err(NotSafe::Elevation);
    }

    let first_words: Vec<&str> = words.iter().map(|w| w.text.as_str()).collect();
    if is_removed(&first_words, remove) {
        return Err(NotSafe::NotListed(removal_name(&first_words, remove)));
    }
    if is_added(&first_words, add) {
        return Ok(());
    }
    // Rule 3(a): in every command, a `$` is allowed only in the forms bash
    // expands without running or assigning code.
    for word in &words[1..] {
        check_dollar_form(&word.text, &command_word.text)?;
    }
    // Rule 3(b): a checked (non-Plain) command refuses every unresolvable
    // argument word — an unquoted glob, brace expansion or surviving `$`.
    if !PLAIN.contains(&command_word.text.as_str()) {
        for word in &words[1..] {
            if word.unresolvable {
                return Err(NotSafe::DeniedArgument {
                    command: command_word.text.clone(),
                    word: word.text.clone(),
                });
            }
        }
    }
    check_builtin(&command_word.text, &first_words[1..])
}

/// Shell keywords and grouping words: none of them is a plain command.
fn is_compound(word: &str) -> bool {
    matches!(
        word,
        "if" | "then"
            | "else"
            | "elif"
            | "fi"
            | "while"
            | "until"
            | "for"
            | "case"
            | "esac"
            | "do"
            | "done"
            | "function"
            | "select"
            | "time"
            | "{"
            | "}"
            | "!"
    ) || word.starts_with('(')
}

/// True when `words` starts with an entry in `remove`: the whole word list
/// for a one-word entry, the first two words for a two-word entry.
fn is_removed(words: &[&str], remove: &[String]) -> bool {
    removal_prefix_len(words, remove).is_some()
}

/// The name a removal reports: the entry's words, space-joined.
fn removal_name(words: &[&str], remove: &[String]) -> String {
    let len = removal_prefix_len(words, remove).unwrap_or(1);
    words[..len.min(words.len())].join(" ")
}

fn removal_prefix_len(words: &[&str], remove: &[String]) -> Option<usize> {
    for entry in remove {
        let entry_words: Vec<&str> = entry.split_whitespace().collect();
        if entry_words.is_empty() || entry_words.len() > words.len() {
            continue;
        }
        if entry_words.iter().enumerate().all(|(n, w)| words[n] == *w) {
            return Some(entry_words.len());
        }
    }
    None
}

/// True when `words` starts with an entry in `add`. Entries that are empty
/// or contain `/` are ignored.
fn is_added(words: &[&str], add: &[String]) -> bool {
    add.iter().any(|entry| {
        let entry_words: Vec<&str> = entry.split_whitespace().collect();
        !entry_words.is_empty()
            && !entry_words.iter().any(|w| w.contains('/'))
            && entry_words.len() <= words.len()
            && entry_words.iter().enumerate().all(|(n, w)| words[n] == *w)
    })
}

/// Check one redirection starting at `chars[start]` (a `<` or `>`, after
/// any file-descriptor digit, which the caller has already identified).
/// Returns the index of the first character after it.
fn check_redirection(chars: &[char], start: usize) -> Result<usize, NotSafe> {
    let input = chars[start] == '<';
    let amp = start > 0 && chars[start - 1] == '&';
    let mut i = start + 1;
    let mut append = false;
    let mut dup_target: Option<char> = None;
    if !amp && i < chars.len() {
        if chars[i] == if input { '<' } else { '>' } {
            append = true;
            i += 1;
        } else if chars[i] == '&' {
            i += 1;
            if i < chars.len() && chars[i].is_ascii_digit() {
                dup_target = Some(chars[i]);
                i += 1;
            } else {
                return Err(NotSafe::Redirection);
            }
        }
    }
    if input && append {
        // Here-documents and here-strings feed the command's stdin from
        // the command text itself; nothing in the safe set needs them.
        return Err(NotSafe::Redirection);
    }
    if let Some(target) = dup_target {
        // Only `2>&1` and `>&2` merge streams; anything else fails closed.
        let ok = match (input, target) {
            (false, '1') => start > 0 && chars[start - 1].is_ascii_digit(),
            (false, '2') => start == 0 || !chars[start - 1].is_ascii_digit(),
            _ => false,
        };
        return if ok { Ok(i) } else { Err(NotSafe::Redirection) };
    }
    if input {
        // `< file` reads a file into stdin: read-only as a redirection,
        // and the file itself is the caller's concern.
        skip_redirection_target(chars, &mut i);
        return Ok(i);
    }
    if append {
        // No append redirection is read-only: `>>` always writes.
        return Err(NotSafe::Redirection);
    }
    skip_redirection_target(chars, &mut i);
    let target: String = chars[start + 1..i].iter().collect::<String>();
    let target = target.replace(' ', "");
    if amp && target != "/dev/null" {
        // `&>` redirects both streams; only /dev/null is read-only.
        return Err(NotSafe::Redirection);
    }
    if !amp && target != "/dev/null" {
        return Err(NotSafe::Redirection);
    }
    Ok(i)
}

/// Skip a redirection target: one word, dequoted, after the operator.
fn skip_redirection_target(chars: &[char], i: &mut usize) {
    while *i < chars.len() && chars[*i] == ' ' {
        *i += 1;
    }
    if *i < chars.len() {
        let (_, next) = read_shell_word(chars, *i);
        *i = next;
    }
}

/// Consume a file-descriptor digit that belongs to a following `<` or `>`
/// (`2>/dev/null`): the digit is part of the redirection, not the command.
fn skip_fd_digit(chars: &[char], i: usize) -> usize {
    let mut j = i;
    while j < chars.len() && chars[j].is_ascii_digit() {
        j += 1;
    }
    if j < chars.len() && (chars[j] == '<' || chars[j] == '>') {
        j
    } else {
        i
    }
}

/// The built-in read-only table. A command not in it is `NotListed`; a
/// subcommand table's unlisted subcommand is `NotListed("<command>
/// <subcommand>")`.
fn check_builtin(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    if PLAIN.contains(&command) {
        return Ok(());
    }
    match command {
        "printf" => denied_argument(command, args, &["-v"]),
        "ss" => denied_argument(command, args, &["-K", "--kill", "-D", "--diag"]),
        "find" => denied_argument(command, args, FIND_DENIED),
        "sort" => denied_argument(command, args, &["-o", "--output", "--compress-program"]),
        "date" => denied_argument(command, args, &["-s", "--set"]),
        "dmesg" => denied_argument(command, args, DMESG_DENIED),
        "journalctl" => journalctl_options(args),
        "rg" => denied_argument(command, args, &["--pre", "--pre-glob"]),
        "file" => denied_argument(command, args, &["-C", "--compile"]),
        "uniq" => uniq_check(command, args),
        "hostname" => hostname_check(command, args),
        "env" => env_check(command, args),
        "git" => git_check(args),
        "systemctl" => systemctl_check(args),
        "kubectl" => subcommand_check(command, args, KUBECTL_SUBCOMMANDS, &[]),
        "docker" => subcommand_check(command, args, DOCKER_SUBCOMMANDS, &[]),
        "ip" => ip_check(args),
        _ => Err(NotSafe::NotListed(command.to_string())),
    }
}

/// True when `word` is one of `denied`, or starts with a listed `--long`
/// followed by `=`, or is an unambiguous long-option prefix of a listed
/// word (getopt_long accepts abbreviations), or is a short-option cluster
/// containing a listed one-letter flag.
fn word_is_denied(word: &str, denied: &[&str]) -> bool {
    if denied.contains(&word) {
        return true;
    }
    if let Some(body) = word.strip_prefix("--") {
        let name = body.split('=').next().unwrap_or(body);
        if name.is_empty() {
            return false;
        }
        return denied.iter().any(|d| {
            d.strip_prefix("--").is_some_and(|long| {
                long == name || (long.starts_with(name) && name.len() < long.len())
            })
        });
    }
    let Some(flag) = word.strip_prefix('-') else {
        return false;
    };
    denied.iter().any(|d| {
        let Some(short) = d.strip_prefix('-') else {
            return false;
        };
        short.len() == 1 && flag.contains(short)
    })
}

/// Fail with `DeniedArgument` when any argument word is denied.
fn denied_argument(command: &str, args: &[&str], denied: &[&str]) -> Result<(), NotSafe> {
    for word in args {
        if word_is_denied(word, denied) {
            return Err(NotSafe::DeniedArgument {
                command: command.to_string(),
                word: (*word).to_string(),
            });
        }
    }
    Ok(())
}

/// `journalctl` denies any word starting `--vacuum` plus its maintenance
/// flags; every other word is fine.
fn journalctl_options(args: &[&str]) -> Result<(), NotSafe> {
    denied_argument("journalctl", args, JOURNALCTL_DENIED)?;
    for word in args {
        if word.starts_with("--vacuum") {
            return Err(NotSafe::DeniedArgument {
                command: "journalctl".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    Ok(())
}

/// `uniq` takes at most one non-option argument: the second is an output
/// file.
fn uniq_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    let operands: Vec<&&str> = args
        .iter()
        .filter(|w| !w.starts_with('-') || *w == &"-")
        .collect();
    if operands.len() > 1 {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*operands[1]).to_string(),
        });
    }
    Ok(())
}

/// `hostname` takes no non-option argument and none of `-F`, `--file`,
/// `-b`, `--boot`.
fn hostname_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    denied_argument(command, args, &["-F", "--file", "-b", "--boot"])?;
    if let Some(word) = args.iter().find(|w| !w.starts_with('-') || *w == &"-") {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*word).to_string(),
        });
    }
    Ok(())
}

/// `env` takes no argument at all: `env cmd` runs `cmd`.
fn env_check(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    if let Some(word) = args.first() {
        return Err(NotSafe::DeniedArgument {
            command: command.to_string(),
            word: (*word).to_string(),
        });
    }
    Ok(())
}

/// `git`: a fixed subcommand table; only `--no-pager` may precede the
/// subcommand, and `--output*` is denied anywhere.
fn git_check(args: &[&str]) -> Result<(), NotSafe> {
    for word in args {
        if word.starts_with("--output") || word_is_denied(word, &["--output"]) {
            return Err(NotSafe::DeniedArgument {
                command: "git".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let mut subcommand: Option<&&str> = None;
    let mut after_sub = false;
    for word in args {
        if after_sub {
            if word_is_denied(word, &["-O", "--open-files-in-pager"]) {
                return Err(NotSafe::DeniedArgument {
                    command: "git".to_string(),
                    word: (*word).to_string(),
                });
            }
            continue;
        }
        if *word == "--no-pager" {
            continue;
        }
        if word.starts_with('-') {
            return Err(NotSafe::DeniedArgument {
                command: "git".to_string(),
                word: (*word).to_string(),
            });
        }
        subcommand = Some(word);
        after_sub = true;
    }
    match subcommand {
        Some(sub) if GIT_SUBCOMMANDS.contains(sub) => Ok(()),
        Some(sub) => Err(NotSafe::NotListed(format!("git {sub}"))),
        None => Err(NotSafe::NotListed("git".to_string())),
    }
}

/// `systemctl`: a fixed subcommand table; only options that take no
/// separate value may sit before it.
fn systemctl_check(args: &[&str]) -> Result<(), NotSafe> {
    subcommand_check(
        "systemctl",
        args,
        SYSTEMCTL_SUBCOMMANDS,
        SYSTEMCTL_VALUELESS,
    )
}

/// The subcommand is the first word after the command that does not start
/// with `-`. An option before it is allowed only if it takes no separate
/// value, so an option's value can never be read as the subcommand.
fn subcommand_check(
    command: &str,
    args: &[&str],
    listed: &[&str],
    valueless_before: &[&str],
) -> Result<(), NotSafe> {
    let mut before: Vec<&str> = Vec::new();
    let mut subcommand: Option<&str> = None;
    for word in args {
        if !word.starts_with('-') {
            subcommand = Some(word);
            break;
        }
        before.push(word);
    }
    for word in &before {
        if !valueless_before.contains(word) {
            return Err(NotSafe::DeniedArgument {
                command: command.to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let Some(sub) = subcommand else {
        return Err(NotSafe::NotListed(command.to_string()));
    };
    if listed.contains(&sub) {
        Ok(())
    } else {
        Err(NotSafe::NotListed(format!("{command} {sub}")))
    }
}

/// `ip`: the object is one of the read-only ones, and after it comes
/// nothing, or a first word of `show`, `list`, `ls` or `get`. Options
/// before the object are allowed only when they take no separate value;
/// `-b` (batch) does not, so `ip -b addr` is denied.
fn ip_check(args: &[&str]) -> Result<(), NotSafe> {
    let mut before: Vec<&str> = Vec::new();
    let mut object: Option<&str> = None;
    for word in args {
        if !word.starts_with('-') {
            object = Some(word);
            break;
        }
        before.push(word);
    }
    for word in &before {
        if !IP_VALUELESS.contains(word) {
            return Err(NotSafe::DeniedArgument {
                command: "ip".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let Some(object) = object else {
        return Err(NotSafe::NotListed("ip".to_string()));
    };
    if !IP_OBJECTS.contains(&object) {
        return Err(NotSafe::NotListed(format!("ip {object}")));
    }
    let after = args
        .iter()
        .position(|w| *w == object)
        .and_then(|pos| args.get(pos + 1))
        .copied();
    match after {
        None => Ok(()),
        Some("show" | "list" | "ls" | "get") => Ok(()),
        Some(next) => Err(NotSafe::NotListed(format!("ip {object} {next}"))),
    }
}

#[cfg(test)]
#[path = "safe_tests.rs"]
mod tests;
