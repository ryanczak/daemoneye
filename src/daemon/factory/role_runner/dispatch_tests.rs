//! The dispatch step at its edges, and whole runs with one in it. What the
//! executor itself does is in `execute_tests`.

use std::os::unix::fs::PermissionsExt;

use super::executing::{FIRST, done, drafted_with, finish, status_of, stuck};
use super::*;
use crate::factory::driver::{DriveControl, DriveEnd, drive};
use crate::factory::ledger::{DispatchStatus, LedgerRecord, append};

/// The tests pass for the executor and fail for the driver without `two.rs`:
/// work that is done and does not hold.
pub(super) const NEEDS_TWO: &str = "preset = \"custom\"\n[gates]\nformat = \"true\"\n\
     build = \"true\"\nlint = \"true\"\n\
     test = \"case $HOME in *dispatch*) ;; *) cat two.rs ;; esac\"\n";

/// A run whose first phase is drafted.
pub(super) fn drafted_fixture() -> Fixture {
    let mut fx = fixture(vec![]);
    fx.commit(DOC, "# Phase 1\nThe plan.\n");
    fx.state.outcomes.insert("p01-draft-1".into(), the_draft());
    fx
}

/// Makes `Cargo.toml` a watched manifest of the repository.
pub(super) fn watch_manifest(fx: &Fixture) {
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
         lint = \"true\"\ntest = \"true\"\n[watch]\nmanifests = [\"Cargo.toml\"]\n",
    );
}

/// A commit someone makes of the one file.
pub(super) fn commit_in(tree: &Path, name: &str, text: &str) {
    put(tree, name, text);
    git(tree, &["add", name]);
    let who = ["-c", "user.name=x", "-c", "user.email=x@example.invalid"];
    git(tree, &[&who[..], &["commit", "-q", "-m", "mine"]].concat());
}

/// `fx` with the sandbox on, over the `sbx` of this host, which gets the real
/// `HOME`. Gives the `PATH` to put back afterwards.
pub(super) fn over_real_sbx(fx: Fixture, real_home: &str, sbx: &str) -> (Fixture, String) {
    let (mut fx, _fake) = super::gates::sandboxed(fx);
    fx.set(|config| config.sandbox.profile.clear());
    let wrapper = format!("#!/bin/sh\nHOME='{real_home}' exec '{sbx}' \"$@\"\n");
    let bin = fx.dir.path().join("sbx-bin");
    put(&bin, "sbx", &wrapper);
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join("sbx"), mode).expect("chmod");
    let path = std::env::var("PATH").expect("PATH");
    unsafe { std::env::set_var("PATH", format!("{}:{path}", bin.display())) };
    let state = Arc::new(crate::daemon::executor::ghost_sandbox::SandboxState::default());
    fx.runner.checks = Arc::new(RunSandboxes::new(state));
    (fx, path)
}

impl Fixture {
    pub(super) async fn dispatch(&self, step: &str) -> StepReport {
        self.runner
            .run(&self.state, &a_step(step, StepKind::Dispatch), None)
            .await
    }

    pub(super) fn subject(&self) -> String {
        git(&self.repo, &["log", "-1", "--format=%s %an", BRANCH])
    }

    /// Drives the run from its first step until it parks. Gives the steps that
    /// ended, the ledger, and how the drive ended.
    pub(super) async fn whole_run(
        &self,
    ) -> (Vec<String>, Vec<LedgerRecord>, Result<DriveEnd, String>) {
        let run = RunId::parse(RUN).expect("the run id");
        let ledger = crate::factory::ledger_path(&self.dir.path().join("factory"), &run);
        let facts = self.state.facts.clone().expect("the facts");
        let first = LedgerRecord::RunStarted {
            ts: chrono::Utc::now(),
            run: facts.run,
            repo: facts.repo,
            milestone: facts.milestone,
            branch: facts.branch,
            base_sha: facts.base_sha,
            goal: None,
        };
        append(&ledger, &first).expect("the ledger");
        let limits = crate::factory::state::Limits {
            max_assists: 3,
            cost_cap_usd: None,
        };
        let ctl = DriveControl::new(chrono::Utc::now);
        let end = drive(&ledger, &limits, &self.runner, &ctl).await;
        let records = crate::factory::read_ledger(&ledger).expect("the ledger");
        let steps = records
            .iter()
            .filter_map(|r| match r {
                LedgerRecord::StepOutcome { step, .. } => Some(step.clone()),
                _ => None,
            })
            .collect();
        (steps, records, end)
    }
}

