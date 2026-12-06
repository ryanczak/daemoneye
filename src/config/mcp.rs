//! MCP server configuration: `[mcp.servers.<name>]`, one table per server.
//! Parsed and validated here; connecting (phase 03) and supervising
//! (phase 04) live elsewhere.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

use super::Config;
use super::secret::Secret;

/// The `[mcp]` section: MCP servers keyed by name.
///
/// One `[mcp.servers.<name>]` table per MCP tool server. The name becomes
/// part of the tool name `mcp__<name>__<tool>`: 1–32 characters, ASCII
/// letters, digits, `-` and `_`, with no `__`. An entry sets exactly one
/// transport table: a `stdio` table (`command` required, with optional
/// `args`, `env`, `env_passthrough`, `cwd`) or an `http` table (`url`
/// required, with optional `headers`, `bearer_token`; prefer
/// `{ env = … }` or `{ file = … }` to a literal token). `roots` are the
/// directories the server is told it may work in (`roots/list`). A bad
/// entry is logged at daemon startup and skipped — it never stops the
/// daemon. rexyMCP (`rexymcp serve --config <repo>/rexymcp.toml`) checks a
/// `repo_path` against `CLAUDE_PROJECT_DIR`, not `roots/list`: set it in
/// `env`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct McpConfig {
    /// One `[mcp.servers.<name>]` table per server.
    #[serde(default)]
    pub servers: BTreeMap<String, McpServerEntry>,
}

/// How the client reaches an MCP server.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, schemars::JsonSchema, Deserialize,
)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "lowercase")]
pub enum McpTransport {
    #[default]
    Stdio,
    Http,
}

/// A stdio server's own keys: the process to start and how it runs.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct StdioServer {
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_passthrough: Vec<String>,
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
}

/// An http server's own keys: the endpoint and how to authenticate. Header
/// values and the bearer token are `Secret`s: any of the three forms, never
/// printed. `bearer_token = ""` means absent, like the seeded config's
/// `api_key = ""`.
#[derive(Debug, Clone, PartialEq, Default, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HttpServer {
    pub url: String,
    #[serde(default)]
    pub headers: BTreeMap<String, Secret>,
    #[serde(
        default,
        deserialize_with = "super::secret::empty_literal_is_absent",
        skip_serializing_if = "Option::is_none"
    )]
    pub bearer_token: Option<Secret>,
}

/// One transport, and only its keys: `stdio = { … }` or `http = { … }`.
/// Read and written through `McpServerToml`'s `stdio` / `http` fields.
#[derive(Debug, Clone, PartialEq)]
pub enum McpServerTransport {
    Stdio(StdioServer),
    Http(HttpServer),
}

impl McpServerTransport {
    /// The kind the status code reports (`McpServerStatus`, `daemoneye mcp
    /// list`, doctor).
    pub fn kind(&self) -> McpTransport {
        match self {
            McpServerTransport::Stdio(_) => McpTransport::Stdio,
            McpServerTransport::Http(_) => McpTransport::Http,
        }
    }
}

/// The TOML shape of one `[mcp.servers.<name>]` entry: the transport table,
/// then the keys both transports share. `deny_unknown_fields` refuses the
/// flat transport keys a release before 2.18.0 set — those are removed keys
/// with their own migration message (see `key_changes`).
#[derive(Debug, Clone, PartialEq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerToml {
    #[serde(default)]
    pub stdio: Option<StdioServer>,
    #[serde(default)]
    pub http: Option<HttpServer>,
    #[serde(default)]
    pub roots: Vec<std::path::PathBuf>,
    #[serde(default = "mcp_default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub always_load: bool,
    #[serde(default)]
    pub auto_approve: Vec<String>,
    #[serde(default = "mcp_default_timeout")]
    pub timeout: super::units::ConfigDuration,
}

