//! DaemonEye's own executor, over a scripted model, and once over a real one.

use super::executor::{commit_in, drafted_fixture, watch_manifest};
use super::*;
use crate::daemon::factory::sandbox_fake::FakeSbx;
use crate::factory::ledger::DispatchStatus;

pub(super) const FIRST: &str = "p01-dispatch-1";
pub(super) const SECOND: &str = "p01-dispatch-2";

pub(super) fn tool(name: &str, arguments: serde_json::Value) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: name.into(),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: name.into(),
            arguments,
        },
    })
}

pub(super) fn done() -> AiEvent {
    tool(
        "submit_work",
        json!({"outcome": "done", "summary": "It is there.", "notes": "Look at made.rs."}),
    )
}

/// The reply that ends a phase of one task. The first `done` is answered with
/// the look at the work.
pub(super) fn finish() -> Vec<AiEvent> {
    let all = json!({"tasks": [{"id": 1, "state": "done"}]});
    vec![tool("update_tasks", all), done(), done()]
}

fn stuck() -> AiEvent {
    let blocker = "The doc names no file.";
    tool(
        "submit_work",
        json!({"outcome": "blocked", "blocker": blocker}),
    )
}

/// A drafted phase, and what the executor's model says.
pub(super) fn native(replies: Vec<Vec<AiEvent>>) -> Fixture {
    let mut fx = drafted_fixture();
    fx.set(|config| config.factory.executor.native = true);
    fx.says(replies);
    fx
}

impl Fixture {
    pub(super) fn set(&mut self, change: impl FnOnce(&mut Config)) {
        let mut config = (*self.runner.config.current()).clone();
        change(&mut config);
        self.runner.config = Arc::new(ConfigHandle::new(config));
    }

    pub(super) fn says(&self, replies: Vec<Vec<AiEvent>>) {
        *self.script.replies.lock().expect("replies") = replies;
        self.script.sent.lock().expect("sent").clear();
    }

    /// The run's record has the dispatch that ended with `report`.
    pub(super) fn records(&mut self, n: u32, report: StepReport) {
        let step = format!("p01-dispatch-{n}");
        self.state.intents.insert((1, StepKind::Dispatch), n);
        self.state
            .outcomes
            .insert(step.clone(), report.result.clone());
        self.state.finished_steps.push(step);
    }

    /// What the tools said to the model's first reply.
    pub(super) fn told(&self) -> Vec<String> {
        let sent = self.script.sent.lock().expect("sent");
        let results = sent[1].last().and_then(|m| m.tool_results.clone());
        let results = results.expect("results").into_iter();
        results.map(|r| r.content).collect()
    }
}

pub(super) fn status_of(report: &StepReport) -> DispatchStatus {
    match report.result {
        OutcomeResult::Dispatched { status } => status,
        ref other => panic!("no dispatch: {other:?}"),
    }
}

