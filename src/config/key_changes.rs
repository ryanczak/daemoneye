//! The keys a release removed or renamed (2.10.0, 2.17.0, 2.18.0): each one
//! present in a config is an `Error` at its old path naming what replaced
//! it. Split out of `load.rs` (M46 03b2) so the loader stays under the file
//! cap; `check_config_text` is the only caller.

use super::diagnostic::{Diagnostic, KeyPath, Severity};

/// The `[mcp.servers.<name>]` keys a release before 2.18.0 set at the
/// entry's own level, and what replaced each. Each present key is an `Error`
/// at its old path naming the new form.
const REMOVED_ENTRY_KEYS: [(&str, &str); 9] = [
    (
        "transport",
        "The transport is now one typed table: set `stdio = { … }` or \
         `http = { … }` on the entry.",
    ),
    (
        "command",
        "Move it and any `args` into `stdio = { command = …, args = … }`.",
    ),
    ("args", "Move it into `stdio = { args = […] }`."),
    ("env", "Move it into `stdio = { env = { … } }`."),
    (
        "env_passthrough",
        "Move it into `stdio = { env_passthrough = […] }`.",
    ),
    ("cwd", "Move it into `stdio = { cwd = … }`."),
    ("url", "Move it into `http = { url = … }`."),
    ("headers", "Move it into `http = { headers = { … } }`."),
    (
        "bearer_token_env",
        "Move it into `http = { bearer_token = { env = … } }`.",
    ),
];

/// One diagnostic per key a removed in 2.10.0 or 2.17.0. The messages are
/// today's migration texts; a key present in the parsed table is an `Error`
/// with that key's path. Deserialization still runs afterwards, so any other
/// error is reported too.
pub(super) fn removed_key_diagnostics(
    table: &toml::Table,
    path: &std::path::Path,
) -> Vec<Diagnostic> {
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
    if table.get("ai").and_then(|a| a.get("prompt")).is_some() {
        out.push(Diagnostic::new(
            Severity::Warning,
            KeyPath::new().key("ai").key("prompt"),
            &file,
            "[ai] prompt was removed in 2.24.0. Roles replaced prompts: set \
             role = \"daemoneye\" (or another role in etc/prompts/). The daemon \
             removes the line itself at its next start."
                .to_string(),
        ));
    }
    out.extend(executor_model_diagnostic(table, &file));
    out.extend(model_base_url_diagnostics(table, &file));
    out.extend(renamed_key_diagnostics(table, &file));
    out
}

/// `factory.roles.executor_model`, removed in 2.27.0: the executor is an agent,
/// which names its own model.
fn executor_model_diagnostic(table: &toml::Table, file: &str) -> Option<Diagnostic> {
    table.get("factory")?.get("roles")?.get("executor_model")?;
    Some(Diagnostic::new(
        Severity::Error,
        KeyPath::new()
            .key("factory")
            .key("roles")
            .key("executor_model"),
        file,
        "[factory.roles] executor_model was removed in 2.27.0. DaemonEye itself is the \
         executor now, as an agent of its own: set `model` in \
         ~/.daemoneye/agents/factory-executor/config.toml to the name of the \
         [models] entry, and delete this line. rexyMCP is not used any more."
            .to_string(),
    ))
}

/// A flat `models.<name>.base_url`, removed in 2.18.0: it moved under the
/// provider. The message names the entry's own provider when it is one of
/// the three OpenAI-compatible ones that take a `base_url`.
fn model_base_url_diagnostics(table: &toml::Table, file: &str) -> Vec<Diagnostic> {
    const COMPATIBLE: [&str; 3] = ["openai", "ollama", "lmstudio"];
    let Some(models) = table.get("models").and_then(|m| m.as_table()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (name, entry) in models {
        let Some(fields) = entry.as_table() else {
            continue;
        };
        if !fields.contains_key("base_url") {
            continue;
        }
        let word = match fields.get("provider") {
            Some(toml::Value::String(word)) => Some(word.as_str()),
            Some(toml::Value::Table(t)) if t.len() == 1 => t.keys().next().map(String::as_str),
            _ => None,
        };
        let form = match word.filter(|w| COMPATIBLE.contains(w)) {
            Some(word) => format!("provider = {{ {word} = {{ base_url = \"…\" }} }}"),
            None => "provider = { openai = { base_url = \"…\" } } (or ollama / lmstudio; \
                     only the OpenAI-compatible providers take a base_url)"
                .to_string(),
        };
        out.push(Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("models").key(name).key("base_url"),
            file,
            format!(
                "[models.{name}] base_url was removed in 2.18.0. It moved under \
                 the provider: {form}."
            ),
        ));
    }
    out
}

