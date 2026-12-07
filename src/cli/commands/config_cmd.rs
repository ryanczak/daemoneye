//! `daemoneye config` — the read-side configuration commands (M46 §3.5):
//! `check` prints the config report plus the workspace check and exits 1 on
//! any `Error`; `schema` prints the JSON Schema; `explain KEY` prints one
//! key's documentation read from the schema; `show` prints the effective
//! values, each marked `file` or `default`, secrets masked; `get` prints one
//! value; `set` / `unset` edit config.toml through the one edit core
//! (`config::edit`) and then ask a running daemon to reload.

use std::path::PathBuf;
use std::process;

use clap::Subcommand;

use crate::config::diagnostic::Diagnostic;
use crate::config::{Config, explain};

#[path = "config_set_secret.rs"]
mod set_secret;

/// The `daemoneye config` subcommands.
#[derive(Subcommand)]
pub enum ConfigCommands {
    /// Check a config file and print its report (the workspace check
    /// included). Without --file, checks ~/.daemoneye/etc/config.toml.
    /// Exits 1 when any diagnostic is an error.
    Check {
        /// Check this file instead of ~/.daemoneye/etc/config.toml
        #[arg(long, value_name = "FILE")]
        file: Option<PathBuf>,
    },
    /// Print the JSON Schema every config key is checked against
    Schema,
    /// Print one config key's documentation: type, default, reload class
    Explain {
        /// The key to explain, e.g. `webhook.port`, `hosts."web.01".ssh`,
        /// `notifications.route[2].sink`, or a section like `models.default`
        key: String,
    },
    /// Print one key's effective value (a secret prints its source, never
    /// its value)
    Get {
        /// The key, e.g. `webhook.port`
        key: String,
    },
    /// Set a key in config.toml, keeping its comments and order. The new
    /// file is checked first: an error refuses and leaves it unchanged.
    /// A running daemon then reloads. A secret is never set as a literal:
    /// use `{ env = "NAME" }` or `{ file = "PATH" }`
    Set {
        /// The key, e.g. `webhook.port` or `hosts.web01.ssh`
        key: String,
        /// The value as TOML (`9500`, `true`, `["a"]`, `{ env = "X" }`);
        /// anything that does not parse is a plain string (`sre`, `1h`)
        value: String,
    },
    /// Store a secret for KEY in etc/secrets/<key> (mode 0600, the
    /// directory 0700) and point KEY at that file. On a terminal the value
    /// is read with echo off; otherwise it is read from stdin. With
    /// --move-literal, the value instead comes from the literal KEY
    /// already holds in config.toml — nothing is typed. A running daemon
    /// then reloads. The value is never printed.
    SetSecret {
        /// The secret's dotted key, e.g. `models.default.api_key`
        key: String,
        /// Move the literal value KEY already holds, instead of reading one
        #[arg(long)]
        move_literal: bool,
    },
    /// Remove a key, a table or an array element from config.toml, then
    /// reload a running daemon
    Unset {
        /// The key, e.g. `webhook.port` or `notifications.route[1]`
        key: String,
    },
    /// Print the effective config values, each marked `file` or `default`;
    /// secrets are masked. Without KEY, only what config.toml sets
    Show {
        /// Show only this key, or every key under this section, defaults
        /// included
        key: Option<String>,
        /// Show every key, including those at their default
        #[arg(long)]
        defaults: bool,
    },
}

/// `daemoneye config …` — dispatch the group's subcommands.
pub async fn run_config(cmd: ConfigCommands) -> anyhow::Result<()> {
    match cmd {
        ConfigCommands::Get { key } => run_config_get(&key).await,
        ConfigCommands::Set { key, value } => {
            run_config_edit(crate::config::edit::Edit::Set { key, value }).await
        }
        ConfigCommands::SetSecret { key, move_literal } => {
            set_secret::run_config_set_secret(&key, move_literal).await
        }
        ConfigCommands::Unset { key } => {
            run_config_edit(crate::config::edit::Edit::Unset { key }).await
        }
        ConfigCommands::Check { file } => run_config_check(file.as_deref()),
        ConfigCommands::Schema => run_config_schema(),
        ConfigCommands::Explain { key } => run_config_explain(&key),
        ConfigCommands::Show { key, defaults } => run_config_show(key.as_deref(), defaults).await,
    }
}