/// One `[mcp.servers.<name>]` entry, read and written through
/// `McpServerToml`, whose `deny_unknown_fields` refuses a typo'd key at
/// load, naming it.
#[derive(Debug, Clone, PartialEq, Deserialize, schemars::JsonSchema, Serialize)]
#[serde(try_from = "McpServerToml", into = "McpServerToml")]
pub struct McpServerEntry {
    pub transport: McpServerTransport,
    pub roots: Vec<std::path::PathBuf>,
    pub enabled: bool,
    pub always_load: bool,
    pub auto_approve: Vec<String>,
    pub timeout: super::units::ConfigDuration,
}

impl TryFrom<McpServerToml> for McpServerEntry {
    type Error = String;
    fn try_from(toml: McpServerToml) -> Result<Self, Self::Error> {
        let transport = match (toml.stdio, toml.http) {
            (Some(stdio), None) => McpServerTransport::Stdio(stdio),
            (None, Some(http)) => McpServerTransport::Http(http),
            _ => return Err("declare exactly one of `stdio` or `http`".to_string()),
        };
        Ok(McpServerEntry {
            transport,
            roots: toml.roots,
            enabled: toml.enabled,
            always_load: toml.always_load,
            auto_approve: toml.auto_approve,
            timeout: toml.timeout,
        })
    }
}

impl From<McpServerEntry> for McpServerToml {
    fn from(entry: McpServerEntry) -> Self {
        let (stdio, http) = match entry.transport {
            McpServerTransport::Stdio(stdio) => (Some(stdio), None),
            McpServerTransport::Http(http) => (None, Some(http)),
        };
        McpServerToml {
            stdio,
            http,
            roots: entry.roots,
            enabled: entry.enabled,
            always_load: entry.always_load,
            auto_approve: entry.auto_approve,
            timeout: entry.timeout,
        }
    }
}

/// What serde gives an entry that sets only `stdio = { command = … }`:
/// enabled, 120 s timeout, everything else empty.
impl Default for McpServerEntry {
    fn default() -> Self {
        Self {
            transport: McpServerTransport::Stdio(StdioServer {
                command: String::new(),
                args: Vec::new(),
                env: BTreeMap::new(),
                env_passthrough: Vec::new(),
                cwd: None,
            }),
            roots: Vec::new(),
            enabled: mcp_default_true(),
            always_load: false,
            auto_approve: Vec::new(),
            timeout: mcp_default_timeout(),
        }
    }
}

fn mcp_default_true() -> bool {
    true
}

fn mcp_default_timeout() -> super::units::ConfigDuration {
    super::units::ConfigDuration::from_secs(120)
}

impl McpServerEntry {
    /// The stdio variant's own fields, `None` on an http entry.
    pub fn stdio(&self) -> Option<&StdioServer> {
        match &self.transport {
            McpServerTransport::Stdio(stdio) => Some(stdio),
            McpServerTransport::Http(_) => None,
        }
    }

    /// The http variant's own fields, `None` on a stdio entry.
    pub fn http(&self) -> Option<&HttpServer> {
        match &self.transport {
            McpServerTransport::Http(http) => Some(http),
            McpServerTransport::Stdio(_) => None,
        }
    }

