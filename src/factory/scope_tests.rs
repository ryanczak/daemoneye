use super::*;
use serde_json::json;

#[test]
fn a_goal_is_kept_masked_and_bounded() {
    assert_eq!(
        tidy_goal("  a login\n\u{1b}page \n").expect("kept"),
        "a login\npage"
    );
    for empty in ["", " \n ", "\u{7}"] {
        assert!(tidy_goal(empty).expect_err("empty").contains("empty"));
    }
    let secret = "sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789";
    let kept = tidy_goal(&format!("use the key {secret}")).expect("kept");
    assert!(!kept.contains(secret), "{kept}");
    assert!(tidy_goal(&"é".repeat(MAX_GOAL)).is_ok());
    let long = tidy_goal(&"é".repeat(MAX_GOAL + 1)).expect_err("too long");
    assert!(long.contains("4001"), "{long}");
}

#[test]
fn a_milestone_is_named_after_its_goal() {
    let taken = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let name = |goal, names: &[&str]| milestone_name(goal, &taken(names));
    assert_eq!(
        name("Add a login page, please, soon", &[]),
        "M1-add-a-login-page-please"
    );
    let there = ["M2-chat", "M10", "M9-x", "README.md", "Mx", "notes-M40"];
    assert_eq!(name("Go", &there), "M11-go");
    assert_eq!(name("日本語", &[]), "M1-goal");
    assert_eq!(name("../../etc/passwd", &[]), "M1-etc-passwd");
    let long = "word".repeat(30);
    assert_eq!(name(&long, &[]), "M1-goal", "a word is never cut");
    assert_eq!(name("a", &["M4294967295"]), "M4294967295-a");
}

#[test]
fn the_brief_has_the_goal_the_place_and_the_note() {
    let brief = ScopeBrief {
        goal: "a login page".into(),
        milestone_dir: "docs/dev/milestones/M1-a-login-page".into(),
        note: None,
        continues: false,
    };
    let first = scope_brief(&brief);
    assert!(
        first.starts_with("## The person's goal\n\na login page\n"),
        "{first}"
    );
    assert!(
        first.contains("`docs/dev/milestones/M1-a-login-page/README.md`"),
        "{first}"
    );
    assert!(
        !first.contains("note") && !first.contains("messages above"),
        "{first}"
    );
    let again = scope_brief(&ScopeBrief {
        note: Some("smaller".into()),
        continues: true,
        ..brief
    });
    assert!(again.contains("undone: smaller\n"), "{again}");
    assert!(again.contains("messages above"), "{again}");
}

#[test]
fn a_plan_is_written_or_blocked() {
    let parse = |args| parse_milestone_result(&args);
    assert_eq!(
        parse(json!({"outcome": "written"})),
        Ok(ArchitectResult::Scoped)
    );
    assert_eq!(
        parse(json!({"outcome": "blocked", "blocker": "no"})),
        Ok(ArchitectResult::Blocked {
            blocker: "no".into()
        })
    );
    for refused in [
        json!({"outcome": "written", "blocker": "no"}),
        json!({"outcome": "blocked"}),
        json!({"outcome": "blocked", "blocker": " "}),
        json!({"outcome": "drafted"}),
        json!({"outcome": "written", "path": "x"}),
    ] {
        assert!(parse(refused.clone()).is_err(), "{refused}");
    }
}

#[test]
fn a_control_character_does_not_hide_a_secret_in_a_goal() {
    let kept =
        tidy_goal("use sk-\u{1b}ant-api03-abcdefghijklmnopqrstuvwxyz0123456789").expect("kept");
    assert!(!kept.contains("0123456789"), "{kept}");
    assert_eq!(tidy_goal("a\tpage").expect("kept"), "a page");
}
