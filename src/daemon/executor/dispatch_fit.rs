//! `trial_sandbox`'s executor arm (M49 07b2): write the draft, check it,
//! ask the user on the target's first trial of the session, then run
//! phase 07a's trial in a throwaway sandbox and return the rendered
//! report. Ghosts are refused; a runbook target runs its ghost in the
//! trial sandbox (08b2); the per-target trial cap bounds the loop.

use super::*;
use crate::ai::filter::mask_sensitive;
use crate::config::SandboxConfig;
use crate::config::fit_drafts::{DraftSeverity, FitTarget, check_draft, write_draft};
use crate::daemon::executor::client::ToolClient;
use crate::daemon::executor::sbx_trial::{
    FitVerdict, RunbookTrialInput, TrialInput, run_runbook_trial, run_trial,
};
use crate::daemon::session::SessionStore;
use crate::scheduler::{ActionOn, ScheduleStore};
use crate::shell::SbxRunner;
use std::path::PathBuf;

/// Trials one fit target may run in one session before the tool refuses.
pub(super) const TRIAL_CAP_PER_TARGET: u32 = 10;

/// The paths a trial reads and writes, taken from the running config
/// in production and pointed under a temp dir in tests.
pub(super) struct FitPaths {
    pub drafts: PathBuf,
    pub kits: PathBuf,
    pub scripts: PathBuf,
    pub runbooks: PathBuf,
    pub home: PathBuf,
    /// The config file an apply edits (`crate::config::config_path()`).
    pub config: PathBuf,
}

impl FitPaths {
    pub(super) fn from_config() -> Self {
        Self {
            drafts: crate::config::fit_drafts_dir(),
            kits: crate::config::kits_dir(),
            scripts: crate::config::scripts_dir(),
            runbooks: crate::config::runbooks_dir(),
            home: crate::daemon::executor::sbx_lifecycle::mount_home(),
            config: crate::config::config_path(),
        }
    }
}

/// The call's own arguments.
pub(super) struct TrialCall<'a> {
    pub call_id: &'a str,
    pub target: &'a str,
    pub kit_yaml: &'a str,
    pub profile_toml: &'a str,
}

/// The environment the route arm hands in.
pub(super) struct TrialEnv<'a> {
    pub is_ghost: bool,
    pub session_id: Option<&'a str>,
    pub sessions: &'a SessionStore,
    pub schedule_store: &'a ScheduleStore,
    pub run: &'a SbxRunner,
    pub cfg: &'a SandboxConfig,
    pub paths: &'a FitPaths,
    /// The daemon's sandbox state, for the startup-sweep gate wait.
    pub sandboxes: &'a super::ghost_sandbox::SandboxState,
    /// The daemon's trial-ghost runner, which a runbook trial needs;
    /// `None` outside a running daemon.
    pub ghost: Option<&'a super::fit_trial_ghost::TrialGhostRunner>,
    /// Whether a person can answer the fit gate this turn.
    pub human: bool,
}

/// The trial's startup-sweep gate wait, under the turn's keepalive: the
/// chat client gives up after 90 s of silence, so the wait must not be
/// silent. `Ok(Some(reason))` is the operator-facing refusal, ready to
/// return as the tool result; a failed keepalive send propagates.
async fn wait_startup_gate<C: ToolClient>(
    env: &TrialEnv<'_>,
    client: &mut C,
) -> anyhow::Result<Option<String>> {
    let gate = env
        .sandboxes
        .wait_for_startup_sweep(super::ghost_sandbox::STARTUP_SWEEP_WAIT);
    super::client::with_keepalive_client(client, gate)
        .await
        .map(|gate| gate.err())
}

