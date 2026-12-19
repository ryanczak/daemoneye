//! `apply_sandbox_fit`'s executor arm (M49 09b3): bind a fit whose draft
//! passed its trial in this session. Reads the draft, plans the apply
//! (`crate::config::fit_apply`), always asks through the one approval gate
//! panel naming every write and grant, then commits all-or-nothing
//! (`fit_apply_commit`) and reloads the config. A draft that has not
//! passed, or that changed since it passed, is refused with no prompt.

use super::*;
use crate::ai::filter::mask_sensitive;
use crate::config::fit_apply::{ApplyInputs, plan_apply};
use crate::config::fit_drafts::{FitTarget, read_draft};
use crate::daemon::executor::client::ToolClient;
use crate::daemon::executor::dispatch_fit::FitPaths;
use crate::daemon::executor::fit_apply_commit::{ApplyPaths, ApplyTarget, commit_apply};
use crate::daemon::session::SessionStore;
use crate::scheduler::{ActionOn, ScheduleStore};
use std::path::PathBuf;

/// The call's own arguments.
pub(super) struct ApplyCall<'a> {
    pub call_id: &'a str,
    pub target: &'a str,
}

/// The environment the route arm hands in.
pub(super) struct ApplyEnv<'a> {
    pub is_ghost: bool,
    pub session_id: Option<&'a str>,
    pub sessions: &'a SessionStore,
    pub schedule_store: &'a ScheduleStore,
    pub paths: &'a FitPaths,
    /// Whether a person can answer the fit gate this turn.
    pub human: bool,
}

/// One step of the tool, in order: refuse the ghosts and the sessionless,
/// resolve the target, read the draft, require the pass record, plan,
/// ask always, commit, log, report.
pub(super) async fn apply_sandbox_fit<C: ToolClient>(
    call: ApplyCall<'_>,
    env: ApplyEnv<'_>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome> {
    if env.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: apply_sandbox_fit is not available in a Ghost Shell; fitting a sandbox is \
             the user's."
                .to_string(),
        ));
    }
    let Some(sid) = env.session_id else {
        return Ok(ToolCallOutcome::Result(
            "Error: apply_sandbox_fit needs a chat session.".to_string(),
        ));
    };
    let target = match FitTarget::parse(call.target) {
        Ok(t) => t,
        Err(e) => return Ok(ToolCallOutcome::Result(format!("Error: {e}"))),
    };
    let resolved = match resolve_apply_target(&target, env.schedule_store, &env.paths.runbooks) {
        Ok(r) => r,
        Err(text) => return Ok(ToolCallOutcome::Result(text)),
    };
    let draft = match read_draft(&env.paths.drafts, &target) {
        Ok(d) => d,
        Err(_) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: no draft for {target}; run trial_sandbox first."
            )));
        }
    };
    let passed = with_sessions(env.sessions, |store| {
        store
            .get(sid)
            .and_then(|e| e.fit_passed.get(call.target))
            .cloned()
    });
    let expected = (draft.kit_yaml.clone(), draft.profile_toml.clone());
    if passed.as_ref() != Some(&expected) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: the draft for {target} has not passed a trial in this session (fit: \
             works or fit: works once bound (<service>)); trial it, then apply."
        )));
    }
    let unproven_line = unproven_sentence(&with_sessions(env.sessions, |store| {
        store
            .get(sid)
            .and_then(|e| e.fit_unbound.get(call.target))
            .cloned()
            .unwrap_or_default()
    }));

    let texts = match read_current_texts(&resolved, &draft, env.paths) {
        Ok(t) => t,
        Err(text) => return Ok(ToolCallOutcome::Result(text)),
    };
    let plan = match plan_apply(&ApplyInputs {
        draft: &draft,
        config_path: &env.paths.config,
        config_text: &texts.config,
        kits_dir: &env.paths.kits,
        existing_kit: texts.existing_kit.as_deref(),
        credentials_text: texts.credentials.as_deref(),
        runbook_text: texts.runbook.as_deref(),
    }) {
        Ok(p) => p,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: {}; nothing was written.",
                mask_sensitive(&e)
            )));
        }
    };

    let mut lines: Vec<String> = plan.lines.iter().map(|l| mask_sensitive(l)).collect();
    if let Some(line) = &unproven_line {
        lines.push(mask_sensitive(line));
    }
    {
        use crate::daemon::executor::knowledge::artifact_gate;

        let mut gate = artifact_gate::gate_call(
            artifact_gate::Asker {
                id: call.call_id,
                session_id: env.session_id,
                human: env.human,
            },
            "apply_sandbox_fit",
            crate::daemon::approval::gate::Gate::Fit,
            &target.to_string(),
            "Apply sandbox fit",
            &target.to_string(),
            target.to_string(),
        );
        gate.lines = lines;
        if let Err(outcome) = artifact_gate::ask(&gate, env.sessions, client).await? {
            return Ok(outcome);
        }
    }

    let written = match commit_apply(
        &plan,
        &ApplyPaths {
            config_path: &env.paths.config,
            config_text: &texts.config,
            credentials_path: &binding_path(env.paths),
        },
        &apply_target(&resolved, env.schedule_store),
    ) {
        Ok(w) => w,
        Err(e) => return Ok(ToolCallOutcome::Result(format!("Error: {e}"))),
    };

    crate::daemon::utils::log_event(
        "fit_apply",
        serde_json::json!({
            "session": sid,
            "target": target.to_string(),
            "profile": plan.profile,
            "bindings": plan.bindings.len(),
        }),
    );

    let mut text = format!(
        "Applied the fit for {target} as sandbox profile {}.\n",
        plan.profile
    );
    for line in &written {
        text.push_str(&format!("wrote: {}\n", mask_sensitive(line)));
    }
    for line in &plan.lines {
        if line.starts_with("note:") {
            text.push_str(&format!("{}\n", mask_sensitive(line)));
        }
    }
    if let Some(line) = &unproven_line {
        text.push_str(line);
        text.push('\n');
    }
    text.push_str(&super::dispatch_config::format_edit_reload_report());
    Ok(ToolCallOutcome::Result(text))
}

