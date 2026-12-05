//! MCP server configuration: `[mcp.servers.<name>]`, one table per server.
//! Parsed and validated here; connecting (phase 03) and supervising
//! (phase 04) live elsewhere.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::time::Duration;

use super::Config;

/// The `[mcp]` section: MCP servers keyed by name.
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct McpConfig {
    /// One `[mcp.servers.<name>]` table per server.
    #[serde(default)]
    pub servers: BTreeMap<String, McpServerEntry>,
}

/// How the client reaches an MCP server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[serde(rename_all = "lowercase")]
pub enum McpTransport {
    #[default]
    Stdio,
    Http,
}

/// One `[mcp.servers.<name>]` entry. `deny_unknown_fields` refuses a typo'd
/// key at load, naming it — the same choice as `RouteConfig` in types.rs.
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct McpServerEntry {
    pub transport: McpTransport,
    #[serde(default)]
    pub command: Option<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: BTreeMap<String, String>,
    #[serde(default)]
    pub env_passthrough: Vec<String>,
    #[serde(default)]
    pub cwd: Option<std::path::PathBuf>,
    #[serde(default)]
    pub roots: Vec<std::path::PathBuf>,
    #[serde(default)]
    pub url: Option<String>,
    #[serde(default)]
    pub headers: BTreeMap<String, String>,
    #[serde(default)]
    pub bearer_token_env: Option<String>,
    #[serde(default = "mcp_default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub always_load: bool,
    #[serde(default)]
    pub auto_approve: Vec<String>,
    #[serde(default = "mcp_default_timeout")]
    pub timeout: super::units::ConfigDuration,
}