/// One step of the tool, in order: refuse the ghosts and the non-jobs,
/// check the draft, ask once per target, run the trial, report.
pub(super) async fn trial_sandbox<C: ToolClient>(
    call: TrialCall<'_>,
    env: TrialEnv<'_>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome> {
    if env.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: trial_sandbox is not available in a Ghost Shell; fitting a sandbox is the \
             user's."
                .to_string(),
        ));
    }
    let Some(sid) = env.session_id else {
        return Ok(ToolCallOutcome::Result(
            "Error: trial_sandbox needs a chat session.".to_string(),
        ));
    };
    if !env.cfg.enabled {
        return Ok(ToolCallOutcome::Result(
            "Error: the sandbox is disabled ([sandbox] enabled = false); a trial needs it."
                .to_string(),
        ));
    }
    if let Some(reason) = wait_startup_gate(&env, client).await? {
        return Ok(ToolCallOutcome::Result(format!("Error: {reason}")));
    }
    let target = match FitTarget::parse(call.target) {
        Ok(t) => t,
        Err(e) => return Ok(ToolCallOutcome::Result(format!("Error: {e}"))),
    };
    let kind = match resolve_target(
        &target,
        env.schedule_store,
        &env.paths.scripts,
        &env.paths.runbooks,
        env.ghost,
    ) {
        Ok(k) => k,
        Err(text) => return Ok(ToolCallOutcome::Result(text)),
    };

    let count = with_sessions(env.sessions, |store| {
        store
            .get(sid)
            .and_then(|e| e.fit_trials.get(call.target))
            .copied()
            .unwrap_or(0)
    });
    if count >= TRIAL_CAP_PER_TARGET {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: {target} has had {TRIAL_CAP_PER_TARGET} trials in this session, the cap; no \
             trial ran."
        )));
    }

    let draft = match write_draft(&env.paths.drafts, &target, call.kit_yaml, call.profile_toml) {
        Ok(d) => d,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: the draft was not written: {e}"
            )));
        }
    };
    let problems = check_draft(&draft, &env.paths.home);
    if problems.iter().any(|p| p.severity == DraftSeverity::Error) {
        let mut text = String::from("Error: the draft has problems; no trial ran.\n");
        for p in &problems {
            text.push_str(&format!("problem: {}\n", p.message));
        }
        return Ok(ToolCallOutcome::Result(mask_sensitive(&text)));
    }

    let n = count + 1;
    if count == 0
        && let Err(outcome) = ask_once(call.call_id, &target, &draft, &env, client).await?
    {
        return Ok(outcome);
    }
    with_sessions(env.sessions, |store| {
        if let Some(entry) = store.get_mut(sid) {
            *entry.fit_trials.entry(call.target.to_string()).or_insert(0) += 1;
        }
    });

    let trial_id = uuid::Uuid::new_v4().simple().to_string()[..12].to_string();
    let report = match &kind {
        TrialKind::Job(script_name) => {
            let script_path = env.paths.scripts.join(script_name);
            run_trial(
                env.run,
                env.cfg,
                env.sandboxes,
                &TrialInput {
                    draft: &draft,
                    trial_id: &trial_id,
                    script_name,
                    host_path: &script_path.to_string_lossy(),
                    kits_dir: &env.paths.kits,
                    home: &env.paths.home,
                },
            )
            .await
        }
        TrialKind::Runbook { name, ghost } => {
            run_runbook_trial(
                env.run,
                env.cfg,
                env.sandboxes,
                &RunbookTrialInput {
                    draft: &draft,
                    trial_id: &trial_id,
                    runbook: name,
                    kits_dir: &env.paths.kits,
                    home: &env.paths.home,
                },
                ghost,
            )
            .await
        }
    };

    Ok(run_logged(
        env.sessions,
        sid,
        &target,
        call.target,
        n,
        &draft,
        report,
    ))
}

/// Log the trial's event, record its verdict in the session, and render the
/// answer. Split from `trial_sandbox` so the function stays under its cap.
fn run_logged(
    sessions: &SessionStore,
    sid: &str,
    target: &FitTarget,
    target_str: &str,
    n: u32,
    draft: &crate::config::fit_drafts::FitDraft,
    report: crate::daemon::executor::sbx_trial::TrialReport,
) -> ToolCallOutcome {
    crate::daemon::utils::log_event(
        "fit_trial",
        serde_json::json!({
            "session": sid,
            "target": target.to_string(),
            "sandbox": report.sandbox,
            "exit_code": report.exit_code,
            "timed_out": report.timed_out,
            "refused": report.refused.is_some(),
            "blocked": report.blocked.len(),
            "fit_works": report.fit_works(),
            "verdict": match report.verdict() {
                crate::daemon::executor::sbx_trial::FitVerdict::Works => "works",
                crate::daemon::executor::sbx_trial::FitVerdict::WorksOnceBound(_) => {
                    "works_once_bound"
                }
                crate::daemon::executor::sbx_trial::FitVerdict::NotYet => "not_yet",
            },
            "unbound": report.unbound_services(),
            "needs": report.needs.len(),
        }),
    );

    record_verdict(sessions, sid, target_str, draft, report.verdict());

    ToolCallOutcome::Result(mask_sensitive(&format!(
        "Trial {n} of {TRIAL_CAP_PER_TARGET} for {target} (draft {draft_name}).\n{}",
        report.render(),
        draft_name = draft.name,
    )))
}

