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

use crate::daemon::utils::{
    ShellWord, is_assignment, is_elevator, is_word_delimiter, read_shell_word,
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
            let redirect = matches!(prev_sep, Some('<' | '>'));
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

/// The characters that end a shell word plus the redirection operators
/// that can follow one.
fn is_word_boundary(c: char) -> bool {
    is_word_delimiter(c)
}

/// Check one stage: redirections, then the command word against `remove`,
/// `add` and the built-in table.
fn check_stage(stage: &str, add: &[String], remove: &[String]) -> Result<(), NotSafe> {
    if stage.trim_start().starts_with('<') || stage.trim_start().starts_with('>') {
        return Err(NotSafe::Redirection);
    }
    check_redirections(stage)?;

    let chars: Vec<char> = stage.chars().collect();
    let mut words: Vec<ShellWord> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '(' || chars[i] == ')' {
            // A grouping parenthesis is never part of a word: `(ls)` is
            // the compound `( ls )`, not the command `ls` in a subshell
            // that `read_shell_word` would dequote away.
            if chars[i] == '(' {
                words.push(ShellWord {
                    text: "(".to_string(),
                    unresolvable: false,
                    expansion: false,
                    quoted: String::new(),
                });
            }
            i += 1;
            continue;
        }
        if is_word_boundary(chars[i]) {
            i += 1;
            continue;
        }
        let (word, next) = read_shell_word(&chars, i);
        words.push(word);
        i = next;
    }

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

/// The redirection forms a read-only command may use. Only these, and only
/// after the command word; anything else fails closed.
fn check_redirections(stage: &str) -> Result<(), NotSafe> {
    let chars: Vec<char> = stage.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' || c == '"' || c == '\\' {
            let (_, next) = read_shell_word(&chars, i);
            i = next;
            continue;
        }
        if c == '<' || c == '>' {
            i = check_redirection(&chars, i)?;
            continue;
        }
        if is_word_delimiter(c) {
            i += 1;
            continue;
        }
        let (_, next) = read_shell_word(&chars, i);
        i = next;
    }
    Ok(())
}