/// The panel and result sentence for a `works once bound` apply: the
/// services the trial left unbound, and the run that proves the
/// credential. `None` for a fully proven (`fit: works`) apply.
fn unproven_sentence(unbound: &[String]) -> Option<String> {
    (!unbound.is_empty()).then(|| {
        format!(
            "The credential for {} is unproven: the trial ran before its sbx binding existed. \
             The first run after this apply proves it.",
            unbound.join(", ")
        )
    })
}

/// What step 4 resolved: the script a job runs (checked in the schedule
/// store), or the runbook file's path and text.
enum ResolvedTarget {
    /// The job's id and its script's name.
    Job {
        id: String,
    },
    Runbook {
        path: PathBuf,
        text: String,
    },
}

/// Step 4: a `job:<id>` must be in the schedule store and run a script —
/// the same sentences `trial_sandbox` uses; a `runbook:<name>` must be a
/// file in the runbooks directory.
fn resolve_apply_target(
    target: &FitTarget,
    schedule_store: &ScheduleStore,
    runbooks: &std::path::Path,
) -> Result<ResolvedTarget, String> {
    match target {
        FitTarget::Job(id) => {
            let job = schedule_store
                .list()
                .into_iter()
                .find(|j| j.id == *id)
                .ok_or_else(|| format!("Error: no scheduled job {id}."))?;
            let ActionOn::Script(_name) = &job.action else {
                return Err(format!(
                    "Error: job {id} runs {}; only a script job can be fitted.",
                    job.action.describe()
                ));
            };
            Ok(ResolvedTarget::Job { id: id.clone() })
        }
        FitTarget::Runbook(name) => {
            let path = runbooks.join(format!("{name}.md"));
            let text = std::fs::read_to_string(&path)
                .map_err(|_| format!("Error: no runbook {name} in {}.", runbooks.display()))?;
            Ok(ResolvedTarget::Runbook { path, text })
        }
    }
}

