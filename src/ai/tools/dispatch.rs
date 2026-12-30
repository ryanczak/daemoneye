use super::args::*;
use super::dynamic::RESULT_TOOL_NAMES;
use super::schema::{ParamTy, ToolDef};
use crate::ai::tools::defs::TOOLS;
use crate::ai::types::{AiEvent, ArtifactCall, CallKind, PendingCall, ScheduleCall, SkillCall};
use serde_json::Value;

#[cfg(test)]
#[path = "dispatch_schedule_tests.rs"]
mod schedule_tests;

#[cfg(test)]
#[path = "dispatch_fit_tests.rs"]
mod fit_tests;

#[cfg(test)]
#[path = "dispatch_summary_tests.rs"]
mod summary_tests;

// ---------------------------------------------------------------------------
// Tool event dispatcher (shared by all three provider backends)
// ---------------------------------------------------------------------------

/// Dispatch arm helper — deserialises `args` into `T` and constructs the event.
fn dispatch<T: ToolArgs>(id: &str, args: Value, ts: Option<String>) -> Option<AiEvent> {
    T::from_value(args).map(|a| a.to_event(id, ts))
}

fn factory_event(id: &str, name: &str, args: Value, ts: Option<String>) -> Option<AiEvent> {
    let call = crate::ai::types::FactoryCall::parse(name, args)?;
    Some(AiEvent::Tool(PendingCall {
        id: id.to_string(),
        thought_signature: ts,
        kind: CallKind::Factory(call),
    }))
}

