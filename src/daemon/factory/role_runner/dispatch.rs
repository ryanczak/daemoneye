//! The executor's part of the runner: a dispatch step runs rexyMCP on the
//! phase doc in the run's worktree, and what it leaves is one commit on the
//! run's branch.

use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::BoxFuture;
use serde_json::{Map, Value, json};
use tokio::time::Instant;

use super::review::phase_base;
use super::{
    Place, RoleRunner, blocking, cost_left, fresh_home, keep_result, not_put_back, open_dir,
    put_back,
};
use crate::ai::TokenBreakdown;
use crate::config::{
    Config, ConfigDuration, McpServerEntry, McpServerTransport, ModelEntry, RepoConfig,
    StdioServer, code_is_written_on_host,
};
use crate::cost::spend::SpendPath;
use crate::cost::{CostAttribution, CostCall, compute_cost, emit_cost};
use crate::daemon::factory::cache::{BuildCache, Part};
use crate::daemon::factory::executor_box::{Bring, NotPacked, Packed, Serving};
use crate::daemon::factory::pool::{ForExecutor, NoSandbox};
use crate::daemon::factory::sandbox::FactorySandbox;
use crate::factory::checkout_file::{check_plain_file, read_checkout_file};
use crate::factory::diffcheck;
use crate::factory::driver::StepReport;
use crate::factory::executor::{
    Poll, RunEnd, config_for_sandbox, executor_config, guidance, last_usage, read_poll, run_end,
};
use crate::factory::gates::{gate_env, make_executor_home};
use crate::factory::ledger::{DispatchStatus, OutcomeResult, ParkGate, StepKind};
use crate::factory::role_loop::StepEnd;
use crate::factory::run_facts::{current_draft, last_gates, sent_back};
use crate::factory::state::{RunState, StepRef};
use crate::factory::step_dir::StepDir;
use crate::factory::step_git::StepTree;
use crate::factory::step_outcome::{blocked, proposed, step_outcome};
use crate::mcp::{McpCallOutcome, McpConnection};

/// Where rexyMCP keeps its log, in the worktree it works in.
pub(super) const REXY_DIR: &str = ".rexymcp";
/// The executor's name on a cost record.
pub(super) const EXECUTOR: &str = "factory-executor";
pub(super) const NO_EXECUTOR_MODEL: &str = "no model for the executor: set [factory.roles] \
     executor_model to one of the [models], or give the repository a rexymcp.toml";
/// How long rexyMCP may take to start and to list its tools.
const CONNECT_SECS: u64 = 60;
/// How long one call may take. A poll waits about 15 seconds at rexyMCP.
const CALL_TIMEOUT: Duration = Duration::from_secs(60);
/// The pause between two polls, should rexyMCP answer at once.
const POLL_PAUSE: Duration = Duration::from_secs(1);
/// The failed polls in a row that end the step.
const POLL_FAILURES: u32 = 5;
/// How long a run may go on with nothing new in its log. A gate writes nothing
/// there while it runs, and rexyMCP gives it no limit: this is longer than the
/// half hour the driver's own gates get.
const PROGRESS_WAIT: Duration = Duration::from_secs(40 * 60);
/// How long a run that was told to stop may take to end.
const STOP_WAIT: Duration = Duration::from_secs(120);
/// How much of the end of a session log is read for the token totals.
const LOG_TAIL: u64 = 1024 * 1024;

/// A call that gave no answer. `lost` means that no later one can.
#[derive(Debug, Clone)]
pub struct LinkError {
    pub message: String,
    pub lost: bool,
}

/// A started rexyMCP server.
#[async_trait]
pub trait ExecutorLink: Send + Sync {
    /// Calls a tool and gives its structured answer.
    async fn call(&self, tool: &str, arguments: Map<String, Value>) -> Result<Value, LinkError>;
    async fn close(&self);
}

/// Starts a rexyMCP server and connects to it.
pub type ConnectExecutor = dyn Fn(McpServerEntry) -> BoxFuture<'static, Result<Arc<dyn ExecutorLink>, String>>
    + Send
    + Sync;

