// Included by `evidence.rs` behind `#[cfg(test)]`.
use super::*;
use crate::factory::ledger::{DispatchStatus, ParkGate, StepKind};
use crate::factory::state::{Action, OpenPark, RunFacts, StepRef};

fn git(repo: &Path, args: &[&str]) -> String {
    let mut cmd = base_git(repo);
    cmd.args(["-c", "user.name=t", "-c", "user.email=t@example.com"]);
    lossy(&run(cmd.args(args), args).expect("git"))
        .trim()
        .to_string()
}

/// A repository whose branch `factory/x` is one commit after `main`'s, which
/// is returned.
fn repo(change: &str) -> (tempfile::TempDir, String) {
    let dir = tempfile::tempdir().expect("dir");
    let at = dir.path();
    git(at, &["init", "-q", "-b", "main"]);
    std::fs::write(at.join("a.txt"), "old\n").expect("write");
    git(at, &["add", "."]);
    git(at, &["commit", "-qm", "one"]);
    let base = git(at, &["rev-parse", "HEAD"]);
    git(at, &["checkout", "-qb", "factory/x"]);
    std::fs::write(at.join("a.txt"), change).expect("write");
    git(at, &["commit", "-qam", "two"]);
    git(at, &["checkout", "-q", "main"]);
    (dir, base)
}

fn parked(repo: &Path, base: &str, result: OutcomeResult) -> RunState {
    let step = StepRef {
        step: "p01-draft-1".into(),
        phase: 1,
        kind: StepKind::Draft,
    };
    RunState {
        facts: Some(RunFacts {
            run: "r20270115-080000-ab12".into(),
            repo: repo.to_string_lossy().into_owned(),
            milestone: "M2".into(),
            branch: "factory/x".into(),
            base_sha: base.into(),
            goal: None,
        }),
        open_park: Some(OpenPark {
            park: "park-1".into(),
            gate: ParkGate::Blocker,
            detail: "why".into(),
            resume: Action::Done,
            budget: None,
            since: chrono::Utc::now(),
        }),
        last_result: Some((step, result)),
        ..RunState::default()
    }
}

fn proposed(start: &str) -> OutcomeResult {
    OutcomeResult::Proposed {
        gate: ParkGate::ContractDoc,
        detail: "why".into(),
        start: start.into(),
        outcome: Box::new(OutcomeResult::Refined),
    }
}

fn only(state: &RunState) -> FactoryEvidence {
    let mut pieces = evidence(state, Some("it broke".into()));
    assert_eq!(pieces.len(), 1, "{pieces:?}");
    pieces.remove(0)
}

#[test]
fn a_proposed_change_is_shown_masked() {
    let (dir, base) = repo("new postgres://bob:hunter2pw@db/x\n");
    let shown = only(&parked(dir.path(), &base, proposed(&base)));
    assert_eq!(shown.title, "The change");
    assert!(shown.text.contains("-old\n+new "), "{}", shown.text);
    assert!(!shown.text.contains("hunter2pw"), "{}", shown.text);
}

#[test]
fn a_long_change_says_how_much_is_left_out() {
    let (dir, base) = repo(&"line\n".repeat(1000));
    let shown = only(&parked(dir.path(), &base, proposed(&base)));
    let lines: Vec<&str> = shown.text.lines().collect();
    assert_eq!(lines.len(), MOST_LINES + 1);
    // Five lines come before the change, which is 1001 long.
    assert_eq!(lines[MOST_LINES], "… 606 more lines");
    assert!(cut(&"x".repeat(MOST_BYTES)).len() < 100, "one long line");
}

#[test]
fn a_finished_milestone_names_its_files() {
    let (dir, base) = repo("new\n");
    let shown = only(&parked(dir.path(), &base, OutcomeResult::MilestoneComplete));
    assert_eq!(shown.title, "What the run changed");
    assert!(shown.text.contains("a.txt | 2 +-"), "{}", shown.text);
    assert!(!shown.text.contains("+new"), "{}", shown.text);
}

#[test]
fn a_bounce_shows_the_reviewers_commit() {
    let (dir, _) = repo("phase: bounced\n");
    let commit = git(dir.path(), &["rev-parse", "factory/x"]);
    let bounced = OutcomeResult::Reviewed {
        verdict: ReviewVerdict::Bounced,
        commit: Some(commit),
    };
    let shown = only(&parked(dir.path(), "", bounced));
    assert_eq!(shown.title, "The review");
    assert!(shown.text.contains("+phase: bounced"), "{}", shown.text);
}

#[test]
fn a_failure_shows_what_was_said_of_it() {
    let none = Path::new("/none");
    let gates = OutcomeResult::Gates {
        passed: false,
        summary: "test: failed".into(),
    };
    assert_eq!(only(&parked(none, "", gates)).text, "test: failed");
    let failed = OutcomeResult::Dispatched {
        status: DispatchStatus::HardFail,
    };
    assert_eq!(only(&parked(none, "", failed)).text, "it broke");
}

#[test]
fn a_lost_repository_or_commit_is_said() {
    let shown = only(&parked(Path::new("/none"), "", proposed("abc")));
    assert!(
        shown.text.starts_with("cannot be shown: "),
        "{}",
        shown.text
    );
    let (dir, _) = repo("new\n");
    let shown = only(&parked(dir.path(), "", proposed("--output=/tmp/x")));
    assert_eq!(
        shown.text,
        "cannot be shown: the run's record names no commit"
    );
}

#[test]
fn no_question_has_no_evidence() {
    let (dir, base) = repo("new\n");
    let mut state = parked(dir.path(), &base, proposed(&base));
    state.open_park = None;
    assert_eq!(evidence(&state, None), []);
}
