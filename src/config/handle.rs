//! The process-wide config handle: one `Config` the daemon swaps on reload.

use super::*;
use crate::config::schema::{ReloadClass, live_overrides, reload_class, restart_sections};
use crate::util::UnpoisonExt;
use std::sync::RwLock;

/// Fail-closed guard for the webhook listener (H2). Returns `Err` when the
/// configured bind would expose an unauthenticated webhook to the network.
/// The message must read both at daemon start and at reload, so it names no
/// start-specific action.
pub(crate) fn validate_webhook_bind(
    bind_ip: &std::net::IpAddr,
    secret: &str,
) -> Result<(), String> {
    // Every webhook post can launch an autonomous ghost shell that runs
    // arbitrary commands on this host. Exposing that to the network without
    // a bearer token is an unauthenticated remote-code-execution vector, so
    // refuse rather than serve it.
    if !bind_ip.is_loopback() && secret.trim().is_empty() {
        return Err(format!(
            "refusing the webhook listener on {bind_ip}: exposing DaemonEye's \
             webhook (which can launch ghost shells that run arbitrary commands) \
             to the network without a bearer token is unsafe. Either set \
             webhook.secret — ask DaemonEye in `daemoneye chat` (it prompts \
             privately), or run \
             `daemoneye config set-secret webhook.secret` — \
             or set webhook.bind_addr to 127.0.0.1."
        ));
    }
    Ok(())
}

/// The handle the daemon installs at startup. `reload()` re-reads
/// `config.toml`, keeps restart-only sections at their running values, and
/// reports which keys changed (applied now) and which wait for a restart.
pub struct ConfigHandle {
    running: RwLock<std::sync::Arc<Config>>,
}

impl ConfigHandle {
    /// Build a handle from an already-loaded `Config` (the daemon's startup load).
    pub fn new(start: Config) -> Self {
        ConfigHandle {
            running: RwLock::new(std::sync::Arc::new(start)),
        }
    }

    /// A clone of the running `Arc<Config>` — hand it out and drop the lock.
    pub fn current(&self) -> std::sync::Arc<Config> {
        self.running.read().unwrap_or_log().clone()
    }

    /// The dotted config keys that changed in a restart-only section and
    /// are still held at their running values until the daemon restarts —
    /// the diff `reload` would report, computed without swapping anything.
    /// The daemon-side answer to "what is waiting for a restart".
    pub fn pending_restart_keys(&self) -> Vec<String> {
        let old = self.current();
        match Config::check_file().into_config(&etc_dir().join("config.toml")) {
            Err(_) => Vec::new(),
            Ok(fresh) => restart_section_diff(&old, &fresh),
        }
    }

    /// Re-read `config.toml` the way `Config::load` does and swap what is
    /// safe to swap. Returns the reload report; the running config is only
    /// touched when the new file parses and deserializes.
    pub fn reload(&self) -> ReloadReport {
        let path = etc_dir().join("config.toml");
        let check = Config::check_file();
        let warnings: Vec<String> = check.warnings().map(|d| d.to_string()).collect();
        match check.into_config(&path) {
            Err(e) => ReloadReport {
                applied: Vec::new(),
                restart_required: Vec::new(),
                warnings: Vec::new(),
                error: Some(e),
            },
            Ok(mut fresh) => {
                let old = self.current();
                // Fail closed: a reload that would empty the secret while the
                // running listener is exposed is refused whole, running config
                // untouched. A disabled listener binds nothing, so the check
                // does not apply.
                let fresh_secret = fresh.webhook.secret.clone();
                if old.webhook.enabled {
                    let bind_ip: std::net::IpAddr = old
                        .webhook
                        .bind_addr
                        .parse()
                        .unwrap_or_else(|_| std::net::Ipv4Addr::LOCALHOST.into());
                    let exposed = fresh_secret
                        .as_ref()
                        .map(Secret::expose)
                        .unwrap_or_default();
                    if let Err(reason) = validate_webhook_bind(&bind_ip, &exposed) {
                        return ReloadReport {
                            applied: Vec::new(),
                            restart_required: Vec::new(),
                            warnings: Vec::new(),
                            error: Some(anyhow::anyhow!(
                                "reload refused (webhook.secret): {reason}"
                            )),
                        };
                    }
                }
                // Restart-only sections keep their running values; keys that
                // changed inside one are reported as waiting for a restart,
                // unless the key itself is classed live (`webhook.secret`,
                // `sandbox.profile`, `sandbox.script_profile`), which the
                // swap below applies back.
                let restart_required = restart_section_diff(&old, &fresh);
                let overrides = live_overrides();
                // Snapshot before holding: the overrides come out of the
                // freshly parsed config, not the running one.
                let held = fresh.clone();
                for name in restart_sections() {
                    hold_section(name, &mut fresh, &old);
                }
                for path in &overrides {
                    apply_live_override(path, &mut fresh, &held);
                }

                let applied = dotted_diff_map(&old, &fresh);
                {
                    let mut live = self.running.write().unwrap_or_log();
                    *live = std::sync::Arc::new(fresh);
                }
                ReloadReport {
                    applied,
                    restart_required: sorted(restart_required),
                    warnings,
                    error: None,
                }
            }
        }
    }
}

