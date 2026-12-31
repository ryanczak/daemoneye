//! The role loop's tests: a scripted AI client plus a fake `RoleTools`, so
//! every loop behaviour is driven by a queue of replies.

use serde_json::json;
use tokio::sync::mpsc::UnboundedSender;

use super::*;
use crate::ai::retry_class::ProviderFailure;
use crate::ai::types::TokenBreakdown;
use crate::ai::{AiClient, AiEvent, ToolSelection};
use crate::config::parse_provider;
use crate::cost::spend::SpendLedger;
use crate::factory::ledger::ReviewVerdict;

/// A scripted reply: either the events one `chat` call sends, or the error
/// it returns.
enum Reply {
    Events(Vec<AiEvent>),
    Err(anyhow::Error),
}

/// A model double: each `chat` call pops the next scripted reply and records
/// the messages and selection it was given.
struct ScriptedClient {
    replies: std::sync::Mutex<Vec<Reply>>,
    pub calls: std::sync::Mutex<Vec<(Vec<Message>, ToolSelection)>>,
}

impl ScriptedClient {
    fn new(replies: Vec<Reply>) -> Self {
        ScriptedClient {
            replies: std::sync::Mutex::new(replies),
            calls: std::sync::Mutex::new(Vec::new()),
        }
    }

    fn called(&self) -> usize {
        self.calls.lock().unwrap().len()
    }
}

#[async_trait::async_trait]
impl AiClient for ScriptedClient {
    async fn chat(
        &self,
        _system_prompt: &str,
        messages: Vec<Message>,
        tx: UnboundedSender<AiEvent>,
        _use_tools: bool,
        tools: ToolSelection,
    ) -> anyhow::Result<()> {
        self.calls.lock().unwrap().push((messages, tools));
        match self.replies.lock().unwrap().remove(0) {
            Reply::Events(events) => {
                for ev in events {
                    tx.send(ev).unwrap();
                }
                Ok(())
            }
            Reply::Err(e) => Err(e),
        }
    }
}

/// A fake tool runner: records the calls it runs and answers each with a
/// fixed text.
struct FakeTools {
    pub run_names: std::sync::Mutex<Vec<String>>,
    pub run_calls: std::sync::Mutex<Vec<RecordedCall>>,
}

/// What a recorded call carried, for the fields the loop must pass through.
#[derive(Debug)]
enum RecordedKind {
    Foreground {
        cmd: String,
        shell: Option<String>,
        host: Option<String>,
        timeout_secs: Option<u64>,
        interactive: bool,
    },
    Other,
}

#[derive(Debug)]
struct RecordedCall {
    kind: RecordedKind,
}

impl FakeTools {
    fn new() -> Self {
        FakeTools {
            run_names: std::sync::Mutex::new(Vec::new()),
            run_calls: std::sync::Mutex::new(Vec::new()),
        }
    }
}

#[async_trait::async_trait]
impl RoleTools for FakeTools {
    fn refused(&self, call: &PendingCall, said: &str) {
        let name = call.wire_name();
        assert!(said.starts_with(name), "{said}");
        self.run_names.lock().unwrap().push(format!("no {name}"));
    }

    async fn run(&self, call: &PendingCall) -> String {
        self.run_names
            .lock()
            .unwrap()
            .push(call.wire_name().to_string());
        self.run_calls.lock().unwrap().push(RecordedCall {
            kind: match &call.kind {
                CallKind::Foreground {
                    cmd,
                    shell,
                    host,
                    timeout_secs,
                    interactive,
                } => RecordedKind::Foreground {
                    cmd: cmd.clone(),
                    shell: shell.clone(),
                    host: host.clone(),
                    timeout_secs: *timeout_secs,
                    interactive: *interactive,
                },
                _ => RecordedKind::Other,
            },
        });
        format!("ran {}", call.wire_name())
    }
}

fn reply_events(calls: Vec<AiEvent>) -> Reply {
    let mut events = vec![AiEvent::Token("working".to_string())];
    events.extend(calls);
    events.push(AiEvent::Done(TokenBreakdown::default()));
    Reply::Events(events)
}

/// A reply whose stream was cut off at the token limit: `Truncated` arrives
/// before `Done`.
fn truncated_reply(calls: Vec<AiEvent>) -> Reply {
    let mut events = vec![AiEvent::Token("working".to_string())];
    events.extend(calls);
    events.push(AiEvent::Truncated);
    events.push(AiEvent::Done(TokenBreakdown::default()));
    Reply::Events(events)
}

fn text_reply() -> Reply {
    reply_events(vec![])
}

fn mcp_call(name: &str, arguments: serde_json::Value) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: format!("call-{name}"),
        thought_signature: None,
        kind: CallKind::Mcp {
            name: name.to_string(),
            arguments,
        },
    })
}

