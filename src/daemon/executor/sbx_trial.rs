//! The trial engine (M49 phase 07a): one throwaway `de-fit-*` sandbox built
//! from a fit draft, the target's script staged and run once inside it, the
//! kit's startup log and the egress log read, and the sandbox torn down on
//! every path. Trials are always local; a cloud draft is trialled locally
//! with a note. Phase 07b's `trial_sandbox` tool is the caller.

use crate::config::fit_drafts::FitDraft;
use crate::config::{SandboxConfig, SandboxProfile};
use crate::daemon::executor::fit_trial_ghost::{TrialGhostRunner, TrialGhostStart};
use crate::daemon::executor::ghost_sandbox::stage_script;
use crate::daemon::executor::sbx_fit::{DraftReport, validate_draft};
use crate::daemon::executor::sbx_lifecycle::{
    Teardown, create_with, preflight, read_egress, resolve_kit_ref, teardown_sandbox,
};
use crate::shell::SbxRunner;
use crate::shell::sbx::{self, SandboxKind};
use std::path::Path;

/// The bound the trial's script run gets.
pub const TRIAL_RUN_SECS: u64 = crate::shell::TRIAL_RUN_SECS;

/// Everything one trial needs: the draft to fit, the id that names the
/// sandbox, the script to stage and run, and where the kits and the drafts
/// live.
pub struct TrialInput<'a> {
    pub draft: &'a FitDraft,
    pub trial_id: &'a str,
    pub script_name: &'a str,
    pub host_path: &'a str,
    pub kits_dir: &'a Path,
    pub home: &'a Path,
}

/// The full answer about one trial: the report phase 07b's tool renders.
#[derive(Debug, Clone)]
pub struct TrialReport {
    pub target: String,
    pub sandbox: Option<String>,
    pub validation: DraftReport,
    pub refused: Option<String>,
    pub notes: Vec<String>,
    pub create_notes: Vec<String>,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
    pub startup_log: Option<String>,
    pub blocked: Vec<sbx::EgressEntry>,
    pub missing_commands: Vec<String>,
    pub missing_paths: Vec<String>,
    /// What a runbook trial's ghost was refused (M49 08b1): the calls it
    /// could not make inside the trial sandbox. Always empty for a script
    /// trial.
    pub needs: Vec<String>,
    pub teardown: Option<Teardown>,
}

/// How a trial answers the question "does this draft fit the target?".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FitVerdict {
    /// Exit 0, nothing blocked or missing, no needs, no unbound credential.
    Works,
    /// The trial was clean except that sbx's create reported the
    /// credential for the named services unbound: the credential was
    /// never exercised, so it stays unproven until the first run after
    /// the apply. Carries the service names in first-seen order.
    WorksOnceBound(Vec<String>),
    /// Anything else: revise the draft and trial again.
    NotYet,
}

impl TrialReport {
    /// A trial succeeded only when nothing refused it and the script
    /// exited 0.
    pub fn succeeded(&self) -> bool {
        self.refused.is_none() && self.exit_code == Some(0)
    }

    /// The fit verdict (M49 07b2, 10e0). A trial is *clean* when nothing
    /// refused or timed it out, its exit code is known, and sbx blocked
    /// no host and the script missed no command or path and no need was
    /// refused. sbx's proxy answers a blocked HTTPS request with a body
    /// and `curl -sS` exits 0, so the exit code alone can be true while
    /// the kit's allow list is wrong — the three empty lists are what
    /// make a draft fitted. A clean trial whose create notes say a
    /// service's credential was not injected is `WorksOnceBound`
    /// whatever its exit: the credential was never exercised, so even an
    /// exit of 0 proves nothing about it.
    pub fn verdict(&self) -> FitVerdict {
        let clean = self.refused.is_none()
            && !self.timed_out
            && self.exit_code.is_some()
            && self.blocked.is_empty()
            && self.missing_commands.is_empty()
            && self.missing_paths.is_empty()
            && self.needs.is_empty();
        let unbound = self.unbound_services();
        if clean && !unbound.is_empty() {
            FitVerdict::WorksOnceBound(unbound)
        } else if clean && self.succeeded() {
            FitVerdict::Works
        } else {
            FitVerdict::NotYet
        }
    }

    /// The fit verdict (M49 07b2): true only for a full `fit: works`. A
    /// `works once bound` draft is applied through its verdict, not
    /// through `fit_works`.
    pub fn fit_works(&self) -> bool {
        self.verdict() == FitVerdict::Works
    }

    /// The services sbx's create reported unbound: the lines that begin
    /// `Note: no binding authorizes ` name one service each (the
    /// `WARN:` variant does not — it says "this service"). The word just
    /// after that prefix, with a trailing sentence punctuation trimmed,
    /// deduplicated in first-seen order.
    pub fn unbound_services(&self) -> Vec<String> {
        const PREFIX: &str = "Note: no binding authorizes ";
        let mut out: Vec<String> = Vec::new();
        for line in &self.create_notes {
            let Some(rest) = line.trim().strip_prefix(PREFIX) else {
                continue;
            };
            let Some(word) = rest.split_whitespace().next() else {
                continue;
            };
            let word = word.trim_end_matches(['.', ',', ';', ':']);
            if !word.is_empty() && !out.iter().any(|s| s == word) {
                out.push(word.to_string());
            }
        }
        out
    }

