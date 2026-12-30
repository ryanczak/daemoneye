//! Summary tests for every tool in `TOOLS`. Kept beside `dispatch_tests.rs`
//! (which sits at its hygiene test-line cap) so the summary coverage lands
//! here instead of growing that file.

use super::dispatch_tool_event;
use crate::ai::tools::defs::TOOLS;
use crate::ai::types::AiEvent;
use serde_json::json;

/// The one argument set per tool that dispatches — copied from
/// `dispatch_tests.rs`'s `minimal_args`, which is private to that module.
fn minimal_args_for(name: &str) -> serde_json::Value {
    match name {
        "run_terminal_command" => json!({"command": "echo hi"}),
        "schedule_command" => json!({"name": "job"}),
        "cancel_schedule" => json!({"id": "00000000-0000-0000-0000-000000000000"}),
        "delete_schedule" => json!({"id": "00000000-0000-0000-0000-000000000000"}),
        "write_script" => json!({"script_name": "s.sh", "content": "#!/bin/sh"}),
        "read_script" => json!({"script_name": "s.sh"}),
        "delete_script" => json!({"script_name": "s.sh"}),
        "read_file" => json!({"path": "/tmp/f"}),
        "edit_file" => json!({"path": "/tmp/f"}),
        "write_runbook" => json!({"name": "rb", "content": "# RB"}),
        "delete_runbook" => json!({"name": "rb"}),
        "read_runbook" => json!({"name": "rb"}),
        "read_kit" => json!({"name": "daemoneye"}),
        "write_kit" => json!({"name": "mykit", "content": "kind: mixin"}),
        "write_role" => json!({"name": "oncall", "content": "You are on call."}),
        "delete_role" => json!({"name": "oncall"}),
        "delete_kit" => json!({"name": "mykit"}),
        "run_log_tail" => json!({"run_id": "a1b2c3d4e5f60718", "limit": 5}),
        "run_log_search" => json!({"run_id": "a1b2c3d4e5f60718", "query": "q"}),
        "get_turn" => json!({"run_id": "a1b2c3d4e5f60718", "turn": 1}),
        "add_memory" => json!({"key": "k", "value": "v", "category": "knowledge"}),
        "update_memory" => json!({"key": "k", "category": "knowledge"}),
        "delete_memory" => json!({"key": "k", "category": "knowledge"}),
        "read_memory" => json!({"key": "k", "category": "knowledge"}),
        "list_memories" => json!({}),
        "search_repository" => json!({"query": "x", "kind": "all"}),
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
        "delete_agent" => json!({"name": "analyst"}),
        "await_agent_result" => json!({"job_id": "ghost-abc-123", "agent_name": "analyst"}),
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
        "read_shell_log" => {
            json!({"log": "s3-1788470000", "command_index": 0, "lines": 10, "filter": "."})
        }
        "load_tools" => json!({"groups": ["agents"]}),
        "factory_status" => json!({"project": "shop"}),
        "factory_setup" => json!({"directory": "/srv/shop"}),
        "factory_start" => json!({"project": "shop", "goal": "Sell"}),
        "activate_skill" => json!({"name": "probe"}),
        "install_skill" => json!({"source": "/tmp/skills/probe"}),
        "update_skill" | "remove_skill" => json!({"name": "probe"}),
        "write_skill" => json!({"name": "probe", "content": "body"}),
        "find_config_keys" => json!({"query": "webhook port"}),
        "explain_config_key" | "unset_config" => json!({"key": "webhook.port"}),
        "set_config_secret" => json!({"key": "models.default.api_key"}),
        "trial_sandbox" => json!({"target": "job:x", "kit_yaml": "k", "profile_toml": "p"}),
        "apply_sandbox_fit" => json!({"target": "job:x"}),
        "set_config" => json!({"key": "webhook.port", "value": "9501"}),
        "recall_context" => json!({"query": "shells", "scope": "chat"}),
        "update_schedule" => json!({"job_id": "…", "sandbox": "host"}),
        _ => json!({}),
    }
}

/// Tools with nothing to name: their `minimal_args` call summarises to an
/// empty string.
const NOTHING_TO_NAME: &[&str] = &[
    "list_schedules",
    "list_scripts",
    "list_runbooks",
    "list_kits",
    "list_agents",
    "list_roles",
    "list_skills",
    "list_sandboxes",
    "get_shell_context",
    "list_shell_logs",
    "open_shell",
    "restart_daemon",
];

