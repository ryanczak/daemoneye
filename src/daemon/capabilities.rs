//! The ambient `[CAPABILITIES]` block beside `[HOSTS]` (M52 phase 06b):
//! the live sandbox state, its profiles, and the MCP servers. Pure over
//! the config and the supervisor's snapshot — it runs no `sbx` command and
//! no probe, reads nothing but the config and the snapshot, and never
//! names a secret, an env value or a kit argument.

use crate::config::SandboxProfile;
use crate::mcp::{McpServerState, McpServerStatus};

/// One profile's word: `cloud` when it has a `cloud` table, `local` when
/// it does not.
fn profile_kind(profile: &SandboxProfile) -> &'static str {
    if profile.cloud.is_some() {
        "cloud"
    } else {
        "local"
    }
}

/// The sandbox sentence: profiles and the script profile, then the tools to use. At most 12 profiles are listed by name;
/// more are counted. `in_chat_sandbox` is true when this chat's own
/// commands run in the chat sandbox — the block then also names the way
/// out to the daemon host.
fn sandbox_line(config: &crate::config::Config, in_chat_sandbox: bool) -> String {
    let sandbox = &config.sandbox;
    let mut names: Vec<&String> = sandbox.profile.keys().collect();
    names.sort();
    let mut parts: Vec<String> = names
        .iter()
        .take(12)
        .map(|name| format!("{name} ({})", profile_kind(&sandbox.profile[*name])))
        .collect();
    if names.len() > 12 {
        parts.push(format!("… {} more", names.len() - 12));
    }
    let mut line = if parts.is_empty() {
        "Sandbox: on, no profiles configured".to_string()
    } else {
        format!("Sandbox: on; profiles: {}", parts.join(", "))
    };
    if let Some(script) = &sandbox.script_profile {
        line.push_str(&format!("; scheduled scripts use `{script}`"));
    }
    line.push_str(
        "; use `open_shell` with `sandbox`, `run_sandbox`, `inspect_sandbox`, \
         `list_sandboxes`, `stop_sandbox` and `remove_sandbox` — not `sbx` in a shell",
    );
    if in_chat_sandbox {
        line.push_str(&format!(
            "; this chat's commands run in its sandbox (profile `{}`); give \
             `run_terminal_command` `host: \"localhost\"` only for a command \
             that needs the daemon host itself (asked every time)",
            sandbox.chat_profile
        ));
    }
    line
}

/// The sandbox-off sentence.
fn sandbox_off_line() -> &'static str {
    "Sandbox: off; the sandbox tools refuse while it is off, and \
     `explain_config_key sandbox.enabled` says how to turn it on"
}

/// The MCP sentence: each server by name, sorted, with its state. A
/// connected server names its tool count and its `load_tools` group; a
/// disabled server is left out; every other state is one word.
fn mcp_line(servers: &[McpServerStatus]) -> Option<String> {
    let mut words: Vec<String> = Vec::new();
    for status in servers {
        match &status.state {
            McpServerState::Disabled => {}
            McpServerState::Connected { tools, .. } => {
                words.push(format!(
                    "{} (connected, {} tools, load_tools([\"mcp:{}\"]))",
                    status.name,
                    tools.len(),
                    status.name
                ));
            }
            McpServerState::Connecting => words.push(format!("{} (connecting)", status.name)),
            McpServerState::Invalid { .. } => words.push(format!("{} (invalid)", status.name)),
            McpServerState::Restarting { .. } => {
                words.push(format!("{} (failed/backoff)", status.name))
            }
        }
    }
    if words.is_empty() {
        None
    } else {
        words.sort();
        Some(format!("MCP servers: {}", words.join(", ")))
    }
}

