//! Unit tests for the agent-config merge (`super::merge`). The merge is
//! pure: a literal current text plus the given fields in, a candidate text
//! plus the changed-field names out.

use super::*;

const WITH_COMMENTS: &str = "\
# SRE specialist
name = \"sre\"
description = \"Runs SRE work\"
# the role prompt below
prompt = \"You are an SRE.\"
model = \"haiku\"
memory_namespace = \"sre\"
read_namespaces = [\"global\"]
skills = [\"k8s\"]
";

#[test]
fn merge_keeps_omitted_fields_and_comments() {
    let given = MergeFields {
        description: None,
        prompt: None,
        model: Some(Some("sonnet".to_string())),
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: None,
    };
    let (candidate, changed) = merge(WITH_COMMENTS, &given).expect("merge succeeds");
    assert_eq!(changed, vec!["model"], "only model changed");

    let parsed: crate::agents::AgentConfig =
        toml::from_str(&candidate).expect("candidate parses as an AgentConfig");
    assert_eq!(parsed.model.as_deref(), Some("sonnet"));
    assert_eq!(parsed.description, "Runs SRE work");
    assert_eq!(parsed.prompt, "You are an SRE.");
    assert_eq!(parsed.read_namespaces, vec!["global"]);
    assert_eq!(parsed.skills, vec!["k8s"]);
    assert!(
        candidate.contains("# the role prompt below"),
        "the comment line survives: {candidate}"
    );
    assert!(
        candidate.contains("# SRE specialist"),
        "the header comment survives: {candidate}"
    );
    assert!(
        candidate.find("name = \"sre\"").unwrap() < candidate.find("model = ").unwrap(),
        "key order is preserved: {candidate}"
    );
}

#[test]
fn merge_reports_changed_fields() {
    let given = MergeFields {
        description: Some("New description".to_string()),
        prompt: Some("New prompt".to_string()),
        model: None,
        sandbox: None,
        memory_namespace: Some("other".to_string()),
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: None,
    };
    let (candidate, changed) = merge(WITH_COMMENTS, &given).expect("merge succeeds");
    assert_eq!(changed, vec!["description", "prompt", "memory_namespace"]);
    let parsed: crate::agents::AgentConfig = toml::from_str(&candidate).expect("candidate parses");
    assert_eq!(parsed.description, "New description");
    assert_eq!(parsed.prompt, "New prompt");
    assert_eq!(parsed.memory_namespace, "other");
}

#[test]
fn merge_with_identical_values_changes_nothing() {
    let given = MergeFields {
        description: Some("Runs SRE work".to_string()),
        prompt: Some("You are an SRE.".to_string()),
        model: Some(Some("haiku".to_string())),
        sandbox: None,
        memory_namespace: Some("sre".to_string()),
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: Some(vec!["global".to_string()]),
        skills: Some(vec!["k8s".to_string()]),
        tools_allow: None,
        tools_deny: None,
    };
    let (candidate, changed) = merge(WITH_COMMENTS, &given).expect("merge succeeds");
    assert!(changed.is_empty(), "no field changed: {changed:?}");
    assert_eq!(candidate, WITH_COMMENTS, "the text is byte-for-byte");
}

#[test]
fn empty_string_clears_model() {
    let given = MergeFields {
        description: None,
        prompt: None,
        model: Some(Some(String::new())),
        sandbox: Some(Some("web".to_string())),
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: None,
    };
    let (candidate, changed) = merge(WITH_COMMENTS, &given).expect("merge succeeds");
    assert_eq!(changed, vec!["model", "sandbox"]);
    let parsed: crate::agents::AgentConfig = toml::from_str(&candidate).expect("candidate parses");
    assert_eq!(parsed.model, None, "model is cleared");
    assert_eq!(parsed.sandbox.as_deref(), Some("web"));
    assert!(
        !candidate.contains("model ="),
        "the key is removed: {candidate}"
    );
    assert!(candidate.contains("sandbox = \"web\""));
}

#[test]
fn tools_deny_empty_removes_the_policy() {
    let current = WITH_COMMENTS.to_string() + "\n[tools]\nallow = [\"read_file\"]\n";
    let given = MergeFields {
        description: None,
        prompt: None,
        model: None,
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: Some(vec![]),
    };
    let (candidate, changed) = merge(&current, &given).expect("merge succeeds");
    assert_eq!(changed, vec!["tools_deny"]);
    let parsed: crate::agents::AgentConfig = toml::from_str(&candidate).expect("candidate parses");
    assert_eq!(parsed.tools, None, "the agent is unrestricted again");
    assert!(
        !candidate.contains("[tools]"),
        "the table is gone: {candidate}"
    );
}

#[test]
fn tools_allow_and_deny_together_refused() {
    let given = MergeFields {
        description: None,
        prompt: None,
        model: None,
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: Some(vec!["read_file".to_string()]),
        tools_deny: Some(vec!["send_input".to_string()]),
    };
    let error = merge(WITH_COMMENTS, &given).expect_err("both lists are refused");
    assert!(
        format!("{error}").contains("tools_allow"),
        "the refusal names the conflict: {error}"
    );
}

#[test]
fn tools_allow_empty_refused() {
    let given = MergeFields {
        description: None,
        prompt: None,
        model: None,
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: Some(vec![]),
        tools_deny: None,
    };
    let error = merge(WITH_COMMENTS, &given).expect_err("an empty allow is refused");
    assert!(
        format!("{error}").contains("tools_allow"),
        "the refusal names the argument: {error}"
    );
}

#[test]
fn merge_replaces_whole_tools_table_with_deny_list() {
    let current = WITH_COMMENTS.to_string() + "\n[tools]\nallow = [\"a\"]\n";
    let given = MergeFields {
        description: None,
        prompt: None,
        model: None,
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: Some(vec!["send_input".to_string(), "open_shell".to_string()]),
    };
    let (candidate, changed) = merge(&current, &given).expect("merge succeeds");
    assert_eq!(changed, vec!["tools_deny"]);
    let parsed: crate::agents::AgentConfig = toml::from_str(&candidate).expect("candidate parses");
    let tools = parsed.tools.expect("the policy is set");
    assert_eq!(tools.allow, None);
    assert_eq!(
        tools.deny.as_deref(),
        Some(vec!["send_input".to_string(), "open_shell".to_string()].as_slice())
    );
    assert!(
        !candidate.contains("allow"),
        "the old allow list is gone: {candidate}"
    );
}

#[test]
fn merge_adds_missing_keys() {
    let given = MergeFields {
        description: None,
        prompt: None,
        model: None,
        sandbox: Some(Some("web".to_string())),
        memory_namespace: None,
        max_turns: Some(7),
        auto_approve_read_only: Some(true),
        auto_approve_scripts: Some(vec!["check.sh".to_string()]),
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: None,
    };
    let (candidate, changed) = merge(WITH_COMMENTS, &given).expect("merge succeeds");
    assert_eq!(
        changed,
        vec![
            "sandbox",
            "max_turns",
            "auto_approve_read_only",
            "auto_approve_scripts"
        ]
    );
    let parsed: crate::agents::AgentConfig = toml::from_str(&candidate).expect("candidate parses");
    assert_eq!(parsed.sandbox.as_deref(), Some("web"));
    assert_eq!(parsed.max_turns, Some(7));
    assert!(parsed.auto_approve_read_only);
    assert_eq!(parsed.auto_approve_scripts, vec!["check.sh"]);
}

#[test]
fn merge_refuses_a_text_that_does_not_parse() {
    let given = MergeFields {
        description: Some("d".to_string()),
        prompt: None,
        model: None,
        sandbox: None,
        memory_namespace: None,
        max_turns: None,
        auto_approve_read_only: None,
        auto_approve_scripts: None,
        read_namespaces: None,
        skills: None,
        tools_allow: None,
        tools_deny: None,
    };
    let error =
        merge("name = \"x\"\nbogus", &given).expect_err("a non-TOML current text is refused");
    assert!(
        format!("{error}").contains("does not parse"),
        "the refusal says the text does not parse: {error}"
    );
}
