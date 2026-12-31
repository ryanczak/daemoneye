//! The architect's steps for a phase that came back, over a scripted model.

use std::sync::atomic::{AtomicUsize, Ordering};

use super::executor::{commit_in, drafted_fixture, watch_manifest};
use super::*;
use crate::factory::driver::DriveEnd;
use crate::factory::ledger::DispatchStatus;

const ESCALATE: &str = "p01-escalate-1";
const TAKEOVER: &str = "p01-takeover-1";

fn decide(arguments: serde_json::Value) -> AiEvent {
    submit_to("submit_escalation", arguments)
}

fn take_over(arguments: serde_json::Value) -> AiEvent {
    submit_to("submit_takeover", arguments)
}

fn submit_to(tool: &str, arguments: serde_json::Value) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: "submit".into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: tool.into(),
            arguments,
        },
    })
}

/// Adds a line to the phase doc.
fn refine_doc() -> AiEvent {
    command(&format!("echo 'Pin the empty case.' >> {DOC}"))
}

/// A run whose first dispatch failed after it wrote `half.rs`, and what the
/// model says next.
async fn failed_fixture(replies: Vec<Vec<AiEvent>>) -> Fixture {
    let mut fx = drafted_fixture();
    let tried = json!({"what_was_tried": ["everything"], "note": "api_key=sk-ant-api03-abcdefghijklmnopqrstuvwxyz0123456789"});
    let result = json!({"status": "hard_fail", "briefing": tried, "log_path": "/x/y.jsonl"});
    fx.executes(result, |tree| put(tree, "half.rs", "fn\n"));
    let report = fx.dispatch("p01-dispatch-1").await;
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    fx.state
        .outcomes
        .insert("p01-dispatch-1".into(), report.result);
    *fx.script.replies.lock().expect("replies") = replies;
    fx
}

impl Fixture {
    async fn escalate(&self) -> StepReport {
        let step = a_step(ESCALATE, StepKind::Escalate);
        self.runner.run(&self.state, &step, None).await
    }

    async fn takes_over(&self, step: &str) -> StepReport {
        let step = a_step(step, StepKind::Takeover);
        self.runner.run(&self.state, &step, None).await
    }

    fn doc(&self) -> String {
        git(&self.repo, &["show", &format!("{BRANCH}:{DOC}")])
    }

    fn assert_clean(&self) {
        assert_eq!(git(&self.worktree, &["status", "--porcelain"]), "");
    }
}

#[tokio::test]
async fn a_refined_phase_goes_back_to_the_executor() {
    let (_guard, _home) = crate::test_home();
    let refine = decide(json!({"decision": "refine", "reason": "The empty case was not pinned."}));
    let mut fx = failed_fixture(vec![vec![refine_doc()], vec![refine]]).await;
    let start = fx.head();
    let report = fx.escalate().await;
    assert_eq!(report.result, OutcomeResult::Refined);
    assert!((report.cost_usd - 2.0).abs() < 1e-9, "{}", report.cost_usd);
    assert_eq!(fx.last_commit(), (vec![DOC.to_string()], start));
    assert_eq!(fx.subject(), "docs: escalate phase 01: refine t");
    let doc = fx.doc();
    let (plan, entry) = doc.split_once("### Escalation — ").expect("the entry");
    assert!(plan.contains("Pin the empty case."), "{doc}");
    assert!(entry.contains("(factory architect, m)"), "{doc}");
    assert!(entry.ends_with("The empty case was not pinned."), "{doc}");
    fx.assert_clean();

    // The executor is pointed at the entry, until a later draft.
    fx.state.outcomes.insert(ESCALATE.into(), report.result);
    fx.state.architect_steps.push(ESCALATE.into());
    fx.executes(json!({"status": "complete"}), |_| {});
    fx.dispatch("p01-dispatch-2").await;
    fx.state.architect_steps.push("p01-draft-1".into());
    fx.dispatch("p01-dispatch-3").await;
    let told = fx.executor.called("continue_phase");
    let sent_back: Vec<bool> = told
        .iter()
        .map(|t| {
            t["guidance"]
                .as_str()
                .expect("text")
                .contains("The architect looked")
        })
        .collect();
    assert_eq!(sent_back, [true, false]);
}

