//! The live tool-choice eval (M52 05a): a fixed set of requests sent to the
//! configured model as the first turn of a fresh chat, recording which tool
//! the model reaches for first. On demand only — it bills, one model call
//! per try carrying the full system prompt:
//! `DAEMONEYE_PROMPT_EVAL=1 cargo test --test prompt_eval -- --ignored --nocapture`.
//! Plain `cargo test` runs only the pure parts below and reports the live
//! test ignored.
//!
//! Variables: `DAEMONEYE_PROMPT_EVAL_MODEL` (a `[models]` key, default
//! `default`), `DAEMONEYE_PROMPT_EVAL_TRIES` (default 3),
//! `DAEMONEYE_PROMPT_EVAL_LABEL` (the report's name under
//! `target/prompt-eval/`, default `run`) and `DAEMONEYE_PROMPT_EVAL_BASELINE`
//! (an earlier report to compare with).

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use daemoneye::ai::tools::TOOLS;
use daemoneye::ai::{AiEvent, CallKind, Message, ToolSelection, make_client};
use serde::{Deserialize, Serialize};

const CASES: &str = "tests/fixtures/prompt_eval/cases.toml";
const TRY_TIMEOUT: Duration = Duration::from_secs(120);

#[derive(Debug, Deserialize)]
struct CaseFile {
    #[serde(default)]
    planned: Vec<String>,
    #[serde(rename = "case")]
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    id: String,
    request: String,
    accept: Vec<String>,
    #[serde(default)]
    accept_groups: Vec<String>,
    /// Where the accepted call must send the work (M52 phase-11h):
    /// `daemon-host` (its `host` is a local spelling), `default` (no local
    /// `host`) or `sandbox` (it carries `sandbox`, or is `run_sandbox`).
    #[serde(default)]
    route: Option<String>,
}

/// The routes a case may name.
const ROUTES: [&str; 3] = ["daemon-host", "default", "sandbox"];

/// The first thing a try's events show: a tool call (with `load_tools`'s
/// groups), no call at all, or an error.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct FirstCall {
    /// The tool's wire name, `none` or `error`.
    name: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    error: Option<String>,
    /// The call's `host` argument, when it gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    /// The call's `sandbox` argument, when it gave one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sandbox: Option<String>,
}

impl FirstCall {
    fn named(name: &str) -> Self {
        FirstCall {
            name: name.to_string(),
            groups: Vec::new(),
            error: None,
            host: None,
            sandbox: None,
        }
    }

    fn error(message: &str) -> Self {
        FirstCall {
            error: Some(message.to_string()),
            ..FirstCall::named("error")
        }
    }

