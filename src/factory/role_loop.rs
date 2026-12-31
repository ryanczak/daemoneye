//! The role loop: one headless conversation for an architect or reviewer
//! step. It calls [`AiClient::chat`], runs the role's tool calls through
//! [`RoleTools`], and ends when the role submits its result through its
//! result tool or when something stops it — the turn budget, the run's cost
//! cap, the daily cap, or a provider failure. The loop only reports how the
//! step ended; the driver maps each end to a ledger outcome or a park.

use async_trait::async_trait;
use std::time::{Duration, Instant};
use tokio::sync::mpsc::{UnboundedReceiver, unbounded_channel};

use crate::ai::retry_class::{FailureKind, provider_failure};
use crate::ai::{
    AiClient, AiEvent, CallKind, Message, PendingCall, RESULT_TOOL_NAMES, ToolResult, ToolSelection,
};
use crate::config::{Config, ModelEntry};
use crate::cost::spend::{SpendLedger, SpendPath};
use crate::cost::{CostAttribution, CostCall, emit_cost};
use crate::factory::conversation::{Conversation, Counted, SoFar};
use crate::factory::escalation::{
    EscalationResult, TakeoverResult, parse_escalation_result, parse_takeover_result,
};
use crate::factory::execute::{WorkResult, parse_work_result};
use crate::factory::facts::{StallRule, Used};
use crate::factory::roles::{
    ArchitectResult, ReviewerResult, Task, parse_architect_result, parse_review_result,
    result_tools,
};
use crate::factory::scope::parse_milestone_result;
use crate::factory::stop::StopSignal;

#[cfg(test)]
#[path = "role_loop_tests.rs"]
mod tests;

/// The bytes of history the role loop keeps before eliding old tool output.
pub(crate) const ROLE_HISTORY_CAP: usize = 600_000;

/// The tool calls one step's role runs: the real runner arrives in 07d; the
/// loop itself runs no tool.
#[async_trait]
pub trait RoleTools: Send + Sync {
    /// Run one call and return the text the model sees as that call's result.
    async fn run(&self, call: &PendingCall) -> String;

    /// A call of a tool that the step does not have was answered with `said`.
    fn refused(&self, _call: &PendingCall, _said: &str) {}

    /// The end of a step that the tools see, once a reply's calls ran: they do
    /// not work any more, or the role goes round in a circle.
    fn over(&self) -> Option<StepEnd> {
        None
    }

    /// What there is to say once all calls of a reply ran, beside their
    /// results.
    async fn after_reply(&self) -> Option<String> {
        None
    }

    /// When the role last changed a file of the product, for the tools that
    /// know it. Unix seconds.
    fn changed_at(&self) -> Option<i64> {
        None
    }

    /// Why the step cannot end as `end` yet, which the role is told. It goes
    /// on then, for as long as it has turns.
    async fn refuse_end(&self, _end: &StepEnd) -> Option<String> {
        None
    }
}

/// One role step's fixed inputs.
pub struct RoleStep {
    pub task: Task,
    pub system_prompt: String,
    /// What the role's earlier steps said, which this one goes on from.
    pub session: Vec<Message>,
    /// The step's own first message: the brief the driver built.
    pub brief: String,
    /// The `TOOLS` names the step renders.
    pub tools: Vec<String>,
    pub max_turns: usize,
    /// What the run's cost cap leaves for this step.
    pub cost_left_usd: Option<f64>,
    /// The milestone directory, for `parse_architect_result`.
    pub milestone_dir: String,
    pub run: Run,
}

/// How a step runs that can take hours.
#[derive(Default)]
pub struct Run {
    /// What it had said when a restart of the daemon cut it off. The brief is
    /// in it. Without messages the step begins again, and only counts what it
    /// did before.
    pub so_far: Option<SoFar>,
    /// Where the conversation goes as it grows.
    pub log: Conversation,
    /// A person's stop.
    pub stop: StopSignal,
    /// How long to wait after each failure of the network in a row. The one
    /// after the last of them ends the step.
    pub waits: &'static [Duration],
}

