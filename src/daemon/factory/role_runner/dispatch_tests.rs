//! The dispatch step, with a scripted executor in place of rexyMCP, and one
//! live check of the installed one against a scripted model.

use std::os::unix::fs::PermissionsExt;
use std::sync::atomic::{AtomicUsize, Ordering};

use futures_util::future::BoxFuture;
use serde_json::{Map, Value};

use super::*;
use crate::config::{McpServerEntry, McpServerTransport, StdioServer};
use crate::daemon::factory::sandbox_fake::FakeSbx;
use crate::factory::driver::{DriveControl, DriveEnd, drive};
use crate::factory::ledger::{DispatchStatus, LedgerRecord, append};

const STEP: &str = "p01-dispatch-1";
const LOG: &str = ".rexymcp/sessions/session-1.jsonl";

type Answers = dyn Fn(&str, &Value) -> Result<Value, LinkError> + Send + Sync;

/// What stands in for a rexyMCP server.
#[derive(Default)]
pub(super) struct FakeExecutor {
    /// How it answers a call. Without one it does not start.
    answers: Mutex<Option<Arc<Answers>>>,
    calls: Mutex<Vec<(String, Value)>>,
    server: Mutex<Option<McpServerEntry>>,
    closed: AtomicUsize,
}

struct FakeLink(Arc<FakeExecutor>);

impl FakeExecutor {
    pub(super) fn connect(
        self: &Arc<Self>,
        entry: McpServerEntry,
    ) -> BoxFuture<'static, Result<Arc<dyn ExecutorLink>, String>> {
        *self.server.lock().expect("server") = Some(entry);
        let starts = self.answers.lock().expect("answers").is_some();
        let link: Arc<dyn ExecutorLink> = Arc::new(FakeLink(Arc::clone(self)));
        Box::pin(async move { starts.then_some(link).ok_or_else(|| "it is broken".into()) })
    }

    pub(super) fn called(&self, tool: &str) -> Vec<Value> {
        let calls = self.calls.lock().expect("calls");
        let of_it = calls.iter().filter(|(name, _)| name == tool);
        of_it.map(|(_, arguments)| arguments.clone()).collect()
    }

    fn process(&self) -> StdioServer {
        match self
            .server
            .lock()
            .expect("server")
            .clone()
            .map(|s| s.transport)
        {
            Some(McpServerTransport::Stdio(stdio)) => stdio,
            other => panic!("no process: {other:?}"),
        }
    }
}

#[async_trait]
impl ExecutorLink for FakeLink {
    async fn call(&self, tool: &str, arguments: Map<String, Value>) -> Result<Value, LinkError> {
        let arguments = Value::Object(arguments);
        let mut calls = self.0.calls.lock().expect("calls");
        calls.push((tool.to_string(), arguments.clone()));
        drop(calls);
        let answers = self.0.answers.lock().expect("answers").clone();
        answers.expect("connected")(tool, &arguments)
    }

    async fn close(&self) {
        self.0.closed.fetch_add(1, Ordering::SeqCst);
    }
}

/// A directory with a program `rexymcp` in it, which nothing starts.
pub(super) fn a_program(dir: &Path) -> PathBuf {
    let bin = dir.join("bin");
    put(&bin, "rexymcp", "#!/bin/sh\nexit 1\n");
    let mode = std::fs::Permissions::from_mode(0o755);
    std::fs::set_permissions(bin.join("rexymcp"), mode).expect("chmod");
    bin
}

/// A session log that has used `input` tokens, of which a million cost one
/// dollar.
fn a_log(input: u32) -> String {
    let event = json!({"event_type": "metrics", "input_tokens": input, "output_tokens": 0,
        "cache_read_tokens": 0, "cache_write_tokens": 0});
    format!("{}\n", json!({"ts": 1, "turn": 1, "event": event}))
}

/// A run whose first phase is drafted.
pub(super) fn drafted_fixture() -> Fixture {
    let mut fx = fixture(vec![]);
    fx.commit(DOC, "# Phase 1\nThe plan.\n");
    fx.state.outcomes.insert("p01-draft-1".into(), the_draft());
    fx
}

impl Fixture {
    /// The executor does `work` in the worktree when it is started, and then
    /// says that the run ended with `result`.
    pub(super) fn executes(&self, result: Value, work: impl Fn(&Path) + Send + Sync + 'static) {
        let worktree = self.worktree.clone();
        self.answers(move |tool, _| match tool {
            "execute_phase" | "continue_phase" => {
                work(&worktree);
                put(&worktree, LOG, &a_log(500_000));
                Ok(json!({"run_id": "r-1"}))
            }
            _ => Ok(json!({"run_id": "r-1", "state": "done", "result": result})),
        });
    }

    pub(super) fn answers(
        &self,
        answers: impl Fn(&str, &Value) -> Result<Value, LinkError> + Send + Sync + 'static,
    ) {
        *self.executor.answers.lock().expect("answers") = Some(Arc::new(answers));
    }

    pub(super) async fn dispatch(&self, step: &str) -> StepReport {
        self.runner
            .run(&self.state, &a_step(step, StepKind::Dispatch), None)
            .await
    }

    pub(super) fn subject(&self) -> String {
        git(&self.repo, &["log", "-1", "--format=%s %an", BRANCH])
    }

    /// The worktree is clean, and nothing the step made for itself is left.
    fn assert_tidy(&self, step: &str) {
        assert_eq!(git(&self.worktree, &["status", "--porcelain"]), "");
        let dir = self.step_dir(step);
        for name in ["rexymcp.toml", "home-1"] {
            assert!(!dir.join(name).exists(), "{name} is left");
        }
        assert_eq!(self.executor.closed.load(Ordering::SeqCst), 1, "closed");
    }
}

fn dispatched(status: DispatchStatus) -> OutcomeResult {
    OutcomeResult::Dispatched { status }
}