/// What a trial's verdict leaves in the session (M49 09b3, 10e0): the
/// draft a `works` or `works once bound` trial ran is recorded as the
/// one `apply_sandbox_fit` may apply, and a `works once bound` trial's
/// unbound services are kept so the apply can say the credential is
/// unproven. Any other verdict removes both.
fn record_verdict(
    sessions: &SessionStore,
    sid: &str,
    target: &str,
    draft: &crate::config::fit_drafts::FitDraft,
    verdict: FitVerdict,
) {
    let services = match &verdict {
        FitVerdict::Works | FitVerdict::NotYet => Vec::new(),
        FitVerdict::WorksOnceBound(s) => s.clone(),
    };
    with_sessions(sessions, |store| {
        let Some(entry) = store.get_mut(sid) else {
            return;
        };
        match &verdict {
            FitVerdict::Works | FitVerdict::WorksOnceBound(_) => {
                entry.fit_passed.insert(
                    target.to_string(),
                    (draft.kit_yaml.clone(), draft.profile_toml.clone()),
                );
            }
            FitVerdict::NotYet => {
                entry.fit_passed.remove(target);
            }
        }
        if services.is_empty() {
            entry.fit_unbound.remove(target);
        } else {
            entry.fit_unbound.insert(target.to_string(), services);
        }
    });
}

/// Steps 4–6: what a trial runs. A `job:<id>` must name a scheduled
/// script job whose script exists on disk; a `runbook:<name>` must be a
/// file in the runbooks directory and the daemon must have installed the
/// trial-ghost runner. Each refusal is a full sentence.
fn resolve_target(
    target: &FitTarget,
    schedule_store: &ScheduleStore,
    scripts: &std::path::Path,
    runbooks: &std::path::Path,
    ghost: Option<&super::fit_trial_ghost::TrialGhostRunner>,
) -> Result<TrialKind, String> {
    match target {
        FitTarget::Job(id) => {
            let job = schedule_store
                .list()
                .into_iter()
                .find(|j| j.id == *id)
                .ok_or_else(|| format!("Error: no scheduled job {id}."))?;
            let ActionOn::Script(name) = &job.action else {
                return Err(format!(
                    "Error: job {id} runs {}; only a script job can be trialled.",
                    job.action.describe()
                ));
            };
            if name.contains('/') || !scripts.join(name).is_file() {
                return Err(format!(
                    "Error: script {name} not found in {}.",
                    scripts.display()
                ));
            }
            Ok(TrialKind::Job(name.clone()))
        }
        FitTarget::Runbook(name) => {
            if !runbooks.join(format!("{name}.md")).is_file() {
                return Err(format!(
                    "Error: no runbook {name} in {}.",
                    runbooks.display()
                ));
            }
            let Some(ghost) = ghost else {
                return Err(
                    "Error: a runbook trial needs the running daemon; no trial ran.".to_string(),
                );
            };
            Ok(TrialKind::Runbook {
                name: name.clone(),
                ghost: ghost.clone(),
            })
        }
    }
}

/// What `resolve_target` resolved: the script a job trial stages and runs,
/// or the runbook a runbook trial's ghost carries out, with the runner to
/// start that ghost.
enum TrialKind {
    Job(String),
    Runbook {
        name: String,
        ghost: super::fit_trial_ghost::TrialGhostRunner,
    },
}