#[tokio::test]
async fn an_escalation_is_told_what_happened() {
    let (_guard, _home) = crate::test_home();
    let blocked = decide(json!({"decision": "blocked", "blocker": "It needs a crate."}));
    let mut fx = failed_fixture(vec![vec![refine_doc()], vec![blocked]]).await;
    let (start, base) = (
        fx.head(),
        git(&fx.repo, &["rev-parse", &format!("{BRANCH}^")]),
    );
    fx.state.assists = 2;
    fx.state.approval_notes = vec!["try once more".into()];
    let report = fx.escalate().await;
    assert!(
        blocker_of(&report).contains("It needs a crate."),
        "{report:?}"
    );
    // What it did is undone, and kept as a patch.
    assert_eq!(fx.head(), start);
    fx.assert_clean();
    assert!(fx.step_dir(ESCALATE).join("dropped-1.patch").is_file());

    let brief = fx.brief(ESCALATE);
    for part in [
        "The plan.",
        "half.rs",
        "everything",
        "hard_fail",
        "assist 2 of 3",
        "try once more",
        &base,
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    for part in ["sk-ant-api03", "log_path"] {
        assert!(!brief.contains(part), "{part}: {brief}");
    }
    let seen = fx.script.seen.lock().expect("seen").clone();
    let tools = [
        "read_file",
        "edit_file",
        "run_terminal_command",
        "submit_escalation",
    ];
    assert_eq!(seen[0].1, tools);

    // After a takeover the executor's words are old.
    fx.state.intents.insert((1, StepKind::Takeover), 1);
    fx.state
        .outcomes
        .insert(TAKEOVER.into(), OutcomeResult::TakenOver);
    fx.state.finished_steps.push(TAKEOVER.into());
    let words = |fx: &Fixture| {
        let run_dir = fx.dir.path().join("factory").join(RUN);
        escalate::executor_words(&fx.state, 1, &run_dir)
    };
    assert_eq!(words(&fx), None);
    fx.state.outcomes.remove(TAKEOVER);
    assert!(words(&fx).is_some());
    // A long story is cut.
    let long = json!({"status": "hard_fail", "briefing": "é".repeat(30_000)});
    let step = fx.step_dir("p01-dispatch-1");
    put(&step, "executor.json", &long.to_string());
    let said = words(&fx).expect("the words");
    assert!(
        said.len() <= 20_010 && said.ends_with("[cut]"),
        "{}",
        said.len()
    );
    // The words of a run that ended well are no failure.
    put(
        &fx.step_dir("p01-dispatch-1"),
        "executor.json",
        "{\"status\": \"complete\"}",
    );
    assert_eq!(words(&fx), None);
}

#[tokio::test]
async fn an_escalation_edits_docs_only() {
    let (_guard, _home) = crate::test_home();
    let refine = || decide(json!({"decision": "refine", "reason": "x"}));
    // The tool refuses, and a command that goes round it waits for a person.
    let fx = failed_fixture(vec![vec![write_doc("code.rs")], vec![refine()]]).await;
    assert_eq!(fx.escalate().await.result, OutcomeResult::Refined);
    assert_eq!(fx.last_commit().0, [DOC]);

    let fx = failed_fixture(vec![vec![command("echo > code.rs")], vec![refine()]]).await;
    let start = fx.head();
    match fx.escalate().await.result {
        OutcomeResult::Proposed {
            gate: ParkGate::ContractDoc,
            start: from,
            outcome,
            detail,
        } => {
            assert_eq!((from, *outcome), (start, OutcomeResult::Refined));
            assert!(detail.contains("code.rs"), "{detail}");
        }
        other => panic!("expected a proposal, got {other:?}"),
    }
}

#[tokio::test]
async fn a_takeover_is_one_commit_with_its_entry() {
    let (_guard, _home) = crate::test_home();
    let done = take_over(json!({"outcome": "done", "summary": "Wrote the missing half."}));
    let fx = failed_fixture(vec![
        vec![write_doc("src/code.rs"), refine_doc()],
        vec![done],
    ])
    .await;
    let start = fx.head();
    let report = fx.takes_over(TAKEOVER).await;
    assert_eq!(report.result, OutcomeResult::TakenOver);
    let files = vec![DOC.to_string(), "src/code.rs".to_string()];
    assert_eq!(fx.last_commit(), (files, start));
    assert_eq!(fx.subject(), "feat: phase 01 t");
    let doc = fx.doc();
    assert!(doc.contains("### Takeover — "), "{doc}");
    assert!(doc.ends_with("Wrote the missing half."), "{doc}");
    fx.assert_clean();
    let brief = fx.brief(TAKEOVER);
    assert!(brief.contains("- test: `true`"), "{brief}");
    let seen = fx.script.seen.lock().expect("seen").clone();
    assert_eq!(
        seen[0].1.last().map(String::as_str),
        Some("submit_takeover")
    );
}

#[tokio::test]
async fn a_takeover_that_does_not_finish_keeps_its_work() {
    let (_guard, _home) = crate::test_home();
    let blocked = take_over(json!({"outcome": "blocked", "blocker": "It needs a crate."}));
    // Blocked, no result, and a model that breaks off.
    let endings = [
        vec![vec![blocked]],
        vec![vec![], vec![]],
        vec![vec![AiEvent::Error("the line is dead".into())]],
    ];
    for (n, ending) in endings.into_iter().enumerate() {
        let mut replies = vec![vec![write_doc("src/code.rs")]];
        replies.extend(ending);
        let mut fx = failed_fixture(replies).await;
        let report = fx.takes_over(TAKEOVER).await;
        let OutcomeResult::Park { gate, detail } = &report.result else {
            panic!("expected a park, got {report:?}");
        };
        let expected = [ParkGate::Blocker, ParkGate::Blocker, ParkGate::Infra][n];
        assert_eq!(*gate, expected, "{detail}");
        assert!(
            detail.starts_with("the work so far is committed: "),
            "{detail}"
        );
        assert_eq!(fx.last_commit().0, ["src/code.rs"]);
        assert_eq!(fx.subject(), "wip: phase 01 t");
        assert!(!fx.doc().contains("Takeover"));
        fx.assert_clean();

        // The next try goes on from it, and hears no word of an undo.
        let done = take_over(json!({"outcome": "done", "summary": "All of it."}));
        *fx.script.replies.lock().expect("replies") = vec![vec![done]];
        fx.state.outcomes.insert(TAKEOVER.into(), report.result);
        fx.state.architect_steps.push(TAKEOVER.into());
        let report = fx.takes_over("p01-takeover-2").await;
        assert_eq!(report.result, OutcomeResult::TakenOver);
        assert!(fx.brief("p01-takeover-2").contains("src/code.rs"));
        let sent = fx.script.sent.lock().expect("sent").last().cloned();
        let sent = serde_json::to_string(&sent).expect("json");
        assert_eq!(sent.contains("This step did not finish."), n == 0, "{sent}");
        assert!(!sent.contains("undone"), "{sent}");
    }

    // One that did nothing says nothing of work.
    let fx = failed_fixture(vec![vec![], vec![]]).await;
    let start = fx.head();
    let report = fx.takes_over(TAKEOVER).await;
    assert!(!blocker_of(&report).contains("committed"), "{report:?}");
    assert_eq!(fx.head(), start);
}

#[tokio::test]
async fn a_takeover_that_changes_a_manifest_waits_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let done = || take_over(json!({"outcome": "done", "summary": "With a crate."}));
    let linked = "printf '[dependencies]\\nserde = \"1\"\\n' > '#r'; ln -s '#r' Cargo.toml";
    let plain = "printf '[dependencies]\\nserde = \"1\"\\n' > Cargo.toml";
    for (adds, last, finished) in [
        (plain, vec![done()], true),
        (linked, vec![done()], true),
        (plain, vec![AiEvent::Error("dead".into())], false),
    ] {
        let adds = command(adds);
        let fx = failed_fixture(vec![vec![adds], last]).await;
        watch_manifest(&fx);
        let start = fx.head();
        match fx.takes_over(TAKEOVER).await.result {
            OutcomeResult::Proposed {
                gate: ParkGate::Dependency,
                start: from,
                outcome,
                ..
            } => {
                assert_eq!(from, start);
                assert_eq!(*outcome == OutcomeResult::TakenOver, finished);
            }
            other => panic!("expected a proposal, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn a_takeover_whose_work_cannot_be_kept_is_undone() {
    let (_guard, _home) = crate::test_home();
    let done = take_over(json!({"outcome": "done", "summary": "x"}));
    let away = command("echo > code.rs; git checkout -q -b mine");
    let fx = failed_fixture(vec![vec![away], vec![done]]).await;
    let start = fx.head();
    let report = fx.takes_over(TAKEOVER).await;
    assert!(blocker_of(&report).contains("cannot be kept"), "{report:?}");
    assert_eq!(fx.head(), start);
    fx.assert_clean();
    assert!(fx.step_dir(TAKEOVER).join("dropped-1.patch").is_file());
}

#[tokio::test]
async fn every_step_puts_back_what_was_left() {
    let (_guard, _home) = crate::test_home();
    for (step, kind) in [
        ("p01-gates-1", StepKind::Gates),
        ("p01-review-1", StepKind::Review),
        (ESCALATE, StepKind::Escalate),
        (TAKEOVER, StepKind::Takeover),
    ] {
        let mut fx = failed_fixture(vec![]).await;
        let start = fx.head();
        let json = serde_json::to_string(&start).expect("json");
        put(&fx.step_dir(step), "start.json", &json);
        commit_in(
            &fx.worktree,
            "Cargo.toml",
            "[dependencies]\nserde = \"1\"\n",
        );
        // What stops the step comes before it looks at the worktree.
        fx.runner.load_agent = Arc::new(|_| Err("no such agent".into()));
        put(
            &fx.repo,
            ".daemoneye/factory.toml",
            "preset = \"nothing\"\n",
        );
        let report = fx.runner.run(&fx.state, &a_step(step, kind), None).await;
        blocker_of(&report);
        assert_eq!(fx.head(), start, "{step}");
        assert!(
            fx.step_dir(step).join("dropped-1.patch").is_file(),
            "{step}"
        );
    }
}

#[tokio::test]
async fn a_run_goes_through_a_takeover_to_the_end() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![refine_doc()],
        vec![decide(
            json!({"decision": "refine", "reason": "Pinned it."}),
        )],
        vec![decide(
            json!({"decision": "take_over", "reason": "It fails again."}),
        )],
        vec![write_doc("two.rs")],
        vec![take_over(
            json!({"outcome": "done", "summary": "Wrote two.rs."}),
        )],
        vec![verdict("approved")],
        vec![submit(json!({"outcome": "milestone_complete"}))],
    ]);
    let gates = "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
                 lint = \"true\"\ntest = \"cat two.rs\"\n";
    put(&fx.repo, ".daemoneye/factory.toml", gates);
    let (worktree, tries) = (fx.worktree.clone(), AtomicUsize::new(0));
    fx.answers(move |tool, _| {
        if tool != "get_run_status" {
            put(&worktree, "one.rs", &format!("{tool}\n"));
            return Ok(json!({"run_id": "r-1"}));
        }
        let status = ["hard_fail", "complete"][tries.fetch_add(1, Ordering::SeqCst)];
        Ok(json!({"state": "done", "result": {"status": status}}))
    });
    let (steps, records, end) = fx.whole_run().await;
    assert_eq!(
        steps,
        [
            "p01-draft-1",
            "p01-dispatch-1",
            "p01-escalate-1",
            "p01-dispatch-2",
            "p01-gates-1",
            "p01-escalate-2",
            "p01-takeover-1",
            "p01-gates-2",
            "p01-review-1",
            "p02-draft-1"
        ],
        "{records:?}"
    );
    let boundary = matches!(
        &end,
        Ok(DriveEnd::Parked {
            gate: ParkGate::Boundary,
            ..
        })
    );
    assert!(boundary, "{end:?}");
    assert!(fx.brief("p01-escalate-1").contains("assist 1 of 3"));
    let second = fx.brief("p01-escalate-2");
    assert!(second.contains("assist 2 of 3"), "{second}");
    assert!(second.contains("test: failed(1)"), "{second}");
    // The reviewer judges the takeover with the rest of the phase.
    let brief = fx.brief("p01-review-1");
    for part in ["two.rs", "### Takeover — "] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    // The architect's session goes through all of it.
    let sent = fx.script.sent.lock().expect("sent").last().cloned();
    let sent = serde_json::to_string(&sent).expect("json");
    for part in ["Pinned it.", "It fails again.", "Wrote two.rs."] {
        assert!(sent.contains(part), "{part}");
    }
    let range = format!("{}..{BRANCH}", fx.base);
    let subjects = git(&fx.repo, &["log", "--reverse", "--format=%s", &range]);
    assert_eq!(
        subjects.lines().collect::<Vec<_>>(),
        [
            "docs: draft phase 01",
            "wip: phase 01",
            "docs: escalate phase 01: refine",
            "feat: phase 01",
            "docs: escalate phase 01: take over",
            "feat: phase 01",
            "docs: review phase 01: approved"
        ]
    );
    let taken = DispatchStatus::HardFail;
    assert!(records.iter().any(|r| matches!(r,
        crate::factory::LedgerRecord::StepOutcome { result: OutcomeResult::Dispatched { status }, .. }
            if *status == taken)));
}