fn read_file_call(path: &str) -> AiEvent {
    AiEvent::Tool(PendingCall {
        id: format!("call-read-{path}"),
        thought_signature: None,
        kind: CallKind::File(crate::ai::FileCall::ReadFile {
            path: path.to_string(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }),
    })
}

fn step() -> RoleStep {
    RoleStep {
        session: Vec::new(),
        task: Task::Review,
        system_prompt: "review".to_string(),
        brief: "the brief".to_string(),
        tools: vec!["read_file".to_string(), "run_terminal_command".to_string()],
        max_turns: 6,
        cost_left_usd: None,
        milestone_dir: "docs/dev/milestones/M54-factory".to_string(),
        run: Run::default(),
    }
}

fn priced_entry() -> ModelEntry {
    ModelEntry {
        provider: parse_provider("anthropic"),
        model: "claude-sonnet-4-6".to_string(),
        input_cost_per_mtok: Some(3.0),
        output_cost_per_mtok: Some(15.0),
        cache_read_cost_per_mtok: Some(0.3),
        cache_write_cost_per_mtok: Some(3.75),
        ..Default::default()
    }
}

fn config() -> Config {
    Config::default()
}

fn cost<'a>(entry: &'a ModelEntry, spend: &'a SpendLedger, config: &'a Config) -> RoleCost<'a> {
    RoleCost {
        model_entry: entry,
        spend,
        config,
        run_id: "20261227220000-abcd",
    }
}

fn valid_review() -> AiEvent {
    mcp_call(
        "submit_review",
        json!({
            "verdict": "approved",
            "summary": "clean",
            "findings": [],
            "checks_run": ["cargo test"]
        }),
    )
}

fn invalid_review() -> AiEvent {
    mcp_call(
        "submit_review",
        json!({
            "verdict": "maybe",
            "summary": "unsure",
            "findings": [],
            "checks_run": ["cargo test"]
        }),
    )
}

fn end_of(report: &StepReport) -> &StepEnd {
    &report.end
}

#[tokio::test]
async fn a_valid_result_ends_the_step() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        reply_events(vec![read_file_call("docs/a.md")]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(r)
            if matches!(r, crate::factory::roles::ReviewerResult::Reviewed(v) if v.verdict == ReviewVerdict::Approved)),
        "expected Review(approved), got {:?}",
        report.end
    );
    assert_eq!(report.turns, 2);
    assert_eq!(*tools.run_names.lock().unwrap(), vec!["read_file"]);
    let calls = client.calls.lock().unwrap();
    let (_, second_selection) = &calls[1];
    let second_messages = &calls[1].0;
    let assistant = &second_messages[1];
    assert_eq!(assistant.role, "assistant");
    let tool_calls = assistant.tool_calls.as_ref().unwrap();
    assert_eq!(tool_calls.len(), 1);
    assert_eq!(tool_calls[0].name, "read_file");
    let results = second_messages[2].tool_results.as_ref().unwrap();
    assert_eq!(results[0].content, "ran read_file");
    assert_eq!(second_selection.only, Some(step.tools.clone()));
    assert!(second_selection.loaded.is_empty());
    assert_eq!(
        second_selection
            .dynamic
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        vec!["submit_review"]
    );
    let selections: Vec<ToolSelection> = calls.iter().map(|(_, s)| s.clone()).collect();
    drop(calls);
    for selection in &selections {
        assert_eq!(selection.only, Some(step.tools.clone()));
        assert!(selection.loaded.is_empty());
        assert_eq!(selection.dynamic.len(), 1);
        assert_eq!(selection.dynamic[0].name, "submit_review");
    }
}

#[tokio::test]
async fn a_refused_result_gets_one_retry() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        reply_events(vec![invalid_review()]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "expected Review after one retry, got {:?}",
        report.end
    );
    let error_text = {
        let calls = client.calls.lock().unwrap();
        let last = calls.last().unwrap();
        last.0.last().unwrap().tool_results.as_ref().unwrap()[0]
            .content
            .clone()
    };
    assert!(
        error_text.starts_with("Error:"),
        "the refused result comes back as an error: {error_text}"
    );

    let client = ScriptedClient::new(vec![
        reply_events(vec![invalid_review()]),
        reply_events(vec![invalid_review()]),
    ]);
    let tools = FakeTools::new();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::InvalidResult(e) if e.contains("maybe")),
        "expected InvalidResult, got {:?}",
        report.end
    );
}