/// The current texts step 7 reads.
struct CurrentTexts {
    config: String,
    existing_kit: Option<String>,
    credentials: Option<String>,
    runbook: Option<String>,
}

/// Step 7: the config text (a missing file is empty), the existing kit,
/// the sbx binding file and the runbook text. Any other read error is
/// refused with the path named.
fn read_current_texts(
    resolved: &ResolvedTarget,
    draft: &crate::config::fit_drafts::FitDraft,
    paths: &FitPaths,
) -> Result<CurrentTexts, String> {
    let config = match std::fs::read_to_string(&paths.config) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => {
            return Err(format!(
                "Error: reading {}: {e}; nothing was written.",
                paths.config.display()
            ));
        }
    };
    let kit_path = paths.kits.join(&draft.name).join("kit.yaml");
    let existing_kit = match std::fs::read_to_string(&kit_path) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(format!(
                "Error: reading {}: {e}; nothing was written.",
                kit_path.display()
            ));
        }
    };
    let binding = binding_path(paths);
    let credentials = match std::fs::read_to_string(&binding) {
        Ok(text) => Some(text),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            return Err(format!(
                "Error: reading {}: {e}; nothing was written.",
                binding.display()
            ));
        }
    };
    let runbook = match resolved {
        ResolvedTarget::Job { .. } => None,
        ResolvedTarget::Runbook { text, .. } => Some(text.clone()),
    };
    Ok(CurrentTexts {
        config,
        existing_kit,
        credentials,
        runbook,
    })
}

/// The sbx credential binding file: `<home>/.config/sbx/credentials.yaml`.
fn binding_path(paths: &FitPaths) -> PathBuf {
    paths.home.join(".config/sbx/credentials.yaml")
}

