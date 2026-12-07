//! The restart handover: the fail-closed decision, the successor exe path,
//! the spawn, and the `var/run/restart-failed` record.

use std::path::{Path, PathBuf};

/// How long the successor waits for the old daemon's instance `flock`: the
/// old daemon's shutdown includes the MCP supervisor's 15 s stop.
pub const SUCCESSOR_LOCK_WAIT: std::time::Duration = std::time::Duration::from_secs(60);

/// The decision a `Request::Restart` arrives at from the config check.
#[derive(Debug, PartialEq, Eq)]
pub enum RestartDecision {
    /// Go: reply `Restarting`, spawn the successor, then SIGTERM to self.
    Go,
    /// Refuse and keep running; the string is the user-facing reason.
    Refuse(String),
}

/// The fail-closed rule: any `Error` diagnostic in the config check refuses
/// the restart and names each error; `Warning`s and a clean file go.
pub fn decide(errors: &[String]) -> RestartDecision {
    if errors.is_empty() {
        RestartDecision::Go
    } else {
        RestartDecision::Refuse(format!(
            "restart refused: config.toml has errors — {}",
            errors.join("\n")
        ))
    }
}

/// The errors of a config check, in report order, as their `Display` form.
/// The daemon calls this with `Config::check_file()`; a parameter keeps the
/// decision pure and unit-testable.
pub fn restart_errors(diagnostics: &[crate::config::diagnostic::Diagnostic]) -> Vec<String> {
    diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .map(|d| d.to_string())
        .collect()
}

/// The successor's exe path: `current_exe()` with the `" (deleted)"` suffix
/// an upgraded binary leaves on `/proc/self/exe` stripped, so the successor
/// is the installed binary and the restart picks up an upgrade.
pub fn successor_exe() -> Result<PathBuf, std::io::Error> {
    let exe = std::env::current_exe()?;
    Ok(strip_deleted_suffix(&exe))
}

/// Strip a trailing `" (deleted)"` from an exe path. Pure — unit-tested.
pub fn strip_deleted_suffix(exe: &Path) -> PathBuf {
    let s = exe.to_string_lossy();
    match s.strip_suffix(" (deleted)") {
        Some(stripped) if !stripped.is_empty() => PathBuf::from(stripped),
        _ => exe.to_path_buf(),
    }
}

/// The path of the restart-failure record: `var/run/restart-failed`.
pub fn failure_record_path() -> PathBuf {
    crate::config::var_run_dir().join("restart-failed")
}

/// Write the one-line failure record: `<unix-ts> <reason>`. Called by a
/// successor that could not start, before it exits non-zero.
pub fn record_failure(reason: &str) {
    let path = failure_record_path();
    let ts = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    if let Err(e) = std::fs::create_dir_all(path.parent().unwrap_or(Path::new("."))) {
        log::warn!(
            "could not create {} for the restart-failure record: {e}",
            path.display()
        );
        return;
    }
    if let Err(e) = std::fs::write(&path, format!("{ts} {reason}\n")) {
        log::warn!(
            "could not write the restart-failure record {}: {e}",
            path.display()
        );
    }
}

/// Remove the failure record. Called by a successor once its socket is bound.
pub fn clear_failure_record() {
    let path = failure_record_path();
    match std::fs::remove_file(&path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => log::warn!("could not remove {}: {e}", path.display()),
    }
}

/// The `last restart failed: <reason>` line `daemoneye status` prints, or
/// `None` when there is no record. A record that does not parse is reported
/// with its raw contents.
pub fn failure_record_line() -> Option<String> {
    let text = std::fs::read_to_string(failure_record_path()).ok()?;
    let reason = match text.trim().split_once(' ') {
        Some((ts, rest)) if ts.chars().all(|c| c.is_ascii_digit()) && !ts.is_empty() => {
            rest.to_string()
        }
        _ => text.trim().to_string(),
    };
    Some(format!("last restart failed: {reason}"))
}

/// Spawn the successor: the same binary with `daemon --successor`, detached
/// into its own process group, stdio to null. Never waited; the old daemon
/// is gone by the time the fork-parent exits.
pub fn spawn_successor() -> std::io::Result<()> {
    use std::os::unix::process::CommandExt;
    let exe = successor_exe()?;
    let child = std::process::Command::new(exe)
        .args(["daemon", "--successor"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .process_group(0)
        .spawn()?;
    log::info!("restart: spawned successor PID {}", child.id());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Diagnostic, KeyPath, Severity};

    fn diag(severity: Severity, message: &str) -> Diagnostic {
        Diagnostic::new(severity, KeyPath::new(), "config.toml", message.to_string())
    }

    #[test]
    fn an_error_refuses_and_names_the_error() {
        let errors = restart_errors(&[
            diag(Severity::Error, "unknown key: models.bogus"),
            diag(Severity::Warning, "stale: ignored"),
        ]);
        assert_eq!(
            decide(&errors),
            RestartDecision::Refuse(
                "restart refused: config.toml has errors — \
             config.toml: error: unknown key: models.bogus"
                    .to_string()
            )
        );
    }

    #[test]
    fn a_warning_only_config_goes() {
        let errors = restart_errors(&[diag(Severity::Warning, "resolves no pricing")]);
        assert_eq!(decide(&errors), RestartDecision::Go);
    }

    #[test]
    fn a_clean_config_goes() {
        assert_eq!(decide(&[]), RestartDecision::Go);
    }

    #[test]
    fn deleted_suffix_is_stripped_when_present() {
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye (deleted)")),
            PathBuf::from("/usr/local/bin/daemoneye")
        );
    }

    #[test]
    fn deleted_suffix_is_left_alone_when_absent() {
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye")),
            PathBuf::from("/usr/local/bin/daemoneye")
        );
        assert_eq!(
            strip_deleted_suffix(Path::new("/usr/local/bin/daemoneye (moved)")),
            PathBuf::from("/usr/local/bin/daemoneye (moved)")
        );
    }
}
