use std::path::PathBuf;

use crate::agents::AgentConfig;
use crate::factory::role_prompt::{RolePlace, role_system_prompt, role_tool_names};
use crate::factory::roles::Task;
use crate::ipc::tool_policy::ToolPolicy;

fn place(task: Task, root: &str, protected: &[&str]) -> RolePlace {
    RolePlace {
        task,
        root: PathBuf::from(root),
        docs_root: "docs/dev".to_string(),
        manifests: vec!["Cargo.toml".into()],
        protected: protected.iter().map(|p| p.to_string()).collect(),
        sandboxed: false,
        max_turns: 24,
    }
}

#[test]
fn each_role_gets_its_tools() {
    assert_eq!(
        role_tool_names(Task::Draft, None),
        [
            "read_file".to_string(),
            "edit_file".to_string(),
            "run_terminal_command".to_string(),
        ]
    );
    assert_eq!(
        role_tool_names(Task::Review, None),
        ["read_file".to_string(), "run_terminal_command".to_string()]
    );
}

#[test]
fn a_policy_only_narrows_the_tools() {
    let deny = ToolPolicy {
        allow: None,
        deny: Some(vec!["run_terminal_command".to_string()]),
    };
    assert_eq!(
        role_tool_names(Task::Review, Some(&deny)),
        ["read_file".to_string()]
    );

    let allow = ToolPolicy {
        allow: Some(vec!["read_file".to_string(), "edit_file".to_string()]),
        deny: None,
    };
    assert_eq!(
        role_tool_names(Task::Review, Some(&allow)),
        ["read_file".to_string()]
    );
}

#[test]
fn the_system_prompt_has_its_three_parts_in_order() {
    let agent = "You write the docs.\n";
    let prompt = role_system_prompt(agent, &place(Task::Draft, "/repo", &[]));
    let rules = include_str!("../../assets/prompts/factory.md");

    let agent_end = prompt
        .find(agent.trim())
        .expect("the agent prompt is in it");
    let rules_start = prompt.find(rules.lines().next().expect("factory.md has a line"));
    let step_start = prompt
        .find("## This step")
        .expect("the step section is in it");
    assert!(agent_end < rules_start.expect("factory.md's first line is in it"));
    assert!(rules_start.expect("rules before the step section") < step_start);

    let from_empty = role_system_prompt("  \n", &place(Task::Draft, "/repo", &[]));
    assert!(
        from_empty.starts_with(rules.lines().next().expect("factory.md has a line")),
        "an empty agent prompt leaves no leading blank line"
    );

    assert_eq!(
        prompt,
        role_system_prompt(agent, &place(Task::Draft, "/repo", &[]))
    );
}

#[test]
fn the_step_section_names_the_place() {
    let root = "/tmp/checkouts/M54-factory";
    let protected = ["docs/dev/STANDARDS.md", "docs/dev/WORKFLOW.md"];
    let architect = role_system_prompt("a", &place(Task::Draft, root, &protected));
    let section = architect
        .split_once("## This step")
        .expect("the step section is in it")
        .1;
    assert!(
        section.contains(root),
        "the checkout path is in the section"
    );
    assert!(
        section.contains("docs/dev"),
        "the docs root is in the section"
    );
    assert!(section.contains("24"), "the turn budget is in the section");
    for p in protected {
        assert!(
            section.contains(p),
            "the protected path {p} is in the section"
        );
    }
    let allowed = "already allows such a change";
    assert!(section.contains(allowed), "{section}");
    let takeover = role_system_prompt("a", &place(Task::Takeover, root, &protected));
    assert!(takeover.contains(allowed) && !takeover.contains("The executor makes it"));

    let reviewer = role_system_prompt("r", &place(Task::Review, root, &protected));
    let section = reviewer
        .split_once("## This step")
        .expect("the step section is in it")
        .1;
    for p in protected {
        assert!(!section.contains(p), "the reviewer is not told about {p}");
    }
    assert!(
        section.contains("changes no file"),
        "the reviewer is told the step changes no file"
    );
}

#[test]
fn the_seeded_factory_agents_match_their_roles() {
    let architect_text = include_str!("../../assets/agents/factory-architect/config.toml");
    let reviewer_text = include_str!("../../assets/agents/factory-reviewer/config.toml");
    let architect: AgentConfig =
        toml::from_str(architect_text).expect("the factory-architect config parses");
    let reviewer: AgentConfig =
        toml::from_str(reviewer_text).expect("the factory-reviewer config parses");

    for (cfg, task, text, other) in [
        (&architect, Task::Draft, architect_text, "submit_review"),
        (&reviewer, Task::Review, reviewer_text, "submit_phase_doc"),
    ] {
        let full = role_tool_names(task, None);
        let got = role_tool_names(task, cfg.tools.as_ref());
        assert_eq!(got, full, "{} gets its whole tool list", cfg.name);
        if let Some(policy) = &cfg.tools
            && let Some(allow) = &policy.allow
        {
            for name in allow {
                assert!(
                    full.iter().any(|t| t == name),
                    "{name} is in {}'s allow but is not one of {task:?}'s tools",
                    cfg.name
                );
            }
        }
        assert!(
            !cfg.prompt.contains(other),
            "{}'s prompt does not name the other role's result tool",
            cfg.name
        );
        assert!(
            text.len() < 3500,
            "{}'s config is under 3,500 bytes: {}",
            cfg.name,
            text.len()
        );
    }

    assert_eq!(architect.model.as_deref(), Some("opus"));
    assert_eq!(reviewer.model.as_deref(), Some("openai"));

    let rules = include_str!("../../assets/prompts/factory.md");
    assert!(
        rules.len() < 5000,
        "factory.md is under 5,000 bytes: {}",
        rules.len()
    );
    let most = crate::factory::role_tools::MAX_TIMEOUT_SECS;
    assert!(
        rules.contains(&format!("up to {most}.")),
        "the limit: {most}"
    );
}