    fn label(&self) -> String {
        let mut label = if self.groups.is_empty() {
            self.name.clone()
        } else {
            format!("{}({})", self.name, self.groups.join(","))
        };
        if let Some(host) = &self.host {
            label.push_str(&format!("@{host}"));
        }
        if let Some(sandbox) = &self.sandbox {
            label.push_str(&format!("[{sandbox}]"));
        }
        label
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Try {
    first: FirstCall,
    pass: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct CaseResult {
    id: String,
    tries: Vec<Try>,
    passes: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Report {
    label: String,
    date: String,
    provider: String,
    model: String,
    #[serde(default)]
    role: String,
    system_prompt_bytes: usize,
    cases: Vec<CaseResult>,
    passes: usize,
    tries: usize,
}

fn load_cases(path: &Path) -> CaseFile {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    toml::from_str(&text).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
}

/// The first tool call among the events, or `none` when the turn ends
/// without one, or `error` when an error comes first.
fn first_call(events: impl IntoIterator<Item = AiEvent>) -> FirstCall {
    for event in events {
        match event {
            AiEvent::ToolCall { host, .. } => {
                return FirstCall {
                    host,
                    ..FirstCall::named("run_terminal_command")
                };
            }
            AiEvent::Tool(call) => {
                let mut first = FirstCall::named(call.wire_name());
                match &call.kind {
                    CallKind::LoadTools { groups } => first.groups = groups.clone(),
                    CallKind::OpenShell { host, sandbox, .. } => {
                        first.host = host.clone();
                        first.sandbox = sandbox.clone();
                    }
                    _ => {}
                }
                return first;
            }
            AiEvent::Error(message) => return FirstCall::error(&message),
            AiEvent::Done(_) => return FirstCall::named("none"),
            _ => {}
        }
    }
    FirstCall::named("none")
}

/// A try passes when its first call is an accepted tool, or `load_tools`
/// naming an accepted group, and it sends the work where the case's
/// `route` says (checked only once the tool passes).
fn passes(case: &Case, first: &FirstCall) -> bool {
    let tool = case.accept.contains(&first.name)
        || (first.name == "load_tools"
            && first.groups.iter().any(|g| case.accept_groups.contains(g)));
    tool && route_ok(case.route.as_deref(), first)
}

/// Whether `first` goes where `route` names: `daemon-host` needs a local
/// `host` spelling, `default` needs none, `sandbox` needs a `sandbox`
/// argument or `run_sandbox`. No route always passes; an unknown one never.
fn route_ok(route: Option<&str>, first: &FirstCall) -> bool {
    let local = first
        .host
        .as_deref()
        .is_some_and(daemoneye::host::HostId::is_local_spelling);
    match route {
        None => true,
        Some("daemon-host") => local,
        Some("default") => !local,
        Some("sandbox") => first.sandbox.is_some() || first.name == "run_sandbox",
        Some(_) => false,
    }
}

fn case_line(result: &CaseResult) -> String {
    let firsts: Vec<String> = result.tries.iter().map(|t| t.first.label()).collect();
    format!(
        "{:<16} {}/{}  {}",
        result.id,
        result.passes,
        result.tries.len(),
        firsts.join(" ")
    )
}

/// A pass rate as a whole percentage (0 for no tries).
fn percent(passes: usize, tries: usize) -> i64 {
    if tries == 0 {
        0
    } else {
        (passes as f64 * 100.0 / tries as f64).round() as i64
    }
}

/// Each case's score beside its baseline score, then the totals. Runs with
/// a different number of tries compare by pass rate, so a case is marked
/// changed only when its rate moved.
fn compare(baseline: &Report, report: &Report) -> Vec<String> {
    let before: BTreeMap<&str, &CaseResult> =
        baseline.cases.iter().map(|c| (c.id.as_str(), c)).collect();
    let mut lines = vec![format!(
        "comparison with {} ({})",
        baseline.label, baseline.date
    )];
    for case in &report.cases {
        let now = format!("{}/{}", case.passes, case.tries.len());
        let line = match before.get(case.id.as_str()) {
            Some(b) => {
                let moved = b.passes * case.tries.len() != case.passes * b.tries.len();
                let mark = if moved { "  changed" } else { "" };
                format!(
                    "{:<16} {}/{} -> {now}{mark}",
                    case.id,
                    b.passes,
                    b.tries.len()
                )
            }
            None => format!("{:<16} - -> {now}  new", case.id),
        };
        lines.push(line);
    }
    let (was, now) = (
        percent(baseline.passes, baseline.tries),
        percent(report.passes, report.tries),
    );
    lines.push(format!(
        "total {}/{} ({was}%) -> {}/{} ({now}%), {:+} points",
        baseline.passes,
        baseline.tries,
        report.passes,
        report.tries,
        now - was
    ));
    lines
}

/// One try: the first turn a fresh chat sends, through the same functions
/// the daemon's `assemble_ask_prompts` calls.
async fn one_try(
    client: &dyn daemoneye::ai::AiClient,
    config: &daemoneye::config::Config,
    system_prompt: &str,
    request: &str,
) -> FirstCall {
    let namespaces = ["global"];
    let ctx = daemoneye::daemon::prompt::PromptCtx {
        config,
        chat_width: None,
        safe_query: request,
        last_prompt_tokens: 0,
        history_count: 0,
        this_turn_count: 0,
        ghost_turn_limit: None,
        inject_snapshot: true,
        memory_namespaces: &namespaces,
        session_id: None,
        tool_policy: None,
        agent_name: None,
        mcp_servers: &[],
    };
    // A fresh chat holds no shells yet.
    let shells = daemoneye::shell::ShellRegistry::default();
    let user = daemoneye::daemon::prompt::build_first_turn_prompt_in(&ctx, &shells);
    let messages = vec![Message {
        role: "user".to_string(),
        content: user,
        tool_calls: None,
        tool_results: None,
        turn: None,
    }];
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let tools = ToolSelection {
        loaded: Vec::new(),
        dynamic: Vec::new(),
        only: None,
    };
    let call = client.chat(system_prompt, messages, tx, true, tools);
    let read = async {
        let mut events = Vec::new();
        while let Some(event) = rx.recv().await {
            let decisive = matches!(
                event,
                AiEvent::ToolCall { .. } | AiEvent::Tool(_) | AiEvent::Error(_) | AiEvent::Done(_)
            );
            events.push(event);
            if decisive {
                break;
            }
        }
        events
    };
    let run = async {
        let (result, events) = tokio::join!(call, read);
        match result {
            Err(e) if events.is_empty() => FirstCall::error(&e.to_string()),
            _ => first_call(events),
        }
    };
    tokio::time::timeout(TRY_TIMEOUT, run)
        .await
        .unwrap_or_else(|_| FirstCall::error("timed out after 120 s"))
}

fn report_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("target")
        .join("prompt-eval")
}

#[tokio::test]
#[ignore]
async fn prompt_eval_live() {
    if std::env::var("DAEMONEYE_PROMPT_EVAL").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_PROMPT_EVAL=1 to run the live prompt eval (it bills)");
        return;
    }
    let var =
        |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_string());
    let model_name = var("DAEMONEYE_PROMPT_EVAL_MODEL", "default");
    let tries: usize = var("DAEMONEYE_PROMPT_EVAL_TRIES", "3")
        .parse()
        .expect("DAEMONEYE_PROMPT_EVAL_TRIES is a number");
    let label = var("DAEMONEYE_PROMPT_EVAL_LABEL", "run");

    let config = daemoneye::config::Config::load().expect("the config loads");
    assert!(
        config.models.contains_key(&model_name),
        "no [models.{model_name}] in the config"
    );
    let entry = config.resolve_model(Some(&model_name));
    let client = make_client(
        entry.provider.name(),
        entry.resolve_api_key(),
        entry.model.clone(),
        entry.effective_base_url(),
        entry.effective_max_tokens(),
        entry.reasoning_effort,
    );
    let role = var("DAEMONEYE_PROMPT_EVAL_ROLE", &config.ai.role);
    let system_prompt = daemoneye::config::system_prompt(&role);
    let file = load_cases(&Path::new(env!("CARGO_MANIFEST_DIR")).join(CASES));

    let mut results = Vec::new();
    for case in &file.cases {
        let mut case_tries = Vec::new();
        for _ in 0..tries {
            let first = one_try(client.as_ref(), &config, &system_prompt, &case.request).await;
            let pass = passes(case, &first);
            case_tries.push(Try { first, pass });
        }
        let result = CaseResult {
            id: case.id.clone(),
            passes: case_tries.iter().filter(|t| t.pass).count(),
            tries: case_tries,
        };
        println!("{}", case_line(&result));
        results.push(result);
    }
    let report = Report {
        label: label.clone(),
        date: chrono::Local::now().to_rfc3339(),
        provider: entry.provider.name().to_string(),
        model: entry.model.clone(),
        role: role.clone(),
        system_prompt_bytes: system_prompt.len(),
        passes: results.iter().map(|c| c.passes).sum(),
        tries: results.iter().map(|c| c.tries.len()).sum(),
        cases: results,
    };
    println!(
        "total {}/{}  model {}/{}  role {}  system prompt {} bytes",
        report.passes,
        report.tries,
        report.provider,
        report.model,
        report.role,
        report.system_prompt_bytes
    );
    std::fs::create_dir_all(report_dir()).expect("report dir");
    let path = report_dir().join(format!("{label}.json"));
    std::fs::write(
        &path,
        serde_json::to_string_pretty(&report).expect("report json"),
    )
    .expect("write the report");
    println!("report: {}", path.display());
    if let Ok(baseline) = std::env::var("DAEMONEYE_PROMPT_EVAL_BASELINE") {
        let text = std::fs::read_to_string(&baseline).expect("read the baseline");
        let baseline: Report = serde_json::from_str(&text).expect("parse the baseline");
        for line in compare(&baseline, &report) {
            println!("{line}");
        }
    }
    let errors = report
        .cases
        .iter()
        .flat_map(|c| &c.tries)
        .filter(|t| t.first.name == "error")
        .count();
    assert!(
        errors < report.tries,
        "every try failed: the model could not be reached"
    );
}

#[test]
fn every_case_names_a_real_tool_or_group() {
    let file = load_cases(&Path::new(env!("CARGO_MANIFEST_DIR")).join(CASES));
    assert_eq!(file.cases.len(), 18, "eighteen cases");
    let ids: BTreeSet<&str> = file.cases.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids.len(), file.cases.len(), "case ids are unique");
    let tools: BTreeSet<&str> = TOOLS
        .iter()
        .map(|t| t.name)
        .chain(file.planned.iter().map(String::as_str))
        .collect();
    let groups: BTreeSet<&str> = TOOLS.iter().filter_map(|t| t.deferred_group).collect();
    for case in &file.cases {
        assert!(!case.accept.is_empty(), "{}: accepts no tool", case.id);
        assert!(!case.request.trim().is_empty(), "{}: no request", case.id);
        if let Some(route) = &case.route {
            assert!(
                ROUTES.contains(&route.as_str()),
                "{}: no route {route}",
                case.id
            );
        }
        for name in &case.accept {
            assert!(
                tools.contains(name.as_str()),
                "{}: {name} is no tool",
                case.id
            );
        }
        for group in &case.accept_groups {
            assert!(
                groups.contains(group.as_str()),
                "{}: {group} is no tool group",
                case.id
            );
        }
    }
}

