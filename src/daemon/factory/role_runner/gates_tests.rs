//! The gates' step.

use super::*;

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