// ── Install once from run_daemon, read everywhere ────────────────────────────

static HANDLE: RwLock<Option<std::sync::Arc<ConfigHandle>>> = RwLock::new(None);

/// The startup load's error, carried beside the handle. `Some` means the
/// daemon is running on **fallback defaults** because its startup
/// `Config::load()` failed — the condition the ghost foreground gate fails
/// closed on (bug-19-1). A successful reload clears only the parts of the
/// condition the swap actually covered: `sandbox` is restart-only, so a
/// ghost stays refused until a restart with a readable file.
static STARTUP_ERROR: RwLock<Option<anyhow::Error>> = RwLock::new(None);

/// Install the process-wide handle. Called once by `run_daemon` at startup.
pub fn install(handle: std::sync::Arc<ConfigHandle>) {
    *HANDLE.write().unwrap_or_log() = Some(handle);
}
/// Record the startup load's outcome beside the handle. Called once by
/// `run_daemon`: `Err` when it fell back to defaults, `Ok(())` otherwise.
pub fn set_startup_error(result: anyhow::Result<()>) {
    *STARTUP_ERROR.write().unwrap_or_log() = result.err();
}

/// The startup load's error, when the daemon runs on fallback defaults.
/// Uninstalled (CLI processes, unit tests), there is no fallback condition
/// and `None` is returned.
pub fn startup_error() -> Option<anyhow::Error> {
    if !installed() {
        return None;
    }
    STARTUP_ERROR
        .read()
        .unwrap_or_log()
        .as_ref()
        .map(|e| anyhow::Error::msg(e.to_string()))
}
/// Is a handle installed? Tests that own a handle never install it.
pub fn installed() -> bool {
    HANDLE.read().unwrap_or_log().is_some()
}

/// Read the running config as an owned `Config`. Structured callers (the
/// scheduler task passes a `Config` into a spawned job) use this over
/// [`current`]; the clone is one arc-deref deep, not a model repaint.
pub fn schedule_config() -> Config {
    (*current()).clone()
}

/// Read the running config. Uninstalled, this loads from disk on each call —
/// the behaviour `Config::load().unwrap_or_default()` had at every per-request
/// site, so CLI processes and unit tests see no change.
pub fn current() -> std::sync::Arc<Config> {
    if let Some(h) = HANDLE.read().unwrap_or_log().clone() {
        return h.current();
    }
    std::sync::Arc::new(Config::load().unwrap_or_default())
}

/// The keys waiting for a restart in the running daemon
/// ([`ConfigHandle::pending_restart_keys`]). Uninstalled (CLI processes,
/// unit tests) nothing is running to compare against, so the list is empty.
pub fn pending_restart_keys() -> Vec<String> {
    HANDLE
        .read()
        .unwrap_or_log()
        .clone()
        .map(|h| h.pending_restart_keys())
        .unwrap_or_default()
}

/// The daemon-side reload: re-read the file, swap what is safe, re-init
/// masking and the stream-timeout budgets, and hand back the report the
/// IPC reply carries. `Ok` means the file was accepted (a no-change reload
/// gives empty lists); `Err` is the refusal — the running config is
/// untouched and the error carries its path and line.
pub fn daemon_reload() -> anyhow::Result<ReloadOutcome> {
    let handle = HANDLE.read().unwrap_or_log().clone().ok_or_else(|| {
        anyhow::anyhow!("no config handle is installed — reload is a daemon-side op")
    })?;
    let report = handle.reload();
    match report.error {
        Some(e) => Err(e),
        None => {
            // Masking and the stream budgets follow the swap. A turn already
            // streaming keeps the budgets it started with.
            crate::ai::filter::init_masking(&handle.current().masking.extra_patterns);
            crate::ai::init_stream_timeouts(handle.current().ai.stream_timeouts());
            Ok(ReloadOutcome {
                applied: report.applied,
                restart_required: report.restart_required,
                warnings: report.warnings,
            })
        }
    }
}