#[tokio::test]
async fn a_tool_outside_the_step_is_refused_unrun() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        reply_events(vec![
            AiEvent::Tool(PendingCall {
                id: "call-shells".to_string(),
                thought_signature: None,
                kind: CallKind::Shell(crate::ai::ShellCall::ListShells { scope: None }),
            }),
            mcp_call("submit_phase_doc", json!({"outcome": "milestone_complete"})),
        ]),
        text_reply(),
        text_reply(),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    let names = std::mem::take(&mut *tools.run_names.lock().unwrap());
    assert_eq!(names, ["no list_shells", "no submit_phase_doc"]);
    let calls = client.calls.lock().unwrap();
    let (messages, _) = &calls[1];
    let results = messages[2].tool_results.as_ref().unwrap();
    let first = results[0].content.clone();
    let second = results[1].content.clone();
    drop(calls);
    assert!(
        first.contains("list_shells") && first.contains("not available"),
        "list_shells is named as unavailable: {first}"
    );
    assert!(
        second.contains("submit_phase_doc") && second.contains("not available"),
        "submit_phase_doc is named as unavailable: {second}"
    );
    assert!(matches!(end_of(&report), StepEnd::NoResult));
}

#[tokio::test]
async fn text_without_a_result_is_reminded_then_ends() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![text_reply(), text_reply()]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(matches!(end_of(&report), StepEnd::NoResult));
    assert_eq!(report.turns, 2);
    let calls = client.calls.lock().unwrap();
    let last = calls.last().unwrap();
    let reminder_role = last.0.last().unwrap().role.clone();
    let reminder_content = last.0.last().unwrap().content.clone();
    drop(calls);
    assert_eq!(reminder_role, "user");
    assert!(
        reminder_content.contains("submit_review"),
        "the reminder names the result tool: {reminder_content}"
    );
}

#[tokio::test]
async fn the_turn_budget_ends_the_step() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        reply_events(vec![read_file_call("docs/a.md")]),
        reply_events(vec![read_file_call("docs/b.md")]),
        reply_events(vec![read_file_call("docs/c.md")]),
        reply_events(vec![read_file_call("docs/d.md")]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let mut step = step();
    step.max_turns = 3;
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(matches!(end_of(&report), StepEnd::TurnBudget));
    assert_eq!(report.turns, 3);
    assert_eq!(client.called(), 3);
}

#[tokio::test]
async fn the_cost_cap_ends_the_step() {
    let (_home, _dir) = crate::test_home();
    let usage = TokenBreakdown {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
        cache_read_tokens: 0,
        cache_write_tokens: 0,
    };
    let mut over = reply_events(vec![read_file_call("docs/a.md")]);
    let Reply::Events(events) = &mut over else {
        unreachable!("reply_events builds Events");
    };
    let last = events.len() - 1;
    events[last] = AiEvent::Done(usage);
    let client = ScriptedClient::new(vec![over]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let mut step = step();
    step.cost_left_usd = Some(1.0);
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::CostCap { spent_usd } if *spent_usd > 0.0),
        "expected CostCap with spend, got {:?}",
        report.end
    );
    assert!(report.cost_usd > 0.0);
    assert_eq!(report.turns, 1);

    let client = ScriptedClient::new(vec![reply_events(vec![valid_review()])]);
    let tools = FakeTools::new();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "a valid result wins over the cap, got {:?}",
        report.end
    );
}

#[tokio::test]
async fn provider_failures_end_the_step_by_kind() {
    let (_home, _dir) = crate::test_home();
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let failure = |kind| {
        anyhow::Error::new(ProviderFailure::new(
            kind,
            None,
            "the provider refused".to_string(),
        ))
    };
    let cases: [(FailureKind, &str); 4] = [
        (FailureKind::Quota, "Quota"),
        (FailureKind::RateLimited, "Quota"),
        (FailureKind::Unavailable, "Infra"),
        (FailureKind::Rejected, "Rejected"),
    ];
    for (kind, expected) in cases {
        let client = ScriptedClient::new(vec![Reply::Err(failure(kind))]);
        let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
        assert_eq!(client.called(), 1);
        assert!(
            matches!(
                (&report.end, expected),
                (StepEnd::Quota(_), "Quota")
                    | (StepEnd::Infra(_), "Infra")
                    | (StepEnd::Rejected(_), "Rejected")
            ),
            "{kind:?} ends {expected}, got {:?}",
            report.end
        );
    }

    let client = ScriptedClient::new(vec![Reply::Err(anyhow::anyhow!("circuit open"))]);
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(matches!(end_of(&report), StepEnd::Infra(_)));

    let client = ScriptedClient::new(vec![Reply::Events(vec![AiEvent::Token("half".into())])]);
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(matches!(end_of(&report), StepEnd::Infra(m) if m.contains("without finishing")));
}

#[tokio::test]
async fn the_daily_cap_refuses_before_the_call() {
    let (_home, _dir) = crate::test_home();
    let entry = priced_entry();
    let mut cfg = config();
    cfg.budget.max_cost_per_day = 1.0;
    let spend = SpendLedger::new();
    spend.record(5.0);
    let client = ScriptedClient::new(vec![]);
    let tools = FakeTools::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::DailyCap(m) if !m.is_empty()),
        "expected DailyCap, got {:?}",
        report.end
    );
    assert_eq!(client.called(), 0);
}