/// The waits of a real step: 13 minutes in all.
pub const NETWORK_WAITS: &[Duration] = &[
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
    Duration::from_secs(120),
    Duration::from_secs(240),
    Duration::from_secs(300),
];

/// What the run's cap leaves for the step's cost accounting.
pub struct RoleCost<'a> {
    pub model_entry: &'a ModelEntry,
    pub spend: &'a SpendLedger,
    pub config: &'a Config,
    /// The factory run id the step's cost records carry.
    pub run_id: &'a str,
}

/// So many replies in a row that the token limit cut off end the step. Each is
/// told so.
const CUT_OFF_END: usize = 4;

/// How a step ended.
#[derive(Debug)]
pub enum StepEnd {
    Architect(ArchitectResult),
    Escalation(EscalationResult),
    Takeover(TakeoverResult),
    Work(WorkResult),
    Review(ReviewerResult),
    /// The result tool refused twice.
    InvalidResult(String),
    /// Two call-free replies in a row.
    NoResult,
    /// It goes round in a circle, though it was told so.
    Stuck(StallRule, String),
    /// A person stopped the run.
    Stopped,
    /// `max_turns` reached with no end.
    TurnBudget,
    /// The run's cost cap was reached.
    CostCap {
        spent_usd: f64,
    },
    /// The daily spend cap refused before the call.
    DailyCap(String),
    /// Quota or rate-limit: waiting cannot fix it within this step.
    Quota(String),
    /// Transport, circuit, or a stream that never finished.
    Infra(String),
    /// The request itself was wrong.
    Rejected(String),
}

/// What `run_role_step` returns.
pub struct StepReport {
    pub end: StepEnd,
    pub turns: usize,
    pub cost_usd: f64,
    pub used: Used,
    /// The step's own messages, from its brief on.
    pub messages: Vec<Message>,
}

impl StepReport {
    fn counted(&self, tools: &dyn RoleTools) -> Counted<'_> {
        Counted {
            turns: self.turns,
            cost_usd: self.cost_usd,
            used: &self.used,
            changed_at: tools.changed_at(),
        }
    }
}

/// Run one role step to its end.
pub async fn run_role_step(
    client: &dyn AiClient,
    tools: &dyn RoleTools,
    step: &RoleStep,
    cost: &RoleCost<'_>,
) -> StepReport {
    let mut history = step.session.clone();
    let mut report = StepReport {
        end: StepEnd::TurnBudget,
        turns: 0,
        cost_usd: 0.0,
        used: Used::default(),
        messages: Vec::new(),
    };
    if let Some(so_far) = &step.run.so_far {
        history.extend_from_slice(&so_far.messages);
        (report.turns, report.cost_usd) = (so_far.turns, so_far.cost_usd);
        report.used = so_far.used.clone();
    }
    // The turns of a step that begins again are its own.
    let mut max_turns = step.max_turns;
    if history.len() == step.session.len() {
        max_turns += report.turns;
        history.push(Message {
            role: "user".to_string(),
            content: step.brief.clone(),
            tool_calls: None,
            tool_results: None,
            turn: Some(1),
        });
        let brief = &history[step.session.len()..];
        step.run.log.keep(brief, &report.counted(tools));
    }
    report.end = converse(
        client,
        tools,
        step,
        max_turns,
        cost,
        &mut history,
        &mut report,
    )
    .await;
    report.messages = history.split_off(step.session.len());
    report
}