/// The connection to a real rexyMCP.
pub(super) fn connect_rexymcp(
    entry: McpServerEntry,
) -> BoxFuture<'static, Result<Arc<dyn ExecutorLink>, String>> {
    Box::pin(async move {
        let link = McpConnection::connect(EXECUTOR, &entry)
            .await
            .map_err(|e| format!("{e:#}"))?;
        Ok(Arc::new(link) as Arc<dyn ExecutorLink>)
    })
}

#[async_trait]
impl ExecutorLink for McpConnection {
    async fn call(&self, tool: &str, arguments: Map<String, Value>) -> Result<Value, LinkError> {
        let never = std::future::pending();
        let message = match McpConnection::call(self, tool, arguments, CALL_TIMEOUT, never).await {
            McpCallOutcome::Done(result) => match result.structured {
                Some(value) if !result.is_error => return Ok(value),
                _ => format!("rexyMCP refused {tool}: {:?}", result.blocks),
            },
            McpCallOutcome::TimedOut => format!("rexyMCP did not answer {tool} in time"),
            McpCallOutcome::Cancelled => format!("the call of {tool} was cancelled"),
            McpCallOutcome::Failed(e) => e,
        };
        Err(LinkError {
            message,
            lost: self.is_closed(),
        })
    }

    async fn close(&self) {
        McpConnection::close(self).await;
    }
}

/// A dispatch that can start: the worktree is at `start`.
struct Ready {
    place: Place,
    repo_config: RepoConfig,
    phase_id: String,
    start: String,
    home: PathBuf,
    /// The executor's model, when DaemonEye's config names it.
    model: Option<ModelEntry>,
    program: PathBuf,
    config_file: PathBuf,
    /// The network rule for the model, when the executor gets a sandbox.
    model_rule: Option<String>,
    /// The phase doc's path in the checkout.
    doc: String,
    /// What a phase that goes on is told.
    guidance: Option<String>,
}

impl Ready {
    /// The tool that starts the run, and its arguments for a checkout at
    /// `root`.
    fn start_call(&self, root: &Path) -> (&'static str, Value) {
        let mut arguments = json!({
            "phase_doc_path": root.join(&self.doc),
            "repo_path": root,
        });
        match &self.guidance {
            None => ("execute_phase", arguments),
            Some(guidance) => {
                arguments["guidance"] = guidance.as_str().into();
                ("continue_phase", arguments)
            }
        }
    }
}

/// Where the executor works.
enum Site {
    /// The run's worktree on this host.
    Host,
    Sandbox(Arc<FactorySandbox>, Box<Serving>),
}

/// How the executor's run went.
struct Ran {
    end: RunEnd,
    /// rexyMCP's whole result, when there is one.
    result: Option<Value>,
    usage: Option<TokenBreakdown>,
}

impl Ran {
    fn infra(why: String, usage: Option<TokenBreakdown>) -> Ran {
        Ran {
            end: RunEnd::Infra(why),
            result: None,
            usage,
        }
    }
}

impl RoleRunner {
    pub(super) async fn dispatch(&self, state: &RunState, step: &StepRef) -> StepReport {
        let config = self.config.current();
        if let Err(e) = code_is_written_on_host(&config) {
            return StepReport {
                cost_usd: 0.0,
                result: blocked(&e),
            };
        }
        if let Err(cap) = self.spend.cost_gate(&config, SpendPath::Factory) {
            return StepReport {
                cost_usd: 0.0,
                result: step_outcome(&StepEnd::DailyCap(cap), None),
            };
        }
        let setup = {
            let (runner, config) = (self.clone(), Arc::clone(&config));
            let (state, step) = (state.clone(), step.clone());
            blocking(move || runner.set_up_dispatch(&config, &state, &step)).await
        };
        let ready = match setup.and_then(|ready| ready) {
            Ok(ready) => ready,
            Err(e) => {
                if let Ok(place) = self.place(&config, state, step) {
                    forget_key(&place);
                }
                return StepReport {
                    cost_usd: 0.0,
                    result: blocked(&e),
                };
            }
        };
        let left = cost_left(
            config.factory.cost_cap(),
            state.cap_approvals,
            state.total_cost,
        );
        let (ran, packed) = match self.site(&ready).await {
            Err(StepEnd::Infra(why)) => (Ran::infra(why, None), None),
            Err(end) => {
                forget_key(&ready.place);
                let _ = std::fs::remove_dir_all(&ready.home);
                return StepReport {
                    cost_usd: 0.0,
                    result: step_outcome(&end, None),
                };
            }
            Ok(site) => self.work_at(&site, &ready, left).await,
        };
        let cost_usd = self.record_cost(&ready, ran.usage.as_ref());
        let finished = blocking(move || {
            let outcome = end_dispatch(&ready, &ran, packed);
            keep_result(&ready.place, &outcome, cost_usd);
            outcome
        })
        .await;
        StepReport {
            cost_usd,
            result: finished.unwrap_or_else(|e| blocked(&e)),
        }
    }