fn run_config_check(file: Option<&std::path::Path>) -> anyhow::Result<()> {
    if let Some(path) = file
        && !path.exists()
    {
        eprintln!("no such file: {}", path.display());
        process::exit(1);
    }
    let check = match file {
        None => Config::check_file(),
        Some(path) => Config::check_path(path),
    };
    let path = file
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| crate::config::config_path().display().to_string());
    let mut diagnostics = check.diagnostics;
    if let Some(cfg) = &check.config {
        diagnostics.extend(crate::daemon::workspace_check::check_workspace(cfg));
    }
    let (text, is_error) = render_check_report(&path, &diagnostics);
    print!("{text}");
    if is_error {
        process::exit(1);
    }
    Ok(())
}

/// The pure check renderer: diagnostics in, the report's text and the
/// error flag out. One line per diagnostic (its `Display`), then the
/// summary line.
pub fn render_check_report(path: &str, diagnostics: &[Diagnostic]) -> (String, bool) {
    let mut out = String::new();
    for d in diagnostics {
        out.push_str(&d.to_string());
        out.push('\n');
    }
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .count();
    let warnings = diagnostics.len() - errors;
    if diagnostics.is_empty() {
        out.push_str(&format!("{path}: ok\n"));
    } else {
        out.push_str(&format!(
            "{path}: {errors} error(s), {warnings} warning(s)\n"
        ));
    }
    (out, errors > 0)
}

fn run_config_schema() -> anyhow::Result<()> {
    println!(
        "{}",
        serde_json::to_string_pretty(crate::config::config_schema())?
    );
    Ok(())
}

fn run_config_explain(key: &str) -> anyhow::Result<()> {
    match explain::explain(key) {
        Ok(doc) => {
            print!("{doc}");
            Ok(())
        }
        Err(message) => {
            eprintln!("{message}");
            process::exit(1);
        }
    }
}

/// The effective config and the file's text, or — when the file has an
/// `Error` — print the errors and the `config check` hint and exit 1.
fn effective_config_or_exit() -> (Config, String) {
    let check = Config::check_file();
    let errors: Vec<&Diagnostic> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    let Some(cfg) = check.config.as_ref().filter(|_| errors.is_empty()) else {
        for d in errors {
            eprintln!("{d}");
        }
        eprintln!("run `daemoneye config check` for the full report");
        process::exit(1);
    };
    let text = std::fs::read_to_string(crate::config::config_path()).unwrap_or_default();
    (cfg.clone(), text)
}

/// What a running daemon holds for the keys waiting for a restart. Empty
/// when no daemon runs, or it cannot answer (one older than 2.18.1): the
/// file's values are then all there is to show.
async fn daemon_running_values() -> Vec<crate::ipc::RunningValue> {
    use crate::ipc::{Request, Response};
    if matches!(
        crate::daemon::daemon_liveness().await,
        crate::daemon::DaemonLiveness::NotRunning
    ) {
        return Vec::new();
    }
    match super::ipc_client::request_once(Request::ConfigRunning).await {
        Ok(Response::ConfigRunning { values }) => values,
        _ => Vec::new(),
    }
}

/// The running value as printed: inline TOML, or that the daemon has none.
fn running_text(value: &crate::ipc::RunningValue) -> &str {
    value.value.as_deref().unwrap_or("no value (unset)")
}

/// One `config show` line: as ever, plus a mark when the daemon runs
/// another value for it until a restart.
fn render_show_line(
    line: &crate::config::show::ShowLine,
    running: &[crate::ipc::RunningValue],
) -> String {
    match running.iter().find(|r| r.path == line.path) {
        Some(r) => format!(
            "{line} — waiting for a restart; the daemon runs {}",
            running_text(r)
        ),
        None => line.to_string(),
    }
}

async fn run_config_show(key: Option<&str>, defaults: bool) -> anyhow::Result<()> {
    let (cfg, text) = effective_config_or_exit();
    match crate::config::show::show_lines(&cfg, &text, key, defaults) {
        Ok(lines) if lines.is_empty() && key.is_some() => {
            println!("{}: not set", key.unwrap_or_default());
            Ok(())
        }
        Ok(lines) => {
            let running = daemon_running_values().await;
            for line in &lines {
                println!("{}", render_show_line(line, &running));
            }
            // A waiting key the file no longer sets has no line above.
            if key.is_none() {
                for r in running
                    .iter()
                    .filter(|r| !lines.iter().any(|l| l.path == r.path))
                {
                    println!(
                        "# {}: config.toml no longer sets it — waiting for a restart; the daemon runs {}",
                        r.path,
                        running_text(r)
                    );
                }
            }
            Ok(())
        }
        Err(message) => {
            eprintln!("{message}");
            process::exit(1);
        }
    }
}