/// The turns of a step, counted in `report`, until something ends it.
async fn converse(
    client: &dyn AiClient,
    tools: &dyn RoleTools,
    step: &RoleStep,
    max_turns: usize,
    cost: &RoleCost<'_>,
    history: &mut Vec<Message>,
    report: &mut StepReport,
) -> StepEnd {
    let result_tool = step.task.result_tool();
    let mut call_free = 0usize;
    let mut cut_off = 0usize;
    let mut result_errors = 0usize;

    while report.turns < max_turns {
        if let Err(m) = cost.spend.cost_gate(cost.config, SpendPath::Factory) {
            return StepEnd::DailyCap(m);
        }
        compact_history(history, ROLE_HISTORY_CAP);
        report.turns += 1;

        let reply = match next_reply(client, step, cost, history, report).await {
            Ok(reply) => reply,
            Err(end) => return end,
        };
        let keep = |said: &Message, report: &StepReport| {
            let said = std::slice::from_ref(said);
            let log = &step.run.log;
            log.keep(said, &report.counted(tools));
        };
        if !reply.calls.is_empty() || !reply.content.trim().is_empty() {
            keep(&assistant_message(&reply, reply.calls.len()), report);
        }

        let mut results =
            match run_calls(tools, step, &reply, &mut result_errors, &mut report.used).await {
                CallsOutcome::Ended(end) => return end,
                CallsOutcome::Submitted {
                    end,
                    calls,
                    results,
                } => {
                    history.push(assistant_message(&reply, calls));
                    if !results.is_empty() {
                        history.push(results_message(&results));
                    }
                    // What a call before it did can be missing.
                    return tools.over().unwrap_or(end);
                }
                CallsOutcome::Ran(results) => results,
            };
        let max_tokens = cost.model_entry.effective_max_tokens();
        if results.is_empty() {
            call_free += 1;
            if call_free >= 2 {
                return StepEnd::NoResult;
            }
            let reminder = if reply.truncated {
                format!(
                    "{}\n\n{}",
                    truncation_reminder(max_tokens, false),
                    call_free_reminder(result_tool)
                )
            } else {
                call_free_reminder(result_tool)
            };
            let reminder = Message {
                role: "user".to_string(),
                content: reminder,
                tool_calls: None,
                tool_results: None,
                turn: None,
            };
            if !reply.content.trim().is_empty() {
                history.push(assistant_message(&reply, 0));
            }
            keep(&reminder, report);
            history.push(reminder);
        } else {
            call_free = 0;
            // The backends send no `content` beside `tool_results`.
            let began = Instant::now();
            let more = tools.after_reply().await;
            report.used.check_secs += began.elapsed().as_secs_f64();
            if let Some(more) = more
                && let Some(last) = results.last_mut()
            {
                last.content.push_str(&format!("\n\n{more}"));
            }
            if reply.truncated
                && let Some(last) = results.last_mut()
            {
                last.content
                    .push_str(&truncation_reminder(max_tokens, true));
            }
            history.push(assistant_message(&reply, reply.calls.len()));
            let told = results_message(&results);
            keep(&told, report);
            history.push(told);
            if let Some(end) = tools.over() {
                return end;
            }
            cut_off = if reply.truncated { cut_off + 1 } else { 0 };
            if cut_off == CUT_OFF_END {
                let why = format!(
                    "{cut_off} replies in a row were cut off at the limit of {max_tokens} tokens"
                );
                return StepEnd::Stuck(StallRule::CutOff, why);
            }
        }

        if let Some(left) = step.cost_left_usd
            && report.cost_usd >= left
        {
            return StepEnd::CostCap {
                spent_usd: report.cost_usd,
            };
        }
    }
    StepEnd::TurnBudget
}

/// The model's next reply. A failure of the network is waited out, for as long
/// as the step's waits last.
async fn next_reply(
    client: &dyn AiClient,
    step: &RoleStep,
    cost: &RoleCost<'_>,
    history: &[Message],
    report: &mut StepReport,
) -> Result<Reply, StepEnd> {
    let stop = &step.run.stop;
    let mut waits = step.run.waits.iter();
    loop {
        if stop.is_set() {
            return Err(StepEnd::Stopped);
        }
        let began = Instant::now();
        let asked = tokio::select! {
            events = call_model(client, step, history) => events,
            () = stop.wait() => return Err(StepEnd::Stopped),
        };
        report.used.model_secs += began.elapsed().as_secs_f64();
        let why = match asked.and_then(|events| finish_turn(cost, step, events, report)) {
            Err(StepEnd::Infra(why)) => why,
            done => return done,
        };
        let Some(wait) = waits.next() else {
            return Err(StepEnd::Infra(why));
        };
        log::warn!(
            "run {}: the model did not answer, tried again in {} s: {why}",
            cost.run_id,
            wait.as_secs()
        );
        tokio::select! {
            () = tokio::time::sleep(*wait) => {}
            () = stop.wait() => return Err(StepEnd::Stopped),
        }
    }
}

