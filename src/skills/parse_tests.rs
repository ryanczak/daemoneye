//! Parse tests: fences, sizes, YAML retries, CRLF and BOM handling.

use crate::config::diagnostic::Severity;
use crate::skills::load::parse_skill;
use crate::skills::parse::{Strictness, parse_yaml, split};

/// anthropics/skills `skills/pdf/SKILL.md` frontmatter (fetched 2026-12-07).
const PDF_FRONTMATTER: &str = "\
---
name: pdf
description: Use this skill whenever the user wants to do anything with PDF files. If the user mentions a .pdf file or asks to produce one, use this skill.
license: Complete terms in LICENSE.txt
---";

const PDF_BODY: &str = "Body text.\n";

fn pdf_text() -> String {
    format!("{PDF_FRONTMATTER}\n{PDF_BODY}")
}

/// Hermes frontmatter with nested maps, lists and required env vars.
const HERMES_FRONTMATTER: &str = "\
---
name: my-skill
description: Brief description of what this skill does
version: 1.0.0
platforms: [macos, linux]
metadata:
  hermes:
    tags: [python, automation]
    category: devops
    requires_toolsets: [terminal]
    config:
      - key: my.setting
        default: \"value\"
required_environment_variables:
  - name: TENOR_API_KEY
    prompt: Tenor API key
    required_for: full functionality
---";

