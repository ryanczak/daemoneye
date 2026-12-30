//! The artifact-mutation event table: every `Category::Write` tool names the
//! event its call leaves in the event log, or carries a one-line exemption.
//! A new Write tool without a row fails `every_write_tool_names_its_event`.

use crate::ai::tools::TOOLS;
use crate::ai::tools::schema::Category;

struct Row {
    tools: &'static [&'static str],
    /// The event names the tool(s) log on success. `None` = exempt.
    events: Option<&'static [&'static str]>,
    /// One-line reason, required when `events` is `None`.
    exemption: Option<&'static str>,
}

const TABLE: &[Row] = &[
    Row {
        tools: &[
            "schedule_command",
            "update_schedule",
            "cancel_schedule",
            "delete_schedule",
        ],
        events: Some(&[
            "job_scheduled",
            "schedule_updated",
            "job_canceled",
            "job_deleted",
        ]),
        exemption: None,
    },
    Row {
        tools: &["write_script", "delete_script"],
        events: Some(&["script_write", "script_delete"]),
        exemption: None,
    },
    Row {
        tools: &["edit_file"],
        events: Some(&["file_edit", "file_create", "file_delete", "file_copy"]),
        exemption: None,
    },
    Row {
        tools: &["write_runbook", "delete_runbook"],
        events: Some(&["runbook_write", "runbook_delete"]),
        exemption: None,
    },
    Row {
        tools: &["write_kit", "delete_kit"],
        events: Some(&["kit_write", "kit_delete"]),
        exemption: None,
    },
    Row {
        tools: &["write_role", "delete_role"],
        events: Some(&["role_write"]),
        exemption: None,
    },
    Row {
        tools: &["add_memory", "update_memory", "delete_memory"],
        events: Some(&["memory_write"]),
        exemption: None,
    },
    Row {
        tools: &["create_agent", "delete_agent"],
        events: Some(&["agent_write", "agent_delete"]),
        exemption: None,
    },
    Row {
        tools: &["set_config", "unset_config"],
        events: Some(&["config_edit"]),
        exemption: None,
    },
    Row {
        tools: &["set_config_secret"],
        events: Some(&["config_secret_set"]),
        exemption: None,
    },
    Row {
        tools: &[
            "install_skill",
            "update_skill",
            "remove_skill",
            "write_skill",
        ],
        events: Some(&[
            "skill_install",
            "skill_update",
            "skill_remove",
            "skill_write",
        ]),
        exemption: None,
    },
    Row {
        tools: &["apply_sandbox_fit"],
        events: Some(&["fit_apply"]),
        exemption: None,
    },
    Row {
        tools: &["factory_setup"],
        events: Some(&["factory_setup"]),
        exemption: None,
    },
    Row {
        tools: &["restart_daemon"],
        events: None,
        exemption: Some(
            "writes no artifact; the restart itself logs daemon_restart / \
             daemon_restart_refused in daemon::restart",
        ),
    },
    Row {
        tools: &["publish_port", "unpublish_port"],
        events: None,
        exemption: Some(
            "changes a sandbox's runtime ports through sbx; nothing under \
             ~/.daemoneye changes, so there is no artifact event to log",
        ),
    },
    Row {
        tools: &["save_template"],
        events: None,
        exemption: Some(
            "saves an sbx template image from a sandbox; nothing under \
             ~/.daemoneye changes, so there is no artifact event to log",
        ),
    },
    Row {
        tools: &["stop_sandbox", "remove_sandbox"],
        events: None,
        exemption: Some(
            "stops or removes an sbx sandbox through sbx; nothing under \
             ~/.daemoneye changes, so there is no artifact event to log",
        ),
    },
];

#[test]
fn every_write_tool_names_its_event() {
    let write_tools: Vec<&str> = TOOLS
        .iter()
        .filter(|t| t.category == Category::Write)
        .map(|t| t.name)
        .collect();

    let mut table_tools: Vec<&str> = Vec::new();
    for row in TABLE {
        assert!(
            row.events.is_some() != row.exemption.is_some(),
            "row {:?} must name events or give an exemption, not both or neither",
            row.tools
        );
        table_tools.extend_from_slice(row.tools);
    }
    table_tools.sort_unstable();
    table_tools.dedup();

    let mut sorted_write_tools = write_tools.clone();
    sorted_write_tools.sort_unstable();

    let missing: Vec<&str> = sorted_write_tools
        .iter()
        .filter(|t| !table_tools.contains(t))
        .copied()
        .collect();
    assert!(
        missing.is_empty(),
        "Category::Write tools with no table row (add one): {missing:?}"
    );
    let extra: Vec<&str> = table_tools
        .iter()
        .filter(|t| !sorted_write_tools.contains(t))
        .copied()
        .collect();
    assert!(
        extra.is_empty(),
        "table rows naming tools that are not Category::Write (drop them): {extra:?}"
    );
    assert_eq!(table_tools.len(), sorted_write_tools.len());
}

#[test]
fn every_event_row_names_at_least_one_event() {
    for row in TABLE {
        if let Some(events) = row.events {
            assert!(
                !events.is_empty(),
                "row {:?} has an empty event list",
                row.tools
            );
        }
    }
}