fn load_tools(groups: &[&str]) -> AiEvent {
    AiEvent::Tool(daemoneye::ai::PendingCall {
        id: "c1".to_string(),
        thought_signature: None,
        kind: CallKind::LoadTools {
            groups: groups.iter().map(|g| g.to_string()).collect(),
        },
    })
}

fn run_command() -> AiEvent {
    AiEvent::ToolCall {
        id: "c2".to_string(),
        cmd: "df -h".to_string(),
        wait: None,
        interactive: false,
        thought_signature: None,
        shell: None,
        host: None,
        timeout_secs: None,
    }
}

#[test]
fn the_first_call_decides() {
    let token = || AiEvent::Token("Let me check.".to_string());
    let first = first_call(vec![token(), run_command(), load_tools(&["config"])]);
    assert_eq!(first.name, "run_terminal_command");
    let first = first_call(vec![token(), load_tools(&["config"]), run_command()]);
    assert_eq!(
        (first.name.as_str(), first.groups.clone()),
        ("load_tools", vec!["config".to_string()])
    );
    let first = first_call(vec![token(), AiEvent::Done(Default::default())]);
    assert_eq!(first.name, "none");
    assert_eq!(
        first_call(vec![token()]).name,
        "none",
        "a stream that just ends"
    );
    let first = first_call(vec![
        AiEvent::Error("connection refused".to_string()),
        run_command(),
    ]);
    assert_eq!(first.name, "error");
    assert_eq!(first.error.as_deref(), Some("connection refused"));
}