/// One `(old path, new key, example duration)` per key that dropped its unit
/// suffix in 2.18.0: a duration is a string now (`"10m"`), so the `_secs`
/// name is a lie. An old key in the parsed table is an `Error` at its path,
/// naming the new key and an example value. The last field is the value
/// kind: `"duration"` or `"size"`, so the refusal names the unit form.
pub(super) const RENAMED_KEYS: &[(&str, &str, &str, &str, &str)] = &[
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
            let Some(fields) = entry.as_table() else {
                continue;
            };
            if fields.contains_key("timeout_secs") {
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
            for (old, new_form) in REMOVED_ENTRY_KEYS {
                if fields.contains_key(old) {
                    out.push(Diagnostic::new(
                        Severity::Error,
                        KeyPath::new().key("mcp").key("servers").key(name).key(old),
                        file,
                        format!(
                            "[mcp.servers.{name}] {old} was removed in 2.18.0. \
                             {new_form}"
                        ),
                    ));
                }
            }
            // A `bearer_token_env` inside `http = { … }` sits one level
            // deeper than the entry keys; it refuses the same way, naming
            // the replacement.
            if let Some(http) = fields.get("http").and_then(|h| h.as_table())
                && http.contains_key("bearer_token_env")
            {
                let configured = http["bearer_token_env"].as_str().unwrap_or("…").to_string();
                out.push(Diagnostic::new(
                    Severity::Error,
                    KeyPath::new()
                        .key("mcp")
                        .key("servers")
                        .key(name)
                        .key("http")
                        .key("bearer_token_env"),
                    file,
                    format!(
                        "[mcp.servers.{name}] http.bearer_token_env was removed in \
                         2.18.0. Name the variable as the bearer token's source: \
                         bearer_token = {{ env = \"{configured}\" }}."
                    ),
                ));
            }
        }
    }
    if let Some(profiles) = table
        .get("sandbox")
        .and_then(|s| s.get("profile"))
        .and_then(|p| p.as_table())
    {
        for (name, entry) in profiles {
            let Some(fields) = entry.as_table() else {
                continue;
            };
            for (old, new_form) in MOVED_PROFILE_KEYS {
                if fields.contains_key(*old) {
                    out.push(Diagnostic::new(
                        Severity::Error,
                        KeyPath::new()
                            .key("sandbox")
                            .key("profile")
                            .key(name)
                            .key(old),
                        file,
                        format!(
                            "[sandbox.profile.{name}] {old} was removed in 2.18.0. \
                             {new_form}"
                        ),
                    ));
                }
            }
            for (index, secret) in fields
                .get("secrets")
                .and_then(|s| s.as_array())
                .into_iter()
                .flatten()
                .enumerate()
            {
                let Some(secret_fields) = secret.as_table() else {
                    continue;
                };
                for old in ["from_env", "command", "ref"] {
                    if secret_fields.contains_key(old) {
                        out.push(Diagnostic::new(
                            Severity::Error,
                            KeyPath::new()
                                .key("sandbox")
                                .key("profile")
                                .key(name)
                                .key("secrets")
                                .index(index)
                                .key(old),
                            file,
                            format!(
                                "[sandbox.profile.{name}.secrets] {old} was removed in \
                                 2.18.0. The source is one typed value now: \
                                 source = {{ {old} = \"…\" }}."
                            ),
                        ));
                    }
                }
            }
        }
    }
    out
}

/// One `(old key, new form)` per `[sandbox.profile.<name>]` key the 2.18.0
/// profile shapes removed: `network` became an enum that carries the proxy
/// lists, and the cloud keys moved under a `cloud = { … }` table.
const MOVED_PROFILE_KEYS: &[(&str, &str)] = &[
    (
        "proxy_allow",
        "The allow list moved into the network value: network = { proxy = \
         { allow = [...] } }.",
    ),
    (
        "proxy_deny",
        "The deny list moved into the network value: network = { proxy = \
         { deny = [...] } }.",
    ),
    (
        "location",
        "A profile is cloud when it has a cloud = { … } table: cloud = { \
         ttl = \"1h\", size = \"small\" }. Delete the line for a local \
         sandbox.",
    ),
    (
        "ttl",
        "The ttl moved under the cloud table: cloud = { ttl = \"1h\" }.",
    ),
    (
        "cloud_size",
        "The cloud shape moved under the cloud table: cloud = { size = \
         \"small\" }.",
    ),
];