/// Every tool with arguments has a subject: its `minimal_args` call's
/// summary is not empty. A write_script summary never carries the script's
/// content.
#[test]
fn every_tool_with_arguments_has_a_summary() {
    let mut checked = 0;
    for def in TOOLS {
        if NOTHING_TO_NAME.contains(&def.name) || def.name == "run_terminal_command" {
            continue;
        }
        let args = minimal_args_for(def.name);
        let Some(AiEvent::Tool(call)) = dispatch_tool_event("tc_s", def.name, &args, None) else {
            panic!("{}: the minimal arguments must dispatch", def.name);
        };
        let summary = call.summary();
        assert!(
            !summary.is_empty(),
            "{}: the minimal call must have a subject",
            def.name
        );
        checked += 1;
        if def.name == "write_script" {
            assert!(
                !summary.contains("#!/bin/sh"),
                "write_script's summary names the script, not its content: {summary:?}"
            );
        }
    }
    // `run_terminal_command` is routed by the chat and ghost loops, not
    // through `dispatch_tool_event`; its summary is pinned by
    // `pending.rs`'s `summary_foreground_names_the_shell_and_host_it_targets`.
    assert_eq!(
        checked,
        TOOLS.len() - NOTHING_TO_NAME.len() - 1,
        "every non-empty tool was checked: {checked}"
    );
}

/// The summary of one tool call built from its wire arguments.
fn summary_of(tool: &str, args: serde_json::Value) -> String {
    let Some(AiEvent::Tool(call)) = dispatch_tool_event("tc_s", tool, &args, None) else {
        panic!("{tool}: the arguments must dispatch: {args}");
    };
    call.summary()
}

/// The daemon reads `dest_path` for a copy only, so no other operation may
/// be announced with it: the summary names the file the call acts on.
#[test]
fn a_file_edit_summary_names_the_file_it_acts_on() {
    for operation in ["edit", "create", "delete"] {
        for dest in [None, Some(""), Some("/etc/other")] {
            let mut args = json!({"path": "/etc/real", "operation": operation});
            if let Some(dest) = dest {
                args["dest_path"] = json!(dest);
            }
            let summary = summary_of("edit_file", args);
            assert_eq!(
                summary,
                format!("{operation} /etc/real"),
                "{operation} with dest_path {dest:?}"
            );
        }
    }
    let copy = summary_of(
        "edit_file",
        json!({"path": "/etc/src", "operation": "copy", "dest_path": "/etc/dst"}),
    );
    assert!(
        copy.starts_with("copy ") && copy.contains("/etc/src") && copy.contains("/etc/dst"),
        "a copy names both files: {copy:?}"
    );
    let remote = summary_of(
        "edit_file",
        json!({"path": "/etc/real", "operation": "edit", "host": "bender"}),
    );
    assert!(
        remote.contains("/etc/real") && remote.contains("bender"),
        "a remote edit names the host: {remote:?}"
    );
}

#[test]
fn a_recall_summary_names_its_turn_range() {
    let recall = |args| summary_of("recall_context", args);
    let range = recall(json!({"turn_start": 3, "turn_end": 5}));
    assert!(range.contains('3') && range.contains('5'), "{range:?}");
    let until = recall(json!({"turn_end": 7}));
    assert!(until.contains('7'), "an end alone is named: {until:?}");
    assert_ne!(
        recall(json!({"turn_start": 5})),
        recall(json!({"turn_start": 5, "turn_end": 5})),
        "an open range reads more than one turn"
    );
    assert_eq!(
        recall(json!({"query": "", "turn_start": 3, "turn_end": 5})),
        range,
        "an empty query names nothing"
    );
    assert!(recall(json!({"query": "shells", "turn_end": 5})).contains("shells"));
}

/// The model asked for `shell: "new"` on plain commands because the tool
/// offered it. It is told what reuse keeps, and where a separate shell comes
/// from.
#[test]
fn the_command_tool_describes_reuse() {
    let tool = TOOLS
        .iter()
        .find(|t| t.name == "run_terminal_command")
        .expect("the command tool");
    let shell = tool
        .params
        .iter()
        .find(|p| p.name == "shell")
        .expect("the shell parameter");
    for text in [tool.description, shell.description] {
        assert!(!text.contains("\"new\""), "{text}");
        assert!(!text.contains("dedicated PTY shell on"), "{text}");
        assert!(text.contains("sudo authorization"), "{text}");
    }
    assert!(shell.description.contains("open_shell"));
}