/// The payload of an accepted reload: what was swapped, what still waits for
/// a restart, and the config report's warnings, in report order.
#[derive(Debug, Clone)]
pub struct ReloadOutcome {
    pub applied: Vec<String>,
    pub restart_required: Vec<String>,
    pub warnings: Vec<String>,
}

/// Render the reload report: two labelled lists, or `nothing changed`, then
/// the config report's warnings when there are any. Pure, so the wording is
/// unit-testable.
pub fn format_reload(
    applied: &[String],
    restart_required: &[String],
    warnings: &[String],
) -> String {
    let mut out = if applied.is_empty() && restart_required.is_empty() {
        "nothing changed".to_string()
    } else {
        let mut lines = Vec::new();
        if applied.is_empty() {
            lines.push("applied: (none)".to_string());
        } else {
            lines.push(format!(
                "applied ({} key{}):",
                applied.len(),
                if applied.len() == 1 { "" } else { "s" }
            ));
            lines.extend(applied.iter().map(|k| format!("  {k}")));
        }
        if restart_required.is_empty() {
            lines.push("waiting for a restart: (none)".to_string());
        } else {
            lines.push(format!(
                "waiting for a restart ({} key{}):",
                restart_required.len(),
                if restart_required.len() == 1 { "" } else { "s" }
            ));
            lines.extend(restart_required.iter().map(|k| format!("  {k}")));
        }
        lines.join("\n")
    };
    if !warnings.is_empty() {
        out.push_str(&format!("\nwarnings ({}):", warnings.len()));
        for w in warnings {
            for line in w.lines() {
                out.push_str(&format!("\n  {line}"));
            }
        }
    }
    out
}

#[derive(Debug)]
pub struct ReloadReport {
    /// Dotted keys swapped into the running config, sorted, values never named.
    pub applied: Vec<String>,
    /// Dotted keys under a restart-only section that changed on disk.
    pub restart_required: Vec<String>,
    /// The config report's `Warning` diagnostics, in report order.
    pub warnings: Vec<String>,
    /// Refusal: the file failed to load; the running config is untouched.
    pub error: Option<anyhow::Error>,
}

/// Copy one restart-only section from the running config back over the fresh
/// one, so its keys stay until a restart. Returns `false` for a name that is
/// not a restart section — a bug, since `restart_sections()` names them.
fn hold_section(name: &str, fresh: &mut Config, old: &Config) -> bool {
    match name {
        "daemon" => fresh.daemon = old.daemon.clone(),
        "webhook" => fresh.webhook = old.webhook.clone(),
        "sandbox" => fresh.sandbox = old.sandbox.clone(),
        _ => return false,
    }
    true
}

/// The dotted keys that changed in a restart-only section and stay classed
/// `ReloadClass::Restart` — the `restart_required` list a reload reports.
/// Shared by `reload` (which then holds those sections) and
/// `pending_restart_keys` (which only reports), so the two cannot disagree.
fn restart_section_diff(old: &Config, fresh: &Config) -> Vec<String> {
    let mut changed = Vec::new();
    for name in restart_sections() {
        let (old_v, new_v) = (section_json(old, name), section_json(fresh, name));
        if old_v != new_v {
            changed.extend(dotted_diff(
                name,
                old_v.as_ref().unwrap_or(&serde_json::Value::Null),
                new_v.as_ref().unwrap_or(&serde_json::Value::Null),
            ));
        }
    }
    sorted(
        changed
            .into_iter()
            .filter(|key| reload_class(key) == ReloadClass::Restart)
            .collect(),
    )
}

/// Copy one live override from the fresh config into the held config, so a
/// reload rotates or replaces it despite its section being held. Returns
/// `false` for a path that is not a live override — a bug, since
/// `live_overrides()` names them.
fn apply_live_override(path: &str, held: &mut Config, fresh: &Config) -> bool {
    match path {
        "webhook.secret" => held.webhook.secret = fresh.webhook.secret.clone(),
        "sandbox.profile" => held.sandbox.profile = fresh.sandbox.profile.clone(),
        "sandbox.script_profile" => {
            held.sandbox.script_profile = fresh.sandbox.script_profile.clone()
        }
        "sandbox.chat" => held.sandbox.chat = fresh.sandbox.chat,
        "sandbox.chat_profile" => held.sandbox.chat_profile = fresh.sandbox.chat_profile.clone(),
        "sandbox.max_memory" => held.sandbox.max_memory = fresh.sandbox.max_memory,
        _ => return false,
    }
    true
}