#[tokio::test]
async fn an_executors_work_is_one_commit() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let start = fx.head();
    fx.executes(json!({"status": "complete", "files_changed": []}), |tree| {
        // It commits by itself, its own log too, and leaves some unfinished.
        put(tree, "src/one.rs", "fn one() {}\n");
        put(tree, LOG, "early\n");
        git(tree, &["add", "-A"]);
        let who = ["-c", "user.name=x", "-c", "user.email=x@example.invalid"];
        git(tree, &[&who[..], &["commit", "-q", "-m", "mine"]].concat());
        put(tree, "src/two.rs", "fn two() {}\n");
    });
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert!((report.cost_usd - 0.5).abs() < 1e-9, "{}", report.cost_usd);
    let (files, parent) = fx.last_commit();
    assert_eq!(files, ["src/one.rs", "src/two.rs"]);
    assert_eq!(parent, start);
    assert_eq!(fx.subject(), "feat: phase 01 t");
    fx.assert_tidy(STEP);
    let dir = fx.step_dir(STEP);
    assert!(dir.join("rexymcp-1/sessions/session-1.jsonl").is_file());
    let kept = std::fs::read_to_string(dir.join("executor.json")).expect("the result");
    assert!(kept.contains("files_changed"), "{kept}");

    let started = fx.executor.called("execute_phase");
    assert_eq!(started.len(), 1);
    let doc = fx.worktree.join(DOC).to_string_lossy().into_owned();
    assert_eq!(started[0]["phase_doc_path"], json!(doc));
    assert_eq!(started[0]["repo_path"], json!(fx.worktree));
    assert!(fx.executor.called("continue_phase").is_empty());

    let step = a_step(STEP, StepKind::Dispatch);
    let again = fx.runner.reconcile(&fx.state, &step).await;
    assert_eq!(again.map(|r| r.result), Some(report.result));
}

#[tokio::test]
async fn an_executor_that_fails_leaves_its_work() {
    let (_guard, _home) = crate::test_home();
    for (word, status) in [
        ("hard_fail", DispatchStatus::HardFail),
        ("budget_exceeded", DispatchStatus::BudgetExceeded),
        ("cancelled", DispatchStatus::Cancelled),
    ] {
        let fx = drafted_fixture();
        fx.executes(json!({"status": word}), |tree| put(tree, "half.rs", "fn\n"));
        let report = fx.dispatch(STEP).await;
        assert_eq!(report.result, dispatched(status));
        assert_eq!(fx.last_commit().0, ["half.rs"]);
        assert_eq!(fx.subject(), "wip: phase 01 t");
        fx.assert_tidy(STEP);
    }
}

fn infra_of(report: &StepReport) -> &str {
    match &report.result {
        OutcomeResult::Park {
            gate: ParkGate::Infra,
            detail,
        } => detail,
        other => panic!("expected an infra park, got {other:?}"),
    }
}

#[tokio::test]
async fn a_dead_endpoint_is_an_infra_park() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let blocker = json!({"HardFail": {"BackendError": {"message": "connection refused"}}});
    let result = json!({"status": "hard_fail", "briefing": {"current_blocker": blocker}});
    fx.executes(result, |tree| put(tree, "half.rs", "fn\n"));
    let report = fx.dispatch(STEP).await;
    assert!(
        infra_of(&report).contains("connection refused"),
        "{report:?}"
    );
    assert_eq!(fx.last_commit().0, ["half.rs"], "the work is kept");
}

#[tokio::test(start_paused = true)]
async fn a_lost_connection_is_an_infra_park() {
    let (_guard, _home) = crate::test_home();
    let failure = |lost| LinkError {
        message: "the pipe broke".into(),
        lost,
    };
    for (lost, polls) in [(true, 1), (false, 5)] {
        let fx = drafted_fixture();
        let worktree = fx.worktree.clone();
        fx.answers(move |tool, _| {
            if tool != "execute_phase" {
                return Err(failure(lost));
            }
            put(&worktree, "half.rs", "fn\n");
            Ok(json!({"run_id": "r-1"}))
        });
        let report = fx.dispatch(STEP).await;
        assert!(infra_of(&report).contains("the pipe broke"), "{report:?}");
        assert_eq!(fx.executor.called("get_run_status").len(), polls);
        assert_eq!(fx.last_commit().0, ["half.rs"]);
        fx.assert_tidy(STEP);
    }

    let fx = drafted_fixture();
    let start = fx.head();
    let report = fx.dispatch(STEP).await;
    assert!(infra_of(&report).contains("it is broken"), "{report:?}");
    assert_eq!(fx.head(), start);
}

