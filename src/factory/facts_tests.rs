use super::*;
use crate::factory::roles::{Finding, ReviewResult};

#[test]
fn a_reviews_findings_are_in_its_facts() {
    let finding = |severity, kind| Finding {
        file: "src/a.rs".into(),
        line: None,
        summary: "it holds a secret".into(),
        severity,
        kind,
    };
    let review = ReviewResult {
        verdict: crate::factory::ledger::ReviewVerdict::Bounced,
        summary: "s".into(),
        findings: vec![
            finding(Severity::Major, FindingKind::FalseClaim),
            finding(Severity::Nit, FindingKind::DocWrong),
        ],
        checks_run: Vec::new(),
    };
    let ended = StepReport {
        end: StepEnd::Review(ReviewerResult::Reviewed(review)),
        turns: 7,
        cost_usd: 0.1,
        used: Used {
            calls: 3,
            // JSON gives this one back with another last digit.
            check_secs: 3.7460000000000002e-6,
            ..Used::default()
        },
        messages: Vec::new(),
    };
    let model = ModelEntry {
        model: "m".into(),
        reasoning_effort: Some(crate::ai::ReasoningEffort::High),
        ..ModelEntry::default()
    };
    let facts = facts_of(&model, &ended, None);
    let json = serde_json::to_string(&facts).expect("json");
    for part in [
        r#""model":"m","thinking":"high","ended":"done","turns":7,"calls":3"#,
        r#"{"kind":"false_claim","severity":"major"}"#,
        r#"{"kind":"doc_wrong","severity":"nit"}"#,
    ] {
        assert!(json.contains(part), "{part} in {json}");
    }
    assert!(!json.contains("secret"), "no text of the review: {json}");
    let read: StepFacts = serde_json::from_str(&json).expect("the facts");
    assert_eq!(read, facts);
    // One that says less, of a later or an earlier version.
    let less: StepFacts = serde_json::from_str(r#"{"model":"m"}"#).expect("less");
    assert_eq!((less.turns, less.used), (0, Used::default()));
}

#[test]
fn a_steps_end_has_a_fixed_word() {
    let blocked = WorkResult::Blocked {
        blocker: "long text".into(),
    };
    for (end, word) in [
        (StepEnd::Work(blocked), "blocked"),
        (
            StepEnd::Stuck(StallRule::NoChange, "long".into()),
            "stuck: no change",
        ),
        (StepEnd::TurnBudget, "out of turns"),
        (StepEnd::Infra("long".into()), "network or sandbox"),
    ] {
        assert_eq!(end_word(&end), word);
    }
}

#[test]
fn tokens_and_time_go_to_their_place() {
    let mut used = Used::default();
    used.add_tokens(&TokenBreakdown {
        input_tokens: 10,
        output_tokens: 5,
        cache_read_tokens: 80,
        cache_write_tokens: 10,
    });
    assert_eq!(
        (used.tokens_in, used.tokens_cached, used.tokens_out),
        (100, 80, 5)
    );
    for name in ["run_terminal_command", "run_checks", "edit_file"] {
        used.add_call(name, Duration::from_secs(2));
    }
    assert_eq!(
        (used.calls, used.command_secs, used.check_secs),
        (3, 2.0, 2.0)
    );
}

#[test]
fn the_docs_size_is_read_from_its_tags() {
    let doc = |tags: &str| format!("# P\n\n**Tags:** {tags}\n");
    let size = |tags| size_tag(&doc(tags));
    assert_eq!(size("language=rust, size=m").as_deref(), Some("m"));
    assert_eq!(size("size=l,kind=feature").as_deref(), Some("l"));
    assert_eq!(size("size=<s|m>").as_deref(), Some("sm"));
    assert_eq!(size("kind=feature"), None);
    assert_eq!(size_tag("size=m\n"), None);
}