#[test]
fn old_tool_output_is_elided_over_the_cap() {
    let big = "x".repeat(500_000);
    let message_with_result = |id: &str, content: &str| Message {
        role: "user".to_string(),
        content: String::new(),
        tool_calls: None,
        tool_results: Some(vec![ToolResult {
            tool_call_id: id.to_string(),
            tool_name: "read_file".to_string(),
            content: content.to_string(),
        }]),
        turn: None,
    };
    let brief = Message {
        role: "user".to_string(),
        content: "the brief".to_string(),
        tool_calls: None,
        tool_results: None,
        turn: Some(1),
    };
    let last = Message {
        role: "user".to_string(),
        content: "the newest question".to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    };
    let mut history = vec![
        brief.clone(),
        message_with_result("old", &big),
        message_with_result("mid", &big),
        last.clone(),
    ];
    compact_history(&mut history, 600_000);
    assert_eq!(history[0].content, "the brief");
    assert!(
        history[1].tool_results.as_ref().unwrap()[0]
            .content
            .starts_with("[elided:"),
        "the oldest tool result is elided first"
    );
    assert_eq!(
        history[2].tool_results.as_ref().unwrap()[0].content,
        big,
        "the last two messages are untouched"
    );
    assert_eq!(history[3].content, "the newest question");
    let total: usize = history
        .iter()
        .map(|m| {
            m.content.len()
                + m.tool_results
                    .iter()
                    .flatten()
                    .map(|r| r.content.len())
                    .sum::<usize>()
        })
        .sum();
    assert!(total <= 600_000, "total {total} ends at or under the cap");

    let mut untouched = vec![brief, message_with_result("only", &big), last];
    compact_history(&mut untouched, 600_000);
    assert_eq!(
        untouched[1].tool_results.as_ref().unwrap()[0].content,
        big,
        "a history with nothing elidable is unchanged"
    );
}

#[test]
fn an_oversized_brief_alone_is_left_as_it_is() {
    let brief = Message {
        role: "user".to_string(),
        content: "b".repeat(700_000),
        tool_calls: None,
        tool_results: None,
        turn: Some(1),
    };
    let mut alone = vec![brief.clone()];
    compact_history(&mut alone, 600_000);
    assert_eq!(alone.len(), 1);
    assert_eq!(
        alone[0].content.len(),
        700_000,
        "a lone brief is left as it is"
    );
    let remind = Message {
        role: "user".to_string(),
        content: "Call the `submit_review` tool with your result to end this step.".to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    };
    let mut two = vec![brief, remind.clone()];
    compact_history(&mut two, 600_000);
    assert_eq!(two.len(), 2);
    assert_eq!(two[0].content.len(), 700_000, "the brief is never touched");
    assert_eq!(
        two[1].content, remind.content,
        "the reminder is left as it is"
    );
}

#[tokio::test]
async fn the_loop_keeps_a_commands_arguments() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        reply_events(vec![AiEvent::ToolCall {
            id: "call-cmd".to_string(),
            cmd: "cargo test".to_string(),
            wait: None,
            interactive: false,
            thought_signature: None,
            shell: Some("bash".to_string()),
            host: Some("web01".to_string()),
            timeout_secs: Some(900),
        }]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "got {:?}",
        report.end
    );
    let calls = tools.run_calls.lock().unwrap();
    assert_eq!(
        calls.len(),
        1,
        "the command ran (the review ended the step, unrun): {calls:?}"
    );
    match &calls[0].kind {
        RecordedKind::Foreground {
            cmd,
            shell,
            host,
            timeout_secs,
            interactive,
        } => {
            assert_eq!(cmd, "cargo test");
            assert_eq!(shell.as_deref(), Some("bash"));
            assert_eq!(host.as_deref(), Some("web01"));
            assert_eq!(*timeout_secs, Some(900));
            assert!(!*interactive);
        }
        other => panic!("expected a Foreground record, got {other:?}"),
    }
}

#[tokio::test]
async fn the_loop_ends_on_a_blocked_review() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![reply_events(vec![mcp_call(
        "submit_review",
        json!({
            "verdict": "blocked",
            "blocker": "the phase doc is not in the checkout",
        }),
    )])]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(r)
            if matches!(r, crate::factory::roles::ReviewerResult::Blocked { blocker }
                if blocker == "the phase doc is not in the checkout")),
        "expected Review(Blocked) on the first try, got {:?}",
        report.end
    );
    assert_eq!(report.turns, 1, "the first submit ends the step");
}

