use anyhow::{Context, Result};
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
/// (config `[sessions] archive_retention_days`) deletes whole files only.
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

/// Parse `config.toml` text the way [`Config::load`] does: deserialize,
/// run the validators, and hand back the `Config`. Shared by `load` and
/// the `edit_file` config path, which validates an edited file in memory
/// before prompting — the error carries the same `parsing <path>` context
/// either way.
pub fn parse_config_text(path: &std::path::Path, text: &str) -> anyhow::Result<Config> {
    if let Ok(table) = text.parse::<toml::Table>() {
        let mut removed: Vec<String> = Vec::new();
        if table
            .get("webhook")
            .and_then(|w| w.get("severity_threshold"))
            .is_some()
        {
            let configured = table["webhook"]["severity_threshold"]
                .as_str()
                .unwrap_or("");
            removed.push(format!(
                "[webhook] severity_threshold was removed in 2.10.0. Route webhook notices \
                 instead:\n\
                 \x20 [[notifications.route]]\n\
                 \x20 sink = \"history\"\n\
                 \x20 sources = [\"webhook\"]\n\
                 \x20 min_severity = \"{configured}\"\n\
                 Webhook alerts also route by default at warning and above."
            ));
        }
        if table
            .get("notifications")
            .and_then(|n| n.get("on_alert"))
            .is_some()
        {
            removed.push(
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
            );
        }
        if let Some(sandbox) = table.get("sandbox") {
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
            if let Some(fields) = sandbox.as_table() {
                for key in RETIRED {
                    if fields.contains_key(*key) {
                        removed.push(format!(
                            "[sandbox] {key} was removed in 2.17.0. It applied only to the \
                             removed docker runtime; delete the line.{}",
                            if *key == "runtime" {
                                " An enabled sandbox always runs on sbx."
                            } else {
                                ""
                            }
                        ));
                    }
                }
                if let Some(limits) = fields.get("limits").and_then(|l| l.as_table()) {
                    for key in ["pids", "scratch"] {
                        if limits.contains_key(key) {
                            removed.push(format!(
                                "[sandbox.limits] {key} was removed in 2.17.0. It applied only \
                                 to the removed docker runtime; delete the line."
                            ));
                        }
                    }
                }
                if fields.contains_key("ghost_defaults") {
                    removed.push(
                        "[sandbox.ghost_defaults] was removed in 2.17.0. It applied only to \
                         the removed docker runtime; delete the table."
                            .to_string(),
                    );
                }
            }
        }
        if !removed.is_empty() {
            return Err(anyhow::Error::new(RemovedKeysError(format!(
                "{}: {}",
                path.display(),
                removed.join("\n\n")
            ))));
        }
    }
    let mut cfg: Config =
        toml::from_str(text).with_context(|| format!("parsing {}", path.display()))?;
    if cfg.models.is_empty() {
        anyhow::bail!(
            "{}: [models] is empty — define at least one model entry",
            path.display()
        );
    }
    cfg.validate_pricing();
    cfg.validate_compaction();
    cfg.validate_hosts();
    cfg.validate_budget();
    cfg.validate_routes()?;
    Ok(cfg)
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
        let path = etc_dir().join("config.toml");
        if !path.exists() {
            return Ok(Config::default());
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        super::parse_config_text(&path, &text)
    }

    /// A negative `budget.max_cost_per_day` is warned about and treated as
    /// `0` (off). Called from `Config::load()`.
    pub fn validate_budget(&mut self) {
        if self.budget.max_cost_per_day < 0.0 {
            log::warn!(
                "[budget] max_cost_per_day ({}) is negative — treated as 0 (no cap).",
                self.budget.max_cost_per_day
            );
            self.budget.max_cost_per_day = 0.0;
        }
    }

    /// Walk `[models.*]` at startup and log `warn!` for any model where
    /// pricing cannot be resolved (unknown model on a non-local provider).
    /// Called from `Config::load()` — emits at most one warning per model.
    pub fn validate_pricing(&self) {
        for (name, entry) in &self.models {
            if entry.provider == "ollama" || entry.provider == "lmstudio" {
                continue;
            }
            if entry.pricing().is_none() {
                log::warn!(
                    "[pricing] model '{}' (provider='{}', model='{}') has no known pricing — \
                     cost accounting will report $0 for this model. \
                     Set input_cost_per_mtok / output_cost_per_mtok in config.toml to fix.",
                    name,
                    entry.provider,
                    entry.model
                );
            }
        }
    }

    /// Validate compaction thresholds. Warns if `target_pct >= compact_at_pct`
    /// (hysteresis would be lost) and falls back to defaults for the pair so the
    /// compactor always frees a positive margin.
    pub fn validate_compaction(&mut self) {
        if self.compaction.target_pct >= self.compaction.compact_at_pct {
            let defaults = CompactionConfig::default();
            log::warn!(
                "[compaction] target_pct ({}) >= compact_at_pct ({}): hysteresis is lost. \
                 Falling back to defaults target_pct={}, compact_at_pct={}.",
                self.compaction.target_pct,
                self.compaction.compact_at_pct,
                defaults.target_pct,
                defaults.compact_at_pct,
            );
            self.compaction.target_pct = defaults.target_pct;
            self.compaction.compact_at_pct = defaults.compact_at_pct;
        }
    }

    /// Validate the `[[notifications.route]]` tables. Each error names the
    /// route by its 1-based position. Called from `Config::load()` via
    /// `parse_config_text` — an `Err` fails the load, so `reload` keeps the
    /// running config.
    pub fn validate_routes(&self) -> Result<()> {
        for (i, route) in self.notifications.route.iter().enumerate() {
            let name = format!("[[notifications.route]] #{}", i + 1);
            match route.sink {
                crate::config::RouteSink::Command => {
                    let blank = route
                        .command
                        .as_deref()
                        .map(|c| c.trim().is_empty())
                        .unwrap_or(true);
                    if blank {
                        anyhow::bail!(
                            "{name}: sink = \"command\" requires a non-empty command key"
                        );
                    }
                }
                crate::config::RouteSink::History
                | crate::config::RouteSink::ChatNotice
                | crate::config::RouteSink::Analyze => {
                    if route.command.is_some() {
                        anyhow::bail!("{name}: the command key only applies to sink = \"command\"");
                    }
                }
            }
        }
        Ok(())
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
