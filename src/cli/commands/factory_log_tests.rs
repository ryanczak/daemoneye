use super::*;
use crate::ai::ToolResult;
use crate::ai::types::ToolCall;
use crate::factory::conversation::{Conversation, Counted};
use crate::factory::facts::{StepFacts, Used};
use crate::factory::ledger::{DispatchStatus, OutcomeResult};
use crate::factory::{StepKind, append};
use chrono::{TimeZone, Utc};

const RUN: &str = "r20261201-000000-aaaa";

fn message(role: &str, content: &str) -> Message {
    Message {
        role: role.into(),
        content: content.into(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    }
}

fn calls(command: &str) -> Message {
    Message {
        tool_calls: Some(vec![ToolCall {
            id: "c".into(),
            name: "run_terminal_command".into(),
            arguments: serde_json::json!({ "command": command }).to_string(),
            thought_signature: None,
        }]),
        ..message("assistant", "I look.")
    }
}

fn results(content: &str) -> Message {
    Message {
        tool_results: Some(vec![ToolResult {
            tool_call_id: "c".into(),
            tool_name: "run_terminal_command".into(),
            content: content.into(),
        }]),
        ..message("user", "")
    }
}

struct Run(tempfile::TempDir);

impl Run {
    fn new() -> Run {
        let run = Run(tempfile::tempdir().expect("tempdir"));
        run.start(RUN, "/src/web");
        run
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    fn record(&self, run: &str, record: &LedgerRecord) {
        let id = RunId::parse(run).expect("an id");
        let ledger = ledger_path(self.root(), &id);
        std::fs::create_dir_all(ledger.parent().expect("a directory")).expect("mkdir");
        append(&ledger, record).expect("append");
    }

    fn start(&self, run: &str, repo: &str) {
        self.record(
            run,
            &LedgerRecord::RunStarted {
                ts: Utc.timestamp_opt(0, 0).unwrap(),
                run: run.into(),
                repo: repo.into(),
                milestone: "m".into(),
                branch: "b".into(),
                base_sha: "a".into(),
                goal: None,
            },
        );
    }

    fn begins(&self, step: &str) -> PathBuf {
        self.record(
            RUN,
            &LedgerRecord::StepIntent {
                ts: Utc.timestamp_opt(0, 0).unwrap(),
                step: step.into(),
                phase: 1,
                kind: StepKind::Dispatch,
            },
        );
        let dir = self.root().join(RUN).join("steps").join(step);
        std::fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    fn ends(&self, step: &str) {
        let status = DispatchStatus::Complete;
        self.record(
            RUN,
            &LedgerRecord::StepOutcome {
                ts: Utc.timestamp_opt(0, 0).unwrap(),
                step: step.into(),
                cost_usd: 0.0,
                result: OutcomeResult::Dispatched { status },
                facts: Some(Box::new(StepFacts {
                    ended: Some("done".into()),
                    ..StepFacts::default()
                })),
            },
        );
    }

    fn log(&self, step: Option<&str>, full: bool) -> Result<Log, String> {
        Log::open(self.root(), &RunId::parse(RUN).expect("an id"), step, full)
    }
}

fn keep(log: &Conversation, messages: &[Message]) {
    let counted = Counted {
        turns: 1,
        cost_usd: 0.0,
        used: &Used::default(),
        changed_at: None,
    };
    log.keep(messages, &counted);
}

/// What is said is shown once, over the end of the step.
#[test]
fn a_running_step_is_followed_to_its_end() {
    let run = Run::new();
    assert!(
        run.log(None, false)
            .is_err_and(|e| e.contains("no model has said"))
    );
    let dir = run.begins("p01-dispatch-1");
    let said = Conversation::begin(&dir).expect("begin");
    keep(&said, &[message("user", "Do it."), calls("ls \u{1b}[2J")]);
    let mut log = run.log(None, false).expect("open");
    assert_eq!(log.title(), format!("run {RUN}, step p01-dispatch-1"));
    let first = log.more().expect("more");
    let shown = "\n── told ──\nDo it.\n\n── turn 1 ──\nI look.\n→ ls ";
    assert!(first.starts_with(shown), "{first}");
    assert!(!first.contains('\u{1b}'), "{first:?}");
    assert_eq!(log.more().expect("more"), "");
    assert_eq!(log.ended(), None);

    let lines: String = (1..=20).map(|n| format!("line {n}\n")).collect();
    let odd = Message {
        content: "I \u{1b}[2J see.".into(),
        ..calls("cat x")
    };
    keep(
        &said,
        &[results(&lines.replace("line 20", "line 20\u{1b}[2J")), odd],
    );
    let more = log.more().expect("more");
    let cut = "← run_terminal_command\n  | line 1\n  | line 2\n  | line 3\n  | line 4\n  \
               | … 8 more lines, with --full\n  | line 13\n";
    assert!(more.starts_with(cut), "{more}");
    assert!(more.contains("\n\n── turn 2 ──\nI "), "{more}");
    assert!(
        more.contains("  | line 20") && !more.contains('\u{1b}'),
        "{more:?}"
    );

    // The step ends, and its transcript has less than was said.
    let less = serde_json::json!({"model": "m", "closed": true, "messages": [
        message("user", "Do it."), calls("ls"), results("[elided]")]});
    std::fs::write(dir.join(step_dir::TRANSCRIPT), less.to_string()).expect("write");
    keep(&said, &[results("bye")]);
    run.ends("p01-dispatch-1");
    assert_eq!(log.ended().as_deref(), Some("the step ended: done"));
    let last = log.more().expect("more");
    assert_eq!(last, "← run_terminal_command\n  | bye\n");
    assert_eq!(log.more().expect("more"), "");

    let mut full = run.log(Some("p01-dispatch-1"), true).expect("open");
    let all = full.more().expect("more");
    assert!(
        all.contains("  | line 5\n") && all.contains("\"command\": \"cat x\""),
        "{all}"
    );
    // One from before the conversation was kept.
    std::fs::remove_file(dir.join(conversation::FILE)).expect("remove");
    assert_eq!(log.more().expect("more"), "", "not again");
    let mut old = run.log(None, false).expect("open");
    assert!(old.more().expect("more").contains("  | [elided]\n"));
}

/// A ledger that makes no sense has no step at work.
#[test]
fn a_broken_ledger_ends_the_log() {
    let run = Run::new();
    let said = Conversation::begin(&run.begins("p01-draft-1")).expect("begin");
    keep(&said, &[message("user", "Do it.")]);
    let log = run.log(None, false).expect("open");
    run.start(RUN, "/src/web");
    assert!(log.ended().is_some());
}

#[test]
fn a_step_that_begins_again_is_shown_again() {
    let run = Run::new();
    let dir = run.begins("p01-draft-1");
    let said = Conversation::begin(&dir).expect("begin");
    keep(&said, &[message("user", "Do it."), calls("ls")]);
    let mut log = run.log(None, false).expect("open");
    log.more().expect("more");
    let again = Conversation::begin(&dir).expect("begin");
    keep(&again, &[message("user", "Do it now.")]);
    let more = log.more().expect("more");
    assert_eq!(
        more,
        "\n── the step begins again ──\n\n── told ──\nDo it now.\n"
    );
}

#[test]
fn the_newest_step_is_shown_unless_one_is_named() {
    let run = Run::new();
    for step in ["p01-draft-1", "p01-dispatch-1"] {
        let said = Conversation::begin(&run.begins(step)).expect("begin");
        keep(&said, &[message("user", step)]);
        run.ends(step);
    }
    run.begins("p01-gates-1");
    let shown = |step| run.log(step, false).map(|log| log.step);
    assert_eq!(shown(None).as_deref(), Ok("p01-dispatch-1"));
    assert_eq!(shown(Some("p01-draft-1")).as_deref(), Ok("p01-draft-1"));
    let err = shown(Some("p01-gates-1")).expect_err("no conversation");
    assert!(
        err.ends_with("there are p01-draft-1, p01-dispatch-1"),
        "{err}"
    );
}

#[test]
fn a_projects_unfinished_run_comes_before_its_newest() {
    let run = Run::new();
    let (over, other) = ("r20261202-000000-bbbb", "r20261203-000000-cccc");
    run.start(over, "/src/web");
    run.start(other, "/src/other");
    let finish = |id: &str| {
        run.record(
            id,
            &LedgerRecord::RunFinished {
                ts: Utc.timestamp_opt(1, 0).unwrap(),
                reason: crate::factory::FinishReason::Finished,
            },
        );
    };
    finish(over);
    let projects = serde_json::json!([{"name": "web", "repo": "/src/web",
        "added": "2026-12-01T00:00:00Z"}]);
    std::fs::write(run.root().join("projects.json"), projects.to_string()).expect("write");
    let of = |word: &str| run_of(run.root(), word).map(|id| id.as_str().to_string());
    assert_eq!(of("web").as_deref(), Ok(RUN));
    finish(RUN);
    assert_eq!(of("web").as_deref(), Ok(over));
    assert_eq!(of(other).as_deref(), Ok(other));
    assert!(of("nope").is_err_and(|e| e.contains("no project or run")));
}
