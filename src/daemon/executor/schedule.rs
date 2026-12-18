use super::ToolCallOutcome;
use crate::daemon::approval::gate::Gate;
use crate::daemon::session::SessionStore;
use crate::daemon::utils::log_event;
use crate::scheduler::{
    ActionOn, JobSandbox, JobStatus, ScheduleKind, ScheduleStore, ScheduledJob,
};
use std::sync::Arc;

pub(super) struct ScheduleArgs<'a> {
    pub call_id: &'a str,
    pub name: &'a str,
    pub command: &'a str,
    pub is_script: bool,
    pub run_at: Option<&'a str>,
    pub interval: Option<&'a str>,
    pub runbook: Option<&'a str>,
    pub ghost_runbook: Option<&'a str>,
    pub cron: Option<&'a str>,
    pub tz: Option<&'a str>,
    pub sandbox: Option<&'a str>,
}

fn invalid_interval(iso: &str) -> String {
    format!(
        "Invalid interval '{}'. Use ISO 8601 duration format, e.g. PT1M (1 minute), PT5M (5 minutes), PT1H (1 hour), P1D (1 day).",
        iso
    )
}

/// The `sandbox` argument the tool takes for a script job: `inherit`, `host`
/// or a configured profile name, or `None` (omit) for inherit. A ghost job
/// (`ghost_runbook`, or one inferred from an empty `command` and a `runbook`)
/// takes no `sandbox` at all, whatever its value.
fn resolve_sandbox_placement(
    sandbox: Option<&str>,
    action: &ActionOn,
    config: &crate::config::Config,
) -> Result<JobSandbox, String> {
    let Some(sandbox) = sandbox else {
        return Ok(JobSandbox::Inherit);
    };
    if matches!(action, ActionOn::Ghost { .. }) {
        return Err(format!(
            "Error: sandbox '{sandbox}' cannot be combined with ghost_runbook. \
             A ghost job's sandbox comes from its agent's sandbox setting, \
             not from schedule_command."
        ));
    }
    match sandbox {
        "inherit" => Ok(JobSandbox::Inherit),
        "host" => Ok(JobSandbox::Host),
        name => {
            if !config.sandbox.enabled {
                log::warn!(
                    "schedule_command: sandbox '{name}' recorded but the sandbox is disabled; \
                     the job will run on the host until [sandbox] enabled is set"
                );
            }
            if config.sandbox.profile.contains_key(name) {
                Ok(JobSandbox::Profile(name.to_string()))
            } else {
                let mut names: Vec<&str> =
                    config.sandbox.profile.keys().map(String::as_str).collect();
                names.sort_unstable();
                let known = if names.is_empty() {
                    "no profiles are configured".to_string()
                } else {
                    format!("configured profiles: {}", names.join(", "))
                };
                Err(format!(
                    "Error: unknown sandbox profile '{name}' ({known}). \
                     Use \"inherit\", \"host\", or a name under [sandbox.profile.*]."
                ))
            }
        }
    }
}

/// The clause appended to the approval panel's `action` text, saying where
/// a script job will run. With the sandbox disabled everything runs on the
/// host and there is no clause; a ghost job's sandbox comes from its agent,
/// so it gets none either.
fn sandbox_clause(
    action: &ActionOn,
    job_sandbox: &JobSandbox,
    config: &crate::config::Config,
) -> Option<String> {
    if !config.sandbox.enabled || !matches!(action, ActionOn::Script(_)) {
        return None;
    }
    let text = match job_sandbox {
        JobSandbox::Host => "runs on the host, unsandboxed".to_string(),
        JobSandbox::Inherit => match config.sandbox.script_profile.as_deref() {
            Some(profile) => format!("runs in sandbox profile '{profile}'"),
            None => "runs in the default sandbox (no network)".to_string(),
        },
        JobSandbox::Profile(name) => format!("runs in sandbox profile '{name}'"),
    };
    Some(format!("; {text}"))
}

/// The `next:` text for a job: UTC always, and for a zoned cron job the
/// local time in its zone too —
/// `2027-03-14 12:00 UTC (05:00 PDT America/Los_Angeles)`.
fn describe_next_run(kind: &ScheduleKind) -> Option<String> {
    let next = kind.next_run()?;
    let utc = next.format("%Y-%m-%d %H:%M UTC").to_string();
    if let ScheduleKind::Cron { tz: Some(zone), .. } = kind
        && let Ok(parsed) = zone.parse::<chrono_tz::Tz>()
    {
        let local = next.with_timezone(&parsed);
        return Some(format!("{} ({} {})", utc, local.format("%H:%M %Z"), zone));
    }
    Some(utc)
}

fn resolve_schedule_action(
    command: &str,
    is_script: bool,
    runbook: Option<&str>,
    ghost_runbook: Option<&str>,
) -> Result<(ActionOn, Option<String>), String> {
    if let Some(rb) = ghost_runbook {
        return Ok((
            ActionOn::Ghost {
                runbook: rb.to_string(),
            },
            None,
        ));
    }
    if command.is_empty() {
        if !is_script && let Some(rb) = runbook {
            // AI put the runbook name in the watchdog `runbook` field instead of `ghost_runbook`.
            // Infer ghost mode and clear the runbook field so it isn't misused as a watchdog key.
            log::warn!(
                "schedule_command: ghost_runbook not set but command is empty and runbook='{}'; \
                 inferring ghost mode. Use ghost_runbook for ghost jobs.",
                rb
            );
            return Ok((
                ActionOn::Ghost {
                    runbook: rb.to_string(),
                },
                None,
            ));
        }
        return Err("Error: command is empty and ghost_runbook is not set. \
             To schedule a Ghost Shell job set ghost_runbook to a runbook name. \
             To schedule a script job set command to a script name and is_script=true."
            .to_string());
    }
    if is_script {
        Ok((
            ActionOn::Script(command.to_string()),
            runbook.map(str::to_string),
        ))
    } else {
        Err(format!(
            "Error: raw command scheduling is not supported (got command={command:?} with is_script=false). \
             Write the script to ~/.daemoneye/scripts/ with write_script and schedule it with is_script=true, \
             or set ghost_runbook to schedule a Ghost Shell job."
        ))
    }
}

