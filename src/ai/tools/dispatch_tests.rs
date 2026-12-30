use super::super::defs::{APPROVAL_GATED_TOOLS, TOOLS};
use super::super::dynamic::ToolSelection;
use super::super::schema::{
    Category, GROUP_USE_WHEN, ParamTy, ToolDef, category_of, deferred_catalog_text, enum_values,
    get_tool_definition, render_anthropic, render_gemini, select_tools, tools_in_group,
};
use super::*;
use crate::ai::{ArtifactCall, FileCall, RunLogCall};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn tool_table_counts_are_current() {
    assert_eq!(TOOLS.len(), 76, "total tools");
    assert_eq!(
        TOOLS.iter().filter(|t| t.deferred_group.is_none()).count(),
        47,
        "core tools"
    );
    assert_eq!(
        TOOLS.iter().filter(|t| t.deferred_group.is_some()).count(),
        29,
        "deferred tools"
    );
}

#[test]
fn e2e_removed_pane_read_tools_are_absent_from_every_render() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    for gone in ["list_panes", "read_pane", "find_in_panes"] {
        assert!(!names.contains(&gone), "{gone} must be gone from TOOLS");
    }
    for kept in ["list_shells", "read_shell", "find_in_shells"] {
        assert!(
            names.contains(&kept),
            "{kept} is the replacement and must stay"
        );
    }
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let blob = serde_json::to_string(&rendered).expect("render must serialize");
    for gone in ["list_panes", "read_pane", "find_in_panes"] {
        assert!(
            !blob.contains(gone),
            "{gone} must not survive in the render: {blob:.400}"
        );
    }
    println!(
        "PASTE MATCH >>>\ntools={} core={}\n<<<",
        TOOLS.len(),
        TOOLS.iter().filter(|t| t.deferred_group.is_none()).count()
    );
}

#[test]
fn e2e_no_pane_identifiers_in_tool_descriptions() {
    // The milestone's exit criterion: no %-pane identifier (`%` then a
    // digit, as tmux's `%12`) anywhere in the tool surface the model is
    // shown. A printf-style `%s` (a credential's inject format) is not one.
    let pane_id = |text: &str| {
        text.as_bytes()
            .windows(2)
            .any(|w| w[0] == b'%' && w[1].is_ascii_digit())
    };
    let mut offenders: Vec<String> = Vec::new();
    for t in TOOLS {
        if pane_id(t.description) {
            offenders.push(format!("{} (description)", t.name));
        }
        for p in t.params {
            if pane_id(p.description) {
                offenders.push(format!("{}.{}", t.name, p.name));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "%-pane identifiers remain: {offenders:?}"
    );

    let run = TOOLS
        .iter()
        .find(|t| t.name == "run_terminal_command")
        .expect("run_terminal_command must exist");
    let names: Vec<&str> = run.params.iter().map(|p| p.name).collect();
    assert!(!names.contains(&"target_pane"), "retired: {names:?}");
    assert!(!names.contains(&"retry_in_pane"), "retired: {names:?}");
    for kept in ["command", "wait", "shell", "timeout_secs"] {
        assert!(names.contains(&kept), "{kept} must stay: {names:?}");
    }
    // Row 07b retired edit_file's pane parameter too — host? replaced it,
    // so target_pane is gone from the whole tool surface.
    let edit = TOOLS
        .iter()
        .find(|t| t.name == "edit_file")
        .expect("must exist");
    assert!(
        !edit.params.iter().any(|p| p.name == "target_pane"),
        "edit_file's target_pane is retired by M21 row 07b"
    );
    assert!(
        edit.params.iter().any(|p| p.name == "host"),
        "edit_file carries host in its place"
    );
    println!(
        "PASTE MATCH >>>\npane_ids={} run_params={}\n<<<",
        offenders.len(),
        run.params.len()
    );
}

#[test]
fn e2e_removed_pane_watch_tools_are_absent_from_every_render() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    for gone in ["watch_pane", "close_background_window"] {
        assert!(!names.contains(&gone), "{gone} must be gone from TOOLS");
    }
    for kept in ["watch_shell", "close_shell"] {
        assert!(names.contains(&kept), "{kept} must stay");
    }
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let blob = serde_json::to_string(&rendered).expect("render must serialize");
    for gone in ["watch_pane", "close_background_window"] {
        assert!(
            !blob.contains(gone),
            "{gone} must not survive the render: {blob:.400}"
        );
    }
    println!(
        "PASTE MATCH >>>\ntools={} core={}\n<<<",
        TOOLS.len(),
        TOOLS.iter().filter(|t| t.deferred_group.is_none()).count()
    );
}

#[test]
fn e2e_tmux_control_is_absent_and_the_surface_is_final() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    assert!(
        !names.contains(&"tmux_control"),
        "tmux_control must be gone"
    );
    assert!(
        !APPROVAL_GATED_TOOLS.contains(&"tmux_control"),
        "and gone from the approval list"
    );
    for kept in ["run_terminal_command", "send_input", "get_shell_context"] {
        assert!(names.contains(&kept), "{kept} must stay");
    }
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let blob = serde_json::to_string(&rendered).expect("render must serialize");
    assert!(
        !blob.contains("tmux_control"),
        "tmux_control must not survive the render: {blob:.400}"
    );
    println!(
        "PASTE MATCH >>>\ntools={} core={} gated={}\n<<<",
        TOOLS.len(),
        TOOLS.iter().filter(|t| t.deferred_group.is_none()).count(),
        APPROVAL_GATED_TOOLS.len()
    );
}

/// Phase-08b's end-to-end capture: the renamed tool's surface, written to
/// stdout for the Update Log and asserted so the printer cannot drift.
#[test]
fn e2e_shell_context_tool_surface() {
    let names: Vec<&str> = TOOLS.iter().map(|t| t.name).collect();
    let def = TOOLS
        .iter()
        .find(|t| t.name == "get_shell_context")
        .expect("get_shell_context must exist in TOOLS");
    let retired_absent = !names.contains(&"get_terminal_context");
    assert!(
        def.params.is_empty(),
        "get_shell_context takes no parameters after phase 03c"
    );
    assert!(
        retired_absent,
        "get_terminal_context must be absent from TOOLS"
    );
    let core = TOOLS.iter().filter(|t| t.deferred_group.is_none()).count();
    assert_eq!(core, 47, "the skill writers are all deferred");
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let blob = serde_json::to_string(&rendered).expect("render must serialize");
    assert!(
        !blob.contains("get_terminal_context"),
        "the retired name must be absent from the Gemini render: {blob:.400}"
    );
    assert!(
        blob.contains("get_shell_context"),
        "the new name must be present in the Gemini render: {blob:.400}"
    );
    println!(
        "PASTE MATCH >>>\ntool=get_shell_context params=0 retired_absent={retired_absent} tools={} core={core}\n<<<",
        TOOLS.len(),
    );
}