    /// Every problem with this entry, each starting
    /// `[mcp.servers.<name>]`. Phase 04 skips an entry whose list is
    /// non-empty; the daemon only logs what comes back.
    pub fn problems(&self, name: &str) -> Vec<String> {
        let mut problems = Vec::new();
        if !mcp_name_ok(name) {
            problems.push(format!(
                "[mcp.servers.{name}] invalid name — use 1-32 ASCII letters, digits, \
                 `-` and `_`, with no `__`; the name becomes part of the tool name \
                 mcp__<name>__<tool>."
            ));
        }
        match &self.transport {
            McpServerTransport::Stdio(stdio) => {
                if stdio.command.trim().is_empty() {
                    problems.push(format!(
                        "[mcp.servers.{name}] stdio transport needs a command — set \
                         command = \"…\" (with any args = [...])."
                    ));
                }
                if let Some(cwd) = &stdio.cwd
                    && !cwd.is_absolute()
                {
                    problems.push(format!(
                        "[mcp.servers.{name}] cwd must be an absolute path, got {:?}.",
                        cwd
                    ));
                }
                for var in &stdio.env_passthrough {
                    if var.trim().is_empty() {
                        problems.push(format!(
                            "[mcp.servers.{name}] every env_passthrough name must be non-empty."
                        ));
                    }
                }
            }
            McpServerTransport::Http(http) => {
                if !(http.url.starts_with("http://") || http.url.starts_with("https://")) {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport url must start with http:// \
                         or https://, got {:?}.",
                        http.url
                    ));
                }
            }
        }
        let timeout = self.timeout.get();
        if timeout < Duration::from_secs(1) || timeout > Duration::from_secs(3600) {
            problems.push(format!(
                "[mcp.servers.{name}] timeout must be in 1s..=1h, got {}.",
                self.timeout
            ));
        }
        for root in &self.roots {
            if !root.is_absolute() {
                problems.push(format!(
                    "[mcp.servers.{name}] every roots entry must be an absolute path, \
                     got {:?}.",
                    root
                ));
            }
        }
        problems
    }
}

/// The name rules the tool name `mcp__<name>__<tool>` (phase 05) relies on:
/// 1-32 characters, ASCII letters, digits, `-` and `_`, and no `__`.
fn mcp_name_ok(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        && !name.contains("__")
}

impl Config {
    /// Walk `[mcp.servers.*]` and return one human-readable problem per bad
    /// entry, every entry checked (enabled or not). Never panics and never
    /// stops the daemon: the caller only logs what comes back, and phase 04
    /// skips an entry whose list is non-empty.
    pub fn validate_mcp(&self) -> Vec<String> {
        let mut problems = Vec::new();
        for (name, entry) in &self.mcp.servers {
            problems.extend(entry.problems(name));
        }
        problems
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_entry_matches_what_serde_gives_a_bare_stdio_entry() {
        let parsed: McpServerEntry =
            toml::from_str("[mcp.servers.x]\nstdio = { command = \"x\" }\n")
                .map(|cfg: Config| cfg.mcp.servers["x"].clone())
                .expect("a bare entry parses");
        let default = McpServerEntry {
            transport: parsed.transport.clone(),
            ..McpServerEntry::default()
        };
        assert_eq!(default, parsed);
        assert!(parsed.enabled);
        assert_eq!(parsed.timeout.get(), Duration::from_secs(120));
    }
    use crate::config::Config;

    #[test]
    fn mcp_config_parses_stdio_and_http_servers() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.rexymcp]\n\
             stdio = { command = \"rexymcp\", args = [\"serve\"], env = { RUST_LOG = \"warn\" } }\n\
             \n\
             [mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", headers = { Authorization = \"Basic dXNlcjpwYXNz\" } }\n",
        )
        .expect("both servers parse");
        assert_eq!(cfg.mcp.servers.len(), 2);

        let stdio = &cfg.mcp.servers["rexymcp"];
        assert_eq!(stdio.transport.kind(), McpTransport::Stdio);
        let McpServerTransport::Stdio(stdio_fields) = &stdio.transport else {
            panic!("rexymcp is stdio");
        };
        assert_eq!(stdio_fields.command, "rexymcp");
        assert_eq!(stdio_fields.args, vec!["serve"]);
        assert_eq!(
            stdio_fields.env.get("RUST_LOG").map(String::as_str),
            Some("warn")
        );
        assert!(stdio.enabled, "enabled defaults to true");
        assert!(!stdio.always_load, "always_load defaults to false");
        assert_eq!(
            stdio.timeout.get(),
            Duration::from_secs(120),
            "timeout defaults to 120 s"
        );
        assert!(
            stdio_fields.env_passthrough.is_empty(),
            "env_passthrough defaults to []"
        );
        assert!(stdio.roots.is_empty(), "roots defaults to []");
        assert!(stdio_fields.cwd.is_none(), "cwd defaults to none");
        assert!(stdio.auto_approve.is_empty(), "auto_approve defaults to []");

        let http = &cfg.mcp.servers["remote"];
        assert_eq!(http.transport.kind(), McpTransport::Http);
        let McpServerTransport::Http(http_fields) = &http.transport else {
            panic!("remote is http");
        };
        assert_eq!(
            http_fields.headers.get("Authorization").map(Secret::expose),
            Some("Basic dXNlcjpwYXNz".to_string()),
            "a set headers entry is parsed"
        );
        assert_eq!(http_fields.url, "https://mcp.example.com/mcp");
        assert!(
            http_fields.bearer_token.is_none(),
            "bearer_token defaults to none"
        );
    }

