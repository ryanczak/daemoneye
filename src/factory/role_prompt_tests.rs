use std::path::PathBuf;

use crate::agents::AgentConfig;
use crate::factory::role_prompt::{RolePlace, role_system_prompt, role_tool_names};
use crate::factory::roles::Role;
use crate::ipc::tool_policy::ToolPolicy;

fn place(role: Role, root: &str, protected: &[&str]) -> RolePlace {
    RolePlace {
        role,
        root: PathBuf::from(root),
        docs_root: "docs/dev".to_string(),
        protected: protected.iter().map(|p| p.to_string()).collect(),
        max_turns: 24,
    }
}

#[test]
fn each_role_gets_its_tools() {
    assert_eq!(
        role_tool_names(Role::Architect, None),
        [
            "read_file".to_string(),
            "edit_file".to_string(),
            "run_terminal_command".to_string(),
        ]
    );
    assert_eq!(
        role_tool_names(Role::Reviewer, None),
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
        role_tool_names(Role::Reviewer, Some(&deny)),
        ["read_file".to_string()]
    );

    let allow = ToolPolicy {
        allow: Some(vec!["read_file".to_string(), "edit_file".to_string()]),
        deny: None,
    };
    assert_eq!(
        role_tool_names(Role::Reviewer, Some(&allow)),
        ["read_file".to_string()]
    );
}

#[test]
fn the_system_prompt_has_its_three_parts_in_order() {
    let agent = "You write the docs.\n";
    let prompt = role_system_prompt(agent, &place(Role::Architect, "/repo", &[]));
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

    let from_empty = role_system_prompt("  \n", &place(Role::Architect, "/repo", &[]));
    assert!(
        from_empty.starts_with(rules.lines().next().expect("factory.md has a line")),
        "an empty agent prompt leaves no leading blank line"
    );

    assert_eq!(
        prompt,
        role_system_prompt(agent, &place(Role::Architect, "/repo", &[]))
    );
}

#[test]
fn the_step_section_names_the_place() {
    let root = "/tmp/checkouts/M54-factory";
    let protected = ["docs/dev/STANDARDS.md", "docs/dev/WORKFLOW.md"];
    let architect = role_system_prompt("a", &place(Role::Architect, root, &protected));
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

    let reviewer = role_system_prompt("r", &place(Role::Reviewer, root, &protected));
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

    for (cfg, role, text, other) in [
        (&architect, Role::Architect, architect_text, "submit_review"),
        (&reviewer, Role::Reviewer, reviewer_text, "submit_phase_doc"),
    ] {
        let full = role_tool_names(role, None);
        let got = role_tool_names(role, cfg.tools.as_ref());
        assert_eq!(got, full, "{} gets its whole tool list", cfg.name);
        if let Some(policy) = &cfg.tools
            && let Some(allow) = &policy.allow
        {
            for name in allow {
                assert!(
                    full.iter().any(|t| t == name),
                    "{name} is in {}'s allow but is not one of {role:?}'s tools",
                    cfg.name
                );
            }
        }
        assert!(
            cfg.prompt.contains(match role {
                Role::Architect => "submit_phase_doc",
                Role::Reviewer => "submit_review",
            }),
            "{}'s prompt names its own result tool",
            cfg.name
        );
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
}

#[test]
fn one_blank_line_separates_the_parts() {
    for role in [Role::Architect, Role::Reviewer] {
        let prompt = role_system_prompt("The agent.\n", &place(role, "/repo", &["a.md"]));
        assert!(!prompt.contains("\n\n\n"), "{role:?}: two blank lines");
        assert!(
            prompt.contains("\n\n## This step"),
            "{role:?}: no blank line"
        );
    }
}

#[test]
fn each_seeded_factory_agent_lists_its_tools() {
    for (role, text) in [
        (
            Role::Architect,
            include_str!("../../assets/agents/factory-architect/config.toml"),
        ),
        (
            Role::Reviewer,
            include_str!("../../assets/agents/factory-reviewer/config.toml"),
        ),
    ] {
        let agent: AgentConfig = toml::from_str(text).expect("the agent parses");
        let allow = agent.tools.and_then(|policy| policy.allow);
        assert_eq!(allow, Some(role_tool_names(role, None)), "{}", agent.name);
    }
}