fn minimal_args(name: &str) -> Value {
    match name {
        "run_terminal_command" => json!({"command": "echo hi"}),
        "schedule_command" => json!({"name": "job"}),
        "list_schedules" => json!({}),
        "cancel_schedule" => json!({"id": "00000000-0000-0000-0000-000000000000"}),
        "delete_schedule" => json!({"id": "00000000-0000-0000-0000-000000000000"}),
        "write_script" => json!({"script_name": "s.sh", "content": "#!/bin/sh"}),
        "list_scripts" => json!({}),
        "read_script" => json!({"script_name": "s.sh"}),
        "delete_script" => json!({"script_name": "s.sh"}),
        "read_file" => json!({"path": "/tmp/f"}),
        "edit_file" => json!({"path": "/tmp/f"}),
        "write_runbook" => json!({"name": "rb", "content": "# RB"}),
        "delete_runbook" => json!({"name": "rb"}),
        "read_runbook" => json!({"name": "rb"}),
        "read_kit" => json!({"name": "daemoneye"}),
        "list_kits" => json!({}),
        "write_kit" => json!({"name": "mykit", "content": "kind: mixin"}),
        "delete_kit" => json!({"name": "mykit"}),
        "list_roles" => json!({}),
        "write_role" => json!({"name": "oncall", "content": "You are on call."}),
        "delete_role" => json!({"name": "oncall"}),
        "list_runbooks" => json!({}),
        "run_log_tail" => json!({"run_id": "a1b2c3d4e5f60718", "limit": 5}),
        "run_log_search" => json!({"run_id": "a1b2c3d4e5f60718", "query": "q"}),
        "get_turn" => json!({"run_id": "a1b2c3d4e5f60718", "turn": 1}),
        "add_memory" => json!({"key": "k", "value": "v", "category": "knowledge"}),
        "update_memory" => json!({"key": "k", "category": "knowledge"}),
        "delete_memory" => json!({"key": "k", "category": "knowledge"}),
        "read_memory" => json!({"key": "k", "category": "knowledge"}),
        "list_memories" => json!({}),
        "search_repository" => json!({"query": "x", "kind": "all"}),
        "get_shell_context" => json!({}),
        "list_shells" => json!({"scope": "mine"}),
        "read_shell" => json!({"shell": "s3", "lines": 10, "since_command": 0, "filter": "."}),
        "read_shell_screen" => {
            json!({"shell": "s3", "lines": 10, "scrollback": 5, "pattern": ".", "annotated": true})
        }
        "find_in_shells" => json!({"pattern": "error", "scope": "all"}),
        "spawn_ghost_shell" => json!({"runbook": "rb", "message": "investigate"}),
        "create_agent" => {
            json!({"name": "analyst", "description": "test", "prompt": "You are a test."})
        }
        "read_agent" => json!({"name": "analyst"}),
        "list_agents" => json!({}),
        "delete_agent" => json!({"name": "analyst"}),
        "await_agent_result" => json!({"job_id": "ghost-abc-123", "agent_name": "analyst"}),
        "open_shell" => json!({}),
        "inspect_sandbox" => json!({"shell": "s3"}),
        "publish_port" => json!({"shell": "s3", "spec": "8080"}),
        "unpublish_port" => json!({"shell": "s3", "spec": "8080"}),
        "save_template" => json!({"shell": "s3", "tag": "my-env:v1"}),
        "stop_sandbox" => json!({"name": "de-shell-s3"}),
        "remove_sandbox" => json!({"name": "de-shell-s3"}),
        "run_sandbox" => json!({"profile": "default", "command": "echo hi"}),
        "close_shell" => json!({"shell": "s3"}),
        "watch_shell" => json!({"shell": "s3", "timeout_secs": 5, "pattern": "x"}),
        "send_input" => json!({"shell": "s3", "text": "y", "enter": false}),
        "list_shell_logs" => json!({"since": 1_788_470_000u64, "limit": 10}),
        "read_shell_log" => {
            json!({"log": "s3-1788470000", "command_index": 0, "lines": 10, "filter": "."})
        }
        "load_tools" => json!({"groups": ["agents"]}),
        "factory_setup" => json!({"directory": "/srv/shop"}),
        "factory_start" => json!({"project": "shop", "goal": "Sell"}),
        "activate_skill" => json!({"name": "probe"}),
        "list_skills" => json!({}),
        "install_skill" => json!({"source": "/tmp/skills/probe"}),
        "update_skill" | "remove_skill" => json!({"name": "probe"}),
        "write_skill" => json!({"name": "probe", "content": "body"}),
        "find_config_keys" => json!({"query": "webhook port"}),
        "explain_config_key" | "unset_config" => json!({"key": "webhook.port"}),
        "set_config_secret" => json!({"key": "models.default.api_key"}),
        "restart_daemon" => json!({"cancel_running": false}),
        "trial_sandbox" => json!({"target": "job:x", "kit_yaml": "k", "profile_toml": "p"}),
        "apply_sandbox_fit" => json!({"target": "job:x"}),
        "set_config" => json!({"key": "webhook.port", "value": "9501"}),
        "update_schedule" => json!({"job_id": "…", "sandbox": "host"}),
        _ => json!({}),
    }
}

/// Every tool in TOOLS must appear in the Gemini render, in order.
/// This is the regression test that would have caught every previous
/// "tool missing from Gemini" bug.
#[test]
fn render_gemini_names_match_tools_slice() {
    let selection: Vec<&ToolDef> = TOOLS.iter().collect();
    let rendered = render_gemini(&selection);
    let arr = rendered
        .as_array()
        .expect("render_gemini must return an array");
    assert_eq!(
        arr.len(),
        TOOLS.len(),
        "rendered Gemini tool count ({}) != TOOLS slice length ({})",
        arr.len(),
        TOOLS.len()
    );
    for (i, (entry, def)) in arr.iter().zip(TOOLS.iter()).enumerate() {
        assert_eq!(
            entry["name"].as_str().unwrap(),
            def.name,
            "tool at index {} name mismatch",
            i
        );
    }
}

/// Parameter types must use Gemini's uppercase strings, not the lowercase
/// variants used by Anthropic/OpenAI.
#[test]
fn render_gemini_types_are_uppercase() {
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let arr = rendered.as_array().unwrap();
    let rtc = arr
        .iter()
        .find(|e| e["name"] == "run_terminal_command")
        .expect("run_terminal_command must be present");
    let props = &rtc["parameters"]["properties"];
    assert_eq!(props["command"]["type"], "STRING");
    assert_eq!(props["wait"]["type"], "BOOLEAN");
    assert_eq!(props["shell"]["type"], "STRING");
}