#[test]
fn one_blank_line_separates_the_parts() {
    for task in [
        Task::Draft,
        Task::Escalate,
        Task::Takeover,
        Task::Execute,
        Task::Review,
    ] {
        let prompt = role_system_prompt("The agent.\n", &place(task, "/repo", &["a.md"]));
        assert!(!prompt.contains("\n\n\n"), "{task:?}: two blank lines");
        assert!(
            prompt.contains("\n\n## This step"),
            "{task:?}: no blank line"
        );
    }
}

#[test]
fn each_seeded_factory_agent_lists_its_tools() {
    for (task, text) in [
        (
            Task::Draft,
            include_str!("../../assets/agents/factory-architect/config.toml"),
        ),
        (
            Task::Execute,
            include_str!("../../assets/agents/factory-executor/config.toml"),
        ),
        (
            Task::Review,
            include_str!("../../assets/agents/factory-reviewer/config.toml"),
        ),
    ] {
        let agent: AgentConfig = toml::from_str(text).expect("the agent parses");
        let allow = agent.tools.and_then(|policy| policy.allow);
        assert_eq!(allow, Some(role_tool_names(task, None)), "{}", agent.name);
    }
}

/// The architect's one agent prompt serves three tasks, so it forbids none of
/// them, and the last section says which one the step is.
#[test]
fn each_architect_step_is_told_its_own_rule() {
    let agent: AgentConfig = toml::from_str(include_str!(
        "../../assets/agents/factory-architect/config.toml"
    ))
    .expect("the agent parses");
    assert!(!agent.prompt.contains("no product code"));
    assert!(!agent.prompt.contains("submit_"));
    let docs_only = "`edit_file` writes only under the docs root.";
    let anywhere = "`edit_file` writes anywhere in the checkout.";
    let manifest = "a dependency manifest (Cargo.toml) waits for a person";
    for (task, tool, has, hasnt) in [
        (
            Task::Scope,
            "submit_milestone",
            vec![docs_only, "no product code", "no phase doc"],
            vec![anywhere, manifest],
        ),
        (
            Task::Draft,
            "submit_phase_doc",
            vec![docs_only, "no product code"],
            vec![anywhere, manifest],
        ),
        (
            Task::Escalate,
            "submit_escalation",
            vec![docs_only, "no product code", "`take_over`"],
            vec![anywhere, manifest],
        ),
        (
            Task::Takeover,
            "submit_takeover",
            vec![anywhere, manifest, "you write product code"],
            vec![docs_only, "no product code"],
        ),
    ] {
        let prompt = role_system_prompt(&agent.prompt, &place(task, "/repo", &["a.md"]));
        assert!(prompt.contains(&format!("ends with `{tool}`")), "{task:?}");
        assert!(prompt.contains("submit `blocked` naming it"), "{task:?}");
        assert_eq!(
            role_tool_names(task, None),
            role_tool_names(Task::Draft, None)
        );
        for part in has {
            assert!(prompt.contains(part), "{task:?}: {part}");
        }
        for part in hasnt {
            assert!(!prompt.contains(part), "{task:?}: {part}");
        }
    }
}

#[test]
fn the_executor_is_told_its_own_rule() {
    let agent: AgentConfig = toml::from_str(include_str!(
        "../../assets/agents/factory-executor/config.toml"
    ))
    .expect("the agent parses");
    assert_eq!(agent.name, Task::Execute.agent_name());
    let prompt = role_system_prompt(&agent.prompt, &place(Task::Execute, "/repo", &["a.md"]));
    for part in [
        "several tool calls in one reply",
        "ends with `submit_work`",
        "`edit_file` writes anywhere in the checkout.",
        "a dependency manifest (Cargo.toml) waits for a person",
        "submit `blocked` naming it",
        "do not run `git commit`",
    ] {
        assert!(prompt.contains(part), "{part}");
    }
    for part in ["only under the docs root", "The executor makes"] {
        assert!(!prompt.contains(part), "{part}");
    }
}

#[test]
fn a_sandboxed_step_is_told_where_its_commands_run() {
    let mut place = place(Task::Review, "/x", &[]);
    assert!(!role_system_prompt("", &place).contains("run in a sandbox"));
    place.sandboxed = true;
    let prompt = role_system_prompt("", &place);
    assert!(prompt.contains("- Your commands run in a sandbox, in another checkout"));
    // Only a step that writes code keeps what a command changes, and each is told.
    for (task, kept) in [
        (Task::Scope, false),
        (Task::Draft, false),
        (Task::Escalate, false),
        (Task::Takeover, true),
        (Task::Execute, true),
    ] {
        place.task = task;
        let prompt = role_system_prompt("", &place);
        assert!(prompt.contains("in a checkout that has your edits"));
        assert_eq!(prompt.contains("comes back when it ends"), kept, "{task:?}");
        assert_eq!(prompt.contains("is dropped"), !kept, "{task:?}");
    }
}
