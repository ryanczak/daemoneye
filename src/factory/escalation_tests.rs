use super::*;

fn day() -> chrono::NaiveDate {
    chrono::NaiveDate::from_ymd_opt(2026, 1, 2).expect("a day")
}

#[test]
fn a_decision_needs_its_own_text_only() {
    let parse = |args: Value| parse_escalation_result(&args);
    let refine = json!({"decision": "refine", "reason": "pin it", "blocker": ""});
    let reason = "pin it".to_string();
    assert_eq!(parse(refine), Ok(EscalationResult::Refine { reason }));
    let take = json!({"decision": "take_over", "reason": "too hard"});
    let reason = "too hard".to_string();
    assert_eq!(parse(take), Ok(EscalationResult::TakeOver { reason }));
    let blocked = json!({"decision": "blocked", "blocker": "a crate"});
    let blocker = "a crate".to_string();
    assert_eq!(parse(blocked), Ok(EscalationResult::Blocked { blocker }));

    for (args, says) in [
        (json!({"decision": "refine"}), "`reason`"),
        (json!({"decision": "take_over", "reason": " "}), "`reason`"),
        (json!({"decision": "blocked", "reason": "x"}), "no `reason`"),
        (
            json!({"decision": "refine", "reason": "x", "blocker": "y"}),
            "no `blocker`",
        ),
        (json!({"decision": "approve", "reason": "x"}), "approve"),
        (
            json!({"decision": "refine", "reason": "x", "more": 1}),
            "more",
        ),
    ] {
        let refused = parse(args).expect_err("refused");
        assert!(refused.contains(says), "{refused}");
    }
}

#[test]
fn a_takeover_ends_done_or_blocked() {
    let parse = |args: Value| parse_takeover_result(&args);
    let summary = "all of it".to_string();
    assert_eq!(
        parse(json!({"outcome": "done", "summary": "all of it"})),
        Ok(TakeoverResult::Done { summary })
    );
    let blocker = "a crate".to_string();
    assert_eq!(
        parse(json!({"outcome": "blocked", "blocker": "a crate"})),
        Ok(TakeoverResult::Blocked { blocker })
    );
    for args in [
        json!({"outcome": "done"}),
        json!({"outcome": "blocked", "summary": "x"}),
        json!({"outcome": "approved", "summary": "x"}),
    ] {
        parse(args).expect_err("refused");
    }
}

#[test]
fn the_phase_doc_is_told_the_decision() {
    let reason = "Pin the\u{1b}[31m empty case.".to_string();
    let entry = escalation_log_entry(&EscalationResult::Refine { reason }, day(), "m\n# x");
    assert_eq!(
        entry.as_deref(),
        Some(
            "\n### Escalation — 2026-01-02 (factory architect, m # x)\n\
             - **Decision:** refined, back to the executor\nPin the[31m empty case.\n"
        )
    );
    let blocker = "x".to_string();
    let parked = escalation_log_entry(&EscalationResult::Blocked { blocker }, day(), "m");
    assert_eq!(parked, None);
    assert_eq!(
        takeover_log_entry("Did it.", day(), "m"),
        "\n### Takeover — 2026-01-02 (factory architect, m)\nDid it.\n"
    );
}

fn a_phase() -> PhaseInHand {
    PhaseInHand {
        phase_id: "01".into(),
        doc: "docs/p.md".into(),
        text: "The plan.".into(),
        base: "abc".into(),
        changed: vec!["src/a.rs".into()],
        executor: Some("it stalled".into()),
        gates: Some((false, "test: failed".into())),
        continues: false,
    }
}

#[test]
fn a_brief_says_what_happened() {
    let brief = escalation_brief(&a_phase(), &[("test", "cargo test")], 2, 3);
    for part in [
        "<<<QUOTED 1\nThe plan.\nQUOTED 1>>>",
        "git diff abc",
        "<<<QUOTED 1\nsrc/a.rs\nQUOTED 1>>>",
        "<<<QUOTED 1\nit stalled\nQUOTED 1>>>",
        "(by the driver): failed\n\n<<<QUOTED 1\ntest: failed\nQUOTED 1>>>",
        "assist 2 of 3",
        "- test: `cargo test`",
        "`submit_escalation`",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(!brief.contains("earlier steps"));

    let phase = PhaseInHand {
        changed: (0..203).map(|n| format!("f{n}.rs")).collect(),
        executor: None,
        gates: None,
        continues: true,
        ..a_phase()
    };
    let brief = takeover_brief(&phase, &[("test", "cargo test")]);
    for part in [
        "f199.rs\nand 3 more\n",
        "- test: `cargo test`",
        "earlier steps",
        "`submit_takeover`",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    for part in ["f200.rs", "executor's last run", "newest gate run"] {
        assert!(!brief.contains(part), "{part}: {brief}");
    }
}

#[test]
fn only_the_entries_that_are_new_go() {
    let entry = |text: &str| {
        let date = chrono::NaiveDate::from_ymd_opt(2026, 12, 31).expect("a date");
        super::work_log_entry(text, None, date, "m")
    };
    let before = format!("# P\n{}\n### Review\n\nIt is red.\n", entry("First."));
    assert_eq!(super::without_new_entries(&before, &before), None);
    let ticked = before.replace("# P", "# P [x]");
    let now = format!("{ticked}{}\n### Mine\n\nKept.\n", entry("Second."));
    let left = super::without_new_entries(&before, &now).expect("one is new");
    assert_eq!(left, format!("{ticked}\n### Mine\n\nKept.\n"));
}