/// One model call, drained. The events are buffered: nothing streams to a
/// person.
async fn call_model(
    client: &dyn AiClient,
    step: &RoleStep,
    history: &[Message],
) -> Result<Vec<AiEvent>, StepEnd> {
    let (tx, mut rx) = unbounded_channel();
    let selection = ToolSelection {
        loaded: vec![],
        dynamic: result_tools(step.task),
        only: Some(step.tools.clone()),
    };
    if let Err(e) = client
        .chat(&step.system_prompt, history.to_vec(), tx, true, selection)
        .await
    {
        return Err(match provider_failure(&e).map(|f| f.kind) {
            Some(FailureKind::Quota | FailureKind::RateLimited) => StepEnd::Quota(e.to_string()),
            Some(FailureKind::Rejected) => StepEnd::Rejected(e.to_string()),
            _ => StepEnd::Infra(e.to_string()),
        });
    }
    Ok(drain(&mut rx))
}

fn drain(rx: &mut UnboundedReceiver<AiEvent>) -> Vec<AiEvent> {
    let mut events = Vec::new();
    while let Ok(ev) = rx.try_recv() {
        events.push(ev);
    }
    events
}

/// A reply's text and calls, before the calls are run.
struct Reply {
    content: String,
    calls: Vec<PendingCall>,
    /// The reply was cut off at the entry's token limit.
    truncated: bool,
}

/// The reminder a cut-off reply adds. With N the entry's
/// `effective_max_tokens()`: a reply with no call gets its own user message,
/// one with calls gets the sentence appended to the last tool result's
/// content — the backends do not send a message's `content` beside
/// `tool_results`.
pub(crate) fn truncation_reminder(max_tokens: u32, with_calls: bool) -> String {
    if with_calls {
        format!(
            "\n\nYour reply was cut off at the limit of {max_tokens} tokens; \
             a call after this one did not arrive."
        )
    } else {
        format!(
            "Your reply was cut off at the limit of {max_tokens} tokens. \
             Write less before the next call."
        )
    }
}

/// Turn the buffered events into the reply, emitting the turn's cost record
/// and failing the step on a stream error or a stream that never finished.
fn finish_turn(
    cost: &RoleCost<'_>,
    step: &RoleStep,
    events: Vec<AiEvent>,
    report: &mut StepReport,
) -> Result<Reply, StepEnd> {
    let mut content = String::new();
    let mut calls = Vec::new();
    let mut truncated = false;
    let mut done = false;
    for ev in events {
        match ev {
            AiEvent::Token(t) => content.push_str(&t),
            AiEvent::Done(usage) => {
                done = true;
                let record = emit_cost(CostCall {
                    model_entry: cost.model_entry,
                    usage: &usage,
                    attribution: &CostAttribution {
                        agent_name: step.task.agent_name().to_string(),
                        is_ghost: false,
                        parent_job_id: None,
                    },
                    session_id: "-",
                    run_id: cost.run_id,
                    now: chrono::Utc::now(),
                    spend: cost.spend,
                });
                report.cost_usd += record.cost.total_cost_usd;
                report.used.add_tokens(&usage);
            }
            AiEvent::Error(m) => return Err(StepEnd::Infra(m)),
            AiEvent::ToolCall {
                id,
                cmd,
                interactive,
                thought_signature,
                shell,
                host,
                timeout_secs,
                ..
            } => calls.push(foreground_call(
                id,
                cmd,
                interactive,
                thought_signature,
                shell,
                host,
                timeout_secs,
            )),
            AiEvent::Tool(call) => calls.push(call),
            AiEvent::Truncated => {
                truncated = true;
                log::info!("factory role step: the reply was cut off");
            }
            AiEvent::Notice(m) => log::info!("factory role step notice: {m}"),
        }
    }
    if !done {
        return Err(StepEnd::Infra(
            "the model stream ended without finishing (no Done event)".into(),
        ));
    }
    Ok(Reply {
        content,
        calls,
        truncated,
    })
}