fn resolve_schedule_kind(
    cron: Option<&str>,
    interval: Option<&str>,
    run_at: Option<&str>,
    tz: Option<&str>,
) -> Result<ScheduleKind, String> {
    if let Some(_zone) = tz
        && cron.is_none()
    {
        return Err(
            "Invalid tz: a time zone applies only to a cron schedule. Set cron (e.g. '0 9 * * 1-5') alongside tz, or drop tz.".to_string(),
        );
    }
    if let Some(zone) = tz
        && zone.parse::<chrono_tz::Tz>().is_err()
    {
        return Err(format!(
            "Invalid tz '{}': not a known IANA time zone. Use a zone name like 'America/Los_Angeles' or 'Europe/Berlin'.",
            zone
        ));
    }
    if let Some(expr) = cron {
        match crate::scheduler::parse_cron(expr) {
            Ok(sched) => {
                let zone = tz.and_then(|z| z.parse::<chrono_tz::Tz>().ok());
                let next = match zone {
                    Some(tz) => {
                        crate::scheduler::next_cron_after(expr, Some(tz), chrono::Utc::now())
                    }
                    None => sched.upcoming(chrono::Utc).next(),
                };
                match next {
                    Some(next) => Ok(ScheduleKind::Cron {
                        expression: expr.to_string(),
                        tz: tz.map(str::to_string),
                        next_run: next,
                    }),
                    None => Err(format!(
                        "Cron expression '{}' has no future occurrences.",
                        expr
                    )),
                }
            }
            Err(e) => Err(format!(
                "Invalid cron expression '{}': {}. \
                 Use 5-field format: minute hour day-of-month month day-of-week. \
                 Example: '*/5 * * * *' (every 5 minutes).",
                expr, e
            )),
        }
    } else if let Some(iso) = interval {
        let Some(secs) = crate::scheduler::parse_iso_duration(iso) else {
            return Err(invalid_interval(iso));
        };
        let Some(next) = crate::scheduler::checked_next_run(chrono::Utc::now(), secs) else {
            return Err(invalid_interval(iso));
        };
        Ok(ScheduleKind::Every {
            interval_secs: secs,
            next_run: next,
        })
    } else if let Some(at_str) = run_at {
        let dt = chrono::DateTime::parse_from_rfc3339(at_str).map_err(|e| {
            format!(
                "Invalid run_at '{}': {}. Use ISO 8601 / RFC 3339 UTC datetime format, e.g. '2026-03-01T15:00:00Z'.",
                at_str, e
            )
        })?;
        Ok(ScheduleKind::Once {
            at: dt.with_timezone(&chrono::Utc),
        })
    } else {
        Ok(ScheduleKind::Once {
            at: chrono::Utc::now() + chrono::Duration::seconds(60),
        })
    }
}

pub(super) async fn run_schedule_command<C>(
    args: ScheduleArgs<'_>,
    session_id: Option<&str>,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let ScheduleArgs {
        call_id,
        name,
        command,
        is_script,
        run_at,
        interval,
        runbook,
        ghost_runbook,
        cron,
        tz,
        sandbox,
    } = args;
    let (action, runbook) =
        match resolve_schedule_action(command, is_script, runbook, ghost_runbook) {
            Ok(pair) => pair,
            Err(msg) => return Ok(ToolCallOutcome::Result(msg)),
        };
    let kind = match resolve_schedule_kind(cron, interval, run_at, tz) {
        Ok(k) => k,
        Err(msg) => return Ok(ToolCallOutcome::Result(msg)),
    };

    let config = crate::config::current();
    let job_sandbox = match resolve_sandbox_placement(sandbox, &action, &config) {
        Ok(s) => s,
        Err(msg) => return Ok(ToolCallOutcome::Result(msg)),
    };

    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot create scheduled jobs in a Ghost Shell (requires user approval)."
                .to_string(),
        ));
    }

    let action_text = match sandbox_clause(&action, &job_sandbox, &config) {
        Some(clause) => format!("{}{clause}", action.describe()),
        None => action.describe(),
    };
    let mut call = super::knowledge::artifact_gate::gate_call(
        super::knowledge::artifact_gate::Asker {
            id: call_id,
            session_id,
            human,
        },
        "schedule_command",
        Gate::Schedules,
        "create",
        name,
        "Schedule job",
        name.to_string(),
    );
    call.lines = vec![
        format!("kind: {}", kind.describe()),
        format!("action: {action_text}"),
    ];
    if let Err(outcome) = super::knowledge::artifact_gate::ask(&call, sessions, client).await? {
        log_event(
            "command_approval",
            serde_json::json!({
                "session": session_id.unwrap_or("-"),
                "mode": "schedule",
                "cmd": command,
                "decision": "denied",
            }),
        );
        return Ok(outcome);
    }
    {
        let mut job = ScheduledJob::new(name.to_string(), kind.clone(), action, runbook);
        job.sandbox = job_sandbox;
        match schedule_store.add(job) {
            Ok(job_id) => {
                log::info!("Job scheduled: '{}' ({})", name, &job_id[..8]);
                log_event(
                    "job_scheduled",
                    serde_json::json!({
                        "session": session_id.unwrap_or("-"),
                        "job_id": &job_id,
                        "job_name": name,
                        "kind": kind.describe(),
                    }),
                );
                Ok(ToolCallOutcome::Result(format!(
                    "Scheduled job '{}' created (id: {})",
                    name, job_id
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to schedule job: {}",
                e
            ))),
        }
    }
}

