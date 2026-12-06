mod ops;
mod read;
mod write;
// The edit-reply await, shared with the kit write tools (`knowledge/kit_writes.rs`).
pub(in crate::daemon::executor) use ops::format_edit_reload_report;
pub(in crate::daemon::executor) use write::await_edit_file_response;

pub(super) use read::run_read_file;
pub(super) use write::{EditArgs, run_edit_file};

use super::shell_exec::SHELL_READY_TIMEOUT;
use crate::shell::{Owner, ShellId, ShellRegistry, run_command, shell_for_owner, with_shells};
use std::time::Duration;

/// Hex-encode a string (no external crate required).
fn to_hex(s: &str) -> String {
    s.bytes().map(|b| format!("{:02x}", b)).collect()
}

/// The outcome a remote write's shell reported: `Ok` with the `DE_OK:` line,
/// `Err` with the `DE_ERROR:` line, or `None` when it reported neither. Only
/// lines before the last line that is exactly `__DE_DONE__` count, and a
/// result line must start with its sentinel. That keeps the echoed command,
/// which contains both sentinels as text, and any path that happens to
/// contain one, from being read as the result.
fn remote_write_outcome(snap: &str) -> Option<Result<String, String>> {
    let lines: Vec<&str> = snap.lines().map(str::trim).collect();
    let done = lines.iter().rposition(|l| *l == "__DE_DONE__")?;
    lines[..done].iter().rev().find_map(|l| {
        if l.starts_with("DE_OK:") {
            Some(Ok(l.to_string()))
        } else if l.starts_with("DE_ERROR:") {
            Some(Err(l.to_string()))
        } else {
            None
        }
    })
}

/// Shell-escape a single-quoted argument by replacing `'` with `'\''`.
/// Note: a single-quoted argument may legitimately span lines, so newlines
/// do NOT break out of the quotes — `'` was the only character needing
/// escaping in POSIX sh.
fn sq_escape(s: &str) -> String {
    s.replace('\'', "'\\''")
}

/// True when `s` contains any control character or DEL (U+0000..U+001F,
/// U+007F..U+009F). Used by path/pattern guards so hostile file names or
/// grep patterns cannot reach shell strings or downstream tools with
/// unexpected bytes (M2 defense-in-depth).
fn contains_control(s: &str) -> bool {
    s.chars().any(char::is_control)
}

/// Well-known credential locations that read_file/edit_file never disclose,
/// even though they pass every other check (M4).   Private-key material under
/// `~/.ssh`, `.env`-style environment files, and shell/netrc/pgp credential
/// files.  This is not a security boundary — the AI can still reach these via
/// `run_terminal_command` — it removes the silent easy channel so a confused,
/// malicious, or prompt-injected model can't casually dump keys into session
/// output.
fn is_blocked_secret_path(path: &str) -> bool {
    if is_blocked_secret_path_resolved(path) {
        return true;
    }
    is_blocked_secret_path_resolved(resolve_path_for_guard(path).to_string_lossy().as_ref())
}

/// The credential rules applied to one path form: the `$HOME/.ssh` prefix
/// (raw, and canonical so a symlinked `HOME` cannot hide it) plus the
/// file-name rules, both evaluated against the path as given.
fn is_blocked_secret_path_resolved(path: &str) -> bool {
    let p = std::path::Path::new(path);
    // $HOME/.ssh (and everything beneath it), raw and canonical: a symlinked
    // HOME must not be able to hide the directory, the same reason
    // `guard_roots` keeps both forms of `~/.daemoneye`.
    if let Ok(home) = std::env::var("HOME") {
        let home_ssh = std::path::Path::new(&home).join(".ssh");
        if p.starts_with(&home_ssh) {
            return true;
        }
        if let Ok(canonical) = std::fs::canonicalize(&home_ssh)
            && p.starts_with(&canonical)
        {
            return true;
        }
    }
    let Some(name) = p.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let base = name.strip_suffix(".pub").unwrap_or(name);
    if matches!(
        base,
        ".env" | ".envrc" | ".netrc" | ".pgpass" | ".npmrc" | ".pypirc"
    ) || name.starts_with(".env.")
    {
        return true;
    }
    matches!(
        base,
        "id_rsa"
            | "id_ecdsa"
            | "id_ed25519"
            | "id_dsa"
            | "id_xmss"
            | "id_ecdsa_sk"
            | "id_ed25519_sk"
    )
}

/// Resolve a path for security-guard checks, following symlinks even when
/// components of the path do not yet exist.  Canonicalizes the full path if
/// it exists; otherwise canonicalizes the **deepest existing ancestor** and
/// rejoins the remaining components, in their original order, so a symlink
/// partway through a not-yet-created directory chain still resolves (M40
/// finding S7: `lnk → ~/.daemoneye` with `a/b/f.txt` missing below it used
/// to fall back to the lexical path and escape the guard).  Falls back to
/// the lexical path when no ancestor can be resolved.
fn resolve_path_for_guard(path: &str) -> std::path::PathBuf {
    let p = std::path::Path::new(path);
    if let Ok(c) = std::fs::canonicalize(p) {
        return c;
    }
    if let Some(mut ancestor) = p.ancestors().skip(1).find_map(|a| {
        std::fs::canonicalize(a)
            .ok()
            .filter(|_| a != std::path::Path::new(""))
    }) {
        let resolved_len = p
            .ancestors()
            .take_while(|a| std::fs::canonicalize(a).is_err())
            .count();
        let missing: Vec<_> = p.components().rev().take(resolved_len).collect();
        for comp in missing.into_iter().rev() {
            ancestor.push(comp);
        }
        return ancestor;
    }
    std::path::PathBuf::from(path)
}

