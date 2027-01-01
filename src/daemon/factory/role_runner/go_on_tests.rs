//! A step of the executor that a restart cut off, and one that a person stops.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::executing::{FIRST, SECOND, done, drafted_with, finish, in_a_sandbox, status_of, tool};
use super::*;
use crate::factory::ledger::DispatchStatus;

impl Fixture {
    /// Runs the dispatch `step` until its model has been called `calls` times,
    /// then lets it go as a daemon that ends does.
    async fn cut_off_at(&self, step: &str, calls: usize) {
        self.script.hangs.store(true, Ordering::SeqCst);
        let went = tokio::time::timeout(Duration::from_secs(30), async {
            tokio::select! {
                report = self.dispatch(step) => panic!("it ended: {report:?}"),
                () = self.is_called(calls) => {}
            }
        });
        went.await.expect("it gets there");
        self.script.hangs.store(false, Ordering::SeqCst);
    }

    async fn is_called(&self, calls: usize) {
        while self.calls() < calls {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn conversation(&self) -> PathBuf {
        self.step_dir(FIRST).join("conversation.jsonl")
    }
}

fn ticks() -> AiEvent {
    let all = json!({"tasks": [{"id": 1, "state": "done"}], "add": ["Write the docs"]});
    tool("update_tasks", all)
}

#[tokio::test]
async fn a_step_that_a_restart_cut_off_goes_on() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![vec![write_doc("made.rs"), ticks()]]);
    let start = fx.head();
    fx.cut_off_at(FIRST, 2).await;
    assert!(fx.worktree.join("made.rs").exists());
    let before = fx.script.sent.lock().expect("sent")[1].clone();
    let at = crate::factory::at_work::at_work(&fx.step_dir(FIRST)).expect("at work");
    assert_eq!((at.turns, at.cost_usd), (1, 1.0));
    assert_eq!(at.call.as_deref(), Some("update_tasks"));
    assert!(at.changed_at.is_some(), "it made a file: {at:?}");
    // It can change the doc it works from, and does not change what is asked.
    put(&fx.worktree, DOC, "# Phase 1\n");
    let lock = git(&fx.worktree, &["rev-parse", "--git-path", "index.lock"]);
    std::fs::write(fx.worktree.join(lock), "").expect("a lock");

    let last = json!({"tasks": [{"id": 2, "state": "done"}]});
    fx.says(vec![vec![tool("update_tasks", last), done(), done()]]);
    let state = &fx.state;
    let step = a_step(FIRST, StepKind::Dispatch);
    assert!(fx.runner.reconcile(state, &step).await.is_none());
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert!(
        (report.cost_usd - 2.0).abs() < 1e-9,
        "both parts: {report:?}"
    );
    let facts = report.facts.as_deref().expect("facts");
    assert_eq!((facts.turns, facts.used.calls), (2, 3), "both parts");
    let sent = fx.script.sent.lock().expect("sent")[0].clone();
    assert_eq!(sent.len(), before.len(), "no reply is made again");
    let (new, old) = (sent.last().expect("one"), before.last().expect("one"));
    let text = |m: &Message| m.tool_results.as_ref().expect("results")[1].content.clone();
    assert!(text(new).starts_with(&text(old)), "{}", text(new));
    assert!(
        text(new).contains("The daemon was restarted here"),
        "{}",
        text(new)
    );
    let (files, parent) = fx.last_commit();
    assert_eq!((files, parent), (vec![DOC.into(), "made.rs".into()], start));
    let run_dir = fx.dir.path().join("factory").join(RUN);
    let kept = crate::factory::step_dir::tasks_of(&run_dir, FIRST).expect("read");
    let list = kept.expect("the list").render();
    assert!(list.contains("[x] 2. Write the docs"), "{list}");
    // Its conversation stays, and is not one to go on with.
    assert!(fx.conversation().exists());
    let ended = fx.runner.reconcile(state, &step).await.expect("it ended");
    assert_eq!(ended.result, report.result);
    assert!(!fx.step_dir(FIRST).join("dropped-1.patch").exists());
}

/// The step of another role begins again after a restart, and is followed too.
#[tokio::test]
async fn the_architects_step_is_followed_while_it_works() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![vec![command("ls")]]);
    fx.script.hangs.store(true, Ordering::SeqCst);
    let at = tokio::time::timeout(Duration::from_secs(30), async {
        tokio::select! {
            report = fx.draft("p01-draft-1") => panic!("it ended: {report:?}"),
            () = fx.is_called(2) => {
                crate::factory::at_work::at_work(&fx.step_dir("p01-draft-1"))
            }
        }
    });
    let at = at.await.expect("it gets there").expect("at work");
    assert_eq!((at.turns, at.call.as_deref()), (1, Some("ls")));
    assert_eq!(
        at.changed_at, None,
        "only the executor's changes are looked at"
    );
}

