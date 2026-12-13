use crate::events::log_event;
use crate::util::UnpoisonExt;
use anyhow::{Context, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering};
use uuid::Uuid;

// The schedule time arithmetic (cron with an optional zone, ISO 8601
// durations, interval steps) lives in a child module; its public helpers
// keep their `crate::scheduler::` paths.
mod time;
use time::describe_secs;
pub use time::*;

// ---------------------------------------------------------------------------
// Data structures
// ---------------------------------------------------------------------------

/// When a job should run.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum ScheduleKind {
    /// Run once at the given UTC datetime.
    Once { at: DateTime<Utc> },
    /// Run repeatedly every `interval_secs` seconds; `next_run` is updated after each execution.
    Every {
        interval_secs: u64,
        next_run: DateTime<Utc>,
    },
    /// Run according to a 5-field cron expression (e.g. `*/5 * * * *`).
    /// `next_run` is recomputed after each execution. When `tz` names an
    /// IANA zone the expression is evaluated in that zone and fired in UTC;
    /// without it the expression is evaluated in UTC.
    Cron {
        expression: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tz: Option<String>,
        next_run: DateTime<Utc>,
    },
}

impl ScheduleKind {
    /// Return the next scheduled run time, or `None` if this is a `Once` job that has already run.
    pub fn next_run(&self) -> Option<DateTime<Utc>> {
        match self {
            ScheduleKind::Once { at } => Some(*at),
            ScheduleKind::Every { next_run, .. } => Some(*next_run),
            ScheduleKind::Cron { next_run, .. } => Some(*next_run),
        }
    }

    /// Advance to the next occurrence.
    pub fn advance(&mut self) {
        match self {
            ScheduleKind::Every {
                interval_secs,
                next_run,
            } => {
                *next_run =
                    checked_next_run(*next_run, *interval_secs).unwrap_or(DateTime::<Utc>::MAX_UTC);
            }
            ScheduleKind::Cron {
                expression,
                next_run,
                tz,
            } => {
                let zone = tz.as_deref().and_then(|z| z.parse().ok());
                if let Some(n) = next_cron_after(expression, zone, Utc::now()) {
                    *next_run = n;
                }
            }
            ScheduleKind::Once { .. } => {}
        }
    }

    /// After `advance()`, skip additional intervals until `next_run` is strictly
    /// in the future.  Prevents catch-up firing when the daemon was down for
    /// longer than one interval (or when the job itself takes longer than its interval).
    pub fn skip_to_future(&mut self) {
        match self {
            ScheduleKind::Every {
                interval_secs,
                next_run,
            } => {
                let now = Utc::now();
                while *next_run <= now {
                    match checked_next_run(*next_run, *interval_secs) {
                        // A zero step never moves: park the job at MAX_UTC so
                        // the loop terminates, as an overflow already does.
                        Some(n) if n > *next_run => *next_run = n,
                        _ => {
                            *next_run = DateTime::<Utc>::MAX_UTC;
                            return;
                        }
                    }
                }
            }
            ScheduleKind::Cron {
                expression,
                next_run,
                tz,
                ..
            } => {
                let zone = tz.as_deref().and_then(|z| z.parse().ok());
                if *next_run <= Utc::now()
                    && let Some(n) = next_cron_after(expression, zone, Utc::now())
                {
                    *next_run = n;
                }
            }
            ScheduleKind::Once { .. } => {}
        }
    }

    /// Human-readable description.
    pub fn describe(&self) -> String {
        match self {
            ScheduleKind::Once { at } => format!(
                "once at {}",
                at.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M %Z")
            ),
            ScheduleKind::Every { interval_secs, .. } => {
                format!("every {}", describe_secs(*interval_secs))
            }
            ScheduleKind::Cron { expression, tz, .. } => match tz {
                Some(zone) => format!("cron: {} ({})", expression, zone),
                None => format!("cron: {}", expression),
            },
        }
    }
}

/// What the scheduled job should do when it fires.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", content = "value")]
pub enum ActionOn {
    /// Just emit a `SystemMsg` alert — no command execution.
    Alert,
    /// Execute a raw shell command string.
    ///
    /// Deprecated: prefer `Script` for auditable, pre-vetted commands.
    /// Kept for backwards-compatibility with existing `schedules.json` files.
    Command(String),
    /// Execute a named script from `~/.daemoneye/scripts/`.
    Script(String),
    /// Spawn a Ghost Shell session using the named runbook.
    ///
    /// The runbook governs what the ghost may do autonomously (policy, turn budget,
    /// approved scripts, optional sudo elevation, optional SSH target).
    Ghost { runbook: String },
}

impl ActionOn {
    pub fn describe(&self) -> String {
        match self {
            ActionOn::Alert => "alert".to_string(),
            ActionOn::Command(c) => format!("cmd: {}", c),
            ActionOn::Script(s) => format!("script: {}", s),
            ActionOn::Ghost { runbook } => format!("ghost: {}", runbook),
        }
    }

    pub fn eq_describe(&self, other: &ActionOn) -> bool {
        self.describe() == other.describe()
    }
}

/// Where a scheduled script job runs when the sandbox is enabled:
/// today's decision (`[sandbox] script_profile` or the default), the
/// host, or a named `[sandbox.profile.*]`. Stored in `schedules.json`
/// as a plain string; the keywords `"inherit"` and `"host"` are never
/// profile names.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum JobSandbox {
    /// Follow the daemon-wide decision: the sandbox under
    /// `script_profile`, or the default profile (no network) when unset.
    #[default]
    Inherit,
    /// Run on the daemon host, unsandboxed, even with the sandbox enabled.
    Host,
    /// Run in the sandbox of this configured profile name. An unknown
    /// name falls back fail-closed at run time (`profile_for`), as an
    /// unknown `script_profile` does.
    Profile(String),
}

impl JobSandbox {
    pub fn as_str(&self) -> &str {
        match self {
            JobSandbox::Inherit => "inherit",
            JobSandbox::Host => "host",
            JobSandbox::Profile(name) => name,
        }
    }
}

impl Serialize for JobSandbox {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for JobSandbox {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Ok(match s.as_str() {
            "inherit" => JobSandbox::Inherit,
            "host" => JobSandbox::Host,
            _ => JobSandbox::Profile(s),
        })
    }
}

/// Lifecycle state of a scheduled job.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum JobStatus {
    /// Waiting to fire.
    Pending,
    /// Currently executing.
    Running,
    /// Completed successfully (for `Every` jobs this transitions back to `Pending`).
    Succeeded,
    /// Failed, with the error message.
    Failed(String),
    /// Cancelled by the user.
    Cancelled,
}

impl JobStatus {
    pub fn describe(&self) -> String {
        match self {
            JobStatus::Pending => "pending".to_string(),
            JobStatus::Running => "running".to_string(),
            JobStatus::Succeeded => "succeeded".to_string(),
            JobStatus::Failed(msg) => format!("failed: {}", msg),
            JobStatus::Cancelled => "cancelled".to_string(),
        }
    }
}

/// The outcome a recovered `Running` job got at startup.
#[derive(Debug, Clone, PartialEq)]
pub enum RecoveredOutcome {
    /// The job's next slot was pushed into the future and it is `Pending` again.
    SkippedToNextSlot,
    /// The job cannot recur, so the interrupted run ends it `Failed`.
    Failed,
}

impl RecoveredOutcome {
    pub fn describe(&self) -> &'static str {
        match self {
            RecoveredOutcome::SkippedToNextSlot => "skipped_to_next_slot",
            RecoveredOutcome::Failed => "failed",
        }
    }
}