    /// Where the executor is to work: a sandbox with its checkout in it, when
    /// sandboxes are on.
    async fn site(&self, ready: &Ready) -> Result<Site, StepEnd> {
        let Some(model) = &ready.model_rule else {
            return Ok(Site::Host);
        };
        let place = &ready.place;
        let wanted = ForExecutor {
            run: &place.run,
            profile: ready.repo_config.sandbox_profile.as_deref(),
            cache: BuildCache::of(
                &self.config.current(),
                &self.home,
                &place.repo,
                Part::Executor,
            ),
            model: Some(model),
        };
        let work = own_config(place).with_file_name("");
        let bring = Bring {
            repo: &place.repo,
            branch: &place.branch,
            start: &ready.start,
            program: &ready.program,
            config: &ready.config_file,
            work: &work,
        };
        let mut tries = 0;
        loop {
            tries += 1;
            let sandbox = self.checks.executor(&self.config, &wanted).await;
            let sandbox = sandbox.map_err(|e| match e {
                NoSandbox::Blocked(why) => StepEnd::Rejected(why),
                NoSandbox::Failed(why) => StepEnd::Infra(why),
            })?;
            match sandbox.bring_executor(&bring).await {
                Ok(serving) => return Ok(Site::Sandbox(sandbox, Box::new(serving))),
                Err(e) => {
                    self.checks.release_executor(&place.run).await;
                    // One that was kept can be gone or full; a new one is not.
                    if tries == 2 {
                        return Err(StepEnd::Infra(e));
                    }
                    log::warn!("run {} gets a new executor sandbox: {e}", place.run);
                }
            }
        }
    }

    /// Runs the executor at `site`. From a sandbox its work comes along, or why
    /// it cannot be kept.
    async fn work_at(
        &self,
        site: &Site,
        ready: &Ready,
        left: Option<f64>,
    ) -> (Ran, Option<Result<Packed, String>>) {
        let place = &ready.place;
        let server = match site {
            Site::Host => self.host_server(ready),
            Site::Sandbox(_, serving) => serving.server.clone(),
        };
        let mut ran = match (self.connect_executor)(server).await {
            Ok(link) => {
                let ran = drive(link.as_ref(), site, ready, left).await;
                link.close().await;
                ran
            }
            Err(e) => Ran::infra(format!("rexyMCP did not start: {e}"), None),
        };
        let Site::Sandbox(sandbox, serving) = site else {
            return (ran, None);
        };
        let work = own_config(place).with_file_name("");
        let packed = sandbox
            .pack_executor(&ready.start, &serving.tag, &work)
            .await;
        self.checks.executor_rests(&place.run);
        match packed {
            Ok(packed) => (ran, Some(Ok(packed))),
            Err(NotPacked::Refused(e)) => (ran, Some(Err(e))),
            Err(NotPacked::Lost(e)) => {
                let before = match &ran.end {
                    RunEnd::Infra(why) => format!("{why}; "),
                    RunEnd::Ended(_) => String::new(),
                };
                ran.end = RunEnd::Infra(format!(
                    "{before}the executor's work did not come out of its sandbox: {e}"
                ));
                (ran, None)
            }
        }
    }