#[tokio::test]
async fn the_executors_work_is_one_commit_with_its_word_in_the_doc() {
    let (_guard, _home) = crate::test_home();
    let fx = native(vec![
        vec![
            write_doc("made.rs"),
            command("echo by hand > src.rs; pwd"),
            tool(
                "update_tasks",
                json!({"tasks": [{"id": 1, "state": "done"}]}),
            ),
        ],
        finish(),
    ]);
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert!((report.cost_usd - 2.0).abs() < 1e-9, "{}", report.cost_usd);
    let files = [DOC, "made.rs", "src.rs"].map(String::from).to_vec();
    assert_eq!(fx.last_commit(), (files, start));
    assert_eq!(fx.subject(), "feat: phase 01 t");
    assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    let doc = git(&fx.repo, &["show", &format!("{BRANCH}:{DOC}")]);
    let (_, entry) = doc.split_once("### Executor — ").expect("the entry");
    for part in ["(factory executor, m)", "It is there.", "Look at made.rs."] {
        assert!(entry.contains(part), "{part}: {entry}");
    }

    let seen = fx.script.seen.lock().expect("seen")[0].1.clone();
    let tools = [
        "read_file",
        "edit_file",
        "run_terminal_command",
        "submit_work",
        "update_tasks",
        "run_checks",
    ];
    assert_eq!(seen, tools);
    let brief = fx.brief(FIRST);
    for part in [
        "The plan.",
        "Be good.",
        "- test: `true`",
        "No file changed.",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
    assert!(!brief.contains("tried before"), "{brief}");
    let run_dir = fx.dir.path().join("factory").join(RUN);
    let kept = crate::factory::step_dir::tasks_of(&run_dir, FIRST).expect("read");
    assert!(kept.expect("the list").render().starts_with("[x] 1. "));
    // rexyMCP has no part in it.
    assert!(fx.executor.called("execute_phase").is_empty());
}

#[tokio::test]
async fn work_that_did_not_get_done_stays_and_goes_to_the_architect() {
    let (_guard, _home) = crate::test_home();
    let bad = || tool("submit_work", json!({"outcome": "maybe"}));
    let cases = [
        (vec![vec![stuck()]], "names no file"),
        (vec![vec![bad()], vec![bad()]], "invalid result"),
        (vec![vec![], vec![]], "no tool call"),
    ];
    let mut all: Vec<_> = (cases.into_iter())
        .map(|(ends, why)| (ends, why, DispatchStatus::HardFail, 1200))
        .collect();
    all.push((
        vec![],
        "used all the turns",
        DispatchStatus::BudgetExceeded,
        1,
    ));
    for (ends, why, status, max_turns) in all {
        let mut replies = vec![vec![write_doc("half.rs")]];
        replies.extend(ends);
        let mut fx = native(replies);
        fx.set(|config| config.factory.executor.max_turns = max_turns);
        let report = fx.dispatch(FIRST).await;
        assert_eq!(status_of(&report), status, "{why}");
        assert_eq!(fx.last_commit().0, ["half.rs"], "{why}");
        assert_eq!(fx.subject(), "wip: phase 01 t");
        fx.records(1, report);
        let run_dir = fx.dir.path().join("factory").join(RUN);
        let words = escalate::executor_words(&fx.state, 1, &run_dir);
        let words = words.expect("its words");
        assert!(words.contains(why), "{why}: {words}");
    }
}

#[tokio::test]
async fn what_is_not_about_the_work_parks_and_keeps_it() {
    let (_guard, _home) = crate::test_home();
    let broken = AiEvent::Error("connection refused".into());
    for (ends, cap, expected) in [
        (vec![vec![broken]], 0.0, ParkGate::Infra),
        (vec![], 1.0, ParkGate::Budget),
    ] {
        let mut replies = vec![vec![write_doc("half.rs")]];
        replies.extend(ends);
        let mut fx = native(replies);
        fx.set(|config| config.factory.cost_cap_usd = cap);
        let report = fx.dispatch(FIRST).await;
        match &report.result {
            OutcomeResult::Park { gate, detail } => {
                assert_eq!(*gate, expected, "{detail}");
                assert!(detail.contains("the work so far is committed"), "{detail}");
            }
            other => panic!("{expected:?}: {other:?}"),
        }
        assert_eq!(fx.last_commit().0, ["half.rs"]);
        assert!(!fx.step_dir(FIRST).join("executor.json").exists());
    }
}

#[tokio::test]
async fn the_next_try_goes_on_from_the_last() {
    let (_guard, _home) = crate::test_home();
    let doc = "# Phase 1\nThe plan.\n\n## Spec\n\n1. **One** — a.\n2. **Two** — b.\n";
    let half = tool(
        "update_tasks",
        json!({"tasks": [{"id": 1, "state": "done"}], "add": ["Mine"]}),
    );
    let mut fx = native(vec![vec![write_doc("half.rs"), half], vec![stuck()]]);
    commit_in(&fx.worktree, DOC, doc);
    let base = fx.head();
    let report = fx.dispatch(FIRST).await;
    fx.records(1, report);
    let all = json!({"tasks": [{"id": 2, "state": "done"}, {"id": 3, "state": "done"}]});
    fx.says(vec![vec![tool("update_tasks", all), done(), done()]]);
    let report = fx.dispatch(SECOND).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let brief = fx.brief(SECOND);
    for part in [
        &format!("began at commit {base}"),
        "half.rs",
        "names no file",
        "tried before",
        "[x] 1. One\n[ ] 2. Two\n[ ] 3. Mine\n",
    ] {
        assert!(brief.contains(part), "{part}: {brief}");
    }
}

#[tokio::test]
async fn a_manifest_the_executor_changes_waits_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let change = || command("echo '[dependencies]' > Cargo.toml; echo 'x = \"1\"' >> Cargo.toml");
    for end in [finish(), vec![stuck()]] {
        let fx = native(vec![vec![change()], end]);
        watch_manifest(&fx);
        let report = fx.dispatch(FIRST).await;
        let waits = matches!(
            &report.result,
            OutcomeResult::Proposed { gate: ParkGate::Dependency, outcome, .. }
                if matches!(**outcome, OutcomeResult::Dispatched { .. })
        );
        assert!(waits, "{report:?}");
    }
}

