//! Tests for the chat's `/prompt`: the action parse, the list panel and the
//! active-role reset after a delete, plus the Tab-completion positions. Pure
//! decisions only — no terminal, no editor.

use super::{PromptAction, current_prompt_after_delete, prompt_action, prompt_list_body};
use crate::cli::completion;
use crate::config::RoleRow;
use crate::slash_commands::Complete;
use crate::test_home;

#[test]
fn prompt_action_reads_each_verb() {
    assert_eq!(prompt_action("list"), PromptAction::List);
    assert_eq!(prompt_action("show sre"), PromptAction::Show("sre".into()));
    assert_eq!(
        prompt_action("create ops"),
        PromptAction::Create("ops".into())
    );
    assert_eq!(prompt_action("edit ops"), PromptAction::Edit("ops".into()));
    assert_eq!(
        prompt_action("delete ops"),
        PromptAction::Delete {
            name: "ops".into(),
            yes: false
        }
    );
    assert_eq!(
        prompt_action("delete ops --yes"),
        PromptAction::Delete {
            name: "ops".into(),
            yes: true
        }
    );
    assert_eq!(prompt_action("diff"), PromptAction::Diff(None));
    assert_eq!(
        prompt_action("diff sre"),
        PromptAction::Diff(Some("sre".into()))
    );
}

#[test]
fn prompt_action_switches_on_a_role_name() {
    assert_eq!(prompt_action("sre"), PromptAction::Switch("sre".into()));
    assert_eq!(prompt_action("default"), PromptAction::Default);
    assert_eq!(prompt_action("none"), PromptAction::Default);
    assert_eq!(prompt_action(""), PromptAction::List);
}

#[test]
fn prompt_action_needs_a_name_where_one_is_required() {
    assert_eq!(
        prompt_action("show"),
        PromptAction::Usage("usage: /prompt show <name>")
    );
    assert_eq!(
        prompt_action("create"),
        PromptAction::Usage("usage: /prompt create <name>")
    );
    assert_eq!(
        prompt_action("edit"),
        PromptAction::Usage("usage: /prompt edit <name>")
    );
    assert_eq!(
        prompt_action("delete"),
        PromptAction::Usage("usage: /prompt delete <name> [--yes]")
    );
}

fn row(name: &str, built_in: bool, configured: bool) -> RoleRow {
    RoleRow {
        name: name.to_string(),
        built_in,
        state: None,
        configured,
        path: std::path::PathBuf::from(format!("/tmp/{name}.md")),
    }
}

#[test]
fn the_prompt_list_marks_the_active_role() {
    let rows = [
        row("daemoneye", true, true),
        row("ops", false, false),
        row("sre", true, false),
    ];
    let body = prompt_list_body(&rows, Some("ops"), "daemoneye");
    let marked: Vec<&str> = body
        .iter()
        .filter(|l| l.contains('●'))
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    assert_eq!(marked, ["ops"], "only the chat's active role is marked");

    let body = prompt_list_body(&rows, None, "daemoneye");
    let marked: Vec<&str> = body
        .iter()
        .filter(|l| l.contains('●'))
        .filter_map(|l| l.split_whitespace().nth(1))
        .collect();
    assert_eq!(
        marked,
        ["daemoneye"],
        "with no chat role, the configured one is marked"
    );
    assert!(
        body.last()
            .is_some_and(|l| l.contains("show · create · edit · delete · diff")),
        "the footer names the verbs: {body:?}"
    );
}

#[test]
fn deleting_the_active_role_returns_the_chat_to_the_configured_role() {
    assert_eq!(
        current_prompt_after_delete(Some("ops"), "ops", true),
        None,
        "a deleted active role sends the chat to the configured role"
    );
    assert_eq!(
        current_prompt_after_delete(Some("sre"), "ops", true),
        Some("sre".to_string()),
        "deleting another role leaves the chat's role alone"
    );
    assert_eq!(
        current_prompt_after_delete(Some("ops"), "ops", false),
        Some("ops".to_string()),
        "a refused delete leaves the chat's role alone"
    );
}

#[tokio::test]
async fn prompt_completion_offers_verbs_then_role_names() {
    let _home = test_home();
    std::fs::write(
        crate::config::prompts_dir().join("sre.md"),
        crate::config::builtin_role_of("sre").expect("sre ships"),
    )
    .expect("role file");
    std::fs::write(crate::config::prompts_dir().join("ops.md"), "ops role\n")
        .expect("custom role file");

    let (_, kind) = completion::position("/prompt ").expect("position 1");
    assert_eq!(kind, Complete::PromptVerb);
    let candidates = completion::candidates(kind).await;
    for verb in [
        "list", "show", "create", "edit", "delete", "diff", "default",
    ] {
        assert!(candidates.iter().any(|c| c == verb), "{verb} offered");
    }
    assert!(candidates.iter().any(|c| c == "ops"), "role names offered");

    let (_, kind) = completion::position("/prompt edit ").expect("position 2 after edit");
    assert_eq!(kind, Complete::Prompt);
    let candidates = completion::candidates(kind).await;
    assert!(candidates.iter().any(|c| c == "ops"));
    assert!(candidates.iter().any(|c| c == "default"));

    let (_, kind) = completion::position("/prompt sre ").expect("position 2 after a role");
    assert_eq!(kind, Complete::Nothing);
}
