//! Tests for [`super::activate`]: substitutions and neutralisation, against
//! the same `substitute` production uses.

use std::path::Path;

use super::activate::{split_arguments, substitute};

fn dir() -> &'static Path {
    Path::new("/tmp/home/.daemoneye/skills/probe")
}

fn sub(body: &str, arguments: &str) -> String {
    substitute(body, dir(), arguments, &[], Some("sess-1")).body
}

fn named_skill(arguments: &[&str]) -> Vec<String> {
    arguments.iter().map(|s| s.to_string()).collect()
}

#[test]
fn substitutes_arguments_whole_and_indexed() {
    let body = "Deploy $ARGUMENTS then check $ARGUMENTS[1] and $0.\n";
    assert_eq!(
        sub(body, "alpha beta"),
        "Deploy alpha beta then check beta and alpha.\n"
    );
}

#[test]
fn substitutes_named_arguments_by_position() {
    let body = "region=$region zone=$zone\n";
    let named = named_skill(&["region", "zone"]);
    let result = substitute(body, dir(), "eu-west us-1", &named, Some("s"));
    assert_eq!(result.body, "region=eu-west zone=us-1\n");
}

#[test]
fn an_out_of_range_index_stays_literal() {
    // Out-of-range placeholders stay literal *and* count as unconsumed, so
    // the argument string lands in the appendix.
    assert_eq!(
        sub("cost $2 and $5\n", "one"),
        "cost $2 and $5\nARGUMENTS: one\n"
    );
    assert_eq!(
        sub("cost $ARGUMENTS[3]\n", "one"),
        "cost $ARGUMENTS[3]\nARGUMENTS: one\n"
    );
}

#[test]
fn a_missing_named_argument_is_empty() {
    let named = named_skill(&["region"]);
    let result = substitute("region=$region!\n", dir(), "", &named, Some("s"));
    assert_eq!(result.body, "region=!\n");
}

#[test]
fn quoted_arguments_group() {
    let indexed = split_arguments("\"hello world\" second");
    assert_eq!(indexed, vec!["hello world", "second"]);
    let named = named_skill(&["msg", "other"]);
    let result = substitute(
        "$0 / $msg / $other\n",
        dir(),
        "\"hello world\" second",
        &named,
        Some("s"),
    );
    assert_eq!(result.body, "hello world / hello world / second\n");
}

#[test]
fn escaped_placeholders_stay_literal() {
    // An escaped placeholder is not a consumption, so the argument string
    // still lands in the appendix — the body never took it.
    assert_eq!(
        sub("pay \\$1.00 for \\$ARGUMENTS\n", "tax"),
        "pay $1.00 for $ARGUMENTS\nARGUMENTS: tax\n"
    );
}

#[test]
fn unconsumed_arguments_are_appended() {
    assert_eq!(
        sub("Nothing here takes them.\n", "alpha beta"),
        "Nothing here takes them.\nARGUMENTS: alpha beta\n"
    );
}

#[test]
fn consumed_arguments_are_not_appended() {
    assert_eq!(sub("value $0\n", "alpha"), "value alpha\n");
}

#[test]
fn skill_dir_placeholders_are_the_absolute_directory() {
    let body = "run ${CLAUDE_SKILL_DIR}/run.sh from {baseDir}\n";
    assert_eq!(
        sub(body, ""),
        "run /tmp/home/.daemoneye/skills/probe/run.sh from /tmp/home/.daemoneye/skills/probe\n"
    );
}

#[test]
fn session_id_placeholder_is_the_session() {
    assert_eq!(sub("sid=${CLAUDE_SESSION_ID}\n", ""), "sid=sess-1\n");
}

#[test]
fn session_id_placeholder_is_empty_without_a_session() {
    let result = substitute("sid=[${CLAUDE_SESSION_ID}]\n", dir(), "", &[], None);
    assert_eq!(result.body, "sid=[]\n");
}

#[test]
fn the_session_id_does_not_consume_the_arguments() {
    let result = substitute(
        "sid=${CLAUDE_SESSION_ID}\n",
        dir(),
        "alpha",
        &[],
        Some("sess-1"),
    );
    assert_eq!(result.body, "sid=sess-1\nARGUMENTS: alpha\n");
}

#[test]
fn an_indented_bang_fence_closes_at_its_indented_fence() {
    let body = "  ```!\n  uname\n  ```\nafter $0\n";
    let result = substitute(body, dir(), "z", &[], Some("sess-1"));
    assert_eq!(result.body, "[not run: uname]\nafter z\n");
    assert!(result.commands_neutralised);
}

#[test]
fn inline_bang_commands_are_not_run() {
    let result = substitute("Run !`date` now\n", dir(), "", &[], None);
    assert_eq!(result.body, "Run [not run: date] now\n");
    assert!(result.commands_neutralised);
}

#[test]
fn fenced_bang_blocks_are_not_run() {
    let body = "before\n```!\nuname -a\ndf -h\n```\nafter\n";
    let result = substitute(body, dir(), "", &[], None);
    assert_eq!(result.body, "before\n[not run: uname -a; df -h]\nafter\n");
    assert!(result.commands_neutralised);
}

#[test]
fn a_bang_after_a_character_is_left_alone() {
    let body = "KEY=!`id`\n";
    let result = substitute(body, dir(), "", &[], None);
    assert_eq!(result.body, "KEY=!`id`\n");
    assert!(!result.commands_neutralised);
}

#[test]
fn substituted_text_is_not_rescanned() {
    // The argument's own `$1` and `` !`id` `` come out literally: the
    // substitution is one pass over the original body. $ARGUMENTS consumes.
    let result = substitute("echo $ARGUMENTS\n", dir(), "$1 !`id`", &[], None);
    assert_eq!(result.body, "echo $1 !`id`\n");
    assert!(!result.commands_neutralised);
}

#[test]
fn an_unclosed_bang_fence_neutralises_to_the_end() {
    let body = "before\n```!\nuname -a\n";
    let result = substitute(body, dir(), "", &[], None);
    assert_eq!(result.body, "before\n[not run: uname -a]\n");
}

#[test]
fn arguments_frontmatter_reads_a_list_or_a_string() {
    use crate::skills::readout::read_out;
    let value: serde_json::Value = serde_json::json!({
        "name": "probe",
        "description": "d",
        "arguments": ["region", "zone"]
    });
    let skill = read_out(value.as_object().unwrap(), "body $region\n", "probe");
    assert_eq!(skill.arguments, vec!["region", "zone"]);

    let value: serde_json::Value = serde_json::json!({
        "name": "probe",
        "description": "d",
        "arguments": "region zone"
    });
    let skill = read_out(value.as_object().unwrap(), "body\n", "probe");
    assert_eq!(skill.arguments, vec!["region", "zone"]);

    let value: serde_json::Value = serde_json::json!({
        "name": "probe",
        "description": "d",
        "arguments": 7
    });
    let skill = read_out(value.as_object().unwrap(), "body\n", "probe");
    assert!(skill.arguments.is_empty());
}