/// `run_terminal_command` collected from an `AiEvent::ToolCall`: a foreground
/// call carrying the command's `shell`, `host` and `timeout_secs` as given
/// (`wait: false` still runs as a waited command here); the interactive
/// launch path is refused — a factory step cannot launch a program that does
/// not exit.
fn foreground_call(
    id: String,
    cmd: String,
    interactive: bool,
    thought_signature: Option<String>,
    shell: Option<String>,
    host: Option<String>,
    timeout_secs: Option<u64>,
) -> PendingCall {
    if interactive {
        PendingCall {
            id,
            thought_signature,
            kind: CallKind::InvalidArgs {
                name: "run_terminal_command",
                arguments: serde_json::json!({
                    "command": cmd,
                    "background": false,
                    "interactive": true,
                })
                .to_string(),
                error: "a factory step cannot launch a program that does not exit: \
                    run a command that exits."
                    .to_string(),
            },
        }
    } else {
        PendingCall {
            id,
            thought_signature,
            kind: CallKind::Foreground {
                cmd,
                shell,
                host,
                timeout_secs,
                interactive: false,
            },
        }
    }
}

/// What running a reply's calls produced: the step's end, or one tool result
/// per call, in call order.
enum CallsOutcome {
    Ended(StepEnd),
    /// A valid result: the last of the reply's first `calls` calls, with the
    /// results of those before it.
    Submitted {
        end: StepEnd,
        calls: usize,
        results: Vec<ToolResult>,
    },
    Ran(Vec<ToolResult>),
}

/// Run the reply's calls in order through the dispatch rules. A valid result
/// tool call ends the step; calls after it in the same reply are not run.
async fn run_calls(
    tools: &dyn RoleTools,
    step: &RoleStep,
    reply: &Reply,
    result_errors: &mut usize,
    used: &mut Used,
) -> CallsOutcome {
    let result_tool = step.task.result_tool();
    let step_tools = result_tools(step.task);
    let mut results = Vec::new();
    for (i, call) in reply.calls.iter().enumerate() {
        let name = call.wire_name().to_string();
        if name == result_tool {
            let arguments = match &call.kind {
                CallKind::Mcp { arguments, .. } => arguments.clone(),
                _ => serde_json::Value::Null,
            };
            let parsed = match step.task {
                Task::Scope => parse_milestone_result(&arguments).map(StepEnd::Architect),
                Task::Draft => {
                    parse_architect_result(&arguments, &step.milestone_dir).map(StepEnd::Architect)
                }
                Task::Escalate => parse_escalation_result(&arguments).map(StepEnd::Escalation),
                Task::Takeover => parse_takeover_result(&arguments).map(StepEnd::Takeover),
                Task::Execute => parse_work_result(&arguments).map(StepEnd::Work),
                Task::Review => parse_review_result(&arguments).map(StepEnd::Review),
            };
            match parsed {
                Ok(end) => {
                    // The result has its form, so this is not counted as a
                    // refusal of it.
                    let began = Instant::now();
                    let refused = tools.refuse_end(&end).await;
                    used.check_secs += began.elapsed().as_secs_f64();
                    if let Some(why) = refused {
                        results.push(tool_result(call, format!("{REFUSED}{}", why.trim_end())));
                        continue;
                    }
                    return CallsOutcome::Submitted {
                        end,
                        calls: i + 1,
                        results,
                    };
                }
                Err(e) => {
                    let counted = !reply.truncated;
                    match refuse_result(call, e, &mut results, result_errors, counted) {
                        Some(end) => return CallsOutcome::Ended(end),
                        None => continue,
                    }
                }
            }
        }
        let of_the_step = step_tools.iter().any(|tool| tool.name == name);
        if !of_the_step && !step.tools.contains(&name) {
            let said = format!("{name} is not available in this step");
            tools.refused(call, &said);
            results.push(tool_result(call, said));
            continue;
        }
        let began = Instant::now();
        let output = tools.run(call).await;
        used.add_call(&name, began.elapsed());
        results.push(tool_result(call, output));
    }
    CallsOutcome::Ran(results)
}