/// Serialize one top-level section to JSON so two `Config`s can be compared
/// section by section. `name` is a `[models.*]`-free top-level key.
fn section_json(cfg: &Config, name: &str) -> Option<serde_json::Value> {
    let value = match name {
        "ai" => serde_json::to_value(&cfg.ai),
        "models" => serde_json::to_value(&cfg.models),
        "hosts" => serde_json::to_value(&cfg.hosts),
        "masking" => serde_json::to_value(&cfg.masking),
        "context" => serde_json::to_value(&cfg.context),
        "notifications" => serde_json::to_value(&cfg.notifications),
        "webhook" => serde_json::to_value(&cfg.webhook),
        "ghost" => serde_json::to_value(&cfg.ghost),
        "daemon" => serde_json::to_value(&cfg.daemon),
        "digest" => serde_json::to_value(&cfg.digest),
        "approvals" => serde_json::to_value(&cfg.approvals),
        "limits" => serde_json::to_value(&cfg.limits),
        "compaction" => serde_json::to_value(&cfg.compaction),
        "sessions" => serde_json::to_value(&cfg.sessions),
        "events" => serde_json::to_value(&cfg.events),
        "logging" => serde_json::to_value(&cfg.logging),
        "retention" => serde_json::to_value(&cfg.retention),
        "sandbox" => serde_json::to_value(&cfg.sandbox),
        "shells" => serde_json::to_value(&cfg.shells),
        "budget" => serde_json::to_value(&cfg.budget),
        "chat" => serde_json::to_value(&cfg.chat),
        "mcp" => serde_json::to_value(&cfg.mcp),
        _ => return None,
    };
    value.ok()
}

/// Dotted keys whose values differ between two configs, one section at a
/// time, then sorted. Values are compared but never carried — the report
/// names keys only.
fn dotted_diff_map(old: &Config, fresh: &Config) -> Vec<String> {
    let mut keys = Vec::new();
    for name in ALL_SECTIONS {
        let (Some(a), Some(b)) = (section_json(old, name), section_json(fresh, name)) else {
            continue;
        };
        if a != b {
            keys.extend(dotted_diff(name, &a, &b));
        }
    }
    sorted(keys)
}

/// All top-level section names, in `{}`-iterable order.
const ALL_SECTIONS: &[&str] = &[
    "ai",
    "models",
    "hosts",
    "mcp",
    "masking",
    "context",
    "notifications",
    "webhook",
    "ghost",
    "daemon",
    "digest",
    "approvals",
    "limits",
    "compaction",
    "sessions",
    "events",
    "logging",
    "retention",
    "sandbox",
    "shells",
    "budget",
    "chat",
];

/// Flatten a JSON diff into `section.key` leaf paths. Two objects are walked
/// key-wise; anything else compares whole. A leaf that differs becomes
/// `"{prefix}.{key}"`; a `models.<name>.api_key` shape comes out as-is.
fn dotted_diff(prefix: &str, old: &serde_json::Value, fresh: &serde_json::Value) -> Vec<String> {
    match (old, fresh) {
        (serde_json::Value::Object(a), serde_json::Value::Object(b)) => {
            let mut out = Vec::new();
            for (key, bv) in b {
                let av = a.get(key);
                if av != Some(bv) {
                    out.extend(dotted_diff(
                        &format!("{prefix}.{key}"),
                        &av.cloned().unwrap_or(serde_json::Value::Null),
                        bv,
                    ));
                }
            }
            for key in a.keys() {
                if !b.contains_key(key) {
                    out.push(format!("{prefix}.{key}"));
                }
            }
            out
        }
        _ => vec![prefix.to_string()],
    }
}

