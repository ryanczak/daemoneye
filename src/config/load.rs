use anyhow::Result;
use std::path::PathBuf;

use super::seeds::SRE_PROMPT_TOML;
use super::*;

pub use crate::paths::{
    config_dir, current_event_segment_path, events_dir, events_path, var_log_dir,
};

/// `~/.daemoneye/etc/` — user-editable configuration files.
pub fn etc_dir() -> PathBuf {
    config_dir().join("etc")
}

/// `~/.daemoneye/var/run/` — sockets, lock files, mutable runtime state.
pub fn var_run_dir() -> PathBuf {
    config_dir().join("var/run")
}

/// `~/.daemoneye/var/log/pipe/` — per-pane capture logs left by an older
/// daemon's tmux pipe; swept for leftovers only (M27 installs no pipe).
pub fn pipe_log_dir() -> PathBuf {
    config_dir().join("var/log/pipe")
}

/// `~/.daemoneye/var/log/panes/` — archived background-window scrollback logs.
pub fn pane_logs_dir() -> PathBuf {
    config_dir().join("var/log/panes")
}

/// Directory where per-shell runtime state lives: `~/.daemoneye/var/run/shells/`.
pub fn shells_dir() -> PathBuf {
    var_run_dir().join("shells")
}

/// `~/.daemoneye/var/run/ssh/` — SSH ControlMaster sockets, one per
/// connection (`%C`). Created on demand; the sockets are owned by `ssh`.
pub fn ssh_dir() -> PathBuf {
    var_run_dir().join("ssh")
}

/// Directory where shell session recordings are stored: `~/.daemoneye/var/log/shells/`.
pub fn shell_logs_dir() -> PathBuf {
    var_log_dir().join("shells")
}

/// `~/.daemoneye/var/index/` — derived indexes (FTS5 memory index).
pub fn var_index_dir() -> PathBuf {
    config_dir().join("var/index")
}

/// `~/.daemoneye/var/index/memory.db` — SQLite FTS5 memory index.
pub fn memory_index_path() -> PathBuf {
    var_index_dir().join("memory.db")
}

/// `~/.daemoneye/bin/` — symlinks/wrappers for the compiled agent and scripts.
pub fn bin_dir() -> PathBuf {
    config_dir().join("bin")
}

/// Default path for the daemon log file: `~/.daemoneye/var/log/daemon.log`.
pub fn default_log_path() -> PathBuf {
    var_log_dir().join("daemon.log")
}

/// Default path for the Unix domain socket: `~/.daemoneye/var/run/daemoneye.sock`.
///
/// Using the user's home directory rather than `/tmp` prevents other local users
/// from pre-creating a symlink or connecting to the socket.
pub fn default_socket_path() -> PathBuf {
    var_run_dir().join("daemoneye.sock")
}

/// Default path for the instance lock / PID file:
/// `~/.daemoneye/var/run/daemoneye.pid`.
pub fn default_pid_path() -> PathBuf {
    var_run_dir().join("daemoneye.pid")
}

/// Directory where user prompt TOML files are stored: `~/.daemoneye/etc/prompts/`.
pub fn prompts_dir() -> PathBuf {
    etc_dir().join("prompts")
}

/// Directory where per-session JSONL history files are stored: `~/.daemoneye/var/log/sessions/`.
pub fn sessions_dir() -> PathBuf {
    var_log_dir().join("sessions")
}

/// Path to the append-only archive of every message this session has
/// exchanged. NEVER rewritten or truncated by any code path — retention
/// (config `[sessions] archive_retention`) deletes whole files only.
pub fn archive_file(id: &str) -> PathBuf {
    sessions_dir().join(format!("{}.archive.jsonl", id))
}

/// Directory where per-run turn logs are stored: `~/.daemoneye/var/log/runs/`.
/// One `<run-id>.jsonl` file per run.
pub fn runs_dir() -> PathBuf {
    var_log_dir().join("runs")
}

/// `~/.daemoneye/agents/` — root directory for agent configs.
pub fn agents_dir() -> PathBuf {
    config_dir().join("agents")
}

/// `~/.daemoneye/agents/<name>/` — directory for a specific agent.
pub fn agent_dir(name: &str) -> PathBuf {
    agents_dir().join(name)
}

/// A config that still sets a key removed in 2.10.0. Unlike other load
/// errors, the daemon refuses to start on it: falling back to the defaults
/// would hide the migration message behind an unrelated failure (or run on
/// the wrong provider) — `run_daemon` downcasts for it.
#[derive(Debug)]
pub struct RemovedKeysError(pub String);

impl std::fmt::Display for RemovedKeysError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for RemovedKeysError {}

/// The report of one config check: every diagnostic found, and the config
/// when none of them is an `Error`.
#[derive(Debug)]
pub struct ConfigCheck {
    pub diagnostics: Vec<Diagnostic>,
    pub config: Option<Config>,
}

impl ConfigCheck {
    /// The `Warning` diagnostics, in report order.
    pub fn warnings(&self) -> impl Iterator<Item = &Diagnostic> {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
    }