/// Work that a takeover finished does not hide a failure that came after it.
#[tokio::test]
async fn a_new_failure_after_a_takeover_is_told() {
    let (_guard, _home) = crate::test_home();
    let refine = || decide(json!({"decision": "refine", "reason": "Pinned it."}));
    let fx = fixture(vec![
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![decide(
            json!({"decision": "take_over", "reason": "Too hard."}),
        )],
        vec![take_over(
            json!({"outcome": "done", "summary": "All of it."}),
        )],
        vec![refine()],
        vec![refine()],
    ]);
    let gates = "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
                 lint = \"true\"\ntest = \"cat two.rs\"\n";
    put(&fx.repo, ".daemoneye/factory.toml", gates);
    let (worktree, tries) = (fx.worktree.clone(), AtomicUsize::new(0));
    fx.answers(move |tool, _| {
        if tool != "get_run_status" {
            put(&worktree, "one.rs", &format!("{tool}\n"));
            return Ok(json!({"run_id": "r-1"}));
        }
        let n = tries.fetch_add(1, Ordering::SeqCst);
        let status = if n < 2 { "hard_fail" } else { "complete" };
        let result = json!({"status": status, "briefing": format!("FAILURE-{n}")});
        Ok(json!({"state": "done", "result": result}))
    });
    let (steps, records, end) = fx.whole_run().await;
    assert_eq!(
        steps,
        [
            "p01-draft-1",
            "p01-dispatch-1",
            "p01-escalate-1",
            "p01-takeover-1",
            "p01-gates-1",
            "p01-escalate-2",
            "p01-dispatch-2",
            "p01-escalate-3",
            "p01-dispatch-3",
            "p01-gates-2"
        ],
        "{records:?}"
    );
    let budget = matches!(
        &end,
        Ok(DriveEnd::Parked {
            gate: ParkGate::Budget,
            ..
        })
    );
    assert!(budget, "{end:?}");

    // Each brief has the newest thing that happened, and nothing older.
    let failed_gate = "test: failed(1)";
    for (step, has, hasnt) in [
        ("p01-escalate-1", "FAILURE-0", failed_gate),
        ("p01-escalate-2", failed_gate, "FAILURE-"),
        ("p01-escalate-3", "FAILURE-1", failed_gate),
    ] {
        let brief = fx.brief(step);
        assert!(brief.contains(has), "{step}, {has}: {brief}");
        assert!(!brief.contains(hasnt), "{step}, {hasnt}: {brief}");
    }
    // So has what the executor is told.
    let told = fx.executor.called("continue_phase");
    let gates_told: Vec<bool> = told
        .iter()
        .map(|t| t["guidance"].as_str().expect("text").contains(failed_gate))
        .collect();
    assert_eq!(gates_told, [true, false]);
}

