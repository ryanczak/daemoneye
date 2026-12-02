//! The MCP tool catalog (M44 phase 05b): every connected server's tools as
//! `DynamicTool`s named `mcp__<server>__<tool>`, grouped `mcp:<server>`.
//! Pure: built from a snapshot of the supervisor's connected servers.

use crate::ai::DynamicTool;
use crate::config::McpServerEntry;
use crate::mcp::McpToolInfo;
use std::collections::HashMap;

/// The longest tool name Anthropic, OpenAI and Gemini all accept.
const MAX_NAME_CHARS: usize = 64;
/// The longest description sent to the model, in characters.
const MAX_DESCRIPTION_CHARS: usize = 2000;

/// Replace every character outside the providers' common tool-name grammar
/// (`[A-Za-z0-9_-]`) with `_`.
fn mangle(tool: &str) -> String {
    tool.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn valid(name: &str) -> bool {
    name.len() <= MAX_NAME_CHARS
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn cut_description(server: &str, description: &str) -> String {
    let full = format!("[mcp:{server}] {description}");
    let mut out: String = full.chars().take(MAX_DESCRIPTION_CHARS).collect();
    out.shrink_to_fit();
    out
}

/// Every connected MCP server's tools, ready to hand to the model.
#[derive(Debug, Clone, Default)]
pub struct McpCatalog {
    pub tools: Vec<DynamicTool>,
    pub refused: Vec<String>,
    /// Mangled name → (server, original tool name).
    resolved: HashMap<String, (String, String)>,
}

impl McpCatalog {
    /// Build the catalog from the connected servers, each with its config
    /// entry and listed tools, in name order; each server's tools in listed
    /// order. A tool whose mangled name is over 64 characters, or collides
    /// with another tool on the same server, is refused: left out and named
    /// in `refused`.
    pub fn build(servers: &[(&str, &McpServerEntry, &[McpToolInfo])]) -> McpCatalog {
        let mut tools: Vec<DynamicTool> = Vec::new();
        let mut refused: Vec<String> = Vec::new();
        let mut resolved: HashMap<String, (String, String)> = HashMap::new();
        for (server, entry, server_tools) in servers {
            let group = format!("mcp:{server}");
            let mut seen: HashMap<String, String> = HashMap::new();
            for tool in *server_tools {
                let mangled = format!("mcp__{server}__{}", mangle(&tool.name));
                if !valid(&mangled) {
                    log::warn!(
                        "mcp server {server}: tool '{}' refused — its name \
                         '{mangled}' is over {} characters",
                        tool.name,
                        MAX_NAME_CHARS
                    );
                    refused.push(mangled);
                    continue;
                }
                if let Some(first) = seen.get(&mangled) {
                    log::warn!(
                        "mcp server {server}: tool '{}' refused — it collides \
                         with '{first}' (both mangle to {mangled})",
                        tool.name
                    );
                    tools.retain(|t| t.name != mangled);
                    refused.push(mangled.clone());
                    refused.push(mangled.clone());
                    let _ = resolved.remove(&mangled);
                    continue;
                }
                seen.insert(mangled.clone(), tool.name.clone());
                resolved.insert(mangled.clone(), ((*server).to_string(), tool.name.clone()));
                tools.push(DynamicTool {
                    name: mangled,
                    description: cut_description(server, &tool.description),
                    input_schema: tool.input_schema.clone(),
                    group: group.clone(),
                    always: entry.always_load,
                });
            }
        }
        McpCatalog {
            tools,
            refused,
            resolved,
        }
    }

    /// The `(server, tool)` a mangled name came from, through the catalog's
    /// own table — never by splitting the string.
    pub fn resolve(&self, mangled: &str) -> Option<(&str, &str)> {
        let (server, tool) = self.resolved.get(mangled)?;
        Some((server.as_str(), tool.as_str()))
    }

    /// The tools a ghost may see: those its agent's tool policy names in an
    /// explicit allow list, by mangled name. No policy, or a deny-only one,
    /// shows none — a ghost never calls an MCP tool it was not given.
    pub fn allowed_for_ghost(
        &self,
        policy: Option<&crate::ipc::tool_policy::ToolPolicy>,
    ) -> Vec<DynamicTool> {
        let Some(policy) = policy else {
            return Vec::new();
        };
        self.tools
            .iter()
            .filter(|t| policy.explicitly_allows(&t.name))
            .cloned()
            .collect()
    }

    /// The mangled names in one group, in catalog order.
    pub fn group_members(&self, group: &str) -> Vec<&str> {
        self.tools
            .iter()
            .filter(|t| t.group == group)
            .map(|t| t.name.as_str())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_ghost_sees_only_the_tools_its_policy_allows_by_name() {
        use crate::ipc::tool_policy::ToolPolicy;
        let tools = [tool("echo", ""), tool("fail", "")];
        let e = entry(false);
        let catalog = McpCatalog::build(&[("srv", &e, &tools)]);
        assert!(
            catalog.allowed_for_ghost(None).is_empty(),
            "no policy, no tools"
        );
        let deny_only = ToolPolicy {
            allow: None,
            deny: Some(vec!["mcp__srv__fail".to_string()]),
        };
        assert!(
            catalog.allowed_for_ghost(Some(&deny_only)).is_empty(),
            "a deny list allows nothing by name"
        );
        let allow = ToolPolicy {
            allow: Some(vec!["mcp__srv__echo".to_string(), "mcp_call".to_string()]),
            deny: None,
        };
        let names: Vec<String> = catalog
            .allowed_for_ghost(Some(&allow))
            .into_iter()
            .map(|t| t.name)
            .collect();
        assert_eq!(names, vec!["mcp__srv__echo".to_string()]);
    }

    fn entry(always_load: bool) -> McpServerEntry {
        McpServerEntry {
            always_load,
            ..McpServerEntry::default()
        }
    }

    fn tool(name: &str, description: &str) -> McpToolInfo {
        McpToolInfo {
            name: name.to_string(),
            description: description.to_string(),
            input_schema: json!({"type": "object", "properties": {}}),
            read_only_hint: None,
            destructive_hint: None,
        }
    }

    #[test]
    fn a_clean_tool_name_mangles_to_the_prefix_form() {
        let tools = [tool("echo", "Return the text unchanged.")];
        let cat = McpCatalog::build(&[("srv", &entry(false), &tools)]);
        assert_eq!(cat.tools.len(), 1);
        let t = &cat.tools[0];
        assert_eq!(t.name, "mcp__srv__echo");
        assert_eq!(t.group, "mcp:srv");
        assert!(
            t.description.starts_with("[mcp:srv] "),
            "description must name its group, got: {}",
            t.description
        );
        assert_eq!(cat.refused, Vec::<String>::new());
    }

    #[test]
    fn disallowed_characters_become_underscores() {
        let tools = [tool("get.weather/v2", "desc")];
        let cat = McpCatalog::build(&[("srv", &entry(false), &tools)]);
        assert_eq!(cat.tools[0].name, "mcp__srv__get_weather_v2");
        assert_eq!(
            cat.resolve("mcp__srv__get_weather_v2"),
            Some(("srv", "get.weather/v2"))
        );
    }

    #[test]
    fn a_name_over_64_characters_is_refused() {
        let tools = [tool("a".repeat(70).as_str(), "desc")];
        let cat = McpCatalog::build(&[("srv", &entry(false), &tools)]);
        assert!(cat.tools.is_empty(), "{:?}", cat.tools);
        assert_eq!(cat.refused.len(), 1);
        assert!(cat.refused[0].starts_with("mcp__srv__a"));
    }

    #[test]
    fn tools_that_collide_are_both_refused() {
        let tools = [tool("a.b", "desc"), tool("a/b", "desc")];
        let cat = McpCatalog::build(&[("srv", &entry(false), &tools)]);
        assert!(cat.tools.is_empty(), "{:?}", cat.tools);
        assert_eq!(cat.refused.len(), 2, "{:?}", cat.refused);
        assert_eq!(cat.resolve("mcp__srv__a_b"), None);
    }

    #[test]
    fn always_load_marks_every_tool_always() {
        let tools = [tool("first", "d"), tool("second", "d")];
        let cat = McpCatalog::build(&[("srv", &entry(true), &tools)]);
        assert_eq!(cat.tools.len(), 2);
        assert!(cat.tools.iter().all(|t| t.always));
        assert_eq!(
            cat.group_members("mcp:srv"),
            vec!["mcp__srv__first", "mcp__srv__second"]
        );
    }

    #[test]
    fn a_long_multibyte_description_is_cut_on_a_char_boundary() {
        let tools = [tool("echo", "é".repeat(3000).as_str())];
        let cat = McpCatalog::build(&[("srv", &entry(false), &tools)]);
        assert_eq!(cat.tools.len(), 1);
        assert!(cat.tools[0].description.chars().count() <= 2000);
    }

    #[test]
    fn resolve_returns_none_for_an_unknown_name() {
        let cat = McpCatalog::default();
        assert_eq!(cat.resolve("mcp__srv__echo"), None);
    }
}