#[tokio::test]
async fn a_step_goes_on_from_its_session() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![reply_events(vec![valid_review()])]);
    let (entry, cfg, spend) = (priced_entry(), config(), SpendLedger::new());
    let mut step = step();
    step.session = vec![
        Message {
            role: "user".to_string(),
            content: "an earlier brief".to_string(),
            tool_calls: None,
            tool_results: None,
            turn: None,
        },
        Message {
            role: "assistant".to_string(),
            content: "an earlier reply".to_string(),
            tool_calls: None,
            tool_results: None,
            turn: None,
        },
    ];
    let tools = FakeTools::new();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;

    let calls = client.calls.lock().unwrap();
    let sent: Vec<&str> = calls[0].0.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(sent, ["an earlier brief", "an earlier reply", "the brief"]);
    let own: Vec<&str> = report.messages.iter().map(|m| m.content.as_str()).collect();
    assert_eq!(own, ["the brief", "working"], "the step's own part only");
}

#[tokio::test]
async fn the_reply_that_ends_a_step_is_kept() {
    let (_home, _dir) = crate::test_home();
    let (entry, cfg, spend) = (priced_entry(), config(), SpendLedger::new());
    let step = step();
    let names = |m: &Message| -> Vec<String> {
        let calls = m.tool_calls.iter().flatten();
        calls.map(|c| c.name.clone()).collect()
    };

    let client = ScriptedClient::new(vec![reply_events(vec![
        read_file_call("a.md"),
        valid_review(),
        read_file_call("b.md"),
    ])]);
    let tools = FakeTools::new();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert_eq!(*tools.run_names.lock().unwrap(), ["read_file"]);
    assert_eq!(
        report.messages.len(),
        3,
        "the brief, the reply, its results"
    );
    assert_eq!(report.messages[1].role, "assistant");
    assert_eq!(names(&report.messages[1]), ["read_file", "submit_review"]);
    let results = report.messages[2].tool_results.as_ref().unwrap();
    assert_eq!(results.len(), 1, "the result call has none yet");
    assert_eq!(results[0].tool_call_id, "call-read-a.md");

    let alone = ScriptedClient::new(vec![reply_events(vec![valid_review()])]);
    let report = run_role_step(&alone, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert_eq!(report.messages.len(), 2, "no empty message of results");
    assert_eq!(names(&report.messages[1]), ["submit_review"]);
}

#[test]
fn a_compaction_keeps_earlier_outcomes() {
    let text = |role: &str, content: &str| Message {
        role: role.to_string(),
        content: content.to_string(),
        tool_calls: None,
        tool_results: None,
        turn: None,
    };
    let result = |tool: &str, content: &str| ToolResult {
        tool_call_id: format!("call-{tool}"),
        tool_name: tool.to_string(),
        content: content.to_string(),
    };
    let outcome = "This step was not kept: its file changes are undone. blocked";
    let mut history = vec![
        text("user", "an earlier brief"),
        results_message(&[
            result("submit_phase_doc", outcome),
            result("read_file", &"x".repeat(400)),
        ]),
        text("user", "the brief"),
        results_message(&[result("read_file", &"y".repeat(400))]),
        text("assistant", "on it"),
        text("user", "go on"),
    ];
    compact_history(&mut history, 200);
    let kept = |i: usize, n: usize| -> &str {
        let results = history[i].tool_results.as_ref().unwrap();
        &results[n].content
    };
    assert_eq!(kept(1, 0), outcome);
    assert!(kept(1, 1).starts_with("[elided: 400 bytes"));
    assert!(kept(3, 0).starts_with("[elided: 400 bytes"));
}

// ── A cut-off reply is told to the model ─────────────────────────────────

#[tokio::test]
async fn a_cut_off_reply_without_calls_is_reminded_to_write_less() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        truncated_reply(vec![]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "a call-free truncated reply still counts as call-free, got {:?}",
        report.end
    );
    let calls = client.calls.lock().unwrap();
    let second = &calls[1].0;
    let reminder = second.last().unwrap();
    assert_eq!(reminder.role, "user");
    assert!(
        reminder.content.starts_with(
            "Your reply was cut off at the limit of 8192 tokens. Write less before the next call."
        ),
        "the reminder names the limit and says to write less: {}",
        reminder.content
    );
    assert!(
        reminder.content.contains("submit_review"),
        "today's sentence follows: {}",
        reminder.content
    );
}

#[tokio::test]
async fn a_cut_off_reply_with_calls_appends_to_the_last_tool_result() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        truncated_reply(vec![read_file_call("docs/a.md")]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "got {:?}",
        report.end
    );
    let calls = client.calls.lock().unwrap();
    let second = &calls[1].0;
    let results = second[2].tool_results.as_ref().unwrap();
    let last = results.last().unwrap();
    assert!(
        last.content.ends_with(
            "\n\nYour reply was cut off at the limit of 8192 tokens; \
             a call after this one did not arrive."
        ),
        "the last tool result carries the reminder: {}",
        last.content
    );
    assert!(
        second[2].content.is_empty(),
        "the message's own content stays empty: {:?}",
        second[2].content
    );
}