#[tokio::test]
async fn a_takeover_cannot_edit_a_protected_path() {
    let (_guard, _home) = crate::test_home();
    let done = take_over(json!({"outcome": "done", "summary": "Without it."}));
    let edits = vec![write_doc("docs/dev/WORKFLOW.md"), write_doc("src/code.rs")];
    let fx = failed_fixture(vec![edits, vec![done]]).await;
    assert_eq!(
        fx.takes_over(TAKEOVER).await.result,
        OutcomeResult::TakenOver
    );
    assert_eq!(fx.last_commit().0, [DOC, "src/code.rs"]);
    let sent = fx.script.sent.lock().expect("sent").last().cloned();
    let sent = serde_json::to_string(&sent).expect("json");
    assert!(sent.contains("WORKFLOW.md is protected"), "{sent}");
}

#[tokio::test]
async fn a_secret_stays_out_of_the_brief_and_the_entry() {
    let (_guard, _home) = crate::test_home();
    let key = "sk-ant-api03-zyxwvutsrqponmlkjihgfedcba9876543210";
    let said = format!("Seen: {key}");
    let refine = decide(json!({"decision": "refine", "reason": said}));
    let done = take_over(json!({"outcome": "done", "summary": said}));
    let fx = failed_fixture(vec![vec![refine], vec![done]]).await;
    commit_in(&fx.worktree, DOC, &format!("The plan. {said}\n"));

    assert_eq!(fx.escalate().await.result, OutcomeResult::Refined);
    assert_eq!(
        fx.takes_over(TAKEOVER).await.result,
        OutcomeResult::TakenOver
    );
    for step in [ESCALATE, TAKEOVER] {
        let brief = fx.brief(step);
        assert!(brief.contains("The plan. Seen: "), "{brief}");
        assert!(!brief.contains(key), "{step}: {brief}");
    }
    let doc = fx.doc();
    let (plan, entries) = doc.split_once("### Escalation — ").expect("the entry");
    assert!(plan.contains(key), "the person's own text stays");
    assert_eq!(entries.matches("Seen: ").count(), 2, "{entries}");
    assert!(!entries.contains(key), "{entries}");
}

