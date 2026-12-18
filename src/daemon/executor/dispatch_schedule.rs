//! `execute_tool_call`'s arms for the schedule tools: `ScheduleCommand`, `ListSchedules`, `CancelSchedule`, `DeleteSchedule`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::ScheduleCall;

#[allow(clippy::too_many_arguments)]
pub(super) async fn dispatch<C>(
    schedule: &ScheduleCall,
    call: &PendingCall,
    client: &mut C,
    session_id: Option<&str>,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let call_id = &call.id;
    match schedule {
        ScheduleCall::ScheduleCommand {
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
        } => {
            schedule::run_schedule_command(
                schedule::ScheduleArgs {
                    call_id,
                    name,
                    command,
                    is_script: *is_script,
                    run_at: run_at.as_deref(),
                    interval: interval.as_deref(),
                    runbook: runbook.as_deref(),
                    ghost_runbook: ghost_runbook.as_deref(),
                    cron: cron.as_deref(),
                    tz: tz.as_deref(),
                    sandbox: sandbox.as_deref(),
                },
                session_id,
                is_ghost,
                schedule_store,
                sessions,
                human,
                client,
            )
            .await
        }

        ScheduleCall::ListSchedules { .. } => schedule::list_schedules(schedule_store).await,

        ScheduleCall::CancelSchedule { job_id, .. } => {
            schedule::cancel_schedule(
                call_id,
                job_id,
                is_ghost,
                schedule_store,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }

        ScheduleCall::DeleteSchedule { job_id, .. } => {
            schedule::delete_schedule(
                call_id,
                job_id,
                is_ghost,
                schedule_store,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }

        ScheduleCall::UpdateSchedule { job_id, sandbox } => {
            schedule::update_schedule(
                call_id,
                job_id,
                sandbox,
                is_ghost,
                schedule_store,
                session_id,
                sessions,
                human,
                client,
            )
            .await
        }
    }
}
