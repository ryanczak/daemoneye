//! The gates' step.

use super::*;
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::daemon::executor::ghost_sandbox::test_support::{enabled_sbx, run as vm_run};
use crate::daemon::factory::sandbox_fake::FakeSbx;

const STEP: &str = "p01-gates-1";

/// A run whose repository has `test` as its test gate.
fn gated_fixture(test: &str) -> Fixture {
    let fx = fixture(vec![]);
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        &format!(
            "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
             lint = \"true\"\ntest = \"{test}\"\n"
        ),
    );
    fx.commit("one.rs", "fn one() {}\n");
    fx
}

impl Fixture {
    async fn gates(&self) -> (bool, String) {
        let step = a_step(STEP, StepKind::Gates);
        let report = self.runner.run(&self.state, &step, None).await;
        assert!(report.cost_usd.abs() < 1e-9);
        let kept = self.runner.reconcile(&self.state, &step).await;
        assert_eq!(kept.map(|r| r.result).as_ref(), Some(&report.result));
        match report.result {
            OutcomeResult::Gates { passed, summary } => (passed, summary),
            other => panic!("expected gates, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn gates_run_on_the_branchs_commit() {
    let (_guard, _home) = crate::test_home();
    for (test, expected) in [("cat one.rs", true), ("echo no luck; cat two.rs", false)] {
        let fx = gated_fixture(test);
        let (passed, summary) = fx.gates().await;
        assert_eq!(passed, expected, "{summary}");
        assert!(
            summary.starts_with(&format!("commit {}\n", fx.head())),
            "{summary}"
        );
        assert_eq!(summary.contains("no luck"), !expected, "{summary}");
        let work = fx.step_dir(STEP).join("gates-1");
        assert!(work.join("logs/03-test.log").is_file());
        assert!(!work.join("checkout").exists());
        assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    }
}

#[tokio::test]
async fn gates_that_were_cut_off_run_again() {
    let (_guard, _home) = crate::test_home();
    let fx = gated_fixture("cat one.rs");
    let left = fx.step_dir(STEP).join("gates-1");
    let checkout = left.join("checkout").to_string_lossy().into_owned();
    git(
        &fx.repo,
        &["worktree", "add", "-q", "--detach", &checkout, BRANCH],
    );
    put(&left, "logs/00-format.log", "early");
    let (passed, summary) = fx.gates().await;
    assert!(passed, "{summary}");
    assert!(!left.join("checkout").exists());
    assert!(left.join("logs/00-format.log").is_file(), "its logs stay");
    assert!(fx.step_dir(STEP).join("gates-2/logs/03-test.log").is_file());
    let trees = git(&fx.repo, &["worktree", "list"]);
    assert_eq!(trees.lines().count(), 2, "{trees}");
}

#[tokio::test]
async fn gates_with_no_clean_worktree_park_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let fx = gated_fixture("true");
    put(&fx.worktree, "stray.rs", "x\n");
    let step = a_step(STEP, StepKind::Gates);
    let report = fx.runner.run(&fx.state, &step, None).await;
    assert!(blocker_of(&report).contains("not clean"), "{report:?}");
}

#[tokio::test]
async fn a_gate_that_cannot_be_started_is_an_infra_park() {
    let (_guard, _home) = crate::test_home();
    let mut fx = gated_fixture("true");
    fx.runner.base_env[0].1 = "/nonexistent".into();
    let step = a_step(STEP, StepKind::Gates);
    let report = fx.runner.run(&fx.state, &step, None).await;
    match &report.result {
        OutcomeResult::Park {
            gate: ParkGate::Infra,
            detail,
        } => assert!(detail.contains("could not be started"), "{detail}"),
        other => panic!("expected an infra park, got {other:?}"),
    }
}

/// `fx` with the sandbox on, over a fake `sbx`.
pub(super) fn sandboxed(mut fx: Fixture) -> (Fixture, FakeSbx) {
    let mut config = (*fx.runner.config.current()).clone();
    config.sandbox = enabled_sbx();
    let profiles = &mut config.sandbox.profile;
    profiles.insert("factory".into(), Default::default());
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let (fake, state) = (FakeSbx::new(), Arc::new(SandboxState::default()));
    state.set_sbx_runner(fake.runner());
    fx.runner.checks = Arc::new(RunSandboxes::new(state));
    (fx, fake)
}

fn gate_of(report: &StepReport) -> (ParkGate, &str) {
    match &report.result {
        OutcomeResult::Park { gate, detail } => (*gate, detail),
        other => panic!("expected a park, got {other:?}"),
    }
}

#[tokio::test]
async fn sandboxed_gates_keep_their_sandbox_only_when_they_pass() {
    let (_guard, _home) = crate::test_home();
    let made = "pwd > where; cat one.rs";
    for (test, expected) in [(made, true), ("echo no luck; cat two.rs", false)] {
        let (fx, fake) = sandboxed(gated_fixture(test));
        let (passed, summary) = fx.gates().await;
        assert_eq!(passed, expected, "{summary}");
        assert!(summary.starts_with(&format!("commit {}\n", fx.head())));
        assert_eq!(summary.contains("no luck"), !expected, "{summary}");
        let work = fx.step_dir(STEP).join("gates-1");
        assert!(work.join("logs/03-test.log").is_file());
        let kept = fake.sandboxes();
        assert_eq!(kept.len(), usize::from(expected), "{kept:?}");
        if let [name] = &kept[..] {
            assert!(name.starts_with(&format!("de-factory-{RUN}-")), "{name}");
            let checkout = fake.home(name).join("checkout");
            let place = std::fs::read_to_string(checkout.join("where")).expect("where");
            assert_eq!(place.trim(), checkout.to_string_lossy());
        }
        fx.runner.release(RUN).await;
        assert!(fake.sandboxes().is_empty(), "the drive's end removes it");
        assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    }
}

#[tokio::test]
async fn gates_with_no_sandbox_to_have_park() {
    let (_guard, _home) = crate::test_home();
    let step = a_step(STEP, StepKind::Gates);
    let (mut fx, _fake) = sandboxed(gated_fixture("true"));
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.sandboxes.local_profile = "nope".into();
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let report = fx.runner.run(&fx.state, &step, None).await;
    let (gate, detail) = gate_of(&report);
    assert_eq!(gate, ParkGate::Blocker);
    assert!(detail.contains("[sandbox.profile.nope]"), "{detail}");

    let (fx, _fake) = sandboxed(gated_fixture("true"));
    let state = Arc::new(SandboxState::default());
    state.set_sbx_runner(Arc::new(|_| {
        Box::pin(async { vm_run(Some(1), "", "sbx is broken") })
    }));
    let mut fx = fx;
    fx.runner.checks = Arc::new(RunSandboxes::new(state));
    let report = fx.runner.run(&fx.state, &step, None).await;
    let (gate, detail) = gate_of(&report);
    assert_eq!(gate, ParkGate::Infra);
    assert!(detail.contains("sandbox unavailable"), "{detail}");
}

#[tokio::test]
async fn a_reviewers_commands_run_where_the_gates_ran() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, _) = reviewed_fixture(vec![
        vec![command(
            "ls built; pwd; echo x > stray; [[ a == a ]] && cat src/two.rs",
        )],
        vec![verdict("approved")],
    ]);
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
         lint = \"true\"\ntest = \"echo built > .git/info/exclude; touch built\"\n",
    );
    fx.state.outcomes.remove("p01-gates-1");
    let (mut fx, fake) = sandboxed(fx);
    let (passed, summary) = fx.gates().await;
    assert!(passed, "{summary}");
    let [name] = &fake.sandboxes()[..] else {
        panic!("one sandbox");
    };
    let checkout = fake.home(name).join("checkout");
    let gates = OutcomeResult::Gates { passed, summary };
    fx.state.outcomes.insert(STEP.into(), gates);

    let report = fx.review().await;
    let reviewed = matches!(report.result, OutcomeResult::Reviewed { .. });
    assert!(reviewed, "{report:?}");
    let sent = fx.script.sent.lock().expect("sent");
    let results = sent[1].last().and_then(|m| m.tool_results.as_ref());
    let result = &results.expect("a result")[0].content;
    let expected = format!(
        "exit 0\nbuilt\n{}\nfn number_2() {{}}\n",
        checkout.display()
    );
    assert_eq!(*result, expected);
    assert!(fake.sandboxes().is_empty(), "the review's end removes it");
    fx.assert_no_checkout();
}