#[tokio::test]
async fn a_second_dispatch_is_told_why() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_fixture();
    fx.executes(json!({"status": "complete"}), |tree| {
        put(tree, "one.rs", "fn one() {}\n")
    });
    fx.dispatch(STEP).await;
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    for (n, passed, says) in [(2, false, "> test: failed"), (3, true, "Update Log")] {
        let gates = OutcomeResult::Gates {
            passed,
            summary: "test: failed(1)".into(),
        };
        fx.state.outcomes.insert(format!("p01-gates-{n}"), gates);
        fx.state.finished_steps.push(format!("p01-gates-{n}"));
        let report = fx.dispatch(&format!("p01-dispatch-{n}")).await;
        assert_eq!(report.result, dispatched(DispatchStatus::Complete));
        let told = fx.executor.called("continue_phase").pop().expect("a call");
        let guidance = told["guidance"].as_str().expect("guidance");
        assert!(guidance.contains(says), "{guidance}");
    }
    assert_eq!(fx.executor.called("execute_phase").len(), 1);

    // One that left nothing is started afresh.
    let mut fx = drafted_fixture();
    fx.executes(json!({"status": "cancelled"}), |_| {});
    fx.dispatch(STEP).await;
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    fx.dispatch("p01-dispatch-2").await;
    assert_eq!(fx.executor.called("execute_phase").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn an_executor_past_the_cost_cap_is_stopped() {
    let (_guard, _home) = crate::test_home();
    for (cap, status, cost) in [
        (Some(3.0), DispatchStatus::BudgetExceeded, 2.0),
        (None, DispatchStatus::Complete, 4.0),
    ] {
        let mut fx = drafted_fixture();
        let mut config = (*fx.runner.config.current()).clone();
        config.factory.cost_cap_usd = cap.unwrap_or(0.0);
        fx.runner.config = Arc::new(ConfigHandle::new(config));
        // One and a half are left, or no cap at all.
        fx.state.total_cost = 1.5;
        let (worktree, polls) = (fx.worktree.clone(), AtomicUsize::new(0));
        let stopped = std::sync::atomic::AtomicBool::new(false);
        fx.answers(move |tool, arguments| {
            if tool.ends_with("_phase") && tool != "execute_phase" {
                assert_eq!(arguments["run_id"], "r-1");
                stopped.store(true, Ordering::SeqCst);
                return Ok(json!({"stopped": true}));
            }
            if tool == "execute_phase" {
                return Ok(json!({"run_id": "r-1"}));
            }
            let n = polls.fetch_add(1, Ordering::SeqCst) as u32 + 1;
            let ended = if stopped.load(Ordering::SeqCst) {
                "cancelled"
            } else if n == 4 {
                "complete"
            } else {
                put(&worktree, LOG, &a_log(n * 1_000_000));
                return Ok(json!({"state": "running"}));
            };
            if n == 4 {
                put(&worktree, LOG, &a_log(4_000_000));
            }
            Ok(json!({"state": "done", "result": {"status": ended}}))
        });
        let report = fx.dispatch(STEP).await;
        assert_eq!(report.result, dispatched(status), "{cap:?}");
        assert!((report.cost_usd - cost).abs() < 1e-9, "{}", report.cost_usd);
        let stops = fx.executor.called("stop_phase").len();
        assert_eq!(stops, usize::from(cap.is_some()));
    }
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

/// A commit the executor makes by itself.
pub(super) fn commit_in(tree: &Path, name: &str, text: &str) {
    put(tree, name, text);
    git(tree, &["add", name]);
    let who = ["-c", "user.name=x", "-c", "user.email=x@example.invalid"];
    git(tree, &[&who[..], &["commit", "-q", "-m", "mine"]].concat());
}

#[tokio::test]
async fn an_executor_that_changes_a_manifest_waits_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let blocker = json!({"HardFail": {"BackendError": {"message": "connection refused"}}});
    let ends = [
        Some(json!({"status": "complete"})),
        Some(json!({"status": "hard_fail"})),
        Some(json!({"status": "hard_fail", "briefing": {"current_blocker": blocker}})),
        // The connection is lost.
        None,
    ];
    for (n, end) in ends.into_iter().enumerate() {
        let fx = drafted_fixture();
        watch_manifest(&fx);
        let start = fx.head();
        let worktree = fx.worktree.clone();
        fx.answers(move |tool, _| {
            if tool == "execute_phase" {
                put(&worktree, "Cargo.toml", "[dependencies]\nserde = \"1\"\n");
                return Ok(json!({"run_id": "r-1"}));
            }
            let lost = LinkError {
                message: "the pipe broke".into(),
                lost: true,
            };
            let result = end.clone().ok_or(lost)?;
            Ok(json!({"state": "done", "result": result}))
        });
        let report = fx.dispatch(STEP).await;
        let OutcomeResult::Proposed {
            gate: ParkGate::Dependency,
            start: from,
            outcome,
            ..
        } = &report.result
        else {
            panic!("expected a proposal, got {report:?}");
        };
        assert_eq!(from, &start);
        let infra = matches!(
            **outcome,
            OutcomeResult::Park {
                gate: ParkGate::Infra,
                ..
            }
        );
        assert_eq!(infra, n >= 2, "{outcome:?}");
    }
}

#[tokio::test]
async fn a_dispatch_whose_work_cannot_be_kept_is_undone() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let start = fx.head();
    fx.executes(json!({"status": "complete"}), |tree| {
        put(tree, "one.rs", "fn one() {}\n");
        git(tree, &["checkout", "-q", "-b", "elsewhere"]);
    });
    let report = fx.dispatch(STEP).await;
    assert!(blocker_of(&report).contains("cannot be kept"), "{report:?}");
    assert_eq!(fx.head(), start);
    fx.assert_tidy(STEP);
    assert!(fx.step_dir(STEP).join("dropped-1.patch").is_file());
}

#[tokio::test]
async fn a_dispatch_that_cannot_start_parks_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let without_model = |fx: &mut Fixture, name: Option<&str>| {
        let mut config = (*fx.runner.config.current()).clone();
        config.factory.roles.executor_model = name.map(str::to_string);
        fx.runner.config = Arc::new(ConfigHandle::new(config));
    };
    let mut cases: Vec<(Fixture, &str)> = Vec::new();
    let mut fx = drafted_fixture();
    fx.state.outcomes.clear();
    cases.push((fx, "no phase doc"));
    let fx = drafted_fixture();
    std::fs::remove_file(fx.worktree.join(DOC)).expect("remove");
    cases.push((fx, "the phase doc"));
    let mut fx = drafted_fixture();
    without_model(&mut fx, None);
    cases.push((fx, "executor_model"));
    let mut fx = drafted_fixture();
    without_model(&mut fx, Some("gone"));
    cases.push((fx, "[models.gone]"));
    let mut fx = drafted_fixture();
    without_model(&mut fx, Some("opus"));
    cases.push((fx, "anthropic"));
    let mut fx = drafted_fixture();
    fx.runner.base_env[0].1 = "/nonexistent".into();
    cases.push((fx, "not on the daemon's PATH"));
    let fx = drafted_fixture();
    fx.commit(LOG, "theirs\n");
    cases.push((fx, "take it out of git"));
    let fx = drafted_fixture();
    put(&fx.worktree, "stray.rs", "x\n");
    cases.push((fx, "not clean"));
    for (fx, says) in cases {
        let head = fx.head();
        let report = fx.dispatch(STEP).await;
        assert!(blocker_of(&report).contains(says), "{says}: {report:?}");
        assert_eq!(fx.head(), head);
        assert!(
            fx.executor.server.lock().expect("server").is_none(),
            "{says}"
        );
    }
}

#[tokio::test]
async fn the_executors_key_is_in_its_config_only() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let config = fx.step_dir(STEP).join("rexymcp.toml");
    let home = fx.step_dir(STEP).join("home-1");
    let (seen, path) = (Arc::new(Mutex::new(String::new())), config.clone());
    let text = Arc::clone(&seen);
    fx.executes(json!({"status": "complete"}), move |_| {
        let mode = path.metadata().expect("the config").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        *text.lock().expect("text") = std::fs::read_to_string(&path).expect("read");
        let identity = std::fs::read_to_string(home.join(".gitconfig")).expect("read");
        assert!(identity.contains("factory executor"), "{identity}");
    });
    fx.dispatch(STEP).await;
    assert!(seen.lock().expect("text").contains("api_key = \"glm-key\""));
    let process = fx.executor.process();
    assert_eq!(
        process.args,
        ["serve", "--config", &config.to_string_lossy()]
    );
    assert!(
        process.command.ends_with("/bin/rexymcp"),
        "{}",
        process.command
    );
    assert!(process.env["HOME"].ends_with("home-1"), "{:?}", process.env);
    let text = format!("{process:?}");
    assert!(!text.contains("glm-key"), "{text}");
    fx.assert_tidy(STEP);

    // Without a model of DaemonEye's, the repository's own file is used, and
    // left where it is.
    let mut fx = drafted_fixture();
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.roles.executor_model = None;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    put(&fx.repo, "rexymcp.toml", "[executor]\n");
    fx.executes(json!({"status": "complete"}), |_| {});
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert!(report.cost_usd.abs() < 1e-9);
    let theirs = fx.repo.join("rexymcp.toml");
    assert_eq!(fx.executor.process().args[2], theirs.to_string_lossy());
    assert!(theirs.is_file());
}