    /// The operator-facing plain-text report.
    pub fn render(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("Trial of {}", self.target));
        if let Some(sandbox) = &self.sandbox {
            out.push_str(&format!(" in {sandbox}"));
        }
        out.push('\n');
        if let Some(refused) = &self.refused {
            out.push_str(&format!("result: not run — {refused}\n"));
        } else if self.timed_out {
            out.push_str(&format!("result: timed out after {TRIAL_RUN_SECS} s\n"));
        } else {
            out.push_str(&format!(
                "result: exit {}\n",
                self.exit_code.map_or("?".to_string(), |n| n.to_string())
            ));
        }
        out.push_str(&match self.verdict() {
            FitVerdict::Works => "fit: works\n".to_string(),
            FitVerdict::WorksOnceBound(services) => {
                format!("fit: works once bound ({})\n", services.join(", "))
            }
            FitVerdict::NotYet => "fit: not yet\n".to_string(),
        });
        if self.blocked.is_empty() {
            out.push_str("blocked hosts: none\n");
        } else {
            let list = self
                .blocked
                .iter()
                .map(|e| format!("{} ({})", e.host, e.count_since))
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("blocked hosts: {list}\n"));
        }
        if !self.missing_commands.is_empty() {
            out.push_str(&format!(
                "missing commands: {}\n",
                self.missing_commands.join(", ")
            ));
        }
        if !self.missing_paths.is_empty() {
            out.push_str(&format!(
                "missing paths: {}\n",
                self.missing_paths.join(", ")
            ));
        }
        if !self.needs.is_empty() {
            out.push_str(&format!(
                "needs (refused in the trial): {}\n",
                self.needs.join(", ")
            ));
        }
        for note in self.notes.iter().chain(self.create_notes.iter()) {
            out.push_str(&format!("note: {note}\n"));
        }
        match &self.teardown {
            Some(Teardown::Removed) => out.push_str("teardown: removed\n"),
            Some(Teardown::StoppedOnly { rm_error }) => {
                out.push_str(&format!("teardown: stopped only ({rm_error})\n"))
            }
            Some(Teardown::Failed { error }) => {
                out.push_str(&format!("teardown: failed ({error})\n"))
            }
            Some(Teardown::Kept) => out.push_str("teardown: kept\n"),
            None => {}
        }
        for problem in &self.validation.problems {
            out.push_str(&format!("problem: {}\n", problem.message));
        }
        match &self.validation.sbx {
            Some(sbx::KitValidation::Invalid { error }) => {
                out.push_str(&format!(
                    "sbx rejected the kit: {}\n",
                    sbx_error_line(error)
                ));
            }
            Some(sbx::KitValidation::Unchecked { reason }) => {
                out.push_str(&format!("sbx could not check the kit: {reason}\n"));
            }
            _ => {}
        }
        if !self.stdout.is_empty() {
            out.push_str(&format!("stdout:\n{}\n", self.stdout));
        }
        if !self.stderr.is_empty() {
            out.push_str(&format!("stderr:\n{}\n", self.stderr));
        }
        if let Some(log) = &self.startup_log {
            out.push_str(&format!("startup log:\n{log}\n"));
        }
        out
    }
}

/// The line of an sbx `kit validate` error that says what is wrong: the
/// last line holding `ERROR:` (a kit build's verdict follows a build log),
/// else the first non-empty line.
fn sbx_error_line(error: &str) -> &str {
    error
        .lines()
        .rev()
        .find(|l| l.contains("ERROR:"))
        .or_else(|| error.lines().find(|l| !l.trim().is_empty()))
        .unwrap_or(error)
        .trim()
}

/// The commands a trial's stderr names as missing: a line ending in
/// `: command not found` (bash) or `: not found` (sh) gives the word just
/// before that suffix. Duplicates are dropped, first-seen order kept.
pub fn missing_commands(stderr: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in stderr.lines() {
        let line = line.trim_end();
        let after = line
            .strip_suffix(": command not found")
            .or_else(|| line.strip_suffix(": not found"));
        let Some(rest) = after else { continue };
        if let Some(word) = rest.rsplit([' ', '\t']).find(|w| !w.is_empty())
            && !out.iter().any(|c| c == word)
        {
            out.push(word.to_string());
        }
    }
    out
}

/// The trial's stderr lines that name a missing host path, trimmed, at most
/// ten.
pub fn missing_paths(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        // bash says `No such file or directory`; dash (`/bin/sh`) says
        // `cannot open <path>: No such file`.
        .filter(|l| l.contains("No such file"))
        .map(str::trim)
        .take(10)
        .map(str::to_string)
        .collect()
}

/// Cut `text` to its last `max` bytes, on a char boundary.
pub(crate) fn tail(text: &str, max: usize) -> String {
    let bytes = text.as_bytes();
    if bytes.len() <= max {
        return text.to_string();
    }
    let mut start = bytes.len() - max;
    while start < bytes.len() && (bytes[start] & 0xC0) == 0x80 {
        start += 1;
    }
    String::from_utf8_lossy(&bytes[start..]).into_owned()
}

fn mask(text: &str) -> String {
    crate::ai::filter::mask_sensitive(text)
}

/// Run one trial: validate the draft, preflight sbx, create a
/// `de-fit-<trial_id>` sandbox from the draft's profile with the draft's
/// kit and the profile's other mixins, stage and run the script once, read
/// the kit startup log and the egress log, and tear the sandbox down on
/// every path after a create was attempted.
pub async fn run_trial(
    run: &SbxRunner,
    cfg: &SandboxConfig,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    input: &TrialInput<'_>,
) -> TrialReport {
    let prepared = match prepare(run, input.draft, input.trial_id, input.kits_dir, input.home).await
    {
        Err(report) => return *report,
        Ok(prepared) => prepared,
    };
    let mut report = match create(run, cfg, sandboxes, &prepared).await {
        Err(report) => return *report,
        Ok(report) => report,
    };
    if stage_and_exec(run, input, &prepared.name, &prepared.profile, &mut report).await {
        finish(run, &prepared.name, &mut report).await;
    }
    super::sbx_budget::forget_record(sandboxes, &prepared.name);
    report
}