#[tokio::test]
async fn a_review_with_no_sandbox_calls_no_model() {
    let (_guard, _home) = crate::test_home();
    let (fx, commit) = reviewed_fixture(vec![]);
    let (mut fx, _fake) = sandboxed(fx);
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.sandboxes.local = 0;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let report = fx.review().await;
    let (gate, detail) = gate_of(&report);
    assert_eq!(gate, ParkGate::Blocker);
    assert!(detail.contains("allows no sandbox"), "{detail}");
    assert_eq!(fx.calls(), 0);
    fx.assert_no_review(&commit);
}

#[tokio::test]
async fn a_sandboxed_review_is_told_where_its_commands_run() {
    let (_guard, _home) = crate::test_home();
    for sandbox in [true, false] {
        let (mut fx, _) = reviewed_fixture(vec![vec![verdict("approved")]]);
        let _fake;
        if sandbox {
            (fx, _fake) = sandboxed(fx);
        }
        let report = fx.review().await;
        let reviewed = matches!(report.result, OutcomeResult::Reviewed { .. });
        assert!(reviewed, "{report:?}");
        let systems = fx.script.systems.lock().expect("systems");
        assert_eq!(
            systems[0].contains("Your commands run in a sandbox"),
            sandbox
        );
    }
}

#[tokio::test]
async fn the_gates_use_the_repositorys_profile() {
    let (_guard, _home) = crate::test_home();
    let (fx, _fake) = sandboxed(gated_fixture("true"));
    let file = fx.repo.join(".daemoneye/factory.toml");
    let text = std::fs::read_to_string(&file).expect("the file");
    std::fs::write(&file, format!("{text}\n[sandbox]\nprofile = \"mine\"\n")).expect("write");
    let report = fx
        .runner
        .run(&fx.state, &a_step(STEP, StepKind::Gates), None)
        .await;
    let (gate, detail) = gate_of(&report);
    assert_eq!(gate, ParkGate::Blocker);
    assert!(detail.contains("[sandbox.profile.mine]"), "{detail}");
}

#[tokio::test]
async fn the_gates_bring_the_repositorys_cache() {
    let (_guard, _home) = crate::test_home();
    let (fx, fake) = sandboxed(gated_fixture("true"));
    let (passed, summary) = fx.gates().await;
    assert!(passed, "{summary}");
    let calls = fake.calls.lock().expect("calls").clone();
    let create = calls.iter().find(|argv| argv[0] == "create");
    let create = create.expect("a create").join(" ");
    assert!(create.contains("/checks:/cache"), "{create}");
}