/// Required fields must match the ParamDef required flags.
#[test]
fn render_gemini_required_fields_correct() {
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let arr = rendered.as_array().unwrap();

    // run_terminal_command: only "command" is required
    let rtc = arr
        .iter()
        .find(|e| e["name"] == "run_terminal_command")
        .unwrap();
    let req = rtc["parameters"]["required"].as_array().unwrap();
    assert_eq!(req, &[serde_json::json!("command")]);

    // edit_file: only "path" is required; old_string/new_string/content/operation are optional
    let ef = arr.iter().find(|e| e["name"] == "edit_file").unwrap();
    let req_ef: Vec<&str> = ef["parameters"]["required"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    assert!(req_ef.contains(&"path"));
    assert!(
        !req_ef.contains(&"old_string"),
        "old_string should now be optional"
    );
    assert!(
        !req_ef.contains(&"new_string"),
        "new_string should now be optional"
    );
}

/// Tools with no params must not have a "required" key (would be an API error).
#[test]
fn render_gemini_no_required_for_empty_params() {
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let arr = rendered.as_array().unwrap();
    let ls = arr.iter().find(|e| e["name"] == "list_schedules").unwrap();
    assert!(
        ls["parameters"].get("required").is_none(),
        "list_schedules must not have a 'required' key"
    );
}

/// Every tool in TOOLS must have a dispatch arm that accepts conformant args.
/// This catches the case where a tool is added to TOOLS but forgotten in
/// dispatch_tool_event, or where a required param name diverges between the
/// ToolDef schema and the typed arg struct.
#[test]
fn dispatch_roundtrip_all_tools() {
    for tool in TOOLS {
        let args = minimal_args(tool.name);
        let ev = dispatch_tool_event("tc_1", tool.name, &args, None);
        assert!(
            ev.is_some(),
            "dispatch_tool_event returned None for tool '{}'. \
                 Either the dispatch arm is missing or the arg struct's required fields \
                 don't match the ToolDef schema.",
            tool.name
        );
    }
}

/// Phase 05b rule 4: a tool's arguments must round-trip into a call that
/// still carries the tool's own name, and must dispatch as a real call —
/// not `InvalidArgs`. Guards the family sub-enum refactor: a hand-built
/// `CallKind` arm that loses or renames a tool name fails here.
/// `run_terminal_command` is exempt: by design it routes to
/// `AiEvent::ToolCall`, not `AiEvent::Tool`.
#[test]
fn every_tool_dispatches_under_its_own_name() {
    for tool in TOOLS {
        let args = minimal_args(tool.name);
        let Some(ev) = dispatch_tool_event("tc_1", tool.name, &args, None) else {
            panic!("dispatch_tool_event returned None for '{}'", tool.name);
        };
        if tool.name == "run_terminal_command" {
            assert!(
                matches!(ev, AiEvent::ToolCall { .. }),
                "run_terminal_command must dispatch to AiEvent::ToolCall, got: {ev:?}"
            );
            continue;
        }
        let AiEvent::Tool(call) = ev else {
            panic!(
                "tool '{}' dispatched as {:?}, expected AiEvent::Tool",
                tool.name, ev
            );
        };
        assert!(
            !matches!(call.kind, CallKind::InvalidArgs { .. }),
            "tool '{}' dispatched as InvalidArgs (minimal arguments failed schema)",
            tool.name
        );
        assert_eq!(
            call.tool_name(),
            tool.name,
            "tool '{}' dispatched under a different name",
            tool.name
        );
    }
}

/// An older transcript, or a model habit, may still send `{"scope": "all"}`.
/// `GetShellContextArgs` has no `deny_unknown_fields`, so serde ignores it
/// and the call goes through — the scope is simply not a thing any more.
#[test]
fn get_shell_context_accepts_a_retired_scope_argument() {
    let ev = dispatch_tool_event("tc_1", "get_shell_context", &json!({"scope": "all"}), None);
    let ev = ev.expect("a legacy scope argument must not reject the call");
    let AiEvent::Tool(call) = ev else {
        panic!("expected a Tool event, got: {ev:?}");
    };
    assert!(
        matches!(call.kind, CallKind::GetShellContext { .. }),
        "the legacy call must parse as GetShellContext, got: {call:?}"
    );
    assert_eq!(call.id(), "tc_1");
}

/// The model must not be able to inject a namespace into a read tool.
/// This is the direct lock: if any read tool ever gains a `namespace` or
/// `namespaces` param, this test fails.
#[test]
fn read_tools_expose_no_namespace_param() {
    for tool in ["read_memory", "list_memories", "search_repository"] {
        let def = TOOLS
            .iter()
            .find(|t| t.name == tool)
            .unwrap_or_else(|| panic!("tool {tool} missing from TOOLS"));
        for p in def.params {
            assert!(
                p.name != "namespace" && p.name != "namespaces",
                "{tool} must not expose a namespace param (got '{}') — the namespace \
                     set is built server-side, never caller-supplied",
                p.name
            );
        }
    }
}

#[test]
fn enum_values_known_params() {
    assert_eq!(
        enum_values("operation"),
        Some(&["edit", "create", "delete", "copy"] as &[&str])
    );
    assert_eq!(
        enum_values("kind"),
        Some(&["runbooks", "scripts", "skills", "memory", "events", "all"] as &[&str])
    );
    assert_eq!(
        enum_values("category"),
        Some(&["session", "knowledge", "incident"] as &[&str])
    );
    assert!(enum_values("command").is_none());
    assert!(enum_values("nonexistent").is_none());
}

#[test]
fn anthropic_render_emits_enums() {
    let rendered = render_anthropic(&TOOLS.iter().collect::<Vec<_>>());
    let arr = rendered.as_array().unwrap();

    let edit_file = arr.iter().find(|e| e["name"] == "edit_file").unwrap();
    let op = &edit_file["input_schema"]["properties"]["operation"];
    assert_eq!(
        op.get("enum"),
        Some(&json!(["edit", "create", "delete", "copy"])),
        "edit_file.operation must carry an enum"
    );

    let search = arr
        .iter()
        .find(|e| e["name"] == "search_repository")
        .unwrap();
    let kind = &search["input_schema"]["properties"]["kind"];
    assert_eq!(
        kind.get("enum"),
        Some(&json!([
            "runbooks", "scripts", "skills", "memory", "events", "all"
        ])),
        "search_repository.kind must carry an enum"
    );

    let add_mem = arr.iter().find(|e| e["name"] == "add_memory").unwrap();
    let cat = &add_mem["input_schema"]["properties"]["category"];
    assert_eq!(
        cat.get("enum"),
        Some(&json!(["session", "knowledge", "incident"])),
        "add_memory.category must carry an enum"
    );

    let run_cmd = arr
        .iter()
        .find(|e| e["name"] == "run_terminal_command")
        .unwrap();
    let cmd = &run_cmd["input_schema"]["properties"]["command"];
    assert!(
        cmd.get("enum").is_none(),
        "run_terminal_command.command must NOT carry an enum"
    );
}

#[test]
fn gemini_render_emits_enums() {
    let rendered = render_gemini(&TOOLS.iter().collect::<Vec<_>>());
    let arr = rendered.as_array().unwrap();

    let edit_file = arr.iter().find(|e| e["name"] == "edit_file").unwrap();
    let op = &edit_file["parameters"]["properties"]["operation"];
    assert_eq!(
        op.get("enum"),
        Some(&json!(["edit", "create", "delete", "copy"])),
        "edit_file.operation must carry an enum in Gemini render"
    );

    let search = arr
        .iter()
        .find(|e| e["name"] == "search_repository")
        .unwrap();
    let kind = &search["parameters"]["properties"]["kind"];
    assert_eq!(
        kind.get("enum"),
        Some(&json!([
            "runbooks", "scripts", "skills", "memory", "events", "all"
        ])),
        "search_repository.kind must carry an enum in Gemini render"
    );

    let add_mem = arr.iter().find(|e| e["name"] == "add_memory").unwrap();
    let cat = &add_mem["parameters"]["properties"]["category"];
    assert_eq!(
        cat.get("enum"),
        Some(&json!(["session", "knowledge", "incident"])),
        "add_memory.category must carry an enum in Gemini render"
    );
}

#[test]
fn create_agent_accepts_array_and_string_scripts() {
    // As a real JSON array
    let ev_array = dispatch_tool_event(
        "tc_1",
        "create_agent",
        &json!({
            "name": "analyst",
            "description": "test",
            "prompt": "You are a test.",
            "auto_approve_scripts": ["a.sh"],
        }),
        None,
    );
    if let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Artifact(ArtifactCall::CreateAgent(call)),
        ..
    })) = ev_array
    {
        assert_eq!(call.auto_approve_scripts, Some(vec!["a.sh".to_string()]));
    } else {
        panic!("expected the CreateAgent variant from array input");
    }

    // As a JSON-encoded string
    let ev_string = dispatch_tool_event(
        "tc_1",
        "create_agent",
        &json!({
            "name": "analyst",
            "description": "test",
            "prompt": "You are a test.",
            "auto_approve_scripts": "[\"a.sh\"]",
        }),
        None,
    );
    if let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Artifact(ArtifactCall::CreateAgent(call)),
        ..
    })) = ev_string
    {
        assert_eq!(call.auto_approve_scripts, Some(vec!["a.sh".to_string()]));
    } else {
        panic!("expected the CreateAgent variant from string input");
    }

    // Omitted — defaults to empty
    let ev_omit = dispatch_tool_event(
        "tc_1",
        "create_agent",
        &json!({
            "name": "analyst",
            "description": "test",
            "prompt": "You are a test.",
        }),
        None,
    );
    if let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Artifact(ArtifactCall::CreateAgent(call)),
        ..
    })) = ev_omit
    {
        assert!(
            call.auto_approve_scripts.is_none(),
            "an omitted list is None, not empty"
        );
    } else {
        panic!("expected the CreateAgent variant from omitted input");
    }
}

#[test]
fn create_agent_parses_read_namespaces_skills_and_tools() {
    let ev = dispatch_tool_event(
        "tc_1",
        "create_agent",
        &json!({
            "name": "analyst",
            "description": "test",
            "prompt": "You are a test.",
            "read_namespaces": ["global"],
            "skills": "[\"k8s\"]",
            "tools_allow": ["read_agent", "list_agents"],
        }),
        None,
    );
    let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Artifact(ArtifactCall::CreateAgent(call)),
        ..
    })) = ev
    else {
        panic!("expected the CreateAgent variant");
    };
    assert_eq!(call.read_namespaces, Some(vec!["global".to_string()]));
    assert_eq!(call.skills, Some(vec!["k8s".to_string()]));
    assert_eq!(
        call.tools_allow,
        Some(vec!["read_agent".to_string(), "list_agents".to_string()])
    );
    assert_eq!(call.tools_deny, None);
}

#[test]
fn create_agent_omitted_fields_parse_as_none() {
    let ev = dispatch_tool_event("tc_1", "create_agent", &json!({"name": "analyst"}), None);
    let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Artifact(ArtifactCall::CreateAgent(call)),
        ..
    })) = ev
    else {
        panic!("expected the CreateAgent variant");
    };
    assert!(call.description.is_none(), "an omitted description is None");
    assert!(call.prompt.is_none(), "an omitted prompt is None");
    assert!(call.model.is_none());
    assert!(call.sandbox.is_none());
    assert!(call.memory_namespace.is_none());
    assert!(call.max_turns.is_none());
    assert!(call.auto_approve_read_only.is_none());
    assert!(call.auto_approve_scripts.is_none());
    assert!(call.read_namespaces.is_none());
    assert!(call.skills.is_none());
    assert!(call.tools_allow.is_none());
    assert!(call.tools_deny.is_none());
}

/// `schedule_command` takes an optional `sandbox` argument: `"inherit"`,
/// `"host"` or a profile name; omitted means inherit.
#[test]
fn schedule_command_parses_sandbox() {
    let ev = dispatch_tool_event(
        "tc_1",
        "schedule_command",
        &json!({"name": "job", "command": "check.sh", "is_script": true, "sandbox": "host"}),
        None,
    );
    let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Schedule(ScheduleCall::ScheduleCommand { sandbox, .. }),
        ..
    })) = ev
    else {
        panic!("expected the ScheduleCommand variant");
    };
    assert_eq!(sandbox.as_deref(), Some("host"), "the field is carried");

    let ev = dispatch_tool_event(
        "tc_1",
        "schedule_command",
        &json!({"name": "job", "command": "check.sh", "is_script": true}),
        None,
    );
    let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::Schedule(ScheduleCall::ScheduleCommand { sandbox, .. }),
        ..
    })) = ev
    else {
        panic!("expected the ScheduleCommand variant");
    };
    assert!(sandbox.is_none(), "an omitted sandbox is None");
}

/// Helper: collect the tool names emitted by an Anthropic-style render Value.
fn rendered_names(v: &Value) -> Vec<String> {
    v.as_array()
        .expect("render must be an array")
        .iter()
        .map(|e| {
            e["name"]
                .as_str()
                .expect("name must be a string")
                .to_string()
        })
        .collect()
}