/// `run_trial`'s preparation: everything up to the create. `Err` is the
/// finished refused report.
async fn prepare(
    run: &SbxRunner,
    draft: &FitDraft,
    trial_id: &str,
    kits_dir: &Path,
    home: &Path,
) -> Result<Prepared, Box<TrialReport>> {
    let target = draft.target.to_string();
    let validation = validate_draft(run, draft, home).await;
    let refused_only = |validation: DraftReport| TrialReport {
        target,
        sandbox: None,
        validation,
        refused: Some("the draft did not validate".to_string()),
        notes: Vec::new(),
        create_notes: Vec::new(),
        exit_code: None,
        timed_out: false,
        stdout: String::new(),
        stderr: String::new(),
        startup_log: None,
        blocked: Vec::new(),
        missing_commands: Vec::new(),
        missing_paths: Vec::new(),
        needs: Vec::new(),
        teardown: None,
    };
    if !validation.is_valid() {
        return Err(Box::new(refused_only(validation)));
    }
    if let Err(reason) = preflight(run).await {
        let mut report = refused_only(validation);
        report.refused = Some(sbx::describe_unavailable(&reason));
        return Err(Box::new(report));
    }
    // A validated draft's profile parses (P1); a failure here is refused,
    // never a panic.
    let mut profile: SandboxProfile = match toml::from_str(&draft.profile_toml) {
        Ok(profile) => profile,
        Err(e) => {
            let mut report = refused_only(validation);
            report.refused = Some(format!("profile.toml: {e}"));
            return Err(Box::new(report));
        }
    };
    let mut notes = Vec::new();
    if profile.cloud.is_some() {
        profile.cloud = None;
        notes
            .push("a cloud draft is trialled locally; its cloud settings are not used".to_string());
    }
    let name = sbx::sandbox_name(SandboxKind::Fit, trial_id);
    let workload = resolve_kit_ref(&profile.kit, kits_dir);
    let mut mixins = vec![resolve_kit_ref("daemoneye", kits_dir)];
    for mixin in &profile.mixins {
        if mixin == &draft.name {
            mixins.push(draft.kit_dir().to_string_lossy().to_string());
        } else {
            mixins.push(resolve_kit_ref(mixin, kits_dir));
        }
    }

    let mut report = refused_only(validation);
    report.refused = None;
    report.sandbox = Some(name.clone());
    report.notes = notes;
    Ok(Prepared {
        profile,
        name,
        workload,
        mixins,
        report,
    })
}

/// What `run_trial`'s preparation resolved and carries through the create
/// and the finish: the trial profile, the sandbox name, the workload and
/// mixin references, and the report so far.
struct Prepared {
    profile: SandboxProfile,
    name: String,
    workload: String,
    mixins: Vec<String>,
    report: TrialReport,
}

/// The create step (steps 1–2 of the trial's run): create the sandbox and
/// collect its notes. On an `Err` the report is finished refused, with the
/// teardown, and the caller returns at once.
async fn create(
    run: &SbxRunner,
    cfg: &SandboxConfig,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    prepared: &Prepared,
) -> Result<TrialReport, Box<TrialReport>> {
    let name = &prepared.name;
    let mut report = prepared.report.clone();
    let budget_gate = super::sbx_budget::budget_gate(sandboxes).await;
    if let Some(reason) = super::sbx_budget::create_refusal(
        cfg,
        name,
        &prepared.profile,
        super::sbx_budget::meminfo().as_deref(),
        &super::sbx_budget::running_memory(sandboxes),
    ) {
        drop(budget_gate);
        report.refused = Some(reason);
        report.teardown = Some(teardown_sandbox(run, name).await);
        return Err(Box::new(report));
    }
    let created = create_with(
        run,
        cfg,
        &prepared.profile,
        name,
        &prepared.workload,
        &prepared.mixins,
    )
    .await;
    if created.is_ok() && !crate::daemon::executor::sbx::is_cloud_sandbox(name) {
        super::sbx_budget::record_created(
            sandboxes,
            name,
            super::sbx_budget::create_memory(&cfg.limits.memory, &prepared.profile),
        );
    }
    // Released only after the record: the next create reads this one.
    drop(budget_gate);
    match created {
        Ok(created) => {
            report.create_notes = mask(&created.stderr)
                .lines()
                .filter(|l| {
                    let t = l.trim_start();
                    t.starts_with("WARN") || t.starts_with("Note") || t.starts_with("warning")
                })
                .map(str::to_string)
                .collect();
            Ok(report)
        }
        Err(e) => {
            report.refused = Some(mask(&e.to_string()));
            report.teardown = Some(teardown_sandbox(run, name).await);
            super::sbx_budget::forget_record(sandboxes, name);
            Err(Box::new(report))
        }
    }
}

/// The script step of a script trial: stage the script once and run it.
/// `false` when the stage failed: the report is refused and the sandbox
/// already torn down, so the caller must not run the finish step.
async fn stage_and_exec(
    run: &SbxRunner,
    input: &TrialInput<'_>,
    name: &str,
    profile: &SandboxProfile,
    report: &mut TrialReport,
) -> bool {
    if let Err(e) = stage_script(run, name, input.script_name, input.host_path).await {
        report.refused = Some(e);
        report.teardown = Some(teardown_sandbox(run, name).await);
        return false;
    }

    let script_cmd = sbx::staged_script_command(input.script_name, "");
    let executed = run(sbx::command_exec_args(
        name,
        &["bash", "-c", script_cmd.as_str()],
        &crate::shell::sbx::ExecOpts::from_profile(profile),
    ))
    .await;
    report.exit_code = executed.code;
    report.timed_out = executed.code.is_none();
    report.stdout = tail(&mask(&executed.stdout), 8192);
    report.stderr = tail(&mask(&executed.stderr), 8192);
    report.missing_commands = missing_commands(&report.stderr);
    report.missing_paths = missing_paths(&report.stderr);
    true
}

/// The finish step (steps 5–7 of the trial's run): read the kit startup
/// log, read the egress log and tear the sandbox down.
async fn finish(run: &SbxRunner, name: &str, report: &mut TrialReport) {
    let logged = run(sbx::exec_args(
        name,
        &["cat", "/var/log/sbx-kit-startup.log"],
    ))
    .await;
    if logged.code == Some(0) && !logged.stdout.trim().is_empty() {
        report.startup_log = Some(tail(&mask(&logged.stdout), 4096));
    }

    if let Some(audit) = read_egress(run, name).await {
        report.blocked = audit.blocked;
    }

    report.teardown = Some(teardown_sandbox(run, name).await);
}

/// The input of a runbook trial: the same draft, trial id, kits directory
/// and home a script trial takes, plus the runbook name the trial's ghost
/// carries out.
pub struct RunbookTrialInput<'a> {
    pub draft: &'a FitDraft,
    pub trial_id: &'a str,
    pub runbook: &'a str,
    pub kits_dir: &'a Path,
    pub home: &'a Path,
}