#[tokio::test]
async fn nobody_writes_code_on_the_host_unless_a_person_said_so() {
    let (_guard, _home) = crate::test_home();
    for (step, kind, own) in [
        (FIRST, StepKind::Dispatch, true),
        (FIRST, StepKind::Dispatch, false),
        ("p01-takeover-1", StepKind::Takeover, false),
    ] {
        let mut fx = native(vec![]);
        fx.set(|config| {
            config.factory.executor.native = own;
            config.factory.executor.allow_host = false;
        });
        let start = fx.head();
        let report = fx.runner.run(&fx.state, &a_step(step, kind), None).await;
        let OutcomeResult::Park { gate, detail } = &report.result else {
            panic!("{kind:?}: {report:?}");
        };
        assert_eq!(*gate, ParkGate::Blocker);
        for way_out in ["[sandbox] enabled = true", "allow_host = true"] {
            assert!(detail.contains(way_out), "{detail}");
        }
        assert_eq!((fx.calls(), fx.head()), (0, start));
        assert!(fx.executor.called("execute_phase").is_empty());
    }
}

/// [`native`] with the sandbox on and no leave for the host.
pub(super) fn in_a_sandbox(replies: Vec<Vec<AiEvent>>) -> (Fixture, FakeSbx) {
    let mut fx = native(replies);
    fx.set(|config| config.factory.executor.allow_host = false);
    super::gates::sandboxed(fx)
}

/// It reads an edit and what the last phase built, then changes a file.
fn look() -> AiEvent {
    command("pwd; cat made.rs; ls built 2>&1; touch built; echo by hand > src.rs")
}

#[tokio::test]
async fn its_commands_run_in_a_sandbox_that_the_run_keeps() {
    let (_guard, _home) = crate::test_home();
    let steps = || vec![vec![write_doc("made.rs"), look()], finish()];
    let (mut fx, fake) = in_a_sandbox(steps());
    put(&fx.worktree, ".gitignore", "built\n");
    commit_in(&fx.worktree, ".gitignore", "built\n");
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert_eq!(fx.last_commit().0, [DOC, "made.rs", "src.rs"]);
    let said = fx.told()[1].clone();
    assert!(said.contains("/home/checkout\n# Phase 1\n"), "{said}");
    let first = fake.sandboxes();
    assert_eq!(first.len(), 1, "it stays for the next phase");
    let calls = fake.calls.lock().expect("calls").clone();
    let network = calls
        .iter()
        .any(|argv| argv[0] == "policy" && argv[1] == "allow");
    assert!(!network, "its model is called from this host: {calls:?}");
    let create = calls.iter().find(|argv| argv[0] == "create");
    let cache = |arg: &String| arg.ends_with("/executor:/cache");
    assert!(create.expect("a create").iter().any(cache), "{create:?}");

    // The next one is in the same sandbox, at the branch as it is then.
    fx.records(1, report);
    commit_in(&fx.worktree, "made.rs", "newer\n");
    fx.says(vec![vec![look()], finish()]);
    let report = fx.dispatch(SECOND).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let said = fx.told()[0].clone();
    assert!(said.contains("/home/checkout\nnewer\n"), "{said}");
    assert_eq!(fake.sandboxes(), first);

    // One that is gone is made again.
    std::fs::remove_dir_all(fake.home(&first[0]).parent().expect("it")).expect("gone");
    fx.records(2, report);
    fx.says(vec![vec![look()], finish()]);
    let report = fx.dispatch("p01-dispatch-3").await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert_ne!(fake.sandboxes(), first);
    fx.runner.release(RUN).await;
    assert!(fake.sandboxes().is_empty(), "the drive's end removes it");
}

