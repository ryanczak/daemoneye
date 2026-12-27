//! Tests for `src/factory/roles.rs`.

use crate::factory::ledger::{ParkGate, ReviewVerdict};
use crate::factory::roles::{
    ArchitectBrief, ArchitectResult, Finding, PhaseLine, REVIEW_DIFF_CAP, ReviewResult,
    ReviewerBrief, Role, Severity, architect_brief, architect_outcome, parse_architect_result,
    parse_review_result, result_tools, review_log_entry, review_outcome, reviewer_brief,
};

fn drafted(path: &str, phase_id: &str) -> serde_json::Value {
    serde_json::json!({
        "outcome": "drafted",
        "path": path,
        "phase_id": phase_id,
    })
}

fn review(severity: &str, verdict: &str) -> serde_json::Value {
    serde_json::json!({
        "verdict": verdict,
        "summary": "looked at it",
        "findings": [{"file": "src/a.rs", "summary": "fix this", "severity": severity}],
        "checks_run": ["cargo test"],
    })
}

#[test]
fn result_tools_give_each_role_its_own_submit_tool() {
    let architect = result_tools(Role::Architect);
    assert_eq!(architect.len(), 1, "the architect gets one tool");
    assert_eq!(
        architect[0].name, "submit_phase_doc",
        "the architect's tool"
    );
    assert!(architect[0].always, "the architect's tool always renders");
    let schema = &architect[0].input_schema;
    assert_eq!(
        schema["required"],
        serde_json::json!(["outcome"]),
        "the architect schema's required list"
    );
    assert_eq!(
        schema["additionalProperties"],
        serde_json::json!(false),
        "no unknown fields"
    );

    let reviewer = result_tools(Role::Reviewer);
    assert_eq!(reviewer.len(), 1, "the reviewer gets one tool");
    assert_eq!(reviewer[0].name, "submit_review", "the reviewer's tool");
    assert!(reviewer[0].always, "the reviewer's tool always renders");
    let schema = &reviewer[0].input_schema;
    assert_eq!(
        schema["required"],
        serde_json::json!(["verdict", "summary", "findings", "checks_run"]),
        "the reviewer schema's required list"
    );
}

#[test]
fn a_drafted_result_must_name_a_doc_inside_the_milestone() {
    const DIR: &str = "docs/dev/milestones/M2-chat";
    let ok = parse_architect_result(
        &drafted("docs/dev/milestones/M2-chat/phase-01-a.md", "01"),
        DIR,
    );
    assert_eq!(
        ok,
        Ok(ArchitectResult::Drafted {
            path: "docs/dev/milestones/M2-chat/phase-01-a.md".into(),
            phase_id: "01".into(),
        }),
        "a doc directly inside the milestone"
    );

    let refusals = [
        ("/abs/phase-01.md", "absolute path"),
        (
            "docs/dev/milestones/M2-chat/../phase-01.md",
            "`..` component",
        ),
        ("docs/dev/STANDARDS.md", "outside the milestone"),
        ("docs/dev/milestones/M2-chat-old/x.md", "sibling directory"),
        (
            "docs/dev/milestones/M2-chat/sub/x.md",
            "nested below the milestone",
        ),
        ("docs/dev/milestones/M2-chat/phase-01.txt", "not a .md file"),
        (
            "docs/dev/milestones/M2-chat/README.md",
            "the milestone README",
        ),
    ];
    for (path, why) in refusals {
        let err = parse_architect_result(&drafted(path, "01"), DIR)
            .expect_err(&format!("`{path}` refused: {why}"));
        assert!(err.contains("path"), "{why}: error names `path`: {err:?}");
    }

    for (args, why) in [
        (
            serde_json::json!({"outcome": "drafted", "path": "docs/dev/milestones/M2-chat/phase-01.md"}),
            "missing phase_id",
        ),
        (
            drafted("docs/dev/milestones/M2-chat/phase-01.md", "Phase 1"),
            "bad phase_id",
        ),
    ] {
        let err = parse_architect_result(&args, DIR).expect_err(why);
        assert!(
            err.contains("phase_id"),
            "{why}: error names `phase_id`: {err:?}"
        );
    }
}