    /// The config, or the error a load refuses with: a [`RemovedKeysError`]
    /// when the file still sets a removed key, otherwise every `Error`
    /// diagnostic, one per line. `Warning`s never refuse.
    pub fn into_config(self, path: &std::path::Path) -> anyhow::Result<Config> {
        let removed_keys = self.diagnostics.iter().any(|d| {
            d.severity == Severity::Error
                && !d.path.is_empty()
                && (d.message.contains("was removed in") || d.message.contains("was renamed in"))
        });
        if removed_keys {
            let lines: Vec<String> = self
                .diagnostics
                .iter()
                .filter(|d| d.severity == Severity::Error)
                .map(|d| d.message.clone())
                .collect();
            return Err(anyhow::Error::new(RemovedKeysError(format!(
                "{}: {}",
                path.display(),
                lines.join("\n\n")
            ))));
        }
        let errors: Vec<String> = self
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.to_string())
            .collect();
        if !errors.is_empty() {
            anyhow::bail!("{}: {}", path.display(), errors.join("\n"));
        }
        self.config
            .ok_or_else(|| anyhow::anyhow!("checking {}: no config", path.display()))
    }
}

/// One diagnostic per key a removed in 2.10.0 or 2.17.0. The messages are
/// today's migration texts; a key present in the parsed table is an `Error`
/// with that key's path. Deserialization still runs afterwards, so any other
/// error is reported too.
fn removed_key_diagnostics(table: &toml::Table, path: &std::path::Path) -> Vec<Diagnostic> {
    let file = path.display().to_string();
    let mut out = Vec::new();
    if table
        .get("webhook")
        .and_then(|w| w.get("severity_threshold"))
        .is_some()
    {
        let configured = table["webhook"]["severity_threshold"]
            .as_str()
            .unwrap_or("");
        out.push(Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("webhook").key("severity_threshold"),
            &file,
            format!(
                "[webhook] severity_threshold was removed in 2.10.0. Route webhook notices \
                 instead:\n\
                 \x20 [[notifications.route]]\n\
                 \x20 sink = \"history\"\n\
                 \x20 sources = [\"webhook\"]\n\
                 \x20 min_severity = \"{configured}\"\n\
                 Webhook alerts also route by default at warning and above."
            ),
        ));
    }
    if table
        .get("notifications")
        .and_then(|n| n.get("on_alert"))
        .is_some()
    {
        out.push(Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("notifications").key("on_alert"),
            &file,
            "[notifications] on_alert was removed in 2.10.0. Reproduce it with two routes \
             (put your command where the placeholder is):\n\
             \x20 [[notifications.route]]\n\
             \x20 sink = \"command\"\n\
             \x20 sources = [\"scheduler\", \"watchdog\"]\n\
             \x20 command = \"<your on_alert command>\"\n\
             \n\
             \x20 [[notifications.route]]\n\
             \x20 sink = \"command\"\n\
             \x20 sources = [\"webhook\"]\n\
             \x20 min_severity = \"warning\"\n\
             \x20 command = \"<your on_alert command>\""
                .to_string(),
        ));
    }
    if let Some(fields) = table.get("sandbox").and_then(|s| s.as_table()) {
        // Docker-era keys removed in 2.17.0: they applied only to the
        // docker runtime, which no longer exists. A config holding one
        // refuses to load rather than silently ignoring it.
        const RETIRED: &[&str] = &[
            "runtime",
            "image",
            "proxy_image",
            "workdir",
            "run_as",
            "docker_host",
        ];
        for key in RETIRED {
            if fields.contains_key(*key) {
                out.push(Diagnostic::new(
                    Severity::Error,
                    KeyPath::new().key("sandbox").key(key),
                    &file,
                    format!(
                        "[sandbox] {key} was removed in 2.17.0. It applied only to the \
                         removed docker runtime; delete the line.{}",
                        if *key == "runtime" {
                            " An enabled sandbox always runs on sbx."
                        } else {
                            ""
                        }
                    ),
                ));
            }
        }
        if let Some(limits) = fields.get("limits").and_then(|l| l.as_table()) {
            for key in ["pids", "scratch"] {
                if limits.contains_key(key) {
                    out.push(Diagnostic::new(
                        Severity::Error,
                        KeyPath::new().key("sandbox").key("limits").key(key),
                        &file,
                        format!(
                            "[sandbox.limits] {key} was removed in 2.17.0. It applied only \
                             to the removed docker runtime; delete the line."
                        ),
                    ));
                }
            }
        }
        if fields.contains_key("ghost_defaults") {
            out.push(Diagnostic::new(
                Severity::Error,
                KeyPath::new().key("sandbox").key("ghost_defaults"),
                &file,
                "[sandbox.ghost_defaults] was removed in 2.17.0. It applied only to \
                 the removed docker runtime; delete the table."
                    .to_string(),
            ));
        }
    }
    if table.get("execution").is_some() {
        out.push(Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("execution"),
            &file,
            "[execution] was removed in 2.18.0. Commands always run in the \
             daemon's PTY shells; delete the table."
                .to_string(),
        ));
    }
    if table
        .get("daemon")
        .and_then(|d| d.get("tmux_session"))
        .is_some()
    {
        out.push(Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("daemon").key("tmux_session"),
            &file,
            "[daemon] tmux_session was removed in 2.18.0. The daemon no longer \
             observes tmux; delete the line."
                .to_string(),
        ));
    }
    out.extend(renamed_key_diagnostics(table, &file));
    out
}