/// Step 10: the target's first trial of the session asks the fit gate,
/// naming the draft's masked grants. `Ok(Ok(()))` is an approval;
/// `Ok(Err(outcome))` is a denial, a config deny or an unattended refusal,
/// and the caller returns that outcome, runs nothing and counts no trial.
async fn ask_once<C: ToolClient>(
    call_id: &str,
    target: &FitTarget,
    draft: &crate::config::fit_drafts::FitDraft,
    env: &TrialEnv<'_>,
    client: &mut C,
) -> anyhow::Result<Result<(), ToolCallOutcome>> {
    use crate::daemon::executor::knowledge::artifact_gate;

    let lines: Vec<String> = crate::config::fit_grants::draft_grants(draft)
        .into_iter()
        .map(|g| mask_sensitive(&g))
        .collect();
    let mut call = artifact_gate::gate_call(
        artifact_gate::Asker {
            id: call_id,
            session_id: env.session_id,
            human: env.human,
        },
        "trial_sandbox",
        crate::daemon::approval::gate::Gate::Fit,
        &target.to_string(),
        "Trial sandbox fit",
        &target.to_string(),
        target.to_string(),
    );
    call.lines = lines;
    artifact_gate::ask(&call, env.sessions, client).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_later_working_trial_clears_a_stale_unbound_entry() {
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("chat-1".to_string(), SessionEntry::new_interactive());
        });
        let draft = crate::config::fit_drafts::FitDraft {
            target: crate::config::fit_drafts::FitTarget::Job("j1".to_string()),
            name: "fit-job-j1".to_string(),
            dir: std::path::PathBuf::from("/nonexistent"),
            kit_yaml: "kind: mixin\n".to_string(),
            profile_toml: "network = { proxy = {} }\n".to_string(),
        };
        let unbound = |sessions: &SessionStore| {
            with_sessions(sessions, |store| {
                store
                    .get("chat-1")
                    .expect("session")
                    .fit_unbound
                    .get("job:j1")
                    .cloned()
            })
        };
        record_verdict(
            &sessions,
            "chat-1",
            "job:j1",
            &draft,
            FitVerdict::WorksOnceBound(vec!["livefit".to_string()]),
        );
        assert_eq!(unbound(&sessions), Some(vec!["livefit".to_string()]));
        record_verdict(&sessions, "chat-1", "job:j1", &draft, FitVerdict::Works);
        assert_eq!(
            unbound(&sessions),
            None,
            "a later working trial (its binding now exists) clears the unproven mark"
        );
        let passed = with_sessions(&sessions, |store| {
            store
                .get("chat-1")
                .expect("session")
                .fit_passed
                .contains_key("job:j1")
        });
        assert!(passed, "the working draft stays passed");
    }
    use crate::daemon::executor::client::StreamClient;
    use crate::daemon::executor::ghost_sandbox::test_support;
    use crate::daemon::session::SessionEntry;
    use crate::ipc::Request;
    use crate::scheduler::{ScheduleKind, ScheduledJob};
    use std::sync::{Arc, Mutex};

    const KIT_YAML: &str = r#"schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/network-policy@2
    config:
      runtime:
        allow: [api.example.com]
  - type: com.docker.sandbox/volume@1
    config:
      tmpfs: true