/// The core/deferred partition is total and matches the dispatch arms: the
/// deferred tools carry their group, a control core tool is None.
#[test]
fn deferred_group_split_is_total() {
    let expected: &[(&str, &str)] = &[
        ("create_agent", "agents"),
        ("read_agent", "agents"),
        ("list_agents", "agents"),
        ("delete_agent", "agents"),
        ("read_script", "scripts"),
        ("list_scripts", "scripts"),
        ("read_runbook", "runbooks"),
        ("list_runbooks", "runbooks"),
        ("read_kit", "kits"),
        ("list_kits", "kits"),
        ("delete_memory", "memory"),
        ("run_log_tail", "runs"),
        ("run_log_search", "runs"),
        ("get_turn", "runs"),
        ("list_shell_logs", "history"),
        ("read_shell_log", "history"),
        ("list_skills", "skills"),
        ("install_skill", "skills"),
        ("update_skill", "skills"),
        ("remove_skill", "skills"),
        ("write_skill", "skills"),
        ("trial_sandbox", "fit"),
        ("apply_sandbox_fit", "fit"),
        ("list_roles", "roles"),
        ("write_role", "roles"),
        ("delete_role", "roles"),
        ("factory_status", "factory"),
        ("factory_setup", "factory"),
        ("factory_start", "factory"),
    ];
    for (name, group) in expected {
        let t = TOOLS
            .iter()
            .find(|t| t.name == *name)
            .unwrap_or_else(|| panic!("deferred tool {name} must exist in TOOLS"));
        assert_eq!(
            t.deferred_group,
            Some(*group),
            "{name} must be deferred under group {group}"
        );
    }
    // Every other tool must be core (None).
    let deferred_names: Vec<&str> = expected.iter().map(|(n, _)| *n).collect();
    for t in TOOLS.iter() {
        if !deferred_names.contains(&t.name) {
            assert_eq!(
                t.deferred_group, None,
                "{} must be core (deferred_group: None)",
                t.name
            );
        }
    }
    // Control: a representative hot tool is core.
    let rtc = TOOLS
        .iter()
        .find(|t| t.name == "run_terminal_command")
        .unwrap();
    assert_eq!(rtc.deferred_group, None);

    // Loading every deferred tool reproduces the full set (no tool is dropped
    // or duplicated by selection) — the render count/order invariants then hold.
    let all_deferred: Vec<String> = TOOLS
        .iter()
        .filter(|t| t.deferred_group.is_some())
        .map(|t| t.name.to_string())
        .collect();
    assert_eq!(select_tools(&all_deferred).len(), TOOLS.len());
}

/// The default render (empty loaded set) emits core only — no deferred tool,
/// but the load_tools meta-tool is present.
#[test]
fn default_render_omits_deferred() {
    let names = rendered_names(&get_tool_definition(&ToolSelection::default()));
    assert!(
        names.contains(&"run_terminal_command".to_string()),
        "core tool must be present"
    );
    assert!(
        names.contains(&"load_tools".to_string()),
        "load_tools meta-tool must be present"
    );
    for deferred in [
        "create_agent",
        "delete_memory",
        "read_script",
        "list_runbooks",
    ] {
        assert!(
            !names.contains(&deferred.to_string()),
            "deferred tool {deferred} must be omitted from the default render"
        );
    }
}

/// Loading a group's member names surfaces exactly those tools' schemas, while
/// still excluding other deferred groups.
#[test]
fn load_then_render_includes_group() {
    let loaded: Vec<String> = vec!["read_runbook".to_string(), "list_runbooks".to_string()];
    let names = rendered_names(&get_tool_definition(&ToolSelection {
        loaded,
        dynamic: Vec::new(),
        only: None,
    }));
    assert!(names.contains(&"read_runbook".to_string()));
    assert!(names.contains(&"list_runbooks".to_string()));
    // Other deferred groups stay hidden.
    assert!(!names.contains(&"create_agent".to_string()));
    assert!(!names.contains(&"delete_memory".to_string()));
}

/// The rendered load_tools description carries the generated catalog naming all
/// four groups and at least one member of each.
#[test]
fn load_tools_catalog_lists_all_groups() {
    let rendered = get_tool_definition(&ToolSelection::default());
    let arr = rendered.as_array().unwrap();
    let load_tools = arr.iter().find(|e| e["name"] == "load_tools").unwrap();
    let desc = load_tools["description"].as_str().unwrap();
    for group in ["agents", "scripts", "runbooks", "memory"] {
        assert!(
            desc.contains(group),
            "load_tools catalog must name group {group}"
        );
    }
    for member in [
        "create_agent",
        "read_script",
        "read_runbook",
        "delete_memory",
    ] {
        assert!(
            desc.contains(member),
            "load_tools catalog must list member {member}"
        );
    }
}

/// load_tools dispatch accepts groups as a real array and as a JSON-encoded
/// string; both yield the same AiEvent::LoadTools groups vector.
#[test]
fn load_tools_accepts_array_and_string_groups() {
    let ev_array = dispatch_tool_event("tc_1", "load_tools", &json!({"groups": ["agents"]}), None);
    if let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::LoadTools { groups, .. },
        ..
    })) = ev_array
    {
        assert_eq!(groups, vec!["agents".to_string()]);
    } else {
        panic!("expected CallKind::LoadTools from array input");
    }

    let ev_string = dispatch_tool_event(
        "tc_1",
        "load_tools",
        &json!({"groups": "[\"agents\"]"}),
        None,
    );
    if let Some(AiEvent::Tool(PendingCall {
        kind: CallKind::LoadTools { groups, .. },
        ..
    })) = ev_string
    {
        assert_eq!(groups, vec!["agents".to_string()]);
    } else {
        panic!("expected CallKind::LoadTools from string input");
    }
}

/// The group→names resolver returns the four agent tools for "agents" and an
/// empty vec for an unknown group.
#[test]
fn tools_in_group_resolves_members() {
    let agents = tools_in_group("agents");
    assert_eq!(
        agents,
        vec!["create_agent", "read_agent", "list_agents", "delete_agent"]
    );
    assert!(tools_in_group("nonexistent").is_empty());
}

/// End-to-end seam the conversation loop relies on: the names the executor
/// persists (`tools_in_group(group)`) are exactly what surfaces when the
/// loop reads `loaded_tools` back and renders. Guards against the loop
/// dropping the loaded set on the floor (regression: `Vec::new()` passed to
/// `chat` instead of the session's `loaded_tools`).
#[test]
fn loaded_group_names_render_their_schemas() {
    let loaded: Vec<String> = tools_in_group("agents")
        .iter()
        .map(|s| s.to_string())
        .collect();
    let names = rendered_names(&get_tool_definition(&ToolSelection {
        loaded,
        dynamic: Vec::new(),
        only: None,
    }));
    for member in ["create_agent", "read_agent", "list_agents", "delete_agent"] {
        assert!(
            names.contains(&member.to_string()),
            "loaded agent tool {member} must render its schema"
        );
    }
    // A group that was not loaded stays hidden.
    assert!(!names.contains(&"delete_memory".to_string()));
}

#[test]
fn every_tool_has_a_category() {
    assert_eq!(
        TOOLS.len(),
        76,
        "tool count should match the 47 core + 29 deferred claim"
    );
    for t in TOOLS {
        assert!(
            category_of(t.name).is_some(),
            "tool {:?} not resolvable via category_of",
            t.name
        );
    }
}

#[test]
fn category_counts_match_the_assignment() {
    let mut counts: BTreeMap<Category, usize> = BTreeMap::new();
    for t in TOOLS {
        *counts.entry(t.category).or_insert(0) += 1;
    }
    assert_eq!(counts.get(&Category::Read), Some(&30), "Read count");
    assert_eq!(counts.get(&Category::Write), Some(&33), "Write count");
    assert_eq!(counts.get(&Category::Search), Some(&4), "Search count");
    assert_eq!(counts.get(&Category::Run), Some(&8), "Run count");
    assert_eq!(counts.get(&Category::Meta), Some(&1), "Meta count");
    assert_eq!(counts.values().sum::<usize>(), TOOLS.len());
}

#[test]
fn approval_gated_tools_all_mutate_state() {
    for name in APPROVAL_GATED_TOOLS {
        let cat = category_of(name)
            .unwrap_or_else(|| panic!("approval-gated tool {name:?} not in TOOLS"));
        assert!(
            cat.mutates_state(),
            "approval-gated tool {name:?} has category {cat:?} that does not mutate state"
        );
    }
}

#[test]
fn mutates_state_is_write_and_run_only() {
    assert!(Category::Write.mutates_state(), "Write mutates state");
    assert!(Category::Run.mutates_state(), "Run mutates state");
    assert!(!Category::Read.mutates_state(), "Read must not mutate");
    assert!(!Category::Search.mutates_state(), "Search must not mutate");
    assert!(!Category::Meta.mutates_state(), "Meta must not mutate");
}

#[test]
fn category_of_resolves_every_tool_name_and_nothing_else() {
    assert_eq!(
        category_of("run_terminal_command"),
        Some(Category::Run),
        "run_terminal_command should be Run"
    );
    assert_eq!(
        category_of("no_such_tool"),
        None,
        "unknown tool name must not resolve to a category"
    );
}

