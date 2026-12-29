//! The architect's session: what a step's transcript holds and what the next
//! step gets of it.

use super::*;
use crate::factory::ledger::ParkGate;
use crate::factory::roles::ArchitectResult;

fn message(role: &str, text: &str) -> Message {
    Message {
        role: role.to_string(),
        content: text.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: Some(3),
    }
}

fn user(text: &str) -> Message {
    message("user", text)
}

/// The tool the call `id` is of: `z` is the call that ends a step.
fn tool(id: &str) -> String {
    match id {
        "z" => "submit_phase_doc".to_string(),
        _ => format!("tool-{id}"),
    }
}

/// A reply with a call for each id.
fn reply(ids: &[&str], arguments: &str) -> Message {
    let call = |id: &&str| ToolCall {
        id: id.to_string(),
        name: tool(id),
        arguments: arguments.to_string(),
        thought_signature: None,
    };
    Message {
        tool_calls: Some(ids.iter().map(call).collect()),
        ..message("assistant", "working")
    }
}

fn result(id: &str, content: &str) -> Message {
    let result = ToolResult {
        tool_call_id: id.to_string(),
        tool_name: tool(id),
        content: content.to_string(),
    };
    Message {
        tool_results: Some(vec![result]),
        ..user("")
    }
}

fn drafted() -> OutcomeResult {
    OutcomeResult::Drafted {
        phase_id: "01".into(),
        doc: "phase-01.md".into(),
    }
}

fn submitted() -> StepEnd {
    StepEnd::Architect(ArchitectResult::Drafted {
        path: "phase-01.md".into(),
        phase_id: "01".into(),
    })
}

/// The transcript of a step of model `m` that submitted its result.
fn finished(messages: Vec<Message>, outcome: &OutcomeResult) -> Transcript {
    Transcript::new("m", &submitted(), messages, outcome)
}

/// A finished step: `brief`, a call with `output`, then the result call.
fn a_step(brief: &str, output: &str) -> Transcript {
    let messages = vec![
        user(brief),
        reply(&["a"], "{}"),
        result("a", output),
        reply(&["z"], "{}"),
    ];
    finished(messages, &drafted())
}

fn bytes(messages: &[Message]) -> usize {
    messages.iter().map(message_bytes).sum()
}

/// The id and the text of each result, in order.
fn results_of(messages: &[Message]) -> Vec<(&str, &str)> {
    let results = messages
        .iter()
        .flat_map(|m| m.tool_results.iter().flatten());
    results
        .map(|r| (r.tool_call_id.as_str(), r.content.as_str()))
        .collect()
}

#[test]
fn a_finished_step_is_closed_with_its_outcome() {
    let park = OutcomeResult::Park {
        gate: ParkGate::Blocker,
        detail: "the docs are gone".into(),
    };
    let proposed = OutcomeResult::Proposed {
        gate: ParkGate::ContractDoc,
        detail: "src/x.rs".into(),
        start: "abc".into(),
        outcome: Box::new(drafted()),
    };
    for (outcome, text) in [
        (drafted(), "Accepted."),
        (
            park,
            "This step was not kept: its file changes are undone. the docs are gone",
        ),
        (
            proposed,
            "Committed. A person is asked to approve it: src/x.rs",
        ),
    ] {
        // Alone in its reply: the result is a message of its own.
        let alone = finished(vec![user("the brief"), reply(&["z"], "{}")], &outcome);
        assert!(alone.closed);
        assert_eq!(alone.messages.len(), 3);
        assert_eq!(alone.messages[1].role, "assistant");
        assert_eq!(alone.messages[2].role, "user");
        assert_eq!(results_of(&alone.messages), [("z", text)]);

        // After another call: it joins that call's result.
        let messages = vec![
            user("the brief"),
            reply(&["a", "z"], "{}"),
            result("a", "ran"),
        ];
        let joined = finished(messages, &outcome);
        assert!(joined.closed);
        assert_eq!(joined.messages.len(), 3);
        assert_eq!(results_of(&joined.messages), [("a", "ran"), ("z", text)]);
        let results = joined.messages[2].tool_results.as_ref().expect("results");
        assert_eq!(results[1].tool_name, "submit_phase_doc");
    }
}

#[test]
fn a_step_without_a_result_is_not_carried() {
    let messages = || vec![user("the brief"), reply(&["a"], "{}"), result("a", "ran")];
    let ended = Transcript::new("m", &StepEnd::NoResult, messages(), &drafted());
    // The last call was answered, so there is none that ended the step.
    let answered = finished(messages(), &drafted());
    // An end without a result is not closed, whatever the last reply holds.
    let open = vec![user("the brief"), reply(&["z"], "{}")];
    let capped = Transcript::new("m", &StepEnd::TurnBudget, open, &drafted());
    for t in [ended, answered, capped] {
        assert!(!t.closed);
        assert!(carried(vec![t], "m", SESSION_CAP).is_empty());
    }
}