/// The `ApplyTarget` the commit takes, from what step 4 resolved.
fn apply_target<'a>(
    resolved: &'a ResolvedTarget,
    schedule_store: &'a ScheduleStore,
) -> ApplyTarget<'a> {
    match resolved {
        ResolvedTarget::Job { id } => ApplyTarget::Job {
            store: schedule_store,
            id,
        },
        ResolvedTarget::Runbook { path, .. } => ApplyTarget::Runbook { path },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::executor::client::StreamClient;
    use crate::daemon::executor::dispatch_fit::TrialCall;
    use crate::daemon::executor::dispatch_fit::TrialEnv;
    use crate::daemon::executor::dispatch_fit::trial_sandbox;
    use crate::daemon::executor::ghost_sandbox::test_support;
    use crate::daemon::session::SessionEntry;
    use crate::ipc::Request;
    use crate::scheduler::{ScheduleKind, ScheduledJob};

    /// The kit of a fit_apply-shaped draft: a network allow for
    /// `api.github.com` and one `credential@1` for service `github`
    /// injecting into `api.github.com` — no secret value anywhere.
    const KIT_YAML: &str = r#"schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/credential@1
    config:
      service: github
      apiKey:
        inject:
          - domain: api.github.com
  - type: com.docker.sandbox/network-policy@2
    config:
      runtime:
        allow: [api.github.com]
  - type: com.docker.sandbox/volume@1
    config:
      tmpfs: true
"#;

    fn frames(out: &[u8]) -> Vec<Response> {
        String::from_utf8_lossy(out)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str(l).expect("a Response frame"))
            .collect()
    }

    /// A `FitPaths` whose paths all sit under one temp dir, with
    /// `config.toml` written. Never `from_config()`: no test touches the
    /// real `HOME` or a real `sbx`.
    fn fit_paths() -> (tempfile::TempDir, FitPaths) {
        let tmp = tempfile::tempdir().expect("tempdir");
        let scripts = tmp.path().join("scripts");
        std::fs::create_dir_all(&scripts).expect("scripts dir");
        std::fs::write(
            scripts.join("check.sh"),
            "#!/bin/sh\ncurl https://api.github.com\n",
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
        _home: crate::TestHomeGuard,
        _dir: tempfile::TempDir,
        _tmp: tempfile::TempDir,
        paths: FitPaths,
        sessions: SessionStore,
        schedule_store: ScheduleStore,
        job_id: String,
        run: crate::shell::SbxRunner,
        canned: test_support::CannedRuns,
        ghost: super::super::fit_trial_ghost::TrialGhostRunner,
        sandboxes: super::super::ghost_sandbox::SandboxState,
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
        let (run, _calls, canned) = test_support::fake();
        let ghost_calls: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>> =
            std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let ghost: super::super::fit_trial_ghost::TrialGhostRunner = {
            let ghost_calls = ghost_calls.clone();
            std::sync::Arc::new(
                move |start: super::super::fit_trial_ghost::TrialGhostStart| {
                    ghost_calls
                        .lock()
                        .expect("ghost calls")
                        .push((start.runbook, start.sandbox));
                    futures_util::FutureExt::boxed(async {
                        super::super::fit_trial_ghost::TrialGhostOutcome {
                            completed: true,
                            final_text: "checked the disk".to_string(),
                            ..Default::default()
                        }
                    })
                },
            )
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
            canned,
            ghost,
            sandboxes: super::super::ghost_sandbox::SandboxState::default(),
        }
    }

    impl Fixture {
        fn profile_toml(&self) -> String {
            format!(
                "network = {{ proxy = {{}} }}\nmixins = [\"fit-job-{}\"]\n",
                self.job_id.to_lowercase()
            )
        }

        fn target(&self) -> String {
            format!("job:{}", self.job_id)
        }

        /// A working trial whose create stderr says the credential was
        /// never injected: `fit: works once bound (<service>)`.
        fn push_full_trial_unbound(&self) {
            self.canned
                .lock()
                .expect("canned")
                .push(test_support::ok_run(include_str!(
                    "../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"
                )));
            test_support::push_ready(&self.canned);
            let mut q = self.canned.lock().expect("canned");
            q.push(test_support::run(
                Some(0),
                "",
                "WARN: credential not sent: no binding authorizes this service\n\
                 Note: no binding authorizes livefit — the credential was not injected. \
                 Create a binding (re-run interactively, or edit \
                 ~/.config/sbx/credentials.yaml) to use it.\n",
            ));
            q.push(test_support::ok_run(""));
            q.push(test_support::run(Some(1), "ok\n", ""));
            q.push(test_support::ok_run("hook done\n"));
            q.push(test_support::ok_run(r#"{"allowed": [], "blocked": []}"#));
            q.push(test_support::ok_run(""));
        }

        /// A working trial: validation, preflight, create, stage, run,
        /// startup log, egress, teardown — `fit: works`.
        fn push_full_trial(&self) {
            self.canned
                .lock()
                .expect("canned")
                .push(test_support::ok_run(include_str!(
                    "../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"
                )));
            test_support::push_ready(&self.canned);
            let mut q = self.canned.lock().expect("canned");
            q.push(test_support::ok_run(""));
            q.push(test_support::ok_run(""));
            q.push(test_support::run(Some(0), "ok\n", ""));
            q.push(test_support::ok_run("hook done\n"));
            q.push(test_support::ok_run(r#"{"allowed": [], "blocked": []}"#));
            q.push(test_support::ok_run(""));
        }

        fn write_draft_now(&self) {
            crate::config::fit_drafts::write_draft(
                &self.paths.drafts,
                &crate::config::fit_drafts::FitTarget::parse(&self.target()).expect("target"),
                KIT_YAML,
                &self.profile_toml(),
            )
            .expect("draft written");
        }

        /// Mark the current draft as the one that passed.
        fn mark_passed(&self, profile: &str) {
            with_sessions(&self.sessions, |store| {
                let entry = store.get_mut("chat-1").expect("session");
                entry
                    .fit_passed
                    .insert(self.target(), (KIT_YAML.to_string(), profile.to_string()));
            });
        }

        /// Run `apply_sandbox_fit`, reading `reply_line` as the user's reply.
        async fn run_apply(&self, call_id: &str, reply_line: Vec<u8>) -> (String, Vec<Response>) {
            self.run_apply_human(call_id, reply_line, true).await
        }

        /// The same, with the turn's `human` set by the test.
        async fn run_apply_human(
            &self,
            call_id: &str,
            reply_line: Vec<u8>,
            human: bool,
        ) -> (String, Vec<Response>) {
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(reply_line));
            let mut out: Vec<u8> = Vec::new();
            let mut client = StreamClient::new(&mut out, &mut reader);
            let result = apply_sandbox_fit(
                ApplyCall {
                    call_id,
                    target: &self.target(),
                },
                ApplyEnv {
                    is_ghost: false,
                    session_id: Some("chat-1"),
                    sessions: &self.sessions,
                    schedule_store: &self.schedule_store,
                    paths: &self.paths,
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

        fn reply(id: &str, approved: bool) -> Vec<u8> {
            Self::gate_reply(id, approved)
        }

        /// The reply line a trial reads: an `ApprovalResponse` for `id`.
        fn reply_trial(id: &str, approved: bool) -> Vec<u8> {
            Self::gate_reply(id, approved)
        }

        fn gate_reply(id: &str, approved: bool) -> Vec<u8> {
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

        fn job_sandbox(&self) -> crate::scheduler::JobSandbox {
            self.schedule_store
                .list()
                .into_iter()
                .find(|j| j.id == self.job_id)
                .expect("job")
                .sandbox
        }

        fn binding_path(&self) -> std::path::PathBuf {
            self.paths.home.join(".config/sbx/credentials.yaml")
        }
    }

    #[tokio::test]
    async fn apply_refuses_a_ghost_a_missing_draft_and_an_untried_one() {
        // The ghost: no frame, nothing written.
        let fx = fixture();
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let outcome = apply_sandbox_fit(
            ApplyCall {
                call_id: "c1",
                target: &fx.target(),
            },
            ApplyEnv {
                is_ghost: true,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                paths: &fx.paths,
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
        assert!(text.contains("Ghost Shell"), "{text}");
        assert!(out.is_empty(), "no frame: {out:?}");
        assert!(
            !fx.paths
                .kits
                .join(format!("fit-job-{}", fx.job_id))
                .exists(),
            "nothing written"
        );
        assert_eq!(
            std::fs::read_to_string(&fx.paths.config).expect("config"),
            "[sandbox]\nenabled = true\n",
            "the config is unchanged"
        );

        // No draft written.
        let (text, sent) = fx.run_apply("c1", Vec::new()).await;
        assert!(text.starts_with("Error:"), "{text}");
        assert!(text.contains("no draft"), "{text}");
        assert!(sent.is_empty(), "no frame: {sent:?}");

        // A draft, but nothing has passed a trial.
        fx.write_draft_now();
        let (text, sent) = fx.run_apply("c1", Vec::new()).await;
        assert!(text.starts_with("Error:"), "{text}");
        assert!(text.contains("has not passed a trial"), "{text}");
        assert!(sent.is_empty(), "no frame: {sent:?}");
        assert!(
            !fx.paths
                .kits
                .join(format!("fit-job-{}", fx.job_id))
                .exists(),
            "no kit directory was written"
        );
        assert_eq!(
            std::fs::read_to_string(&fx.paths.config).expect("config"),
            "[sandbox]\nenabled = true\n",
            "the config is unchanged"
        );
    }

    #[tokio::test]
    async fn a_changed_draft_must_pass_again() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed("network = { proxy = {} }\nmixins = [\"old-one\"]\n");
        let (text, sent) = fx.run_apply("c1", Vec::new()).await;
        assert!(text.contains("has not passed a trial"), "{text}");
        assert!(sent.is_empty(), "no frame: {sent:?}");
    }

    #[tokio::test]
    async fn apply_writes_a_passed_job_fit_after_asking() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        let (text, sent) = fx.run_apply("c1", Fixture::reply("c1", true)).await;
        let prompts: Vec<&Response> = sent
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
            .collect();
        assert_eq!(prompts.len(), 1, "exactly one ApprovalPrompt: {sent:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            unreachable!("filtered above");
        };
        let lines = &frame.lines;
        assert_eq!(frame.gate, "fit");
        assert_eq!(frame.tool, "apply_sandbox_fit");
        assert_eq!(frame.where_label.as_deref(), Some(fx.target().as_str()));
        assert_eq!(frame.session_offer, None, "the fit gate is not grantable");
        assert!(
            lines
                .iter()
                .any(|l| l.contains("sbx credential binding: github may be sent to api.github.com")),
            "the panel names the credential grant: {lines:?}"
        );
        assert!(
            lines.iter().any(|l| l.starts_with("job ")),
            "the panel names the job: {lines:?}"
        );
        assert!(
            text.contains(&format!(
                "Applied the fit for job:{} as sandbox profile fit-job-{}",
                fx.job_id, fx.job_id
            )),
            "{text}"
        );
        assert!(text.contains("wrote: kit:"), "{text}");
        assert!(text.contains("sbx secret set github"), "{text}");

        let kit = fx
            .paths
            .kits
            .join(format!("fit-job-{}", fx.job_id))
            .join("kit.yaml");
        assert!(kit.is_file(), "the kit was written: {}", kit.display());
        let binding = std::fs::read_to_string(fx.binding_path()).expect("binding read");
        assert!(binding.contains("\"github\""), "{binding}");
        let config = std::fs::read_to_string(&fx.paths.config).expect("config read");
        assert!(
            config.contains(&format!("fit-job-{}", fx.job_id)),
            "{config}"
        );
        assert_eq!(
            fx.job_sandbox(),
            crate::scheduler::JobSandbox::Profile(format!("fit-job-{}", fx.job_id)),
            "the job is bound to the profile"
        );
    }

    #[tokio::test]
    async fn a_declined_apply_writes_nothing() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        let (text, _sent) = fx.run_apply("c1", Fixture::reply("c1", false)).await;
        assert!(
            text.contains("Error: apply_sandbox_fit was denied by the user."),
            "{text}"
        );
        assert!(
            !fx.paths
                .kits
                .join(format!("fit-job-{}", fx.job_id))
                .exists(),
            "no kit was written"
        );
        assert!(!fx.binding_path().exists(), "no binding file was written");
        assert_eq!(
            std::fs::read_to_string(&fx.paths.config).expect("config"),
            "[sandbox]\nenabled = true\n",
            "the config is unchanged"
        );
        assert_eq!(
            fx.job_sandbox(),
            crate::scheduler::JobSandbox::Inherit,
            "the job is still unbound"
        );
    }

    #[tokio::test]
    async fn apply_binds_a_runbook_fit_to_its_profile_key() {
        let fx = fixture();
        std::fs::write(
            fx.paths.runbooks.join("disk-check.md"),
            "---\ntags: [disk]\n---\n# Disk\n",
        )
        .expect("runbook written");
        let no_credential_kit = KIT_YAML
            .replacen(
                "  - type: com.docker.sandbox/credential@1\n    config:\n      service: \
                 github\n      apiKey:\n        inject:\n          - domain: api.github.com\n",
                "",
                1,
            )
            .replacen("allow: [api.github.com]", "allow: [api.example.com]", 1);
        let profile = "network = { proxy = {} }\nmixins = [\"fit-rb-disk-check\"]\n";
        crate::config::fit_drafts::write_draft(
            &fx.paths.drafts,
            &crate::config::fit_drafts::FitTarget::Runbook("disk-check".into()),
            &no_credential_kit,
            profile,
        )
        .expect("draft written");
        with_sessions(&fx.sessions, |store| {
            let entry = store.get_mut("chat-1").expect("session");
            entry.fit_passed.insert(
                "runbook:disk-check".to_string(),
                (no_credential_kit.clone(), profile.to_string()),
            );
        });
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(Fixture::reply("c1", true)));
        let mut out: Vec<u8> = Vec::new();
        let mut client = StreamClient::new(&mut out, &mut reader);
        let result = apply_sandbox_fit(
            ApplyCall {
                call_id: "c1",
                target: "runbook:disk-check",
            },
            ApplyEnv {
                is_ghost: false,
                session_id: Some("chat-1"),
                sessions: &fx.sessions,
                schedule_store: &fx.schedule_store,
                paths: &fx.paths,
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = result else {
            panic!("expected a Result");
        };
        assert!(text.contains("wrote: runbook:"), "{text}");
        let runbook =
            std::fs::read_to_string(fx.paths.runbooks.join("disk-check.md")).expect("runbook");
        assert!(runbook.contains("profile: fit-rb-disk-check"), "{runbook}");
        assert!(
            !fx.binding_path().exists(),
            "no binding file for no credential"
        );
    }

    #[tokio::test]
    async fn a_working_trial_records_the_draft_as_passed() {
        let fx = fixture();
        fx.push_full_trial();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::enabled_sbx();
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(Fixture::reply_trial("c1", true)));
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
                ghost: Some(&fx.ghost),
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(text.contains("fit: works"), "{text}");
        let recorded = with_sessions(&fx.sessions, |store| {
            store
                .get("chat-1")
                .and_then(|e| e.fit_passed.get(&target))
                .cloned()
        });
        assert_eq!(
            recorded,
            Some((KIT_YAML.to_string(), profile.clone())),
            "the passing draft is recorded"
        );

        // A blocked second trial removes the entry.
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
            q.push(test_support::ok_run(""));
            q.push(test_support::run(
                Some(0),
                "ok\n",
                "curl: command not found\n",
            ));
            q.push(test_support::ok_run("hook done\n"));
            q.push(test_support::ok_run(""));
            q.push(test_support::ok_run(""));
        }
        let text: String;
        {
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
            let mut out: Vec<u8> = Vec::new();
            let mut client = StreamClient::new(&mut out, &mut reader);
            let outcome = trial_sandbox(
                TrialCall {
                    call_id: "c2",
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
                    ghost: Some(&fx.ghost),
                    human: true,
                },
                &mut client,
            )
            .await
            .expect("Ok");
            let ToolCallOutcome::Result(inner) = outcome else {
                panic!("expected a Result");
            };
            text = inner;
        }
        assert!(text.contains("fit: not yet"), "{text}");
        let recorded = with_sessions(&fx.sessions, |store| {
            store
                .get("chat-1")
                .and_then(|e| e.fit_passed.get(&target))
                .cloned()
        });
        assert_eq!(recorded, None, "a failed trial clears the record");
    }

    #[tokio::test]
    async fn a_works_once_bound_trial_records_the_draft_and_its_unbound_services() {
        let fx = fixture();
        fx.push_full_trial_unbound();
        let target = fx.target();
        let profile = fx.profile_toml();
        let cfg = test_support::enabled_sbx();
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(Fixture::reply_trial("c1", true)));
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
                ghost: Some(&fx.ghost),
                human: true,
            },
            &mut client,
        )
        .await
        .expect("Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected a Result");
        };
        assert!(
            text.contains("fit: works once bound (livefit)"),
            "the trial names the new verdict: {text}"
        );
        let recorded = with_sessions(&fx.sessions, |store| {
            let entry = store.get("chat-1").expect("session");
            (
                entry.fit_passed.get(&target).cloned(),
                entry.fit_unbound.get(&target).cloned(),
            )
        });
        assert_eq!(
            recorded.0,
            Some((KIT_YAML.to_string(), profile)),
            "the works-once-bound draft is recorded as passed"
        );
        assert_eq!(
            recorded.1,
            Some(vec!["livefit".to_string()]),
            "the unbound service is kept for the apply"
        );
    }

    #[tokio::test]
    async fn apply_says_the_credential_is_unproven_after_a_works_once_bound_trial() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        with_sessions(&fx.sessions, |store| {
            store
                .get_mut("chat-1")
                .expect("session")
                .fit_unbound
                .insert(fx.target(), vec!["livefit".to_string()]);
        });
        let (text, sent) = fx.run_apply("c1", Fixture::reply("c1", true)).await;
        assert!(
            text.contains("Applied the fit"),
            "the apply is approved: {text}"
        );
        let prompts: Vec<&Response> = sent
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
            .collect();
        assert_eq!(prompts.len(), 1, "exactly one ApprovalPrompt: {sent:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            unreachable!("filtered above");
        };
        let lines = &frame.lines;
        let panel = lines.join("\n");
        assert!(
            panel.contains("unproven") && panel.contains("livefit"),
            "the panel says the credential is unproven: {panel}"
        );
        assert!(
            text.contains("unproven") && text.contains("livefit"),
            "the result says the credential is unproven: {text}"
        );
    }

    // ── The fit gate (M51 05d2)

    /// An apply whose draft passed asks the fit gate: one frame, gate
    /// `fit`, tool `apply_sandbox_fit`, the plan's masked lines and no
    /// session offer. A `Deny` answer writes nothing.
    #[tokio::test]
    async fn an_apply_asks_the_fit_gate() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        let (text, sent) = fx.run_apply("c1", Fixture::reply("c1", false)).await;
        let prompts: Vec<&Response> = sent
            .iter()
            .filter(|f| matches!(f, Response::ApprovalPrompt { .. }))
            .collect();
        assert_eq!(prompts.len(), 1, "exactly one ApprovalPrompt: {sent:?}");
        let Response::ApprovalPrompt(frame) = prompts[0] else {
            unreachable!("filtered above");
        };
        assert_eq!(frame.gate, "fit");
        assert_eq!(frame.tool, "apply_sandbox_fit");
        assert_eq!(frame.where_label.as_deref(), Some(fx.target().as_str()));
        assert_eq!(frame.title, "Apply sandbox fit");
        assert_eq!(frame.session_offer, None, "the fit gate is not grantable");
        assert!(
            !frame.lines.is_empty(),
            "the panel names the plan: {:?}",
            frame.lines
        );
        assert!(
            text.contains("Error: apply_sandbox_fit was denied by the user."),
            "{text}"
        );
        assert!(
            !fx.paths
                .kits
                .join(format!("fit-job-{}", fx.job_id))
                .exists(),
            "a deny writes no kit"
        );
        assert!(!fx.binding_path().exists(), "a deny writes no binding");
    }

    /// An unattended apply is refused by the fit gate: no frame is sent and
    /// nothing is written.
    #[tokio::test]
    async fn an_unattended_apply_refuses() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                fit: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let (text, sent) = fx
            .run_apply_human("c1", Fixture::reply("c1", true), false)
            .await;
        assert!(text.contains("/approvals"), "{text}");
        assert!(
            !sent
                .iter()
                .any(|f| matches!(f, Response::ApprovalPrompt { .. })),
            "no frame reaches an unattended turn: {sent:?}"
        );
        assert!(
            !fx.paths
                .kits
                .join(format!("fit-job-{}", fx.job_id))
                .exists(),
            "a refusal writes no kit"
        );
        assert!(!fx.binding_path().exists(), "a refusal writes no binding");
        assert_eq!(
            fx.job_sandbox(),
            crate::scheduler::JobSandbox::Inherit,
            "the job is still unbound"
        );
    }

    /// YOLO approves a fit apply with no frame: the fit gate is not a floor
    /// gate, so `yolo: true` allows it.
    #[tokio::test]
    async fn yolo_approves_a_fit_apply() {
        let fx = fixture();
        fx.write_draft_now();
        fx.mark_passed(&fx.profile_toml());
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                yolo: true,
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let (text, sent) = fx.run_apply("c1", Vec::new()).await;
        assert!(
            !sent
                .iter()
                .any(|f| matches!(f, Response::ApprovalPrompt { .. })),
            "YOLO sends no frame: {sent:?}"
        );
        assert!(text.contains("Applied the fit"), "{text}");
    }
}