/// `enter` defaults to true only for a text-only send: a keys-only call
/// must not also press Enter, and an explicit `enter` wins in both
/// directions. The default is resolved in `SendInputArgs::to_event`, so
/// this tests the whole dispatch path.
#[test]
fn send_input_enter_defaults_on_only_without_keys() {
    let ev = dispatch_tool_event(
        "tc_1",
        "send_input",
        &json!({"shell": "s3", "text": "y"}),
        None,
    )
    .expect("text dispatches");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::SendInput { enter, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::SendInput")
    };
    assert!(enter, "text alone presses Enter by default");

    let ev = dispatch_tool_event(
        "tc_1",
        "send_input",
        &json!({"shell": "s3", "keys": ["Escape"]}),
        None,
    )
    .expect("keys dispatch");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::SendInput {
            enter, text, keys, ..
        },
        ..
    }) = ev
    else {
        panic!("expected CallKind::SendInput")
    };
    assert!(!enter, "a keys-only send does not press Enter by default");
    assert_eq!(keys, vec!["Escape".to_string()], "the keys land");
    assert_eq!(text, "", "the text defaults to empty");

    let ev = dispatch_tool_event(
        "tc_1",
        "send_input",
        &json!({"shell": "s3", "keys": ["Up"], "enter": true}),
        None,
    )
    .expect("keys with an explicit enter dispatch");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::SendInput { enter, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::SendInput")
    };
    assert!(enter, "an explicit enter wins over the keys default");
}

/// `run_terminal_command`'s args land in the named fields of the struct
/// variant, each value in the field it was given. A positional tuple
/// transposed two adjacent `Option<String>`s silently; the named fields
/// are what keeps row 04d's `host?` from landing in `shell`'s slot.
#[test]
fn run_terminal_command_args_map_to_named_event_fields() {
    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({
            "command": "echo named-fields",
            "wait": false,
            "shell": "s9",
            "timeout_secs": 33
        }),
        Some("sig-1".to_string()),
    )
    .expect("run_terminal_command must dispatch");
    let AiEvent::ToolCall {
        id,
        cmd,
        wait,
        interactive,
        thought_signature,
        shell,
        host,
        timeout_secs,
    } = ev
    else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert_eq!(id, "tc_1", "the call id lands in `id`");
    assert_eq!(cmd, "echo named-fields", "the command lands in `cmd`");
    assert_eq!(wait, Some(false), "the wait value lands in `wait`");
    assert_eq!(
        thought_signature.as_deref(),
        Some("sig-1"),
        "the thought signature lands in `thought_signature`"
    );
    assert_eq!(shell.as_deref(), Some("s9"), "the shell lands in `shell`");
    assert_eq!(host, None, "the unnamed host lands as `None` in `host`");
    assert_eq!(
        timeout_secs,
        Some(33),
        "the timeout lands in `timeout_secs`"
    );
    assert!(
        !interactive,
        "interactive is absent from the args, so it is false"
    );
}

/// `interactive` is on the tool surface and lands in the event: present
/// as `true`, absent as `false` (03e).
#[test]
fn run_terminal_command_args_carry_interactive() {
    let def = TOOLS
        .iter()
        .find(|t| t.name == "run_terminal_command")
        .unwrap_or_else(|| panic!("run_terminal_command is in TOOLS"));
    let param = def
        .params
        .iter()
        .find(|p| p.name == "interactive")
        .unwrap_or_else(|| panic!("run_terminal_command carries an interactive param"));
    assert!(matches!(param.ty, ParamTy::Bool), "the param is a bool");
    assert!(!param.required, "the param is optional");

    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "vim", "interactive": true}),
        None,
    )
    .expect("the args dispatch");
    let AiEvent::ToolCall { interactive, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert!(interactive, "interactive: true lands in the event");

    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "vim"}),
        None,
    )
    .expect("the args dispatch");
    let AiEvent::ToolCall { interactive, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert!(!interactive, "interactive defaults to false when absent");
}

/// GLM's legacy `background` habit: the schema never names it, so the
/// args struct must still keep it and invert it into `wait`. An explicit
/// `wait` wins when both arrive.
#[test]
fn run_terminal_command_maps_legacy_background_to_wait() {
    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "echo bg", "background": true}),
        None,
    )
    .expect("background: true must still dispatch");
    let AiEvent::ToolCall { wait, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert_eq!(wait, Some(false), "background: true means don't wait");

    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "echo bg", "background": false}),
        None,
    )
    .expect("background: false must still dispatch");
    let AiEvent::ToolCall { wait, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert_eq!(wait, Some(true), "background: false means wait");

    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "echo bg", "wait": true, "background": true}),
        None,
    )
    .expect("the wait/background pair must still dispatch");
    let AiEvent::ToolCall { wait, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert_eq!(
        wait,
        Some(true),
        "an explicit wait wins over the legacy background"
    );

    let def = TOOLS
        .iter()
        .find(|t| t.name == "run_terminal_command")
        .unwrap_or_else(|| panic!("run_terminal_command is in TOOLS"));
    assert!(
        !def.params.iter().any(|p| p.name == "background"),
        "background must stay out of the tool schema — it is a legacy alias, \
             not a surface the model is told about"
    );
}

/// The root-edit flag on the tool surface: the schema carries it, and a
/// dispatch carries it through to the event — present as `Some(true)`,
/// absent as `None`, never a silent default.
#[test]
fn edit_file_takes_a_root_flag() {
    let def = TOOLS
        .iter()
        .find(|t| t.name == "edit_file")
        .unwrap_or_else(|| panic!("edit_file is in TOOLS"));
    let param = def
        .params
        .iter()
        .find(|p| p.name == "sudo")
        .unwrap_or_else(|| panic!("edit_file carries a root-edit param"));
    assert!(matches!(param.ty, ParamTy::Bool), "the param is a bool");
    assert!(!param.required, "the param is optional");

    let ev = dispatch_tool_event(
        "tc_1",
        "edit_file",
        &json!({"path": "/tmp/f", "host": "pinky", "sudo": true}),
        None,
    )
    .expect("the args dispatch");
    match ev {
        AiEvent::Tool(PendingCall {
            kind: CallKind::File(FileCall::EditFile { sudo, host, .. }),
            ..
        }) => {
            assert_eq!(sudo, Some(true), "the flag lands in the event");
            assert_eq!(host.as_deref(), Some("pinky"), "the host lands too");
        }
        other => panic!("expected CallKind::File(FileCall::EditFile), got {other:?}"),
    }

    let ev = dispatch_tool_event("tc_1", "edit_file", &json!({"path": "/tmp/f"}), None)
        .expect("the args dispatch");
    match ev {
        AiEvent::Tool(PendingCall {
            kind: CallKind::File(FileCall::EditFile { sudo, .. }),
            ..
        }) => {
            assert_eq!(sudo, None, "absent is None, never a silent default");
        }
        other => panic!("expected CallKind::File(FileCall::EditFile), got {other:?}"),
    }
}

/// `open_shell`'s `rows`/`cols` land in the named event fields as given —
/// `Some` when present, `None` when absent. Argument parsing never fails
/// on an absurd value; clamping happens later, in the executor.
#[test]
fn open_shell_args_carry_rows_and_cols() {
    let ev = dispatch_tool_event(
        "tc_1",
        "open_shell",
        &json!({"rows": 50, "cols": 160}),
        None,
    )
    .expect("the sized form dispatches");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::OpenShell { rows, cols, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::OpenShell, got {ev:?}")
    };
    assert_eq!(rows, Some(50), "the rows request lands in the event");
    assert_eq!(cols, Some(160), "the cols request lands in the event");

    let ev = dispatch_tool_event("tc_1", "open_shell", &json!({}), None)
        .expect("the bare form dispatches");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::OpenShell { rows, cols, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::OpenShell, got {ev:?}")
    };
    assert_eq!(rows, None, "an absent rows is None, never a default");
    assert_eq!(cols, None, "an absent cols is None, never a default");
}

#[test]
fn invalid_args_event_names_the_mistyped_param() {
    let ev = invalid_args_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "x", "wait": "true"}),
        None,
    )
    .expect("a known tool always yields an event");
    let AiEvent::Tool(PendingCall {
        id,
        thought_signature,
        kind:
            CallKind::InvalidArgs {
                name,
                arguments,
                error,
            },
    }) = ev
    else {
        panic!("expected InvalidArgs, got {ev:?}");
    };
    assert_eq!(id, "tc_1");
    assert_eq!(name, "run_terminal_command", "the tool is named exactly");
    assert_eq!(
        arguments, r#"{"command":"x","wait":"true"}"#,
        "the raw arguments are kept for history"
    );
    assert_eq!(thought_signature, None);
    assert!(
        error.contains("wait") && error.contains("boolean"),
        "the mistyped param is named: {error}"
    );

    let ev = invalid_args_event("tc_2", "run_terminal_command", &json!({"wait": true}), None)
        .expect("a known tool always yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { error, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs");
    };
    assert!(
        error.contains("command"),
        "the missing required param is named: {error}"
    );

    assert!(
        invalid_args_event("tc_3", "no_such_tool", &json!({}), None).is_none(),
        "an unknown tool keeps the unknown-tool path"
    );
}