#[tokio::test]
async fn its_commands_can_run_in_the_cloud() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, fake) = in_a_sandbox(vec![vec![write_doc("made.rs"), look()], finish()]);
    fx.set(|config| {
        let sky = crate::config::SandboxProfile {
            cloud: Some(Default::default()),
            ..Default::default()
        };
        config.sandbox.profile.insert("sky".into(), sky);
        config.factory.sandboxes.local = 0;
        config.factory.sandboxes.cloud = 1;
        config.factory.sandboxes.cloud_profile = Some("sky".into());
    });
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete, "{report:?}");
    let files = fx.last_commit().0;
    assert!(files.contains(&"src.rs".to_string()), "{files:?}");
    let there = fake.sandboxes();
    assert!(there[0].starts_with("de-cloud-factory-"), "{there:?}");
}

#[tokio::test]
async fn without_the_sandbox_it_needs_the_model_is_not_called() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, _fake) = in_a_sandbox(vec![]);
    fx.set(|config| config.factory.sandboxes.local_profile = "nope".into());
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    let parked = matches!(
        &report.result,
        OutcomeResult::Park { gate: ParkGate::Blocker, detail } if detail.contains("nope")
    );
    assert!(parked, "{report:?}");
    assert_eq!((fx.calls(), fx.head()), (0, start));
}

/// The fix and the check follow a reply that changed a file, on the worktree
/// itself, and `run_checks` knows what they left.
#[tokio::test]
async fn the_repositorys_checks_run_while_it_works() {
    let (_guard, _home) = crate::test_home();
    let checks = |args| tool("run_checks", args);
    let mut fx = native(vec![
        vec![write_doc("made.rs")],
        vec![checks(json!({})), checks(json!({"checks": ["lint"]}))],
        vec![done()],
        vec![
            write_doc("named.rs"),
            command("echo 'test a::it_is_so ... ok' > said"),
        ],
        finish(),
    ]);
    fx.commit(
        DOC,
        "# Phase 1\n\n## Acceptance criteria\n\n- [ ] It is so. Check: test `it_is_so`\n\
         - [ ] It is said. Check: run `test -f said`\n- [ ] It reads well. Check: reviewer\n",
    );
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nformat = \"test -f formatted.rs\"\nbuild = \"true\"\n\
         lint = \"test -f named.rs || { echo a wrong name; exit 7; }\"\ntest = \"cat said\"\n\
         fix = \"touch formatted.rs\"\ncheck = \"ls *.rs; exit 1\"\n",
    );
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);

    let told = fx.told();
    for part in [
        "\n\n[After this reply's changes]\n`touch formatted.rs` changed the format of `formatted.rs`",
        "check (`ls *.rs; exit 1`): FAILED, exit 1",
        "formatted.rs\nmade.rs",
    ] {
        assert!(told[0].contains(part), "{part} in {told:?}");
    }
    let told = |reply: usize| {
        let sent = fx.script.sent.lock().expect("sent")[reply].clone();
        let results = sent.last().and_then(|m| m.tool_results.clone());
        results.expect("results")
    };
    let results = told(2);
    for part in [
        "format (`test -f formatted.rs`): passed",
        "a wrong name",
        "test: not run",
    ] {
        assert!(results[0].content.contains(part), "{part} in {results:?}");
    }
    assert!(
        results[1].content.starts_with("Nothing changed since"),
        "{results:?}"
    );
    assert!(!results[1].content.contains("[After"), "{results:?}");
    // The first try to end it was too early.
    let refused = &told(3)[0].content;
    for part in [
        "Error: These tasks",
        "1. Do what the phase doc asks",
        "a wrong name",
    ] {
        assert!(refused.contains(part), "{part} in {refused}");
    }
    assert!(fx.last_commit().0.contains(&"formatted.rs".to_string()));
    let facts = report.facts.as_deref().expect("facts");
    assert_eq!(facts.ended.as_deref(), Some("done"));
    assert!(facts.turns > 0 && facts.used.calls > 0, "{facts:?}");
    let used = &facts.used;
    let spent = [used.model_secs, used.check_secs, used.command_secs];
    assert!(spent.iter().all(|secs| *secs > 0.0), "{facts:?}");

    // The reviewer gets what is left to look at, and only of a step like this.
    fx.records(1, report);
    let run_dir = fx.dir.path().join("factory").join(RUN);
    let doc = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
    let left = |fx: &Fixture| super::super::review::looked_at(&fx.state, 1, &run_dir, &doc).0;
    assert_eq!(left(&fx), ["It reads well. Check: reviewer"]);
    fx.state.finished_steps.push("p01-takeover-1".into());
    assert_eq!(left(&fx), [""; 0]);
    fx.state.finished_steps.push(FIRST.into());
    assert_eq!(left(&fx).len(), 1);
    fx.state.finished_steps.push("p01-dispatch-9".into());
    assert_eq!(left(&fx), [""; 0], "rexyMCP keeps no task list");
}