/// What the model was told of its first call.
fn first_result(fx: &Fixture) -> String {
    let sent = fx.script.sent.lock().expect("sent");
    let results = sent[1].last().and_then(|m| m.tool_results.as_ref());
    results.expect("a result")[0].content.clone()
}

#[tokio::test]
async fn an_architects_commands_run_in_a_sandbox() {
    let (_guard, _home) = crate::test_home();
    // The model edits, looks at it from a command, and changes more by one.
    let look = "pwd; cat src/made.rs half.rs; echo by hand > src/more.rs";
    let steps = |end: AiEvent| vec![vec![write_doc("src/made.rs"), command(look)], vec![end]];
    let done = take_over(json!({"outcome": "done", "summary": "It is done."}));
    let mut fx = failed_fixture(steps(done)).await;
    watch_manifest(&fx);
    let (mut fx2, fake) = super::gates::sandboxed(fx);
    let report = fx2.takes_over(TAKEOVER).await;
    assert_eq!(report.result, OutcomeResult::TakenOver, "{report:?}");
    let (names, _) = fx2.last_commit();
    assert_eq!(names, [DOC, "src/made.rs", "src/more.rs"]);
    let sent = fx2.script.sent.lock().expect("sent")[1].clone();
    let results = sent.last().and_then(|m| m.tool_results.clone());
    let said = &results.expect("results")[1].content;
    assert!(said.contains("/home/checkout\n# Phase 1\n"), "{said}");
    assert!(said.ends_with("\nfn\n"), "{said}");
    assert!(!said.contains(&*fx2.worktree.to_string_lossy()), "{said}");
    assert!(fake.sandboxes().is_empty(), "the step's end removes it");
    // Its build cache is not the one that the gates build with.
    let calls = fake.calls.lock().expect("calls").clone();
    let creates: Vec<_> = calls.iter().filter(|argv| argv[0] == "create").collect();
    let [create] = &creates[..] else {
        panic!("one create: {creates:?}");
    };
    assert!(
        create.iter().any(|arg| arg.ends_with("/architect:/cache")),
        "{create:?}"
    );

    // A manifest that a command changed waits for a person all the same.
    let done = take_over(json!({"outcome": "done", "summary": "More."}));
    *fx2.script.replies.lock().expect("replies") =
        vec![vec![command("echo x > Cargo.toml")], vec![done]];
    let report = fx2.takes_over("p01-takeover-2").await;
    let waits = matches!(
        &report.result,
        OutcomeResult::Proposed {
            gate: ParkGate::Dependency,
            ..
        }
    );
    assert!(waits, "{report:?}");

    // What the other steps' commands change does not stay.
    for (step, kind) in [
        ("p01-escalate-1", StepKind::Escalate),
        ("p01-draft-2", StepKind::Draft),
    ] {
        fx = failed_fixture(vec![]).await;
        let (on, fake) = super::gates::sandboxed(fx);
        fx2 = on;
        let end = match kind {
            StepKind::Escalate => decide(json!({"decision": "refine", "reason": "x"})),
            _ => submit(json!({"outcome": "blocked", "blocker": "x"})),
        };
        *fx2.script.replies.lock().expect("replies") =
            vec![vec![command("pwd; echo x > src.rs; ls")], vec![end]];
        fx2.script.sent.lock().expect("sent").clear();
        let start = fx2.head();
        fx2.runner.run(&fx2.state, &a_step(step, kind), None).await;
        let said = first_result(&fx2);
        assert!(said.contains("/home/checkout\n"), "{step}: {said}");
        assert!(said.contains("src.rs"), "{step}: {said}");
        assert!(!fx2.worktree.join("src.rs").exists(), "{step}");
        let kept = git(&fx2.repo, &["diff", "--name-only", &start, BRANCH]);
        assert!(!kept.contains("src.rs"), "{step}: {kept}");
        assert!(fake.sandboxes().is_empty(), "{step}");
    }
}