/// Given a tool call ID, name, and parsed arguments, produce the corresponding
/// [`AiEvent`].  Returns `None` for unrecognised tool names.
pub fn dispatch_tool_event(
    id: &str,
    name: &str,
    args: &Value,
    ts: Option<String>,
) -> Option<AiEvent> {
    let args = args.clone();
    match name {
        "run_terminal_command" => dispatch::<RunTerminalCommandArgs>(id, args, ts),
        "load_tools" => dispatch::<LoadToolsArgs>(id, args, ts),
        "activate_skill" => dispatch::<ActivateSkillArgs>(id, args, ts),
        "list_skills" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Skill(SkillCall::List {}),
        })),
        name if name.starts_with("factory_") => factory_event(id, name, args, ts),
        "install_skill" => dispatch::<InstallSkillArgs>(id, args, ts),
        "update_skill" => dispatch::<UpdateSkillArgs>(id, args, ts),
        "remove_skill" => dispatch::<RemoveSkillArgs>(id, args, ts),
        "write_skill" => dispatch::<WriteSkillArgs>(id, args, ts),
        "schedule_command" => dispatch::<ScheduleCommandArgs>(id, args, ts),
        "list_schedules" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Schedule(ScheduleCall::ListSchedules {}),
        })),
        "list_scripts" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Artifact(ArtifactCall::ListScripts {}),
        })),
        "list_runbooks" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Artifact(ArtifactCall::ListRunbooks {}),
        })),
        "get_shell_context" => dispatch::<GetShellContextArgs>(id, args, ts),
        "list_shells" => dispatch::<ListShellsArgs>(id, args, ts),
        "cancel_schedule" => schedule_id_event(args, ts.clone(), |jid, t| PendingCall {
            id: id.to_string(),
            thought_signature: t,
            kind: CallKind::Schedule(ScheduleCall::CancelSchedule { job_id: jid }),
        }),
        "delete_schedule" => schedule_id_event(args, ts, |jid, t| PendingCall {
            id: id.to_string(),
            thought_signature: t,
            kind: CallKind::Schedule(ScheduleCall::DeleteSchedule { job_id: jid }),
        }),
        "update_schedule" => dispatch::<UpdateScheduleArgs>(id, args, ts),
        "write_script" => dispatch::<WriteScriptArgs>(id, args, ts),
        "read_script" => dispatch::<ReadScriptArgs>(id, args, ts),
        "delete_script" => dispatch::<DeleteScriptArgs>(id, args, ts),
        "read_file" => dispatch::<ReadFileArgs>(id, args, ts),
        "read_shell" => dispatch::<ReadShellArgs>(id, args, ts),
        "read_shell_screen" => dispatch::<ReadShellScreenArgs>(id, args, ts),
        "find_in_shells" => dispatch::<FindInShellsArgs>(id, args, ts),
        "open_shell" => dispatch::<OpenShellArgs>(id, args, ts),
        "inspect_sandbox" => dispatch::<InspectSandboxArgs>(id, args, ts),
        "list_sandboxes" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::ListSandboxes {},
        })),
        "stop_sandbox" => dispatch::<StopSandboxArgs>(id, args, ts),
        "remove_sandbox" => dispatch::<RemoveSandboxArgs>(id, args, ts),
        "publish_port" => dispatch::<PublishPortArgs>(id, args, ts),
        "unpublish_port" => dispatch::<UnpublishPortArgs>(id, args, ts),
        "save_template" => dispatch::<SaveTemplateArgs>(id, args, ts),
        "close_shell" => dispatch::<CloseShellArgs>(id, args, ts),
        "watch_shell" => dispatch::<WatchShellArgs>(id, args, ts),
        "send_input" => dispatch::<SendInputArgs>(id, args, ts),
        "list_shell_logs" => dispatch::<ListShellLogsArgs>(id, args, ts),
        "read_shell_log" => dispatch::<ReadShellLogArgs>(id, args, ts),
        "edit_file" => dispatch::<EditFileArgs>(id, args, ts),
        "write_runbook" => dispatch::<WriteRunbookArgs>(id, args, ts),
        "delete_runbook" => runbook_name_event(args, ts, |nm, t| PendingCall {
            id: id.to_string(),
            thought_signature: t,
            kind: CallKind::Artifact(ArtifactCall::DeleteRunbook { name: nm }),
        }),
        "read_runbook" => dispatch::<ReadRunbookArgs>(id, args, ts),
        "read_kit" => dispatch::<ReadKitArgs>(id, args, ts),
        "write_kit" => dispatch::<WriteKitArgs>(id, args, ts),
        "delete_kit" => dispatch::<DeleteKitArgs>(id, args, ts),
        "list_roles" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Artifact(ArtifactCall::ListRoles {}),
        })),
        "write_role" => dispatch::<WriteRoleArgs>(id, args, ts),
        "delete_role" => dispatch::<DeleteRoleArgs>(id, args, ts),
        "find_config_keys" => dispatch::<FindConfigKeysArgs>(id, args, ts),
        "explain_config_key" => dispatch::<ExplainConfigKeyArgs>(id, args, ts),
        "set_config" => dispatch::<SetConfigArgs>(id, args, ts),
        "unset_config" => dispatch::<UnsetConfigArgs>(id, args, ts),
        "set_config_secret" => dispatch::<SetConfigSecretArgs>(id, args, ts),
        "restart_daemon" => dispatch::<RestartDaemonArgs>(id, args, ts),
        "trial_sandbox" => dispatch::<TrialSandboxArgs>(id, args, ts),
        "run_sandbox" => dispatch::<RunSandboxArgs>(id, args, ts),
        "apply_sandbox_fit" => dispatch::<ApplySandboxFitArgs>(id, args, ts),
        "list_kits" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Artifact(ArtifactCall::ListKits {}),
        })),
        "run_log_tail" => dispatch::<RunLogTailArgs>(id, args, ts),
        "run_log_search" => dispatch::<RunLogSearchArgs>(id, args, ts),
        "get_turn" => dispatch::<GetTurnArgs>(id, args, ts),
        "add_memory" => dispatch::<AddMemoryArgs>(id, args, ts),
        "update_memory" => dispatch::<UpdateMemoryArgs>(id, args, ts),
        "delete_memory" => dispatch::<DeleteMemoryArgs>(id, args, ts),
        "read_memory" => dispatch::<ReadMemoryArgs>(id, args, ts),
        "list_memories" => dispatch::<ListMemoriesArgs>(id, args, ts),
        "search_repository" => dispatch::<SearchRepositoryArgs>(id, args, ts),
        "recall_context" => dispatch::<RecallContextArgs>(id, args, ts),
        "spawn_ghost_shell" => dispatch::<SpawnGhostArgs>(id, args, ts),
        "create_agent" => dispatch::<CreateAgentArgs>(id, args, ts),
        "read_agent" => dispatch::<ReadAgentArgs>(id, args, ts),
        "list_agents" => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Artifact(ArtifactCall::ListAgents {}),
        })),
        "delete_agent" => runbook_name_event(args, ts, |nm, t| PendingCall {
            id: id.to_string(),
            thought_signature: t,
            kind: CallKind::Artifact(ArtifactCall::DeleteAgent { name: nm }),
        }),
        "await_agent_result" => dispatch::<AwaitAgentResultArgs>(id, args, ts),
        name if RESULT_TOOL_NAMES.contains(&name) => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Mcp {
                name: name.to_string(),
                arguments: args.clone(),
            },
        })),
        _ if name.starts_with("mcp__") => Some(AiEvent::Tool(PendingCall {
            id: id.to_string(),
            thought_signature: ts,
            kind: CallKind::Mcp {
                name: name.to_string(),
                arguments: args.clone(),
            },
        })),
        _ => None,
    }
}

