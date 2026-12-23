//! The shell list's last-command fields (M52 09a split them out of
//! `shells.rs`): the recording's last command and output line, the shell's
//! last interactive launch (issue #41), and the rule that picks the newer.

use crate::ipc::ShellInfo;
use crate::shell::meta_path_for;

/// Fills each row's `last_command` and `last_line` from its recording and
/// the shell's last interactive launch, whichever is newer
/// (`newer_last_command`). A launch is typed input the recording's index
/// never lists (issue #41). When the launch is newer, the row has no
/// `last_line`: the recording's last output belongs to an older command.
pub(super) fn fill_last_command_and_line(
    rows: Vec<(ShellInfo, Option<(String, u64)>)>,
) -> Vec<ShellInfo> {
    rows.into_iter()
        .map(|(mut info, launch)| {
            let (recorded, line) = last_command_and_line(&info.id, info.started_unix);
            let last = newer_last_command(recorded, launch);
            info.last_line = match &last {
                Some((_, true)) => None,
                _ => line,
            };
            info.last_command = last.map(|(text, _)| text);
            info
        })
        .collect()
}

/// The shell's last command for the list: the recording's last command
/// (with the unix second it started) or the last interactive launch (with
/// the second it was typed), whichever is newer. A launch reads
/// `<cmd> (interactive)`. At the same second the launch wins: it is typed
/// at a prompt, so it came after the command that second started. The
/// flag is true when the launch won. Pure.
pub(super) fn newer_last_command(
    recorded: Option<(String, u64)>,
    launch: Option<(String, u64)>,
) -> Option<(String, bool)> {
    match (recorded, launch) {
        (Some((cmd, at)), Some((_, launched))) if at > launched => Some((cmd, false)),
        (_, Some((cmd, _))) => Some((interactive_label(&cmd), true)),
        (recorded, None) => recorded.map(|(cmd, _)| (cmd, false)),
    }
}

/// How the list names an interactive launch.
pub(super) fn interactive_label(cmd: &str) -> String {
    format!("{cmd} (interactive)")
}

/// Both list fields for one shell: the last recorded command, and the last
/// readable line of its output. Loads the index once for the pair; a record
/// that is absent or unreadable gives `(None, None)` — the listing still
/// answers when one shell's log is unreadable.
pub(super) fn last_command_and_line(
    id: &str,
    started_unix: u64,
) -> (Option<(String, u64)>, Option<String>) {
    #[cfg(test)]
    bump_meta_loads();
    let cast = crate::shell::cast_path(id, started_unix);
    let path = meta_path_for(&cast);
    crate::shell::MetaIndex::load(&path)
        .ok()
        .map_or((None, None), |meta| {
            let last = meta.commands.last();
            // A record's `started` is seconds into the recording.
            let last_command =
                last.map(|c| (c.command.clone(), started_unix + c.started.max(0.0) as u64));
            let last_line = last.and_then(|record| {
                crate::shell::read_command_output(&cast, &meta, record.index)
                    .ok()
                    .and_then(|bytes| last_visible_line(&bytes))
            });
            (last_command, last_line)
        })
}

#[cfg(test)]
thread_local! {
    /// Counts `MetaIndex::load` calls this test's thread made through the
    /// shell-list helpers. Thread-local, so parallel tests never share it.
    pub(super) static META_LOADS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn bump_meta_loads() {
    META_LOADS.with(|c| c.set(c.get() + 1));
}

/// The last non-empty line of raw PTY output, made readable: escapes gone,
/// carriage-return overwrites resolved, secrets masked, cut to 120 chars.
/// Empty or all-blank input gives `None`. Pure.
pub(super) fn last_visible_line(raw: &[u8]) -> Option<String> {
    let text = crate::daemon::executor::knowledge::visible_text(&String::from_utf8_lossy(raw));
    let line = text
        .lines()
        .rfind(|l| !l.trim().is_empty())
        .map(str::trim)?;
    if line.is_empty() {
        return None;
    }
    let masked = crate::ai::filter::mask_sensitive(line);
    Some(masked.chars().take(LAST_LINE_CAP).collect())
}

/// The most characters a `last_line` row shows.
pub(super) const LAST_LINE_CAP: usize = 120;