#[tokio::test]
async fn a_dispatch_that_cannot_start_parks_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let mut cases: Vec<(Fixture, &str)> = Vec::new();
    let mut fx = drafted_fixture();
    fx.state.outcomes.clear();
    cases.push((fx, "no phase doc"));
    let fx = drafted_fixture();
    git(&fx.worktree, &["rm", "-q", DOC]);
    commit_in(&fx.worktree, "other.md", "x\n");
    cases.push((fx, "the phase doc"));
    let mut fx = drafted_fixture();
    fx.set(|config| {
        config.models.remove("opus");
    });
    cases.push((fx, "there is no [models.opus]"));
    let mut fx = drafted_fixture();
    fx.runner.load_agent = Arc::new(|name| Err(format!("no agent {name}")));
    cases.push((fx, "no agent factory-executor"));
    let fx = drafted_fixture();
    put(&fx.worktree, "stray.rs", "x\n");
    cases.push((fx, "not clean"));
    for (fx, says) in cases {
        let head = fx.head();
        let report = fx.dispatch(FIRST).await;
        assert!(blocker_of(&report).contains(says), "{says}: {report:?}");
        assert_eq!((fx.head(), fx.calls()), (head, 0), "{says}");
    }
}

#[tokio::test]
async fn the_daily_cap_starts_no_executor() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_with(vec![]);
    fx.set(|config| config.budget.max_cost_per_day = 0.5);
    fx.runner.spend.record_under_lock(1.0, || {});
    let report = fx.dispatch(FIRST).await;
    let quota = matches!(
        &report.result,
        OutcomeResult::Park {
            gate: ParkGate::Quota,
            ..
        }
    );
    assert!(quota, "{report:?}");
    assert_eq!(fx.calls(), 0);
}

/// The worktree as another executor left it in the middle of a dispatch: its
/// start is kept, and there is no conversation to go on with.
fn cut_off_before(fx: &Fixture, committed: bool) -> String {
    let start = fx.head();
    let kept = serde_json::to_string(&start).expect("json");
    put(&fx.step_dir(FIRST), "start.json", &kept);
    let with_one = "[dependencies]\nserde = \"1\"\n";
    match committed {
        true => commit_in(&fx.worktree, "Cargo.toml", with_one),
        false => put(&fx.worktree, "half.rs", "fn\n"),
    }
    start
}

#[tokio::test]
async fn a_dispatch_from_before_the_switch_begins_again() {
    let (_guard, _home) = crate::test_home();
    for committed in [true, false] {
        let look = command("ls > seen.txt");
        let fx = drafted_with(vec![vec![look], finish()]);
        let start = cut_off_before(&fx, committed);
        put(&fx.step_dir(FIRST), "rexymcp.toml", "api_key = \"k\"\n");
        let report = fx.dispatch(FIRST).await;
        assert_eq!(status_of(&report), DispatchStatus::Complete, "{report:?}");
        let old_key = fx.step_dir(FIRST).join("rexymcp.toml");
        assert!(!old_key.exists(), "its key does not stay");
        let files = [DOC, "seen.txt"].map(String::from).to_vec();
        assert_eq!(fx.last_commit(), (files, start), "{committed}");
        let seen = git(&fx.repo, &["show", &format!("{BRANCH}:seen.txt")]);
        for gone in ["half.rs", "Cargo.toml"] {
            assert!(!seen.contains(gone), "from the start again: {seen}");
        }
        assert!(fx.step_dir(FIRST).join("dropped-1.patch").is_file());
    }
}

#[tokio::test]
async fn a_cut_off_dispatch_that_cannot_start_is_put_back() {
    let (_guard, _home) = crate::test_home();
    for committed in [true, false] {
        let mut fx = drafted_fixture();
        let start = cut_off_before(&fx, committed);
        fx.runner.load_agent = Arc::new(|_| Err("no such agent".into()));
        blocker_of(&fx.dispatch(FIRST).await);
        assert_eq!(fx.head(), start, "{committed}");
        assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
        assert!(fx.step_dir(FIRST).join("dropped-1.patch").is_file());
    }

    // One that never began leaves what a person has there.
    let fx = drafted_fixture();
    put(&fx.worktree, "theirs.rs", "fn\n");
    blocker_of(&fx.dispatch(FIRST).await);
    assert!(fx.worktree.join("theirs.rs").is_file());
}