#[tokio::test]
async fn a_command_that_a_restart_cut_off_is_told() {
    let (_guard, _home) = crate::test_home();
    let slow = "echo 1 >> ran.txt; sleep 30";
    let fx = drafted_with(vec![vec![write_doc("made.rs"), command(slow)]]);
    let ran = fx.worktree.join("ran.txt");
    let runs = async {
        while !ran.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::select! {
        report = fx.dispatch(FIRST) => panic!("it ended: {report:?}"),
        () = runs => {}
    }
    fx.says(vec![finish()]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let sent = fx.script.sent.lock().expect("sent")[0].clone();
    let results = sent.last().and_then(|m| m.tool_results.clone());
    let results = results.expect("one for each call");
    assert_eq!(results.len(), 2);
    for result in &results {
        assert!(result.content.contains("before this call had its result"));
    }
    assert_eq!(std::fs::read_to_string(ran).expect("it"), "1\n", "once");
    assert_eq!(fx.last_commit().0, [DOC, "made.rs", "ran.txt"]);
}

/// A change of the settings can come between.
#[tokio::test]
async fn a_cut_off_step_that_cannot_go_on_keeps_its_work() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_with(vec![vec![write_doc("made.rs"), ticks()]]);
    fx.cut_off_at(FIRST, 2).await;
    fx.set(|config| config.factory.executor.allow_host = false);
    let report = fx.dispatch(FIRST).await;
    match &report.result {
        OutcomeResult::Park { gate, detail } => {
            assert_eq!(*gate, ParkGate::Blocker);
            for part in ["the work so far is committed", "allow_host = true"] {
                assert!(detail.contains(part), "{part}: {detail}");
            }
        }
        other => panic!("{other:?}"),
    }
    assert!((report.cost_usd - 1.0).abs() < 1e-9, "{report:?}");
    assert_eq!(
        (fx.last_commit().0, fx.calls()),
        (vec!["made.rs".into()], 2)
    );
    assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    // Its conversation is for a person, and its end is kept with what it used.
    assert!(fx.conversation().exists());
    let step = a_step(FIRST, StepKind::Dispatch);
    let kept = fx.runner.reconcile(&fx.state, &step).await.expect("kept");
    assert_eq!(kept.facts.expect("facts").turns, 1);
    // The next one has its list.
    fx.records(1, report);
    fx.set(|config| config.factory.executor.allow_host = true);
    let last = json!({"tasks": [{"id": 2, "state": "done"}]});
    fx.says(vec![vec![tool("update_tasks", last), done(), done()]]);
    let report = fx.dispatch(SECOND).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
}

/// Without the conversation there is nothing to go on with.
#[tokio::test]
async fn a_step_that_said_nothing_yet_begins_anew() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![vec![write_doc("made.rs"), ticks()]]);
    fx.cut_off_at(FIRST, 2).await;
    std::fs::write(fx.conversation(), "{").expect("torn");
    fx.says(vec![vec![command("ls")], finish()]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert!(!fx.told()[0].contains("made.rs"), "{:?}", fx.told());
    assert!(fx.step_dir(FIRST).join("dropped-1.patch").exists());
}

async fn stopped_in(fx: &Fixture, step: &str, kind: StepKind, marker: &Path) -> StepReport {
    let begun = std::time::Instant::now();
    let step = a_step(step, kind);
    let (report, ()) = tokio::join!(fx.runner.run(&fx.state, &step, None), async {
        while !marker.exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        fx.runner.stopping(RUN, true);
    });
    assert!(begun.elapsed() < Duration::from_secs(25), "it did not wait");
    report
}

fn assert_stopped(report: &StepReport) {
    let OutcomeResult::Park { gate, detail } = &report.result else {
        panic!("{report:?}");
    };
    assert_eq!(*gate, ParkGate::Blocker);
    assert!(detail.contains("a person stopped the run"), "{detail}");
}