#[tokio::test]
async fn a_refused_result_in_a_cut_off_reply_does_not_count_as_a_refusal() {
    let (_home, _dir) = crate::test_home();
    let client = ScriptedClient::new(vec![
        truncated_reply(vec![invalid_review(), read_file_call("docs/a.md")]),
        reply_events(vec![invalid_review()]),
        reply_events(vec![valid_review()]),
    ]);
    let tools = FakeTools::new();
    let entry = priced_entry();
    let cfg = config();
    let spend = SpendLedger::new();
    let step = step();
    let report = run_role_step(&client, &tools, &step, &cost(&entry, &spend, &cfg)).await;
    assert!(
        matches!(end_of(&report), StepEnd::Review(_)),
        "the truncated step's refusal does not end it: got {:?}",
        report.end
    );
    let calls = client.calls.lock().unwrap();
    let second = &calls[1].0;
    let results = second[2].tool_results.as_ref().unwrap();
    assert!(
        results.iter().any(|r| r.content.starts_with("Error:")),
        "the refused result still gets its error: {results:?}"
    );
    assert_eq!(
        results.len(),
        2,
        "the refused result and the read both ran: {results:?}"
    );
}

#[test]
fn the_reminder_names_the_entrys_own_limit() {
    assert_eq!(
        truncation_reminder(4096, false),
        "Your reply was cut off at the limit of 4096 tokens. Write less before the next call."
    );
    assert_eq!(
        truncation_reminder(65536, true),
        "\n\nYour reply was cut off at the limit of 65536 tokens; \
         a call after this one did not arrive."
    );
}

/// The executor submits its work as the other roles submit theirs.
#[tokio::test]
async fn submitted_work_ends_the_executors_step() {
    let (_home, _dir) = crate::test_home();
    let mut execute = step();
    execute.task = Task::Execute;
    let client = ScriptedClient::new(vec![
        reply_events(vec![mcp_call("submit_work", json!({"outcome": "done"}))]),
        reply_events(vec![mcp_call(
            "submit_work",
            json!({"outcome": "done", "summary": "wrote it"}),
        )]),
    ]);
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let cost = cost(&entry, &spend, &config);
    let report = run_role_step(&client, &FakeTools::new(), &execute, &cost).await;
    let StepEnd::Work(work) = report.end else {
        panic!("not the end of the work: {:?}", report.end);
    };
    assert!(matches!(work, WorkResult::Done { summary, notes: None } if summary == "wrote it"));
    assert_eq!(report.turns, 2, "the first one has no summary");
}

/// Runs calls, and has a word after each reply.
struct Watchful(FakeTools);

#[async_trait::async_trait]
impl RoleTools for Watchful {
    async fn run(&self, call: &PendingCall) -> String {
        self.0.run(call).await
    }

    async fn after_reply(&self) -> Option<String> {
        let ran = self.0.run_names.lock().unwrap().len();
        Some(format!("after {ran} calls"))
    }
}

/// What the tools say after a reply comes once, with its last result: the
/// backends drop a text beside results.
#[tokio::test]
async fn a_word_after_the_reply_comes_with_its_last_result() {
    let (_guard, _home) = crate::test_home();
    let two = vec![read_file_call("a"), read_file_call("b")];
    let client = ScriptedClient::new(vec![
        reply_events(two),
        text_reply(),
        reply_events(vec![valid_review()]),
    ]);
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let tools = Watchful(FakeTools::new());
    let tasks = crate::factory::tasks::TaskList::from_doc("");
    let tools = crate::factory::tasks::WithTasks::new(tasks, &tools);
    run_role_step(&client, &tools, &step(), &cost(&entry, &spend, &config)).await;
    let calls = client.calls.lock().unwrap();
    let results = calls[1].0.last().unwrap().tool_results.clone().unwrap();
    assert!(!results[0].content.contains("after"), "{results:?}");
    assert!(
        results[1].content.ends_with("\n\nafter 2 calls"),
        "{results:?}"
    );
    let reminder = calls[2].0.last().unwrap();
    assert!(
        !reminder.content.contains("after 2"),
        "no call, no word: {reminder:?}"
    );
}

/// Lets a step end at its fourth try.
struct Strict(std::sync::Mutex<usize>);

#[async_trait::async_trait]
impl RoleTools for Strict {
    async fn run(&self, _: &PendingCall) -> String {
        String::new()
    }

    async fn refuse_end(&self, _: &StepEnd) -> Option<String> {
        let mut tries = self.0.lock().unwrap();
        *tries += 1;
        (*tries < 4).then(|| format!("try {tries}"))
    }
}