#[tokio::test]
async fn a_takeover_works_in_a_cloud_sandbox() {
    let (_guard, _home) = crate::test_home();
    let done = take_over(json!({"outcome": "done", "summary": "It is done."}));
    let replies = vec![vec![command("cat half.rs; echo x > made.rs")], vec![done]];
    let (mut fx, fake) = super::gates::sandboxed(failed_fixture(replies).await);
    let mut config = (*fx.runner.config.current()).clone();
    let sky = crate::config::SandboxProfile {
        cloud: Some(Default::default()),
        ..Default::default()
    };
    config.sandbox.profile.insert("sky".into(), sky);
    config.factory.sandboxes.local = 0;
    config.factory.sandboxes.cloud = 1;
    config.factory.sandboxes.cloud_profile = Some("sky".into());
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let report = fx.takes_over(TAKEOVER).await;
    assert_eq!(report.result, OutcomeResult::TakenOver, "{report:?}");
    assert_eq!(first_result(&fx), "exit 0\nfn\n");
    assert_eq!(fx.last_commit().0, [DOC, "made.rs"]);
    let calls = fake.calls.lock().expect("calls").clone();
    let names = |argv: &&Vec<String>| argv.iter().any(|arg| arg.starts_with("de-cloud-factory-"));
    let named: Vec<_> = calls.iter().filter(names).collect();
    assert!(named.len() > 4, "{calls:?}");
    assert!(named.iter().all(|argv| argv[0] == "--cloud"), "{named:?}");
}

#[tokio::test]
async fn an_architect_without_a_sandbox_is_not_called() {
    let (_guard, _home) = crate::test_home();
    for (step, kind) in [
        (ESCALATE, StepKind::Escalate),
        (TAKEOVER, StepKind::Takeover),
        ("p01-draft-2", StepKind::Draft),
    ] {
        let (mut fx, _fake) = super::gates::sandboxed(failed_fixture(vec![]).await);
        let start = fx.head();
        let mut config = (*fx.runner.config.current()).clone();
        config.factory.sandboxes.local_profile = "nope".into();
        fx.runner.config = Arc::new(ConfigHandle::new(config));
        let report = fx.runner.run(&fx.state, &a_step(step, kind), None).await;
        assert!(blocker_of(&report).contains("nope"), "{report:?}");
        assert_eq!((fx.calls(), fx.head()), (0, start), "{step}");
        fx.assert_clean();
    }
}