/// One `(old path, new key, example duration)` per key that dropped its unit
/// suffix in 2.18.0: a duration is a string now (`"10m"`), so the `_secs`
/// name is a lie. An old key in the parsed table is an `Error` at its path,
/// naming the new key and an example value. The last field is the value
/// kind: `"duration"` or `"size"`, so the refusal names the unit form.
const RENAMED_KEYS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "shells",
        "exited_retention_secs",
        "exited_retention",
        "5m",
        "duration",
    ),
    (
        "shells",
        "detach_close_secs",
        "detach_close",
        "1m",
        "duration",
    ),
    ("shells", "idle_reap_secs", "idle_reap", "1h", "duration"),
    (
        "shells",
        "log_retention_days",
        "log_retention",
        "7d",
        "duration",
    ),
    (
        "limits",
        "turn_timeout_secs",
        "turn_timeout",
        "1h",
        "duration",
    ),
    (
        "ai",
        "first_token_timeout_secs",
        "first_token_timeout",
        "10m",
        "duration",
    ),
    (
        "ai",
        "stream_idle_timeout_secs",
        "stream_idle_timeout",
        "4m",
        "duration",
    ),
    (
        "ai",
        "connect_timeout_secs",
        "connect_timeout",
        "30s",
        "duration",
    ),
    (
        "sessions",
        "archive_retention_days",
        "archive_retention",
        "7d",
        "duration",
    ),
    (
        "sessions",
        "log_retention_days",
        "log_retention",
        "7d",
        "duration",
    ),
    ("events", "retention_days", "retention", "90d", "duration"),
    (
        "retention",
        "pane_log_retention_days",
        "pane_log_retention",
        "7d",
        "duration",
    ),
    (
        "retention",
        "mailbox_retention_days",
        "mailbox_retention",
        "7d",
        "duration",
    ),
    (
        "webhook",
        "dedup_window_secs",
        "dedup_window",
        "5m",
        "duration",
    ),
    ("logging", "log_max_bytes", "log_max_size", "5MiB", "size"),
];

/// The diagnostics for every renamed key present in `table`. The
/// `mcp.servers` row applies to every entry in the map, naming the server.
fn renamed_key_diagnostics(table: &toml::Table, file: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (section, old, new, example, kind) in RENAMED_KEYS {
        if let Some(fields) = table.get(*section).and_then(|s| s.as_table())
            && fields.contains_key(*old)
        {
            out.push(Diagnostic::new(
                Severity::Error,
                KeyPath::new().key(section).key(old),
                file,
                format!(
                    "[{section}] {old} was renamed in 2.18.0 to {new}, which takes a \
                     {kind} such as \"{example}\"."
                ),
            ));
        }
    }
    if let Some(servers) = table
        .get("mcp")
        .and_then(|m| m.get("servers"))
        .and_then(|s| s.as_table())
    {
        for (name, entry) in servers {
            if entry
                .as_table()
                .is_some_and(|e| e.contains_key("timeout_secs"))
            {
                out.push(Diagnostic::new(
                    Severity::Error,
                    KeyPath::new()
                        .key("mcp")
                        .key("servers")
                        .key(name)
                        .key("timeout_secs"),
                    file,
                    format!(
                        "[mcp.servers.{name}] timeout_secs was renamed in 2.18.0 to \
                         timeout, which takes a duration such as \"2m\"."
                    ),
                ));
            }
        }
    }
    out
}

/// Parse `config.toml` text and run every config-only check, collecting
/// **every** problem — not the first. The `Config` is `Some` exactly when no
/// diagnostic is an `Error`. Shared by `Config::load` and `check_file`; the
/// `edit_file` config path joins in phase 01b.
pub fn check_config_text(path: &std::path::Path, text: &str) -> ConfigCheck {
    let file = path.display().to_string();
    let mut diagnostics: Vec<Diagnostic> = Vec::new();

    let table = text.parse::<toml::Table>().ok();
    let removed = table
        .as_ref()
        .map(|t| removed_key_diagnostics(t, path))
        .unwrap_or_default();

    let deserialized: Option<Config> = match toml::from_str(text) {
        Ok(cfg) => Some(cfg),
        Err(err) => {
            let message = err.message().to_string();
            let span = err.span();
            let location = span
                .clone()
                .map(|span| super::diagnostic::line_col(text, span.start));
            match super::unknown_key::unknown_value_diagnostic(&message, span.clone(), &file, text)
                .or_else(|| super::unknown_key::unknown_key_diagnostic(&message, span, &file, text))
            {
                // A removed key: its removed-key diagnostic is the one report.
                Some(d) if super::unknown_key::removed_key_covers(&d, &removed) => {}
                Some(d) => diagnostics.push(d),
                None => {
                    let mut diagnostic =
                        Diagnostic::new(Severity::Error, KeyPath::new(), &file, message);
                    if let Some((line, col)) = location {
                        diagnostic = diagnostic.at(line, col);
                    }
                    diagnostics.push(diagnostic);
                }
            }
            None
        }
    };

    diagnostics.extend(removed);

    let mut corrected = deserialized.clone();
    if let Some(cfg) = &mut corrected {
        if cfg.models.is_empty() {
            diagnostics.push(Diagnostic::new(
                Severity::Error,
                KeyPath::new().key("models"),
                &file,
                "[models] is empty — define at least one model entry".to_string(),
            ));
        } else {
            diagnostics.extend(pricing_diagnostics(cfg, &file, text));
            diagnostics.extend(compaction_diagnostics(cfg, &file, text));
            diagnostics.extend(budget_diagnostics(cfg, &file, text));
        }
        diagnostics.extend(host_diagnostics(cfg, &file, text));
        diagnostics.extend(mcp_diagnostics(cfg, &file, text));
        for d in cfg.sandbox.diagnostics(&file) {
            diagnostics.push(at_path(d, text));
        }
        diagnostics.extend(limits_diagnostics(&cfg.limits, &file, text));
        diagnostics.extend(route_diagnostics(cfg, &file, text));
    }

    let has_error = diagnostics.iter().any(|d| d.severity == Severity::Error);
    let config = if has_error { None } else { corrected };
    ConfigCheck {
        diagnostics,
        config,
    }
}