async fn run_config_get(key: &str) -> anyhow::Result<()> {
    let (cfg, text) = effective_config_or_exit();
    let lines = match crate::config::show::show_lines(&cfg, &text, Some(key), false) {
        Ok(lines) => lines,
        Err(message) => {
            eprintln!("{message}");
            process::exit(1);
        }
    };
    let is_leaf = crate::config::explain::explain(key).is_ok_and(|doc| doc.keys.is_empty());
    match lines.as_slice() {
        [] if is_leaf => {
            eprintln!("{key}: not set");
            process::exit(1);
        }
        [line] if is_leaf => {
            println!("{}", line.value);
            let running = daemon_running_values().await;
            if let Some(r) = running.iter().find(|r| r.path == line.path) {
                eprintln!(
                    "{} is waiting for a restart: the daemon runs {}",
                    line.path,
                    running_text(r)
                );
            }
            Ok(())
        }
        _ => {
            eprintln!("{key} is a table; use `daemoneye config show {key}`");
            process::exit(1);
        }
    }
}

/// `config set` / `config unset`: plan through the edit core, print the
/// masked diff, write atomically, then reload a running daemon.
async fn run_config_edit(edit: crate::config::edit::Edit) -> anyhow::Result<()> {
    use crate::config::edit::{EditError, plan_edit, write_config_atomically};
    let path = crate::config::config_path();
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            eprintln!("reading {}: {e}", path.display());
            process::exit(1);
        }
    };
    let plan = match plan_edit(&path, &current, &edit) {
        Ok(plan) => plan,
        Err(EditError::Invalid(reason)) => {
            eprintln!("{reason}");
            process::exit(1);
        }
        Err(EditError::Refused(errors)) => {
            for d in &errors {
                eprintln!("{d}");
            }
            eprintln!("refused: config.toml is unchanged");
            process::exit(1);
        }
    };
    if plan.diff.is_empty() {
        println!("nothing changed");
        return Ok(());
    }
    print!("{}", plan.diff);
    for warning in &plan.warnings {
        println!("{warning}");
    }
    println!(
        "takes effect: {}",
        match plan.reload {
            crate::config::schema::ReloadClass::Live => "live (on reload)",
            crate::config::schema::ReloadClass::Restart => "restart (at the next daemon start)",
        }
    );
    if let Err(e) = write_config_atomically(&path, &current, &plan.candidate) {
        eprintln!("{e:#}");
        process::exit(1);
    }
    let (message, failed) = reload_message(&reload_running_daemon().await);
    if failed {
        eprintln!("{message}");
        process::exit(1);
    }
    println!("{message}");
    Ok(())
}

/// What asking the daemon to reload after a write came to.
#[derive(Debug)]
pub enum ReloadOutcome {
    /// No daemon listens: the change applies when one starts.
    NotRunning,
    /// The daemon reloaded; its report.
    Reloaded {
        applied: Vec<String>,
        restart_required: Vec<String>,
        warnings: Vec<String>,
    },
    /// The daemon refused the reload, or the request failed.
    Refused(String),
}

async fn reload_running_daemon() -> ReloadOutcome {
    use crate::ipc::{Request, Response};
    if matches!(
        crate::daemon::daemon_liveness().await,
        crate::daemon::DaemonLiveness::NotRunning
    ) {
        return ReloadOutcome::NotRunning;
    }
    match super::ipc_client::request_once(Request::Reload).await {
        Ok(Response::Reloaded {
            applied,
            restart_required,
            warnings,
        }) => ReloadOutcome::Reloaded {
            applied,
            restart_required,
            warnings,
        },
        Ok(Response::Error(e)) => ReloadOutcome::Refused(e),
        Ok(other) => ReloadOutcome::Refused(format!("unexpected reply ({})", other.kind())),
        Err(e) => ReloadOutcome::Refused(format!("{e:#}")),
    }
}