/// A single persisted scheduled job.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ScheduledJob {
    /// UUID v4 identifier.
    pub id: String,
    /// Human-readable name chosen by the AI or user.
    pub name: String,
    /// When and how often to fire.
    pub kind: ScheduleKind,
    /// What to do when the job fires.
    pub action: ActionOn,
    /// Optional runbook name for watchdog AI analysis.
    pub runbook: Option<String>,
    /// Current lifecycle state.
    pub status: JobStatus,
    /// Wall-clock time the job was created.
    pub created_at: DateTime<Utc>,
    /// Wall-clock time of the most recent execution attempt.
    pub last_run: Option<DateTime<Utc>>,
    /// The error the most recent failed run recorded. Absent on jobs written
    /// by older stores (`#[serde(default)]` keeps existing `schedules.json`
    /// files loadable). A recurring job's failed run leaves the job
    /// `Pending`, so this field is what keeps the failure visible to the
    /// run log: the status alone can no longer carry it.
    #[serde(default)]
    pub last_error: Option<String>,
    /// Where the job runs when the sandbox is enabled. Absent on jobs
    /// written by older stores: they load as [`JobSandbox::Inherit`],
    /// today's behaviour.
    #[serde(default)]
    pub sandbox: JobSandbox,
}

impl ScheduledJob {
    /// Create a new job with a fresh UUID. The job inherits the
    /// daemon-wide sandbox decision; a caller that wants another
    /// placement sets `sandbox` afterwards.
    pub fn new(
        name: String,
        kind: ScheduleKind,
        action: ActionOn,
        runbook: Option<String>,
    ) -> Self {
        ScheduledJob {
            id: Uuid::new_v4().to_string(),
            name,
            kind,
            action,
            runbook,
            status: JobStatus::Pending,
            created_at: Utc::now(),
            last_run: None,
            last_error: None,
            sandbox: JobSandbox::Inherit,
        }
    }
}

// ---------------------------------------------------------------------------
// Store
// ---------------------------------------------------------------------------

/// A job with a zero `Every` interval can never fire: `skip_to_future` on a
/// zero step never advances past `now`. Such a job (which can only arrive
/// through a hand-edited `schedules.json`) is kept but failed so it never
/// reaches `take_due`.
fn fail_zero_interval_job(mut job: ScheduledJob) -> ScheduledJob {
    if let ScheduleKind::Every {
        interval_secs: 0, ..
    } = job.kind
    {
        job.status = JobStatus::Failed(
            "invalid schedule: interval must be greater than 0 (got 0)".to_string(),
        );
        log::warn!(
            "Scheduled job '{}' ({}) has an interval of 0; it can never fire and is marked failed",
            job.name,
            crate::util::truncate_chars(&job.id, 8)
        );
    }
    job
}

/// Write `bytes` to a new file at `path` and `sync_all` it, so the rename
/// that follows can never publish an empty or partial store.
fn write_synced(path: &std::path::Path, bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let mut file =
        std::fs::File::create(path).with_context(|| format!("writing {}", path.display()))?;
    file.write_all(bytes)
        .with_context(|| format!("writing {}", path.display()))?;
    file.sync_all()
        .with_context(|| format!("syncing {}", path.display()))
}

/// A cron job whose stored `tz` no longer parses as an IANA zone can never
/// be evaluated correctly, so it is kept but failed at load — the same
/// treatment a zero interval gets.
fn fail_unknown_tz_job(mut job: ScheduledJob) -> ScheduledJob {
    if let ScheduleKind::Cron { tz: Some(zone), .. } = &job.kind
        && zone.parse::<chrono_tz::Tz>().is_err()
    {
        job.status = JobStatus::Failed(format!("invalid schedule: unknown time zone '{zone}'"));
        log::warn!(
            "Scheduled job '{}' ({}) has an unknown time zone; it can never fire and is marked failed",
            job.name,
            crate::util::truncate_chars(&job.id, 8)
        );
    }
    job
}

fn patch_invalid_jobs(jobs: Vec<ScheduledJob>) -> Vec<ScheduledJob> {
    jobs.into_iter()
        .map(|job| fail_unknown_tz_job(fail_zero_interval_job(job)))
        .collect()
}

/// A save failure on a path whose caller only wants a best-effort persist:
/// log it and record an event instead of dropping it.
fn report_save_failure(operation: &str, e: anyhow::Error) {
    log::error!("Scheduled store save failed during {operation}: {e:#}");
    log_event(
        "schedule_save_failed",
        serde_json::json!({
            "operation": operation,
            "error": format!("{e:#}"),
        }),
    );
}

/// Thread-safe, file-backed store for scheduled jobs.
///
/// Persistence is atomic: writes go to a `.tmp` file then rename over the target.
pub struct ScheduleStore {
    path: PathBuf,
    pub jobs: RwLock<Vec<ScheduledJob>>,
    save_lock: Mutex<()>,
}

