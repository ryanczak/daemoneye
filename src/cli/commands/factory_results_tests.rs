use super::*;
use crate::factory::facts::Found;
use crate::factory::results::Rejection;
use crate::factory::roles::Severity;

fn phase(id: &str) -> PhaseResult {
    PhaseResult {
        run: "r1".into(),
        repo: "/home/me/web".into(),
        phase_id: id.into(),
        model: "glm".into(),
        gates_first: Some(true),
        approved_first: Some(true),
        approved: true,
        findings: Some(Vec::new()),
        size: Some(PhaseSize {
            files: 4,
            added: 100,
            removed: 20,
            tag: Some("m".into()),
        }),
        spent: [
            (
                Part::Executor,
                Spent {
                    secs: 600.0,
                    turns: 10,
                    used: crate::factory::facts::Used {
                        calls: 30,
                        tokens_in: 2_000_000,
                        tokens_cached: 1_000_000,
                        tokens_out: 4_000,
                        model_secs: 300.0,
                        check_secs: 150.0,
                        command_secs: 60.0,
                    },
                    ..Spent::default()
                },
            ),
            (
                Part::Reviewer,
                Spent {
                    cost_usd: 0.5,
                    secs: 60.0,
                    ..Spent::default()
                },
            ),
        ]
        .into(),
        ..PhaseResult::default()
    }
}

/// Each figure stands with the number of phases behind it.
#[test]
fn the_results_answer_their_questions() {
    let found = |kind, severity| Found { kind, severity };
    let hard = PhaseResult {
        gates_first: Some(false),
        approved_first: Some(false),
        bounced: 2,
        bounced_for_doc: 1,
        taken_over: true,
        ends: vec!["blocked".into(), "blocked".into(), "out of turns".into()],
        failed_gates: vec!["lint".into()],
        findings: Some(vec![
            found(FindingKind::Bug, Severity::Major),
            found(FindingKind::Bug, Severity::Minor),
            found(FindingKind::DocWrong, Severity::Major),
        ]),
        ..phase("phase-02")
    };
    let other = PhaseResult {
        model: String::new(),
        thinking: None,
        findings: None,
        size: None,
        approved: false,
        approved_first: None,
        repo: "/elsewhere\u{1b}[2J".into(),
        spent: BTreeMap::new(),
        ..phase("phase-03")
    };
    let results = Results {
        phases: vec![phase("phase-01"), hard, other],
        rejections: vec![Rejection {
            run: "r1".into(),
            phases: vec!["phase-01".into(), "phase-02".into()],
            is_milestone: true,
            note: Some("too\nslow".into()),
        }],
    };
    let projects = [Project {
        name: "web".into(),
        repo: "/home/me/web".into(),
        added: chrono::Utc::now(),
    }];
    let said = render_results(&results, &projects);
    for part in [
        "glm, thinking not set: 2 phases\n",
        "gates green the first time 1 of 2 · approved at the first review 1 of 2 · \
         sent back 2 times (1 for a wrong doc) · taken over by the architect 1 of 2\n",
        "steps ended: blocked 2, out of turns 1 · gates failed: lint 1\n",
        "a bug 2, the doc was wrong 1, in 2 reviewed phases\n",
        "11m a phase: executor 10m · reviewer 1m\n",
        "50 % in the model, 25 % in checks, 10 % in commands · 10 turns, 30 calls, \
         2.0M tokens in (50 % cached) and 4k out a phase\n",
        "$0.50 a phase: reviewer $0.50\n",
        "4 files, +100 −20 lines a phase, of 2 phases · sizes m 2\n",
        "model not recorded: 1 phase\n",
        "  web  r1  phase-01  approved  11m  $0.50  size m, 4 files +100 −20\n",
        "phase-02  approved after a takeover  ",
        "phase-03  not approved  ",
        "What you sent back\n  r1  the milestone with phase-01, phase-02: too slow\n",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    let mut twice = phase("phase-01");
    (twice.bounced, twice.approved_first) = (2, Some(false));
    let plan = Rejection {
        run: "r1".into(),
        phases: Vec::new(),
        is_milestone: false,
        note: None,
    };
    let of = Results {
        phases: vec![twice],
        rejections: vec![plan],
    };
    let more = render_results(&of, &projects);
    for part in ["approved, sent back 2 times", "r1  the plan: no note"] {
        assert!(more.contains(part), "{part} in {more}");
    }
    assert!(!said.contains('\u{1b}'), "{said:?}");
    assert_eq!(
        render_results(&Results::default(), &projects),
        "no phase has results yet\n"
    );
}

#[test]
fn a_project_a_run_or_a_model_is_picked() {
    use crate::factory::facts::StepFacts;
    use crate::factory::ledger::{DispatchStatus, OutcomeResult, ParkGate, StepKind};
    use crate::factory::{Action, AnswerKind};
    let ts = chrono::Utc::now();
    let run = |id: &str, repo: &str, model: &str| {
        let status = DispatchStatus::HardFail;
        let records = vec![
            LedgerRecord::RunStarted {
                ts,
                run: id.into(),
                repo: repo.into(),
                milestone: "m".into(),
                branch: "b".into(),
                base_sha: "a".into(),
                goal: None,
            },
            LedgerRecord::StepIntent {
                ts,
                step: "s".into(),
                phase: 1,
                kind: StepKind::Dispatch,
            },
            LedgerRecord::StepOutcome {
                ts,
                step: "s".into(),
                cost_usd: 0.0,
                result: OutcomeResult::Dispatched { status },
                facts: Some(Box::new(StepFacts {
                    model: model.into(),
                    ..StepFacts::default()
                })),
            },
            LedgerRecord::Parked {
                ts,
                park: "p".into(),
                gate: ParkGate::Blocker,
                detail: "d".into(),
                resume: Action::Done,
                budget: None,
            },
            LedgerRecord::Answered {
                ts,
                park: "p".into(),
                answer: AnswerKind::Reject,
                note: Some("no".into()),
            },
        ];
        (RunId::parse(id).expect("an id"), records)
    };
    let (one, two) = ("r20261201-000000-aaaa", "r20261202-000000-bbbb");
    let runs = [run(one, "/web", "GLM-5"), run(two, "/api", "other")];
    let projects = [Project {
        name: "web".into(),
        repo: "/web".into(),
        added: ts,
    }];
    let picked = |what, model| {
        let of = pick(&runs, &projects, what, model)?;
        assert_eq!(of.phases.len(), of.rejections.len());
        Some(of.phases.into_iter().map(|p| p.run).collect::<Vec<_>>())
    };
    let some = |ids: &[&str]| Some(ids.iter().map(|id| id.to_string()).collect::<Vec<_>>());
    assert_eq!(picked(None, None), some(&[one, two]));
    assert_eq!(picked(Some("web"), None), some(&[one]));
    assert_eq!(picked(Some(two), None), some(&[two]));
    assert_eq!(picked(None, Some("glm")), some(&[one]));
    assert_eq!(picked(Some("web"), Some("other")), some(&[]));
    assert_eq!(picked(Some("nope"), None), None);
}