/// A real model does a small phase in a real sandbox. It needs a running local
/// sbx daemon and an endpoint that speaks OpenAI's protocol and takes any key.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs a model and a running sbx daemon"]
async fn a_real_model_does_a_phase_in_a_sandbox() {
    let var = |name: &str| std::env::var(name).ok();
    let (Some(url), Some(model)) = (
        var("DAEMONEYE_EXECUTOR_URL"),
        var("DAEMONEYE_EXECUTOR_MODEL"),
    ) else {
        println!("skipped: set DAEMONEYE_EXECUTOR_URL and DAEMONEYE_EXECUTOR_MODEL");
        return;
    };
    let real_home = var("HOME").expect("HOME");
    let sbx = crate::shell::which_sbx().expect("sbx");
    let (_guard, _home) = crate::test_home();
    let mut fx = native(vec![]);
    fx.commit(
        DOC,
        "# Phase 1\n\n## Goal\n\nA crate `counts` with one public function in \
         `src/lib.rs`: `words(text: &str) -> usize`, the number of words between white space.\n\n\
         ## Spec\n\n1. **The crate** — `Cargo.toml` (edition 2021, no dependency), \
         `src/lib.rs`, and a `.gitignore` with `/target`.\n2. **The tests** — in `src/lib.rs`: \
         an empty text, one word, words over several lines.\n\n## Acceptance criteria\n\n\
         - [ ] A text without words has none. Check: test `an_empty_text_has_no_words`\n\
         - [ ] There are three tests or more. Check: run \
         `test \"$(grep -c '#\\[test\\]' src/lib.rs)\" -ge 3`\n\
         - [ ] The names say what they are for. Check: reviewer\n\n## Update Log\n",
    );
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"rust\"\n[watch]\nmanifests = []\n",
    );
    let agent = include_str!("../../../../assets/agents/factory-executor/config.toml");
    fx.runner.load_agent = Arc::new(|_| Ok(toml::from_str(agent).expect("the seeded agent")));
    fx.runner.make_client =
        RoleRunner::for_roles(Arc::clone(&fx.runner.config), Path::new("")).make_client;
    let entry = format!(
        "provider = {{ openai = {{ base_url = \"{url}\" }} }}\nmodel = \"{model}\"\n\
         api_key = \"k\"\n"
    );
    let entry = toml::from_str(&entry).expect("the entry");
    fx.set(|config| {
        config.models.insert("executor".into(), entry);
        config.factory.executor.allow_host = false;
        config.factory.executor.max_turns = 80;
    });
    let (fx, path) = super::executor::over_real_sbx(fx, &real_home, &sbx);

    let start = std::time::Instant::now();
    let report = fx.dispatch(FIRST).await;
    println!("{report:?} in {:?}", start.elapsed());
    let step = fx.step_dir(FIRST);
    for name in ["tasks.json", "executor.json", "transcript.json"] {
        let kept = std::fs::read_to_string(step.join(name)).unwrap_or_default();
        println!("--- {name}\n{kept}");
    }
    println!("{}", git(&fx.repo, &["show", BRANCH]));
    fx.runner.release(RUN).await;
    unsafe { std::env::set_var("PATH", path) };
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let lib = git(&fx.repo, &["show", &format!("{BRANCH}:src/lib.rs")]);
    assert!(lib.contains("pub fn words"), "{lib}");
}