/// The message after a write, and whether it is a failure (exit 1). The
/// file is written in every case.
pub fn reload_message(outcome: &ReloadOutcome) -> (String, bool) {
    match outcome {
        ReloadOutcome::NotRunning => (
            "the daemon is not running; the change applies when it starts".to_string(),
            false,
        ),
        ReloadOutcome::Reloaded {
            applied,
            restart_required,
            warnings,
        } => (
            crate::config::format_reload(applied, restart_required, warnings),
            false,
        ),
        ReloadOutcome::Refused(e) => (
            format!("config.toml was written, but the daemon refused the reload: {e}"),
            true,
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dedup_line() -> crate::config::show::ShowLine {
        crate::config::show::ShowLine {
            path: "webhook.dedup_window".to_string(),
            value: "\"1m\"".to_string(),
            from_file: true,
        }
    }

    #[test]
    fn a_waiting_line_names_the_running_value() {
        let running = vec![crate::ipc::RunningValue {
            path: "webhook.dedup_window".to_string(),
            value: Some("\"10m\"".to_string()),
        }];
        let text = render_show_line(&dedup_line(), &running);
        assert!(text.starts_with(&dedup_line().to_string()), "{text}");
        assert!(text.contains("waiting for a restart"), "{text}");
        assert!(text.contains("10m"), "{text}");
    }

    #[test]
    fn a_line_not_waiting_is_unchanged() {
        let other = vec![crate::ipc::RunningValue {
            path: "sandbox.enabled".to_string(),
            value: Some("true".to_string()),
        }];
        assert_eq!(
            render_show_line(&dedup_line(), &other),
            dedup_line().to_string()
        );
        assert_eq!(
            render_show_line(&dedup_line(), &[]),
            dedup_line().to_string()
        );
    }

    fn error(message: &str) -> Diagnostic {
        use crate::config::KeyPath;
        Diagnostic::new(
            crate::config::Severity::Error,
            KeyPath::new().key("webhook"),
            "config.toml",
            message.to_string(),
        )
    }

    fn warning(message: &str) -> Diagnostic {
        use crate::config::KeyPath;
        Diagnostic::new(
            crate::config::Severity::Warning,
            KeyPath::new().key("chat"),
            "config.toml",
            message.to_string(),
        )
    }

    #[test]
    fn errors_set_the_flag_and_the_summary_counts_them() {
        let (text, is_error) =
            render_check_report("config.toml", &[error("bad key"), error("worse")]);
        assert!(is_error, "two errors must set the flag: {text}");
        assert!(
            text.ends_with("config.toml: 2 error(s), 0 warning(s)\n"),
            "{text}"
        );
        assert!(text.contains("error: webhook: bad key"), "{text}");
    }

    #[test]
    fn warnings_leave_the_flag_clear() {
        let (text, is_error) = render_check_report("config.toml", &[warning("odd glyphs")]);
        assert!(!is_error, "a warning exits 0: {text}");
        assert!(
            text.ends_with("config.toml: 0 error(s), 1 warning(s)\n"),
            "{text}"
        );
    }

    #[test]
    fn no_diagnostics_prints_ok() {
        let (text, is_error) = render_check_report("config.toml", &[]);
        assert_eq!(text, "config.toml: ok\n");
        assert!(!is_error);
    }

    #[test]
    fn mixed_severities_count_separately() {
        let (text, is_error) = render_check_report("config.toml", &[error("bad"), warning("odd")]);
        assert!(is_error);
        assert!(
            text.ends_with("config.toml: 1 error(s), 1 warning(s)\n"),
            "{text}"
        );
    }

    #[test]
    fn reload_message_when_no_daemon_runs_is_not_a_failure() {
        let (message, failed) = reload_message(&ReloadOutcome::NotRunning);
        assert!(!failed);
        assert!(message.contains("the daemon is not running"), "{message}");
    }

    #[test]
    fn reload_message_prints_the_daemons_report() {
        let (message, failed) = reload_message(&ReloadOutcome::Reloaded {
            applied: vec!["webhook.dedup_window".to_string()],
            restart_required: vec!["webhook.port".to_string()],
            warnings: Vec::new(),
        });
        assert!(!failed);
        assert!(message.contains("webhook.dedup_window"), "{message}");
        assert!(message.contains("webhook.port"), "{message}");
    }

    #[test]
    fn reload_message_for_a_refused_reload_is_a_failure_naming_the_write() {
        let (message, failed) = reload_message(&ReloadOutcome::Refused("bad secret".to_string()));
        assert!(failed);
        assert!(message.contains("config.toml was written"), "{message}");
        assert!(message.contains("bad secret"), "{message}");
    }
}