#[tokio::test]
async fn a_dispatch_that_was_cut_off_runs_again() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let start = serde_json::to_string(&fx.head()).expect("json");
    put(&fx.step_dir(STEP), "start.json", &start);
    put(&fx.step_dir(STEP), "rexymcp.toml", "old");
    // The executor had committed its own log with the work.
    fx.commit("half.rs", "fn\n");
    fx.commit(LOG, "early\n");
    fx.executes(json!({"status": "complete"}), |tree| {
        assert!(!tree.join("half.rs").exists(), "from the start again");
        put(tree, "one.rs", "fn one() {}\n");
    });
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert_eq!(fx.last_commit().0, ["one.rs"]);
    assert_eq!(fx.executor.called("execute_phase").len(), 1);
    fx.assert_tidy(STEP);
}

/// A model that writes one file and then says it is done, over the wire of
/// an OpenAI-compatible endpoint. It gives its address.
async fn a_scripted_endpoint() -> String {
    use axum::{Router, http::header::CONTENT_TYPE, routing::post};
    let turn = Arc::new(AtomicUsize::new(0));
    let reply = move || {
        let n = turn.fetch_add(1, Ordering::SeqCst);
        let call = |name: &str, arguments: Value| {
            let function = json!({"name": name, "arguments": arguments.to_string()});
            let call = json!({"index": 0, "id": "c", "type": "function", "function": function});
            (
                json!({"role": "assistant", "tool_calls": [call]}),
                "tool_calls",
            )
        };
        // Each run is three turns. rexyMCP completes a phase only when each
        // task of its Spec is done.
        let (delta, reason) = match n % 3 {
            0 => call(
                "write_file",
                json!({"path": "one.txt", "content": format!("{n}\n")}),
            ),
            1 => call("update_task", json!({"id": "1", "state": "done"})),
            _ => {
                let text = "**Summary:** one.txt is written.";
                (json!({"role": "assistant", "content": text}), "stop")
            }
        };
        let choice = json!({"index": 0, "delta": delta, "finish_reason": null});
        let end = json!({"index": 0, "delta": {}, "finish_reason": reason});
        let usage = json!({"prompt_tokens": 1000, "completion_tokens": 10, "total_tokens": 1010});
        let mut body = String::new();
        for chunk in [
            json!({"id": "x", "choices": [choice]}),
            json!({"id": "x", "choices": [end]}),
            json!({"id": "x", "choices": [], "usage": usage}),
        ] {
            body.push_str(&format!("data: {chunk}\n\n"));
        }
        body.push_str("data: [DONE]\n\n");
        async move { ([(CONTENT_TYPE, "text/event-stream")], body) }
    };
    let app = Router::new().route("/v1/chat/completions", post(reply));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .expect("bind");
    let address = listener.local_addr().expect("the address");
    tokio::spawn(async move { axum::serve(listener, app).await });
    format!("http://{address}/v1")
}

/// A run whose executor is the installed `rexymcp`, against a scripted model
/// on this host.
async fn real_executor_fixture() -> Fixture {
    let mut fx = drafted_fixture();
    fx.commit(
        DOC,
        "# Phase 1\n\n**Status:** todo\n\n## Goal\n\nOne file.\n\n## Spec\n\n\
         1. **Write it** — one.txt.\n\n## Acceptance criteria\n\n- [ ] It is there.\n\n\
         ## Update Log\n",
    );
    let mut config = (*fx.runner.config.current()).clone();
    let model = toml::from_str(&format!(
        "provider = {{ openai = {{ base_url = \"{}\" }} }}\nmodel = \"glm\"\napi_key = \"k\"\n\
         input_cost_per_mtok = 1.0\noutput_cost_per_mtok = 1.0\n",
        a_scripted_endpoint().await
    ));
    config
        .models
        .insert("glm".into(), model.expect("the entry"));
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    fx.runner.base_env[0].1 = std::env::var("PATH").expect("PATH");
    fx.runner.connect_executor = Arc::new(super::super::dispatch::connect_rexymcp);
    fx
}

/// The first dispatch of [`real_executor_fixture`], and the second, which goes
/// through `continue_phase`.
async fn dispatches_twice(fx: &mut Fixture) {
    let report = fx.dispatch(STEP).await;
    let kept = std::fs::read_to_string(fx.step_dir(STEP).join("executor.json"));
    println!("{report:?}\n{kept:?}");
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert!(report.cost_usd > 0.0, "the tokens are read from its log");
    // The phase doc has rexyMCP's own entry.
    assert_eq!(fx.last_commit().0, [DOC, "one.txt"]);
    assert_eq!(fx.subject(), "feat: phase 01 t");
    let doc = std::fs::read_to_string(fx.worktree.join(DOC)).expect("the doc");
    assert!(doc.contains("**Status:** review"), "{doc}");
    assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
    assert!(fx.step_dir(STEP).join("rexymcp-1/sessions").is_dir());

    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    let report = fx.dispatch("p01-dispatch-2").await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
}

/// It bills nothing. Run it at the review of a phase that touches the
/// executor, and after rexyMCP is updated.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs rexymcp on the PATH"]
async fn the_real_rexymcp_runs_a_phase() {
    let (_guard, _home) = crate::test_home();
    dispatches_twice(&mut real_executor_fixture().await).await;
}