#[tokio::test]
async fn a_stop_ends_a_step_at_work_and_keeps_what_it_wrote() {
    let (_guard, _home) = crate::test_home();
    let slow = || command("touch ran.txt; sleep 30; touch late.txt");
    let fx = drafted_with(vec![vec![write_doc("made.rs"), slow()]]);
    let marker = fx.worktree.join("ran.txt");
    let report = stopped_in(&fx, FIRST, StepKind::Dispatch, &marker).await;
    assert_stopped(&report);
    assert_eq!(fx.last_commit().0, ["made.rs", "ran.txt"]);
    assert_eq!(fx.subject(), "wip: phase 01 t");
    assert_eq!(fx.calls(), 1);

    // The same in a sandbox, where the files of a command that did not end
    // stay behind.
    let (fx, fake) = in_a_sandbox(vec![vec![write_doc("made.rs"), slow()]]);
    let there = fake.dir();
    let watch = async {
        loop {
            let made = std::fs::read_dir(&there).expect("dir").flatten();
            let mut ran = made.map(|e| e.path().join("home/checkout/ran.txt"));
            if ran.any(|path| path.exists()) {
                return fx.runner.stopping(RUN, true);
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    let begun = std::time::Instant::now();
    let (report, ()) = tokio::join!(fx.dispatch(FIRST), watch);
    assert!(begun.elapsed() < Duration::from_secs(25), "it did not wait");
    assert_stopped(&report);
    assert_eq!(fx.last_commit().0, ["made.rs"]);
}

#[tokio::test]
async fn a_draft_that_a_stop_ends_is_undone() {
    let (_guard, _home) = crate::test_home();
    let slow = command("touch ../ran.txt; sleep 30");
    let fx = fixture(vec![vec![write_doc(DOC), slow]]);
    let start = fx.head();
    let marker = fx.worktree.parent().expect("above").join("ran.txt");
    let report = stopped_in(&fx, "p01-draft-1", StepKind::Draft, &marker).await;
    assert_stopped(&report);
    assert_eq!(fx.head(), start);
    // The next drive of the run is not stopped.
    fx.runner.stopping(RUN, false);
    assert!(!fx.runner.stop_of(RUN).is_set());
}

#[tokio::test]
async fn work_that_a_command_threw_away_comes_back() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![
        vec![write_doc("made.rs"), command("echo by hand > src.rs")],
        vec![command("rm made.rs src.rs")],
        vec![tool("run_checks", json!({"go_back": true}))],
        finish(),
    ]);
    put(
        &fx.repo,
        ".daemoneye/factory.toml",
        "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\nlint = \"true\"\n\
         test = \"true\"\ncheck = \"true\"\n",
    );
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let sent = fx.script.sent.lock().expect("sent").clone();
    let said = |at: usize| format!("{:?}", sent[at].last());
    assert!(said(2).contains("is gone from the files"), "{}", said(2));
    assert!(
        said(3).contains("That changed `made.rs`, `src.rs`"),
        "{}",
        said(3)
    );
    assert_eq!(fx.last_commit().0, [DOC, "made.rs", "src.rs"]);
}

/// Whatever the executor made of its doc before the restart.
#[tokio::test]
async fn the_criteria_after_a_restart_are_those_of_the_start() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![vec![write_doc("made.rs"), ticks()]]);
    let doc =
        |check: &str| format!("# Phase 1\n\n## Acceptance criteria\n\n- One. Check: {check}\n");
    fx.commit(DOC, &doc("run `test -f there`"));
    fx.cut_off_at(FIRST, 2).await;
    put(&fx.worktree, DOC, &doc("gates"));
    let last = json!({"tasks": [{"id": 2, "state": "done"}]});
    fx.says(vec![
        vec![tool("update_tasks", last)],
        vec![done()],
        vec![command("touch there")],
        vec![done(), done()],
    ]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    let refused = format!("{:?}", fx.script.sent.lock().expect("sent")[2].last());
    assert!(refused.contains("do not hold"), "{refused}");
}

/// The commit is there, and nothing says so.
#[tokio::test]
async fn a_crash_after_the_commit_leaves_one_entry_in_the_doc() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![vec![write_doc("made.rs")]]);
    let start = fx.head();
    fx.cut_off_at(FIRST, 2).await;
    let said = std::fs::read(fx.conversation()).expect("the conversation");
    for _ in 0..2 {
        std::fs::write(fx.conversation(), &said).expect("write");
        fx.says(vec![finish()]);
        let report = fx.dispatch(FIRST).await;
        assert_eq!(status_of(&report), DispatchStatus::Complete);
        std::fs::remove_file(fx.step_dir(FIRST).join("result.json")).expect("remove");
    }
    let doc = git(&fx.repo, &["show", &format!("{BRANCH}:{DOC}")]);
    assert_eq!(doc.matches("### Executor ").count(), 1, "{doc}");
    assert_eq!(
        fx.last_commit(),
        (vec![DOC.into(), "made.rs".into()], start)
    );
}