#[test]
fn a_transcript_holds_no_secret() {
    let secret = format!("sk-ant-api03-{}", "a1B2".repeat(20));
    let messages = vec![
        user(&format!("the key is {secret}")),
        reply(&["a"], &format!(r#"{{"path":"a.md","new":["{secret}"]}}"#)),
        result("a", &format!("the file: {secret}")),
        reply(&["z"], "not JSON"),
    ];
    let park = OutcomeResult::Park {
        gate: ParkGate::Blocker,
        detail: format!("refused {secret}"),
    };
    let t = finished(messages, &park);
    let json = serde_json::to_string(&t).expect("JSON");
    assert!(!json.contains(&secret), "{json}");
    let arguments = |m: &Message| -> serde_json::Value {
        let call = &m.tool_calls.as_ref().expect("a call")[0];
        serde_json::from_str(&call.arguments).expect("still JSON")
    };
    let first = arguments(&t.messages[1]);
    assert_eq!(first["path"], "a.md", "the rest is as it was");
    assert!(first["new"][0].is_string());
    assert_eq!(arguments(&t.messages[3]), serde_json::json!({}));
}

#[test]
fn old_output_is_cut_and_old_steps_are_dropped() {
    let long = "x".repeat(RESULT_CAP + 1);
    let whole = "y".repeat(RESULT_CAP);
    let steps = || vec![a_step("one", &long), a_step("two", &whole)];
    let all = carried(steps(), "m", SESSION_CAP);
    assert_eq!(all.len(), 10, "both steps");
    assert_eq!((&*all[0].content, &*all[5].content), ("one", "two"));
    assert_eq!(
        results_of(&all),
        [
            ("a", &*elided_text(RESULT_CAP + 1)),
            ("z", "Accepted."),
            ("a", &*whole),
            ("z", "Accepted."),
        ]
    );
    assert!(all.iter().all(|m| m.turn.is_none()));

    // The cap counts what is left after the cut, and drops a step whole.
    let size = bytes(&all);
    assert_eq!(carried(steps(), "m", size).len(), 10, "an exact fit");
    let newest = carried(steps(), "m", size - 1);
    assert_eq!(newest.len(), 5);
    assert_eq!(newest[0].content, "two");
    let size = bytes(&newest);
    assert_eq!(carried(steps(), "m", size).len(), 5);
    assert!(carried(steps(), "m", size - 1).is_empty());

    // A step that does not fit ends it: no older one is carried around it.
    let gap = vec![
        a_step("old", "1"),
        a_step("two", &whole),
        a_step("new", "3"),
    ];
    let kept = carried(gap, "m", 200);
    assert_eq!((kept.len(), &*kept[0].content), (5, "new"));
}

#[test]
fn another_models_steps_are_not_carried() {
    let other = Transcript {
        model: "other".into(),
        ..a_step("theirs", "ran")
    };
    let kept = carried(vec![other, a_step("mine", "ran")], "m", SESSION_CAP);
    assert_eq!((kept.len(), &*kept[0].content), (5, "mine"));
}

#[test]
fn a_transcript_reads_back() {
    let run = tempfile::tempdir().expect("tempdir");
    let outcome = OutcomeResult::MilestoneComplete;
    let kept = Transcript::new("m", &StepEnd::NoResult, vec![user("the brief")], &outcome);
    let dir = crate::factory::step_dir::StepDir::open(run.path(), "p01-draft-1").expect("open");
    dir.write_transcript(&kept).expect("write");
    let read = crate::factory::step_dir::transcript_of(run.path(), "p01-draft-1")
        .expect("read")
        .expect("it is there");
    assert_eq!(read.model, "m");
    assert!(!read.closed, "the step ended without a result");
    assert_eq!(read.messages[0].content, "the brief");
}

#[test]
fn an_outcome_is_never_elided() {
    let detail = "d".repeat(RESULT_CAP);
    let park = OutcomeResult::Park {
        gate: ParkGate::Blocker,
        detail: detail.clone(),
    };
    let proposed = OutcomeResult::Proposed {
        gate: ParkGate::ContractDoc,
        detail: detail.clone(),
        start: "abc".into(),
        outcome: Box::new(drafted()),
    };
    for (outcome, begins) in [(park, "This step was not kept"), (proposed, "Committed.")] {
        let step = finished(vec![user("the brief"), reply(&["z"], "{}")], &outcome);
        let kept = carried(vec![step], "m", SESSION_CAP);
        let results = results_of(&kept);
        assert_eq!(results.len(), 1);
        assert!(results[0].1.starts_with(begins), "{}", results[0].1);
        assert!(results[0].1.ends_with(&detail));
    }
}

#[test]
fn a_failed_step_is_not_called_accepted() {
    let failed = OutcomeResult::Error {
        detail: "it broke".into(),
    };
    let mut step = a_step("one", "ran");
    step.settle(&failed);
    let last = results_of(&step.messages).pop().expect("a result");
    assert_eq!(last, ("z", "This step was not kept. it broke"));

    // A step that no result closed is left as it is.
    let messages = vec![user("the brief"), reply(&["a"], "{}"), result("a", "ran")];
    let mut open = Transcript::new("m", &StepEnd::NoResult, messages, &failed);
    open.settle(&failed);
    assert_eq!(results_of(&open.messages), [("a", "ran")]);
}
