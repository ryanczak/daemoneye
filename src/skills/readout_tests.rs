//! Readout tests: the `Skill` fields built from the parsed mapping.

use crate::skills::load::parse_skill;
use crate::skills::parse::Strictness;

#[test]
fn tags_come_from_a_top_level_list_too() {
    let text = "---\nname: x\ndescription: d\ntags: [a, b]\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    let skill = skill.expect("a skill");
    assert_eq!(skill.tags, vec!["a", "b"]);
}

#[test]
fn user_invocable_defaults_to_true_and_can_be_turned_off() {
    let text = "---\nname: x\ndescription: d\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert!(skill.expect("a skill").user_invocable);

    let text = "---\nname: x\ndescription: d\nuser-invocable: false\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert!(!skill.expect("a skill").user_invocable);
}

#[test]
fn disable_model_invocation_accepts_a_string_true() {
    let text = "---\nname: x\ndescription: d\ndisable-model-invocation: \"true\"\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert!(!skill.expect("a skill").model_invocable);
}

#[test]
fn any_bins_groups_are_kept_separately() {
    let text = "---\nname: x\ndescription: d\nmetadata:\n  { \"openclaw\": { \"requires\": { \"anyBins\": [[\"rg\", \"ag\"], [\"fd\", \"find\"]], \"bins\": [\"jq\"] } } }\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    let skill = skill.expect("a skill");
    assert_eq!(skill.requirements.bins, vec!["jq"]);
    assert_eq!(
        skill.requirements.any_bins,
        vec![vec!["rg", "ag"], vec!["fd", "find"]]
    );
}

#[test]
fn primary_env_is_deduplicated_against_requires_env() {
    let text = "---\nname: x\ndescription: d\nmetadata:\n  { \"openclaw\": { \"requires\": { \"env\": [\"GEMINI_API_KEY\"] }, \"primaryEnv\": \"GEMINI_API_KEY\" } }\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert_eq!(
        skill.expect("a skill").requirements.env,
        vec!["GEMINI_API_KEY"]
    );
}

#[test]
fn openclaw_beats_the_legacy_names() {
    let text = "---\nname: x\ndescription: d\nmetadata:\n  { \"openclaw\": { \"requires\": { \"bins\": [\"uv\"] } }, \"clawdbot\": { \"requires\": { \"bins\": [\"rg\"] } } }\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert_eq!(skill.expect("a skill").requirements.bins, vec!["uv"]);
}

#[test]
fn platforms_and_openclaw_os_merge_without_duplicates() {
    let text = "---\nname: x\ndescription: d\nplatforms: [macos, linux]\nmetadata:\n  { \"openclaw\": { \"os\": [\"darwin\", \"linux\"] } }\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    assert_eq!(
        skill.expect("a skill").requirements.os,
        vec!["macos", "linux"]
    );
}

#[test]
fn the_ignored_list_is_sorted() {
    let text = "---\nname: x\ndescription: d\nshell: bash\nallowed-tools: Read\nmetadata:\n  hermes:\n    category: devops\n    toolsets: [t]\n---\nBody.\n";
    let (skill, _) = parse_skill("x", text, Strictness::Load);
    let skill = skill.expect("a skill");
    assert_eq!(
        skill.ignored,
        vec![
            "allowed-tools".to_string(),
            "metadata.hermes.category".to_string(),
            "metadata.hermes.toolsets".to_string(),
            "shell".to_string(),
        ]
    );
}