/// Every pricing diagnostic for the `[models.*]` entries that resolve no
/// pricing (unknown model on a non-local provider) — one warning per model.
fn pricing_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let mut names: Vec<&String> = cfg.models.keys().collect();
    names.sort();
    names
        .into_iter()
        .filter_map(|name| {
            let entry = &cfg.models[name];
            if entry.provider == "ollama" || entry.provider == "lmstudio" {
                return None;
            }
            if entry.pricing().is_some() {
                return None;
            }
            let message = format!(
                "[pricing] model '{name}' (provider='{}', model='{}') has no known pricing — \
                 cost accounting will report $0 for this model. \
                 Set input_cost_per_mtok / output_cost_per_mtok in config.toml to fix.",
                entry.provider, entry.model
            );
            let mut diagnostic = Diagnostic::new(
                Severity::Warning,
                KeyPath::new().key("models").key(name),
                file,
                message,
            );
            if let Some((line, col)) =
                super::diagnostic::locate(text, &KeyPath::new().key("models").key(name))
            {
                diagnostic = diagnostic.at(line, col);
            }
            Some(diagnostic)
        })
        .collect()
}

/// The compaction-hysteresis diagnostic. Corrects the pair in place (as the
/// `validate_compaction` it replaces did) and reports the correction.
fn compaction_diagnostics(cfg: &mut Config, file: &str, text: &str) -> Vec<Diagnostic> {
    if cfg.compaction.target_pct < cfg.compaction.compact_at_pct {
        return Vec::new();
    }
    let defaults = CompactionConfig::default();
    let message = format!(
        "[compaction] target_pct ({}) >= compact_at_pct ({}): hysteresis is lost. \
         Falling back to defaults target_pct={}, compact_at_pct={}.",
        cfg.compaction.target_pct,
        cfg.compaction.compact_at_pct,
        defaults.target_pct,
        defaults.compact_at_pct,
    );
    cfg.compaction.target_pct = defaults.target_pct;
    cfg.compaction.compact_at_pct = defaults.compact_at_pct;
    let mut diagnostic = Diagnostic::new(
        Severity::Warning,
        KeyPath::new().key("compaction").key("target_pct"),
        file,
        message,
    );
    if let Some((line, col)) =
        super::diagnostic::locate(text, &KeyPath::new().key("compaction").key("target_pct"))
    {
        diagnostic = diagnostic.at(line, col);
    }
    vec![diagnostic]
}

/// The negative-budget diagnostic. Corrects the value in place (as the
/// `validate_budget` it replaced did) and reports the correction.
fn budget_diagnostics(cfg: &mut Config, file: &str, text: &str) -> Vec<Diagnostic> {
    if cfg.budget.max_cost_per_day >= 0.0 {
        return Vec::new();
    }
    let message = format!(
        "[budget] max_cost_per_day ({}) is negative — treated as 0 (no cap).",
        cfg.budget.max_cost_per_day
    );
    cfg.budget.max_cost_per_day = 0.0;
    let mut diagnostic = Diagnostic::new(
        Severity::Warning,
        KeyPath::new().key("budget").key("max_cost_per_day"),
        file,
        message,
    );
    if let Some((line, col)) =
        super::diagnostic::locate(text, &KeyPath::new().key("budget").key("max_cost_per_day"))
    {
        diagnostic = diagnostic.at(line, col);
    }
    vec![diagnostic]
}

/// Every `[hosts.*]` diagnostic, one warning per bad entry.
fn host_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let mut names: Vec<&String> = cfg.hosts.keys().collect();
    names.sort();
    let mut out = Vec::new();
    for name in names {
        let problems = Config::host_problems(&cfg.hosts[name], name);
        for message in problems {
            let path = KeyPath::new().key("hosts").key(name);
            let mut diagnostic = Diagnostic::new(Severity::Warning, path.clone(), file, message);
            if let Some((line, col)) = super::diagnostic::locate(text, &path) {
                diagnostic = diagnostic.at(line, col);
            }
            out.push(diagnostic);
        }
    }
    out
}