pub(super) async fn list_schedules(
    schedule_store: &Arc<ScheduleStore>,
) -> anyhow::Result<ToolCallOutcome> {
    let jobs = schedule_store.list();
    let count = jobs.len();
    if count == 0 {
        return Ok(ToolCallOutcome::Result("No scheduled jobs.".to_string()));
    }
    let mut lines = format!("{} scheduled job(s):\n", count);
    for j in &jobs {
        let next = if matches!(j.status, JobStatus::Pending) {
            describe_next_run(&j.kind)
        } else {
            None
        };
        let next = next.as_deref().unwrap_or("n/a");
        let last = j
            .last_run
            .map(|t| t.format("%Y-%m-%d %H:%M UTC").to_string());
        let last = last.as_deref().unwrap_or("never");
        let sandbox = match &j.sandbox {
            JobSandbox::Inherit => String::new(),
            other => format!(" sandbox: {},", other.as_str()),
        };
        lines.push_str(&format!(
            "- {} (id: {}): {}, status: {},{sandbox} next: {}, last: {}\n",
            j.name,
            j.id,
            j.kind.describe(),
            j.status.describe(),
            next,
            last
        ));
    }
    Ok(ToolCallOutcome::Result(lines))
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn cancel_schedule<C>(
    call_id: &str,
    job_id: &str,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    remove_schedule(
        call_id,
        job_id,
        is_ghost,
        schedule_store,
        session_id,
        sessions,
        human,
        false,
        client,
    )
    .await
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn delete_schedule<C>(
    call_id: &str,
    job_id: &str,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    remove_schedule(
        call_id,
        job_id,
        is_ghost,
        schedule_store,
        session_id,
        sessions,
        human,
        true,
        client,
    )
    .await
}

/// The three checks `update_schedule` and the CLI's `set` request share,
/// after the job lookup: a script job only, a resolvable sandbox value, and
/// a value that actually differs from the job's current one.
pub(crate) fn plan_sandbox_change(
    job: &ScheduledJob,
    sandbox: &str,
    config: &crate::config::Config,
) -> Result<JobSandbox, String> {
    if !matches!(job.action, ActionOn::Script(_)) {
        return Err(format!(
            "Error: job '{}' is not a script job ({}). Only a script job takes a sandbox: \
             a ghost job's sandbox comes from its agent.",
            job.name,
            job.action.describe()
        ));
    }
    let new_sandbox = resolve_sandbox_placement(Some(sandbox), &job.action, config)?;
    if job.sandbox == new_sandbox {
        return Err(format!(
            "Job '{}' already runs with sandbox '{}'; nothing to change.",
            job.name,
            job.sandbox.as_str()
        ));
    }
    Ok(new_sandbox)
}

/// The `update_schedule` tool: change one script job's sandbox, and nothing
/// else. Refused to ghosts, for an unknown id, a non-script job (a ghost
/// job's sandbox comes from its agent), an unknown profile, or a value
/// equal to the job's current one — each before any prompt.
#[allow(clippy::too_many_arguments)]
pub(super) async fn update_schedule<C>(
    call_id: &str,
    job_id: &str,
    sandbox: &str,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot update scheduled jobs in a Ghost Shell (requires user approval)."
                .to_string(),
        ));
    }
    let Some(job) = schedule_store.list().into_iter().find(|j| j.id == job_id) else {
        return Ok(ToolCallOutcome::Result(format!("Job {} not found", job_id)));
    };
    let config = crate::config::current();
    let new_sandbox = match plan_sandbox_change(&job, sandbox, &config) {
        Ok(s) => s,
        Err(msg) => return Ok(ToolCallOutcome::Result(msg)),
    };

    let clause = sandbox_clause(&job.action, &new_sandbox, &config).unwrap_or_default();
    let mut call = super::knowledge::artifact_gate::gate_call(
        super::knowledge::artifact_gate::Asker {
            id: call_id,
            session_id,
            human,
        },
        "update_schedule",
        Gate::Schedules,
        "update",
        &job.name,
        "Update scheduled job",
        job.name.clone(),
    );
    call.lines = vec![
        format!("kind: {}", job.kind.describe()),
        format!("action: {}", job.action.describe()),
        format!(
            "change: sandbox {} → {}{}",
            job.sandbox.as_str(),
            new_sandbox.as_str(),
            clause
        ),
    ];
    if let Err(outcome) = super::knowledge::artifact_gate::ask(&call, sessions, client).await? {
        log_event(
            "command_approval",
            serde_json::json!({
                "session": session_id.unwrap_or("-"),
                "mode": "schedule_update",
                "job_id": job_id,
                "decision": "denied",
            }),
        );
        return Ok(outcome);
    }

    match schedule_store.set_sandbox(job_id, new_sandbox.clone()) {
        Ok(true) => {
            log::info!(
                "Job sandbox updated: '{}' {} → {}",
                job.name,
                job.sandbox.as_str(),
                new_sandbox.as_str()
            );
            log_event(
                "schedule_updated",
                serde_json::json!({
                    "session": session_id.unwrap_or("-"),
                    "job_id": job_id,
                    "old": job.sandbox.as_str(),
                    "new": new_sandbox.as_str(),
                }),
            );
            Ok(ToolCallOutcome::Result(format!(
                "Updated job '{}': sandbox {} → {}",
                job.name,
                job.sandbox.as_str(),
                new_sandbox.as_str()
            )))
        }
        Ok(false) => Ok(ToolCallOutcome::Result(format!("Job {} not found", job_id))),
        Err(e) => Ok(ToolCallOutcome::Result(format!(
            "Failed to update job: {}",
            e
        ))),
    }
}