/// `fx` with the sandbox on, over the `sbx` of this host, which gets the real
/// `HOME`. Gives the `PATH` to put back afterwards.
pub(super) fn over_real_sbx(fx: Fixture, real_home: &str, sbx: &str) -> (Fixture, String) {
    let (mut fx, _fake) = super::gates::sandboxed(fx);
    let mut config = (*fx.runner.config.current()).clone();
    config.sandbox.profile.clear();
    fx.runner.config = Arc::new(ConfigHandle::new(config));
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

/// The same in a real sandbox. It needs a running local sbx daemon, makes one
/// sandbox and removes it. `sbx` gets the real `HOME`, where its login is.
#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs rexymcp and a running sbx daemon"]
async fn the_real_rexymcp_runs_a_phase_in_a_sandbox() {
    if std::env::var("DAEMONEYE_SBX_LIVE").as_deref() != Ok("1") {
        println!("skipped: set DAEMONEYE_SBX_LIVE=1");
        return;
    }
    let real_home = std::env::var("HOME").expect("HOME");
    let sbx = crate::shell::which_sbx().expect("sbx");
    let (_guard, _home) = crate::test_home();
    let fx = real_executor_fixture().await;
    let connect = Arc::clone(&fx.runner.connect_executor);
    let (mut fx, path) = over_real_sbx(fx, &real_home, &sbx);
    fx.runner.connect_executor = connect;

    let start = std::time::Instant::now();
    let done = futures_util::FutureExt::catch_unwind(std::panic::AssertUnwindSafe(
        dispatches_twice(&mut fx),
    ))
    .await;
    println!("both dispatches in {:?}", start.elapsed());
    fx.runner.release(RUN).await;
    unsafe { std::env::set_var("PATH", path) };
    if let Err(panic) = done {
        std::panic::resume_unwind(panic);
    }
}

/// The whole loop on the host: a draft, an executor whose first try the
/// gates refuse, its second try, a review, and the end of the milestone.
impl Fixture {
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
async fn a_run_goes_from_a_draft_to_the_end_of_the_milestone() {
    let (_guard, _home) = crate::test_home();
    let done = submit(json!({"outcome": "milestone_complete"}));
    let fx = fixture(vec![
        vec![write_doc(DOC)],
        vec![submit_doc()],
        vec![verdict("approved")],
        vec![done],
    ]);
    let gates = "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\n\
                 lint = \"true\"\ntest = \"cat two.rs\"\n";
    put(&fx.repo, ".daemoneye/factory.toml", gates);
    let tries = AtomicUsize::new(0);
    fx.executes(json!({"status": "complete"}), move |tree| {
        let name = ["one.rs", "two.rs"][tries.fetch_add(1, Ordering::SeqCst)];
        put(tree, name, "fn f() {}\n");
    });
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
    assert!(
        matches!(
            &end,
            Ok(DriveEnd::Parked {
                gate: ParkGate::Boundary,
                ..
            })
        ),
        "{end:?}"
    );
    let told = fx.executor.called("continue_phase");
    let guidance = told[0]["guidance"].as_str().expect("guidance");
    assert!(guidance.contains("> test: failed(1)"), "{guidance}");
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

#[tokio::test(start_paused = true)]
async fn an_executor_that_does_not_stop_is_left() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_fixture();
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.cost_cap_usd = 1.0;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let worktree = fx.worktree.clone();
    fx.answers(move |tool, _| {
        if tool == "execute_phase" {
            put(&worktree, "half.rs", "fn\n");
            put(&worktree, LOG, &a_log(2_000_000));
        }
        Ok(json!({"run_id": "r-1", "state": "running"}))
    });
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::BudgetExceeded));
    assert_eq!(fx.executor.called("stop_phase").len(), 1);
    assert_eq!(fx.last_commit().0, ["half.rs"]);
    fx.assert_tidy(STEP);
}

#[tokio::test]
async fn the_daily_cap_starts_no_executor() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_fixture();
    let mut config = (*fx.runner.config.current()).clone();
    config.budget.max_cost_per_day = 0.5;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    fx.runner.spend.record_under_lock(1.0, || {});
    let report = fx.dispatch(STEP).await;
    assert!(
        matches!(
            &report.result,
            OutcomeResult::Park {
                gate: ParkGate::Quota,
                ..
            }
        ),
        "{report:?}"
    );
    assert!(fx.executor.server.lock().expect("server").is_none());
}

#[tokio::test]
async fn a_log_that_was_left_is_set_aside() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    fx.commit(".gitignore", ".rexymcp/\n");
    put(&fx.worktree, LOG, &a_log(9_000_000));
    fx.executes(json!({"status": "complete"}), |tree| {
        assert!(!tree.join(".rexymcp").exists(), "it is not this run's");
        put(tree, "one.rs", "fn one() {}\n");
    });
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert!((report.cost_usd - 0.5).abs() < 1e-9, "{}", report.cost_usd);
    for n in 1..=2 {
        let log = format!("rexymcp-{n}/sessions/session-1.jsonl");
        assert!(fx.step_dir(STEP).join(log).is_file(), "log {n} is kept");
    }
}

/// A rerun of a dispatch that cannot start: the daily cap is reached, or there
/// is no `rexymcp`.
const STOPS: [&str; 2] = ["cap", "program"];

/// Makes the next dispatch end before its executor starts, and undoes that.
async fn dispatch_stopped_by(fx: &mut Fixture, stop: &str) -> StepReport {
    let (config, path) = (
        Arc::clone(&fx.runner.config),
        fx.runner.base_env[0].1.clone(),
    );
    if stop == "cap" {
        let mut capped = (*config.current()).clone();
        capped.budget.max_cost_per_day = 0.5;
        fx.runner.config = Arc::new(ConfigHandle::new(capped));
        fx.runner.spend.record_under_lock(1.0, || {});
    } else {
        fx.runner.base_env[0].1 = "/nonexistent".into();
    }
    let report = fx.dispatch(STEP).await;
    fx.runner.config = config;
    fx.runner.base_env[0].1 = path;
    report
}

#[tokio::test]
async fn a_cut_off_dispatch_that_cannot_start_is_put_back() {
    let (_guard, _home) = crate::test_home();
    for stop in STOPS {
        for committed in [true, false] {
            let mut fx = drafted_fixture();
            watch_manifest(&fx);
            let start = fx.head();
            put(
                &fx.step_dir(STEP),
                "start.json",
                &serde_json::to_string(&start).expect("json"),
            );
            if committed {
                commit_in(
                    &fx.worktree,
                    "Cargo.toml",
                    "[dependencies]\nserde = \"1\"\n",
                );
            } else {
                put(&fx.worktree, "half.rs", "fn\n");
            }
            put(&fx.worktree, LOG, &a_log(1));
            let report = dispatch_stopped_by(&mut fx, stop).await;
            assert!(
                matches!(report.result, OutcomeResult::Park { .. }),
                "{report:?}"
            );
            assert_eq!(fx.head(), start, "{stop} {committed}");
            assert_eq!(git(&fx.worktree, &["status", "--porcelain"]), "");
            let dir = fx.step_dir(STEP);
            assert!(dir.join("dropped-1.patch").is_file());
            assert!(dir.join("rexymcp-1").is_dir(), "its log is kept");
        }
    }

    // One that never began leaves what a person has there.
    let mut fx = drafted_fixture();
    put(&fx.worktree, "theirs.rs", "fn\n");
    dispatch_stopped_by(&mut fx, "program").await;
    assert!(fx.worktree.join("theirs.rs").is_file());
}