    /// The server that works in the run's worktree.
    fn host_server(&self, ready: &Ready) -> McpServerEntry {
        let worktree = &ready.place.worktree;
        let env = gate_env(&self.base_env, &ready.home, worktree, &[]);
        McpServerEntry {
            transport: McpServerTransport::Stdio(StdioServer {
                command: ready.program.to_string_lossy().into_owned(),
                args: vec![
                    "serve".into(),
                    "--config".into(),
                    ready.config_file.to_string_lossy().into_owned(),
                ],
                env: env.into_iter().collect(),
                env_passthrough: Vec::new(),
                cwd: Some(worktree.clone()),
            }),
            roots: vec![worktree.clone()],
            timeout: ConfigDuration::from_secs(CONNECT_SECS),
            ..McpServerEntry::default()
        }
    }

    /// The run's one cost record. Without a model entry there is no price.
    fn record_cost(&self, ready: &Ready, usage: Option<&TokenBreakdown>) -> f64 {
        let (Some(model_entry), Some(usage)) = (&ready.model, usage) else {
            return 0.0;
        };
        emit_cost(CostCall {
            model_entry,
            usage,
            attribution: &CostAttribution {
                agent_name: EXECUTOR.to_string(),
                is_ghost: false,
                parent_job_id: None,
            },
            session_id: "-",
            run_id: &ready.place.run,
            now: chrono::Utc::now(),
            spend: &self.spend,
        })
        .cost
        .total_cost_usd
    }

    /// All the executor needs before it starts. An error says what a person
    /// has to put right.
    fn set_up_dispatch(
        &self,
        config: &Config,
        state: &RunState,
        step: &StepRef,
    ) -> Result<Ready, String> {
        let place = self.place(config, state, step)?;
        let repo_config =
            crate::config::load_factory_repo(&place.repo).map_err(|e| e.join("; "))?;
        let (phase_id, doc) =
            current_draft(state).ok_or("the run's record has no phase doc to dispatch")?;
        check_plain_file(&place.worktree, Path::new(&doc))
            .map_err(|e| format!("the phase doc: {e}"))?;
        let program = find_program("rexymcp", &self.base_env)
            .ok_or("rexymcp, the executor, is not on the daemon's PATH")?;
        let model = executor_model(config)?;
        let own_text = match &model {
            Some(model) => Some(executor_config(&repo_config, &place.run, model)?),
            None => None,
        };
        let theirs = place.repo.join("rexymcp.toml");
        if own_text.is_none() && !theirs.is_file() {
            return Err(NO_EXECUTOR_MODEL.to_string());
        }

        let dir = open_dir(&place)?;
        let tree = StepTree::open(&place.repo, &place.worktree, &dir)?;
        // The step's own start, should a crash have cut it off after the
        // executor committed its log.
        let started = dir.read_start().map_err(|e| e.to_string())?;
        if tree.holds(started.as_deref().unwrap_or("HEAD"), REXY_DIR)? {
            return Err(format!(
                "the repository has {REXY_DIR} in git, where rexyMCP keeps its log: \
                 take it out of git"
            ));
        }
        set_log_aside(&place.worktree, &dir)?;
        let start = tree.begin(&place.branch)?;
        let base = phase_base(state, step.phase, &place.run_dir)?;

        let home = fresh_home(dir.path());
        make_executor_home(&home, &self.base_env)
            .map_err(|e| format!("cannot make the step's home {}: {e}", home.display()))?;
        let mut model_rule = None;
        let mut text = own_text;
        if config.sandbox.enabled {
            // Theirs goes through the step's own file too: it is copied in.
            let given = match text.take() {
                Some(text) => text,
                None => read_checkout_file(&place.repo, Path::new("rexymcp.toml"))?,
            };
            let (inside, rule) = config_for_sandbox(&given)?;
            (text, model_rule) = (Some(inside), Some(rule));
        }
        let config_file = match &text {
            Some(text) => {
                let file = own_config(&place);
                write_private(&file, text)
                    .map_err(|e| format!("cannot write {}: {e}", file.display()))?;
                file
            }
            None => theirs,
        };

        // Whatever an earlier dispatch left is on the branch, one commit on
        // from where the phase began.
        let goes_on = base.is_some_and(|base| base != start);
        let guidance = goes_on.then(|| guidance(last_gates(state), sent_back(state)));
        Ok(Ready {
            place,
            repo_config,
            phase_id,
            start,
            home,
            model,
            program,
            config_file,
            model_rule,
            doc,
            guidance,
        })
    }
}