/// The first refused result becomes that call's `Error:` result and the loop
/// goes on; a second one ends the step `InvalidResult`. A refusal in a
/// cut-off reply gets its error but is never counted — the reply was not the
/// model's whole word, so it must not end the step.
fn refuse_result(
    call: &PendingCall,
    e: String,
    results: &mut Vec<ToolResult>,
    result_errors: &mut usize,
    counted: bool,
) -> Option<StepEnd> {
    if counted {
        *result_errors += 1;
        if *result_errors >= 2 {
            return Some(StepEnd::InvalidResult(e));
        }
    }
    results.push(tool_result(call, format!("{REFUSED}{e}")));
    None
}

fn tool_result(call: &PendingCall, content: String) -> ToolResult {
    ToolResult {
        tool_call_id: call.id().to_string(),
        tool_name: call.wire_name().to_string(),
        content,
    }
}

/// The reply with its first `calls` calls.
/// The reply with the first `calls` of its calls. The providers take no empty
/// list of them.
fn assistant_message(reply: &Reply, calls: usize) -> Message {
    let calls: Vec<_> = reply.calls.iter().take(calls).collect();
    Message {
        role: "assistant".to_string(),
        content: reply.content.clone(),
        tool_calls: (!calls.is_empty()).then(|| calls.iter().map(|c| c.to_tool_call()).collect()),
        tool_results: None,
        turn: None,
    }
}

fn results_message(results: &[ToolResult]) -> Message {
    Message {
        role: "user".to_string(),
        content: String::new(),
        tool_calls: None,
        tool_results: Some(results.to_vec()),
        turn: None,
    }
}

fn call_free_reminder(result_tool: &str) -> String {
    format!("Call the `{result_tool}` tool with your result to end this step.")
}

/// Measure a message's contribution to the history's byte total: the content,
/// each tool call's arguments and each tool result's content.
pub(crate) fn message_bytes(m: &Message) -> usize {
    let mut n = m.content.len();
    for c in m.tool_calls.iter().flatten() {
        n += c.arguments.len();
    }
    for r in m.tool_results.iter().flatten() {
        n += r.content.len();
    }
    n
}

fn history_bytes(history: &[Message]) -> usize {
    history.iter().map(message_bytes).sum()
}

/// What the answer to a refused result begins with.
const REFUSED: &str = "Error: ";

/// Whether `r` answers a role's result tool, and was not a refusal. It says what became of a step's
/// work, so it is never cut.
pub(crate) fn is_outcome(r: &ToolResult) -> bool {
    RESULT_TOOL_NAMES.contains(&r.tool_name.as_str()) && !r.content.starts_with(REFUSED)
}

/// What stands in for a tool result of `bytes` bytes that was cut.
pub(crate) fn elided_text(bytes: usize) -> String {
    format!("[elided: {bytes} bytes of earlier output; run the call again if you need it]")
}

/// Elide the oldest tool result while the history is over `cap`. The brief
/// (message 0), the last two messages and what became of an earlier step are
/// never touched, and an elided result is not elided again. When nothing more can be elided, the history
/// is left as it is.
pub(crate) fn compact_history(history: &mut [Message], cap: usize) {
    while history_bytes(history) > cap {
        let last = history.len().saturating_sub(2);
        let Some(window) = history.get_mut(1..last) else {
            break;
        };
        let mut elided = false;
        for m in window.iter_mut() {
            let Some(results) = &mut m.tool_results else {
                continue;
            };
            let Some(r) = results
                .iter_mut()
                .find(|r| !r.content.starts_with("[elided:") && !is_outcome(r))
            else {
                continue;
            };
            r.content = elided_text(r.content.len());
            elided = true;
            break;
        }
        if !elided {
            break;
        }
    }
}
