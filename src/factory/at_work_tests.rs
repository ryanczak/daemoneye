use super::*;
use crate::ai::{Message, ToolResult};
use crate::factory::conversation::{Conversation, Counted};
use crate::factory::facts::Used;

fn call(name: &str, arguments: &str) -> ToolCall {
    ToolCall {
        id: "c".into(),
        name: name.into(),
        arguments: arguments.into(),
        thought_signature: None,
    }
}

fn keep(log: &Conversation, turns: usize, changed_at: Option<i64>, message: Message) {
    let counted = Counted {
        turns,
        cost_usd: turns as f64,
        used: &Used::default(),
        changed_at,
    };
    log.keep(&[message], &counted);
}

fn message(calls: Vec<ToolCall>, results: Vec<(&str, &str)>) -> Message {
    let result = |(name, content): (&str, &str)| ToolResult {
        tool_call_id: "c".into(),
        tool_name: name.into(),
        content: content.into(),
    };
    Message {
        role: "assistant".into(),
        content: String::new(),
        tool_calls: Some(calls),
        tool_results: Some(results.into_iter().map(result).collect()),
        turn: None,
    }
}

#[test]
fn what_a_step_does_is_read_from_its_end() {
    let dir = tempfile::tempdir().expect("tempdir");
    assert_eq!(at_work(dir.path()), None);
    let log = Conversation::begin(dir.path()).expect("begin");
    assert_eq!(at_work(dir.path()), None, "nothing said yet");
    let list = "[x] 1. One\n[~] 2. Write the docs\n[ ] 3. Three\n";
    let test = call("run_terminal_command", r#"{"command": "cargo test"}"#);
    keep(
        &log,
        1,
        Some(77),
        message(vec![test], vec![(UPDATE_TASKS, list)]),
    );
    let refused = (UPDATE_TASKS, "Error: unknown task id 9");
    keep(&log, 2, None, message(Vec::new(), vec![refused]));
    let now = at_work(dir.path()).expect("at work");
    assert_eq!((now.turns, now.cost_usd), (2, 2.0));
    assert_eq!(now.changed_at, Some(77));
    assert_eq!(now.call.as_deref(), Some("cargo test"));
    assert!(now.call_at.is_some_and(|at| at > 1_700_000_000));
    assert_eq!(now.task.as_deref(), Some("2. Write the docs (1 of 3 done)"));

    // A list with nothing under way, and more than is read, in one line that is
    // cut at its start; and a line that is half written.
    let done = (UPDATE_TASKS, "[x] 1. One\n");
    keep(&log, 3, None, message(Vec::new(), vec![done]));
    assert_eq!(at_work(dir.path()).expect("at work").task, None);
    let big = "x".repeat(TAIL as usize);
    keep(
        &log,
        4,
        None,
        message(Vec::new(), vec![("read_file", &big)]),
    );
    keep(
        &log,
        5,
        None,
        message(vec![call("edit_file", r#"{"path": "a.rs"}"#)], vec![]),
    );
    let file = dir.path().join(FILE);
    let mut bytes = std::fs::read(&file).expect("read");
    bytes.extend_from_slice(b"{\"turns\": 6, \"cost");
    std::fs::write(&file, bytes).expect("write");
    let now = at_work(dir.path()).expect("at work");
    assert_eq!(
        (now.turns, now.call.as_deref()),
        (5, Some("edit_file a.rs"))
    );
}

#[test]
fn a_call_is_one_line() {
    for (name, arguments, said) in [
        ("run_terminal_command", r#"{"command": "a\nb"}"#, "a …"),
        (
            "read_file",
            r#"{"path": "a.rs", "pattern": "x"}"#,
            "read_file a.rs",
        ),
        ("run_checks", "{}", "run_checks"),
        ("submit_work", "no json", "submit_work"),
    ] {
        assert_eq!(call_words(&call(name, arguments)), said);
    }
    let long = format!(r#"{{"path": "{}"}}"#, "ä".repeat(400));
    let said = call_words(&call("read_file", &long));
    assert_eq!(said, format!("read_file {} …", "ä".repeat(300)));
}