/// A person's no takes the work off the branch, and with it what was said of it.
#[tokio::test]
async fn what_was_undone_is_not_told_to_the_next_try() {
    let (_guard, _home) = crate::test_home();
    let doc = "# Phase 1\n\n## Spec\n\n1. **One** — a.\n";
    let ticks = || {
        tool(
            "update_tasks",
            json!({"tasks": [{"id": 1, "state": "done"}]}),
        )
    };
    let change = || command("echo '[dependencies]' > Cargo.toml; echo 'x = \"1\"' >> Cargo.toml");
    let mut fx = native(vec![vec![change(), ticks()], vec![stuck()]]);
    commit_in(&fx.worktree, DOC, doc);
    watch_manifest(&fx);
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    assert!(matches!(report.result, OutcomeResult::Proposed { .. }));
    fx.records(1, report);
    // The architect's next step undoes it, and writes the phase again.
    git(&fx.worktree, &["reset", "-q", "--hard", &start]);
    commit_in(&fx.worktree, DOC, &format!("{doc}Again.\n"));
    fx.says(vec![finish()]);
    fx.dispatch(SECOND).await;
    let brief = fx.brief(SECOND);
    assert!(brief.contains("[ ] 1. One"), "{brief}");
    for part in ["tried before", "names no file", "[x]"] {
        assert!(!brief.contains(part), "{part}: {brief}");
    }
}

/// A person removes it, or a cloud one's time is up.
#[tokio::test]
async fn a_sandbox_that_goes_away_is_no_failure_of_the_executors() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, fake) = in_a_sandbox(vec![]);
    let away = fx.dir.path().join("away");
    let (there, away) = (fake.dir(), away.display().to_string());
    let go = format!("mv {}/de-factory-* {away}", there.display());
    fx.says(vec![vec![write_doc("half.rs"), command(&go)]]);
    let report = fx.dispatch(FIRST).await;
    match &report.result {
        OutcomeResult::Park { gate, detail } => {
            assert_eq!(*gate, ParkGate::Infra, "{detail}");
            for part in ["the work so far is committed", "is gone"] {
                assert!(detail.contains(part), "{part}: {detail}");
            }
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.last_commit().0, ["half.rs"]);
    // The step is done again in a new one, and goes on from there.
    fx.records(1, report);
    fx.says(vec![vec![command("ls")], finish()]);
    let report = fx.dispatch(SECOND).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert!(fx.told()[0].contains("half.rs"));

    // The end of the step can be in the same reply.
    let last = vec![write_doc("more.rs"), command(&format!("{go}2")), done()];
    fx.says(vec![last]);
    fx.records(2, report);
    let report = fx.dispatch("p01-dispatch-3").await;
    let gate = match &report.result {
        OutcomeResult::Park { gate, .. } => *gate,
        other => panic!("{other:?}"),
    };
    assert_eq!(gate, ParkGate::Infra);
}

/// Its work is worth more than the place of its doc.
#[tokio::test]
async fn a_phase_doc_that_the_step_moved_comes_back() {
    let (_guard, _home) = crate::test_home();
    for (end, status) in [
        (finish(), DispatchStatus::Complete),
        (vec![stuck()], DispatchStatus::HardFail),
    ] {
        let away = command(&format!("rm -r {}; echo by hand > src.rs", dir_of(DOC)));
        let fx = native(vec![vec![away], end]);
        let report = fx.dispatch(FIRST).await;
        assert_eq!(status_of(&report), status, "{report:?}");
        let doc = git(&fx.repo, &["show", &format!("{BRANCH}:{DOC}")]);
        assert!(doc.contains("The plan."), "{doc}");
        let is_done = status == DispatchStatus::Complete;
        assert_eq!(doc.contains("### Executor"), is_done);
        assert!(fx.last_commit().0.contains(&"src.rs".to_string()));
    }
}

fn dir_of(path: &str) -> String {
    let dir = Path::new(path).parent().expect("a directory");
    dir.display().to_string()
}

#[tokio::test]
async fn a_secret_stays_out_of_what_the_executor_is_given() {
    let (_guard, _home) = crate::test_home();
    let key = |c: &str| format!("sk-ant-api03-{}", c.repeat(40));
    let fx = native(vec![finish()]);
    let doc = format!("# Phase 1\nThe plan. {}\n", key("a"));
    commit_in(&fx.worktree, DOC, &doc);
    let standards = format!("Be good. {}\n", key("b"));
    commit_in(&fx.worktree, "docs/dev/STANDARDS.md", &standards);
    fx.dispatch(FIRST).await;
    let brief = fx.brief(FIRST);
    assert!(brief.contains("The plan.") && brief.contains("Be good."));
    assert!(!brief.contains("sk-ant-api03"), "{brief}");
}