/// Run one trial of a `runbook:` target: the same preparation, create and
/// finish a script trial does, with the ghost step in place of staging and
/// running a script. The ghost runs in the trial sandbox through the
/// injected runner; its needs (the calls refused outside the sandbox) land
/// in the report. A refused prepare or create never starts the ghost.
pub async fn run_runbook_trial(
    run: &SbxRunner,
    cfg: &SandboxConfig,
    sandboxes: &crate::daemon::executor::ghost_sandbox::SandboxState,
    input: &RunbookTrialInput<'_>,
    ghost: &TrialGhostRunner,
) -> TrialReport {
    let prepared = match prepare(run, input.draft, input.trial_id, input.kits_dir, input.home).await
    {
        Err(report) => return *report,
        Ok(prepared) => prepared,
    };
    let mut report = match create(run, cfg, sandboxes, &prepared).await {
        Err(report) => return *report,
        Ok(report) => report,
    };
    let outcome = ghost(TrialGhostStart {
        runbook: input.runbook.to_string(),
        sandbox: prepared.name.clone(),
        exec: crate::shell::sbx::ExecOpts::from_profile(&prepared.profile),
        message: crate::daemon::executor::fit_trial_ghost::trial_message(input.runbook),
    })
    .await;
    report.exit_code = Some(if outcome.completed { 0 } else { 1 });
    report.stdout = tail(&mask(&outcome.final_text), 8192);
    report.stderr = outcome
        .error
        .as_deref()
        .map(|e| mask(e).to_string())
        .unwrap_or_default();
    report.needs = outcome.needs.iter().map(|n| mask(n).to_string()).collect();
    finish(run, &prepared.name, &mut report).await;
    super::sbx_budget::forget_record(sandboxes, &prepared.name);
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::fit_drafts::{FitTarget, write_draft};
    use crate::daemon::executor::fit_trial_ghost::TrialGhostOutcome;
    use crate::daemon::executor::ghost_sandbox::test_support::{self, fake};
    use crate::shell::VmRun;
    use crate::shell::sbx::EgressEntry;
    use futures_util::FutureExt;
    use std::path::PathBuf;
    use std::sync::{Arc, Mutex};

    /// The sandbox state the trial tests drive: one fresh state per test, so
    /// a test that sets a budget never moves another test's maps.
    fn sandboxes() -> crate::daemon::executor::ghost_sandbox::SandboxState {
        crate::daemon::executor::ghost_sandbox::SandboxState::default()
    }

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

    fn write_good_draft(root: &Path) -> FitDraft {
        let target = FitTarget::Runbook("Disk Check".into());
        write_draft(
            root,
            &target,
            KIT_YAML,
            "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\", \"other\"]\n",
        )
        .expect("write draft")
    }

    fn valid_json() -> VmRun {
        test_support::run(
            Some(0),
            include_str!("../../../tests/fixtures/sbx/v0.56.0/kit-validate-valid.json"),
            "",
        )
    }

    fn input<'a>(root: &'a Path, draft: &'a FitDraft, kits_dir: &'a Path) -> TrialInput<'a> {
        TrialInput {
            draft,
            trial_id: "t1",
            script_name: "trial.sh",
            host_path: "/h/trial.sh",
            kits_dir,
            home: root,
        }
    }

    fn write_kits(root: &Path) -> PathBuf {
        let kits_dir = root.join("kits");
        std::fs::create_dir_all(kits_dir.join("other")).expect("other kit dir");
        std::fs::write(kits_dir.join("other").join("kit.yaml"), "kind: mixin\n")
            .expect("other kit.yaml");
        kits_dir
    }

    fn verbs(calls: &Mutex<Vec<Vec<String>>>) -> Vec<String> {
        calls
            .lock()
            .expect("calls")
            .iter()
            .map(|argv| argv[0].clone())
            .collect()
    }

    #[test]
    fn stderr_names_missing_commands_and_paths() {
        let stderr = "bash: line 1: jq: command not found\n\
                      sh: 1: yq: not found\n\
                      bash: line 2: jq: command not found\n\
                      cat: /data/in.csv: No such file or directory\n";
        assert_eq!(missing_commands(stderr), vec!["jq", "yq"]);
        assert_eq!(
            missing_paths(stderr),
            vec!["cat: /data/in.csv: No such file or directory".to_string()]
        );
        let eleven = (1..=11)
            .map(|i| format!("tool {i}: No such file or directory\n"))
            .collect::<String>();
        assert_eq!(missing_paths(&eleven).len(), 10);
    }

    #[tokio::test]
    async fn a_trial_creates_stages_runs_reports_and_tears_down() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned.lock().expect("canned").push(test_support::run(
            Some(0),
            "",
            "Note: no binding authorizes svc — write one before apply",
        ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned.lock().expect("canned").push(test_support::run(
            Some(1),
            "out\n",
            "bash: line 1: jq: command not found\n",
        ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("hook done\n"));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(
                r#"{"allowed": [], "blocked": [{"sandbox_id": "de-fit-t1", "host": "api.example.com:443", "count": 2}]}"#,
            ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));

        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;

        assert_eq!(
            verbs(&calls),
            vec![
                "kit", "version", "daemon", "ls", "create", "cp", "exec", "exec", "policy", "rm"
            ]
        );
        let execs: Vec<Vec<String>> = calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|argv| argv[0] == "exec")
            .cloned()
            .collect();
        assert_eq!(
            execs,
            vec![
                vec!["exec", "de-fit-t1", "bash", "-c", "/de/scripts/trial.sh"],
                vec!["exec", "de-fit-t1", "cat", "/var/log/sbx-kit-startup.log"],
            ],
            "the first exec runs the staged script, the second reads the startup log"
        );
        assert_eq!(report.sandbox.as_deref(), Some("de-fit-t1"));
        assert_eq!(report.exit_code, Some(1));
        assert_eq!(report.missing_commands, vec!["jq"]);
        assert!(
            report
                .blocked
                .iter()
                .any(|e| e.host == "api.example.com:443" && e.count_since == 2)
        );
        assert!(
            report
                .create_notes
                .iter()
                .any(|n| n.starts_with("Note: no binding")),
        );
        assert_eq!(report.startup_log.as_deref(), Some("hook done\n"));
        assert_eq!(report.teardown, Some(Teardown::Removed));
        assert!(report.render().contains("result: exit 1"));
    }

    #[tokio::test]
    async fn a_trial_runs_the_script_with_the_drafts_exec_opts() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Runbook("Disk Check".into()),
            KIT_YAML,
            "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\", \"other\"]\n\
             user = \"root\"\nworkdir = \"/srv\"\n",
        )
        .expect("write draft");
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("")); // the create
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("")); // the script exec
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("")); // the startup log
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("")); // the policy log
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("")); // the rm

        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;

        assert!(report.refused.is_none(), "{:?}", report.refused);
        let profile: crate::config::SandboxProfile =
            toml::from_str(&draft.profile_toml).expect("a good draft's profile parses");
        let expected = sbx::command_exec_args(
            "de-fit-t1",
            &["bash", "-c", "/de/scripts/trial.sh"],
            &crate::shell::sbx::ExecOpts::from_profile(&profile),
        );
        let execs: Vec<Vec<String>> = calls
            .lock()
            .expect("calls")
            .iter()
            .filter(|argv| argv[0] == "exec")
            .cloned()
            .collect();
        assert_eq!(
            execs.first(),
            Some(&expected),
            "the script exec is the whole command_exec_args argv of the draft's profile: {execs:?}"
        );
    }

    #[tokio::test]
    async fn a_fit_trial_counts_against_the_budget() {
        // While the trial's script runs, its sandbox holds its memory in the
        // caller's state, so a second create is refused; after the teardown
        // the record is gone.
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let gib = 1024 * 1024 * 1024u64;
        let mut cfg = test_support::enabled_sbx();
        cfg.max_memory = crate::config::MaxMemory::Sized(gib);
        cfg.limits.memory = crate::config::ByteSize::from_bytes(gib);
        let state = std::sync::Arc::new(sandboxes());
        let (inner, _calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        for _ in 0..5 {
            // the create, the script exec, the startup log, the policy log, the rm
            canned
                .lock()
                .expect("canned")
                .push(test_support::ok_run(""));
        }
        // The runner reads the running set at the script exec, mid-trial.
        type Snapshots = std::sync::Arc<std::sync::Mutex<Vec<Vec<(String, u64)>>>>;
        let during: Snapshots = std::sync::Arc::default();
        let run: SbxRunner = {
            let state = std::sync::Arc::clone(&state);
            let during = std::sync::Arc::clone(&during);
            std::sync::Arc::new(move |argv: Vec<String>| {
                if argv.first().map(String::as_str) == Some("exec") {
                    during
                        .lock()
                        .expect("during")
                        .push(crate::daemon::executor::sbx_budget::running_memory(&state));
                }
                inner(argv)
            })
        };
        let report = run_trial(&run, &cfg, &state, &input(tmp.path(), &draft, &kits_dir)).await;
        assert!(report.refused.is_none(), "{:?}", report.refused);

        let seen = during.lock().expect("during").first().cloned();
        let name = sbx::sandbox_name(SandboxKind::Fit, "t1");
        assert_eq!(
            seen.as_deref(),
            Some(&[(name, gib)][..]),
            "the running trial holds its memory in the caller's state"
        );
        let refusal = crate::daemon::executor::sbx_budget::create_refusal(
            &cfg,
            "de-ghost-other",
            &crate::config::SandboxProfile::default(),
            None,
            &seen.unwrap_or_default(),
        );
        assert!(
            refusal.is_some(),
            "a second create during the trial is refused: {refusal:?}"
        );
        assert!(
            crate::daemon::executor::sbx_budget::running_memory(&state).is_empty(),
            "the trial's teardown dropped its record: {:?}",
            crate::daemon::executor::sbx_budget::running_memory(&state)
        );
    }

    #[tokio::test]
    async fn the_draft_kit_resolves_to_its_draft_dir() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(report.refused.is_none(), "{:?}", report.refused);
        let created = {
            let calls = calls.lock().expect("calls");
            calls
                .iter()
                .find(|argv| argv[0] == "create")
                .expect("one create recorded")
                .clone()
        };
        let kit_dir = draft.kit_dir().to_string_lossy().to_string();
        assert!(
            created.iter().any(|a| a == &kit_dir),
            "the create argv carries the draft kit dir {kit_dir}: {created:?}"
        );
        let other = std::fs::canonicalize(kits_dir.join("other"))
            .expect("other dir")
            .to_string_lossy()
            .to_string();
        assert!(
            created.iter().any(|a| a == &other),
            "the create argv resolves the `other` mixin to its directory: {created:?}"
        );
        assert!(
            !created.iter().any(|a| a == &draft.name),
            "the bare draft name never reaches the create argv"
        );
    }

    #[tokio::test]
    async fn an_invalid_draft_is_never_created() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Runbook("Disk Check".into()),
            KIT_YAML,
            "network = \"proxy\"\nmixins = [\"other\"]\n",
        )
        .expect("write draft");
        let kits_dir = write_kits(tmp.path());
        let (run, calls, _canned) = fake();
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert_eq!(
            report.refused.as_deref(),
            Some("the draft did not validate")
        );
        assert_eq!(report.sandbox, None);
        assert_eq!(report.teardown, None);
        assert!(!verbs(&calls).iter().any(|v| v == "create"));
    }

    /// A fake trial-ghost runner: records every `(runbook, sandbox)` it is
    /// started with and hands back the queued outcome (or a clean one).
    fn fake_ghost(
        starts: Arc<Mutex<Vec<(String, String)>>>,
        outcome: TrialGhostOutcome,
    ) -> TrialGhostRunner {
        Arc::new(move |start: TrialGhostStart| {
            starts
                .lock()
                .expect("starts")
                .push((start.runbook.clone(), start.sandbox.clone()));
            let outcome = outcome.clone();
            async move { outcome }.boxed()
        })
    }

    /// The canned runs a runbook trial consumes: kit validate, push_ready,
    /// the create, the startup log, a policy log and the rm.
    fn queue_runbook_runs(canned: &test_support::CannedRuns, policy_log: &str) {
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("hook done\n"));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(policy_log));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
    }

    #[tokio::test]
    async fn a_runbook_trial_runs_the_ghost_in_the_trial_sandbox_and_reports_its_needs() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        queue_runbook_runs(
            &canned,
            r#"{"allowed": [], "blocked": [{"sandbox_id": "de-fit-t1", "host": "api.example.com:443", "count": 2}]}"#,
        );
        let starts = Arc::new(Mutex::new(Vec::new()));
        let ghost = fake_ghost(
            Arc::clone(&starts),
            TrialGhostOutcome {
                completed: true,
                final_text: "checked the disk".to_string(),
                error: None,
                needs: vec!["read_file /etc/app.conf".to_string()],
            },
        );
        let report = run_runbook_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &RunbookTrialInput {
                draft: &draft,
                trial_id: "t1",
                runbook: "Disk Check",
                kits_dir: &kits_dir,
                home: tmp.path(),
            },
            &ghost,
        )
        .await;
        assert_eq!(
            verbs(&calls),
            vec![
                "kit".to_string(),
                "version".to_string(),
                "daemon".to_string(),
                "ls".to_string(),
                "create".to_string(),
                "exec".to_string(),
                "policy".to_string(),
                "rm".to_string(),
            ],
            "the ghost step makes no sbx call of its own"
        );
        assert_eq!(
            starts.lock().expect("starts").clone(),
            vec![("Disk Check".to_string(), "de-fit-t1".to_string())],
            "the ghost started once, in the trial sandbox"
        );
        assert_eq!(report.exit_code, Some(0));
        assert_eq!(report.stdout, "checked the disk");
        assert_eq!(report.needs, vec!["read_file /etc/app.conf".to_string()]);
        assert!(
            !report.fit_works(),
            "a need means the fit is not done, even with nothing blocked"
        );
        let mut unblocked = report.clone();
        unblocked.blocked.clear();
        assert!(
            !unblocked.fit_works(),
            "the need alone keeps the fit from working (M49 08b1)"
        );
        let rendered = report.render();
        assert!(
            rendered.contains("needs (refused in the trial): read_file /etc/app.conf"),
            "{rendered}"
        );
        assert!(rendered.contains("fit: not yet"), "{rendered}");
        assert_eq!(report.teardown, Some(Teardown::Removed));
        assert_eq!(report.startup_log.as_deref(), Some("hook done\n"));
    }

    #[tokio::test]
    async fn a_runbook_trial_with_nothing_needed_or_blocked_fits() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        queue_runbook_runs(&canned, r#"{"allowed": [], "blocked": []}"#);
        let starts = Arc::new(Mutex::new(Vec::new()));
        let ghost = fake_ghost(
            Arc::clone(&starts),
            TrialGhostOutcome {
                completed: true,
                final_text: "all done".to_string(),
                error: None,
                needs: Vec::new(),
            },
        );
        let report = run_runbook_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &RunbookTrialInput {
                draft: &draft,
                trial_id: "t1",
                runbook: "Disk Check",
                kits_dir: &kits_dir,
                home: tmp.path(),
            },
            &ghost,
        )
        .await;
        assert!(report.fit_works(), "{:?}", report.render());
        let rendered = report.render();
        assert!(rendered.contains("fit: works"), "{rendered}");
        assert!(!rendered.contains("needs ("), "{rendered}");
    }

    #[tokio::test]
    async fn a_failed_trial_ghost_is_reported_not_fitted() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        queue_runbook_runs(&canned, r#"{"allowed": [], "blocked": []}"#);
        let starts = Arc::new(Mutex::new(Vec::new()));
        let ghost = fake_ghost(
            Arc::clone(&starts),
            TrialGhostOutcome {
                completed: false,
                final_text: String::new(),
                error: Some("model unreachable".to_string()),
                needs: Vec::new(),
            },
        );
        let report = run_runbook_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &RunbookTrialInput {
                draft: &draft,
                trial_id: "t1",
                runbook: "Disk Check",
                kits_dir: &kits_dir,
                home: tmp.path(),
            },
            &ghost,
        )
        .await;
        assert_eq!(report.exit_code, Some(1));
        assert!(report.stderr.contains("model unreachable"), "{report:?}");
        assert!(!report.fit_works(), "{:?}", report.render());
    }

    #[tokio::test]
    async fn a_refused_runbook_trial_never_starts_the_ghost() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_draft(
            tmp.path(),
            &FitTarget::Runbook("Disk Check".into()),
            KIT_YAML,
            "network = \"proxy\"\nmixins = [\"other\"]\n",
        )
        .expect("write draft");
        let kits_dir = write_kits(tmp.path());
        let (run, calls, _canned) = fake();
        let starts = Arc::new(Mutex::new(Vec::new()));
        let ghost = fake_ghost(
            Arc::clone(&starts),
            TrialGhostOutcome {
                completed: true,
                final_text: "should never run".to_string(),
                error: None,
                needs: Vec::new(),
            },
        );
        let report = run_runbook_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &RunbookTrialInput {
                draft: &draft,
                trial_id: "t1",
                runbook: "Disk Check",
                kits_dir: &kits_dir,
                home: tmp.path(),
            },
            &ghost,
        )
        .await;
        assert_eq!(
            report.refused.as_deref(),
            Some("the draft did not validate")
        );
        assert!(starts.lock().expect("starts").is_empty(), "no ghost ran");
        assert!(!verbs(&calls).iter().any(|v| v == "create"));
    }

    #[tokio::test]
    async fn an_unavailable_sbx_refuses_before_create() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        canned
            .lock()
            .expect("canned")
            .push(test_support::run(None, "", "spawning sbx: not found"));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(
            report
                .refused
                .as_deref()
                .is_some_and(|r| r.starts_with("sandbox unavailable:")),
            "{report:?}"
        );
        assert!(!verbs(&calls).iter().any(|v| v == "create"));
    }

    #[tokio::test]
    async fn a_failed_create_still_tears_down() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::run(Some(1), "", "boom"));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(
            report
                .refused
                .as_deref()
                .is_some_and(|r| r.contains("creating sandbox de-fit-t1")),
            "{report:?}"
        );
        let calls = calls.lock().expect("calls");
        assert_eq!(calls.last().expect("rm recorded")[0], "rm");
        drop(calls);
        assert_eq!(report.teardown, Some(Teardown::Removed));
    }

    #[tokio::test]
    async fn a_failed_stage_still_tears_down() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::run(Some(1), "", "no space"));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(
            report
                .refused
                .as_deref()
                .is_some_and(|r| r.contains("sandbox staging failed")),
            "{report:?}"
        );
        assert_eq!(
            verbs(&calls),
            ["kit", "version", "daemon", "ls", "create", "cp", "rm"],
            "nothing runs after the failed stage's teardown"
        );
        let calls = calls.lock().expect("calls");
        assert!(
            !calls
                .iter()
                .any(|argv| argv.windows(2).any(|w| w == ["bash", "-c"])),
            "no script exec after a failed stage"
        );
        assert_eq!(calls.last().expect("rm recorded")[0], "rm");
        drop(calls);
        assert_eq!(report.teardown, Some(Teardown::Removed));
    }

    #[tokio::test]
    async fn a_cloud_draft_is_trialled_locally_with_a_note() {
        let tmp = tempfile::tempdir().expect("temp root");
        let target = FitTarget::Runbook("Disk Check".into());
        let draft = write_draft(
            tmp.path(),
            &target,
            KIT_YAML,
            "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n\n[cloud]\nttl = \"30m\"\n",
        )
        .expect("write draft");
        let kits_dir = write_kits(tmp.path());
        let (run, calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(
            !calls
                .lock()
                .expect("calls")
                .iter()
                .flatten()
                .any(|a| a == "--cloud"),
            "a trial is always local"
        );
        assert!(report.notes.iter().any(|n| n.contains("trialled locally")));
    }

    #[tokio::test]
    async fn a_timed_out_run_is_reported() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned.lock().expect("canned").push(test_support::run(
            None,
            "",
            "sbx did not answer within 300 s",
        ));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        assert!(report.timed_out, "{report:?}");
        assert!(report.render().contains("result: timed out after 300 s"));
    }

    #[tokio::test]
    async fn render_names_the_result_blocked_hosts_and_missing_tools() {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned.lock().expect("canned").push(test_support::run(
            Some(0),
            "",
            "Note: no binding authorizes svc — write one before apply",
        ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned.lock().expect("canned").push(test_support::run(
            Some(1),
            "out\n",
            "bash: line 1: jq: command not found\n",
        ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(
                r#"{"allowed": [], "blocked": [{"sandbox_id": "de-fit-t1", "host": "api.example.com:443", "count": 2}]}"#,
            ));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        let text = report.render();
        assert!(
            text.contains(&format!("Trial of {}", draft.target)),
            "{text}"
        );
        assert!(text.contains(" in de-fit-t1"), "{text}");
        assert!(text.contains("result: exit 1"), "{text}");
        assert!(
            text.contains("blocked hosts: api.example.com:443 (2)"),
            "{text}"
        );
        assert!(text.contains("missing commands: jq"), "{text}");
        assert!(text.contains("note: Note: no binding"), "{text}");
        assert!(text.contains("teardown: removed"), "{text}");
        assert!(!report.succeeded(), "an exit-1 trial did not succeed");
    }

    #[tokio::test]
    async fn a_job_target_renders_its_job_form() {
        let tmp = tempfile::tempdir().expect("temp root");
        let target = FitTarget::Job("3f2a9c1e-0b7d-4e8a-9f00-1234567890ab".into());
        let draft = write_draft(
            tmp.path(),
            &target,
            KIT_YAML,
            &format!(
                "network = \"proxy\"\nmixins = [\"{}\"]\n",
                target.draft_name()
            ),
        )
        .expect("write draft");
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        let report = run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await;
        let text = report.render();
        assert!(
            text.contains("Trial of job:3f2a9c1e-0b7d-4e8a-9f00-1234567890ab"),
            "{text}"
        );
        assert!(report.succeeded(), "an exit-0 trial with no refusal did");
    }

    /// A full canned trial whose exec exits 0 and whose policy log blocks
    /// nothing: the cleanest report `run_trial` can produce.
    async fn clean_trial_report() -> TrialReport {
        let tmp = tempfile::tempdir().expect("temp root");
        let draft = write_good_draft(tmp.path());
        let kits_dir = write_kits(tmp.path());
        let (run, _calls, canned) = fake();
        canned.lock().expect("canned").push(valid_json());
        test_support::push_ready(&canned);
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::run(Some(0), "ok\n", ""));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run("hook done\n"));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(r#"{"allowed": [], "blocked": []}"#));
        canned
            .lock()
            .expect("canned")
            .push(test_support::ok_run(""));
        run_trial(
            &run,
            &test_support::enabled_sbx(),
            &sandboxes(),
            &input(tmp.path(), &draft, &kits_dir),
        )
        .await
    }

    #[tokio::test]
    async fn fit_works_needs_a_clean_exit_and_nothing_blocked_or_missing() {
        let report = clean_trial_report().await;
        assert!(
            report.succeeded(),
            "the canned trial exits 0 with no refusal"
        );
        assert!(report.blocked.is_empty(), "the policy log blocks nothing");
        assert!(
            report.fit_works(),
            "a clean exit with nothing blocked or missing fits: {report:?}"
        );
        assert!(
            report.render().contains("fit: works"),
            "render names the verdict: {}",
            report.render()
        );

        let mut report = report;
        report.blocked.push(EgressEntry {
            host: "api.example.com:443".to_string(),
            vm_name: "de-fit-t1".to_string(),
            count_since: 2,
        });
        assert!(
            report.succeeded(),
            "a blocked host under a proxy answer still exits 0 (07a finding)"
        );
        assert!(
            !report.fit_works(),
            "a blocked host means the fit is not done"
        );
        assert!(
            report.render().contains("fit: not yet"),
            "render names the verdict: {}",
            report.render()
        );

        report.blocked.clear();
        report.missing_paths = vec!["cat: /data/in.csv: No such file or directory".to_string()];
        assert!(
            !report.fit_works(),
            "a missing path means the fit is not done"
        );

        report.missing_paths.clear();
        report.needs = vec!["read_file /etc/app.conf".to_string()];
        assert!(
            !report.fit_works(),
            "a need (M49 08b1) means the fit is not done"
        );
        assert!(
            report
                .render()
                .contains("needs (refused in the trial): read_file /etc/app.conf"),
            "render names the needs: {}",
            report.render()
        );
    }

    fn bare_report() -> TrialReport {
        TrialReport {
            target: "job:3f2a9c1e-0b7d-4e8a-9f00-1234567890ab".to_string(),
            sandbox: Some("de-fit-t1".to_string()),
            validation: DraftReport {
                problems: Vec::new(),
                sbx: None,
            },
            refused: None,
            notes: Vec::new(),
            create_notes: Vec::new(),
            exit_code: Some(0),
            timed_out: false,
            stdout: String::new(),
            stderr: String::new(),
            startup_log: None,
            blocked: Vec::new(),
            missing_commands: Vec::new(),
            missing_paths: Vec::new(),
            needs: Vec::new(),
            teardown: None,
        }
    }

    #[test]
    fn a_draft_sbx_rejected_names_sbx_s_reason() {
        let mut report = bare_report();
        report.sandbox = None;
        report.exit_code = None;
        report.refused = Some("the draft did not validate".to_string());
        report.validation.sbx = Some(sbx::KitValidation::Invalid {
            error: "build kit ./fit-job-x: exit status 1\n\n#4 [internal] load kit source kit.yaml\nkit.yaml:3\n   3 | >>> kind: trial\nERROR: failed to build: failed to solve: kind: kind must be \"workload\", \"mixin\", or \"set\", got \"trial\"".to_string(),
        });
        let text = report.render();
        assert!(
            text.contains(
                "sbx rejected the kit: ERROR: failed to build: failed to solve: kind: kind must be"
            ),
            "the report says why sbx refused the draft: {text}"
        );
        assert!(!text.contains("#4 [internal]"), "not the build log: {text}");

        report.validation.sbx = Some(sbx::KitValidation::Unchecked {
            reason: "the sbx daemon is not running".to_string(),
        });
        assert!(
            report
                .render()
                .contains("sbx could not check the kit: the sbx daemon is not running")
        );
    }

    #[test]
    fn missing_paths_reads_dash_s_cannot_open_line() {
        let stderr = "/de/scripts/livefit-report.sh: 3: cannot open /tmp/de49-live/livefit-data/target.txt: No such file\n";
        assert_eq!(
            missing_paths(stderr),
            vec![
                "/de/scripts/livefit-report.sh: 3: cannot open /tmp/de49-live/livefit-data/target.txt: No such file"
            ],
            "a /bin/sh script's missing file is a missing path"
        );
    }

    const UNBOUND_WARN: &str = "WARN: credential not sent: no binding authorizes this service";
    const UNBOUND_NOTE: &str = "Note: no binding authorizes livefit — the credential was not injected. Create a binding (re-run interactively, or edit ~/.config/sbx/credentials.yaml) to use it.";

    #[test]
    fn unbound_services_reads_only_the_note_line() {
        let mut report = bare_report();
        report.create_notes = vec![UNBOUND_WARN.to_string(), UNBOUND_NOTE.to_string()];
        assert_eq!(report.unbound_services(), vec!["livefit".to_string()]);
    }

    #[test]
    fn a_clean_trial_with_an_unbound_credential_works_once_bound() {
        let mut report = bare_report();
        report.exit_code = Some(1);
        report.create_notes = vec![UNBOUND_WARN.to_string(), UNBOUND_NOTE.to_string()];
        assert_eq!(
            report.verdict(),
            FitVerdict::WorksOnceBound(vec!["livefit".to_string()])
        );
        assert!(!report.fit_works(), "the credential was never exercised");
        let text = report.render();
        assert!(
            text.contains("fit: works once bound (livefit)"),
            "render names the new verdict: {text}"
        );
        assert!(
            !text.contains("fit: works\n"),
            "render does not claim a full works: {text}"
        );
    }

    #[test]
    fn exit_0_with_an_unbound_credential_is_still_works_once_bound() {
        let mut report = bare_report();
        report.exit_code = Some(0);
        report.create_notes = vec![UNBOUND_NOTE.to_string()];
        assert_eq!(
            report.verdict(),
            FitVerdict::WorksOnceBound(vec!["livefit".to_string()]),
            "exit 0 proves nothing about a credential that was never injected"
        );
        assert_ne!(report.verdict(), FitVerdict::Works);
    }

    #[test]
    fn an_unbound_credential_does_not_excuse_a_blocked_host() {
        let mut report = bare_report();
        report.exit_code = Some(1);
        report.create_notes = vec![UNBOUND_NOTE.to_string()];
        report.blocked.push(sbx::EgressEntry {
            host: "api.example.com:443".to_string(),
            vm_name: "de-fit-t1".to_string(),
            count_since: 2,
        });
        assert_eq!(report.verdict(), FitVerdict::NotYet);
    }

    #[test]
    fn a_timed_out_or_refused_trial_never_works_once_bound() {
        let mut report = bare_report();
        report.exit_code = Some(1);
        report.create_notes = vec![UNBOUND_NOTE.to_string()];
        report.timed_out = true;
        assert_eq!(report.verdict(), FitVerdict::NotYet, "a timed-out trial");
        let mut report = bare_report();
        report.exit_code = Some(1);
        report.create_notes = vec![UNBOUND_NOTE.to_string()];
        report.refused = Some("the draft has errors".to_string());
        assert_eq!(report.verdict(), FitVerdict::NotYet, "a refused trial");
    }
}