#[allow(clippy::too_many_arguments)]
async fn remove_schedule<C>(
    call_id: &str,
    job_id: &str,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    session_id: Option<&str>,
    sessions: &SessionStore,
    human: bool,
    delete: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let verb = if delete { "delete" } else { "cancel" };
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot cancel or delete scheduled jobs in a Ghost Shell (requires user approval)."
                .to_string(),
        ));
    }
    let Some(job) = schedule_store.list().into_iter().find(|j| j.id == job_id) else {
        return Ok(ToolCallOutcome::Result(format!("Job {} not found", job_id)));
    };
    let (name, kind, action) = (job.name.clone(), job.kind.describe(), job.action.describe());
    let (scope, title, tool) = if delete {
        ("delete", "Delete scheduled job", "delete_schedule")
    } else {
        ("cancel", "Cancel scheduled job", "cancel_schedule")
    };
    let mut call = super::knowledge::artifact_gate::gate_call(
        super::knowledge::artifact_gate::Asker {
            id: call_id,
            session_id,
            human,
        },
        tool,
        Gate::Schedules,
        scope,
        &name,
        title,
        name.clone(),
    );
    call.lines = vec![
        format!("kind: {kind}"),
        format!("action: {action}"),
        format!("job: {job_id}"),
    ];
    if let Err(outcome) = super::knowledge::artifact_gate::ask(&call, sessions, client).await? {
        log_event(
            "command_approval",
            serde_json::json!({
                "session": session_id.unwrap_or("-"),
                "mode": if delete { "schedule_delete" } else { "schedule_cancel" },
                "job_id": job_id,
                "decision": "denied",
            }),
        );
        return Ok(outcome);
    }

    let result = if delete {
        schedule_store.delete(job_id)
    } else {
        schedule_store.cancel(job_id)
    };
    match result {
        Ok(true) => {
            let short = &job_id[..job_id.len().min(8)];
            if delete {
                log::info!("Job deleted: {}", short);
                log_event(
                    "job_deleted",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "job_id": job_id }),
                );
            } else {
                log::info!("Job canceled: {}", short);
                log_event(
                    "job_canceled",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "job_id": job_id }),
                );
            }
            Ok(ToolCallOutcome::Result(if delete {
                format!("Job {} deleted permanently", short)
            } else {
                format!("Job {} cancelled", short)
            }))
        }
        Ok(false) => Ok(ToolCallOutcome::Result(format!("Job {} not found", job_id))),
        Err(e) => Ok(ToolCallOutcome::Result(format!(
            "Failed to {} job: {}",
            verb, e
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ipc::{ApprovalAnswer, Request, Response};

    #[test]
    fn resolve_schedule_action_supports_script_and_ghost_modes() {
        let (action, rb) = resolve_schedule_action("backup.sh", true, Some("disk-check"), None)
            .expect("script mode with watchdog runbook succeeds");
        assert!(matches!(action, ActionOn::Script(ref s) if s == "backup.sh"));
        assert_eq!(rb.as_deref(), Some("disk-check"));

        let (action, rb) = resolve_schedule_action("", false, None, Some("disk-alert"))
            .expect("explicit ghost_runbook mode succeeds");
        assert!(matches!(action, ActionOn::Ghost { ref runbook } if runbook == "disk-alert"));
        assert_eq!(rb, None);

        let (action, rb) = resolve_schedule_action("", false, Some("inferred-rb"), None)
            .expect("empty command with runbook infers ghost mode");
        assert!(matches!(action, ActionOn::Ghost { ref runbook } if runbook == "inferred-rb"));
        assert_eq!(rb, None);
    }

    #[test]
    fn resolve_schedule_action_refuses_raw_commands_and_empty_args() {
        let err = resolve_schedule_action("echo hi", false, None, None)
            .expect_err("raw command with is_script=false must be refused");
        assert!(
            err.contains("raw command scheduling is not supported")
                && err.contains("is_script=true"),
            "error guides the model to write_script + is_script=true: {err}"
        );

        let empty_err = resolve_schedule_action("", false, None, None)
            .expect_err("empty command without runbook must be refused");
        assert!(
            empty_err.contains("command is empty and ghost_runbook is not set"),
            "empty error names both missing parameters: {empty_err}"
        );
    }

    #[test]
    fn resolve_schedule_kind_validates_cron_interval_and_run_at() {
        let cron =
            resolve_schedule_kind(Some("*/5 * * * *"), None, None, None).expect("valid cron");
        assert!(matches!(cron, ScheduleKind::Cron { .. }));

        let bad_cron =
            resolve_schedule_kind(Some("not a cron"), None, None, None).expect_err("invalid cron");
        assert!(bad_cron.contains("Invalid cron expression"));

        let every =
            resolve_schedule_kind(None, Some("PT5M"), None, None).expect("valid ISO interval");
        assert!(matches!(
            every,
            ScheduleKind::Every {
                interval_secs: 300,
                ..
            }
        ));

        let bad_interval =
            resolve_schedule_kind(None, Some("5m"), None, None).expect_err("invalid interval");
        assert!(bad_interval.contains("Invalid interval '5m'"));

        let once = resolve_schedule_kind(None, None, Some("2026-03-01T15:00:00Z"), None)
            .expect("valid RFC 3339 run_at");
        assert!(matches!(once, ScheduleKind::Once { .. }));

        let bad_run_at = resolve_schedule_kind(None, None, Some("tomorrow at 3pm"), None)
            .expect_err("malformed run_at must be rejected instead of falling back to +60s");
        assert!(
            bad_run_at.contains("Invalid run_at 'tomorrow at 3pm'")
                && bad_run_at.contains("RFC 3339"),
            "error guides the model to RFC 3339 format: {bad_run_at}"
        );
    }

    #[test]
    fn schedule_command_refuses_an_unknown_tz() {
        let err = resolve_schedule_kind(Some("0 5 * * *"), None, None, Some("Mars/Olympus"))
            .expect_err("an unknown zone must be refused");
        assert!(
            err.contains("Mars/Olympus"),
            "the error names the unknown zone: {err}"
        );
    }

    #[test]
    fn schedule_command_refuses_tz_without_cron() {
        let err = resolve_schedule_kind(None, Some("PT5M"), None, Some("America/Los_Angeles"))
            .expect_err("a tz on a non-cron schedule must be refused");
        assert!(
            err.contains("cron"),
            "the error says tz applies only to cron: {err}"
        );
    }

    #[test]
    fn schedule_command_accepts_a_valid_tz_with_cron() {
        let kind =
            resolve_schedule_kind(Some("0 5 * * *"), None, None, Some("America/Los_Angeles"))
                .expect("a valid zone with a cron is accepted");
        match kind {
            ScheduleKind::Cron { tz, .. } => {
                assert_eq!(tz.as_deref(), Some("America/Los_Angeles"));
            }
            other => panic!("expected Cron, got {other:?}"),
        }
    }

    #[test]
    fn list_schedules_shows_a_zoned_next_run_in_both_zones() {
        let zoned = ScheduleKind::Cron {
            expression: "0 5 * * *".to_string(),
            tz: Some("America/Los_Angeles".to_string()),
            next_run: "2027-03-14T12:00:00Z".parse().unwrap(),
        };
        let text = describe_next_run(&zoned).expect("a pending job has a next run");
        assert!(
            text.contains("UTC") && text.contains("America/Los_Angeles"),
            "both zones are shown: {text}"
        );
        assert!(text.contains("05:00"), "the local time is shown: {text}");

        let unzoned = ScheduleKind::Cron {
            expression: "0 5 * * *".to_string(),
            tz: None,
            next_run: "2027-03-14T12:00:00Z".parse().unwrap(),
        };
        let text = describe_next_run(&unzoned).expect("a pending job has a next run");
        assert!(
            text.contains("UTC") && !text.contains("America/Los_Angeles"),
            "a job without a zone shows UTC only: {text}"
        );
    }

    #[tokio::test]
    async fn run_schedule_command_refuses_invalid_calls_before_prompting() {
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());

        // 1. Raw command (is_script=false) refused without writing a prompt.
        let outcome = run_schedule_command(
            ScheduleArgs {
                call_id: "c1",
                name: "raw-cmd",
                command: "rm -rf /tmp/foo",
                is_script: false,
                run_at: None,
                interval: Some("PT5M"),
                runbook: None,
                ghost_runbook: None,
                cron: None,
                tz: None,
                sandbox: None,
            },
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("refusal returns Ok(ToolCallOutcome)");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("raw command scheduling is not supported"));
        assert!(out.is_empty(), "no prompt sent on invalid action");
        assert!(store.list().is_empty(), "no job added to store");

        // 2. Malformed run_at refused without writing a prompt.
        let outcome = run_schedule_command(
            ScheduleArgs {
                call_id: "c2",
                name: "bad-time",
                command: "check.sh",
                is_script: true,
                run_at: Some("2026-03-01 15:00"),
                interval: None,
                runbook: None,
                ghost_runbook: None,
                cron: None,
                tz: None,
                sandbox: None,
            },
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("refusal returns Ok(ToolCallOutcome)");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("Invalid run_at '2026-03-01 15:00'"));
        assert!(out.is_empty(), "no prompt sent on invalid run_at");
        assert!(store.list().is_empty(), "no job added to store");
    }

    /// A `HOME` whose config declares `[sandbox]` with two profiles, so
    /// `config::current()` (uninstalled in tests: it re-reads the file per
    /// call) sees them.
    fn home_with_sandbox_profiles() -> (crate::TestHomeGuard, tempfile::TempDir) {
        let (guard, dir) = crate::test_home();
        let path = dir.path().join(".daemoneye/etc/config.toml");
        std::fs::write(
            &path,
            "[sandbox]\nenabled = true\nscript_profile = \"ci\"\n\
             [sandbox.profile.ci]\n\
             [sandbox.profile.nightly]\n",
        )
        .expect("write config");
        (guard, dir)
    }

    fn schedule_args<'a>(
        call_id: &'a str,
        command: &'a str,
        ghost_runbook: Option<&'a str>,
        sandbox: Option<&'a str>,
    ) -> ScheduleArgs<'a> {
        ScheduleArgs {
            call_id,
            name: "job",
            command,
            is_script: ghost_runbook.is_none(),
            run_at: Some("2027-03-01T15:00:00Z"),
            interval: None,
            runbook: None,
            ghost_runbook,
            cron: None,
            tz: None,
            sandbox,
        }
    }

    #[tokio::test]
    async fn schedule_command_refuses_an_unknown_sandbox_profile() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = run_schedule_command(
            schedule_args("c1", "check.sh", None, Some("nosuch")),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("refusal returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("unknown sandbox profile 'nosuch'")
                && msg.contains("configured profiles: ci, nightly"),
            "the refusal names the reason and the configured names: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent on an unknown profile");
        assert!(store.list().is_empty(), "no job added to store");
    }

    #[tokio::test]
    async fn schedule_command_refuses_sandbox_with_a_ghost_runbook() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = run_schedule_command(
            schedule_args("c1", "", Some("disk-alert"), Some("ci")),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("refusal returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("ghost_runbook") && msg.contains("agent's sandbox"),
            "the refusal names the conflict: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent on the conflict");
        assert!(store.list().is_empty(), "no job added to store");
    }

    #[tokio::test]
    async fn schedule_command_refuses_host_with_a_ghost_runbook() {
        let (_home, _dir) = home_with_sandbox_profiles();
        // An explicit ghost_runbook with the host keyword, and a ghost job
        // inferred from an empty command plus a runbook, with a profile.
        let explicit = schedule_args("c1", "", Some("disk-alert"), Some("host"));
        let inferred = ScheduleArgs {
            runbook: Some("disk-alert"),
            is_script: false,
            ..schedule_args("c2", "", None, Some("ci"))
        };
        for args in [explicit, inferred] {
            let store = Arc::new(ScheduleStore::new_empty());
            let mut out: Vec<u8> = Vec::new();
            let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
            let outcome = run_schedule_command(
                args,
                Some("sess-1"),
                false,
                &store,
                &SessionStore::default(),
                true,
                &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
            )
            .await
            .expect("refusal returns Ok");
            let ToolCallOutcome::Result(msg) = outcome else {
                panic!("expected Result");
            };
            assert!(
                msg.contains("ghost_runbook") && msg.contains("agent's sandbox"),
                "a ghost job takes no sandbox argument: {msg}"
            );
            assert!(out.is_empty(), "no prompt sent on the conflict");
            assert!(store.list().is_empty(), "no job added to store");
        }
    }

    #[tokio::test]
    async fn schedule_command_ghost_panel_has_no_sandbox_clause() {
        // The sandbox is enabled with a script_profile, which a script job's
        // panel would name; a ghost job's sandbox comes from its agent.
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = run_schedule_command(
            schedule_args("c1", "", Some("disk-alert"), None),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("denied approval returns Ok");
        let frame = approval_frame(&out);
        let action = frame
            .lines
            .iter()
            .find(|l| l.starts_with("action: "))
            .map(|l| l.trim_start_matches("action: ").to_string())
            .unwrap_or_default();
        assert!(
            !action.contains("sandbox") && !action.contains("unsandboxed"),
            "a ghost job's panel names no sandbox: {action}"
        );
    }

    #[tokio::test]
    async fn schedule_command_panel_names_the_host_case() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let outcome = run_schedule_command(
            schedule_args("c1", "check.sh", None, Some("host")),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("denied approval returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");
        assert!(store.list().is_empty(), "a denied prompt adds no job");
        let frame = approval_frame(&out);
        let action = frame
            .lines
            .iter()
            .find(|l| l.starts_with("action: "))
            .map(|l| l.trim_start_matches("action: ").to_string())
            .unwrap_or_default();
        assert!(
            action.contains("unsandboxed"),
            "the panel names the host case: {action}"
        );
    }

    #[tokio::test]
    async fn schedule_command_panel_names_a_profile_and_the_inherit_clause() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());

        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = run_schedule_command(
            schedule_args("c1", "check.sh", None, Some("ci")),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("profile leg returns Ok");
        let frame = approval_frame(&out);
        let action = frame
            .lines
            .iter()
            .find(|l| l.starts_with("action: "))
            .map(|l| l.trim_start_matches("action: ").to_string())
            .unwrap_or_default();
        assert!(
            action.contains("runs in sandbox profile 'ci'"),
            "the panel names the chosen profile: {action}"
        );

        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c2".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = run_schedule_command(
            schedule_args("c2", "check.sh", None, None),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("inherit leg returns Ok");
        let frame = approval_frame(&out);
        let action = frame
            .lines
            .iter()
            .find(|l| l.starts_with("action: "))
            .map(|l| l.trim_start_matches("action: ").to_string())
            .unwrap_or_default();
        assert!(
            action.contains("runs in sandbox profile 'ci'"),
            "inherit names the script_profile: {action}"
        );
    }

    #[tokio::test]
    async fn schedule_command_with_a_disabled_sandbox_sends_no_clause() {
        let (_home, dir) = crate::test_home();
        let path = dir.path().join(".daemoneye/etc/config.toml");
        std::fs::write(&path, "[sandbox]\nenabled = false\n").expect("write config");
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = run_schedule_command(
            schedule_args("c1", "check.sh", None, Some("host")),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("disabled-sandbox leg returns Ok");
        let frame = approval_frame(&out);
        let action = frame
            .lines
            .iter()
            .find(|l| l.starts_with("action: "))
            .map(|l| l.trim_start_matches("action: ").to_string())
            .unwrap_or_default();
        assert!(
            !action.contains("unsandboxed") && !action.contains("sandbox"),
            "no clause when the sandbox is disabled: {action}"
        );
    }

    #[test]
    fn list_schedules_shows_a_non_inherit_sandbox() {
        let store = Arc::new(ScheduleStore::new_empty());
        let mut job = ScheduledJob::new(
            "nightly".to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("check.sh".to_string()),
            None,
        );
        job.sandbox = JobSandbox::Host;
        store.add(job).unwrap();
        let mut job = ScheduledJob::new(
            "research".to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("scan.sh".to_string()),
            None,
        );
        job.sandbox = JobSandbox::Profile("researcher".to_string());
        store.add(job).unwrap();
        let outcome = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("test runtime")
            .block_on(list_schedules(&store))
            .expect("listing returns Ok");
        let ToolCallOutcome::Result(text) = outcome else {
            panic!("expected Result");
        };
        let nightly = text.lines().find(|l| l.contains("nightly")).expect("line");
        let research = text.lines().find(|l| l.contains("research")).expect("line");
        assert!(
            nightly.contains("sandbox: host,"),
            "the host job names its placement: {nightly}"
        );
        assert!(
            research.contains("sandbox: researcher,"),
            "the profile job names its placement: {research}"
        );
    }

    fn canned_reader(reply: &Request) -> tokio::io::BufReader<std::io::Cursor<Vec<u8>>> {
        tokio::io::BufReader::new(std::io::Cursor::new(
            format!("{}\n", serde_json::to_string(reply).unwrap()).into_bytes(),
        ))
    }

    #[allow(dead_code)]
    fn approval_frame(out: &[u8]) -> crate::ipc::ApprovalPromptFrame {
        let frames: Vec<crate::ipc::ApprovalPromptFrame> = String::from_utf8_lossy(out)
            .lines()
            .filter(|l| !l.trim().is_empty())
            .filter_map(|l| match serde_json::from_str::<Response>(l) {
                Ok(Response::ApprovalPrompt(frame)) => Some(frame),
                _ => None,
            })
            .collect();
        let [frame] = frames.as_slice() else {
            panic!("expected one ApprovalPrompt frame, got {frames:?}");
        };
        frame.clone()
    }

    fn test_store() -> (Arc<ScheduleStore>, String) {
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "nightly".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Alert,
                None,
            ))
            .unwrap();
        (store, job_id)
    }

    #[tokio::test]
    async fn delete_schedule_from_chat_asks_first() {
        let _guard = crate::test_home();
        // Denied leg.
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let outcome = delete_schedule(
            "c1",
            &job_id,
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("denial returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("denied"), "denied text: {msg}");
        let frame = approval_frame(&out);
        assert_eq!(
            frame.where_label.as_deref(),
            Some("nightly"),
            "the panel names the job"
        );
        assert_eq!(
            frame.session_offer.as_deref(),
            Some("delete"),
            "the offer is the delete scope"
        );
        assert_eq!(store.list().len(), 1, "job still listed after denial");

        // Approved leg.
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c2".to_string(),
            answer: ApprovalAnswer::Once,
        });
        let outcome = delete_schedule(
            "c2",
            &job_id,
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("approval returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("deleted permanently"), "deleted text: {msg}");
        assert!(store.list().is_empty(), "store empty after approval");
    }

    #[tokio::test]
    async fn cancel_schedule_from_chat_asks_first() {
        let _guard = crate::test_home();
        // Denied leg.
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let outcome = cancel_schedule(
            "c1",
            &job_id,
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("denial returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("denied"), "denied text: {msg}");
        let frame = approval_frame(&out);
        assert_eq!(
            frame.session_offer.as_deref(),
            Some("cancel"),
            "the offer is the cancel scope"
        );
        assert_eq!(
            store.list()[0].status,
            JobStatus::Pending,
            "job still Pending after denial"
        );

        // Approved leg.
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c2".to_string(),
            answer: ApprovalAnswer::Once,
        });
        let outcome = cancel_schedule(
            "c2",
            &job_id,
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("approval returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("cancelled"), "cancelled text: {msg}");
        assert_eq!(store.list().len(), 1, "cancelled job stays listed");
        assert_eq!(
            store.list()[0].status,
            JobStatus::Cancelled,
            "job status is Cancelled after approval"
        );
    }

    #[tokio::test]
    async fn schedule_removal_from_a_ghost_is_refused() {
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        for call_id in ["g1", "g2"] {
            let outcome = cancel_schedule(
                call_id,
                &job_id,
                true,
                &store,
                Some("sess-1"),
                &SessionStore::default(),
                true,
                &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
            )
            .await
            .expect("ghost refusal returns Ok");
            let ToolCallOutcome::Result(msg) = outcome else {
                panic!("expected Result");
            };
            assert!(msg.contains("Ghost Shell"), "ghost refusal text: {msg}");
            let outcome = delete_schedule(
                call_id,
                &job_id,
                true,
                &store,
                Some("sess-1"),
                &SessionStore::default(),
                true,
                &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
            )
            .await
            .expect("ghost refusal returns Ok");
            let ToolCallOutcome::Result(msg) = outcome else {
                panic!("expected Result");
            };
            assert!(msg.contains("Ghost Shell"), "ghost refusal text: {msg}");
        }
        assert!(out.is_empty(), "no prompt sent to a ghost");
        assert_eq!(store.list().len(), 1, "job unchanged after ghost refusal");
        assert_eq!(store.list()[0].status, JobStatus::Pending, "job unchanged");
    }

    #[tokio::test]
    async fn update_schedule_changes_the_sandbox_on_approval() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut job = ScheduledJob::new(
            "nightly".to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("check.sh".to_string()),
            None,
        );
        job.sandbox = JobSandbox::Inherit;
        let job_id = store.add(job).unwrap();
        let before = store.list()[0].clone();

        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Once,
        });
        let outcome = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("approval returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("host") && msg.contains("inherit"),
            "the result names the old and new values: {msg}"
        );
        let after = &store.list()[0];
        assert_eq!(after.sandbox, JobSandbox::Host, "sandbox changed to host");
        assert_eq!(after.status, before.status, "status unchanged");
        assert_eq!(after.kind, before.kind, "kind unchanged");
        assert_eq!(
            after.action.describe(),
            before.action.describe(),
            "action unchanged"
        );
    }

    #[tokio::test]
    async fn update_schedule_denied_changes_nothing() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "nightly".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Script("check.sh".to_string()),
                None,
            ))
            .unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let outcome = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("denial returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");
        assert_eq!(store.list()[0].sandbox, JobSandbox::Inherit, "unchanged");
    }

    #[tokio::test]
    async fn update_schedule_refuses_an_unknown_job() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "u1",
            "no-such-job",
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("unknown id returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("not found"), "not-found text: {msg}");
        assert!(out.is_empty(), "no prompt sent for an unknown id");
        assert!(store.list().is_empty(), "store unchanged");
    }

    #[tokio::test]
    async fn update_schedule_refuses_a_non_script_job() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "alert-job".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Alert,
                None,
            ))
            .unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("non-script refusal returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("not a script job"),
            "the refusal names the reason: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent for a non-script job");
        assert_eq!(
            store.list()[0].sandbox,
            JobSandbox::Inherit,
            "the stored job's sandbox is unchanged"
        );
    }

    #[tokio::test]
    async fn update_schedule_refuses_a_ghost_job() {
        // A ghost job takes no sandbox: its sandbox comes from its agent.
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "ghost-job".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Ghost {
                    runbook: "watchdog".to_string(),
                },
                None,
            ))
            .unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("ghost-job refusal returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("not a script job") && msg.contains("agent"),
            "the refusal names the reason: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent for a ghost job");
        assert_eq!(
            store.list()[0].sandbox,
            JobSandbox::Inherit,
            "the stored job's sandbox is unchanged"
        );
    }

    #[tokio::test]
    async fn update_schedule_refuses_an_unknown_profile() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "nightly".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Script("check.sh".to_string()),
                None,
            ))
            .unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "c1",
            &job_id,
            "nosuch",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("unknown profile returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("unknown sandbox profile 'nosuch'")
                && msg.contains("configured profiles: ci, nightly"),
            "the refusal names the reason and the configured names: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent for an unknown profile");
        assert_eq!(
            store.list()[0].sandbox,
            JobSandbox::Inherit,
            "store unchanged"
        );
    }

    #[tokio::test]
    async fn update_schedule_refuses_from_a_ghost_session() {
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "g1",
            &job_id,
            "host",
            true,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("ghost refusal returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("Ghost Shell"), "ghost refusal text: {msg}");
        assert!(out.is_empty(), "no prompt sent to a ghost");
        assert_eq!(store.list().len(), 1, "job unchanged after ghost refusal");
        assert_eq!(
            store.list()[0].sandbox,
            JobSandbox::Inherit,
            "the stored job's sandbox is unchanged"
        );
    }

    #[tokio::test]
    async fn update_schedule_refuses_an_already_set_value() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut job = ScheduledJob::new(
            "nightly".to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("check.sh".to_string()),
            None,
        );
        job.sandbox = JobSandbox::Host;
        let job_id = store.add(job).unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("no-change returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("already"),
            "the no-change result says so: {msg}"
        );
        assert!(out.is_empty(), "no prompt sent when nothing changes");
        assert_eq!(store.list()[0].sandbox, JobSandbox::Host, "unchanged");
    }

    #[tokio::test]
    async fn update_schedule_sends_the_change_apart_from_the_action() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let job_id = store
            .add(ScheduledJob::new(
                "nightly".to_string(),
                ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                ActionOn::Script("check.sh".to_string()),
                None,
            ))
            .unwrap();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = update_schedule(
            "c1",
            &job_id,
            "host",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("panel leg returns Ok");
        let frame = approval_frame(&out);
        assert_eq!(
            frame.where_label.as_deref(),
            Some("nightly"),
            "the panel names the job"
        );
        let line = |prefix: &str| {
            frame
                .lines
                .iter()
                .find(|l| l.starts_with(prefix))
                .map(|l| l[prefix.len()..].to_string())
                .unwrap_or_default()
        };
        assert_eq!(
            line("action: "),
            "script: check.sh",
            "the action is the job's own action, without the change"
        );
        assert_eq!(
            line("change: "),
            "sandbox inherit → host; runs on the host, unsandboxed",
            "the change names old and new, with the where-it-runs clause"
        );
    }

    #[tokio::test]
    async fn schedule_command_sends_no_change() {
        let (_home, _dir) = home_with_sandbox_profiles();
        let store = Arc::new(ScheduleStore::new_empty());
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "c1".to_string(),
            answer: ApprovalAnswer::Deny,
        });
        let _ = run_schedule_command(
            schedule_args("c1", "check.sh", None, None),
            Some("sess-1"),
            false,
            &store,
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("panel leg returns Ok");
        let frame = approval_frame(&out);
        assert!(
            frame.lines.iter().all(|l| !l.starts_with("change: ")),
            "a new-job prompt carries no change: {:?}",
            frame.lines
        );
    }

    #[tokio::test]
    async fn delete_schedule_refuses_a_reply_for_another_prompt() {
        let _guard = crate::test_home();
        let (store, job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut rx = canned_reader(&Request::ApprovalResponse {
            id: "other".to_string(),
            answer: ApprovalAnswer::Once,
        });
        let outcome = delete_schedule(
            "c1",
            &job_id,
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut rx),
        )
        .await
        .expect("mismatched-id reply returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(
            msg.contains("not approved") && msg.contains("another prompt"),
            "the mismatched reply is refused: {msg}"
        );
        assert_eq!(store.list().len(), 1, "job is still in the store");
    }

    #[tokio::test]
    async fn schedule_removal_of_an_unknown_id_sends_no_prompt() {
        let (store, _job_id) = test_store();
        let mut out: Vec<u8> = Vec::new();
        let mut empty_rx = tokio::io::BufReader::new(tokio::io::empty());
        let outcome = delete_schedule(
            "u1",
            "no-such-job",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("unknown id returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("not found"), "not-found text: {msg}");
        assert!(out.is_empty(), "no prompt sent for an unknown id");

        let outcome = cancel_schedule(
            "u2",
            "no-such-job",
            false,
            &store,
            Some("sess-1"),
            &SessionStore::default(),
            true,
            &mut crate::daemon::executor::client::StreamClient::new(&mut out, &mut empty_rx),
        )
        .await
        .expect("unknown id returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result");
        };
        assert!(msg.contains("not found"), "not-found text: {msg}");
        assert!(out.is_empty(), "no prompt sent for an unknown id");
    }
}

#[cfg(test)]
#[path = "schedule_gate_tests.rs"]
mod gate_tests;