/// What serde gives an entry that sets only `transport` (stdio): enabled,
/// 120 s timeout, everything else empty.
impl Default for McpServerEntry {
    fn default() -> Self {
        Self {
            transport: McpTransport::default(),
            command: None,
            args: Vec::new(),
            env: BTreeMap::new(),
            env_passthrough: Vec::new(),
            cwd: None,
            roots: Vec::new(),
            url: None,
            headers: BTreeMap::new(),
            bearer_token_env: None,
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
        match self.transport {
            McpTransport::Stdio => {
                if self.command.as_ref().is_none_or(|c| c.trim().is_empty()) {
                    problems.push(format!(
                        "[mcp.servers.{name}] stdio transport needs a command — set \
                         command = \"…\" (with any args = [...])."
                    ));
                }
                if self.url.is_some() {
                    problems.push(format!(
                        "[mcp.servers.{name}] stdio transport must not set url — url is \
                         for the http transport."
                    ));
                }
                if !self.headers.is_empty() {
                    problems.push(format!(
                        "[mcp.servers.{name}] stdio transport must not set headers — \
                         headers are for the http transport."
                    ));
                }
                if self.bearer_token_env.is_some() {
                    problems.push(format!(
                        "[mcp.servers.{name}] stdio transport must not set \
                         bearer_token_env — it is for the http transport."
                    ));
                }
            }
            McpTransport::Http => {
                match &self.url {
                    Some(url) if url.starts_with("http://") || url.starts_with("https://") => {}
                    Some(url) => problems.push(format!(
                        "[mcp.servers.{name}] http transport url must start with http:// \
                         or https://, got {url:?}."
                    )),
                    None => problems.push(format!(
                        "[mcp.servers.{name}] http transport needs a url — set \
                         url = \"http(s)://…\"."
                    )),
                }
                if self.command.is_some() {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport must not set command — \
                         command is for the stdio transport."
                    ));
                }
                if !self.args.is_empty() {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport must not set args — args \
                         are for the stdio transport."
                    ));
                }
                if !self.env.is_empty() {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport must not set env — env is \
                         for the stdio transport."
                    ));
                }
                if !self.env_passthrough.is_empty() {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport must not set \
                         env_passthrough — it is for the stdio transport."
                    ));
                }
                if self.cwd.is_some() {
                    problems.push(format!(
                        "[mcp.servers.{name}] http transport must not set cwd — cwd is \
                         for the stdio transport."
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
        if let Some(cwd) = &self.cwd
            && !cwd.is_absolute()
        {
            problems.push(format!(
                "[mcp.servers.{name}] cwd must be an absolute path, got {:?}.",
                cwd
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
        if let Some(var) = &self.bearer_token_env
            && var.trim().is_empty()
        {
            problems.push(format!(
                "[mcp.servers.{name}] bearer_token_env is empty — name the \
                     environment variable holding the bearer token, or unset it."
            ));
        }
        for var in &self.env_passthrough {
            if var.trim().is_empty() {
                problems.push(format!(
                    "[mcp.servers.{name}] every env_passthrough name must be non-empty."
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
    fn default_entry_matches_what_serde_gives_a_bare_entry() {
        let parsed: McpServerEntry =
            toml::from_str("transport = \"stdio\"").expect("a bare entry parses");
        assert_eq!(McpServerEntry::default(), parsed);
        assert!(parsed.enabled);
        assert_eq!(parsed.timeout.get(), Duration::from_secs(120));
    }
    use crate::config::Config;

    #[test]
    fn mcp_config_parses_stdio_and_http_servers() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.rexymcp]\n\
             transport = \"stdio\"\n\
             command = \"rexymcp\"\n\
             args = [\"serve\"]\n\
             env = { RUST_LOG = \"warn\" }\n\
             \n\
             [mcp.servers.remote]\n\
             transport = \"http\"\n\
             url = \"https://mcp.example.com/mcp\"\n\
             headers = { Authorization = \"Basic dXNlcjpwYXNz\" }\n",
        )
        .expect("both servers parse");
        assert_eq!(cfg.mcp.servers.len(), 2);

        let stdio = &cfg.mcp.servers["rexymcp"];
        assert_eq!(stdio.transport, McpTransport::Stdio);
        assert_eq!(stdio.command.as_deref(), Some("rexymcp"));
        assert_eq!(stdio.args, vec!["serve"]);
        assert_eq!(stdio.env.get("RUST_LOG").map(String::as_str), Some("warn"));
        assert!(stdio.enabled, "enabled defaults to true");
        assert!(!stdio.always_load, "always_load defaults to false");
        assert_eq!(
            stdio.timeout.get(),
            Duration::from_secs(120),
            "timeout defaults to 120 s"
        );
        assert!(
            stdio.env_passthrough.is_empty(),
            "env_passthrough defaults to []"
        );
        assert!(stdio.roots.is_empty(), "roots defaults to []");
        assert!(stdio.cwd.is_none(), "cwd defaults to none");
        assert!(
            stdio.bearer_token_env.is_none(),
            "bearer_token_env defaults to none"
        );
        assert!(stdio.auto_approve.is_empty(), "auto_approve defaults to []");

        let http = &cfg.mcp.servers["remote"];
        assert_eq!(http.transport, McpTransport::Http);
        assert_eq!(
            http.headers.get("Authorization").map(String::as_str),
            Some("Basic dXNlcjpwYXNz"),
            "a set headers entry is parsed"
        );
        assert_eq!(http.url.as_deref(), Some("https://mcp.example.com/mcp"));
    }

    #[test]
    fn mcp_server_entry_refuses_an_unknown_key() {
        let err = toml::from_str::<Config>(
            "[mcp.servers.bad]\ntransport = \"stdio\"\ncommand = \"x\"\nauto_aprove = []\n",
        )
        .expect_err("a typo'd key must fail the load");
        let text = format!("{err:#}");
        assert!(
            text.contains("auto_aprove"),
            "the load error names the unknown key, got: {text}"
        );
    }

    #[test]
    fn validate_mcp_reports_bad_entries() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.nocmd]\ntransport = \"stdio\"\n\
             [mcp.servers.nourl]\ntransport = \"http\"\n\
             [mcp.servers.badurl]\ntransport = \"http\"\nurl = \"ftp://x\"\n\
             [mcp.servers.stdiourl]\ntransport = \"stdio\"\ncommand = \"x\"\nurl = \"http://x\"\n\
             [mcp.servers.httpcmd]\ntransport = \"http\"\nurl = \"http://x\"\ncommand = \"x\"\n\
             [mcp.servers.a__b]\ntransport = \"stdio\"\ncommand = \"x\"\n\
             [mcp.servers.\"a.b\"]\ntransport = \"stdio\"\ncommand = \"x\"\n\
             [mcp.servers.aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa]\ntransport = \"stdio\"\ncommand = \"x\"\n\
             [mcp.servers.tzero]\ntransport = \"stdio\"\ncommand = \"x\"\ntimeout = \"0s\"\n\
             [mcp.servers.tbig]\ntransport = \"stdio\"\ncommand = \"x\"\ntimeout = \"1h1s\"\n\
             [mcp.servers.relcwd]\ntransport = \"stdio\"\ncommand = \"x\"\ncwd = \"rel/dir\"\n\
             [mcp.servers.relroot]\ntransport = \"stdio\"\ncommand = \"x\"\nroots = [\"rel/root\"]\n",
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
            "nocmd",
            "nourl",
            "badurl",
            "stdiourl",
            "httpcmd",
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
            12,
            "one problem per fault, each naming its entry: {problems:#?}"
        );
    }

    /// The transport-exclusive keys and the empty names: each entry carries
    /// exactly one fault, so each rule has a test that goes red without it.
    #[test]
    fn validate_mcp_reports_transport_exclusive_and_empty_fields() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.stdiohdr]\ntransport = \"stdio\"\ncommand = \"x\"\nheaders = { X-A = \"y\" }\n\
             [mcp.servers.stdiobearer]\ntransport = \"stdio\"\ncommand = \"x\"\nbearer_token_env = \"T\"\n\
             [mcp.servers.httpargs]\ntransport = \"http\"\nurl = \"http://x\"\nargs = [\"a\"]\n\
             [mcp.servers.httpenv]\ntransport = \"http\"\nurl = \"http://x\"\nenv = { A = \"b\" }\n\
             [mcp.servers.httppass]\ntransport = \"http\"\nurl = \"http://x\"\nenv_passthrough = [\"A\"]\n\
             [mcp.servers.httpcwd]\ntransport = \"http\"\nurl = \"http://x\"\ncwd = \"/abs\"\n\
             [mcp.servers.emptybearer]\ntransport = \"http\"\nurl = \"http://x\"\nbearer_token_env = \" \"\n\
             [mcp.servers.emptypass]\ntransport = \"stdio\"\ncommand = \"x\"\nenv_passthrough = [\"\"]\n",
        )
        .expect("every entry parses; validation is separate");

        let problems = cfg.validate_mcp();
        for key in [
            "stdiohdr",
            "stdiobearer",
            "httpargs",
            "httpenv",
            "httppass",
            "httpcwd",
            "emptybearer",
            "emptypass",
        ] {
            let tag = format!("[mcp.servers.{key}]");
            let hits = problems.iter().filter(|p| p.contains(&tag)).count();
            assert_eq!(
                hits, 1,
                "exactly one problem must name {tag}, got: {problems:#?}"
            );
        }
        assert_eq!(problems.len(), 8, "one problem per fault: {problems:#?}");
    }

    #[test]
    fn validate_mcp_is_silent_on_clean_entries() {
        let cfg: Config = toml::from_str(
            "[mcp.servers.rexymcp]\n\
             transport = \"stdio\"\n\
             command = \"rexymcp\"\n\
             args = [\"serve\"]\n\
             roots = [\"/home/user/work\"]\n\
             auto_approve = [\"search\"]\n\
             timeout = \"1m\"\n\
             \n\
             [mcp.servers.remote]\n\
             transport = \"http\"\n\
             url = \"https://mcp.example.com/mcp\"\n\
             headers = { X_Api_Version = \"2\" }\n\
             bearer_token_env = \"MCP_REMOTE_TOKEN\"\n",
        )
        .expect("the two template examples parse");
        assert!(
            cfg.validate_mcp().is_empty(),
            "clean entries give no problems: {:?}",
            cfg.validate_mcp()
        );
    }
}
