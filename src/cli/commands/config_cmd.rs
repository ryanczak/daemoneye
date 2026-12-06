//! `daemoneye config` — the read-side configuration commands (M46 §3.5):
//! `check` prints the config report plus the workspace check and exits 1 on
//! any `Error`; `schema` prints the JSON Schema; `explain KEY` prints one
//! key's documentation read from the schema. Read-only: nothing here writes
//! or edits a file.

use std::path::PathBuf;
use std::process;

use clap::Subcommand;

use crate::config::diagnostic::Diagnostic;
use crate::config::{Config, explain};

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
}

/// `daemoneye config …` — dispatch the group's subcommands.
pub fn run_config(cmd: ConfigCommands) -> anyhow::Result<()> {
    match cmd {
        ConfigCommands::Check { file } => run_config_check(file.as_deref()),
        ConfigCommands::Schema => run_config_schema(),
        ConfigCommands::Explain { key } => run_config_explain(&key),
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