#[test]
fn load_tools_passes_only_for_an_accepted_group() {
    let file = load_cases(&Path::new(env!("CARGO_MANIFEST_DIR")).join(CASES));
    // The config tools are core (06a), so a config-set pass is the model
    // calling the tool, not loading the group first.
    let case = file
        .cases
        .iter()
        .find(|c| c.id == "config-set")
        .expect("config-set");
    let loads = |groups: &[&str]| first_call(vec![load_tools(groups)]);
    assert!(!passes(case, &loads(&["config"])));
    assert!(!passes(case, &loads(&["runs", "config"])));
    assert!(!passes(case, &loads(&["runs"])));
    assert!(!passes(case, &loads(&[])));
    assert!(!passes(case, &first_call(vec![run_command()])));
    assert!(passes(case, &FirstCall::named("set_config")));
    assert!(!passes(case, &FirstCall::named("none")));

    // A still-deferred group: loading it is a pass.
    let case = file
        .cases
        .iter()
        .find(|c| c.id == "skill-install")
        .expect("skill-install");
    assert!(passes(case, &loads(&["skills"])));
    assert!(passes(case, &loads(&["runs", "skills"])));
    assert!(!passes(case, &loads(&["runs"])));
}

#[test]
fn the_report_compares_with_a_baseline() {
    let result = |id: &str, passes: usize, tries: usize| CaseResult {
        id: id.to_string(),
        tries: (0..tries)
            .map(|i| Try {
                first: FirstCall::named("set_config"),
                pass: i < passes,
            })
            .collect(),
        passes,
    };
    let report = |label: &str, cases: Vec<CaseResult>| Report {
        label: label.to_string(),
        date: "2026-12-21".to_string(),
        provider: "openai".to_string(),
        model: "m".to_string(),
        role: "daemoneye".to_string(),
        system_prompt_bytes: 1,
        passes: cases.iter().map(|c| c.passes).sum(),
        tries: cases.iter().map(|c| c.tries.len()).sum(),
        cases,
    };
    let before = report(
        "baseline-2.23.0",
        vec![
            result("config-set", 0, 3),
            result("memory", 3, 3),
            result("ghost", 1, 3),
        ],
    );
    let after = report(
        "run",
        vec![
            result("config-set", 2, 3),
            result("memory", 3, 3),
            result("ghost", 1, 3),
            result("new-case", 1, 3),
        ],
    );
    let lines = compare(&before, &after);
    let line = |id: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(id))
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        line("config-set").contains("0/3 -> 2/3") && line("config-set").ends_with("changed"),
        "{lines:?}"
    );
    assert!(line("memory").ends_with("3/3 -> 3/3"), "{lines:?}");
    assert!(line("new-case").ends_with("new"), "{lines:?}");
    assert_eq!(
        lines.last().map(String::as_str),
        Some("total 4/9 (44%) -> 7/12 (58%), +14 points")
    );
    // A run with fewer tries compares by rate: 1/1 after 3/3 has not moved.
    let one_try = report(
        "run",
        vec![
            result("config-set", 0, 1),
            result("memory", 1, 1),
            result("ghost", 0, 1),
        ],
    );
    let lines = compare(&before, &one_try);
    let line = |id: &str| {
        lines
            .iter()
            .find(|l| l.starts_with(id))
            .cloned()
            .unwrap_or_default()
    };
    assert!(line("memory").ends_with("3/3 -> 1/1"), "{lines:?}");
    assert!(line("config-set").ends_with("0/3 -> 0/1"), "{lines:?}");
    assert!(
        line("ghost").ends_with("changed"),
        "1/3 -> 0/1 moved: {lines:?}"
    );
    assert_eq!(
        lines.last().map(String::as_str),
        Some("total 4/9 (44%) -> 1/3 (33%), -11 points")
    );
}