/// Check one redirection starting at `chars[start]` (a `<` or `>`).
/// Returns the index of the first character after it.
fn check_redirection(chars: &[char], start: usize) -> Result<usize, NotSafe> {
    let mut i = start;
    let mut fd_in: Option<u8> = None;
    if chars[i].is_ascii_digit() {
        fd_in = chars[i].to_digit(10).map(|d| d as u8);
        i += 1;
    }
    let input = chars[i] == '<';
    i += 1;
    let mut append = false;
    let mut dup_target: Option<char> = None;
    if i < chars.len() {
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
        let ok = match (fd_in, target) {
            (None | Some(1), '1') => !input,
            (None | Some(2), '2') => !input,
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
    let target_start = i;
    let mut target = String::new();
    while i < chars.len() && !is_word_delimiter(chars[i]) {
        target.push(chars[i]);
        i += 1;
    }
    let spaced_ok = target.is_empty()
        && target_start < chars.len()
        && chars[target_start..]
            .iter()
            .collect::<String>()
            .trim_start()
            .starts_with("/dev/null");
    if !append && !spaced_ok && target != "/dev/null" {
        return Err(NotSafe::Redirection);
    }
    if target.is_empty() && !spaced_ok {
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

/// The built-in read-only table. A command not in it is `NotListed`; a
/// subcommand table's unlisted subcommand is `NotListed("<command>
/// <subcommand>")`.
fn check_builtin(command: &str, args: &[&str]) -> Result<(), NotSafe> {
    match command {
        "ls" | "cat" | "head" | "tail" | "wc" | "grep" | "egrep" | "fgrep" | "stat"
        | "basename" | "dirname" | "realpath" | "readlink" | "cut" | "tr" | "column" | "diff"
        | "cmp" | "md5sum" | "sha1sum" | "sha256sum" | "jq" | "echo" | "printf" | "pwd" | "cd"
        | "which" | "du" | "df" | "whoami" | "id" | "groups" | "uname" | "uptime" | "free"
        | "nproc" | "ps" | "pgrep" | "w" | "who" | "last" | "lsblk" | "lscpu" | "lsmod"
        | "lspci" | "lsusb" | "lsof" | "ss" | "netstat" | "getent" | "printenv" | "dig"
        | "host" | "nslookup" | "ping" => Ok(()),
        "find" => denied_argument(
            command,
            args,
            &[
                "-exec", "-execdir", "-ok", "-okdir", "-delete", "-fprint", "-fprint0", "-fprintf",
                "-fls",
            ],
        ),
        "sort" => denied_argument(command, args, &["-o", "--output"]),
        "date" => denied_argument(command, args, &["-s", "--set"]),
        "dmesg" => denied_argument(
            command,
            args,
            &[
                "-c",
                "-C",
                "-D",
                "-E",
                "-n",
                "--clear",
                "--read-clear",
                "--console-off",
                "--console-on",
                "--console-level",
            ],
        ),
        "journalctl" => journalctl_options(args),
        "rg" => denied_argument(command, args, &["--pre", "--pre-glob"]),
        "file" => denied_argument(command, args, &["-C", "--compile"]),
        "uniq" => uniq_check(command, args),
        "hostname" => hostname_check(command, args),
        "env" => env_check(command, args),
        "git" => git_check(args),
        "systemctl" => systemctl_check(args),
        "kubectl" => subcommand_check(
            command,
            args,
            &[
                "get",
                "describe",
                "logs",
                "top",
                "version",
                "api-resources",
                "api-versions",
                "explain",
                "cluster-info",
            ],
        ),
        "docker" => subcommand_check(
            command,
            args,
            &[
                "ps", "images", "logs", "inspect", "version", "info", "top", "port", "stats",
            ],
        ),
        "ip" => ip_check(args),
        _ => Err(NotSafe::NotListed(command.to_string())),
    }
}

/// True when `word` is one of `denied`, or starts with a listed `--long`
/// followed by `=`, or is a short-option cluster containing a listed
/// one-letter flag.
fn word_is_denied(word: &str, denied: &[&str]) -> bool {
    if denied.contains(&word) {
        return true;
    }
    for d in denied {
        if let Some(long) = d.strip_prefix("--")
            && word.starts_with(&format!("--{long}="))
        {
            return true;
        }
    }
    let Some(flag) = word.strip_prefix('-') else {
        return false;
    };
    if flag.starts_with('-') {
        return false;
    }
    denied.iter().any(|d| {
        let Some(short) = d.strip_prefix('-') else {
            return false;
        };
        short.len() == 1 && !short.starts_with('-') && flag.contains(short)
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
    for word in args {
        if word.starts_with("--vacuum")
            || matches!(
                *word,
                "--rotate"
                    | "--flush"
                    | "--sync"
                    | "--relinquish-var"
                    | "--smart-relinquish-var"
                    | "--setup-keys"
                    | "--update-catalog"
            )
        {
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
        if word.starts_with("--output") {
            return Err(NotSafe::DeniedArgument {
                command: "git".to_string(),
                word: (*word).to_string(),
            });
        }
    }
    let mut subcommand: Option<&&str> = None;
    for word in args {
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
        break;
    }
    match subcommand {
        Some(sub)
            if matches!(
                *sub,
                "status"
                    | "log"
                    | "diff"
                    | "show"
                    | "rev-parse"
                    | "ls-files"
                    | "ls-tree"
                    | "cat-file"
                    | "blame"
                    | "describe"
                    | "shortlog"
                    | "grep"
            ) =>
        {
            Ok(())
        }
        Some(sub) => Err(NotSafe::NotListed(format!("git {sub}"))),
        None => Err(NotSafe::NotListed("git".to_string())),
    }
}

/// `systemctl`: a fixed subcommand table; options are allowed anywhere.
fn systemctl_check(args: &[&str]) -> Result<(), NotSafe> {
    subcommand_check(
        "systemctl",
        args,
        &[
            "status",
            "is-active",
            "is-enabled",
            "is-failed",
            "list-units",
            "list-unit-files",
            "list-timers",
            "list-sockets",
            "show",
            "cat",
        ],
    )
}

/// The subcommand is the first word after the command that does not start
/// with `-` — including an option's *value*, which fails closed.
fn subcommand_check(command: &str, args: &[&str], listed: &[&str]) -> Result<(), NotSafe> {
    let Some(sub) = args.iter().find(|w| !w.starts_with('-')) else {
        return Err(NotSafe::NotListed(command.to_string()));
    };
    if listed.contains(sub) {
        Ok(())
    } else {
        Err(NotSafe::NotListed(format!("{command} {sub}")))
    }
}

/// `ip`: the object is one of the read-only ones, and after it comes
/// nothing, or a first word of `show`, `list`, `ls` or `get`.
fn ip_check(args: &[&str]) -> Result<(), NotSafe> {
    // Options like `-br` may precede the object; the object is the first
    // non-option word.
    let Some(object) = args.iter().find(|w| !w.starts_with('-')) else {
        return Err(NotSafe::NotListed("ip".to_string()));
    };
    if !matches!(
        *object,
        "addr" | "address" | "a" | "route" | "r" | "link" | "l" | "neigh" | "n" | "rule"
    ) {
        return Err(NotSafe::NotListed(format!("ip {object}")));
    }
    let after = args
        .iter()
        .position(|w| w == object)
        .and_then(|pos| args.get(pos + 1));
    match after {
        None => Ok(()),
        Some(&"show" | &"list" | &"ls" | &"get") => Ok(()),
        Some(&next) => Err(NotSafe::NotListed(format!("ip {object} {next}"))),
    }
}

#[cfg(test)]
#[path = "safe_tests.rs"]
mod tests;