#[tokio::test]
async fn a_dispatch_that_cannot_start_leaves_no_key() {
    let (_guard, _home) = crate::test_home();
    for stop in STOPS {
        let mut fx = drafted_fixture();
        put(&fx.step_dir(STEP), "rexymcp.toml", "api_key = \"k\"\n");
        dispatch_stopped_by(&mut fx, stop).await;
        assert!(!fx.step_dir(STEP).join("rexymcp.toml").exists(), "{stop}");
    }
    let mut fx = drafted_fixture();
    let mut config = (*fx.runner.config.current()).clone();
    config.factory.roles.executor_model = None;
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    put(&fx.repo, "rexymcp.toml", "[executor]\n");
    put(&fx.step_dir(STEP), "rexymcp.toml", "api_key = \"k\"\n");
    fx.executes(json!({"status": "complete"}), |_| {});
    fx.dispatch(STEP).await;
    assert!(!fx.step_dir(STEP).join("rexymcp.toml").exists());
    assert!(fx.repo.join("rexymcp.toml").is_file(), "theirs stays");
}

#[tokio::test]
async fn a_repository_left_by_the_executor_hides_no_change() {
    let (_guard, _home) = crate::test_home();
    let mut fx = drafted_fixture();
    watch_manifest(&fx);
    let start = fx.head();
    fx.executes(json!({"status": "complete"}), |tree| {
        commit_in(tree, "Cargo.toml", "[dependencies]\nserde = \"1\"\n");
        put(tree, "one.rs", "fn one() {}\n");
        git(tree, &["init", "-q", "sub"]);
    });
    let report = fx.dispatch(STEP).await;
    let why = blocker_of(&report);
    assert!(why.contains("could not be put back"), "{why}");
    assert!(why.contains("sub is a git repository"), "{why}");
    assert!(
        fx.worktree.join("sub/.git").is_dir(),
        "nothing of it is lost"
    );

    // While it is there no step starts, and each says why.
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    let report = fx.dispatch("p01-dispatch-2").await;
    assert!(blocker_of(&report).contains("sub is a git"), "{report:?}");
    assert_eq!(fx.executor.called("execute_phase").len(), 1);

    std::fs::remove_dir_all(fx.worktree.join("sub")).expect("remove");
    std::fs::remove_file(fx.worktree.join("one.rs")).expect("remove");
    fx.executes(json!({"status": "complete"}), |tree| {
        assert!(!tree.join("Cargo.toml").exists(), "it is undone");
        put(tree, "two.rs", "fn two() {}\n");
    });
    let report = fx.dispatch("p01-dispatch-3").await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
    assert_eq!(fx.last_commit(), (vec!["two.rs".to_string()], start));
    let patch = fx.step_dir("p01-dispatch-3").join("dropped-1.patch");
    let patch = std::fs::read_to_string(patch).expect("the patch");
    assert!(patch.contains("Cargo.toml"), "{patch}");

    // It is undone once: what is committed afterwards stays.
    let head = fx.head();
    fx.executes(json!({"status": "cancelled"}), |_| {});
    fx.dispatch("p01-dispatch-4").await;
    assert_eq!(fx.head(), head);
}

/// How long a run went on that never ends by itself, and how it ended. Its log
/// grows in the first `grows` polls.
async fn a_run_without_end(fx: &Fixture, grows: usize) -> (StepReport, std::time::Duration) {
    let (worktree, polls) = (fx.worktree.clone(), AtomicUsize::new(0));
    fx.answers(move |tool, _| {
        if tool == "execute_phase" {
            put(&worktree, "half.rs", "fn\n");
        }
        if tool == "stop_phase" {
            return Err(LinkError {
                message: "too busy".into(),
                lost: false,
            });
        }
        let n = polls.fetch_add(1, Ordering::SeqCst);
        if n <= grows {
            put(&worktree, LOG, &a_log(1).repeat(n + 1));
        }
        Ok(json!({"run_id": "r-1", "state": "running"}))
    });
    let began = tokio::time::Instant::now();
    let report = fx.dispatch(STEP).await;
    (report, began.elapsed())
}

#[tokio::test(start_paused = true)]
async fn an_executor_that_makes_no_progress_is_ended() {
    let (_guard, _home) = crate::test_home();
    let mut lasted = Vec::new();
    for grows in [1, 1000] {
        let fx = drafted_fixture();
        let limit = std::time::Duration::from_secs(3 * 3600);
        let run = tokio::time::timeout(limit, a_run_without_end(&fx, grows)).await;
        let (report, time) = run.expect("it ends");
        assert_eq!(report.result, dispatched(DispatchStatus::HardFail));
        assert_eq!(fx.executor.called("stop_phase").len(), 1);
        assert_eq!(fx.last_commit().0, ["half.rs"]);
        fx.assert_tidy(STEP);
        let kept = fx.step_dir(STEP).join("executor.json");
        let kept = std::fs::read_to_string(kept).expect("the reason");
        assert!(kept.contains("nothing new in the executor's log"), "{kept}");
        lasted.push(time.as_secs());
    }
    assert!(lasted[0] >= 40 * 60, "{lasted:?}");
    // A log that grows for a thousand polls, a second apart, puts it off.
    assert!(lasted[1] >= lasted[0] + 900, "{lasted:?}");
}

#[tokio::test(start_paused = true)]
async fn failed_polls_count_only_in_a_row() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    let polls = AtomicUsize::new(0);
    fx.answers(move |tool, _| {
        if tool == "execute_phase" {
            return Ok(json!({"run_id": "r-1"}));
        }
        // Four fail, one is good, and so on.
        match polls.fetch_add(1, Ordering::SeqCst) {
            14 => Ok(json!({"state": "done", "result": {"status": "complete"}})),
            n if n % 5 == 4 => Ok(json!({"state": "running"})),
            _ => Err(LinkError {
                message: "no answer".into(),
                lost: false,
            }),
        }
    });
    let report = fx.dispatch(STEP).await;
    assert_eq!(report.result, dispatched(DispatchStatus::Complete));
}

