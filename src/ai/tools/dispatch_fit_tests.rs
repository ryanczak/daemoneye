//! Parse tests for the fit tools' dispatch arms. Kept beside
//! `dispatch_tests.rs` (which sits at its hygiene test-line cap) so each
//! fit parse case lands here instead of growing that file.

use super::*;
use crate::ai::types::AiEvent;
use serde_json::json;

/// `trial_sandbox` takes a target, the kit's yaml and the profile's toml,
/// all three required.
#[test]
fn trial_sandbox_parses_its_arguments() {
    let ev = dispatch_tool_event(
        "tc_1",
        "trial_sandbox",
        &json!({
            "target": "job:3f2a9c1e",
            "kit_yaml": "kind: mixin\n",
            "profile_toml": "kit = \"fit-job-3f2a9c1e\"\n",
        }),
        None,
    );
    let Some(AiEvent::Tool(call)) = ev else {
        panic!("expected a Tool event");
    };
    assert_eq!(call.tool_name(), "trial_sandbox");
    assert!(
        matches!(
            &call.kind,
            CallKind::TrialSandbox { target, kit_yaml, profile_toml }
                if target == "job:3f2a9c1e"
                    && kit_yaml == "kind: mixin\n"
                    && profile_toml == "kit = \"fit-job-3f2a9c1e\"\n"
        ),
        "the three fields parse: {:?}",
        call.kind
    );

    let missing = dispatch_tool_event(
        "tc_2",
        "trial_sandbox",
        &json!({"target": "job:3f2a9c1e", "kit_yaml": "kind: mixin\n"}),
        None,
    );
    assert!(missing.is_none(), "profile_toml is required");

    let wire = call.to_tool_call();
    let back = serde_json::from_str::<serde_json::Value>(&wire.arguments).expect("arguments");
    assert_eq!(back["target"], "job:3f2a9c1e");
    assert_eq!(back["kit_yaml"], "kind: mixin\n");
    assert_eq!(back["profile_toml"], "kit = \"fit-job-3f2a9c1e\"\n");
}

/// `apply_sandbox_fit` takes a target and nothing else.
#[test]
fn apply_sandbox_fit_parses_its_target() {
    let ev = dispatch_tool_event(
        "tc_1",
        "apply_sandbox_fit",
        &json!({"target": "job:3f2a9c1e"}),
        None,
    );
    let Some(AiEvent::Tool(call)) = ev else {
        panic!("expected a Tool event");
    };
    assert_eq!(call.tool_name(), "apply_sandbox_fit");
    assert!(
        matches!(
            &call.kind,
            CallKind::ApplySandboxFit { target } if target == "job:3f2a9c1e"
        ),
        "the target parses: {:?}",
        call.kind
    );

    let missing = dispatch_tool_event("tc_2", "apply_sandbox_fit", &json!({}), None);
    assert!(missing.is_none(), "target is required");

    let wire = call.to_tool_call();
    let back = serde_json::from_str::<serde_json::Value>(&wire.arguments).expect("arguments");
    assert_eq!(back["target"], "job:3f2a9c1e");
}