/// The three shapes GLM actually sent for `keys` in rehearsal 1's
/// daemon.log (finding F2), plus the real array — all must land.
#[test]
fn send_input_keys_accept_an_array_a_json_string_or_one_name() {
    for (args, want, why) in [
        (
            json!({"shell": "s1", "enter": false, "keys": "Down"}),
            vec!["Down"],
            "the bare string is one key name",
        ),
        (
            json!({"shell": "s1", "keys": "[\"Down\",\"Enter\"]"}),
            vec!["Down", "Enter"],
            "the JSON-encoded string parses",
        ),
        (
            json!({"shell": "s1", "keys": ["Down", "Enter"]}),
            vec!["Down", "Enter"],
            "a real array still parses",
        ),
        (
            json!({"shell": "s1", "keys": ""}),
            Vec::<&str>::new(),
            "an empty string is an empty list",
        ),
    ] {
        let ev = dispatch_tool_event("tc_1", "send_input", &args, None)
            .unwrap_or_else(|| panic!("dispatch failed for {args}: {why}"));
        let AiEvent::Tool(PendingCall {
            kind: CallKind::SendInput { keys, .. },
            ..
        }) = ev
        else {
            panic!("expected CallKind::SendInput for {args}")
        };
        assert_eq!(keys, want, "{why}");
    }
}

/// Rehearsal 2 (finding F6): GLM sends an empty `keys` as the **string**
/// `"[]"` alongside a text send. That string is an empty array, not the
/// one key name `"[]"` — which made `send_input(text: "exit")` fail with
/// `unknown key "[]"`.
#[test]
fn send_input_keys_empty_array_string_is_no_keys() {
    for (keys, want, why) in [
        ("[]", Vec::<&str>::new(), "an empty array-string is no keys"),
        (
            "[\"Escape\"]",
            vec!["Escape"],
            "a one-name array-string is that array",
        ),
        ("Down", vec!["Down"], "a bare string is still one key name"),
    ] {
        let args = json!({"shell": "s3", "text": "exit", "keys": keys});
        let ev = dispatch_tool_event("tc_1", "send_input", &args, None)
            .unwrap_or_else(|| panic!("dispatch failed for {args}: {why}"));
        let AiEvent::Tool(PendingCall {
            kind: CallKind::SendInput { text, keys, .. },
            ..
        }) = ev
        else {
            panic!("expected CallKind::SendInput for {args}")
        };
        assert_eq!(keys, want, "{why}");
        assert_eq!(text, "exit", "the text send survives the keys parsing");
    }
}

/// Rehearsal 1 (finding F5): GLM sends `background` as the string
/// `"false"` on nearly every `run_terminal_command`, and string
/// booleans for the others.
#[test]
fn string_booleans_parse_where_glm_sends_them() {
    let ev = dispatch_tool_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": "echo hi", "background": "false"}),
        None,
    )
    .expect("background:'false' dispatches");
    let AiEvent::ToolCall { cmd, wait, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert_eq!(cmd, "echo hi");
    assert_eq!(wait, Some(true), "background:'false' means a waited call");

    let ev = dispatch_tool_event(
        "tc_2",
        "run_terminal_command",
        &json!({"command": "x", "interactive": "true"}),
        None,
    )
    .expect("interactive:'true' dispatches");
    let AiEvent::ToolCall { interactive, .. } = ev else {
        panic!("expected AiEvent::ToolCall, got {ev:?}")
    };
    assert!(interactive, "the string boolean parses");

    let ev = dispatch_tool_event(
        "tc_3",
        "send_input",
        &json!({"shell": "s1", "text": "y", "enter": "false", "paste": "TRUE"}),
        None,
    )
    .expect("string booleans dispatch");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::SendInput { enter, paste, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::SendInput, got {ev:?}")
    };
    assert!(!enter, "enter:'false' parses");
    assert_eq!(paste, Some(true), "paste:'TRUE' parses case-insensitively");
}

// ── M36 phase-10 (S10) — the invalid-args warning logs masked args ───────────

#[test]
fn secrets_invalid_args_log_masked() {
    let args = json!({
        "command": "export AWS_SECRET_ACCESS_KEY=wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"
    });
    let line = invalid_args_log_line("run_terminal_command", &args);
    assert!(
        line.starts_with("model sent invalid arguments for tool 'run_terminal_command':"),
        "the warning names the tool: {line}"
    );
    assert!(
        !line.contains("wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"),
        "the warning must not carry the raw secret: {line}"
    );
    assert!(
        line.contains("<REDACTED>"),
        "the secret is replaced by the generic token: {line}"
    );
}

/// A value that is not a string boolean at all — rehearsal 1 saw chat
/// prose leak into `background` twice — stays invalid, and the error now
/// names the field. The backend flow is tried-then-fallback: dispatch
/// returns `None`, then `invalid_args_event` builds the result.
#[test]
fn a_garbage_value_is_still_invalid_and_named() {
    let args = json!({"command": "x", "background": "then hostname with host zoidberg"});
    assert!(
        dispatch_tool_event("tc_1", "run_terminal_command", &args, None).is_none(),
        "a garbage background cannot dispatch"
    );
    let ev = invalid_args_event("tc_1", "run_terminal_command", &args, None)
        .expect("a known tool always yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { error, .. },
        ..
    }) = ev
    else {
        panic!("expected CallKind::InvalidArgs, got {ev:?}");
    };
    assert!(
        error.contains("background"),
        "the error names the offending field: {error}"
    );
}

/// The type-mismatch line says whether the parameter is required or
/// optional, in the same position the missing-parameter line and
/// `expected_params` carry it. Values are objects and arrays, which
/// nothing in the schema coerces leniently.
#[test]
fn a_type_mismatch_says_whether_the_parameter_is_required() {
    let ev = invalid_args_event(
        "tc_1",
        "run_terminal_command",
        &json!({"command": {"malicious": true}}),
        None,
    )
    .expect("a known tool always yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { error, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs, got {ev:?}");
    };
    assert!(
        error.contains("'command (string, required)'"),
        "a required parameter is labelled required: {error}"
    );
    assert!(
        !error.contains("'command (string, optional)'"),
        "a required parameter is not labelled optional: {error}"
    );

    let ev = invalid_args_event(
        "tc_2",
        "run_terminal_command",
        &json!({"command": "ls", "timeout_secs": ["soon"]}),
        None,
    )
    .expect("a known tool always yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { error, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs, got {ev:?}");
    };
    assert!(
        error.contains("'timeout_secs (integer, optional)'"),
        "an optional parameter is labelled optional: {error}"
    );
    assert!(
        !error.contains("'timeout_secs (integer, required)'"),
        "an optional parameter is not labelled required: {error}"
    );
}

// ── M36 phase-11 (B15) — malformed argument JSON becomes a tool result ───────

#[test]
fn tool_args_json_known_tool_event() {
    let ev = malformed_args_event(
        "tc_1",
        "run_terminal_command",
        r#"{"command": "ls"#,
        "EOF while parsing an object",
        None,
    )
    .expect("a known tool yields an event");
    let AiEvent::Tool(PendingCall {
        id,
        thought_signature,
        kind:
            CallKind::InvalidArgs {
                name,
                arguments,
                error,
            },
    }) = ev
    else {
        panic!("expected InvalidArgs, got {ev:?}");
    };
    assert_eq!(id, "tc_1");
    assert_eq!(name, "run_terminal_command");
    assert_eq!(arguments, r#"{"command": "ls"#, "the raw text is kept");
    assert_eq!(thought_signature, None);
    assert!(
        error.contains("JSON") && error.contains("EOF while parsing"),
        "the error names JSON and quotes serde's error: {error}"
    );
    assert!(
        error.contains("command (string, required)"),
        "the tool's expected parameters are listed: {error}"
    );
}

#[test]
fn tool_args_json_unknown_tool_none() {
    assert!(
        malformed_args_event("tc_1", "no_such_tool", "{\"broken\":", "boom", None).is_none(),
        "an unknown tool keeps the unknown-tool path"
    );
}

#[test]
fn tool_args_json_raw_truncated() {
    let raw: String = "\u{00e9}\u{1F642}".repeat(1500);
    let ev = malformed_args_event("tc_1", "list_shells", &raw, "no", None)
        .expect("a known tool yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { arguments, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs");
    };
    assert!(
        arguments.len() <= 2000 + 4,
        "cut to at most 2000 bytes at a char boundary: {}",
        arguments.len()
    );
    assert!(
        std::str::from_utf8(arguments.as_bytes()).is_ok(),
        "the cut arguments are valid UTF-8"
    );
    assert!(arguments.starts_with('\u{00e9}'), "cut from the start");
}

#[test]
fn tool_args_json_raw_under_limit_is_untouched() {
    let ev = malformed_args_event("tc_1", "list_shells", "{\"short\":", "no", None)
        .expect("a known tool yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { arguments, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs");
    };
    assert_eq!(arguments, "{\"short\":", "a short raw text is not trimmed");
}

#[test]
fn tool_args_json_cut_respects_char_boundary() {
    // "é" is 2 bytes: 1500 chars = 3000 bytes, which must cut at 2000 —
    // the largest char boundary at or below 2000 (an even byte index).
    let raw: String = "é".repeat(1500);
    let ev = malformed_args_event("tc_1", "list_shells", &raw, "no", None)
        .expect("a known tool yields an event");
    let AiEvent::Tool(PendingCall {
        kind: CallKind::InvalidArgs { arguments, .. },
        ..
    }) = ev
    else {
        panic!("expected InvalidArgs");
    };
    assert_eq!(
        arguments.len(),
        2000,
        "cut at the boundary at or below 2000"
    );
    assert_eq!(arguments.chars().count(), 1000, "a whole number of chars");
    assert!(
        std::str::from_utf8(arguments.as_bytes()).is_ok(),
        "the cut arguments are valid UTF-8"
    );
}