#[tokio::test]
async fn a_phase_that_the_architect_sent_back_says_so() {
    let (_guard, _home) = crate::test_home();
    let mut fx = native(vec![vec![write_doc("half.rs")], vec![stuck()]]);
    let report = fx.dispatch(FIRST).await;
    fx.records(1, report);
    let step = "p01-escalate-1".to_string();
    fx.state
        .outcomes
        .insert(step.clone(), OutcomeResult::Refined);
    fx.state.finished_steps.push(step.clone());
    fx.state.architect_steps.push(step);
    fx.says(vec![finish()]);
    fx.dispatch(SECOND).await;
    let brief = fx.brief(SECOND);
    assert!(brief.contains("sent the phase back to you"), "{brief}");
}

/// Its list says what was done, and that is gone.
#[tokio::test]
async fn work_that_cannot_be_kept_leaves_no_list() {
    let (_guard, _home) = crate::test_home();
    let away = command("git checkout -q -b elsewhere; echo by hand > src.rs");
    // It ends without a word that could be answered.
    let bad = || tool("submit_work", json!({"outcome": "maybe"}));
    let fx = native(vec![vec![away], vec![bad()], vec![bad()]]);
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    match &report.result {
        OutcomeResult::Park { gate, detail } => {
            assert_eq!(*gate, ParkGate::Blocker);
            assert!(detail.contains("cannot be kept"), "{detail}");
        }
        other => panic!("{other:?}"),
    }
    assert_eq!(fx.head(), start);
    assert!(!fx.step_dir(FIRST).join("tasks.json").exists());
}

/// It is told once what is wrong. When that does not help the architect gets
/// the phase, with what was done and what was tried.
#[tokio::test]
async fn a_stuck_executor_goes_to_the_architect() {
    let (_guard, _home) = crate::test_home();
    let look = |n: usize| vec![command(&format!("echo look {n}"))];
    let mut replies = vec![vec![write_doc("half.rs")]];
    replies.extend((0..9).map(look));
    let mut fx = native(replies);
    fx.set(|config| config.factory.executor.stall_replies = 6);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::HardFail);
    assert_eq!(fx.last_commit().0, ["half.rs"]);
    assert_eq!(fx.calls(), 7, "one that wrote, and six that looked");
    let sent = fx.script.sent.lock().expect("sent").clone();
    let told = |at: usize| format!("{:?}", sent[at].last()).contains("changed no file but");
    assert!(told(4), "after the third: {:?}", sent[4].last());
    assert!((0..7).filter(|at| told(*at)).count() == 1, "once");
    fx.records(1, report);
    let run_dir = fx.dir.path().join("factory").join(RUN);
    let words = escalate::executor_words(&fx.state, 1, &run_dir).expect("its words");
    for part in ["it was stuck", "6 replies in a row", "echo look 5"] {
        assert!(words.contains(part), "{part}: {words}");
    }
}

/// From the doc to the step's end, and from there to the reviewer.
#[tokio::test]
async fn the_docs_criteria_reach_the_executor_and_the_reviewer() {
    let (_guard, _home) = crate::test_home();
    let easier = "# Phase 1\n\n## Acceptance criteria\n\n- [x] All. Check: gates\n";
    let easier = command(&format!("printf '{easier}' > {DOC}; touch made.rs"));
    let mut fx = native(vec![
        finish(),
        vec![command("touch there")],
        vec![easier],
        finish(),
    ]);
    let list = "- [ ] It is there. Check: run `test -f there`\n\
                - [ ] It reads well. Check: reviewer\n- [ ] It is old.\n\
                - [ ] It works. Check: test `it_works`\n";
    put(&fx.worktree, "src/a_test.rs", "fn it_works() {}\n");
    fx.commit(
        DOC,
        &format!("# Phase 1\n\n## Acceptance criteria\n\n{list}"),
    );
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let refused = format!("{:?}", fx.script.sent.lock().expect("sent")[1].last());
    for part in ["do not hold", "It is there.", "test -f there"] {
        assert!(refused.contains(part), "{part} in {refused}");
    }
    let doc = git(&fx.repo, &["show", &format!("{BRANCH}:{DOC}")]);
    assert!(doc.contains(list), "they are not its to change: {doc}");
    assert!(doc.contains("### Executor — "), "{doc}");

    fx.records(1, report);
    fx.state.outcomes.insert(
        "p01-gates-1".into(),
        OutcomeResult::Gates {
            passed: true,
            summary: "all".into(),
        },
    );
    fx.state.finished_steps.push("p01-gates-1".into());
    fx.says(vec![vec![verdict("approved")]]);
    let step = a_step("p01-review-1", StepKind::Review);
    fx.runner.run(&fx.state, &step, None).await;
    let brief = fx.brief("p01-review-1");
    let (_, left) = brief.split_once("that no check covered").expect("the list");
    let (left, _) = left.split_once("## Diff").expect("its end");
    for part in ["It reads well.", "It is old."] {
        assert!(left.contains(part), "{part} in {left}");
    }
    assert!(!left.contains("It is there."), "{left}");
    let (_, tests) = brief
        .split_once("only that the code has the name")
        .expect("the tests");
    let (tests, _) = tests.split_once("## Diff").expect("their end");
    assert!(tests.contains("- it_works\n"), "{tests}");
}