#[test]
fn architect_outcomes_map_to_the_ledger() {
    let drafted = parse_architect_result(
        &drafted("docs/dev/milestones/M2-chat/phase-01.md", "01"),
        "docs/dev/milestones/M2-chat",
    )
    .expect("drafted");
    assert_eq!(
        architect_outcome(&drafted),
        crate::factory::ledger::OutcomeResult::Drafted {
            phase_id: "01".into(),
            doc: "docs/dev/milestones/M2-chat/phase-01.md".into(),
        },
        "drafted maps to Drafted"
    );
    assert_eq!(
        architect_outcome(&ArchitectResult::MilestoneComplete),
        crate::factory::ledger::OutcomeResult::MilestoneComplete,
        "milestone_complete maps to MilestoneComplete"
    );
    let blocked = ArchitectResult::Blocked {
        blocker: "the ledger has no park".into(),
    };
    assert_eq!(
        architect_outcome(&blocked),
        crate::factory::ledger::OutcomeResult::Park {
            gate: ParkGate::Blocker,
            detail: "the ledger has no park".into(),
        },
        "blocked maps to Park with the Blocker gate"
    );

    let err = parse_architect_result(
        &serde_json::json!({"outcome": "blocked", "blocker": "  "}),
        "docs/dev/milestones/M2-chat",
    )
    .expect_err("a blank blocker is refused");
    assert!(err.contains("blocker"), "error names `blocker`: {err:?}");

    let err = parse_architect_result(
        &serde_json::json!({"outcome": "milestone_complete", "path": "docs/dev/milestones/M2-chat/phase-01.md"}),
        "docs/dev/milestones/M2-chat",
    )
    .expect_err("milestone_complete with a path");
    assert!(err.contains("path"), "error names `path`: {err:?}");

    let err = parse_architect_result(
        &serde_json::json!({"outcome": "blocked", "blocker": "stuck", "ready": true}),
        "docs/dev/milestones/M2-chat",
    )
    .expect_err("an unknown field is refused");
    assert!(err.contains("ready"), "error names `ready`: {err:?}");
}

#[test]
fn a_bounce_needs_a_finding() {
    let err = parse_review_result(&review("nit", "bounced")).expect_err("bounced with only a nit");
    assert!(err.contains("finding"), "error mentions findings: {err:?}");
    let err = parse_review_result(&serde_json::json!({
        "verdict": "bounced",
        "summary": "looked at it",
        "findings": [],
        "checks_run": ["cargo test"],
    }))
    .expect_err("bounced with no findings");
    assert!(err.contains("finding"), "error mentions findings: {err:?}");

    let err = parse_review_result(&review("major", "approved")).expect_err("approved with a major");
    assert!(err.contains("approved"), "error names the verdict: {err:?}");
    let err = parse_review_result(&review("critical", "bounced"))
        .expect_err("severity critical does not exist");
    assert!(
        err.contains("severity") || err.contains("nit"),
        "error names the bad severity: {err:?}"
    );
    let err = parse_review_result(&serde_json::json!({
        "verdict": "approved",
        "summary": "looked at it",
        "findings": [],
        "checks_run": [],
    }))
    .expect_err("empty checks_run");
    assert!(
        err.contains("checks_run"),
        "error names `checks_run`: {err:?}"
    );

    let clean = serde_json::json!({
        "verdict": "approved",
        "summary": "looked at it",
        "findings": [],
        "checks_run": ["cargo test"],
    });
    let result = parse_review_result(&clean).expect("approved with no findings");
    assert_eq!(
        review_outcome(&result, Some("abc123".into())),
        crate::factory::ledger::OutcomeResult::Reviewed {
            verdict: ReviewVerdict::Approved,
            commit: Some("abc123".into()),
        },
        "approved maps to Reviewed with the commit"
    );
}

#[test]
fn the_review_log_entry_reads_as_markdown() {
    let result = ReviewResult {
        verdict: ReviewVerdict::Bounced,
        summary: "the doc needs work".into(),
        findings: vec![
            Finding {
                file: "src/a.rs".into(),
                line: Some(12),
                summary: "fix this\nand that\u{1b}".into(),
                severity: Severity::Major,
            },
            Finding {
                file: "src/\u{7}b\n.rs".into(),
                line: None,
                summary: "no line here".into(),
                severity: Severity::Minor,
            },
        ],
        checks_run: vec!["cargo test".into(), "cargo clippy".into()],
    };
    let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 27).expect("a valid date");
    let entry = review_log_entry(&result, date, "gpt-6.2-sol");
    assert!(entry.starts_with('\n'), "the entry starts with a newline");
    assert!(
        entry.contains("### Review — 2026-12-27 (factory reviewer, gpt-6.2-sol)"),
        "the heading: {entry:?}"
    );
    assert!(entry.contains("- **Verdict:** bounced"), "the verdict line");
    assert!(entry.contains("**major**"), "the severity");
    assert!(entry.contains("`src/a.rs:12`"), "the located finding");
    assert!(entry.contains("- cargo test"), "the first check");
    assert!(entry.contains("- cargo clippy"), "the second check");
    assert!(!entry.contains('\u{1b}'), "no control characters survive");
    assert!(!entry.contains('\u{7}'), "a finding's file is stripped too");
    assert!(
        entry.contains("`src/b .rs`"),
        "a finding's file stays on one line"
    );
    let line_count = entry.lines().count();
    let finding_lines = entry
        .lines()
        .filter(|l| l.starts_with("- **major**") || l.starts_with("- **minor**"))
        .count();
    assert_eq!(finding_lines, 2, "each finding is one line: {entry:?}");
    assert!(entry.ends_with('\n'), "the entry ends with a newline");
    assert_eq!(entry.lines().count(), line_count, "stable");
}

