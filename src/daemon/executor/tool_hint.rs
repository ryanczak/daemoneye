//! The tool-result note for a foreground `run_terminal_command`: one
//! appended sentence when the command runs `sbx` itself or edits
//! DaemonEye's config by hand. Pure, host-free, and read-only over the
//! command text — the command still runs; this is a note, never a refusal.

use crate::daemon::utils::{ShellWord, is_assignment, read_shell_word};
use crate::shell::sbx::{SandboxKind, sandbox_name};
use crate::shell::{ShellId, ShellRegistry};

/// Wrapper commands whose remaining words still name the command being run,
/// so a `sudo` or `env` before `sbx` keeps it in command position.
const WRAPPER_COMMANDS: [&str; 4] = ["sudo", "env", "nohup", "nice"];

const SBX_NOTE: &str = "this command ran `sbx` by hand; the sandbox tools `open_shell`, \
                        `run_sandbox` and `inspect_sandbox` do this for you and are preferred";
const CONFIG_NOTE: &str = "this command edited DaemonEye's config.toml by hand; the config \
                           tools `set_config`, `unset_config` and `find_config_keys` do this \
                           for you and are preferred";
const BOTH_NOTE: &str = "this command ran `sbx` by hand; the sandbox tools `open_shell`, \
                         `run_sandbox` and `inspect_sandbox` do this for you and are \
                         preferred; it also edited DaemonEye's config.toml by hand; the \
                         config tools `set_config`, `unset_config` and `find_config_keys` \
                         do this for you and are preferred";

/// A word's command name as the shell reads it: the basename of the dequoted
/// word, so `/usr/local/bin/sbx` and `s\bx` read as `sbx`. `None` when the
/// word is an option, an assignment, or an expansion or glob the reader
/// cannot resolve — a word whose command is not known.
fn command_word(word: &ShellWord) -> Option<String> {
    if word.unresolvable || word.text.starts_with('-') || is_assignment(&word.text) {
        return None;
    }
    let basename = std::path::Path::new(&word.text)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&word.text);
    Some(basename.to_string())
}

/// True when `word` names DaemonEye's config.toml: a `~`, `$HOME` or
/// absolute path ending in `.daemoneye/etc/config.toml`. A relative
/// `./config.toml` is not DaemonEye's, and neither is any other
/// `config.toml`.
fn names_daemoneye_config(word: &ShellWord) -> bool {
    let text = word
        .text
        .strip_prefix("$HOME/")
        .or_else(|| word.text.strip_prefix("~/"))
        .unwrap_or(&word.text);
    text == ".daemoneye/etc/config.toml" || text.ends_with("/.daemoneye/etc/config.toml")
}

/// The note for a finished foreground command, appended to its result text:
/// the sandbox tools when the command runs `sbx` itself as a command word
/// (after `sudo`, `env`, a `VAR=x` assignment, `&&`, `||`, `;` or `|`, by
/// basename too), and the config tools when it names DaemonEye's
/// `config.toml` and the read-only classifier does not call it read-only.
/// `None` when neither fires. Never a refusal — the command already ran.
pub(crate) fn tool_hint(cmd: &str) -> Option<&'static str> {
    let chars: Vec<char> = cmd.chars().collect();
    let mut runs_sbx = false;
    let mut edits_config = false;
    let mut i = 0;
    // The start of a simple command is a command position; every separator
    // makes the next word one again, and every plain word closes it off.
    let mut at_command = true;
    // A wrapper command is active: every later word of this simple command
    // is a command position, until the next separator.
    let mut wrapper = false;
    while i < chars.len() {
        match chars[i] {
            ';' | '|' | '\n' | '\r' | '&' => {
                at_command = true;
                wrapper = false;
                i += 1;
            }
            ' ' | '\t' => i += 1,
            '(' | ')' | '<' | '>' | '`' => i += 1,
            _ => {
                let (word, end) = read_shell_word(&chars, i);
                i = end;
                if (at_command || wrapper) && command_word(&word).is_some_and(|w| w == "sbx") {
                    runs_sbx = true;
                }
                if names_daemoneye_config(&word)
                    && !crate::daemon::approval::safe::is_safe_command(cmd, &[], &[])
                {
                    edits_config = true;
                }
                if wrapper {
                    if let Some(w) = command_word(&word) {
                        wrapper = WRAPPER_COMMANDS.contains(&w.as_str());
                    }
                } else if at_command {
                    match command_word(&word) {
                        Some(w) if WRAPPER_COMMANDS.contains(&w.as_str()) => wrapper = true,
                        Some(_) => at_command = false,
                        None => {}
                    }
                }
            }
        }
    }
    match (runs_sbx, edits_config) {
        (true, true) => Some(BOTH_NOTE),
        (true, false) => Some(SBX_NOTE),
        (false, true) => Some(CONFIG_NOTE),
        (false, false) => None,
    }
}

/// The way out a failed chat-sandbox command is handed: the command ran in
/// this chat's sandbox, not on the daemon host the prompt was about.
pub(crate) const SANDBOX_FAILURE_NOTE: &str = "this command ran in this chat's sandbox, \
not on the daemon host; if it was meant for the daemon host itself, \
open_shell(host: \"localhost\") and run it there with that shell id";

/// True when `id`'s shell runs in the chat's own sandbox: its record's
/// `sandbox` is a `SandboxKind::Chat` name. A host shell (no sandbox), a
/// `de-shell-*` sandbox, and an unknown id all read as false — an escape run
/// through an explicit shell id must not read as a chat-sandbox failure.
pub(crate) fn ran_in_chat_sandbox(shells: &ShellRegistry, id: &ShellId) -> bool {
    crate::shell::with_shells(shells, |store| {
        store
            .get(id.as_str())
            .and_then(|record| record.sandbox.as_deref())
            .is_some_and(|sandbox| sandbox.starts_with(chat_sandbox_prefix().as_str()))
    })
}