#[tokio::test]
async fn a_setup_that_failed_is_told_at_the_start() {
    let (_guard, _home) = crate::test_home();
    let fx = native(vec![finish()]);
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nsetup = [\"test -f made.rs || { echo no net; exit 3; }\"]\n\
         format = \"true\"\nbuild = \"true\"\nlint = \"true\"\ntest = \"true\"\n",
    );
    fx.says(vec![vec![write_doc("made.rs")], finish()]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let told = fx.script.sent.lock().expect("sent")[0][0].content.clone();
    for part in ["setup failed before you began", "no net"] {
        assert!(told.contains(part), "{part} in {told}");
    }
}

/// A change to try a test out is undone, and the fix before it goes too.
#[tokio::test]
async fn a_command_that_undoes_more_than_the_last_change_is_told() {
    let (_guard, _home) = crate::test_home();
    let commit = "echo 1 > a.rs; echo 1 > b.rs; git add a.rs b.rs; git commit -qm a";
    let fx = native(vec![
        vec![command(commit)],
        vec![command("echo fix >> a.rs")],
        vec![command("echo b >> b.rs")],
        vec![command("echo break >> a.rs")],
        vec![command("git checkout -- a.rs")],
        finish(),
    ]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let sent = fx.script.sent.lock().expect("sent").clone();
    let told = |call: usize| format!("{:?}", sent[call].last().expect("one"));
    assert!(told(5).contains("- `a.rs`: your last 2"), "{}", told(5));
    assert!(!told(5).contains("b.rs"), "{}", told(5));
    for call in 1..5 {
        assert!(!told(call).contains("are gone"), "{}", told(call));
    }
}

/// Green gates show neither a wrong edge case nor a report that points at what
/// nobody can see, so work that passes is read once more by who made it.
#[tokio::test]
async fn work_that_passes_is_read_once_more_before_it_is_done() {
    let (_guard, _home) = crate::test_home();
    let all = json!({"tasks": [{"id": 1, "state": "done"}]});
    let fx = native(vec![
        vec![write_doc("made.rs"), tool("update_tasks", all), done()],
        vec![write_doc("edge.rs"), done()],
    ]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let said = fx.told().pop().expect("an answer");
    for part in ["Error: ", "not submitted yet", "copied", "- `made.rs`"] {
        assert!(said.contains(part), "{part}: {said}");
    }
    let files = [DOC, "edge.rs", "made.rs"].map(String::from);
    assert_eq!(fx.last_commit().0, files);

    // There is nothing to read when nothing changed.
    let all = json!({"tasks": [{"id": 1, "state": "done"}]});
    let fx = native(vec![vec![tool("update_tasks", all), done()]]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
}

/// An executor of rexyMCP did all of a phase on a branch of its own, and
/// nothing of it could be kept.
#[tokio::test]
async fn work_on_a_branch_of_its_own_comes_back_to_the_runs() {
    let (_guard, _home) = crate::test_home();
    let own = "git checkout -q -b mine && echo 1 > made.rs && git add made.rs && \
               git -c user.name=a -c user.email=a@example.invalid commit -q -m own";
    let back = format!("git symbolic-ref HEAD refs/heads/{BRANCH}");
    let all = json!({"tasks": [{"id": 1, "state": "done"}]});
    let fx = native(vec![
        vec![command(own), tool("update_tasks", all), stuck()],
        vec![command(&back), done(), done()],
    ]);
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    let said = fx.told().pop().expect("an answer");
    for part in ["HEAD is on mine", &back] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let files = [DOC, "made.rs"].map(String::from).to_vec();
    assert_eq!(fx.last_commit(), (files, start));
}