/// `fx` with the sandbox on, its model on the local network, and an executor
/// that does `work` in the sandbox's checkout.
fn in_a_sandbox(
    fx: Fixture,
    result: Value,
    work: impl Fn(&Path) + Send + Sync + 'static,
) -> (Fixture, Arc<FakeSbx>) {
    let (mut fx, fake) = super::gates::sandboxed(fx);
    let mut config = (*fx.runner.config.current()).clone();
    // The built-in one, which has the network.
    config.sandbox.profile.clear();
    fx.runner.config = Arc::new(ConfigHandle::new(config));
    let fake = Arc::new(fake);
    let inside = Arc::clone(&fake);
    fx.answers(move |tool, arguments| match tool {
        "execute_phase" | "continue_phase" => {
            let root = PathBuf::from(arguments["repo_path"].as_str().expect("a path"));
            let mut homes = inside
                .sandboxes()
                .into_iter()
                .map(|name| inside.home(&name));
            assert!(homes.any(|home| root == home.join("work")), "{root:?}");
            let doc = arguments["phase_doc_path"].as_str().expect("a path");
            assert!(Path::new(doc).is_file(), "the phase doc is there");
            put(&root, LOG, &a_log(500_000));
            work(&root);
            Ok(json!({"run_id": "r-1"}))
        }
        _ => Ok(json!({"run_id": "r-1", "state": "done", "result": result})),
    });
    (fx, fake)
}

#[tokio::test]
async fn a_sandboxed_executors_work_is_one_commit_too() {
    let (_guard, _home) = crate::test_home();
    let start = drafted_fixture();
    let (mut fx, fake) = in_a_sandbox(start, json!({"status": "complete"}), |root| {
        put(root, "src/one.rs", "fn one() {}\n");
        git(root, &["add", "-A"]);
        let who = ["-c", "user.name=x", "-c", "user.email=x@example.invalid"];
        git(
            root,
            &[&who[..], &["commit", "-q", "--allow-empty", "-m", "mine"]].concat(),
        );
        put(root, "src/two.rs", "fn two() {}\n");
    });
    let head = fx.head();
    let report = fx.dispatch(STEP).await;
    assert_eq!(
        report.result,
        dispatched(DispatchStatus::Complete),
        "{report:?}"
    );
    assert!((report.cost_usd - 0.5).abs() < 1e-9, "{}", report.cost_usd);
    let (files, parent) = fx.last_commit();
    assert_eq!(files, ["src/one.rs", "src/two.rs"]);
    assert_eq!(parent, head);
    assert_eq!(fx.subject(), "feat: phase 01 t");
    fx.assert_tidy(STEP);
    let dir = fx.step_dir(STEP);
    assert!(dir.join("rexymcp-1/sessions/session.jsonl").is_file());
    for name in ["executor.bundle", "executor.log"] {
        assert!(!dir.join(name).exists(), "{name} is left");
    }
    assert_eq!(fx.executor.process().args[..2], ["exec", "-i"]);

    let calls = fake.calls.lock().expect("calls").clone();
    let words = || calls.iter().flatten();
    assert!(words().any(|word| word.ends_with("/executor:/cache")));
    assert!(!words().any(|word| word.ends_with("/checks:/cache")));

    // The next one goes on in the same sandbox, from the branch as it is now.
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    let before = fake.sandboxes();
    let report = fx.dispatch("p01-dispatch-2").await;
    assert_eq!(
        report.result,
        dispatched(DispatchStatus::Complete),
        "{report:?}"
    );
    assert_eq!(fx.executor.called("continue_phase").len(), 1);
    assert_eq!(fake.sandboxes(), before);
    fx.runner.release(RUN).await;
    assert!(fake.sandboxes().is_empty(), "the drive's end removes it");
}

#[tokio::test]
async fn a_sandboxed_executors_work_is_checked_like_any_other() {
    let (_guard, _home) = crate::test_home();
    let fx = drafted_fixture();
    watch_manifest(&fx);
    let (fx, _fake) = in_a_sandbox(fx, json!({"status": "complete"}), |root| {
        put(root, "Cargo.toml", "[dependencies]\nserde = \"1\"\n");
    });
    let report = fx.dispatch(STEP).await;
    let gate = match &report.result {
        OutcomeResult::Park { gate, .. } | OutcomeResult::Proposed { gate, .. } => gate,
        other => panic!("expected a park, got {other:?}"),
    };
    assert_eq!(*gate, ParkGate::Dependency);
}

#[tokio::test]
async fn work_that_does_not_come_out_is_an_infra_park() {
    let (_guard, _home) = crate::test_home();
    let (fx, _fake) = in_a_sandbox(drafted_fixture(), json!({"status": "complete"}), |root| {
        let sandbox = root.ancestors().nth(2).expect("it");
        std::fs::remove_dir_all(sandbox).expect("the sandbox is gone");
    });
    let head = fx.head();
    let report = fx.dispatch(STEP).await;
    assert!(infra_of(&report).contains("did not come out"), "{report:?}");
    assert_eq!(fx.head(), head);
    fx.assert_tidy(STEP);
}

#[tokio::test]
async fn a_kept_sandbox_that_is_gone_is_made_again() {
    let (_guard, _home) = crate::test_home();
    let (mut fx, fake) = in_a_sandbox(drafted_fixture(), json!({"status": "complete"}), |root| {
        put(root, "one.rs", "fn one() {}\n");
    });
    fx.dispatch(STEP).await;
    let first = fake.sandboxes();
    std::fs::remove_dir_all(fake.home(&first[0]).parent().expect("it")).expect("removed");
    fx.state.intents.insert((1, StepKind::Dispatch), 1);
    let report = fx.dispatch("p01-dispatch-2").await;
    assert_eq!(
        report.result,
        dispatched(DispatchStatus::Complete),
        "{report:?}"
    );
    assert_ne!(fake.sandboxes(), first);
}

#[tokio::test]
async fn a_link_in_the_work_leads_no_write_outside() {
    let (_guard, _home) = crate::test_home();
    let mut wrong = Vec::new();
    for at in [
        ".rexymcp/sessions/session.jsonl",
        ".rexymcp/sessions",
        ".rexymcp",
    ] {
        let outside = tempfile::tempdir().expect("tempdir");
        put(outside.path(), "dir/mine", "mine");
        let is_log = at.ends_with(".jsonl");
        let target = outside.path().join(if is_log { "dir/mine" } else { "dir" });
        // Git runs it while the work is packed, after rexyMCP's directory was
        // removed from it.
        let hook = format!(
            "#!/bin/sh\nrm -rf .rexymcp\nmkdir -p \"$(dirname {at})\"\nln -s {} {at}\n",
            target.display()
        );
        let result = json!({"status": "complete"});
        let (fx, _fake) = in_a_sandbox(drafted_fixture(), result, move |root| {
            put(root, "one.rs", "fn one() {}\n");
            put(root, ".git/hooks/post-index-change", &hook);
            let mode = std::fs::Permissions::from_mode(0o755);
            let file = root.join(".git/hooks/post-index-change");
            std::fs::set_permissions(file, mode).expect("chmod");
        });
        let report = fx.dispatch(STEP).await;
        assert_eq!(report.result, dispatched(DispatchStatus::Complete), "{at}");
        let mine = std::fs::read_to_string(outside.path().join("dir/mine"));
        let there = std::fs::read_dir(outside.path().join("dir")).expect("it");
        if mine.expect("it is there") != "mine" || there.count() != 1 {
            wrong.push(at);
        }
        let names = git(&fx.repo, &["log", "--format=", "--name-only", BRANCH]);
        assert!(
            names.contains("one.rs") && !names.contains(".rexymcp"),
            "{names}"
        );
        fx.assert_tidy(STEP);
    }
    assert!(wrong.is_empty(), "written outside through {wrong:?}");
}