/// The model entry the executor runs on, or `None` when the config names none.
pub(super) fn executor_model(config: &Config) -> Result<Option<ModelEntry>, String> {
    let Some(name) = &config.factory.roles.executor_model else {
        return Ok(None);
    };
    match config.models.get(name) {
        Some(entry) if entry.resolve_api_key().trim().is_empty() => Err(format!(
            "[models.{name}], which the executor uses, has no API key"
        )),
        Some(entry) => Ok(Some(entry.clone())),
        None => Err(format!(
            "[factory.roles] executor_model is {name}, but there is no [models.{name}]"
        )),
    }
}

/// Starts the run and polls it to its end. It is stopped when its cost passes
/// `left`.
async fn drive(link: &dyn ExecutorLink, site: &Site, ready: &Ready, left: Option<f64>) -> Ran {
    let mut usage = None;
    let gone = Ran::infra;
    let root = match site {
        Site::Host => &ready.place.worktree,
        Site::Sandbox(_, serving) => &serving.root,
    };
    let (tool, arguments) = ready.start_call(root);
    let started = link.call(tool, object(&arguments)).await;
    let run_id = match started {
        Ok(answer) => match answer.get("run_id").and_then(Value::as_str) {
            Some(id) => json!({"run_id": id}),
            None => return gone("rexyMCP gave no run id".to_string(), usage),
        },
        Err(e) => return gone(e.message, usage),
    };
    let mut failures = 0;
    let mut stopped: Option<(Instant, DispatchStatus)> = None;
    let (mut log_size, mut progress) = (None, Instant::now());
    loop {
        let polled = link.call("get_run_status", object(&run_id)).await;
        let read = match site {
            Site::Host => {
                let worktree = ready.place.worktree.clone();
                blocking(move || read_log(&worktree)).await.ok().flatten()
            }
            Site::Sandbox(sandbox, _) => sandbox.executor_log().await,
        };
        if let Some((size, totals)) = read {
            if log_size != Some(size) {
                (log_size, progress) = (Some(size), Instant::now());
            }
            usage = totals.or(usage);
        }
        let poll = match polled {
            Ok(answer) => {
                failures = 0;
                read_poll(&answer)
            }
            Err(e) => {
                failures += 1;
                if e.lost || failures >= POLL_FAILURES {
                    Poll::Gone(e.message)
                } else {
                    Poll::Running
                }
            }
        };
        match poll {
            Poll::Done(result) => {
                return Ran {
                    end: run_end(&result, stopped.map(|(_, status)| status)),
                    result: Some(result),
                    usage,
                };
            }
            Poll::Gone(why) => return gone(why, usage),
            Poll::Running => {}
        }
        match stopped {
            Some((at, status)) if at.elapsed() >= STOP_WAIT => {
                // rexyMCP does not look at a stop while a gate runs. Closing
                // the connection ends both.
                return Ran {
                    end: RunEnd::Ended(status),
                    result: Some(json!({
                        "status": status,
                        "stopped_by_driver": stop_reason(status),
                    })),
                    usage,
                };
            }
            Some(_) => {}
            None => {
                let over = left.is_some_and(|left| price(ready, usage.as_ref()) > left);
                let status = if over {
                    DispatchStatus::BudgetExceeded
                } else if progress.elapsed() >= PROGRESS_WAIT {
                    DispatchStatus::HardFail
                } else {
                    tokio::time::sleep(POLL_PAUSE).await;
                    continue;
                };
                log::warn!(
                    "stopping step {}: {}",
                    ready.place.step,
                    stop_reason(status)
                );
                // One that cannot be told is ended by the closed connection.
                stopped = Some((Instant::now(), status));
                if let Err(e) = link.call("stop_phase", object(&run_id)).await {
                    log::warn!("the executor was not told to stop: {}", e.message);
                }
            }
        }
        tokio::time::sleep(POLL_PAUSE).await;
    }
}