impl ScheduleStore {
    /// Create a transient in-memory store backed by a unique temp file.
    /// Saves will succeed but the file is not preserved across daemon restarts.
    /// Used as a last-resort fallback when all persistent paths fail.
    pub fn new_empty() -> Self {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "daemoneye_schedules_{}_{}.json",
            std::process::id(),
            seq
        ));
        ScheduleStore {
            path,
            jobs: RwLock::new(Vec::new()),
            save_lock: Mutex::new(()),
        }
    }

    /// Load from `path` or create an empty store if the file does not exist.
    pub fn load_or_create(path: PathBuf) -> Result<Self> {
        let jobs = if path.exists() {
            let text = std::fs::read_to_string(&path)
                .with_context(|| format!("reading {}", path.display()))?;
            serde_json::from_str::<Vec<ScheduledJob>>(&text)
                .with_context(|| format!("parsing {}", path.display()))?
        } else {
            Vec::new()
        };
        let jobs = patch_invalid_jobs(jobs);
        Ok(ScheduleStore {
            path,
            jobs: RwLock::new(jobs),
            save_lock: Mutex::new(()),
        })
    }

    /// Persist the current job list atomically.
    fn save(&self) -> Result<()> {
        let _guard = self.save_lock.lock().unwrap_or_log();
        let json = {
            let jobs = self.jobs.read().unwrap_or_log();
            serde_json::to_string_pretty(&*jobs)?
        };
        let tmp = self.path.with_extension(format!("tmp.{}", Uuid::new_v4()));
        let written = write_synced(&tmp, json.as_bytes()).and_then(|()| {
            std::fs::rename(&tmp, &self.path)
                .with_context(|| format!("renaming {} → {}", tmp.display(), self.path.display()))
        });
        if written.is_err() {
            // Every save picks a fresh temp name, so a failed one must clean
            // up after itself or the leftovers pile up (bug-10-1).
            let _ = std::fs::remove_file(&tmp);
        }
        written
    }

    /// Add a new job and persist.
    pub fn add(&self, job: ScheduledJob) -> Result<String> {
        if let ScheduleKind::Every {
            interval_secs: 0, ..
        } = job.kind
        {
            return Err(anyhow::anyhow!(
                "invalid interval: interval must be greater than 0 (got 0)"
            ));
        }
        let id = job.id.clone();
        let name = job.name.clone();
        let kind = job.kind.describe();
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            jobs.push(job);
        }
        self.save()?;
        log::info!(
            "Added scheduled job '{}' [{}] (ID: {})",
            name,
            kind,
            crate::util::truncate_chars(&id, 8)
        );
        crate::metrics::inc_schedules_created();
        Ok(id)
    }

    /// Delete a job completely by ID. Returns `true` if the job was found and deleted.
    pub fn delete(&self, id: &str) -> Result<bool> {
        let mut name = String::new();
        let found;
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            let initial_len = jobs.len();
            if let Some(pos) = jobs.iter().position(|j| j.id == id) {
                name = jobs[pos].name.clone();
            }
            jobs.retain(|j| j.id != id);
            found = jobs.len() < initial_len;
        }
        if found {
            self.save()?;
            log::info!(
                "Permanently deleted scheduled job '{}' (ID: {})",
                name,
                crate::util::truncate_chars(id, 8)
            );
            crate::metrics::inc_schedules_deleted();
        }
        Ok(found)
    }

    /// Cancel a job by ID. Returns `true` if the job was found and cancelled.
    pub fn cancel(&self, id: &str) -> Result<bool> {
        let mut name = String::new();
        let found;
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
                j.status = JobStatus::Cancelled;
                name = j.name.clone();
                found = true;
            } else {
                found = false;
            }
        }
        if found {
            self.save()?;
            log::info!(
                "Cancelled scheduled job '{}' (ID: {})",
                name,
                crate::util::truncate_chars(id, 8)
            );
        }
        Ok(found)
    }

    /// Set one job's sandbox by its full ID. Returns `true` if the job was
    /// found. No other field changes.
    pub fn set_sandbox(&self, id: &str, sandbox: JobSandbox) -> Result<bool> {
        let mut name = String::new();
        let found;
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            if let Some(j) = jobs.iter_mut().find(|j| j.id == id) {
                j.sandbox = sandbox;
                name = j.name.clone();
                found = true;
            } else {
                found = false;
            }
        }
        if found {
            self.save()?;
            log::info!(
                "Updated scheduled job '{}' sandbox (ID: {})",
                name,
                crate::util::truncate_chars(id, 8)
            );
        }
        Ok(found)
    }

    /// Return a snapshot of all jobs for listing.
    pub fn list(&self) -> Vec<ScheduledJob> {
        self.jobs.read().unwrap_or_log().clone()
    }

    /// Return all jobs that are due to run now and set their status to `Running`.
    ///
    /// The Running state is immediately persisted so that a daemon restart
    /// during execution does not re-fire the job a second time.
    pub fn take_due(&self) -> Vec<ScheduledJob> {
        let now = Utc::now();
        let mut due = Vec::new();
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            for job in jobs.iter_mut() {
                if job.status != JobStatus::Pending {
                    continue;
                }
                let fire = match job.kind.next_run() {
                    Some(t) => t <= now,
                    None => false,
                };
                if fire {
                    job.status = JobStatus::Running;
                    job.last_run = Some(now);
                    due.push(job.clone());
                }
            }
        }
        // Persist the Running status so a restart doesn't re-fire these jobs.
        if !due.is_empty()
            && let Err(e) = self.save()
        {
            report_save_failure("take_due", e);
        }
        due
    }

    /// Mark a running job as succeeded or failed, advancing `Every` jobs back to `Pending`.
    pub fn mark_done(&self, id: &str, success: bool, error_msg: Option<String>) {
        let mut job_name = String::new();
        let mut new_status_str = String::new();
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            if let Some(job) = jobs.iter_mut().find(|j| j.id == id) {
                job_name = job.name.clone();
                if job.status == JobStatus::Cancelled {
                    // The user cancelled the job while it ran: the run's
                    // outcome must not resurrect it, so record the error (if
                    // any) and leave the status and schedule untouched.
                    if !success {
                        job.last_error =
                            Some(error_msg.unwrap_or_else(|| "unknown error".to_string()));
                    }
                } else if success {
                    job.last_error = None;
                    match &mut job.kind {
                        ScheduleKind::Every { .. } | ScheduleKind::Cron { .. } => {
                            job.kind.advance();
                            // Skip any intervals that are still in the past (e.g. after
                            // a daemon restart that missed several intervals).  Without
                            // this, take_due() would re-fire the job on every tick until
                            // next_run finally catches up to the present.
                            job.kind.skip_to_future();
                            job.status = JobStatus::Pending;
                        }
                        ScheduleKind::Once { .. } => {
                            job.status = JobStatus::Succeeded;
                        }
                    }
                } else {
                    let error = error_msg.unwrap_or_else(|| "unknown error".to_string());
                    match &mut job.kind {
                        // A recurring job's failed run does not end the job: it
                        // reschedules exactly as a successful one does. The
                        // error is kept on `last_error` so the run log can
                        // still report the failure — the status reads `Pending`
                        // for a recurring job either way.
                        ScheduleKind::Every { .. } | ScheduleKind::Cron { .. } => {
                            job.kind.advance();
                            job.kind.skip_to_future();
                            job.status = JobStatus::Pending;
                            job.last_error = Some(error.clone());
                            log::warn!(
                                "Recurring job '{}' failed, rescheduled: {}",
                                job.name,
                                error
                            );
                        }
                        ScheduleKind::Once { .. } => {
                            job.status = JobStatus::Failed(error);
                            job.last_error = None;
                        }
                    }
                }
                new_status_str = job.status.describe();
            }
        }
        log::info!(
            "Job '{}' (ID: {}) finished. Status: {}",
            job_name,
            crate::util::truncate_chars(id, 8),
            new_status_str
        );
        if let Err(e) = self.save() {
            report_save_failure("mark_done", e);
        }
    }

    /// Mark a running job failed **terminally**: the job's status becomes
    /// `Failed` whatever its kind, and it never fires again. For a job that
    /// can never run — the deprecated `ActionOn::Command` refusal — a
    /// reschedule would re-fire and re-notify at every slot, so the failure
    /// must end the job. Only for permanent refusals; every transient
    /// failure goes through [`ScheduleStore::mark_done`], which reschedules
    /// a recurring job.
    pub fn mark_failed_terminal(&self, id: &str, msg: String) {
        let mut job_name = String::new();
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            if let Some(job) = jobs.iter_mut().find(|j| j.id == id) {
                job_name = job.name.clone();
                job.status = JobStatus::Failed(msg.clone());
                job.last_error = None;
            }
        }
        log::warn!(
            "Job '{}' (ID: {}) failed terminally: {}",
            job_name,
            crate::util::truncate_chars(id, 8),
            msg
        );
        if let Err(e) = self.save() {
            report_save_failure("mark_failed_terminal", e);
        }
    }

    /// Reconcile jobs a daemon restart left `Running`: the interrupted run
    /// never recorded an outcome, so nothing would ever move them on.
    ///
    /// A recurring job skips to its next **future** slot (the interrupted run
    /// is not repeated) and becomes `Pending` again; a `Once` job ends
    /// `Failed`. Any other status is untouched, and a second call finds
    /// nothing `Running` and changes nothing.
    ///
    /// Called from the daemon's startup path only — never from
    /// `load_or_create`, which the CLI also calls while a live daemon may be
    /// running a job.
    pub fn recover_interrupted(&self) -> Vec<String> {
        let mut recovered: Vec<(String, ScheduleKind, RecoveredOutcome)> = Vec::new();
        {
            let mut jobs = self.jobs.write().unwrap_or_log();
            for job in jobs.iter_mut() {
                if job.status != JobStatus::Running {
                    continue;
                }
                let outcome = match &mut job.kind {
                    ScheduleKind::Every { .. } | ScheduleKind::Cron { .. } => {
                        job.kind.advance();
                        // Same catch-up rule as `mark_done`: without the skip,
                        // take_due() would re-fire the job on every tick until
                        // next_run catches up to the present.
                        job.kind.skip_to_future();
                        job.status = JobStatus::Pending;
                        RecoveredOutcome::SkippedToNextSlot
                    }
                    ScheduleKind::Once { .. } => {
                        job.status = JobStatus::Failed("daemon restarted mid-run".to_string());
                        RecoveredOutcome::Failed
                    }
                };
                recovered.push((job.name.clone(), job.kind.clone(), outcome));
            }
        }
        if recovered.is_empty() {
            return Vec::new();
        }
        if let Err(e) = self.save() {
            report_save_failure("recover_interrupted", e);
        }
        for (name, kind, outcome) in &recovered {
            log::warn!(
                "Recovered scheduled job '{}' ({}): {}",
                name,
                kind.describe(),
                match outcome {
                    RecoveredOutcome::SkippedToNextSlot =>
                        "interrupted by a daemon restart, skipped to its next slot",
                    RecoveredOutcome::Failed => "interrupted by a daemon restart, failed",
                }
            );
            log_event(
                "scheduler_job_recovered",
                serde_json::json!({
                    "job": name,
                    "kind": kind.describe(),
                    "outcome": outcome.describe(),
                }),
            );
        }
        recovered.into_iter().map(|(name, _, _)| name).collect()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_empty_stores_never_share_a_file() {
        let a = ScheduleStore::new_empty();
        let b = ScheduleStore::new_empty();
        assert_ne!(a.path, b.path);
        let job_a = ScheduledJob::new(
            "a".into(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: Utc::now(),
            },
            ActionOn::Alert,
            None,
        );
        let job_b = ScheduledJob::new(
            "b".into(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: Utc::now(),
            },
            ActionOn::Alert,
            None,
        );
        let id_a = job_a.id.clone();
        assert!(a.add(job_a).is_ok());
        assert!(b.add(job_b).is_ok());
        assert_eq!(a.jobs.read().unwrap_or_log().len(), 1);
        assert_eq!(b.jobs.read().unwrap_or_log().len(), 1);
        assert_eq!(a.jobs.read().unwrap_or_log()[0].id, id_a);
        assert_ne!(
            a.jobs.read().unwrap_or_log()[0].name,
            b.jobs.read().unwrap_or_log()[0].name
        );
    }

    #[test]
    fn parse_iso_pt5m() {
        assert_eq!(parse_iso_duration("PT5M"), Some(300));
    }

    #[test]
    fn parse_iso_pt1h() {
        assert_eq!(parse_iso_duration("PT1H"), Some(3600));
    }

    #[test]
    fn parse_iso_pt1h30m() {
        assert_eq!(parse_iso_duration("PT1H30M"), Some(5400));
    }

    #[test]
    fn parse_iso_p1d() {
        assert_eq!(parse_iso_duration("P1D"), Some(86400));
    }

    #[test]
    fn parse_iso_pt30s() {
        assert_eq!(parse_iso_duration("PT30S"), Some(30));
    }

    #[test]
    fn parse_iso_invalid() {
        assert_eq!(parse_iso_duration("not-a-duration"), None);
    }

    #[test]
    fn schedule_kind_describe_once() {
        let t = DateTime::parse_from_rfc3339("2026-03-01T12:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let k = ScheduleKind::Once { at: t };
        assert!(k.describe().contains("once"));
    }

    #[test]
    fn schedule_kind_describe_every() {
        let t = Utc::now();
        let k = ScheduleKind::Every {
            interval_secs: 300,
            next_run: t,
        };
        assert!(k.describe().contains("every"));
        assert!(k.describe().contains("5m"));
    }

    #[test]
    fn scheduled_job_new_has_unique_id() {
        let j1 = ScheduledJob::new(
            "test".to_string(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: Utc::now(),
            },
            ActionOn::Alert,
            None,
        );
        let j2 = ScheduledJob::new(
            "test2".to_string(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: Utc::now(),
            },
            ActionOn::Alert,
            None,
        );
        assert_ne!(j1.id, j2.id);
    }

    fn tmp_store() -> (ScheduleStore, PathBuf) {
        let path = std::env::temp_dir().join(format!("de_test_{}.json", Uuid::new_v4()));
        let store = ScheduleStore::load_or_create(path.clone()).unwrap();
        (store, path)
    }

    #[test]
    fn store_add_list_cancel() {
        let (store, path) = tmp_store();

        #[allow(deprecated)]
        let job = ScheduledJob::new(
            "disk-check".to_string(),
            ScheduleKind::Every {
                interval_secs: 300,
                next_run: Utc::now(),
            },
            ActionOn::Command("df -h".to_string()),
            None,
        );
        let id = store.add(job).unwrap();
        assert_eq!(store.list().len(), 1);

        let found = store.cancel(&id).unwrap();
        assert!(found);
        assert_eq!(store.list()[0].status, JobStatus::Cancelled);

        // File should be persisted
        let store2 = ScheduleStore::load_or_create(path).unwrap();
        assert_eq!(store2.list()[0].status, JobStatus::Cancelled);
    }

    #[test]
    fn set_sandbox_changes_only_the_sandbox() {
        let (store, path) = tmp_store();
        let job = ScheduledJob::new(
            "nightly-scan".to_string(),
            ScheduleKind::Every {
                interval_secs: 300,
                next_run: Utc::now(),
            },
            ActionOn::Script("scan.sh".to_string()),
            None,
        );
        let id = store.add(job).unwrap();
        let before = store.list().remove(0);

        assert!(
            store.set_sandbox(&id, JobSandbox::Host).unwrap(),
            "an existing job id is found"
        );
        let after = &store.list()[0];
        assert_eq!(after.sandbox, JobSandbox::Host, "sandbox changed to host");
        assert_eq!(after.status, before.status, "status unchanged");
        assert_eq!(after.kind, before.kind, "kind unchanged");
        assert!(
            after.action.eq_describe(&before.action),
            "action unchanged: {} vs {}",
            after.action.describe(),
            before.action.describe()
        );
        assert_eq!(after.name, before.name, "name unchanged");
        assert_eq!(after.runbook, before.runbook, "runbook unchanged");
        assert_eq!(after.created_at, before.created_at, "created_at unchanged");
        assert_eq!(after.last_run, before.last_run, "last_run unchanged");
        assert_eq!(after.last_error, before.last_error, "last_error unchanged");

        let reloaded = ScheduleStore::load_or_create(path).unwrap();
        assert_eq!(
            reloaded.list()[0].sandbox,
            JobSandbox::Host,
            "the change is persisted"
        );

        assert!(
            !store.set_sandbox("no-such-job", JobSandbox::Host).unwrap(),
            "an unknown id reports not found"
        );
    }

    #[test]
    fn store_take_due_marks_running() {
        let (store, _path) = tmp_store();

        // Job with next_run in the past
        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = ScheduledJob::new(
            "past-job".to_string(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: past,
            },
            ActionOn::Alert,
            None,
        );
        store.add(job).unwrap();

        let due = store.take_due();
        assert_eq!(due.len(), 1);
        assert_eq!(store.list()[0].status, JobStatus::Running);
    }

    #[test]
    fn store_mark_done_success_reschedules_every() {
        let (store, _path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = ScheduledJob::new(
            "repeat".to_string(),
            ScheduleKind::Every {
                interval_secs: 300,
                next_run: past,
            },
            ActionOn::Alert,
            None,
        );
        let id = store.add(job).unwrap();
        store.take_due(); // marks running

        store.mark_done(&id, true, None);
        assert_eq!(store.list()[0].status, JobStatus::Pending);
    }

    #[test]
    fn take_due_persists_running_state() {
        let (store, path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = ScheduledJob::new(
            "persist-test".to_string(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: past,
            },
            ActionOn::Alert,
            None,
        );
        store.add(job).unwrap();
        let due = store.take_due();
        assert_eq!(due.len(), 1);

        // Reload from disk — should be Running, not Pending (no double-fire on restart).
        let reloaded = ScheduleStore::load_or_create(path.clone()).unwrap();
        assert_eq!(reloaded.list()[0].status, JobStatus::Running);
    }

    #[test]
    fn mark_done_skips_past_intervals_to_prevent_catchup() {
        let (store, _path) = tmp_store();

        // Simulate a job that was due 2 intervals ago (daemon was down).
        let two_intervals_ago = Utc::now() - chrono::Duration::seconds(120);
        let job = ScheduledJob::new(
            "catchup-test".to_string(),
            ScheduleKind::Every {
                interval_secs: 60,
                next_run: two_intervals_ago,
            },
            ActionOn::Alert,
            None,
        );
        let id = store.add(job).unwrap();
        store.take_due(); // fires and marks Running
        store.mark_done(&id, true, None);

        let jobs = store.list();
        assert_eq!(jobs[0].status, JobStatus::Pending);

        // next_run must be in the future — NOT still stuck in the past.
        let next = match &jobs[0].kind {
            ScheduleKind::Every { next_run, .. } => *next_run,
            _ => panic!("expected Every"),
        };
        assert!(
            next > Utc::now(),
            "next_run should be in the future after catch-up skipping"
        );

        // The job must NOT be taken again immediately.
        let due_again = store.take_due();
        assert!(
            due_again.is_empty(),
            "job should not re-fire immediately after catch-up fix"
        );
    }

    #[test]
    fn skip_to_future_noop_for_once_jobs() {
        let t = Utc::now() - chrono::Duration::seconds(10);
        let mut kind = ScheduleKind::Once { at: t };
        kind.skip_to_future(); // should be a no-op
        match kind {
            ScheduleKind::Once { at } => assert_eq!(at, t),
            _ => panic!("expected Once"),
        }
    }

    #[test]
    fn action_on_ghost_serde_roundtrip() {
        let action = ActionOn::Ghost {
            runbook: "high-disk-usage".to_string(),
        };
        let json = serde_json::to_string(&action).unwrap();
        let back: ActionOn = serde_json::from_str(&json).unwrap();
        assert_eq!(back.describe(), "ghost: high-disk-usage");
    }

    #[test]
    fn action_on_ghost_describe() {
        let action = ActionOn::Ghost {
            runbook: "my-runbook".to_string(),
        };
        assert_eq!(action.describe(), "ghost: my-runbook");
    }

    #[test]
    #[allow(deprecated)]
    fn action_on_command_backwards_compat_deserializes() {
        // Old schedules.json entries with ActionOn::Command must still load.
        let json = r#"{"type":"Command","value":"df -h"}"#;
        let action: ActionOn = serde_json::from_str(json).unwrap();
        assert_eq!(action.describe(), "cmd: df -h");
    }

    #[test]
    fn schedule_kind_cron_describe() {
        let now = Utc::now() + chrono::Duration::seconds(60);
        let kind = ScheduleKind::Cron {
            expression: "*/5 * * * *".to_string(),
            tz: None,
            next_run: now,
        };
        assert_eq!(kind.describe(), "cron: */5 * * * *");
    }

    #[test]
    fn schedule_kind_cron_advance_moves_next_run() {
        let expr = "*/5 * * * *"; // every 5 minutes
        let sched = parse_cron(expr).unwrap();
        let first = sched.upcoming(Utc).next().unwrap();
        let mut kind = ScheduleKind::Cron {
            expression: expr.to_string(),
            tz: None,
            next_run: first,
        };
        kind.advance();
        let next = match &kind {
            ScheduleKind::Cron { next_run, .. } => *next_run,
            _ => panic!("expected Cron"),
        };
        // next should be strictly after now (advance computed a new future time)
        assert!(next > Utc::now());
    }

    #[test]
    fn schedule_kind_cron_serde_roundtrip() {
        let now = Utc::now();
        let kind = ScheduleKind::Cron {
            expression: "0 9 * * 1-5".to_string(),
            tz: None,
            next_run: now,
        };
        let json = serde_json::to_string(&kind).unwrap();
        let back: ScheduleKind = serde_json::from_str(&json).unwrap();
        assert_eq!(back.describe(), "cron: 0 9 * * 1-5");
    }

    #[test]
    fn schedule_kind_cron_skip_to_future_moves_past_next_run() {
        // Simulate a next_run that is in the past.
        let past = Utc::now() - chrono::Duration::seconds(300);
        let mut kind = ScheduleKind::Cron {
            expression: "*/5 * * * *".to_string(),
            tz: None,
            next_run: past,
        };
        kind.skip_to_future();
        let next = kind.next_run().unwrap();
        assert!(
            next > Utc::now(),
            "next_run should be in the future after skip_to_future"
        );
    }

    #[test]
    fn char_boundary_iso_overflow() {
        // B14: the u64 multiply `val * multiplier` overflows for
        // PT18446744073709551615M (18446744073709551615 * 60 > u64::MAX);
        // the old unchecked arithmetic panicked in debug.
        assert_eq!(parse_iso_duration("PT18446744073709551615M"), None);
        // P200000000000D = 1.728e16 seconds, past `Duration::seconds`'s
        // i64/1000 bound; must parse (or refuse) without panicking.
        let huge = parse_iso_duration("P200000000000D");
        assert!(
            huge.is_some(),
            "P200000000000D parses to seconds without panicking"
        );

        let now = Utc::now();
        // Both of these overflow `TimeDelta`/`DateTime` and must return None.
        assert_eq!(
            checked_next_run(now, parse_iso_duration("P200000000000D").unwrap()),
            None,
            "1.728e16 seconds does not fit a TimeDelta"
        );
        assert_eq!(
            checked_next_run(now, parse_iso_duration("P100000000D").unwrap()),
            None,
            "8.64e12 seconds does not fit a DateTime from now"
        );
        // 100 years is still accepted.
        let secs = parse_iso_duration("P36500D").expect("P36500D parses");
        assert!(
            checked_next_run(now, secs).is_some(),
            "P36500D fits a DateTime"
        );
    }

    #[test]
    fn char_boundary_stored_interval_overflow() {
        // B14: a hand-edited schedules.json entry with a step that would
        // overflow must not panic advance/skip_to_future, and must park the
        // job at MAX_UTC so it never fires again instead of re-firing on
        // every tick.
        let mut kind = ScheduleKind::Every {
            interval_secs: u64::MAX,
            next_run: Utc::now() - chrono::Duration::seconds(60),
        };
        kind.advance();
        match &kind {
            ScheduleKind::Every { next_run, .. } => {
                assert_eq!(
                    *next_run,
                    DateTime::<Utc>::MAX_UTC,
                    "advance parks at MAX_UTC"
                );
            }
            _ => panic!("expected Every"),
        }

        let mut kind = ScheduleKind::Every {
            interval_secs: u64::MAX,
            next_run: Utc::now() - chrono::Duration::seconds(60),
        };
        kind.skip_to_future();
        match &kind {
            ScheduleKind::Every { next_run, .. } => {
                assert_eq!(
                    *next_run,
                    DateTime::<Utc>::MAX_UTC,
                    "skip_to_future parks at MAX_UTC"
                );
            }
            _ => panic!("expected Every"),
        }

        // MAX_UTC is not <= now, so take_due never fires it again.
        let (store, _path) = tmp_store();
        let job = ScheduledJob::new(
            "overflow-test".to_string(),
            ScheduleKind::Every {
                interval_secs: u64::MAX,
                next_run: DateTime::<Utc>::MAX_UTC,
            },
            ActionOn::Alert,
            None,
        );
        store.add(job).unwrap();
        assert!(
            store.take_due().is_empty(),
            "a parked Every job never re-fires"
        );
    }

    fn every_job(name: &str, interval_secs: i64, next_run: DateTime<Utc>) -> ScheduledJob {
        ScheduledJob::new(
            name.to_string(),
            ScheduleKind::Every {
                interval_secs: interval_secs as u64,
                next_run,
            },
            ActionOn::Alert,
            None,
        )
    }

    fn cron_job(name: &str, expression: &str, next_run: DateTime<Utc>) -> ScheduledJob {
        cron_job_with_tz(name, expression, None, next_run)
    }

    fn cron_job_with_tz(
        name: &str,
        expression: &str,
        tz: Option<&str>,
        next_run: DateTime<Utc>,
    ) -> ScheduledJob {
        ScheduledJob::new(
            name.to_string(),
            ScheduleKind::Cron {
                expression: expression.to_string(),
                tz: tz.map(str::to_string),
                next_run,
            },
            ActionOn::Alert,
            None,
        )
    }

    fn once_job(name: &str, at: DateTime<Utc>) -> ScheduledJob {
        ScheduledJob::new(
            name.to_string(),
            ScheduleKind::Once { at },
            ActionOn::Alert,
            None,
        )
    }

    fn every_next_run(job: &ScheduledJob) -> DateTime<Utc> {
        match &job.kind {
            ScheduleKind::Every { next_run, .. } => *next_run,
            _ => panic!("expected Every"),
        }
    }

    #[test]
    fn recover_interrupted_skips_a_running_every_job_to_its_next_slot() {
        let (_home, _dir) = crate::test_home();
        let (store, path) = tmp_store();

        let fired_slot = Utc::now() - chrono::Duration::seconds(6 * 86400 + 10);
        let job = every_job("interrupted-every", 300, fired_slot);
        store.add(job).unwrap();
        let due = store.take_due();
        assert_eq!(due.len(), 1, "the job fires so it can be left Running");

        let reloaded = ScheduleStore::load_or_create(path.clone()).unwrap();
        let recovered = reloaded.recover_interrupted();
        assert_eq!(recovered, vec!["interrupted-every".to_string()]);

        let jobs = reloaded.list();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].status, JobStatus::Pending);
        let next = every_next_run(&jobs[0]);
        assert!(
            next > Utc::now(),
            "next_run should be in the future after recovery"
        );
        assert_ne!(
            next, fired_slot,
            "recovery pushes to a later slot than the fired one"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn recover_interrupted_skips_a_running_cron_job_to_its_next_slot() {
        let (_home, _dir) = crate::test_home();
        let (store, path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = cron_job("interrupted-cron", "*/5 * * * *", past);
        store.add(job).unwrap();
        let due = store.take_due();
        assert_eq!(due.len(), 1, "the job fires so it can be left Running");

        let reloaded = ScheduleStore::load_or_create(path.clone()).unwrap();
        let recovered = reloaded.recover_interrupted();
        assert_eq!(recovered, vec!["interrupted-cron".to_string()]);

        let jobs = reloaded.list();
        assert_eq!(jobs[0].status, JobStatus::Pending);
        let next = match &jobs[0].kind {
            ScheduleKind::Cron { next_run, .. } => *next_run,
            _ => panic!("expected Cron"),
        };
        assert!(
            next > Utc::now(),
            "next_run should be in the future after recovery"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn recover_interrupted_fails_a_running_once_job() {
        let (_home, _dir) = crate::test_home();
        let (store, path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = once_job("interrupted-once", past);
        store.add(job).unwrap();
        let due = store.take_due();
        assert_eq!(due.len(), 1, "the job fires so it can be left Running");

        let reloaded = ScheduleStore::load_or_create(path.clone()).unwrap();
        let recovered = reloaded.recover_interrupted();
        assert_eq!(recovered, vec!["interrupted-once".to_string()]);
        assert_eq!(
            reloaded.list()[0].status,
            JobStatus::Failed("daemon restarted mid-run".to_string())
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn recover_interrupted_leaves_other_statuses_alone() {
        let (store, path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let future = Utc::now() + chrono::Duration::seconds(600);
        let mut pending = every_job("pending-job", 300, future);
        pending.status = JobStatus::Pending;
        let mut succeeded = once_job("succeeded-job", past);
        succeeded.status = JobStatus::Succeeded;
        let mut failed = once_job("failed-job", past);
        failed.status = JobStatus::Failed("boom".to_string());
        let mut cancelled = once_job("cancelled-job", past);
        cancelled.status = JobStatus::Cancelled;
        store.add(pending).unwrap();
        store.add(succeeded).unwrap();
        store.add(failed).unwrap();
        store.add(cancelled).unwrap();

        let recovered = store.recover_interrupted();
        assert!(recovered.is_empty(), "nothing Running: nothing recovered");

        let statuses: Vec<JobStatus> = store.list().iter().map(|j| j.status.clone()).collect();
        assert_eq!(
            statuses,
            vec![
                JobStatus::Pending,
                JobStatus::Succeeded,
                JobStatus::Failed("boom".to_string()),
                JobStatus::Cancelled,
            ],
            "every non-Running status is untouched"
        );

        // Idempotent: a second call finds nothing Running and changes nothing.
        let again = store.recover_interrupted();
        assert!(again.is_empty());
        assert_eq!(store.list().len(), 4);

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn a_recovered_job_is_not_due_on_the_next_tick() {
        let (_home, _dir) = crate::test_home();
        let (store, path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = every_job("recovered-every", 300, past);
        store.add(job).unwrap();
        store.take_due();

        let reloaded = ScheduleStore::load_or_create(path.clone()).unwrap();
        reloaded.recover_interrupted();
        assert!(
            reloaded.take_due().is_empty(),
            "a recovered job's next slot is genuinely in the future"
        );

        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn mark_done_failure_keeps_a_recurring_job_pending() {
        let (store, _path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let every = every_job("failing-every", 300, past);
        let every_id = store.add(every).unwrap();
        store.take_due();
        store.mark_done(&every_id, false, Some("boom".to_string()));
        let jobs = store.list();
        assert_eq!(jobs[0].status, JobStatus::Pending);
        assert!(every_next_run(&jobs[0]) > Utc::now());
        assert_eq!(jobs[0].last_error.as_deref(), Some("boom"));

        // Not due again until the slot: take_due is empty right after.
        assert!(store.take_due().is_empty());

        // A due failing recurring job fires again.
        let past2 = Utc::now() - chrono::Duration::seconds(10);
        let cron = cron_job("failing-cron", "*/5 * * * *", past2);
        let cron_id = store.add(cron).unwrap();
        store.take_due();
        store.mark_done(&cron_id, false, Some("boom".to_string()));
        let jobs = store.list();
        let cron_index = jobs.iter().position(|j| j.id == cron_id).unwrap();
        assert_eq!(jobs[cron_index].status, JobStatus::Pending);
        let next = match &jobs[cron_index].kind {
            ScheduleKind::Cron { next_run, .. } => *next_run,
            _ => panic!("expected Cron"),
        };
        assert!(next > Utc::now());
        assert_eq!(jobs[cron_index].last_error.as_deref(), Some("boom"));
    }

    #[test]
    fn mark_done_failure_ends_a_once_job_failed() {
        let (store, _path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = once_job("failing-once", past);
        let id = store.add(job).unwrap();
        store.take_due();
        store.mark_done(&id, false, Some("boom".to_string()));
        assert_eq!(
            store.list()[0].status,
            JobStatus::Failed("boom".to_string())
        );
    }

    #[test]
    fn a_terminal_failure_ends_a_recurring_job_failed() {
        let (store, _path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = every_job("refused-every", 300, past);
        let id = store.add(job).unwrap();
        store.take_due();
        store.mark_failed_terminal(&id, "refused: no longer supported".to_string());

        let jobs = store.list();
        assert_eq!(
            jobs[0].status,
            JobStatus::Failed("refused: no longer supported".to_string())
        );
        assert!(
            store.take_due().is_empty(),
            "a terminally failed job never fires again"
        );

        // Even when its slot passes, the status keeps it out of take_due.
        let due_after_slot = store.take_due();
        assert!(due_after_slot.is_empty());
    }

    #[test]
    fn mark_done_leaves_a_cancelled_job_cancelled() {
        let (_home, _dir) = crate::test_home();
        let (store, _path) = tmp_store();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let every = every_job("cancelled-every", 300, past);
        let every_id = store.add(every).unwrap();
        let once = once_job("cancelled-once", past);
        let once_id = store.add(once).unwrap();

        assert_eq!(store.take_due().len(), 2, "both jobs fire");

        assert!(store.cancel(&every_id).unwrap());
        assert!(store.cancel(&once_id).unwrap());

        store.mark_done(&every_id, true, None);
        store.mark_done(&once_id, true, None);

        let jobs = store.list();
        let every_out = jobs.iter().find(|j| j.id == every_id).unwrap();
        let once_out = jobs.iter().find(|j| j.id == once_id).unwrap();
        assert_eq!(
            every_out.status,
            JobStatus::Cancelled,
            "a cancelled recurring job stays cancelled"
        );
        assert_eq!(
            once_out.status,
            JobStatus::Cancelled,
            "a cancelled one-shot job stays cancelled"
        );
        assert_eq!(
            every_next_run(every_out),
            past,
            "a cancelled job's next_run is not advanced"
        );
        assert!(
            store.take_due().is_empty(),
            "a cancelled recurring job never fires again"
        );
    }

    #[test]
    fn loaded_zero_interval_job_is_failed() {
        let (_home, _dir) = crate::test_home();
        let path = std::env::temp_dir().join(format!("de_test_{}.json", Uuid::new_v4()));
        let now = Utc::now().to_rfc3339();
        let text = format!(
            r#"[{{
                "id": "00000000-0000-0000-0000-000000000000",
                "name": "zero-every",
                "kind": {{"type": "Every", "interval_secs": 0, "next_run": "{now}"}},
                "action": {{"type": "Alert"}},
                "runbook": null,
                "status": "Pending",
                "created_at": "{now}",
                "last_run": null
            }}]"#
        );
        std::fs::write(&path, text).unwrap();

        let store = ScheduleStore::load_or_create(path).unwrap();
        let jobs = store.list();
        assert_eq!(jobs.len(), 1, "the zero-interval job is kept");
        assert_eq!(jobs[0].name, "zero-every");
        match &jobs[0].status {
            JobStatus::Failed(msg) => {
                assert!(
                    msg.contains("interval"),
                    "message names the interval: {msg}"
                );
            }
            other => panic!("expected Failed, got {other:?}"),
        }
        assert!(
            store.take_due().is_empty(),
            "a failed zero-interval job never fires"
        );
    }

    #[test]
    fn zero_interval_skip_terminates() {
        let hour_ago = Utc::now() - chrono::Duration::hours(1);
        let mut kind = ScheduleKind::Every {
            interval_secs: 0,
            next_run: hour_ago,
        };

        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            kind.skip_to_future();
            let _ = tx.send(kind);
        });
        let finished = rx.recv_timeout(std::time::Duration::from_secs(5));
        let kind = finished.expect("skip_to_future on a zero interval must terminate within 5s");
        match &kind {
            ScheduleKind::Every { next_run, .. } => {
                assert!(
                    *next_run > Utc::now(),
                    "next_run is parked in the future (MAX_UTC)"
                );
            }
            _ => panic!("expected Every"),
        }
    }

    /// A hand-edited store can hold any id: the load-time warning must not
    /// byte-slice it (bug-10-1). Warn level is raised so the `log::warn!`
    /// arguments are evaluated, as they are in the daemon.
    #[test]
    fn loaded_zero_interval_job_with_a_short_id_does_not_panic() {
        let (_home, _dir) = crate::test_home();
        log::set_max_level(log::LevelFilter::Warn);
        let path = std::env::temp_dir().join(format!("de_test_{}.json", Uuid::new_v4()));
        let now = Utc::now().to_rfc3339();
        let job = |id: &str| {
            format!(
                r#"{{"id": "{id}", "name": "z-{id}",
                    "kind": {{"type": "Every", "interval_secs": 0, "next_run": "{now}"}},
                    "action": {{"type": "Alert"}}, "runbook": null, "status": "Pending",
                    "created_at": "{now}", "last_run": null}}"#
            )
        };
        std::fs::write(&path, format!("[{}, {}]", job("x"), job("aéééé"))).unwrap();

        let store = ScheduleStore::load_or_create(path.clone());
        let _ = std::fs::remove_file(&path);
        let jobs = store.expect("a short id loads").list();
        assert_eq!(jobs.len(), 2);
        for j in &jobs {
            assert!(
                matches!(j.status, JobStatus::Failed(_)),
                "{} is failed: {:?}",
                j.id,
                j.status
            );
        }
    }

    /// A save whose rename fails removes its own temp file: every save
    /// picks a fresh name, so a leftover would pile up (bug-10-1).
    #[test]
    fn a_failed_rename_leaves_no_temp_file() {
        let (_home, _dir) = crate::test_home();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("schedules.json");
        let store = ScheduleStore::load_or_create(path.clone()).unwrap();
        // A non-empty directory at the store's path: the rename fails.
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("keep"), "x").unwrap();

        let later = Utc::now() + chrono::Duration::seconds(600);
        assert!(
            store.add(every_job("r", 60, later)).is_err(),
            "the save fails"
        );

        let stray: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("schedules") && n.contains(".tmp"))
            .collect();
        assert!(stray.is_empty(), "no temp file is left: {stray:?}");
    }

    #[test]
    fn concurrent_saves_all_succeed() {
        let (store, path) = tmp_store();
        let store = std::sync::Arc::new(store);

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = every_job("contended", 300, past);
        let id = store.add(job).unwrap();
        let id = std::sync::Arc::new(id);

        let mut handles = Vec::new();
        for _ in 0..32 {
            let store = std::sync::Arc::clone(&store);
            let id = std::sync::Arc::clone(&id);
            handles.push(std::thread::spawn(move || {
                for _ in 0..300 {
                    store.cancel(&id)?;
                }
                Ok::<(), anyhow::Error>(())
            }));
        }
        for handle in handles {
            handle.join().unwrap().unwrap();
        }

        let text = std::fs::read_to_string(&path).unwrap();
        let parsed: Vec<ScheduledJob> = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].status, JobStatus::Cancelled);

        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap();
        let parent = path.parent().unwrap();
        let stray = std::fs::read_dir(parent)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.starts_with(stem) && name.contains(".tmp")
            })
            .count();
        assert_eq!(stray, 0, "no temp file is left next to the store");
    }

    #[test]
    fn zero_interval_job_is_refused_by_add() {
        let (_home, _dir) = crate::test_home();
        let (store, _path) = tmp_store();

        let now = Utc::now();
        let err = store.add(every_job("z", 0, now)).unwrap_err();
        let msg = format!("{err:#}");
        assert!(
            msg.contains("interval") && msg.contains('0'),
            "error names the zero interval: {msg}"
        );
        assert!(store.list().is_empty(), "the refused job is not stored");
    }

    #[test]
    fn failed_save_records_an_event() {
        let (_home, dir) = crate::test_home();
        let gone_dir = dir.path().join("vanishing");
        std::fs::create_dir_all(&gone_dir).unwrap();
        let store = ScheduleStore::load_or_create(gone_dir.join("schedules.json")).unwrap();

        let past = Utc::now() - chrono::Duration::seconds(10);
        let job = every_job("doomed", 300, past);
        let id = store.add(job).unwrap();
        store.take_due();

        std::fs::remove_dir_all(&gone_dir).unwrap();
        store.mark_done(&id, true, None);

        let mut found = false;
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("schedule_save_failed") {
                found = true;
            }
        });
        assert!(found, "a failed save records a schedule_save_failed event");
    }

    #[test]
    fn cron_tz_advance_keeps_the_zone() {
        // `advance` runs after every fire: it must evaluate in the job's
        // zone, or a zoned job drifts back to UTC after its first run.
        let tz: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let mut kind = ScheduleKind::Cron {
            expression: "0 5 * * *".to_string(),
            tz: Some("America/Los_Angeles".to_string()),
            next_run: Utc::now() - chrono::Duration::minutes(1),
        };
        kind.advance();
        let next = kind.next_run().expect("a cron job has a next run");
        assert!(next > Utc::now(), "advance moves the run into the future");
        assert_eq!(
            next.with_timezone(&tz).format("%H:%M").to_string(),
            "05:00",
            "the next run is 05:00 in the job's zone: {next}"
        );
    }

    #[test]
    fn cron_tz_fires_at_local_five_across_spring_forward() {
        let tz: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let after: DateTime<Utc> = "2027-03-12T16:00:00-08:00".parse().unwrap();
        let first = next_cron_after("0 5 * * *", Some(tz), after).expect("first run");
        assert_eq!(
            first.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-03-13T13:00:00Z",
            "05:00 PST on 03-13 is 13:00 UTC"
        );
        let second = next_cron_after("0 5 * * *", Some(tz), first).expect("second run");
        assert_eq!(
            second.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-03-14T12:00:00Z",
            "05:00 PDT on 03-14 is 12:00 UTC after spring-forward"
        );
    }

    #[test]
    fn cron_tz_fires_at_local_five_across_fall_back() {
        let tz: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let after: DateTime<Utc> = "2027-11-05T17:00:00-07:00".parse().unwrap();
        let first = next_cron_after("0 5 * * *", Some(tz), after).expect("first run");
        assert_eq!(
            first.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-11-06T12:00:00Z",
            "05:00 PDT on 11-06 is 12:00 UTC"
        );
        let second = next_cron_after("0 5 * * *", Some(tz), first).expect("second run");
        assert_eq!(
            second.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-11-07T13:00:00Z",
            "05:00 PST on 11-07 is 13:00 UTC after fall-back"
        );
    }

    #[test]
    fn cron_tz_skips_a_local_time_in_the_gap() {
        let tz: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let after: DateTime<Utc> = "2027-03-13T04:00:00-08:00".parse().unwrap();
        let next = next_cron_after("30 2 * * *", Some(tz), after).expect("next run");
        assert_eq!(
            next.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-03-15T09:30:00Z",
            "02:30 does not exist on 2027-03-14, so the job next fires on 03-15"
        );
    }

    #[test]
    fn cron_tz_fires_a_repeated_local_time_once() {
        let tz: chrono_tz::Tz = "America/Los_Angeles".parse().unwrap();
        let after: DateTime<Utc> = "2027-11-06T05:00:00-07:00".parse().unwrap();
        let first = next_cron_after("30 1 * * *", Some(tz), after).expect("first run");
        assert_eq!(
            first.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-11-07T08:30:00Z",
            "01:30 happens twice on 2027-11-07; the job fires once, at the earlier instant"
        );
        let second = next_cron_after("30 1 * * *", Some(tz), first).expect("second run");
        assert_eq!(
            second.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-11-08T09:30:00Z",
            "the next occurrence is the following day, not the repeated 09:30 instant"
        );
        // Asked from inside the repeated hour (01:00 PST, after the first
        // 01:30 has fired, as after a long run or a restart), `cron` yields
        // the repeated 01:30 PST; the helper must skip it.
        let inside: DateTime<Utc> = "2027-11-07T09:00:00Z".parse().unwrap();
        let from_inside = next_cron_after("30 1 * * *", Some(tz), inside).expect("next run");
        assert_eq!(
            from_inside.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-11-08T09:30:00Z",
            "the repeated 01:30 PST does not fire a second time"
        );
    }

    #[test]
    fn cron_without_tz_is_evaluated_in_utc() {
        let after: DateTime<Utc> = "2027-03-12T00:00:00Z".parse().unwrap();
        let next = next_cron_after("0 5 * * *", None, after).expect("next run");
        assert_eq!(
            next.to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
            "2027-03-12T05:00:00Z",
            "without a zone the cron is evaluated in UTC, unchanged from today"
        );
    }

    #[test]
    fn cron_tz_survives_a_save_and_load() {
        let (_home, dir) = crate::test_home();
        let path = dir.path().join("schedules.json");
        let store = ScheduleStore::load_or_create(path.clone()).unwrap();
        let job = cron_job_with_tz(
            "zoned",
            "0 5 * * *",
            Some("America/Los_Angeles"),
            Utc::now() + chrono::Duration::hours(1),
        );
        store.add(job).unwrap();
        let reloaded = ScheduleStore::load_or_create(path).unwrap();
        let jobs = reloaded.list();
        assert_eq!(jobs.len(), 1, "the zoned job persisted");
        assert_eq!(
            jobs[0].kind,
            ScheduleKind::Cron {
                expression: "0 5 * * *".to_string(),
                tz: Some("America/Los_Angeles".to_string()),
                next_run: jobs[0].kind.next_run().unwrap(),
            },
            "tz survives a save → load round trip"
        );
    }

    #[test]
    fn old_store_loads_jobs_as_inherit() {
        let (_home, dir) = crate::test_home();
        let path = dir.path().join("schedules.json");
        std::fs::write(
            &path,
            r#"[
  {
    "id": "11111111-1111-1111-1111-111111111111",
    "name": "legacy",
    "kind": {
      "type": "Cron",
      "expression": "0 5 * * *",
      "next_run": "2030-01-01T05:00:00Z"
    },
    "action": { "type": "Alert" },
    "runbook": null,
    "status": "Pending",
    "created_at": "2026-01-01T00:00:00Z",
    "last_run": null,
    "last_error": null
  }
]"#,
        )
        .unwrap();
        let store = ScheduleStore::load_or_create(path).unwrap();
        let jobs = store.list();
        assert_eq!(jobs.len(), 1, "the legacy job loads");
        assert_eq!(
            jobs[0].sandbox,
            JobSandbox::Inherit,
            "a job without a sandbox key loads as Inherit — today's behaviour"
        );
    }

    #[test]
    fn old_cron_job_without_tz_loads() {
        let (_home, dir) = crate::test_home();
        let path = dir.path().join("schedules.json");
        std::fs::write(
            &path,
            r#"[
  {
    "id": "11111111-1111-1111-1111-111111111111",
    "name": "legacy",
    "kind": {
      "type": "Cron",
      "expression": "0 5 * * *",
      "next_run": "2030-01-01T05:00:00Z"
    },
    "action": { "type": "Alert" },
    "runbook": null,
    "status": "Pending",
    "created_at": "2026-01-01T00:00:00Z",
    "last_run": null,
    "last_error": null
  }
]"#,
        )
        .unwrap();
        let store = ScheduleStore::load_or_create(path).unwrap();
        let jobs = store.list();
        assert_eq!(jobs.len(), 1, "the legacy job loads");
        assert!(
            matches!(jobs[0].status, JobStatus::Pending),
            "a job without a tz key stays Pending"
        );
        assert_eq!(
            jobs[0].kind,
            ScheduleKind::Cron {
                expression: "0 5 * * *".to_string(),
                tz: None,
                next_run: "2030-01-01T05:00:00Z".parse().unwrap(),
            },
            "the missing tz key deserializes to None"
        );
    }

    #[test]
    fn loaded_cron_job_with_an_unknown_tz_is_failed() {
        let (_home, dir) = crate::test_home();
        let path = dir.path().join("schedules.json");
        std::fs::write(
            &path,
            r#"[
  {
    "id": "22222222-2222-2222-2222-222222222222",
    "name": "martian",
    "kind": {
      "type": "Cron",
      "expression": "0 5 * * *",
      "tz": "Mars/Olympus",
      "next_run": "2030-01-01T05:00:00Z"
    },
    "action": { "type": "Alert" },
    "runbook": null,
    "status": "Pending",
    "created_at": "2026-01-01T00:00:00Z",
    "last_run": null,
    "last_error": null
  }
]"#,
        )
        .unwrap();
        let store = ScheduleStore::load_or_create(path).unwrap();
        let jobs = store.list();
        assert_eq!(jobs.len(), 1, "the job is kept, not dropped");
        match &jobs[0].status {
            JobStatus::Failed(msg) => {
                assert!(
                    msg.contains("Mars/Olympus"),
                    "the failure names the zone: {msg}"
                );
            }
            other => panic!("expected Failed, got {other:?}"),
        }
    }
}