// --- Phase 05a: dynamic tools ----------------------------------------------

use super::super::dynamic::{DynamicTool, clean_schema};
use super::super::schema::{get_gemini_tool_definition, get_openai_tool_definition, render_openai};

/// A rendered tool's name, in either provider shape.
fn any_name(e: &Value) -> &str {
    e["name"]
        .as_str()
        .or_else(|| e["function"]["name"].as_str())
        .unwrap_or("")
}

/// The rendered `load_tools` description, in either provider shape.
fn load_tools_description(render: &Value) -> String {
    let load = render
        .as_array()
        .expect("render must be an array")
        .iter()
        .find(|e| any_name(e) == "load_tools")
        .expect("load_tools is always rendered");
    load["description"]
        .as_str()
        .or_else(|| load["function"]["description"].as_str())
        .expect("load_tools has a description")
        .to_string()
}

fn dyn_tool(name: &str, group: &str, always: bool) -> DynamicTool {
    DynamicTool {
        name: name.to_string(),
        description: format!("the {name} tool"),
        input_schema: json!({
            "$schema": "https://json-schema.org/draft/2020-12/schema",
            "type": "object",
            "properties": {
                "text": { "type": "string", "additionalProperties": false }
            }
        }),
        group: group.to_string(),
        always,
    }
}

#[test]
fn dynamic_tools_render_for_each_provider() {
    let sel = ToolSelection {
        loaded: vec!["mcp__srv__echo".to_string()],
        dynamic: vec![
            dyn_tool("mcp__srv__echo", "mcp:srv", false),
            dyn_tool("mcp__srv__ping", "mcp:srv", false),
            dyn_tool("mcp__srv__always", "mcp:srv", true),
        ],
        only: None,
    };
    for (provider, render) in [
        ("anthropic", get_tool_definition(&sel)),
        ("openai", get_openai_tool_definition(&sel)),
        ("gemini", get_gemini_tool_definition(&sel)),
    ] {
        let arr = render.as_array().expect("render must be an array");
        let has = |n: &str| arr.iter().any(|e| any_name(e) == n);
        assert!(has("mcp__srv__echo"), "{provider}: the loaded tool renders");
        assert!(
            !has("mcp__srv__ping"),
            "{provider}: a not-loaded tool stays hidden"
        );
        assert!(
            has("mcp__srv__always"),
            "{provider}: an always tool renders unloaded"
        );
    }

    let anthropic = get_tool_definition(&sel);
    let echo = anthropic
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "mcp__srv__echo")
        .unwrap();
    assert_eq!(echo["input_schema"]["type"], "object");
    assert!(echo["input_schema"]["properties"]["text"].is_object());
    assert!(echo.get("parameters").is_none());

    let openai = get_openai_tool_definition(&sel);
    let echo = openai
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["function"]["name"] == "mcp__srv__echo")
        .unwrap();
    assert_eq!(echo["type"], "function");
    assert_eq!(echo["function"]["parameters"]["type"], "object");

    let gemini = get_gemini_tool_definition(&sel);
    let echo = gemini
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["name"] == "mcp__srv__echo")
        .unwrap();
    assert_eq!(echo["parametersJsonSchema"]["type"], "object");
    assert!(echo.get("parameters").is_none());
}

#[test]
fn an_empty_selection_renders_exactly_the_static_tools() {
    let agents: Vec<String> = tools_in_group("agents")
        .iter()
        .map(|s| s.to_string())
        .collect();
    for loaded in [
        Vec::new(),
        agents,
        vec!["read_runbook".to_string(), "list_runbooks".to_string()],
    ] {
        let sel = ToolSelection {
            loaded: loaded.clone(),
            dynamic: Vec::new(),
            only: None,
        };
        let statics = select_tools(&loaded);
        assert_eq!(
            get_tool_definition(&sel),
            render_anthropic(&statics),
            "anthropic: an empty dynamic list renders the static path byte for byte"
        );
        assert_eq!(
            get_openai_tool_definition(&sel),
            render_openai(&statics),
            "openai: an empty dynamic list renders the static path byte for byte"
        );
        assert_eq!(
            get_gemini_tool_definition(&sel),
            render_gemini(&statics),
            "gemini: an empty dynamic list renders the static path byte for byte"
        );
    }
}

#[test]
fn clean_schema_fixes_the_top_level_only() {
    let cleaned = clean_schema(&json!({
        "$schema": "https://json-schema.org/draft/2020-12/schema",
        "type": "object",
        "properties": {
            "text": { "type": "string", "additionalProperties": false }
        }
    }));
    assert!(cleaned.get("$schema").is_none(), "$schema removed");
    assert_eq!(cleaned["type"], "object");
    assert_eq!(
        cleaned["properties"]["text"]["additionalProperties"],
        json!(false),
        "nested keywords left as they are"
    );

    let no_type = clean_schema(&json!({ "properties": {} }));
    assert_eq!(no_type["type"], "object", "missing type added");
    assert!(no_type["properties"].is_object());

    let no_properties = clean_schema(&json!({ "type": "object" }));
    assert!(
        no_properties["properties"].is_object(),
        "empty properties added"
    );

    let not_an_object = clean_schema(&json!(null));
    assert_eq!(not_an_object["type"], "object");
    assert!(not_an_object["properties"].is_object());
}

#[test]
fn the_catalog_lists_dynamic_groups() {
    let mut sel = ToolSelection {
        loaded: vec![],
        dynamic: vec![dyn_tool("mcp__srv__echo", "mcp:srv", false)],
        only: None,
    };

    for render in [
        get_tool_definition(&sel),
        get_openai_tool_definition(&sel),
        get_gemini_tool_definition(&sel),
    ] {
        let arr = render.as_array().unwrap();
        let load = arr
            .iter()
            .find(|e| e["name"] == "load_tools" || e["function"]["name"] == "load_tools")
            .unwrap();
        let desc = load["description"]
            .as_str()
            .or_else(|| load["function"]["description"].as_str())
            .unwrap();
        assert!(
            desc.contains("\n  - mcp:srv: mcp__srv__echo"),
            "catalog line appended for the non-always group; desc: {desc}"
        );
        // The tool itself is not rendered: it was not loaded.
        assert!(!arr.iter().any(|e| any_name(e) == "mcp__srv__echo"));
    }
    sel.dynamic = vec![dyn_tool("mcp__srv__echo", "mcp:srv", true)];
    for render in [
        get_tool_definition(&sel),
        get_openai_tool_definition(&sel),
        get_gemini_tool_definition(&sel),
    ] {
        let arr = render.as_array().unwrap();
        let load = arr
            .iter()
            .find(|e| e["name"] == "load_tools" || e["function"]["name"] == "load_tools")
            .unwrap();
        let desc = load["description"]
            .as_str()
            .or_else(|| load["function"]["description"].as_str())
            .unwrap();
        assert!(
            !desc.contains("mcp:srv"),
            "an always group needs no catalog line; desc: {desc}"
        );
        assert!(arr.iter().any(|e| e["name"] == "mcp__srv__echo" || e["function"]["name"] == "mcp__srv__echo"));
    }
}

#[test]
fn the_catalog_lists_loaded_tools_too() {
    let sel = ToolSelection {
        loaded: vec!["mcp__srv__echo".to_string()],
        dynamic: vec![
            dyn_tool("mcp__srv__echo", "mcp:srv", false),
            dyn_tool("mcp__srv__ping", "mcp:srv", false),
        ],
        only: None,
    };
    for (provider, render) in [
        ("anthropic", get_tool_definition(&sel)),
        ("openai", get_openai_tool_definition(&sel)),
        ("gemini", get_gemini_tool_definition(&sel)),
    ] {
        let desc = load_tools_description(&render);
        assert!(
            desc.contains("\n  - mcp:srv: mcp__srv__echo, mcp__srv__ping"),
            "{provider}: a group's line lists its loaded members too; desc: {desc}"
        );
    }
}

#[test]
fn an_mcp_summary_names_the_tool_and_cuts_multibyte_arguments_safely() {
    let call = PendingCall {
        id: "tc_1".to_string(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "mcp__srv__echo".to_string(),
            arguments: json!({ "t": "é".repeat(200) }),
        },
    };
    let full_len = format!("mcp__srv__echo {}", json!({ "t": "é".repeat(200) })).len();
    let summary = call.summary();
    assert!(summary.starts_with("mcp__srv__echo "), "{summary}");
    assert!(
        summary.len() < full_len,
        "the arguments were cut: {summary}"
    );
    assert!(
        summary.contains('é'),
        "the cut kept whole characters: {summary}"
    );
}