#[tokio::test]
async fn a_repository_left_by_the_executor_hides_no_change() {
    let (_guard, _home) = crate::test_home();
    let bad = || submit_work(json!({"outcome": "maybe"}));
    let leaves = command(
        "echo '[dependencies]' > Cargo.toml; git add Cargo.toml; \
         git -c user.name=x -c user.email=x@example.invalid commit -q -m mine; \
         echo one > one.rs; git init -q sub",
    );
    let mut fx = drafted_with(vec![vec![leaves], vec![bad()], vec![bad()]]);
    watch_manifest(&fx);
    let start = fx.head();
    let report = fx.dispatch(FIRST).await;
    let why = blocker_of(&report);
    assert!(why.contains("could not be put back"), "{why}");
    assert!(why.contains("sub is a git repository"), "{why}");
    let there = fx.worktree.join("sub/.git").is_dir();
    assert!(there, "nothing of it is lost");

    // While it is there no step starts, and each says why.
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    fx.says(vec![]);
    let report = fx.dispatch("p01-dispatch-2").await;
    assert!(blocker_of(&report).contains("sub is a git"), "{report:?}");

    std::fs::remove_dir_all(fx.worktree.join("sub")).expect("remove");
    std::fs::remove_file(fx.worktree.join("one.rs")).expect("remove");
    fx.says(vec![vec![command("ls > two.rs")], finish()]);
    let report = fx.dispatch("p01-dispatch-3").await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let files = [DOC, "two.rs"].map(String::from).to_vec();
    assert_eq!(fx.last_commit(), (files, start), "the manifest is undone");
    let patch = fx.step_dir("p01-dispatch-3").join("dropped-1.patch");
    let patch = std::fs::read_to_string(patch).expect("the patch");
    assert!(patch.contains("Cargo.toml"), "{patch}");

    // It is undone once: what is committed afterwards stays.
    let head = fx.head();
    fx.says(vec![vec![stuck()]]);
    fx.dispatch("p01-dispatch-4").await;
    assert_eq!(fx.head(), head);
}

fn submit_work(arguments: serde_json::Value) -> AiEvent {
    super::executing::tool("submit_work", arguments)
}

#[tokio::test]
async fn a_new_projects_first_manifest_asks_for_its_dependencies_alone() {
    let (_guard, _home) = crate::test_home();
    let plain = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n";
    let with_one = "[package]\nname = \"a\"\n[dependencies]\nserde = \"1\"\n";
    // The one that is there before the step, the step's, and whether it parks.
    for (before, after, parks) in [
        (None, plain, false),
        (None, with_one, true),
        (Some("[package]\nname = \"b\"\n"), plain, true),
    ] {
        let write = command(&format!("cat > Cargo.toml <<'END'\n{after}END"));
        let fx = drafted_with(vec![vec![write], finish()]);
        watch_manifest(&fx);
        if let Some(text) = before {
            commit_in(&fx.worktree, "Cargo.toml", text);
        }
        let report = fx.dispatch(FIRST).await;
        let parked = matches!(report.result, OutcomeResult::Proposed { .. });
        assert_eq!(parked, parks, "{before:?} {after}: {report:?}");
    }
}

/// Its model is gone, or git reads something else there than cargo: a person
/// is asked all the same.
#[tokio::test]
async fn no_end_of_the_executor_hides_a_manifest() {
    let (_guard, _home) = crate::test_home();
    let with_one = "echo '[dependencies]' > m; echo 'serde = \"1\"' >> m";
    let moved = format!("{with_one}; mv m Cargo.toml");
    // Where each leads reads as a manifest without a dependency.
    let link = |to: &str| format!("{with_one}; mv m '{to}'; ln -s '{to}' Cargo.toml");
    let broken = vec![AiEvent::Error("connection refused".into())];
    for (change, end) in [
        (link("#real.toml"), finish()),
        (link("a=1"), finish()),
        (moved, broken),
    ] {
        let fx = drafted_with(vec![vec![command(&change)], end]);
        watch_manifest(&fx);
        let start = fx.head();
        let report = fx.dispatch(FIRST).await;
        match &report.result {
            OutcomeResult::Proposed {
                gate: ParkGate::Dependency,
                start: from,
                ..
            } => assert_eq!(from, &start),
            other => panic!("{change}: {other:?}"),
        }
    }
}

/// The whole loop on the host: a draft, an executor whose first try the gates
/// refuse, its second try, a review, and the end of the milestone.
#[tokio::test]
async fn a_run_goes_from_a_draft_to_the_end_of_the_milestone() {
    let (_guard, _home) = crate::test_home();
    let ended = submit(json!({"outcome": "milestone_complete"}));
    let fx = fixture(vec![
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![command("echo one > one.rs")],
        finish(),
        vec![command("echo two > two.rs")],
        vec![done(), done()],
        vec![verdict("approved")],
        vec![ended],
    ]);
    put(&fx.repo, ".daemoneye/factory.toml", NEEDS_TWO);
    let (steps, records, end) = fx.whole_run().await;
    assert_eq!(
        steps,
        [
            "p01-draft-1",
            "p01-dispatch-1",
            "p01-gates-1",
            "p01-dispatch-2",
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
    let told = fx.brief("p01-dispatch-2");
    assert!(told.contains("test: failed(1)"), "{told}");
    // The review saw both tries, and the branch has one commit a step.
    let brief = fx.brief("p01-review-1");
    assert!(
        brief.contains("one.rs") && brief.contains("two.rs"),
        "{brief}"
    );
    let range = format!("{}..{BRANCH}", fx.base);
    let subjects = git(&fx.repo, &["log", "--reverse", "--format=%s", &range]);
    assert_eq!(
        subjects.lines().collect::<Vec<_>>(),
        [
            "docs: draft phase 01",
            "feat: phase 01",
            "feat: phase 01",
            "docs: review phase 01: approved"
        ]
    );
}