/// OpenClaw frontmatter with `metadata` as one inline JSON-style map.
const OPENCLAW_FRONTMATTER: &str = "\
---
name: gemini-image
description: Generate images with Gemini.
metadata:
  { \"openclaw\": { \"requires\": { \"bins\": [\"uv\"], \"env\": [\"GEMINI_API_KEY\"], \"config\": [\"browser.enabled\"] },
      \"primaryEnv\": \"GEMINI_API_KEY\", \"os\": [\"darwin\", \"linux\"] } }
---";

/// Claude Code plugin-skill frontmatter.
const CLAUDE_CODE_FRONTMATTER: &str = "\
---
name: dispatch
description: >
  Dispatch a phase to the local-LLM executor via execute_phase. Use after
  /rexymcp:architect has drafted a phase doc and the user is ready to run it.
model: sonnet
argument-hint: \"<phase>\"
allowed-tools: Read, Bash(*)
disable-model-invocation: true
---";

#[test]
fn parses_the_standard_fields() {
    let (skill, diagnostics) = parse_skill("pdf", &pdf_text(), Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.name, "pdf");
    assert_eq!(
        skill.description,
        "Use this skill whenever the user wants to do anything with PDF files. If the user mentions a .pdf file or asks to produce one, use this skill."
    );
    assert_eq!(
        skill.license.as_deref(),
        Some("Complete terms in LICENSE.txt")
    );
    assert_eq!(skill.body, PDF_BODY);
}

#[test]
fn folded_description_is_read_and_trimmed() {
    let text = format!("{CLAUDE_CODE_FRONTMATTER}\nBody.\n");
    let (skill, diagnostics) = parse_skill("dispatch", &text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(
        skill.description,
        "Dispatch a phase to the local-LLM executor via execute_phase. Use after /rexymcp:architect has drafted a phase doc and the user is ready to run it."
    );
}

#[test]
fn nested_hermes_metadata_loads() {
    let text = format!("{HERMES_FRONTMATTER}\nBody.\n");
    let (skill, diagnostics) = parse_skill("my-skill", &text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.version.as_deref(), Some("1.0.0"));
    assert_eq!(skill.tags, vec!["python", "automation"]);
    assert!(
        skill
            .ignored
            .contains(&"metadata.hermes.category".to_string())
    );
    assert!(
        skill
            .ignored
            .contains(&"metadata.hermes.requires_toolsets".to_string())
    );
    assert!(
        skill
            .ignored
            .contains(&"metadata.hermes.config".to_string())
    );
    assert!(!skill.ignored.iter().any(|k| k == "metadata.hermes.tags"));
    assert_eq!(skill.requirements.os, vec!["macos", "linux"]);
    assert_eq!(skill.requirements.env, vec!["TENOR_API_KEY"]);
}

#[test]
fn inline_openclaw_metadata_loads() {
    let text = format!("{OPENCLAW_FRONTMATTER}\nBody.\n");
    let (skill, diagnostics) = parse_skill("gemini-image", &text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.requirements.bins, vec!["uv"]);
    assert_eq!(skill.requirements.env, vec!["GEMINI_API_KEY"]);
    assert_eq!(skill.requirements.os, vec!["macos", "linux"]);
    assert!(
        skill
            .ignored
            .contains(&"metadata.openclaw.requires.config".to_string())
    );
}

#[test]
fn clawdbot_metadata_is_read_when_openclaw_is_absent() {
    let text = "---\nname: x\ndescription: d\nmetadata:\n  { \"clawdbot\": { \"requires\": { \"bins\": [\"rg\"] }, \"os\": [\"win32\"] } }\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.requirements.bins, vec!["rg"]);
    assert_eq!(skill.requirements.os, vec!["windows"]);
}

#[test]
fn metadata_as_a_json_string_is_read() {
    let text = "---\nname: x\ndescription: d\nmetadata: '{ \"clawdis\": { \"requires\": { \"env\": [\"KEY\"] } } }'\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.requirements.env, vec!["KEY"]);
}

#[test]
fn claude_code_fields_are_listed_as_ignored() {
    let text = format!("{CLAUDE_CODE_FRONTMATTER}\nBody.\n");
    let (skill, diagnostics) = parse_skill("dispatch", &text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert!(!skill.model_invocable);
    assert!(skill.ignored.contains(&"allowed-tools".to_string()));
    assert!(skill.ignored.contains(&"model".to_string()));
    assert_eq!(skill.argument_hint.as_deref(), Some("<phase>"));
}

#[test]
fn unknown_keys_are_not_diagnostics() {
    let text = "---\nname: x\ndescription: d\nemoji: fire\ncustom-thing: [1, 2]\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Install);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    assert!(skill.is_some());
}

#[test]
fn unquoted_colon_loads_on_retry_with_a_warning() {
    let text = "---\nname: x\ndescription: Use when: things happen\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    let skill = skill.expect("a skill after the lenient retry");
    assert_eq!(skill.description, "Use when: things happen");
    assert!(
        diagnostics.iter().any(|d| d.severity == Severity::Warning),
        "expected a Warning, got {diagnostics:?}"
    );

    let (skill, install_diagnostics) = parse_skill("x", text, Strictness::Install);
    assert!(skill.is_none(), "Install strictness must refuse the repair");
    assert!(
        install_diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error),
        "expected an Error, got {install_diagnostics:?}"
    );
}

#[test]
fn missing_description_is_skipped() {
    let text = "---\nname: x\nlicense: MIT\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(skill.is_none());
    assert!(
        diagnostics
            .iter()
            .any(|d| d.severity == Severity::Error && d.path.to_string() == "description")
    );
}

#[test]
fn unparseable_frontmatter_is_skipped() {
    let text = "---\nname: [unclosed\n  bad: : :\n---\nBody.\n";
    let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
    assert!(skill.is_none());
    assert!(diagnostics.iter().any(|d| d.severity == Severity::Error));
}

#[test]
fn missing_frontmatter_is_skipped() {
    let (skill, diagnostics) = parse_skill("x", "just a body, no fences\n", Strictness::Load);
    assert!(skill.is_none());
    assert!(diagnostics.iter().any(|d| d.severity == Severity::Error));
}

#[test]
fn oversized_frontmatter_is_skipped() {
    let big = "x".repeat(70 * 1024);
    let text = format!("---\nname: x\ndescription: {big}\n---\nBody.\n");
    let (skill, diagnostics) = parse_skill("x", &text, Strictness::Load);
    assert!(skill.is_none());
    assert!(diagnostics.iter().any(|d| d.severity == Severity::Error));
}

#[test]
fn crlf_and_bom_are_accepted() {
    let text = "\u{feff}---\r\nname: x\r\ndescription: d\r\n---\r\nBody.\r\n".to_string();
    let (skill, diagnostics) = parse_skill("x", &text, Strictness::Load);
    assert!(
        diagnostics.is_empty(),
        "unexpected diagnostics: {diagnostics:?}"
    );
    let skill = skill.expect("a skill");
    assert_eq!(skill.name, "x");
    assert_eq!(skill.description, "d");
    assert_eq!(skill.body, "Body.\r\n");
}

#[test]
fn a_bare_fence_is_skipped_not_a_panic() {
    for text in ["---", "---\n---"] {
        let (skill, diagnostics) = parse_skill("x", text, Strictness::Load);
        assert!(skill.is_none(), "{text:?}: expected no skill");
        assert!(
            diagnostics.iter().any(|d| d.severity == Severity::Error),
            "{text:?}: expected an Error, got {diagnostics:?}"
        );
    }
}

#[test]
fn crlf_closing_fence_is_not_in_the_frontmatter() {
    let lf = "---\nname: x\ndescription: d\n---\nBody.\n";
    let crlf = "---\r\nname: x\r\ndescription: d\r\n---\r\nBody.\r\n";
    let (lf_skill, _) = parse_skill("x", lf, Strictness::Load);
    let (crlf_skill, crlf_diagnostics) = parse_skill("x", crlf, Strictness::Load);
    assert!(
        crlf_diagnostics.is_empty(),
        "unexpected diagnostics: {crlf_diagnostics:?}"
    );
    let lf_skill = lf_skill.expect("LF skill");
    let crlf_skill = crlf_skill.expect("CRLF skill");
    assert_eq!(lf_skill.name, crlf_skill.name);
    assert_eq!(lf_skill.description, crlf_skill.description);

    let split = split(crlf).expect("a split");
    assert!(
        !split.frontmatter.ends_with('-'),
        "frontmatter ends in a fence fragment: {:?}",
        split.frontmatter
    );
    assert_eq!(split.frontmatter, "name: x\r\ndescription: d");
}

#[test]
fn split_frontmatter_body_boundaries() {
    let parts = split("---\r\nname: x\r\n---\r\nbody").expect("a split");
    assert_eq!(parts.frontmatter, "name: x");
    assert_eq!(parts.body, "body");

    assert!(split("---").is_err(), "a bare opener has no closing fence");
    let empty = split("---\n---").expect("empty frontmatter splits cleanly");
    assert_eq!(empty.frontmatter, "");
    assert_eq!(empty.body, "");
}

#[test]
fn parse_yaml_retry_is_reported() {
    let (value, repaired) = parse_yaml("description: Use when: things happen").expect("a parse");
    assert!(repaired);
    assert_eq!(
        value.get("description").and_then(|v| v.as_str()),
        Some("Use when: things happen")
    );

    let (_, repaired) = parse_yaml("name: x").expect("a parse");
    assert!(!repaired);

    assert!(parse_yaml("a: [unclosed").is_err());
}

#[test]
fn diagnostics_name_the_file() {
    let (skill, diagnostics) = parse_skill("my-dir", "no fences", Strictness::Load);
    assert!(skill.is_none());
    assert!(diagnostics.iter().all(|d| d.file == "my-dir/SKILL.md"));
}