#[test]
fn the_reviewer_brief_never_carries_a_transcript() {
    // 'é' is two bytes: starting it one byte before the cap puts the cap
    // inside it.
    let big_diff = "x".repeat(REVIEW_DIFF_CAP - 1) + &"é".repeat(1_000) + &"y".repeat(100_000);
    assert!(
        !big_diff.is_char_boundary(REVIEW_DIFF_CAP),
        "the cap falls inside a character"
    );
    let brief = ReviewerBrief {
        phase_doc: "# Phase 01".into(),
        commit: "abc123".into(),
        diff: big_diff.clone(),
        gates: "build: pass".into(),
    };
    let text = reviewer_brief(&brief);
    let len = text.len();
    assert!(len < 210_000, "the brief is under 210_000 bytes, got {len}");
    let dropped = big_diff.len() - (REVIEW_DIFF_CAP - 1);
    assert!(
        text.contains(&format!("[diff cut: {dropped} more bytes not shown]")),
        "the marker counts every byte not shown"
    );
    assert!(text.contains("# Phase 01"), "the phase doc section");
    assert!(text.contains("abc123"), "the commit");
    assert!(text.contains("build: pass"), "the gates");

    let order = [
        "## Phase doc",
        "## Commit",
        "## Gate results (run by the driver)",
        "## Diff",
        "## Your task",
    ];
    let positions: Vec<usize> = order
        .iter()
        .map(|h| text.find(h).unwrap_or_else(|| panic!("missing {h}")))
        .collect();
    let mut sorted = positions.clone();
    sorted.sort_unstable();
    assert_eq!(positions, sorted, "the sections come in order: {order:?}");
}

#[test]
fn the_architect_brief_carries_the_note_and_the_phases() {
    let brief = ArchitectBrief {
        milestone_dir: "docs/dev/milestones/M2-chat".into(),
        readme: "# M2".into(),
        phases: vec![
            PhaseLine {
                phase_id: "01".into(),
                doc: "phase-01-a.md".into(),
                outcome: "approved".into(),
            },
            PhaseLine {
                phase_id: "02".into(),
                doc: "phase-02.md".into(),
                outcome: "bounced 1×".into(),
            },
        ],
        next_phase: 3,
        note: Some("use the ledger, not a file".into()),
    };
    let text = architect_brief(&brief);
    assert!(text.contains("01"), "the first phase id");
    assert!(text.contains("02"), "the second phase id");
    assert!(text.contains("use the ledger, not a file"), "the note");
    let note = text.find("## A person's note").expect("the note section");
    let task = text.find("## Your task").expect("the task section");
    assert!(note < task, "the note comes before the task");

    let empty = ArchitectBrief {
        milestone_dir: "docs/dev/milestones/M2-chat".into(),
        readme: "# M2".into(),
        phases: vec![],
        next_phase: 1,
        note: None,
    };
    let text = architect_brief(&empty);
    assert!(
        !text.contains("## A person's note"),
        "no note section when the note is None"
    );
    assert!(text.contains("none yet"), "no phases reads `none yet`");
}

/// The dispatch layer's result-tool names are exactly the two roles' result
/// tools: a call to either reaches the caller as an MCP-shaped call.
#[test]
fn result_tool_names_match_the_roles() {
    let mut from_roles: Vec<String> = [Role::Architect, Role::Reviewer]
        .iter()
        .flat_map(|r| result_tools(*r))
        .map(|t| t.name)
        .collect();
    from_roles.sort();
    let mut from_dispatch: Vec<&str> = crate::ai::RESULT_TOOL_NAMES.to_vec();
    from_dispatch.sort();
    let from_dispatch: Vec<String> = from_dispatch.into_iter().map(str::to_string).collect();
    assert_eq!(
        from_roles, from_dispatch,
        "RESULT_TOOL_NAMES must name exactly the roles' result tools"
    );
}