/// The `de-chat-` prefix `sandbox_name` mints, derived through the mint
/// itself: an empty id becomes the placeholder `x`, so the minted name is
/// the prefix plus that one placeholder.
fn chat_sandbox_prefix() -> String {
    let minted = sandbox_name(SandboxKind::Chat, "");
    minted.strip_suffix('x').unwrap_or(&minted).to_string()
}

/// The failed-chat-sandbox note: `Some` only when the command ran in the
/// chat's sandbox **and** exited non-zero. A success there, or any exit in a
/// host or user-opened sandbox shell, gets none.
pub(crate) fn sandbox_note(ran_in_chat_sandbox: bool, exit_code: i32) -> Option<&'static str> {
    (ran_in_chat_sandbox && exit_code != 0).then_some(SANDBOX_FAILURE_NOTE)
}

#[cfg(test)]
mod tests {
    use super::{SANDBOX_FAILURE_NOTE, sandbox_note, tool_hint};
    use crate::shell::sbx::{SandboxKind, sandbox_name};
    use crate::shell::{ShellId, ShellRecord, ShellRegistry, with_shells};

    #[test]
    fn a_hand_run_sbx_gets_a_tool_hint() {
        const MUST_FIRE: [&str; 5] = [
            "sbx ls",
            "sbx --cloud ls --json",
            "sudo sbx rm de-chat-1",
            "cd /tmp && sbx exec de-shell-1 ls",
            "/usr/local/bin/sbx ls",
        ];
        const MUST_NOT_FIRE: [&str; 6] = [
            "echo sbx",
            "grep sbx notes.txt",
            "cat ~/sbx.log",
            "ls ~/sbx",
            "man sbxtool",
            "sbxctl status",
        ];
        for cmd in MUST_FIRE {
            let hint = tool_hint(cmd);
            assert!(hint.is_some(), "no hint for `{cmd}`");
            assert!(hint.unwrap().contains("run_sandbox"), "for `{cmd}`");
        }
        for cmd in MUST_NOT_FIRE {
            assert_eq!(tool_hint(cmd), None, "hint for `{cmd}`");
        }
    }

    #[test]
    fn a_hand_edit_of_the_config_gets_a_tool_hint() {
        const MUST_FIRE: [&str; 3] = [
            "sed -i 's/a/b/' ~/.daemoneye/etc/config.toml",
            "echo x >> $HOME/.daemoneye/etc/config.toml",
            "cp new.toml /home/u/.daemoneye/etc/config.toml",
        ];
        const MUST_NOT_FIRE: [&str; 3] = [
            "cat ~/.daemoneye/etc/config.toml",
            "grep model ~/.daemoneye/etc/config.toml",
            "sed -i 's/a/b/' ./config.toml",
        ];
        for cmd in MUST_FIRE {
            let hint = tool_hint(cmd);
            assert!(hint.is_some(), "no hint for `{cmd}`");
            assert!(hint.unwrap().contains("set_config"), "for `{cmd}`");
        }
        for cmd in MUST_NOT_FIRE {
            assert_eq!(tool_hint(cmd), None, "hint for `{cmd}`");
        }
    }

    fn record(index: u32, sandbox: Option<String>) -> ShellRecord {
        ShellRecord {
            id: ShellId::from_index(index),
            owner: crate::shell::Owner::Chat("sess-note".to_string()),
            host: crate::host::HostId::Local,
            sandbox,
            profile: None,
            started_unix: 1,
            dedicated: false,
            exited_unix: None,
            last_foreground: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
        }
    }

    fn registry_with(records: Vec<ShellRecord>) -> ShellRegistry {
        let reg = ShellRegistry::default();
        with_shells(&reg, |store| {
            for r in records {
                store.insert(r.id.as_str().to_string(), r);
            }
        });
        reg
    }

    #[test]
    fn a_failed_chat_sandbox_command_names_the_daemon_host() {
        let note = sandbox_note(true, 1);
        assert_eq!(note, Some(SANDBOX_FAILURE_NOTE));
        assert!(
            note.unwrap().contains("open_shell(host: \"localhost\")"),
            "the note names the escape: {note:?}"
        );
    }

    #[test]
    fn a_successful_or_host_command_gets_no_sandbox_note() {
        assert_eq!(
            sandbox_note(true, 0),
            None,
            "a success in the chat sandbox gets no note"
        );
        assert_eq!(
            sandbox_note(false, 1),
            None,
            "a failure in a host shell gets no note"
        );
    }

    #[test]
    fn only_a_chat_sandbox_shell_reads_as_the_chat_sandbox() {
        let (_home, _dir) = crate::test_home();
        let chat_name = sandbox_name(SandboxKind::Chat, "sess-note");
        let reg = registry_with(vec![
            record(1, Some(chat_name)),
            record(2, None),
            record(3, Some("de-shell-keep-web".to_string())),
        ]);
        assert!(
            super::ran_in_chat_sandbox(&reg, &ShellId::from_index(1)),
            "a chat-sandbox shell reads as the chat sandbox"
        );
        assert!(
            !super::ran_in_chat_sandbox(&reg, &ShellId::from_index(2)),
            "a host shell does not"
        );
        assert!(
            !super::ran_in_chat_sandbox(&reg, &ShellId::from_index(3)),
            "a de-shell-* sandbox does not"
        );
        assert!(
            !super::ran_in_chat_sandbox(&reg, &ShellId::from_index(4)),
            "an unknown id does not"
        );
    }
}