/// Every `[mcp.servers.*]` diagnostic, one warning per bad entry.
fn mcp_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (name, entry) in &cfg.mcp.servers {
        for message in entry.problems(name) {
            let path = KeyPath::new().key("mcp").key("servers").key(name);
            let mut diagnostic = Diagnostic::new(Severity::Warning, path.clone(), file, message);
            if let Some((line, col)) = super::diagnostic::locate(text, &path) {
                diagnostic = diagnostic.at(line, col);
            }
            out.push(diagnostic);
        }
    }
    out
}

/// Attach the located position of `d.path` in `text`, when the key is there.
fn at_path(d: Diagnostic, text: &str) -> Diagnostic {
    match super::diagnostic::locate(text, &d.path) {
        Some((line, col)) => d.at(line, col),
        None => d,
    }
}

/// Every `[limits] per_tool` diagnostic for an approval-gated tool.
fn limits_diagnostics(limits: &LimitsConfig, file: &str, text: &str) -> Vec<Diagnostic> {
    limits
        .diagnostics(file)
        .into_iter()
        .map(|d| at_path(d, text))
        .collect()
}

/// Every `[[notifications.route]]` diagnostic: one `Error` per bad route. The message keeps today's wording
/// (the 1-based route position).
fn route_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    for (i, route) in cfg.notifications.route.iter().enumerate() {
        let name = format!("[[notifications.route]] #{}", i + 1);
        let message = match route.sink {
            crate::config::RouteSink::Command => {
                let blank = route
                    .command
                    .as_deref()
                    .map(|c| c.trim().is_empty())
                    .unwrap_or(true);
                if blank {
                    Some(format!(
                        "{name}: sink = \"command\" requires a non-empty command key"
                    ))
                } else {
                    None
                }
            }
            crate::config::RouteSink::History
            | crate::config::RouteSink::ChatNotice
            | crate::config::RouteSink::Analyze => {
                if route.command.is_some() {
                    Some(format!(
                        "{name}: the command key only applies to sink = \"command\""
                    ))
                } else {
                    None
                }
            }
        };
        let Some(message) = message else {
            continue;
        };
        let path = KeyPath::new().key("notifications").key("route").index(i);
        let mut diagnostic = Diagnostic::new(Severity::Error, path.clone(), file, message);
        if let Some((line, col)) = super::diagnostic::locate(text, &path) {
            diagnostic = diagnostic.at(line, col);
        }
        out.push(diagnostic);
    }
    out
}

/// Parse `config.toml` text the way [`Config::load`] does: run every
/// config check, and hand back the `Config` or the refusal
/// ([`ConfigCheck::into_config`]). Shared by `load` and the `edit_file`
/// config path, which validates an edited file in memory before prompting.
pub fn parse_config_text(path: &std::path::Path, text: &str) -> anyhow::Result<Config> {
    check_config_text(path, text).into_config(path)
}

impl Config {
    /// Resolve a named model entry.  `name = None` resolves the `"default"` model.
    /// Falls back to `"default"` if the named key is absent, then to any first
    /// entry.  Panics only if the models map is completely empty (should never
    /// happen with `Default::default()`).
    pub fn resolve_model(&self, name: Option<&str>) -> &ModelEntry {
        let key = self.resolve_model_key(name);
        self.models
            .get(key)
            .or_else(|| self.models.get("default"))
            .or_else(|| self.models.values().next())
            // INVARIANT: parse_config_text rejects an empty models map, and
            // Config::load and daemon reload both go through it.
            .expect("models map must not be empty")
    }

    /// Key of the model entry `resolve_model` returns: the requested name if
    /// it is configured, else `"default"`, else the first entry's key.
    pub fn resolve_model_key(&self, name: Option<&str>) -> &str {
        match name.and_then(|n| self.models.get_key_value(n)) {
            Some((key, _)) => key.as_str(),
            None if self.models.contains_key("default") => "default",
            None => self
                .models
                .keys()
                .next()
                .map(|s| s.as_str())
                .unwrap_or("default"),
        }
    }

    /// Return a sorted list of all configured model names.
    pub fn available_models(&self) -> Vec<&str> {
        let mut keys: Vec<&str> = self.models.keys().map(|s| s.as_str()).collect();
        keys.sort();
        keys
    }

    /// Load configuration from `~/.daemoneye/etc/config.toml`.
    /// Returns `Config::default()` if the file does not exist yet.
    pub fn load() -> Result<Self> {
        Self::check_file().into_config(&etc_dir().join("config.toml"))
    }

    /// Check `~/.daemoneye/etc/config.toml` without refusing on a `Warning`.
    /// A missing file is `Config::default()` with no diagnostics.
    pub fn check_file() -> ConfigCheck {
        let path = etc_dir().join("config.toml");
        if !path.exists() {
            return ConfigCheck {
                diagnostics: Vec::new(),
                config: Some(Config::default()),
            };
        }
        match std::fs::read_to_string(&path) {
            Ok(text) => check_config_text(&path, &text),
            Err(e) => ConfigCheck {
                diagnostics: vec![Diagnostic::new(
                    Severity::Error,
                    KeyPath::new(),
                    &path.display().to_string(),
                    format!("reading {}: {e}", path.display()),
                )],
                config: None,
            },
        }
    }