/// A tool call to a **known** tool whose arguments do not match its schema:
/// list every mistake in `error` instead of letting the call drop as an
/// "unknown tool" notice (M27 phase-07d, F10). `None` for a name that is not
/// in `TOOLS` — those keep the unknown-tool path.
///
/// `ts` carries the provider's thought signature so the retry loop can keep
/// interleaved-thinking state consistent, exactly as `dispatch_tool_event`
/// does.
pub fn invalid_args_event(
    id: &str,
    name: &str,
    args: &Value,
    ts: Option<String>,
) -> Option<AiEvent> {
    let def = TOOLS.iter().find(|t| t.name == name)?;
    let mut problems = Vec::new();

    for param in def.params {
        match args.get(param.name) {
            None => {
                if param.required {
                    problems.push(format!(
                        "missing required parameter '{} ({}, required)'",
                        param.name,
                        param.ty.as_str()
                    ));
                }
            }
            Some(value) => {
                let actual = json_type_name(value);
                let expected = match param.ty {
                    ParamTy::Str => "string",
                    ParamTy::Bool => "boolean",
                    ParamTy::Int => "integer",
                };
                if actual != expected {
                    problems.push(format!(
                        "parameter '{} ({}, {})' is {actual}, expected {expected}",
                        param.name,
                        param.ty.as_str(),
                        if param.required {
                            "required"
                        } else {
                            "optional"
                        }
                    ));
                }
            }
        }
    }

    // Undeclared keys — `background` habit, chat prose leaking in — get
    // their own problem line, so the model sees *what* to remove rather
    // than a generic schema complaint it cannot act on.
    let declared: std::collections::BTreeSet<&str> = def.params.iter().map(|p| p.name).collect();
    let mut undeclared: Vec<&String> = Vec::new();
    if let Some(obj) = args.as_object() {
        for key in obj.keys() {
            if !declared.contains(key.as_str()) {
                undeclared.push(key);
            }
        }
    }
    undeclared.sort();
    for name in undeclared {
        let ty = json_type_name(&args[name]);
        problems.push(format!(
            "unexpected parameter '{name}' ({ty}): not in this tool's schema; remove it"
        ));
    }

    let error = if problems.is_empty() {
        format!(
            "the arguments do not match the schema; expected: {}",
            expected_params(def)
        )
    } else {
        format!(
            "{}; expected: {}",
            problems.join("; "),
            expected_params(def)
        )
    };

    Some(AiEvent::Tool(PendingCall {
        id: id.to_string(),
        thought_signature: ts,
        kind: CallKind::InvalidArgs {
            name: def.name,
            arguments: args.to_string(),
            error,
        },
    }))
}

/// A tool call whose argument JSON did not parse at all (B15): the
/// deserialiser failed before any schema check could run, so `invalid_args_event`
/// has nothing to inspect.  Build the same [`CallKind::InvalidArgs`]
/// result directly — the conversation loop already turns that variant into
/// a tool result, so the model sees its mistake and the turn still runs to
/// `Done(usage)`, keeping the ledger in balance.
///
/// `None` for a name that is not in `TOOLS` — those keep the unknown-tool
/// path.  The raw, unparsed text is cut to at most 2000 bytes at a character
/// boundary (rationale in [`crate::util::truncate_chars`]).
pub fn malformed_args_event(
    id: &str,
    name: &str,
    raw: &str,
    parse_error: &str,
    ts: Option<String>,
) -> Option<AiEvent> {
    let def = TOOLS.iter().find(|t| t.name == name)?;
    let error = format!(
        "the arguments were not valid JSON ({parse_error}); expected: {}",
        expected_params(def)
    );
    Some(AiEvent::Tool(PendingCall {
        id: id.to_string(),
        thought_signature: ts,
        kind: CallKind::InvalidArgs {
            name: def.name,
            arguments: crate::util::truncate_chars(raw, 2000).to_string(),
            error,
        },
    }))
}

/// The whole invalid-arguments warning line, with the arguments masked. The
/// three backends' "model sent invalid arguments for tool" warnings log this
/// instead of the raw arguments (M36 phase-10, S10) — raw model arguments
/// often carry the secrets the masker exists to keep out of the logs.
pub fn invalid_args_log_line(tool_name: &str, args: &Value) -> String {
    format!(
        "model sent invalid arguments for tool '{tool_name}': {}",
        crate::ai::filter::mask_sensitive(&args.to_string())
    )
}

fn json_type_name(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) => {
            if n.is_i64() || n.is_u64() {
                "integer"
            } else {
                "float"
            }
        }
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

fn expected_params(def: &ToolDef) -> String {
    def.params
        .iter()
        .map(|p| {
            format!(
                "{} ({}, {})",
                p.name,
                p.ty.as_str(),
                if p.required { "required" } else { "optional" }
            )
        })
        .collect::<Vec<_>>()
        .join(", ")
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
#[path = "dispatch_tests.rs"]
mod tests;