#[test]
fn an_mcp_name_dispatches_to_call_kind_mcp() {
    let ev = dispatch_tool_event("tc_1", "mcp__srv__echo", &json!({"text":"hi"}), None)
        .expect("an mcp__ name yields an event");
    let AiEvent::Tool(call) = ev else {
        panic!("expected a Tool event");
    };
    assert_eq!(call.id(), "tc_1");
    match &call.kind {
        CallKind::Mcp { name, arguments } => {
            assert_eq!(name, "mcp__srv__echo");
            assert_eq!(arguments, &json!({"text":"hi"}));
        }
        other => panic!("expected CallKind::Mcp, got {other:?}"),
    }
}

#[test]
fn a_non_mcp_unknown_name_still_dispatches_to_none() {
    assert!(dispatch_tool_event("tc_1", "not_a_tool", &json!({}), None).is_none());
}

#[test]
fn an_mcp_call_replays_its_real_name() {
    let call = PendingCall {
        id: "tc_1".to_string(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: "mcp__srv__echo".to_string(),
            arguments: json!({"text":"hi"}),
        },
    };
    let wire = call.to_tool_call();
    assert_eq!(wire.name, "mcp__srv__echo", "history replays the real name");
    assert_eq!(wire.arguments, "{\"text\":\"hi\"}");
    assert_eq!(call.tool_name(), "mcp_call", "budget and caps bucket name");
    assert_eq!(
        call.wire_name(),
        "mcp__srv__echo",
        "wire name is the real name"
    );
}

#[test]
fn a_static_call_keeps_tool_name_as_its_wire_name() {
    let call = PendingCall {
        id: "tc_2".to_string(),
        thought_signature: None,
        kind: CallKind::RunLog(RunLogCall::GetTurn {
            run_id: "r".to_string(),
            turn: 1,
        }),
    };
    assert_eq!(call.wire_name(), call.tool_name());
}

#[test]
fn agent_sandbox_reference_create_agent_carries_sandbox() {
    let args = json!({
        "name": "researcher",
        "description": "d",
        "prompt": "p",
        "sandbox": "web",
    });
    let Some(AiEvent::Tool(call)) = dispatch_tool_event("id1", "create_agent", &args, None) else {
        panic!("create_agent dispatches to AiEvent::Tool");
    };
    let CallKind::Artifact(ArtifactCall::CreateAgent(agent)) = &call.kind else {
        panic!(
            "create_agent parses to ArtifactCall::CreateAgent: {:?}",
            call.kind
        );
    };
    assert_eq!(agent.sandbox.as_deref(), Some("web"));
    let wire: serde_json::Value =
        serde_json::from_str(&call.to_tool_call().arguments).expect("wire arguments are JSON");
    assert_eq!(
        wire["sandbox"], "web",
        "the parameter goes back out on the wire"
    );

    let without = json!({"name": "researcher", "description": "d", "prompt": "p"});
    let Some(AiEvent::Tool(call)) = dispatch_tool_event("id2", "create_agent", &without, None)
    else {
        panic!("create_agent without sandbox dispatches");
    };
    let CallKind::Artifact(ArtifactCall::CreateAgent(agent)) = &call.kind else {
        panic!("create_agent parses to ArtifactCall::CreateAgent");
    };
    assert_eq!(
        agent.sandbox, None,
        "an omitted sandbox is the default profile"
    );
}

#[test]
fn run_sandbox_is_approval_gated() {
    assert!(
        APPROVAL_GATED_TOOLS.contains(&"run_sandbox"),
        "run_sandbox must be approval-gated: the user is asked on every call"
    );
    let def = TOOLS
        .iter()
        .find(|t| t.name == "run_sandbox")
        .expect("run_sandbox must exist in TOOLS");
    assert_eq!(
        def.deferred_group, None,
        "run_sandbox is core (deferred_group: None)"
    );
    assert_eq!(def.category, Category::Run);
}

/// Phase-06a: the config and sandbox tools are core — present in the default
/// render, and no tool carries the `config` or `sandboxes` group any more.
#[test]
fn config_and_sandbox_tools_are_core() {
    let names = rendered_names(&get_tool_definition(&ToolSelection::default()));
    for core_tool in [
        "find_config_keys",
        "set_config",
        "restart_daemon",
        "inspect_sandbox",
        "save_template",
    ] {
        assert!(
            names.contains(&core_tool.to_string()),
            "{core_tool} must be core (in the default render)"
        );
    }
    for t in TOOLS.iter() {
        assert_ne!(
            t.deferred_group,
            Some("config"),
            "{} must not be deferred under config",
            t.name
        );
        assert_ne!(
            t.deferred_group,
            Some("sandboxes"),
            "{} must not be deferred under sandboxes",
            t.name
        );
    }
}

/// Phase-06a: every deferred group has a "use when" line, every line names a
/// real group, and the catalog carries each group's line. The `load_tools`
/// description no longer calls the groups "rarely-used".
#[test]
fn every_deferred_group_says_when_to_use_it() {
    let groups: BTreeSet<&str> = TOOLS.iter().filter_map(|t| t.deferred_group).collect();
    assert!(!groups.is_empty(), "there are deferred groups to describe");
    for group in &groups {
        assert!(
            !tools_in_group(group).is_empty(),
            "group {group} has no members"
        );
        let line = format!("  - {group}: use ");
        let catalog = deferred_catalog_text();
        assert!(
            catalog.contains(&line),
            "deferred_catalog_text must carry a 'use when' line for group {group}: {catalog}"
        );
    }
    let rendered = get_tool_definition(&ToolSelection::default());
    let arr = rendered.as_array().unwrap();
    let load_tools = arr.iter().find(|e| e["name"] == "load_tools").unwrap();
    let desc = load_tools["description"].as_str().unwrap();
    assert!(
        !desc.contains("rarely"),
        "load_tools' description must not call the groups rarely-used: {desc}"
    );
    for group in &groups {
        assert!(
            desc.contains(group),
            "load_tools' description must name group {group}"
        );
    }
    // Every line in the table names a group that exists. The catalog is built
    // from TOOLS, so a stale entry never renders: check the table itself.
    for (group, _) in GROUP_USE_WHEN {
        assert!(
            groups.contains(group),
            "GROUP_USE_WHEN has a line for {group:?}, which no deferred tool carries"
        );
    }
}

/// The factory's role result tools reach the caller as MCP-shaped calls —
/// the role loop dispatches them itself — while any other unknown name is
/// still dropped.
#[test]
fn a_result_tool_call_reaches_the_caller() {
    for name in RESULT_TOOL_NAMES {
        let ev = dispatch_tool_event("tc_1", name, &json!({"outcome": "drafted"}), None)
            .unwrap_or_else(|| panic!("result tool {name} must reach the caller"));
        let AiEvent::Tool(call) = ev else {
            panic!("expected a Tool event for {name}, got {ev:?}");
        };
        match &call.kind {
            CallKind::Mcp { name: n, arguments } => {
                assert_eq!(n, name, "the call replays the result tool's own name");
                assert_eq!(
                    arguments,
                    &json!({"outcome": "drafted"}),
                    "{name}'s arguments"
                );
            }
            other => panic!("{name}: expected CallKind::Mcp, got {other:?}"),
        }
    }
    assert!(
        dispatch_tool_event("tc_1", "frobnicate", &json!({}), None).is_none(),
        "an unknown non-result name is still dropped"
    );
}

/// `only` narrows the render to exactly the named static tools (in `TOOLS`
/// order, no `load_tools`) plus the selection's dynamic tools, on every
/// provider; `only: None` keeps today's full render.
#[test]
fn only_renders_just_the_chosen_tools() {
    let sel = ToolSelection {
        loaded: Vec::new(),
        dynamic: vec![dyn_tool("mcp__srv__always", "mcp:srv", true)],
        only: Some(vec![
            "run_terminal_command".to_string(),
            "read_file".to_string(),
        ]),
    };
    let expected = ["read_file", "run_terminal_command", "mcp__srv__always"];
    for (provider, render) in [
        ("anthropic", get_tool_definition(&sel)),
        ("openai", get_openai_tool_definition(&sel)),
        ("gemini", get_gemini_tool_definition(&sel)),
    ] {
        let mut names: Vec<String> = render
            .as_array()
            .expect("render must be an array")
            .iter()
            .map(|e| {
                e.get("name")
                    .and_then(Value::as_str)
                    .or_else(|| {
                        e.get("function")
                            .and_then(|f| f.get("name"))
                            .and_then(Value::as_str)
                    })
                    .expect("every render entry carries a name")
                    .to_string()
            })
            .collect();
        names.sort();
        let mut sorted: Vec<&str> = expected.to_vec();
        sorted.sort_unstable();
        assert_eq!(
            names, sorted,
            "{provider}: only the chosen tools and the dynamic tool render"
        );
    }

    let wide = get_tool_definition(&ToolSelection::default());
    let wide_names = rendered_names(&wide);
    assert!(
        wide_names.contains(&"load_tools".to_string()),
        "the default render still carries load_tools"
    );
    assert!(
        wide_names.contains(&"list_shells".to_string()),
        "the default render still carries the core tools"
    );
}