/// The `~/.daemoneye` guard's reference root: the **canonical** config dir, so
/// a symlinked `~/.daemoneye` (or a symlinked `$HOME`) compares against the
/// same real path a resolved candidate resolves to. Before M36 phase-14 the
/// guards compared against the raw, uncanonicalized `config_dir()` and missed
/// every candidate behind such a symlink (M36 finding S7). When the directory
/// does not exist yet the fallback is the raw path — comparisons then behave
/// exactly as before the fix, which is the right answer for a path whose guard
/// target is absent.
fn guard_root() -> std::path::PathBuf {
    let raw = crate::config::config_dir();
    std::fs::canonicalize(&raw).unwrap_or(raw)
}

/// The two prefixes a guard compares against: the canonical root first, then
/// the raw `~/.daemoneye`, which differ when the home or the directory is a
/// symlink (M36 finding S7). The guards take both from here, so none of them
/// reads `config_dir()` on its own.
fn guard_roots() -> [std::path::PathBuf; 2] {
    [guard_root(), crate::config::config_dir()]
}

/// True when `path` — resolved for guard purposes — sits in the daemon's
/// config directory, under either the canonical root or the raw one (a
/// not-yet-created `~/.daemoneye` has no canonical form).
fn in_daemoneye_dir(path: &str) -> bool {
    let candidate = resolve_path_for_guard(path);
    guard_roots().iter().any(|root| candidate.starts_with(root))
}

/// True when `path` — resolved for guard purposes — is **exactly** the
/// daemon host's `etc/config.toml`, under either the canonical root or the
/// raw one. A symlink to it resolves to it, so it is the file; anything
/// else under `~/.daemoneye/` (a `.bak`, a `.de_tmp`, a sibling `.toml`,
/// `etc/prompts/sre.toml`) is not.
fn is_daemoneye_config(path: &str) -> bool {
    let candidate = resolve_path_for_guard(path);
    guard_roots()
        .iter()
        .any(|root| candidate == root.join("etc").join("config.toml"))
}

/// Run `cmd` in a shell on `host` and return the shell's **real** captured
/// output — the PTY-substrate transport for a file op, with no tmux pane and
/// no polling.
///
/// The shell comes from [`shell_for_owner`], so an **idle** shell `owner`
/// already holds on `host` is reused and an `interactive` or `dedicated` one
/// is never taken (a shell an interactive command owns eats every byte; a
/// dedicated one exists for exactly one command). The command is run through
/// [`run_command`], which returns the bytes between this command's nonce
/// markers and its real exit code — what `extract_marked` then cuts.
///
/// The read's own command still runs through the plain [`run_command`], so
/// nothing mid-command ever prompts. The **connection** to a cold host is a
/// different story: the executor arm calls `ensure_connected` before this
/// operation, and that may open a credential round trip — by design, 08e
/// reversed the old rule. This function itself remains prompt-free.
pub(super) async fn run_in_host_shell<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    host: crate::host::HostId,
    cmd: &str,
    timeout_secs: u64,
    spawn: F,
) -> anyhow::Result<String>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    if let crate::host::HostId::Named(name) = &host {
        crate::shell::host_entry_or_bare(name)?;
    }
    let max_per_owner = crate::config::current().shells.max_per_owner;
    let (id, socket) = shell_for_owner(
        reg,
        owner,
        host.clone(),
        max_per_owner,
        SHELL_READY_TIMEOUT,
        spawn,
    )
    .await?;
    let marker_name = with_shells(reg, |store| {
        store
            .get(id.as_str())
            .map(|record| crate::shell::marker_shell_name(&record.host))
    })
    .unwrap_or_else(|| crate::shell::marker_shell_name(&host));
    // `in_flight` spans the wrapped command: set before it is written, and
    // cleared by the guard's Drop on every way the run ends.
    let _in_flight =
        crate::shell::InFlightGuard::new(reg, id.clone(), cmd, crate::shell::now_unix());
    let outcome = run_command(
        &socket,
        cmd,
        &marker_name,
        Duration::from_secs(timeout_secs),
    )
    .await?;
    Ok(String::from_utf8_lossy(&outcome.output).into_owned())
}

#[cfg(test)]
mod remote_write_outcome_tests {
    use super::remote_write_outcome;

    /// The echoed command line, as the PTY shows it before the output.
    const ECHO: &str = "if [ -e '/tmp/a' ]; then rm -- '/tmp/a' && echo 'DE_OK: Deleted /tmp/a'; \
                        else echo 'DE_ERROR: file not found: /tmp/a'; fi; echo '__DE_DONE__'";

    #[test]
    fn a_success_line_is_ok() {
        let snap = format!("{ECHO}\nDE_OK: Deleted /tmp/a\n__DE_DONE__\n");
        assert_eq!(
            remote_write_outcome(&snap),
            Some(Ok("DE_OK: Deleted /tmp/a".to_string()))
        );
    }

    #[test]
    fn an_error_whose_path_contains_the_ok_sentinel_is_an_error() {
        let snap = format!("{ECHO}\nDE_ERROR: file not found: /tmp/DE_OK:x\n__DE_DONE__\n");
        assert_eq!(
            remote_write_outcome(&snap),
            Some(Err("DE_ERROR: file not found: /tmp/DE_OK:x".to_string()))
        );
    }

    #[test]
    fn the_echoed_command_alone_is_no_outcome() {
        assert_eq!(remote_write_outcome(&format!("{ECHO}\n")), None);
    }

    #[test]
    fn a_result_without_the_done_marker_is_no_outcome() {
        let snap = format!("{ECHO}\nDE_OK: Deleted /tmp/a\n");
        assert_eq!(remote_write_outcome(&snap), None);
    }
}
