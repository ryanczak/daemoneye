use super::*;

#[test]
fn a_done_result_needs_a_summary_and_takes_notes() {
    let done = |args: Value| parse_work_result(&args);
    assert_eq!(
        done(json!({"outcome": "done", "summary": "did it", "notes": " ", "blocker": ""})),
        Ok(WorkResult::Done {
            summary: "did it".into(),
            notes: None
        })
    );
    assert_eq!(
        done(json!({"outcome": "done", "summary": "did it", "notes": "no e2e"})),
        Ok(WorkResult::Done {
            summary: "did it".into(),
            notes: Some("no e2e".into())
        })
    );
    for refused in [
        json!({"outcome": "done"}),
        json!({"outcome": "done", "summary": " \n"}),
        json!({"outcome": "done", "summary": "x", "blocker": "y"}),
        json!({"outcome": "done", "summary": "x", "commit": "y"}),
        json!({"outcome": "finished", "summary": "x"}),
    ] {
        assert!(done(refused.clone()).is_err(), "{refused}");
    }
}

#[test]
fn a_blocked_result_needs_its_reason_alone() {
    assert_eq!(
        parse_work_result(&json!({"outcome": "blocked", "blocker": "no such crate"})),
        Ok(WorkResult::Blocked {
            blocker: "no such crate".into()
        })
    );
    for refused in [
        json!({"outcome": "blocked"}),
        json!({"outcome": "blocked", "blocker": "x", "summary": "y"}),
        json!({"outcome": "blocked", "blocker": "x", "notes": "y"}),
    ] {
        assert!(parse_work_result(&refused).is_err(), "{refused}");
    }
}

fn a_phase() -> PhaseInHand {
    PhaseInHand {
        phase_id: "01".into(),
        doc: "docs/p.md".into(),
        text: "The plan.".into(),
        base: "abc".into(),
        changed: vec![],
        executor: None,
        gates: None,
        continues: false,
    }
}

fn gates() -> Vec<(&'static str, &'static str)> {
    vec![
        ("format", "cargo fmt --all -- --check"),
        ("test", "cargo test"),
    ]
}

#[test]
fn a_first_brief() {
    let tasks = crate::factory::tasks::TaskList::from_doc("## Spec\n\n1. **One** — a.\n");
    let brief = execute_brief(
        &a_phase(),
        &tasks,
        &gates(),
        &["docs/dev/STANDARDS.md".to_string()],
        &["Cargo.toml".to_string()],
        Some(&Standards {
            path: "docs/dev/STANDARDS.md".into(),
            text: "Be good.".into(),
        }),
        false,
    );
    let standards = brief
        .find("## The repository's standards")
        .expect("standards");
    let phase = brief.find("## Phase 01").expect("phase");
    let task = brief.find("## Your task").expect("task");
    let list = brief.find("[ ] 1. One").expect("the task list");
    let format = brief
        .find("- format: `cargo fmt --all -- --check`")
        .expect("gates");
    let test = brief.find("- test: `cargo test`").expect("gates");
    assert_eq!(brief.matches("## Your task").count(), 1, "{brief}");
    assert!(
        standards < phase && phase < task,
        "the standards come first"
    );
    assert!(list > task, "the list is under `## Your task`");
    assert!(format > list && test > format, "the gates follow the list");
    for part in [
        "<<<QUOTED 1\nBe good.\nQUOTED 1>>>",
        "`docs/dev/STANDARDS.md`",
        "Do what the phase doc's `## Spec` asks",
        "`update_tasks` keeps it",
        "- `docs/dev/STANDARDS.md`",
        "- `Cargo.toml`",
        "stops the run for a person",
        "The driver writes the phase doc's Update Log and makes the commit: you do neither",
        "`submit_work`",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(
        !brief.contains("tried before"),
        "a first brief says nothing of an earlier attempt: {brief}"
    );
    assert!(
        !brief.contains("docs/dev/WORKFLOW.md"),
        "no protected path that is not given: {brief}"
    );
}

#[test]
fn a_brief_after_a_bounce() {
    let mut phase = a_phase();
    phase.gates = Some((false, "test: failed".into()));
    phase.executor = Some("it stalled".into());
    let tasks = crate::factory::tasks::TaskList::from_doc("## Spec\n\n1. **One** — a.\n");
    let brief = execute_brief(&phase, &tasks, &gates(), &[], &[], None, false);
    let task = brief.find("## Your task").expect("task");
    let earlier = brief
        .find("This phase was tried before")
        .expect("the earlier attempt");
    assert!(
        earlier > task,
        "the earlier attempt stands under `## Your task`"
    );
    for part in [
        "what was done is on the branch",
        "The gates failed on it, as shown above.",
        "<<<QUOTED 1\ntest: failed\nQUOTED 1>>>",
        "<<<QUOTED 1\nit stalled\nQUOTED 1>>>",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(
        !brief.contains("protected path"),
        "no protected paths, no section: {brief}"
    );
    assert!(
        !brief.contains("dependency manifest"),
        "no manifests, no section: {brief}"
    );
    assert!(
        !brief.contains("## The repository's standards"),
        "no standards, no section: {brief}"
    );
}

#[test]
fn a_brief_of_a_phase_that_the_architect_sent_back() {
    let mut phase = a_phase();
    phase.gates = Some((false, "test: failed".into()));
    let tasks = crate::factory::tasks::TaskList::from_doc("");
    let brief = execute_brief(&phase, &tasks, &gates(), &[], &[], None, true);
    assert!(brief.contains("sent the phase back to you"), "{brief}");
    assert!(!brief.contains("Fix the cause first"), "{brief}");
}

/// Each of the three alone tells of an earlier attempt.
#[test]
fn any_trace_of_an_attempt_counts() {
    let traces: [fn(&mut PhaseInHand); 3] = [
        |phase| phase.changed = vec!["a.rs".into()],
        |phase| phase.gates = Some((true, "all passed".into())),
        |phase| phase.executor = Some("it stalled".into()),
    ];
    let tasks = crate::factory::tasks::TaskList::from_doc("");
    for (at, trace) in traces.into_iter().enumerate() {
        let mut phase = a_phase();
        trace(&mut phase);
        let brief = execute_brief(&phase, &tasks, &gates(), &[], &[], None, false);
        assert!(
            brief.contains("This phase was tried before"),
            "{at}: {brief}"
        );
    }
}

#[test]
fn the_brief_of_a_fresh_phase_says_nothing_of_an_earlier_one() {
    let phase = PhaseInHand {
        changed: vec![],
        gates: None,
        ..a_phase()
    };
    let tasks = crate::factory::tasks::TaskList::from_doc("");
    let brief = execute_brief(&phase, &tasks, &gates(), &[], &[], None, false);
    assert!(!brief.contains("tried before"), "{brief}");
    assert!(
        brief.contains("[ ] 1. Do what the phase doc asks"),
        "the list of a doc with no tasks: {brief}"
    );
}

#[test]
fn every_step_tool_is_offered() {
    use crate::ai::tools::STEP_TOOL_NAMES;
    use crate::factory::roles::{Task, result_tools};
    let tools = result_tools(Task::Execute);
    assert_eq!(tools[0].name, "submit_work", "the step's own comes first");
    let names: Vec<&str> = tools[1..].iter().map(|t| t.name.as_str()).collect();
    let mut sorted = names.clone();
    sorted.sort_unstable();
    let mut step_tools = STEP_TOOL_NAMES.to_vec();
    step_tools.sort_unstable();
    assert_eq!(sorted, step_tools, "{STEP_TOOL_NAMES:?} are all offered");
}