"#;

    type Calls = Arc<Mutex<Vec<Vec<String>>>>;

    /// The shared fake: every argv recorded, runs off a FIFO queue.
    fn fake() -> (SbxRunner, Calls, test_support::CannedRuns) {
        test_support::fake()
    }

    fn verbs(calls: &Calls) -> Vec<String> {
        calls
            .lock()
            .expect("calls")
            .iter()
            .map(|argv| argv[0].clone())
            .collect()
    }

    /// Every frame the tool sent, parsed.
    fn frames(out: &[u8]) -> Vec<Response> {
        String::from_utf8_lossy(out)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response frame"))
            .collect()
    }

    /// The reply line the client reads: an `ApprovalResponse` for `id`.
    fn reply(id: &str, approved: bool) -> Vec<u8> {
        let answer = if approved {
            crate::ipc::ApprovalAnswer::Once
        } else {
            crate::ipc::ApprovalAnswer::Deny
        };
        let line = serde_json::to_string(&Request::ApprovalResponse {
            id: id.to_string(),
            answer,
        })
        .expect("reply serialises");
        format!("{line}\n").into_bytes()
    }

    /// A `FitPaths` whose paths all sit under one temp dir, with
    /// `scripts/check.sh` written and an empty `runbooks/`. Never
    /// `from_config()`: no test touches the real `HOME` or a real `sbx`.
    fn fit_paths() -> (tempfile::TempDir, FitPaths) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let scripts = tmp.path().join("scripts");
        std::fs::create_dir_all(&scripts).expect("scripts dir");
        std::fs::write(
            scripts.join("check.sh"),
            "#!/bin/sh\ncurl https://api.example.com\n",
        )
        .expect("check.sh");
        let runbooks = tmp.path().join("runbooks");
        std::fs::create_dir_all(&runbooks).expect("runbooks dir");
        let config = tmp.path().join("config.toml");
        std::fs::write(&config, "[sandbox]\nenabled = true\n").expect("config written");
        let paths = FitPaths {
            drafts: tmp.path().join("fit-drafts"),
            kits: tmp.path().join("kits"),
            scripts,
            runbooks,
            home: tmp.path().to_path_buf(),
            config,
        };
        (tmp, paths)
    }

    struct Fixture {
        sandboxes: super::ghost_sandbox::SandboxState,
        _home: crate::TestHomeGuard,
        _dir: tempfile::TempDir,
        _tmp: tempfile::TempDir,
        paths: FitPaths,
        sessions: SessionStore,
        schedule_store: ScheduleStore,
        job_id: String,
        run: SbxRunner,
        calls: Calls,
        canned: test_support::CannedRuns,
        ghost_calls: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
        ghost: super::fit_trial_ghost::TrialGhostRunner,
    }

    fn fixture() -> Fixture {
        let (_home, _dir) = crate::test_home();
        let (tmp, paths) = fit_paths();
        let schedule_store = ScheduleStore::new_empty();
        let job_id = schedule_store
            .add(ScheduledJob::new(
                "check".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Script("check.sh".to_string()),
                None,
            ))
            .expect("add job");
        let sessions = SessionStore::new();
        with_sessions(&sessions, |store| {
            store.insert("chat-1".to_string(), SessionEntry::new_interactive());
        });
        let (run, calls, canned) = fake();
        let ghost_calls: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ghost: super::fit_trial_ghost::TrialGhostRunner = {
            let ghost_calls = ghost_calls.clone();
            std::sync::Arc::new(move |start: super::fit_trial_ghost::TrialGhostStart| {
                ghost_calls
                    .lock()
                    .expect("ghost calls")
                    .push((start.runbook, start.sandbox));
                futures_util::FutureExt::boxed(async {
                    super::fit_trial_ghost::TrialGhostOutcome {
                        completed: true,
                        final_text: "checked the disk".to_string(),
                        needs: vec!["read_file /etc/app.conf".to_string()],
                        ..Default::default()
                    }
                })
            })
        };
        Fixture {
            _home,
            _dir,
            _tmp: tmp,
            paths,
            sessions,
            schedule_store,
            job_id,
            run,
            calls,
            canned,
            ghost_calls,
            ghost,
            sandboxes: super::ghost_sandbox::SandboxState::default(),
        }
    }

    impl Fixture {
        /// One full canned trial, in the exact order 07a's full-trial test
        /// uses: kit validate, push_ready, create, cp, exec (the script),
        /// exec (the startup log), policy log, rm.
        fn push_full_trial(&self) {
            self.canned
                .lock()
                .expect("canned")
                .push(test_support::ok_run(include_str!(
                    "../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"
                )));
            // `push_ready` takes the queue's lock itself: hold none here.
            test_support::push_ready(&self.canned);
            let mut q = self.canned.lock().expect("canned");
            q.push(test_support::ok_run(""));
            q.push(test_support::ok_run(""));
            q.push(test_support::run(Some(0), "ok\n", ""));
            q.push(test_support::ok_run("hook done\n"));
            q.push(test_support::ok_run(r#"{"allowed": [], "blocked": []}"#));
            q.push(test_support::ok_run(""));
        }

        fn profile_toml(&self) -> String {
            format!(
                "network = {{ proxy = {{}} }}\nmixins = [\"fit-job-{}\"]\n",
                self.job_id.to_lowercase()
            )
        }

        fn target(&self) -> String {
            format!("job:{}", self.job_id)
        }

        async fn run_call(&self, call_id: &str, reply_line: Vec<u8>) -> (String, Vec<Response>) {
            self.run_target_call(
                &self.target(),
                &self.profile_toml(),
                call_id,
                reply_line,
                true,
            )
            .await
        }

        async fn run_call_unattended(
            &self,
            call_id: &str,
            reply_line: Vec<u8>,
        ) -> (String, Vec<Response>) {
            self.run_target_call(
                &self.target(),
                &self.profile_toml(),
                call_id,
                reply_line,
                false,
            )
            .await
        }

        async fn run_target_call(
            &self,
            target: &str,
            profile_toml: &str,
            call_id: &str,
            reply_line: Vec<u8>,
            human: bool,
        ) -> (String, Vec<Response>) {
            let cfg = test_support::enabled_sbx();
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
            let mut out: Vec<u8> = Vec::new();
            let mut client = StreamClient::new(&mut out, &mut reader);
            let result = trial_sandbox(
                TrialCall {
                    call_id,
                    target,
                    kit_yaml: KIT_YAML,
                    profile_toml,
                },
                TrialEnv {
                    is_ghost: false,
                    session_id: Some("chat-1"),
                    sessions: &self.sessions,
                    schedule_store: &self.schedule_store,
                    run: &self.run,
                    cfg: &cfg,
                    paths: &self.paths,
                    sandboxes: &self.sandboxes,
                    ghost: Some(&self.ghost),
                    human,
                },
                &mut client,
            )
            .await;
            let text = match result {
                Ok(ToolCallOutcome::Result(text)) => text,
                Ok(other) => panic!("expected a Result, got {other:?}"),
                Err(e) => e.to_string(),
            };
            (text, frames(&out))
        }

        fn trial_count(&self) -> Option<u32> {
            self.trial_count_for(&self.target())
        }

        fn trial_count_for(&self, target: &str) -> Option<u32> {
            with_sessions(&self.sessions, |store| {
                store
                    .get("chat-1")
                    .and_then(|e| e.fit_trials.get(target))
                    .copied()
            })
        }
    }

    #[tokio::test]
    async fn trial_sandbox_refuses_a_ghost_without_a_trace() {
        let fx = fixture();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::enabled_sbx();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: &target,
                kit_yaml: KIT_YAML,
                profile_toml: &profile,
            },
            TrialEnv {
                is_ghost: true,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &cfg,
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.starts_with("Error:"), "{text}");
        assert!(fx.calls.lock().expect("calls").is_empty(), "no sbx call");
        assert!(!fx.paths.drafts.exists(), "nothing was written");
    }

    #[tokio::test]
    async fn trial_sandbox_refuses_a_disabled_sandbox_and_a_bad_target() {
        let fx = fixture();
        let profile = fx.profile_toml();
        let job_target = fx.target();
        let alert_id = fx
            .schedule_store
            .add(ScheduledJob::new(
                "alert".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Alert,
                None,
            ))
            .expect("add alert job");
        let cases: Vec<(crate::config::SandboxConfig, String, &str)> = vec![
            (
                test_support::sbx_config(false),
                job_target.clone(),
                "the sandbox is disabled",
            ),
            (
                test_support::enabled_sbx(),
                "runbook:x".to_string(),
                "no runbook x",
            ),
            (
                test_support::enabled_sbx(),
                "job:00000000-0000-0000-0000-00000000dead".to_string(),
                "no scheduled job",
            ),
            (
                test_support::enabled_sbx(),
                format!("job:{alert_id}"),
                "only a script job",
            ),
        ];
        for (cfg, target, needle) in cases {
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
            let mut out: Vec<u8> = Vec::new();
            let mut client = StreamClient::new(&mut out, &mut reader);
            let outcome = trial_sandbox(
                TrialCall {
                    call_id: "c1",
                    target: &target,
                    kit_yaml: KIT_YAML,
                    profile_toml: &profile,
                },
                TrialEnv {
                    is_ghost: false,
                    session_id: Some("chat-1"),
                    sessions: &fx.sessions,
                    schedule_store: &fx.schedule_store,
                    run: &fx.run,
                    cfg: &cfg,
                    paths: &fx.paths,
                    sandboxes: &fx.sandboxes,
                    ghost: None,
                    human: true,
                },
                &mut client,
            )
            .await
            .expect("Ok");
            let ToolCallOutcome::Result(text) = outcome else {
                panic!("expected a Result for {target}");
            };
            assert!(text.starts_with("Error:"), "{target}: {text}");
            assert!(text.contains(needle), "{target}: {text}");
            assert!(out.is_empty(), "no frame for {target}");
        }
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call in any refusal"
        );
    }

    #[tokio::test]
    async fn a_draft_with_problems_is_refused_without_asking() {
        let fx = fixture();
        let bad_profile = "network = { proxy = {} }\nmixins = [\"other\"]\n".to_string();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: &fx.target(),
                kit_yaml: KIT_YAML,
                profile_toml: &bad_profile,
            },
            TrialEnv {
                is_ghost: false,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &test_support::enabled_sbx(),
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("no trial ran"), "{text}");
        assert!(text.contains("problem:"), "{text}");
        assert!(out.is_empty(), "no frame sent: {out:?}");
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call ran"
        );
        assert_eq!(fx.trial_count(), None, "the count was not touched");
    }

    #[tokio::test]
    async fn the_first_trial_asks_and_a_later_one_does_not() {
        let fx = fixture();
        fx.push_full_trial();
        let (text, sent) = fx.run_call("c1", reply("c1", true)).await;
        assert!(
            text.contains(&format!("Trial 1 of 10 for job:{}", fx.job_id)),
            "{text}"
        );
        assert!(text.contains("Trial of job:"), "{text}");
        let prompts: Vec<&Response> = sent
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
            .collect();
        assert_eq!(prompts.len(), 1, "exactly one ApprovalPrompt: {sent:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            unreachable!("filtered above");
        };
        assert_eq!(frame.gate, "fit");
        assert_eq!(frame.tool, "trial_sandbox");
        assert_eq!(frame.where_label.as_deref(), Some(fx.target().as_str()));
        assert_eq!(frame.session_offer, None, "the fit gate is not grantable");
        assert!(
            frame.lines.iter().any(|g| g.contains("workload: shell")),
            "the panel names the draft's grants: {:?}",
            frame.lines
        );
        assert!(
            verbs(&fx.calls).contains(&"create".to_string())
                && verbs(&fx.calls).contains(&"rm".to_string()),
            "the trial ran: {:?}",
            verbs(&fx.calls)
        );

        fx.push_full_trial();
        let (text, sent) = fx.run_call("c2", Vec::new()).await;
        assert!(
            text.contains(&format!("Trial 2 of 10 for job:{}", fx.job_id)),
            "{text}"
        );
        assert!(
            !sent
                .iter()
                .any(|f| matches!(f, Response::ApprovalPrompt { .. })),
            "the second trial does not ask: {sent:?}"
        );
    }

    #[tokio::test]
    async fn a_declined_trial_runs_nothing_and_asks_next_time() {
        let fx = fixture();
        let (text, _sent) = fx.run_call("c1", reply("c1", false)).await;
        assert!(
            text.contains("Error: trial_sandbox was denied by the user."),
            "{text}"
        );
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call after a decline"
        );
        assert_eq!(fx.trial_count(), None, "a decline is not counted");

        fx.push_full_trial();
        let (_text, sent) = fx.run_call("c2", reply("c2", true)).await;
        assert!(
            sent.iter()
                .any(|f| matches!(f, Response::ApprovalPrompt { .. })),
            "the next call asks again: {sent:?}"
        );
    }

    #[tokio::test]
    async fn the_cap_refuses_a_target_at_ten_trials() {
        let fx = fixture();
        with_sessions(&fx.sessions, |store| {
            let entry = store.get_mut("chat-1").expect("session");
            entry.fit_trials.insert(fx.target(), TRIAL_CAP_PER_TARGET);
        });
        let (text, sent) = fx.run_call("c1", Vec::new()).await;
        assert!(text.contains("the cap"), "{text}");
        assert!(sent.is_empty(), "no frame: {sent:?}");
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call at the cap"
        );
    }

    /// The runbook target's profile: the kit mixin is `fit-rb-disk-check`.
    fn runbook_profile() -> String {
        "network = { proxy = {} }\nmixins = [\"fit-rb-disk-check\"]\n".to_string()
    }

    fn write_runbook(fx: &Fixture) {
        std::fs::write(fx.paths.runbooks.join("disk-check.md"), "# Disk check\n")
            .expect("write runbook");
    }

    #[tokio::test]
    async fn trial_sandbox_runs_a_runbook_trial_through_the_ghost_runner() {
        let fx = fixture();
        write_runbook(&fx);
        fx.canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(include_str!(
                "../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"
            )));
        test_support::push_ready(&fx.canned);
        {
            let mut q = fx.canned.lock().expect("canned");
            q.push(test_support::ok_run(""));
            q.push(test_support::ok_run("hook done\n"));
            q.push(test_support::ok_run(r#"{"allowed": [], "blocked": []}"#));
            q.push(test_support::ok_run(""));
        }

        let (text, sent) = fx
            .run_target_call(
                "runbook:disk-check",
                &runbook_profile(),
                "c1",
                reply("c1", true),
                true,
            )
            .await;
        assert!(
            text.contains("Trial 1 of 10 for runbook:disk-check"),
            "{text}"
        );
        assert!(
            text.contains("needs (refused in the trial): read_file /etc/app.conf"),
            "{text}"
        );
        assert!(text.contains("fit: not yet"), "{text}");

        let ghost_calls = fx.ghost_calls.lock().expect("ghost calls");
        assert_eq!(ghost_calls.len(), 1, "the ghost ran once: {ghost_calls:?}");
        assert_eq!(ghost_calls[0].0, "disk-check");
        assert!(
            ghost_calls[0].1.starts_with("de-fit-"),
            "sandbox: {}",
            ghost_calls[0].1
        );
        drop(ghost_calls);

        let verbs = verbs(&fx.calls);
        assert!(
            verbs.contains(&"create".to_string()) && verbs.contains(&"rm".to_string()),
            "verbs: {verbs:?}"
        );
        assert!(!verbs.contains(&"cp".to_string()), "verbs: {verbs:?}");

        assert_eq!(
            sent.iter()
                .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
                .count(),
            1,
            "exactly one ApprovalPrompt: {sent:?}"
        );
        assert_eq!(fx.trial_count_for("runbook:disk-check"), Some(1));
    }

    #[tokio::test]
    async fn a_runbook_trial_without_the_daemon_runner_is_refused() {
        let fx = fixture();
        write_runbook(&fx);
        let profile = runbook_profile();
        let cfg = test_support::enabled_sbx();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: "runbook:disk-check",
                kit_yaml: KIT_YAML,
                profile_toml: &profile,
            },
            TrialEnv {
                is_ghost: false,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &cfg,
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("needs the running daemon"), "{text}");
        assert!(out.is_empty(), "no frame: {out:?}");
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call ran"
        );
        assert!(
            !fx.paths.drafts.exists(),
            "no draft was written: {:?}",
            fx.paths.drafts
        );
        assert_eq!(fx.trial_count_for("runbook:disk-check"), None);
    }

    #[tokio::test]
    async fn a_job_trial_never_calls_the_ghost_runner() {
        let fx = fixture();
        fx.push_full_trial();
        let (text, _sent) = fx.run_call("c1", reply("c1", true)).await;
        assert!(text.contains("fit: works"), "{text}");
        assert!(
            fx.ghost_calls.lock().expect("ghost calls").is_empty(),
            "a job trial never starts a ghost"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_trial_waiting_on_the_gate_sends_keepalives() {
        let fx = fixture();
        fx.sandboxes.close_startup_gate();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::enabled_sbx();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: &target,
                kit_yaml: KIT_YAML,
                profile_toml: &profile,
            },
            TrialEnv {
                is_ghost: false,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &cfg,
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("startup sandbox sweep"), "{text}");
        let sent = frames(&out);
        assert!(
            sent.iter().any(|f| matches!(f, Response::KeepAlive)),
            "the gate wait keeps the connection alive: {sent:?}"
        );
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call on a refused trial"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_ghost_trial_does_not_wait_for_the_gate() {
        let fx = fixture();
        fx.sandboxes.close_startup_gate();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::enabled_sbx();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let t0 = tokio::time::Instant::now();
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: &target,
                kit_yaml: KIT_YAML,
                profile_toml: &profile,
            },
            TrialEnv {
                is_ghost: true,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &cfg,
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let elapsed = t0.elapsed();
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("Ghost Shell"), "{text}");
        assert!(out.is_empty(), "no frame, not even a keepalive: {out:?}");
        assert!(
            elapsed < std::time::Duration::from_secs(1),
            "the ghost refusal is instant, the gate was never waited on: {elapsed:?}"
        );
    }

    #[tokio::test]
    async fn a_disabled_sandbox_trial_does_not_wait_for_the_gate() {
        let fx = fixture();
        fx.sandboxes.close_startup_gate();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::sbx_config(false);
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = trial_sandbox(
            TrialCall {
                call_id: "c1",
                target: &target,
                kit_yaml: KIT_YAML,
                profile_toml: &profile,
            },
            TrialEnv {
                is_ghost: false,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                run: &fx.run,
                cfg: &cfg,
                paths: &fx.paths,
                sandboxes: &fx.sandboxes,
                ghost: None,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("the sandbox is disabled"), "{text}");
        assert!(out.is_empty(), "no frame, not even a keepalive: {out:?}");
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call on a refused trial"
        );
    }

    // ── The fit gate (M51 05d2)

    /// The first trial asks the fit gate: one frame, gate `fit`, tool
    /// `trial_sandbox`, the target as its where-label, the masked grants as
    /// its lines and no session offer. A `Deny` answer returns the gate's
    /// denied text, makes no sbx call and counts no trial.
    #[tokio::test]
    async fn a_first_trial_asks_the_fit_gate() {
        let fx = fixture();
        let (text, sent) = fx.run_call("c1", reply("c1", false)).await;
        let prompts: Vec<&Response> = sent
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
            .collect();
        assert_eq!(prompts.len(), 1, "exactly one ApprovalPrompt: {sent:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            unreachable!("filtered above");
        };
        assert_eq!(frame.gate, "fit");
        assert_eq!(frame.tool, "trial_sandbox");
        assert_eq!(frame.where_label.as_deref(), Some(fx.target().as_str()));
        assert_eq!(frame.title, "Trial sandbox fit");
        assert_eq!(frame.session_offer, None, "the fit gate is not grantable");
        assert!(
            frame.lines.iter().any(|l| l.contains("workload: shell")),
            "the panel names the masked grants: {:?}",
            frame.lines
        );
        assert!(
            text.contains("Error: trial_sandbox was denied by the user."),
            "{text}"
        );
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "a deny makes no sbx call"
        );
        assert_eq!(fx.trial_count(), None, "a deny counts no trial");
    }

    /// An unattended first trial is refused by the fit gate: no frame is
    /// sent and no sbx call is made.
    #[tokio::test]
    async fn an_unattended_first_trial_refuses() {
        let fx = fixture();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                fit: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let (text, sent) = fx.run_call_unattended("c1", reply("c1", true)).await;
        assert!(text.contains("/approvals"), "{text}");
        assert!(
            !sent
                .iter()
                .any(|f| matches!(f, Response::ApprovalPrompt { .. })),
            "no frame reaches an unattended turn: {sent:?}"
        );
        assert!(
            fx.calls.lock().expect("calls").is_empty(),
            "no sbx call on a refused trial"
        );
        assert_eq!(fx.trial_count(), None, "a refusal counts no trial");
    }
}