    /// Return the path to the schedules JSON store: `~/.daemoneye/var/run/schedules.json`.
    pub fn schedules_path() -> PathBuf {
        var_run_dir().join("schedules.json")
    }
}

/// Return the path to the scripts directory: `~/.daemoneye/scripts/`.
pub fn scripts_dir() -> PathBuf {
    config_dir().join("scripts")
}

/// Return the path to the runbooks directory: `~/.daemoneye/runbooks/`.
pub fn runbooks_dir() -> PathBuf {
    config_dir().join("runbooks")
}

/// Return the path to the sbx kits directory: `~/.daemoneye/kits/`.
pub fn kits_dir() -> PathBuf {
    config_dir().join("kits")
}

/// Load a named prompt from ~/.daemoneye/prompts/<name>.toml.
/// Falls back to the built-in SRE prompt for "sre", then to the minimal default.
pub fn load_named_prompt(name: &str) -> PromptDef {
    // An invalid name would join into a path outside etc/prompts/; fall back
    // exactly as for a missing file.
    if crate::util::validate_path_name("prompt name", name).is_err() {
        return PromptDef::builtin_minimal();
    }
    // First try the file on disk.
    let path = prompts_dir().join(format!("{name}.toml"));
    if let Ok(text) = std::fs::read_to_string(&path)
        && let Ok(def) = toml::from_str::<PromptDef>(&text)
    {
        return def;
    }
    // Fall back to the compiled-in SRE prompt.
    if name == "sre"
        && let Ok(def) = toml::from_str::<PromptDef>(SRE_PROMPT_TOML)
    {
        return def;
    }
    PromptDef::builtin_minimal()
}

#[cfg(test)]
mod check_tests {
    use super::check_config_text;

    fn check(text: &str) -> super::ConfigCheck {
        check_config_text(std::path::Path::new("config.toml"), text)
    }