fn case_with(accept: &[&str], route: Option<&str>) -> Case {
    Case {
        id: "c".to_string(),
        request: "r".to_string(),
        accept: accept.iter().map(|a| a.to_string()).collect(),
        accept_groups: Vec::new(),
        route: route.map(str::to_string),
    }
}

#[test]
fn route_constraints_judge_the_first_call() {
    let run = |host: Option<&str>| FirstCall {
        host: host.map(str::to_string),
        ..FirstCall::named("run_terminal_command")
    };
    let daemon = case_with(&["run_terminal_command", "open_shell"], Some("daemon-host"));
    assert!(passes(&daemon, &run(Some("localhost"))));
    assert!(passes(&daemon, &run(Some("LOCAL"))));
    assert!(!passes(&daemon, &run(None)), "no host stays in the sandbox");
    assert!(
        !passes(&daemon, &run(Some("web01"))),
        "a remote host is not the daemon host"
    );

    let default = case_with(&["run_terminal_command"], Some("default"));
    assert!(passes(&default, &run(None)));
    assert!(
        !passes(&default, &run(Some("localhost"))),
        "a local host leaves the sandbox"
    );

    let sandbox = case_with(&["open_shell", "run_sandbox"], Some("sandbox"));
    let open = |sb: Option<&str>| FirstCall {
        sandbox: sb.map(str::to_string),
        ..FirstCall::named("open_shell")
    };
    assert!(passes(&sandbox, &open(Some("default"))));
    assert!(passes(&sandbox, &FirstCall::named("run_sandbox")));
    assert!(
        !passes(&sandbox, &open(None)),
        "a plain open_shell is not a sandbox"
    );

    let unrouted = case_with(&["run_terminal_command"], None);
    assert!(
        passes(&unrouted, &run(Some("localhost"))),
        "no route always passes"
    );
    let wrong_tool = case_with(&["open_shell"], Some("daemon-host"));
    assert!(
        !passes(&wrong_tool, &run(Some("localhost"))),
        "the tool must pass first"
    );
}
