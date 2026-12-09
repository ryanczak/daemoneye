//! The doctor `config` row (M46 01b), split out of `doctor.rs` to keep the
//! file under the M31 hygiene cap.

use super::{Check, DoctorInputs};

/// Add the workspace check's diagnostics for `cfg` (M46 05b) to the config
/// row's lists: its `Error`s to `errors`, its `Warning`s to `warnings`.
pub(super) fn add_workspace(
    cfg: &crate::config::Config,
    errors: &mut Vec<String>,
    warnings: &mut Vec<String>,
) {
    for d in crate::daemon::workspace_check::check_workspace(cfg) {
        match d.severity {
            crate::config::Severity::Error => errors.push(d.to_string()),
            crate::config::Severity::Warning => warnings.push(d.to_string()),
        }
    }
}

/// The doctor `config` row: FAIL on any config `Error`, WARN when the report
/// has only warnings, OK `loaded` when it is clean.
pub(super) fn config_check(inputs: &DoctorInputs) -> Check {
    if !inputs.config_errors.is_empty() {
        let n = inputs.config_errors.len();
        let mut detail = format!(
            "{} error{}: {}",
            n,
            if n == 1 { "" } else { "s" },
            inputs.config_errors.join("; ")
        );
        if !inputs.config_warnings.is_empty() {
            detail.push_str(&format!(
                "; {} warning{}",
                inputs.config_warnings.len(),
                if inputs.config_warnings.len() == 1 {
                    ""
                } else {
                    "s"
                }
            ));
        }
        return Check::fail(
            "config",
            detail,
            Some(
                "each diagnostic above names the file it is in; ask DaemonEye in \
                 `daemoneye chat` to fix it (config keys can also be set with \
                 `daemoneye config set`), and `daemoneye config check` shows \
                 each one with its file and line"
                    .to_string(),
            ),
        );
    }
    if !inputs.config_warnings.is_empty() {
        let n = inputs.config_warnings.len();
        return Check::warn(
            "config",
            format!(
                "{} warning{}: {}",
                n,
                if n == 1 { "" } else { "s" },
                inputs.config_warnings.join("; ")
            ),
            "each diagnostic above names the file it is in; ask DaemonEye in \
             `daemoneye chat` to fix it (config keys can also be set with \
             `daemoneye config set`), and `daemoneye config check` shows \
             each one with its file and line",
        );
    }
    Check::ok("config", "loaded")
}

/// True when `shell` resolves on PATH (or absolutely) and is executable.
/// A spawn failure of any other kind reads as not-executable, which is the
/// answer doctor would give anyway. Here, not in `doctor.rs`, to keep that
/// file under the hygiene cap.
pub(super) fn login_shell_executable(shell: &str) -> bool {
    let candidate = std::path::Path::new(shell);
    if candidate.is_absolute() {
        return is_executable_file(candidate);
    }
    std::env::split_paths(&std::env::var("PATH").unwrap_or_default())
        .map(|dir| dir.join(shell))
        .any(|p| is_executable_file(&p))
}

fn is_executable_file(path: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path)
        .map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        .unwrap_or(false)
}

/// Is `name` on PATH as a plain file? The same shape `which_ssh` / `which_sbx`
/// use. Here, not in `doctor.rs`, to keep that file under the hygiene cap.
pub(super) fn binary_present(name: &str) -> bool {
    std::env::split_paths(&std::env::var("PATH").unwrap_or_default())
        .any(|dir| dir.join(name).is_file())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::doctor::{DoctorInputs, Level};

    fn inputs_with(errors: Vec<String>, warnings: Vec<String>) -> DoctorInputs {
        DoctorInputs {
            config_errors: errors,
            config_warnings: warnings,
            ..DoctorInputs::default()
        }
    }

    #[test]
    fn config_row_is_ok_when_clean() {
        let check = config_check(&inputs_with(Vec::new(), Vec::new()));
        assert_eq!(check.level, Level::Ok, "a clean report is Ok: {check:?}");
        assert_eq!(check.detail, "loaded", "detail: {check:?}");
    }

    #[test]
    fn config_row_warns_naming_every_warning() {
        let check = config_check(&inputs_with(
            Vec::new(),
            vec![
                "config.toml: warning: daemon.tmux_session: ignored".to_string(),
                "config.toml: warning: models.big: resolves no pricing".to_string(),
            ],
        ));
        assert_eq!(
            check.level,
            Level::Warn,
            "warnings alone are Warn: {check:?}"
        );
        assert!(
            check.detail.starts_with("2 warnings:"),
            "the detail starts with the count: {check:?}"
        );
        assert!(
            check.detail.contains("daemon.tmux_session: ignored"),
            "the detail names every warning: {check:?}"
        );
        assert!(
            check.detail.contains("models.big: resolves no pricing"),
            "the detail names every warning: {check:?}"
        );
        let fix = check.fix.as_deref().unwrap_or_default();
        assert!(
            fix.contains("chat"),
            "the fix says to ask DaemonEye in chat: {check:?}"
        );
        assert!(
            !fix.contains("config.toml"),
            "the fix does not name a file to edit by hand: {check:?}"
        );
    }

    #[test]
    fn config_row_fails_naming_every_error() {
        let check = config_check(&inputs_with(
            vec![
                "config.toml: error: notifications.route[0].sink: bad".to_string(),
                "config.toml: error: notifications.route[1].command: blank".to_string(),
            ],
            vec!["config.toml: warning: daemon.tmux_session: ignored".to_string()],
        ));
        assert_eq!(check.level, Level::Fail, "any error is Fail: {check:?}");
        assert!(
            check.detail.starts_with("2 errors:"),
            "the detail starts with the error count: {check:?}"
        );
        assert!(
            check.detail.contains("route[0].sink: bad"),
            "the detail names every error: {check:?}"
        );
        assert!(
            check.detail.contains("route[1].command: blank"),
            "the detail names every error: {check:?}"
        );
        assert!(
            check.detail.ends_with("; 1 warning"),
            "the detail ends with the warning count: {check:?}"
        );
        let fix = check.fix.as_deref().unwrap_or_default();
        assert!(
            fix.contains("chat"),
            "the fix says to ask DaemonEye in chat: {check:?}"
        );
        assert!(
            !fix.contains("fix config.toml"),
            "the fix does not name a file to edit by hand: {check:?}"
        );
    }

    /// The moved `doctor_fails_on_a_config_load_error` test: an error in the
    /// inputs makes the whole `evaluate` run exit 1.
    #[test]
    fn doctor_fails_on_a_config_load_error() {
        let inputs = DoctorInputs {
            config_errors: vec!["parsing ~/.daemoneye/etc/config.toml: bad value".to_string()],
            ..crate::cli::doctor::tests::inputs_base()
        };
        let checks = crate::cli::doctor::evaluate(&inputs);
        let config = checks
            .iter()
            .find(|c| c.name == "config")
            .expect("the config row is always present");
        assert_eq!(config.level, Level::Fail);
        assert!(
            config.detail.contains("bad value"),
            "the detail carries the error text: {}",
            config.detail
        );
        assert_eq!(
            crate::cli::doctor::exit_code(&checks),
            1,
            "a config error fails doctor's exit code"
        );
    }
}