fn sorted(mut v: Vec<String>) -> Vec<String> {
    v.sort();
    v.dedup();
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::etc_dir;

    /// Write `etc/config.toml` under the test HOME, so handle reloads see it.
    fn write_config(text: &str) {
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(etc_dir().join("config.toml"), text).expect("write config.toml");
    }

    #[test]
    fn reload_swaps_a_runtime_section_and_names_the_changed_key() {
        let (_guard, _home) = crate::test_home();
        write_config("[limits]\ntotal_tool_calls_per_turn = 7\n");
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));

        write_config("[limits]\ntotal_tool_calls_per_turn = 42\n");
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a valid file reloads cleanly: {:?}",
            report.error
        );
        assert_eq!(
            report.applied,
            vec!["limits.total_tool_calls_per_turn".to_string()],
            "the changed key is named by its dotted path, got {:?}",
            report.applied
        );
        assert!(
            report.restart_required.is_empty(),
            "limits is runtime-swappable"
        );
        assert_eq!(
            handle.current().limits.total_tool_calls_per_turn,
            42,
            "the value followed the swap"
        );
    }

    #[test]
    fn pending_restart_keys_names_a_changed_restart_only_key_and_keeps_the_running_config() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n[limits]\nmax_turns = 10\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        // A restart-only key changed, a live key changed.
        write_config("[sandbox]\nenabled = true\n[limits]\nmax_turns = 42\n");
        let keys = handle.pending_restart_keys();

        assert_eq!(
            keys,
            vec!["sandbox.enabled".to_string()],
            "the restart-only key is named; the live key is not: {keys:?}"
        );
        assert!(
            !handle.current().sandbox.enabled,
            "pending_restart_keys swaps nothing: the running sandbox stays off"
        );
        assert_eq!(
            handle.current().limits.max_turns,
            10,
            "the running live key is untouched too"
        );
    }

    #[test]
    fn pending_restart_keys_is_empty_when_the_file_fails_to_load() {
        let (_guard, _home) = crate::test_home();
        write_config("[limits]\nmax_turns = 10\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("bogus_key = 1\n");
        assert!(
            handle.pending_restart_keys().is_empty(),
            "a file that does not parse reports nothing pending"
        );
    }

    #[test]
    fn pending_restart_keys_is_empty_when_nothing_changed() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        assert!(handle.pending_restart_keys().is_empty());
    }

    #[test]
    fn reload_reports_added_removed_and_changed_mcp_servers() {
        let (_guard, _home) = crate::test_home();
        write_config(
            "[mcp.servers.a]\nstdio = { command = \"a\" }\n\
             [mcp.servers.b]\nstdio = { command = \"b\" }\n",
        );
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));

        write_config(
            "[mcp.servers.b]\nstdio = { command = \"b\", args = [\"-v\"] }\n\
             [mcp.servers.c]\nstdio = { command = \"c\" }\n",
        );
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a valid file reloads cleanly: {:?}",
            report.error
        );
        let mut applied = report.applied.clone();
        applied.sort();
        assert!(
            applied.contains(&"mcp.servers.a".to_string()),
            "the removed server is named: {applied:?}"
        );
        assert!(
            applied.contains(&"mcp.servers.b.stdio.args".to_string()),
            "the changed field is named: {applied:?}"
        );
        assert!(
            applied.contains(&"mcp.servers.c".to_string()),
            "the added server is named: {applied:?}"
        );
        assert!(
            report
                .restart_required
                .iter()
                .all(|k| !k.starts_with("mcp")),
            "mcp is runtime-swappable, got {:?}",
            report.restart_required
        );
    }

    #[test]
    fn reload_refuses_an_invalid_file_and_keeps_the_running_config() {
        let _guard = crate::test_home();
        write_config("[limits]\ntotal_tool_calls_per_turn = 7\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("limits = total [nonsense");
        let report = handle.reload();

        let err = report
            .error
            .as_ref()
            .expect("a broken file is refused, not defaulted");
        let text = format!("{err:#}");
        assert!(
            text.contains("config.toml"),
            "the refusal names the file: {text}"
        );
        assert!(
            text.contains("line"),
            "the refusal carries the toml line: {text}"
        );
        assert!(report.applied.is_empty() && report.restart_required.is_empty());
        assert_eq!(
            handle.current().limits.total_tool_calls_per_turn,
            7,
            "the running config survives the refusal"
        );
    }

    #[test]
    fn reload_holds_restart_only_sections_and_names_them() {
        let _guard = crate::test_home();
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::default()));

        write_config("[sandbox]\nenabled = true\n");
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "sandbox.enabled parses: {:?}",
            report.error
        );
        assert!(
            report
                .restart_required
                .contains(&"sandbox.enabled".to_string()),
            "a changed [sandbox] key waits for a restart: {:?}",
            report.restart_required
        );
        assert!(
            !report.applied.contains(&"sandbox.enabled".to_string()),
            "a restart-only key is never reported as applied: {:?}",
            report.applied
        );
        assert!(
            !handle.current().sandbox.enabled,
            "the running sandbox stays off until a restart"
        );
    }

    #[test]
    fn reload_holds_the_webhook_port_for_a_restart() {
        let _guard = crate::test_home();
        write_config("[webhook]\nport = 9393\nsecret = \"keep\"\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("[webhook]\nport = 9400\nsecret = \"keep\"\n");
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "the file parses: {:?}",
            report.error
        );
        assert!(
            report
                .restart_required
                .contains(&"webhook.port".to_string()),
            "the port waits for a restart: {:?}",
            report.restart_required
        );
        assert!(
            !report.applied.contains(&"webhook.port".to_string()),
            "the port is never applied live: {:?}",
            report.applied
        );
        assert_eq!(
            handle.current().webhook.port,
            9393,
            "the running port is unchanged until a restart"
        );
    }

    #[test]
    fn reload_refuses_to_empty_the_secret_on_a_public_bind() {
        let _guard = crate::test_home();
        write_config("[webhook]\nbind_addr = \"0.0.0.0\"\nenabled = true\nsecret = \"old\"\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("[webhook]\nbind_addr = \"0.0.0.0\"\nenabled = true\nsecret = \"\"\n");
        let report = handle.reload();

        let err = report
            .error
            .as_ref()
            .expect("emptying the secret on an exposed bind is refused");
        let text = format!("{err:#}");
        assert!(
            text.contains("webhook.secret"),
            "the refusal names the key: {text}"
        );
        assert!(
            report.applied.is_empty() && report.restart_required.is_empty(),
            "nothing is applied from a refused reload: {:?}",
            report
        );
        assert_eq!(
            handle.current().webhook.secret,
            Some(Secret::literal("old")),
            "the running secret survives the refusal"
        );
    }

    #[test]
    fn reload_reply_names_keys_never_values() {
        let _guard = crate::test_home();
        write_config(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\napi_key = \"sk-old\"\n[limits]\ntotal_tool_calls_per_turn = 1\n",
        );
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\napi_key = \"sk-new-secret-value\"\n[limits]\ntotal_tool_calls_per_turn = 1\n",
        );
        let report = handle.reload();

        let named = report.applied.join(";");
        assert!(
            named.contains("models.default.api_key"),
            "the changed key is named: {named}"
        );
        assert_eq!(
            handle
                .current()
                .models
                .get("default")
                .map(|m| m.api_key.clone()),
            Some(Some(Secret::literal("sk-new-secret-value"))),
            "models swaps live: the running config carries the new key"
        );
        let all = format!("{report:?}");
        assert!(
            !all.contains("sk-new-secret-value") && !all.contains("sk-old"),
            "no value is ever printed: {all}"
        );
    }

    #[test]
    fn reload_with_no_change_reports_nothing_changed() {
        let _guard = crate::test_home();
        write_config("[limits]\ntotal_tool_calls_per_turn = 7\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        let report = handle.reload();
        assert!(report.error.is_none());
        assert!(
            report.applied.is_empty() && report.restart_required.is_empty(),
            "no change gives two empty lists: applied={:?} restart={:?}",
            report.applied,
            report.restart_required
        );
    }

    #[test]
    fn reload_rotates_the_webhook_secret() {
        let _guard = crate::test_home();
        write_config("[webhook]\nsecret = \"old\"\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("[webhook]\nsecret = \"new\"\n");
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a valid file reloads cleanly: {:?}",
            report.error
        );
        assert!(
            report.applied.contains(&"webhook.secret".to_string()),
            "the rotated secret is reported as applied: {:?}",
            report.applied
        );
        assert!(
            !report
                .restart_required
                .contains(&"webhook.secret".to_string()),
            "the secret never waits for a restart: {:?}",
            report.restart_required
        );
        assert_eq!(
            handle.current().webhook.secret,
            Some(Secret::literal("new")),
            "the running secret followed the reload"
        );
    }

    #[test]
    fn reload_with_a_disabled_webhook_skips_the_secret_check() {
        let _guard = crate::test_home();
        write_config("[webhook]\nbind_addr = \"0.0.0.0\"\nenabled = false\nsecret = \"old\"\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config("[webhook]\nbind_addr = \"0.0.0.0\"\nenabled = false\nsecret = \"\"\n");
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a disabled listener binds nothing, so an empty secret is allowed: {:?}",
            report.error
        );
        assert!(
            report.applied.contains(&"webhook.secret".to_string()),
            "the secret change is still applied: {:?}",
            report.applied
        );
        assert_eq!(
            handle.current().webhook.secret,
            None,
            "the running config took the empty secret"
        );
    }

    #[test]
    fn an_uninstalled_handle_reads_the_file_each_call() {
        let _guard = crate::test_home();
        assert!(!installed(), "unit tests never install the global handle");

        write_config("[limits]\ntotal_tool_calls_per_turn = 7\n");
        assert_eq!(super::current().limits.total_tool_calls_per_turn, 7);

        write_config("[limits]\ntotal_tool_calls_per_turn = 9\n");
        assert_eq!(
            super::current().limits.total_tool_calls_per_turn,
            9,
            "uninstalled, current() re-reads the file on every call"
        );
    }

    #[test]
    fn reload_carries_the_reports_warnings() {
        let _guard = crate::test_home();
        write_config("[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\n");
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));

        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a warning alone never refuses the reload: {:?}",
            report.error
        );
        assert_eq!(
            report.warnings.len(),
            1,
            "the pricing warning: {:?}",
            report.warnings
        );
        let pricing = report
            .warnings
            .iter()
            .find(|w| w.contains("pricing"))
            .expect("the pricing warning is in the report");
        assert!(
            pricing.contains("warning: models.default: [pricing] model 'default'")
                && pricing.contains("has no known pricing"),
            "the report carries the pricing diagnostic's Display text: {pricing:?}"
        );
        assert!(
            report.applied.is_empty() && report.restart_required.is_empty(),
            "no key changed: {:?}",
            report
        );

        write_config(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"m2\"\n\
             [limits]\ntotal_tool_calls_per_turn = 3\n",
        );
        let report = handle.reload();
        assert!(
            report.error.is_none(),
            "the second reload is also accepted: {:?}",
            report.error
        );
        assert!(
            report
                .warnings
                .iter()
                .filter(|w| w.contains("pricing"))
                .count()
                == 1,
            "exactly one pricing warning, again: {:?}",
            report.warnings
        );
        assert_eq!(
            handle.current().limits.total_tool_calls_per_turn,
            3,
            "the swap still happens alongside the warnings"
        );
    }

    #[test]
    fn reload_refusal_names_every_error() {
        let _guard = crate::test_home();
        write_config("[limits]\ntotal_tool_calls_per_turn = 7\n");
        let handle = std::sync::Arc::new(ConfigHandle::new(Config::load().expect("start")));

        write_config(
            "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\
             [[notifications.route]]\nsink = \"command\"\n\
             [[notifications.route]]\nsink = \"history\"\ncommand = \"echo hi\"\n",
        );
        let report = handle.reload();

        let err = report
            .error
            .as_ref()
            .expect("two bad routes refuse the reload");
        let text = format!("{err:#}");
        assert!(text.contains("#1"), "the refusal names route #1: {text}");
        assert!(text.contains("#2"), "the refusal names route #2: {text}");
        assert!(
            report.applied.is_empty() && report.restart_required.is_empty(),
            "nothing is applied from a refused reload: {:?}",
            report
        );
        assert_eq!(
            handle.current().limits.total_tool_calls_per_turn,
            7,
            "the running config survives the refusal"
        );
    }

    #[test]
    fn config_reload_class_every_override_has_an_arm() {
        assert_eq!(
            live_overrides(),
            vec![
                "sandbox.chat".to_string(),
                "sandbox.chat_profile".to_string(),
                "sandbox.max_memory".to_string(),
                "sandbox.profile".to_string(),
                "sandbox.script_profile".to_string(),
                "webhook.secret".to_string(),
            ],
            "exactly the live overrides the schema marks"
        );
        let held = Config::default();
        for path in live_overrides() {
            assert!(
                apply_live_override(&path, &mut held.clone(), &Config::default()),
                "`apply_live_override` has an arm for `{path}`"
            );
        }
        assert!(
            !apply_live_override("sandbox.enabled", &mut held.clone(), &Config::default()),
            "`sandbox.enabled` is restart-only, not a live override"
        );
        for name in restart_sections() {
            assert!(
                hold_section(name, &mut held.clone(), &Config::default()),
                "`hold_section` has an arm for `{name}`"
            );
        }
        assert!(
            !hold_section("ai", &mut held.clone(), &Config::default()),
            "`ai` is live, not held"
        );
    }

    #[test]
    fn chat_keys_are_applied_by_reload() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n");
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));
        write_config("[sandbox]\nenabled = false\nchat = false\nchat_profile = \"work\"\n");
        let report = handle.reload();
        assert!(report.error.is_none(), "{:?}", report.error);
        for key in ["sandbox.chat", "sandbox.chat_profile"] {
            assert!(
                report.applied.contains(&key.to_string()),
                "`{key}` is applied: {:?}",
                report.applied
            );
        }
        assert!(
            report.restart_required.is_empty(),
            "{:?}",
            report.restart_required
        );
        let now = handle.current();
        assert!(!now.sandbox.chat, "chat followed the swap");
        assert_eq!(
            now.sandbox.chat_profile, "work",
            "chat_profile followed the swap"
        );
    }

    #[test]
    fn max_memory_is_applied_by_reload() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n");
        let start = Config::load().expect("start config");
        assert_eq!(
            start.sandbox.max_memory,
            crate::config::MaxMemory::Auto,
            "the key starts at its auto default"
        );
        let handle = std::sync::Arc::new(ConfigHandle::new(start));
        write_config("[sandbox]\nenabled = false\nmax_memory = \"8GiB\"\n");
        let report = handle.reload();
        assert!(report.error.is_none(), "{:?}", report.error);
        assert!(
            report.applied.contains(&"sandbox.max_memory".to_string()),
            "`sandbox.max_memory` is applied: {:?}",
            report.applied
        );
        assert!(
            report.restart_required.is_empty(),
            "a live key never asks for a restart: {:?}",
            report.restart_required
        );
        assert_eq!(
            handle.current().sandbox.max_memory,
            crate::config::MaxMemory::Sized(8 * 1024 * 1024 * 1024),
            "the budget followed the swap"
        );
    }

    #[test]
    fn reload_live_profile_applies_without_restart() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n");
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));
        assert!(
            handle.current().sandbox.profile.is_empty(),
            "the running config starts without profiles"
        );

        write_config(
            "[sandbox]\nenabled = false\nscript_profile = \"ci\"\n\
             [sandbox.profile.ci]\n[sandbox.profile.ci.network]\nproxy = []\n",
        );
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a valid file reloads cleanly: {:?}",
            report.error
        );
        assert!(
            report
                .applied
                .iter()
                .any(|k| k.starts_with("sandbox.profile")),
            "the profile change is applied: {:?}",
            report.applied
        );
        assert!(
            report
                .applied
                .contains(&"sandbox.script_profile".to_string()),
            "`sandbox.script_profile` is applied: {:?}",
            report.applied
        );
        assert!(
            report.restart_required.is_empty(),
            "nothing in this change waits for a restart: {:?}",
            report.restart_required
        );
        assert!(
            handle.current().sandbox.profile.contains_key("ci"),
            "the `ci` profile followed the swap"
        );
        assert!(
            !handle.current().sandbox.enabled,
            "`sandbox.enabled` stays at its running value"
        );
    }

    #[test]
    fn reload_live_profile_keeps_enabled_for_restart() {
        let (_guard, _home) = crate::test_home();
        write_config("[sandbox]\nenabled = false\n");
        let start = Config::load().expect("start config");
        let handle = std::sync::Arc::new(ConfigHandle::new(start));

        write_config(
            "[sandbox]\nenabled = true\nscript_profile = \"ci\"\n\
             [sandbox.profile.ci]\n[sandbox.profile.ci.network]\nproxy = []\n",
        );
        let report = handle.reload();

        assert!(
            report.error.is_none(),
            "a valid file reloads cleanly: {:?}",
            report.error
        );
        assert!(
            report
                .restart_required
                .contains(&"sandbox.enabled".to_string()),
            "`sandbox.enabled` waits for a restart: {:?}",
            report.restart_required
        );
        assert!(
            !report.applied.contains(&"sandbox.enabled".to_string()),
            "`sandbox.enabled` is not applied: {:?}",
            report.applied
        );
        assert!(
            !handle.current().sandbox.enabled,
            "`sandbox.enabled` keeps its running value"
        );
        assert!(
            handle.current().sandbox.profile.contains_key("ci"),
            "the profile change is still applied"
        );
    }
}