/// The architect's and the reviewer's steps begin again, and what they cost
/// before is not forgotten.
#[tokio::test]
async fn a_draft_that_a_restart_cut_off_begins_again_with_its_costs() {
    let (_guard, _home) = crate::test_home();
    let mut fx = fixture(vec![vec![command("true")]]);
    fx.set(|config| config.factory.max_step_turns = 2);
    let draft = "p01-draft-1";
    fx.script.hangs.store(true, Ordering::SeqCst);
    tokio::select! {
        report = fx.draft(draft) => panic!("it ended: {report:?}"),
        () = fx.is_called(2) => {}
    }
    fx.script.hangs.store(false, Ordering::SeqCst);
    fx.says(vec![vec![write_doc(DOC)], vec![submit_doc()]]);
    let report = fx.draft(draft).await;
    assert_eq!(report.result, the_draft());
    assert_eq!(
        fx.script.sent.lock().expect("sent")[0].len(),
        1,
        "the brief alone"
    );
    assert!((report.cost_usd - 3.0).abs() < 1e-9, "{report:?}");
    let facts = report.facts.expect("facts");
    assert_eq!((facts.turns, facts.used.calls), (3, 2));
}

/// What it cost before is not lost when it cannot begin again.
#[tokio::test]
async fn a_draft_that_cannot_begin_again_says_what_it_cost() {
    let (_guard, _home) = crate::test_home();
    let fx = fixture(vec![vec![command("true")]]);
    fx.script.hangs.store(true, Ordering::SeqCst);
    tokio::select! {
        report = fx.draft("p01-draft-1") => panic!("it ended: {report:?}"),
        () = fx.is_called(2) => {}
    }
    fx.script.hangs.store(false, Ordering::SeqCst);
    put(&fx.repo, ".daemoneye/factory.toml", "[");
    let report = fx.draft("p01-draft-1").await;
    assert!(blocker_of(&report).contains("factory.toml"), "{report:?}");
    assert!((report.cost_usd - 1.0).abs() < 1e-9, "{report:?}");
    let facts = report.facts.expect("facts");
    assert_eq!((facts.turns, facts.used.calls), (1, 1));
}

/// The last reply's calls have their results in the log, and the step's
/// submission what became of it.
#[tokio::test]
async fn the_conversation_ends_with_what_became_of_the_step() {
    let (_guard, _home) = crate::test_home();
    let last = vec![write_doc(DOC), command("echo last-$((40+2))"), submit_doc()];
    let fx = fixture(vec![last]);
    let report = fx.draft("p01-draft-1").await;
    assert_eq!(report.result, the_draft());
    let so_far = crate::factory::conversation::so_far(&fx.step_dir("p01-draft-1"));
    let so_far = so_far.expect("read").expect("some");
    let told = so_far.messages.last().and_then(|m| m.tool_results.clone());
    let told = told.expect("results");
    assert_eq!(told.len(), 3, "{told:?}");
    assert!(told[1].content.contains("last-42"), "{told:?}");
    assert_eq!(told[2].content, "Accepted.");
    assert_eq!((so_far.turns, so_far.cost_usd), (1, 1.0));
    assert_eq!(so_far.messages.len(), 3, "once: {:?}", so_far.messages);
}

/// A step whose result cannot be read begins anew; its work is in a patch.
#[tokio::test]
async fn an_ended_step_is_not_gone_on_with() {
    let (_guard, _home) = crate::test_home();
    let mut work = vec![write_doc("made.rs")];
    work.extend(finish());
    let fx = drafted_with(vec![work]);
    fx.dispatch(FIRST).await;
    std::fs::write(fx.step_dir(FIRST).join("result.json"), "{").expect("write");
    let mut work = vec![write_doc("other.rs")];
    work.extend(finish());
    fx.says(vec![work]);
    let report = fx.dispatch(FIRST).await;
    assert_eq!(status_of(&report), DispatchStatus::Complete);
    assert_eq!(fx.script.sent.lock().expect("sent")[0].len(), 1, "anew");
    assert_eq!(fx.last_commit().0, [DOC, "other.rs"]);
    assert!(fx.step_dir(FIRST).join("dropped-1.patch").exists());
}

/// A step whose result is not kept goes on after a restart, so nothing is
/// added to what it said.
#[tokio::test]
async fn a_step_without_a_kept_result_can_go_on() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_with(vec![finish()]);
    std::fs::create_dir_all(fx.step_dir(FIRST).join("result.json/x")).expect("mkdir");
    fx.dispatch(FIRST).await;
    let so_far = crate::factory::conversation::so_far(&fx.step_dir(FIRST));
    let last = so_far.expect("read").expect("some").messages.pop();
    assert!(last.expect("one").tool_calls.is_some(), "its last reply");
}