    fn base_model() -> &'static str {
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\
         api_key = \"k\"\n"
    }

    #[test]
    fn check_collects_every_problem() {
        let text = base_model().to_string()
            + "[models.ghost]\nprovider = \"openai\"\nmodel = \"no-such-model\"\n\
             [sandbox]\nscript_profile = \"missing\"\n\
             [[notifications.route]]\nsink = \"command\"\n";
        let out = check(&text);
        let warnings: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Warning)
            .collect();
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .collect();
        assert_eq!(
            warnings.len(),
            3,
            "the base model, the unknown-pricing model and the dangling script_profile warn: {:?}",
            out.diagnostics
        );
        assert!(
            warnings
                .iter()
                .any(|d| d.path.to_string() == "models.ghost"),
            "the unknown-pricing warning names its model: {:?}",
            warnings
        );
        assert!(
            warnings
                .iter()
                .any(|d| d.path.to_string() == "sandbox.script_profile"),
            "the dangling script_profile warning names its key: {:?}",
            warnings
        );
        assert!(
            warnings
                .iter()
                .any(|d| d.path.to_string() == "models.default"),
            "the base model itself has no known pricing: {:?}",
            warnings
        );
        assert_eq!(errors.len(), 1, "the command-less route is refused");
        assert!(
            errors[0]
                .path
                .to_string()
                .starts_with("notifications.route["),
            "the route error names its index: {:?}",
            errors[0].path
        );
        assert!(out.config.is_none(), "an error means no config");
    }

    #[test]
    fn check_parse_error_has_a_location() {
        let text = "a = 1\nb = 2\nc = [\n";
        let out = check(text);
        assert!(out.config.is_none());
        assert_eq!(out.diagnostics.len(), 1, "{:?}", out.diagnostics);
        let d = &out.diagnostics[0];
        assert_eq!(d.severity, super::Severity::Error);
        assert_eq!(d.location, Some((3, 6)), "line 3, the byte offset of [");
        assert!(d.path.is_empty(), "a syntax error has no key path");
    }

    #[test]
    fn check_keeps_todays_severities() {
        let warning = check(&format!(
            "{}[models.oops]\nprovider = \"openai\"\nmodel = \"nope\"\n[hosts.bad]\nssh = \"\"\n",
            base_model()
        ));
        assert_eq!(warning.diagnostics.len(), 3, "{:?}", warning.diagnostics);
        assert!(
            warning
                .diagnostics
                .iter()
                .all(|d| d.severity == super::Severity::Warning)
        );
        assert!(warning.config.is_some(), "a warning still loads");

        let error = check("[models]\n");
        assert_eq!(error.diagnostics.len(), 1);
        assert_eq!(error.diagnostics[0].severity, super::Severity::Error);
        assert_eq!(error.diagnostics[0].path.to_string(), "models");
        assert!(error.config.is_none(), "an error refuses the load");
    }

    #[test]
    fn check_still_corrects_budget_and_compaction() {
        let text = base_model().to_string()
            + "[budget]\nmax_cost_per_day = -1.0\n\
             [compaction]\ncompact_at_pct = 60\ntarget_pct = 80\n";
        let out = check(&text);
        let cfg = out.config.expect("corrections are warnings, not errors");
        assert_eq!(cfg.budget.max_cost_per_day, 0.0);
        let d = super::CompactionConfig::default();
        assert_eq!(cfg.compaction.target_pct, d.target_pct);
        assert_eq!(cfg.compaction.compact_at_pct, d.compact_at_pct);
        for path in ["budget.max_cost_per_day", "compaction.target_pct"] {
            let hit = out
                .diagnostics
                .iter()
                .find(|diag| diag.path.to_string() == path);
            assert!(hit.is_some(), "{path} is reported: {:?}", out.diagnostics);
            assert_eq!(
                hit.expect("checked above").severity,
                super::Severity::Warning
            );
        }
    }

    #[test]
    fn removed_keys_are_one_diagnostic_each_with_a_path() {
        let text = base_model().to_string()
            + "[webhook]\nseverity_threshold = \"warning\"\n\
             [sandbox]\nruntime = \"docker\"\n";
        let out = check(&text);
        let removed: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.message.contains("was removed in"))
            .collect();
        assert_eq!(removed.len(), 2, "{:?}", out.diagnostics);
        assert_eq!(
            removed
                .iter()
                .map(|d| d.path.to_string())
                .collect::<Vec<_>>(),
            vec!["webhook.severity_threshold", "sandbox.runtime"]
        );
        for d in &removed {
            assert_eq!(d.severity, super::Severity::Error);
        }
        let err = super::parse_config_text(std::path::Path::new("config.toml"), &text)
            .expect_err("a removed key refuses the load");
        assert!(
            err.downcast_ref::<super::RemovedKeysError>().is_some(),
            "still the typed removed-keys error: {err:#}"
        );
    }

    #[test]
    fn execution_table_is_a_removed_key() {
        let text = "[execution]\nbackend = \"pty\"\n\n".to_string() + base_model();
        let out = check(&text);
        let hits: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.path.to_string() == "execution")
            .collect();
        assert_eq!(hits.len(), 1, "{:?}", out.diagnostics);
        assert_eq!(hits[0].severity, super::Severity::Error);
        let errors = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .count();
        assert_eq!(
            errors, 1,
            "one Error in total, no unknown-field copy: {:?}",
            out.diagnostics
        );
        assert!(
            hits[0].message.contains("removed in 2.18.0"),
            "{:?}",
            hits[0].message
        );
        let err = super::parse_config_text(std::path::Path::new("config.toml"), &text)
            .expect_err("a removed key refuses the load");
        assert!(
            err.downcast_ref::<super::RemovedKeysError>().is_some(),
            "still the typed removed-keys error: {err:#}"
        );
    }

    #[test]
    fn tmux_session_is_a_removed_key() {
        let text = "[daemon]\ntmux_session = \"x\"\n\n".to_string() + base_model();
        let out = check(&text);
        let hits: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.path.to_string() == "daemon.tmux_session")
            .collect();
        assert_eq!(hits.len(), 1, "{:?}", out.diagnostics);
        assert_eq!(hits[0].severity, super::Severity::Error);
        let errors = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .count();
        assert_eq!(
            errors, 1,
            "one Error in total, no unknown-field copy: {:?}",
            out.diagnostics
        );
        assert!(
            hits[0].message.contains("removed in 2.18.0"),
            "{:?}",
            hits[0].message
        );
        let err = super::parse_config_text(std::path::Path::new("config.toml"), &text)
            .expect_err("a removed key refuses the load");
        assert!(
            err.downcast_ref::<super::RemovedKeysError>().is_some(),
            "still the typed removed-keys error: {err:#}"
        );
    }

    #[test]
    fn check_file_without_a_file_is_clean() {
        let (_guard, home) = crate::test_home();
        let out = super::Config::check_file();
        assert!(out.diagnostics.is_empty(), "{:?}", out.diagnostics);
        assert!(out.config.is_some());
        drop(home);
    }

    #[test]
    fn check_locates_every_pathed_diagnostic() {
        let text = base_model().to_string()
            + "[sandbox]\nscript_profile = \"missing\"\n\
             [hosts.bad]\nssh = \"\"\n[chat]\nglyphs = \"fancy\"\n";
        let out = check(&text);
        assert!(!out.diagnostics.is_empty());
        for d in &out.diagnostics {
            assert!(
                d.location.is_some(),
                "{} carries a location: {:?}",
                d.path,
                d.location
            );
        }
    }
}

#[cfg(test)]
mod renamed_key_tests {
    use super::check_config_text;

    fn check(text: &str) -> super::ConfigCheck {
        check_config_text(std::path::Path::new("config.toml"), text)
    }