/// Work that is not finished is no malformed result: the step goes on for as
/// long as it takes, and what was wrong then can be cut from a long history.
#[tokio::test]
async fn a_result_that_does_not_hold_is_no_refused_form() {
    let (_guard, _home) = crate::test_home();
    let replies = (0..4).map(|_| reply_events(vec![valid_review()])).collect();
    let client = ScriptedClient::new(replies);
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let tools = Strict(std::sync::Mutex::new(0));
    let report = run_role_step(&client, &tools, &step(), &cost(&entry, &spend, &config)).await;
    assert!(matches!(report.end, StepEnd::Review(_)), "{:?}", report.end);
    let calls = client.calls.lock().unwrap();
    let results = calls[3].0.last().unwrap().tool_results.clone().unwrap();
    assert_eq!(results[0].content, "Error: try 3");
    assert!(!is_outcome(&results[0]));
}

#[tokio::test]
async fn replies_that_are_cut_off_again_and_again_end_the_step() {
    let (_guard, _home) = crate::test_home();
    let cut = |n: usize| truncated_reply(vec![read_file_call(&format!("{n}"))]);
    let whole = || reply_events(vec![read_file_call("whole")]);
    let mut replies: Vec<_> = (0..3).map(cut).collect();
    replies.push(whole());
    replies.extend((0..6).map(cut));
    let client = ScriptedClient::new(replies);
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let cost = cost(&entry, &spend, &config);
    let step = RoleStep {
        max_turns: 20,
        ..step()
    };
    let report = run_role_step(&client, &FakeTools::new(), &step, &cost).await;
    match report.end {
        StepEnd::Stuck(_, why) => assert!(why.starts_with("4 replies in a row"), "{why}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(report.turns, 8, "a whole one begins the count again");
}

fn cannot_connect() -> Reply {
    Reply::Err(anyhow::anyhow!("connection refused"))
}

#[tokio::test]
async fn a_failure_of_the_network_is_waited_out() {
    let (_guard, _home) = crate::test_home();
    const WAITS: &[Duration] = &[Duration::from_millis(1), Duration::from_millis(2)];
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let cost = cost(&entry, &spend, &config);
    let patient = || RoleStep {
        run: Run {
            waits: WAITS,
            ..Run::default()
        },
        ..step()
    };
    // The count begins again with each reply.
    let client = ScriptedClient::new(vec![
        cannot_connect(),
        Reply::Events(vec![AiEvent::Token("half a".into())]),
        reply_events(vec![read_file_call("a")]),
        cannot_connect(),
        cannot_connect(),
        reply_events(vec![valid_review()]),
    ]);
    let report = run_role_step(&client, &FakeTools::new(), &patient(), &cost).await;
    assert!(matches!(report.end, StepEnd::Review(_)), "{:?}", report.end);
    assert_eq!((report.turns, client.called()), (2, 6));
    let asked = |at: usize| client.calls.lock().unwrap()[at].0.len();
    assert_eq!(asked(3), asked(5), "the same is asked again");

    let client = ScriptedClient::new((0..3).map(|_| cannot_connect()).collect());
    let report = run_role_step(&client, &FakeTools::new(), &patient(), &cost).await;
    assert!(matches!(report.end, StepEnd::Infra(_)), "{:?}", report.end);
    assert_eq!(client.called(), 3);
}

#[tokio::test]
async fn a_stop_ends_the_wait_for_the_network_and_for_the_model() {
    let (_guard, _home) = crate::test_home();
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let cost = cost(&entry, &spend, &config);
    let stop = StopSignal::default();
    let step = RoleStep {
        run: Run {
            waits: NETWORK_WAITS,
            stop: stop.clone(),
            ..Run::default()
        },
        ..step()
    };
    let client = ScriptedClient::new(vec![cannot_connect()]);
    let tools = FakeTools::new();
    let (report, ()) = tokio::join!(run_role_step(&client, &tools, &step, &cost), async {
        tokio::time::sleep(Duration::from_millis(20)).await;
        stop.set();
    });
    assert!(matches!(report.end, StepEnd::Stopped), "{:?}", report.end);
    let report = run_role_step(&client, &tools, &step, &cost).await;
    assert!(matches!(report.end, StepEnd::Stopped), "{:?}", report.end);
    assert_eq!(client.called(), 1, "nobody is asked after a stop");

    // A model that does not answer.
    struct Silent;
    #[async_trait::async_trait]
    impl AiClient for Silent {
        async fn chat(
            &self,
            _: &str,
            _: Vec<Message>,
            _: UnboundedSender<AiEvent>,
            _: bool,
            _: ToolSelection,
        ) -> anyhow::Result<()> {
            std::future::pending().await
        }
    }
    let stop = StopSignal::default();
    let step = RoleStep {
        run: Run {
            stop: stop.clone(),
            ..Run::default()
        },
        ..step
    };
    let asked = async {
        tokio::join!(run_role_step(&Silent, &tools, &step, &cost), async {
            tokio::time::sleep(Duration::from_millis(20)).await;
            stop.set();
        })
    };
    let asked = tokio::time::timeout(Duration::from_secs(20), asked).await;
    let (report, ()) = asked.expect("the stop ends it");
    assert!(matches!(report.end, StepEnd::Stopped), "{:?}", report.end);
}

#[tokio::test]
async fn a_step_goes_on_with_what_it_had_said() {
    let (_guard, _home) = crate::test_home();
    let dir = tempfile::tempdir().expect("tempdir");
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let cost = cost(&entry, &spend, &config);
    let first = RoleStep {
        max_turns: 2,
        run: Run {
            log: Conversation::begin(dir.path()).expect("begin"),
            ..Run::default()
        },
        ..step()
    };
    let replies = vec![
        reply_events(vec![read_file_call("a")]),
        reply_events(vec![]),
    ];
    let client = ScriptedClient::new(replies);
    let report = run_role_step(&client, &FakeTools::new(), &first, &cost).await;
    assert!(
        matches!(report.end, StepEnd::TurnBudget),
        "{:?}",
        report.end
    );
    let texts = |messages: &[Message]| serde_json::to_string(messages).expect("json");
    let so_far = crate::factory::conversation::so_far(dir.path()).expect("read");
    let so_far = so_far.expect("a conversation");
    assert_eq!(texts(&so_far.messages), texts(&report.messages));
    assert_eq!(so_far.turns, 2);

    let next = RoleStep {
        max_turns: 3,
        run: Run {
            so_far: Some(so_far),
            log: Conversation::go_on(dir.path()).expect("go on"),
            ..Run::default()
        },
        ..step()
    };
    let client = ScriptedClient::new(vec![reply_events(vec![read_file_call("b")])]);
    let last = run_role_step(&client, &FakeTools::new(), &next, &cost).await;
    assert_eq!(last.turns, 3, "its turns are counted on");
    assert_eq!(
        texts(&client.calls.lock().unwrap()[0].0),
        texts(&report.messages)
    );
    assert_eq!(last.messages.len(), report.messages.len() + 2);
}

/// A person can read all of it afterwards, also what the history does not have.
#[tokio::test]
async fn the_conversation_has_every_reply() {
    let (_guard, _home) = crate::test_home();
    let dir = tempfile::tempdir().expect("tempdir");
    let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
    let client = ScriptedClient::new(vec![
        text_reply(),
        reply_events(vec![invalid_review()]),
        reply_events(vec![invalid_review()]),
    ]);
    let step = RoleStep {
        run: Run {
            log: Conversation::begin(dir.path()).expect("begin"),
            ..Run::default()
        },
        ..step()
    };
    let cost = cost(&entry, &spend, &config);
    let report = run_role_step(&client, &FakeTools::new(), &step, &cost).await;
    assert!(matches!(report.end, StepEnd::InvalidResult(_)));
    let kept = crate::factory::conversation::so_far(dir.path());
    let kept = kept.expect("read").expect("some").messages;
    let replies: Vec<_> = kept.iter().filter(|m| m.role == "assistant").collect();
    assert_eq!(replies.len(), 3, "{kept:?}");
    assert!(!replies[0].content.is_empty() && replies[2].tool_calls.is_some());
    // The providers take no empty list of calls.
    let sent = report.messages.iter().find(|m| m.role == "assistant");
    assert!(sent.expect("one").tool_calls.is_none());
}

/// Slow checks, after a reply and when the work is submitted.
struct Slow(bool);

#[async_trait::async_trait]
impl RoleTools for Slow {
    async fn run(&self, _: &PendingCall) -> String {
        String::new()
    }

    async fn after_reply(&self) -> Option<String> {
        if self.0 {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        None
    }

    async fn refuse_end(&self, _: &StepEnd) -> Option<String> {
        if !self.0 {
            tokio::time::sleep(Duration::from_millis(30)).await;
        }
        None
    }
}

#[tokio::test]
async fn the_time_of_the_drivers_own_checks_is_counted() {
    let (_guard, _home) = crate::test_home();
    for after_a_reply in [true, false] {
        let client = ScriptedClient::new(vec![
            reply_events(vec![read_file_call("a")]),
            reply_events(vec![valid_review()]),
        ]);
        let (entry, spend, config) = (priced_entry(), SpendLedger::default(), config());
        let cost = cost(&entry, &spend, &config);
        let report = run_role_step(&client, &Slow(after_a_reply), &step(), &cost).await;
        assert!(
            report.used.check_secs >= 0.03,
            "{after_a_reply}: {:?}",
            report.used
        );
    }
}