/// The ambient `[CAPABILITIES]` block: the sandbox line always, the MCP
/// line when a server is configured and not disabled. The sandbox line
/// names the chat sandbox when it is on and the turn is not a ghost's
/// (`ghost`): a ghost's commands never use the chat sandbox.
pub fn capabilities_block(
    config: &crate::config::Config,
    mcp_servers: &[McpServerStatus],
    ghost: bool,
) -> String {
    let in_chat_sandbox =
        crate::daemon::executor::chat_sandbox::chat_sandbox_enabled(&config.sandbox) && !ghost;
    let mut lines = vec![if config.sandbox.enabled {
        sandbox_line(config, in_chat_sandbox)
    } else {
        sandbox_off_line().to_string()
    }];
    if let Some(mcp) = mcp_line(mcp_servers) {
        lines.push(mcp);
    }
    let body: Vec<String> = lines.iter().map(|l| format!("- {l}")).collect();
    format!("[CAPABILITIES]\n{}\n", body.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::capabilities_block;
    use crate::config::{SandboxConfig, SandboxProfile};
    use crate::mcp::{McpServerState, McpServerStatus, McpToolInfo};

    fn tool(name: &str) -> McpToolInfo {
        McpToolInfo {
            name: name.to_string(),
            description: String::new(),
            input_schema: serde_json::json!({"type": "object"}),
            read_only_hint: None,
            destructive_hint: None,
        }
    }

    fn config_with(sandbox: SandboxConfig) -> crate::config::Config {
        crate::config::Config {
            sandbox,
            ..Default::default()
        }
    }

    fn status(name: &str, state: McpServerState) -> McpServerStatus {
        McpServerStatus {
            name: name.to_string(),
            transport: crate::config::McpTransport::Stdio,
            state,
        }
    }

    #[test]
    fn capabilities_name_the_sandbox_profiles() {
        let mut sandbox = SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        sandbox
            .profile
            .insert("alpha".into(), SandboxProfile::default());
        sandbox.profile.insert(
            "beta".into(),
            SandboxProfile {
                cloud: Some(Default::default()),
                ..Default::default()
            },
        );
        sandbox.script_profile = Some("beta".into());
        let block = capabilities_block(&config_with(sandbox), &[], false);
        assert!(block.contains("[CAPABILITIES]"), "{block}");
        assert!(
            block.find("alpha").unwrap() < block.find("beta").unwrap(),
            "profiles in sorted order: {block}"
        );
        assert!(block.contains("beta (cloud)"), "{block}");
        assert!(block.contains("alpha (local)"), "{block}");
        assert!(block.contains("scheduled scripts use `beta`"), "{block}");
        assert!(block.contains("run_sandbox"), "{block}");
        assert!(
            block.contains("`list_sandboxes`, `stop_sandbox` and `remove_sandbox`"),
            "{block}"
        );
    }

    #[test]
    fn capabilities_name_the_chat_sandbox_and_the_way_out() {
        let sandbox = SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(sandbox.chat, "the default chat key is on");
        assert_eq!(sandbox.chat_profile, "chat");
        let block = capabilities_block(&config_with(sandbox), &[], false);
        assert!(
            block.contains("this chat's commands run in its sandbox (profile `chat`)"),
            "{block}"
        );
        assert!(
            block.contains("give `run_terminal_command` `host: \"localhost\"` only for a command that needs the daemon host itself (asked every time)"),
            "{block}"
        );
    }

    #[test]
    fn capabilities_leave_the_chat_clause_out_when_the_chat_sandbox_is_off() {
        let chat = SandboxConfig {
            enabled: true,
            chat: false,
            ..Default::default()
        };
        let block = capabilities_block(&config_with(chat), &[], false);
        assert!(!block.contains("this chat's commands"), "{block}");
        assert!(!block.contains("host: \"localhost\""), "{block}");

        let off = SandboxConfig {
            enabled: false,
            ..Default::default()
        };
        let block = capabilities_block(&config_with(off), &[], false);
        assert!(!block.contains("this chat's commands"), "{block}");
        assert!(!block.contains("host: \"localhost\""), "{block}");
    }

    #[test]
    fn a_ghost_turn_has_no_chat_sandbox_clause() {
        let sandbox = SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        assert!(
            sandbox.chat,
            "the chat sandbox is on: only the ghost flag leaves it out"
        );
        let block = capabilities_block(&config_with(sandbox), &[], true);
        assert!(!block.contains("this chat's commands"), "{block}");
        assert!(!block.contains("host: \"localhost\""), "{block}");
    }

    #[test]
    fn capabilities_say_when_the_sandbox_is_off() {
        let mut sandbox = SandboxConfig {
            enabled: false,
            ..Default::default()
        };
        sandbox
            .profile
            .insert("alpha".into(), SandboxProfile::default());
        let block = capabilities_block(&config_with(sandbox), &[], false);
        assert!(block.contains("off"), "{block}");
        assert!(block.contains("sandbox.enabled"), "{block}");
        assert!(!block.contains("alpha"), "{block}");
    }

    #[test]
    fn capabilities_list_the_mcp_servers() {
        let mut sandbox = SandboxConfig {
            enabled: true,
            ..Default::default()
        };
        sandbox
            .profile
            .insert("alpha".into(), SandboxProfile::default());
        let servers = vec![
            status(
                "a",
                McpServerState::Connected {
                    tools: vec![tool("t1"), tool("t2")],
                    pid: None,
                    since: std::time::SystemTime::UNIX_EPOCH,
                },
            ),
            status("b", McpServerState::Connecting),
            status("c", McpServerState::Disabled),
        ];
        let block = capabilities_block(&config_with(sandbox), &servers, false);
        assert!(block.contains("a (connected, 2 tools"), "{block}");
        assert!(block.contains("mcp:a"), "{block}");
        assert!(block.contains("b (connecting)"), "{block}");
        assert!(!block.contains("c ("), "{block}");

        let quiet = capabilities_block(&config_with(SandboxConfig::default()), &[], false);
        assert!(!quiet.contains("MCP"), "{quiet}");
    }
}