    fn base_model() -> &'static str {
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\
         api_key = \"k\"\n"
    }

    #[test]
    fn renamed_key_is_refused_naming_its_new_spelling() {
        let text = base_model().to_string() + "[shells]\nidle_reap_secs = 600\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .collect();
        assert_eq!(
            errors.len(),
            1,
            "exactly one Error in total, no unknown-field copy: {:?}",
            out.diagnostics
        );
        assert_eq!(errors[0].path.to_string(), "shells.idle_reap_secs");
        assert!(
            errors[0].message.contains("renamed in 2.18.0 to idle_reap"),
            "{:?}",
            errors[0].message
        );
        let err = super::parse_config_text(std::path::Path::new("config.toml"), &text)
            .expect_err("a renamed key refuses the load");
        assert!(
            err.downcast_ref::<super::RemovedKeysError>().is_some(),
            "a renamed key is a removed-keys error: {err:#}"
        );
    }

    #[test]
    fn renamed_key_in_a_name_map_entry() {
        let text = base_model().to_string()
            + "[mcp.servers.fs]\ntransport = \"stdio\"\ncommand = \"x\"\n\
               timeout_secs = 30\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .collect();
        assert_eq!(
            errors.len(),
            1,
            "exactly one Error in total: {:?}",
            out.diagnostics
        );
        assert_eq!(
            errors[0].path.to_string(),
            "mcp.servers.fs.timeout_secs",
            "{:?}",
            out.diagnostics
        );
        assert!(
            errors[0].message.contains("renamed in 2.18.0 to timeout"),
            "the refusal names the server's new key: {:?}",
            errors[0].message
        );
    }

    #[test]
    fn every_renamed_key_is_refused() {
        let rows: &[(&str, &str)] = &[
            ("shells", "exited_retention_secs"),
            ("shells", "detach_close_secs"),
            ("shells", "idle_reap_secs"),
            ("shells", "log_retention_days"),
            ("limits", "turn_timeout_secs"),
            ("ai", "first_token_timeout_secs"),
            ("ai", "stream_idle_timeout_secs"),
            ("ai", "connect_timeout_secs"),
            ("sessions", "archive_retention_days"),
            ("sessions", "log_retention_days"),
            ("events", "retention_days"),
            ("retention", "pane_log_retention_days"),
            ("retention", "mailbox_retention_days"),
            ("webhook", "dedup_window_secs"),
            ("logging", "log_max_bytes"),
        ];
        for (section, old) in rows {
            let text = format!("{}\n[{section}]\n{old} = 10\n", base_model());
            let out = check(&text);
            let errors: Vec<_> = out
                .diagnostics
                .iter()
                .filter(|d| d.severity == super::Severity::Error)
                .collect();
            assert_eq!(
                errors.len(),
                1,
                "[{section}] {old} gives exactly one Error: {:?}",
                out.diagnostics
            );
            assert_eq!(
                errors[0].path.to_string(),
                format!("{section}.{old}"),
                "the Error sits at the old key's path"
            );
            assert!(
                errors[0].message.contains("was renamed in"),
                "{:?}",
                errors[0].message
            );
        }
        let text = base_model().to_string()
            + "[mcp.servers.fs]\ntransport = \"stdio\"\ncommand = \"x\"\n\
               timeout_secs = 30\n";
        let out = check(&text);
        let errors = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .count();
        assert_eq!(
            errors, 1,
            "the mcp.servers row also gives exactly one Error: {:?}",
            out.diagnostics
        );
    }

    #[test]
    fn renamed_size_key_names_its_unit() {
        let text = base_model().to_string() + "[logging]\nlog_max_bytes = 5242880\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == super::Severity::Error)
            .collect();
        assert_eq!(
            errors.len(),
            1,
            "exactly one Error in total: {:?}",
            out.diagnostics
        );
        assert!(
            errors[0]
                .message
                .contains("renamed in 2.18.0 to log_max_size"),
            "the refusal names the new key: {:?}",
            errors[0].message
        );
        assert!(
            errors[0].message.contains("a size such as"),
            "the refusal names the value kind: {:?}",
            errors[0].message
        );
    }
}

#[cfg(test)]
mod ssh_dir_tests {
    use super::ssh_dir;
    use crate::config::lifecycle::POLICY_TABLE;
    use crate::config::path_audit::INVENTORY;

    #[test]
    fn ssh_dir_is_under_var_run() {
        let _guard = crate::test_home_guard();
        let dir = ssh_dir();
        assert!(
            dir.ends_with("var/run/ssh"),
            "the ControlMaster socket dir sits under var/run: {}",
            dir.display()
        );
        assert!(
            dir.starts_with(crate::config::config_dir()),
            "it is under the daemon's own config tree: {} vs {}",
            dir.display(),
            crate::config::config_dir().display()
        );
    }

    #[test]
    fn ssh_dir_has_lifecycle_and_audit_rows() {
        let lifecycle_hit = POLICY_TABLE
            .iter()
            .filter(|e| e.path == "var/run/ssh")
            .count();
        assert_eq!(
            lifecycle_hit, 1,
            "exactly one lifecycle row names var/run/ssh"
        );
        let audit_hit = INVENTORY.iter().filter(|e| e.path == "var/run/ssh").count();
        assert_eq!(audit_hit, 1, "exactly one audit row names var/run/ssh");
        let row = POLICY_TABLE
            .iter()
            .find(|e| e.path == "var/run/ssh")
            .expect("the lifecycle row above");
        assert!(
            format!("{:?}", row.intent).contains("ClearAtStartup"),
            "a stale ControlMaster socket is cleared at startup: {:?}",
            row.intent
        );
        let audit = INVENTORY
            .iter()
            .find(|e| e.path == "var/run/ssh")
            .expect("the audit row above");
        assert_eq!(
            audit.source, "config::ssh_dir()",
            "the row names its source"
        );
    }
}