    #[test]
    fn mcp_server_entry_refuses_an_unknown_key() {
        let err = toml::from_str::<Config>(
            "[mcp.servers.bad]\nstdio = { command = \"x\" }\nauto_aprove = []\n",
        )
        .expect_err("a typo'd key must fail the load");
        let text = format!("{err:#}");
        assert!(
            text.contains("auto_aprove"),
            "the load error names the unknown key, got: {text}"
        );
    }

    #[test]
    fn mcp_shape_stdio_and_http_parse() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.rexymcp]\n\
             stdio = { command = \"rexymcp\", args = [\"serve\"], \
             env = { CLAUDE_PROJECT_DIR = \"/home/user/work\" }, \
             env_passthrough = [\"MCP_TOKEN\"], cwd = \"/home/user/work\" }\n\
             roots = [\"/home/user/work\"]\n\
             timeout = \"30m\"\n\
             \n\
             [mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", \
             headers = { X_Api_Version = \"2\" }, \
             bearer_token = { env = \"MCP_REMOTE_TOKEN\" } }\n",
        )
        .expect("both entries parse");
        let stdio = &cfg.mcp.servers["rexymcp"];
        let McpServerTransport::Stdio(stdio_fields) = &stdio.transport else {
            panic!("rexymcp is stdio");
        };
        assert_eq!(stdio_fields.command, "rexymcp");
        assert_eq!(stdio_fields.args, vec!["serve"]);
        assert_eq!(
            stdio_fields
                .env
                .get("CLAUDE_PROJECT_DIR")
                .map(String::as_str),
            Some("/home/user/work")
        );
        assert_eq!(stdio_fields.env_passthrough, vec!["MCP_TOKEN"]);
        assert_eq!(
            stdio_fields.cwd.as_deref(),
            Some(std::path::Path::new("/home/user/work"))
        );
        assert_eq!(stdio.roots, vec![std::path::Path::new("/home/user/work")]);
        assert_eq!(stdio.timeout.get(), Duration::from_secs(30 * 60));

        let http = &cfg.mcp.servers["remote"];
        let McpServerTransport::Http(http_fields) = &http.transport else {
            panic!("remote is http");
        };
        assert_eq!(http_fields.url, "https://mcp.example.com/mcp");
        assert_eq!(
            http_fields.headers.get("X_Api_Version").map(Secret::expose),
            Some("2".to_string())
        );
        assert_eq!(
            http_fields.bearer_token.as_ref().map(Secret::env_name),
            Some(Some("MCP_REMOTE_TOKEN"))
        );
    }

    #[test]
    fn mcp_shape_needs_exactly_one_transport() {
        for (toml, why) in [
            (
                "[mcp.servers.x]\nroots = [\"/w\"]\n",
                "neither stdio nor http",
            ),
            (
                "[mcp.servers.x]\nstdio = { command = \"a\" }\nhttp = { url = \"https://b\" }\n",
                "both stdio and http",
            ),
            (
                "[mcp.servers.x]\nstdio = { args = [] }\n",
                "a stdio table without command",
            ),
            (
                "[mcp.servers.x]\nhttp = { headers = {} }\n",
                "an http table without url",
            ),
        ] {
            let check = crate::config::check_config_text(std::path::Path::new("config.toml"), toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == super::super::Severity::Error)
                .collect();
            assert_eq!(errors.len(), 1, "{why}: {:?}", check.diagnostics);
            assert!(
                errors[0].path.to_string().starts_with("mcp.servers.x"),
                "{why}: the Error sits under mcp.servers.x: {:?}",
                check.diagnostics
            );
        }
    }

    #[test]
    fn mcp_shape_foreign_key_in_a_transport_is_an_error() {
        for toml in [
            "[mcp.servers.x]\nstdio = { command = \"a\", url = \"https://b\" }\n",
            "[mcp.servers.x]\nhttp = { url = \"https://b\", command = \"a\" }\n",
        ] {
            let check = crate::config::check_config_text(std::path::Path::new("config.toml"), toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == super::super::Severity::Error)
                .collect();
            assert_eq!(errors.len(), 1, "one Error: {:?}", check.diagnostics);
            assert!(
                errors[0].path.to_string().starts_with("mcp.servers.x"),
                "the Error sits under mcp.servers.x: {:?}",
                check.diagnostics
            );
        }
    }

    #[test]
    fn mcp_shape_old_keys_are_refused() {
        for (key, form) in [
            ("transport", "stdio = {"),
            ("command", "stdio = {"),
            ("args", "stdio = {"),
            ("env", "stdio = {"),
            ("env_passthrough", "stdio = {"),
            ("cwd", "stdio = {"),
            ("url", "http = {"),
            ("headers", "http = {"),
            ("bearer_token_env", "http = { bearer_token = { env"),
        ] {
            let toml = format!("[mcp.servers.x]\n{key} = \"v\"\nstdio = {{ command = \"a\" }}\n");
            let check =
                crate::config::check_config_text(std::path::Path::new("config.toml"), &toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == super::super::Severity::Error)
                .collect();
            assert_eq!(
                errors.len(),
                1,
                "`{key}` gives exactly one Error: {:?}",
                check.diagnostics
            );
            assert_eq!(
                errors[0].path.to_string(),
                format!("mcp.servers.x.{key}"),
                "the Error sits at the removed key"
            );
            assert!(
                errors[0].message.contains("2.18.0") && errors[0].message.contains(form),
                "the message names 2.18.0 and the new form `{form}`: {}",
                errors[0].message
            );
        }
        let toml = "[mcp.servers.x]\ntransport = \"stdio\"\nstdio = { command = \"a\" }\n";
        let err = crate::config::check_config_text(std::path::Path::new("config.toml"), toml)
            .into_config(std::path::Path::new("config.toml"))
            .expect_err("a removed key refuses the config");
        assert!(
            err.downcast_ref::<crate::config::RemovedKeysError>()
                .is_some(),
            "`transport` refuses with a RemovedKeysError: {err:#}"
        );
    }

    #[test]
    fn mcp_shape_serializes_as_it_parses() {
        for entry in [
            McpServerEntry {
                transport: McpServerTransport::Stdio(StdioServer {
                    command: "rexymcp".to_string(),
                    args: vec!["serve".to_string()],
                    env: BTreeMap::from([(
                        "CLAUDE_PROJECT_DIR".to_string(),
                        "/home/user/work".to_string(),
                    )]),
                    env_passthrough: vec!["MCP_TOKEN".to_string()],
                    cwd: Some("/home/user/work".into()),
                }),
                roots: vec!["/home/user/work".into()],
                enabled: true,
                always_load: false,
                auto_approve: vec!["search".to_string()],
                timeout: mcp_default_timeout(),
            },
            McpServerEntry {
                transport: McpServerTransport::Http(HttpServer {
                    url: "https://mcp.example.com/mcp".to_string(),
                    headers: BTreeMap::from([(
                        "X_Api_Version".to_string(),
                        Secret::env("MCP_API_VERSION"),
                    )]),
                    bearer_token: Some(Secret::env("MCP_REMOTE_TOKEN")),
                }),
                roots: Vec::new(),
                enabled: true,
                always_load: false,
                auto_approve: Vec::new(),
                timeout: mcp_default_timeout(),
            },
        ] {
            let text = toml::to_string(&entry).expect("serializes");
            assert!(!text.contains("transport ="), "no `transport` key: {text}");
            match &entry.transport {
                McpServerTransport::Stdio(_) => {
                    assert!(text.contains("stdio"), "{text}");
                    assert!(!text.contains("http"), "{text}");
                }
                McpServerTransport::Http(_) => {
                    assert!(text.contains("http"), "{text}");
                    assert!(!text.contains("stdio"), "{text}");
                }
            }
            let back: McpServerEntry = toml::from_str(&text).expect("parses back");
            assert_eq!(back, entry, "round-trips: {text}");
        }
    }

    #[test]
    fn validate_mcp_reports_bad_entries() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.badurl]\nhttp = { url = \"ftp://x\" }\n\
             [mcp.servers.a__b]\nstdio = { command = \"x\" }\n\
             [mcp.servers.\"a.b\"]\nstdio = { command = \"x\" }\n\
             [mcp.servers.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa]\nstdio = { command = \"x\" }\n\
             [mcp.servers.tzero]\nstdio = { command = \"x\" }\ntimeout = \"0s\"\n\
             [mcp.servers.tbig]\nstdio = { command = \"x\" }\ntimeout = \"1h1s\"\n\
             [mcp.servers.relcwd]\nstdio = { command = \"x\", cwd = \"rel/dir\" }\n\
             [mcp.servers.relroot]\nstdio = { command = \"x\" }\nroots = [\"rel/root\"]\n",
        )
        .expect("every entry parses; validation is separate");

        let problems = cfg.validate_mcp();
        let named = |key: &str| {
            assert!(
                problems
                    .iter()
                    .any(|p| p.contains(&format!("[mcp.servers.{key}]"))),
                "a problem must name [mcp.servers.{key}], got: {problems:?}"
            );
        };
        for key in [
            "badurl",
            "a__b",
            "a.b",
            "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "tzero",
            "tbig",
            "relcwd",
            "relroot",
        ] {
            named(key);
        }
        assert_eq!(
            problems.len(),
            8,
            "one problem per fault, each naming its entry: {problems:#?}"
        );
        for p in &problems {
            assert!(
                !p.contains("needs a url"),
                "url is required at load now; the scheme check covers it: {p}"
            );
        }
    }

    /// The empty names: each entry carries exactly one fault, so each rule
    /// has a test that goes red without it. The cross-transport keys are now
    /// load errors (`mcp_shape_foreign_key_in_a_transport_is_an_error`).
    #[test]
    fn validate_mcp_reports_transport_exclusive_and_empty_fields() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.emptypass]\nstdio = { command = \"x\", env_passthrough = [\"\"] }\n",
        )
        .expect("every entry parses; validation is separate");

        let problems = cfg.validate_mcp();
        {
            let key = "emptypass";
            let tag = format!("[mcp.servers.{key}]");
            let hits = problems.iter().filter(|p| p.contains(&tag)).count();
            assert_eq!(
                hits, 1,
                "exactly one problem must name {tag}, got: {problems:#?}"
            );
        }
        assert_eq!(problems.len(), 1, "one problem per fault: {problems:#?}");
    }

    #[test]
    fn validate_mcp_reports_a_blank_stdio_command() {
        let cfg: Config = toml::from_str("[mcp.servers.blank]\nstdio = { command = \"  \" }\n")
            .expect("a blank command parses; validation is separate");
        let problems = cfg.validate_mcp();
        assert_eq!(problems.len(), 1, "one problem: {problems:#?}");
        assert!(
            problems[0].contains("[mcp.servers.blank]") && problems[0].contains("needs a command"),
            "the problem names the entry and the rule: {problems:#?}"
        );
    }

    #[test]
    fn validate_mcp_is_silent_on_clean_entries() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.rexymcp]\n\
             stdio = { command = \"rexymcp\", args = [\"serve\"] }\n\
             roots = [\"/home/user/work\"]\n\
             auto_approve = [\"search\"]\n\
             timeout = \"1m\"\n\
             \n\
             [mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", \
             headers = { X_Api_Version = \"2\" }, \
             bearer_token = { env = \"MCP_REMOTE_TOKEN\" } }\n",
        )
        .expect("the two template examples parse");
        assert!(
            cfg.validate_mcp().is_empty(),
            "clean entries give no problems: {:?}",
            cfg.validate_mcp()
        );
    }

    #[test]
    fn mcp_secret_http_forms_parse() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", \
             headers = { X_Literal = \"lit\", X_Env = { env = \"HDR_VAR\" } }, \
             bearer_token = { env = \"B\" } }\n",
        )
        .expect("the entry parses");
        let McpServerTransport::Http(http) = &cfg.mcp.servers["remote"].transport else {
            panic!("remote is http");
        };
        assert_eq!(
            http.headers.get("X_Literal"),
            Some(&Secret::literal("lit")),
            "a literal header parses to the literal form"
        );
        assert_eq!(
            http.headers.get("X_Env"),
            Some(&Secret::env("HDR_VAR")),
            "an {{ env = … }} header parses to the env form"
        );
        assert_eq!(
            http.bearer_token,
            Some(Secret::env("B")),
            "bearer_token parses to the env form"
        );

        let empty: Config = toml::from_str(
            "[mcp.servers.remote]\nhttp = { url = \"https://x\", bearer_token = \"\" }\n",
        )
        .expect("an empty bearer_token parses");
        let McpServerTransport::Http(http) = &empty.mcp.servers["remote"].transport else {
            panic!("remote is http");
        };
        assert!(
            http.bearer_token.is_none(),
            "bearer_token = \"\" means absent"
        );

        // A literal serializes as a per-process digest that does not
        // re-parse equal, so the round-trip holds for the env forms.
        let env_only: Config = toml::from_str(
            "[mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", \
             headers = { X_Env = { env = \"HDR_VAR\" } }, \
             bearer_token = { env = \"B\" } }\n",
        )
        .expect("the entry parses");
        let text = toml::to_string(&env_only.mcp.servers["remote"]).expect("serializes");
        let back: McpServerEntry = toml::from_str(&text).expect("the output parses back");
        assert_eq!(
            back, env_only.mcp.servers["remote"],
            "the entry round-trips through toml: {text}"
        );
    }

    #[test]
    fn mcp_secret_values_never_print() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.remote]\n\
             http = { url = \"https://mcp.example.com/mcp\", \
             headers = { X_Api = \"hdr-value-xyz\" }, \
             bearer_token = \"tok-value-xyz\" }\n",
        )
        .expect("the entry parses");
        let entry = &cfg.mcp.servers["remote"];
        let debug_text = format!("{entry:?}");
        assert!(
            !debug_text.contains("hdr-value-xyz") && !debug_text.contains("tok-value-xyz"),
            "Debug never prints a secret value: {debug_text}"
        );
        let toml_text = toml::to_string(entry).expect("serializes");
        assert!(
            !toml_text.contains("hdr-value-xyz") && !toml_text.contains("tok-value-xyz"),
            "Serialize never prints a secret value: {toml_text}"
        );
    }
}