/// Why the driver stopped a run that is to end as `status`.
fn stop_reason(status: DispatchStatus) -> String {
    match status {
        DispatchStatus::BudgetExceeded => "the run passed its cost cap".to_string(),
        _ => format!(
            "nothing new in the executor's log for {} minutes: a command, most likely one of \
             the gates, does not end",
            PROGRESS_WAIT.as_secs() / 60
        ),
    }
}

fn object(value: &Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn price(ready: &Ready, usage: Option<&TokenBreakdown>) -> f64 {
    let pricing = ready.model.as_ref().and_then(ModelEntry::pricing);
    match (usage, pricing) {
        (Some(usage), Some(pricing)) => compute_cost(usage, &pricing).total_cost_usd,
        _ => 0.0,
    }
}

/// The outcome of a dispatch, whose work is on the branch afterwards. Only
/// what cannot be committed is undone.
fn end_dispatch(ready: &Ready, ran: &Ran, packed: Option<Result<Packed, String>>) -> OutcomeResult {
    let place = &ready.place;
    forget_key(place);
    if let Err(e) = std::fs::remove_dir_all(&ready.home) {
        log::warn!("cannot remove {}: {e}", ready.home.display());
    }
    let dir = match open_dir(place) {
        Ok(dir) => dir,
        Err(e) => return not_put_back(place, &ready.start, &e),
    };
    if let Some(result) = &ran.result
        && let Err(e) = dir.write_executor(result)
    {
        log::warn!("the executor's result is not kept: {e}");
    }
    let outcome = match &ran.end {
        RunEnd::Ended(status) => OutcomeResult::Dispatched { status: *status },
        RunEnd::Infra(why) => step_outcome(&StepEnd::Infra(why.clone()), None),
    };
    let taken = match packed {
        None => Ok(()),
        Some(packed) => packed.and_then(|packed| take_in(place, &dir, &packed, &ready.start)),
    };
    let committed = taken
        .and_then(|()| set_log_aside(&place.worktree, &dir))
        .and_then(|()| commit_work(ready, &dir, &ran.end));
    match committed {
        Ok(None) => outcome,
        Ok(Some((gate, detail))) => proposed(outcome, gate, &detail, &ready.start),
        Err(e) => {
            let dropped = blocked(&format!("the executor's work cannot be kept: {e}"));
            put_back(place, &dir, &ready.start, dropped)
        }
    }
}

/// Puts what came out of the sandbox where a step on the host has it: the log
/// in the step's directory, the work in the worktree. Once the work is there,
/// a path in the worktree can lead anywhere, so nothing is written through one.
fn take_in(place: &Place, dir: &StepDir, packed: &Packed, start: &str) -> Result<(), String> {
    let sessions = free_log_dir(dir)?.join("sessions");
    std::fs::create_dir_all(&sessions)
        .and_then(|()| std::fs::rename(&packed.log, sessions.join("session.jsonl")))
        .map_err(|e| format!("the executor's log: {e}"))?;
    let tree = StepTree::open(&place.repo, &place.worktree, dir)?;
    let taken = tree.take(&packed.bundle, start);
    if let Err(e) = std::fs::remove_file(&packed.bundle) {
        log::warn!("cannot remove {}: {e}", packed.bundle.display());
    }
    taken?;
    // The pack leaves it out, but a bundle can be made to have one.
    let own = place.worktree.join(REXY_DIR);
    let removed = match own.symlink_metadata() {
        Err(_) => Ok(()),
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(&own),
        Ok(_) => std::fs::remove_file(&own),
    };
    removed.map_err(|e| format!("cannot remove {}: {e}", own.display()))
}

/// Where the next log of rexyMCP is kept in the step's directory.
fn free_log_dir(dir: &StepDir) -> Result<PathBuf, String> {
    (1..)
        .map(|n| dir.path().join(format!("rexymcp-{n}")))
        .find(|to| to.symlink_metadata().is_err())
        .ok_or_else(|| "no name is free for rexyMCP's log".to_string())
}

/// Commits what the executor left and gives the files it changed.
fn commit_work(
    ready: &Ready,
    dir: &StepDir,
    end: &RunEnd,
) -> Result<Option<(ParkGate, String)>, String> {
    let place = &ready.place;
    let word = match end {
        RunEnd::Ended(DispatchStatus::Complete) => "feat",
        _ => "wip",
    };
    let message = format!("{word}: phase {}", ready.phase_id);
    let tree = StepTree::open(&place.repo, &place.worktree, dir)?;
    tree.commit(&place.branch, &ready.start, &message)?;
    let changed = tree.changed_files(&ready.start)?;
    let brings_none = |path: &str| tree.is_first_without_dependency(&ready.start, path);
    let config = &ready.repo_config;
    Ok(diffcheck::check_work(
        StepKind::Dispatch,
        &changed,
        config,
        brings_none,
    ))
}

/// Moves rexyMCP's directory out of the worktree into the step's, so that its
/// log is kept and never committed.
pub(super) fn set_log_aside(worktree: &Path, dir: &StepDir) -> Result<(), String> {
    let from = worktree.join(REXY_DIR);
    if from.symlink_metadata().is_err() {
        return Ok(());
    }
    let to = free_log_dir(dir)?;
    // Not a rename: the two can be on different file systems.
    let mut mv = Command::new("mv");
    mv.args(["-T", "--"]).arg(&from).arg(&to);
    let out = crate::process::bounded_output_with(&mut mv, Duration::from_secs(120))
        .map_err(|e| format!("cannot move {}: {e}", from.display()))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "cannot move {}: {}",
        from.display(),
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// The size of the newest session log in the worktree, and the run's token
/// totals so far.
fn read_log(worktree: &Path) -> Option<(u64, Option<TokenBreakdown>)> {
    let newest = std::fs::read_dir(worktree.join(REXY_DIR).join("sessions"))
        .ok()?
        .flatten()
        .filter_map(|entry| {
            // Not through a link, and never a pipe, which would block.
            let meta = entry.metadata().ok().filter(|m| m.is_file())?;
            Some((meta.modified().ok()?, entry.path()))
        })
        .max()?
        .1;
    let mut log = std::fs::File::open(newest).ok()?;
    let len = log.metadata().ok()?.len();
    log.seek(SeekFrom::Start(len.saturating_sub(LOG_TAIL)))
        .ok()?;
    let mut tail = Vec::new();
    log.take(LOG_TAIL).read_to_end(&mut tail).ok()?;
    Some((len, last_usage(&String::from_utf8_lossy(&tail))))
}

/// Where the executor's own configuration is, which can hold a key.
fn own_config(place: &Place) -> PathBuf {
    let steps = place.run_dir.join("steps");
    steps.join(&place.step).join("rexymcp.toml")
}

/// Removes the step's configuration file, on whatever way the step ends.
pub(super) fn forget_key(place: &Place) {
    let config = own_config(place);
    match std::fs::remove_file(&config) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => {
            log::error!(
                "cannot remove {}, which can hold a key: {e}",
                config.display()
            );
        }
        _ => {}
    }
}

/// Writes a file only its owner can read, in place of an earlier one.
fn write_private(path: &Path, text: &str) -> io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(text.as_bytes())
}

/// The program `name` on the `PATH` of `env`.
pub(super) fn find_program(name: &str, env: &[(String, String)]) -> Option<PathBuf> {
    let (_, path) = env.iter().find(|(key, _)| key == "PATH")?;
    std::env::split_paths(path)
        .map(|dir| dir.join(name))
        .find(|file| {
            file.metadata()
                .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
}