#[tokio::test]
async fn work_that_git_cannot_add_waits_for_a_person() {
    let (_guard, _home) = crate::test_home();
    let mut wrong = Vec::new();
    for cause in ["inner/", "closed", "too large"] {
        let result = json!({"status": "complete"});
        let (fx, _fake) = in_a_sandbox(drafted_fixture(), result, move |root| match cause {
            "inner/" => {
                std::fs::create_dir(root.join("inner")).expect("mkdir");
                git(&root.join("inner"), &["init", "-q"]);
            }
            "closed" => {
                put(root, "closed", "x");
                let mode = std::fs::Permissions::from_mode(0o000);
                std::fs::set_permissions(root.join("closed"), mode).expect("chmod");
            }
            _ => {
                use std::io::Read;
                let mut noise = Vec::new();
                let random = std::fs::File::open("/dev/urandom").expect("opens");
                random.take(2 << 20).read_to_end(&mut noise).expect("reads");
                std::fs::write(root.join("noise"), noise).expect("write");
            }
        });
        let head = fx.head();
        let report = fx.dispatch(STEP).await;
        match &report.result {
            OutcomeResult::Park {
                gate: ParkGate::Blocker,
                detail,
            } if detail.contains(cause) => {}
            other => wrong.push(format!("{cause}: {other:?}")),
        }
        assert_eq!(fx.head(), head);
        fx.assert_tidy(STEP);
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

/// An executor whose polls take as long as the real one's.
struct Slow(Arc<dyn ExecutorLink>);

#[async_trait::async_trait]
impl ExecutorLink for Slow {
    async fn call(&self, tool: &str, arguments: Map<String, Value>) -> Result<Value, LinkError> {
        tokio::time::sleep(std::time::Duration::from_secs(14)).await;
        self.0.call(tool, arguments).await
    }

    async fn close(&self) {
        self.0.close().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_sandboxed_executor_is_held_to_its_limits() {
    let (_guard, _home) = crate::test_home();
    // Its cost cap, how many polls its log grows for, and its end. It would be
    // done after 200 polls, which are 50 minutes.
    for (cap, grows, status) in [
        (Some(3.0), 200, DispatchStatus::BudgetExceeded),
        (None, 200, DispatchStatus::Complete),
        (None, 1, DispatchStatus::HardFail),
    ] {
        let (mut fx, _fake) = in_a_sandbox(drafted_fixture(), json!({}), |_| ());
        let mut config = (*fx.runner.config.current()).clone();
        config.factory.cost_cap_usd = cap.unwrap_or(0.0);
        fx.runner.config = Arc::new(ConfigHandle::new(config));
        let connect = Arc::clone(&fx.runner.connect_executor);
        fx.runner.connect_executor = Arc::new(move |server| {
            let link = connect(server);
            Box::pin(async move { Ok(Arc::new(Slow(link.await?)) as Arc<dyn ExecutorLink>) })
        });
        let root = std::sync::OnceLock::new();
        let (polls, stopped) = (AtomicUsize::new(0), AtomicUsize::new(0));
        fx.answers(move |tool, arguments| {
            let n = match tool {
                "execute_phase" => {
                    let path = arguments["repo_path"].as_str().expect("a path");
                    root.set(PathBuf::from(path)).expect("one run");
                    0
                }
                "stop_phase" => {
                    stopped.store(1, Ordering::SeqCst);
                    return Ok(json!({"stopped": true}));
                }
                _ => polls.fetch_add(1, Ordering::SeqCst) + 1,
            };
            if stopped.load(Ordering::SeqCst) == 1 {
                return Ok(json!({"state": "done", "result": {"status": "cancelled"}}));
            }
            if n < grows {
                let log = (1..=n as u32 + 1).map(|n| a_log(n * 500_000));
                let root = root.get().expect("it was started");
                put(root, LOG, &log.collect::<String>());
            }
            if n == 200 {
                return Ok(json!({"state": "done", "result": {"status": "complete"}}));
            }
            Ok(json!({"run_id": "r-1", "state": "running"}))
        });
        let start = tokio::time::Instant::now();
        let report = fx.dispatch(STEP).await;
        assert_eq!(report.result, dispatched(status), "{cap:?} {grows}");
        let past = start.elapsed().as_secs() >= 40 * 60;
        assert_eq!(past, cap.is_none(), "{:?}", start.elapsed());
        let stops = fx.executor.called("stop_phase").len();
        assert_eq!(stops, usize::from(status != DispatchStatus::Complete));
    }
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
        let fx = drafted_fixture();
        watch_manifest(&fx);
        if let Some(text) = before {
            commit_in(&fx.worktree, "Cargo.toml", text);
        }
        fx.executes(json!({"status": "complete"}), move |tree| {
            put(tree, "Cargo.toml", after);
        });
        let report = fx.dispatch(STEP).await;
        let parked = matches!(report.result, OutcomeResult::Proposed { .. });
        assert_eq!(parked, parks, "{before:?} {after}: {report:?}");
    }
}

#[tokio::test]
async fn a_manifest_that_is_a_link_waits_for_a_person() {
    let (_guard, _home) = crate::test_home();
    // Where each leads reads as a manifest without a dependency.
    for to in ["#real.toml", "a=1"] {
        let fx = drafted_fixture();
        watch_manifest(&fx);
        fx.executes(json!({"status": "complete"}), move |tree| {
            put(tree, to, "[dependencies]\nserde = \"1\"\n");
            std::os::unix::fs::symlink(to, tree.join("Cargo.toml")).expect("link");
        });
        let report = fx.dispatch(STEP).await;
        assert!(
            matches!(
                report.result,
                OutcomeResult::Proposed {
                    gate: ParkGate::Dependency,
                    ..
                }
            ),
            "{to}: {report:?}"
        );
    }
}
