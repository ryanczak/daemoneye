//! `execute_tool_call`'s arms for the schedule tools: `ScheduleCommand`, `ListSchedules`, `CancelSchedule`, `DeleteSchedule`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::ScheduleCall;

pub(super) async fn dispatch<W, R>(
    schedule: &ScheduleCall,
    call: &PendingCall,
    tx: &mut W,
    rx: &mut R,
    session_id: Option<&str>,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
) -> anyhow::Result<ToolCallOutcome>
where
    W: tokio::io::AsyncWriteExt + Unpin + Send,
    R: tokio::io::AsyncBufReadExt + Unpin + Send,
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
            ..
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
                },
                session_id,
                is_ghost,
                schedule_store,
                &mut super::client::StreamClient::new(tx, rx),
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
                &mut super::client::StreamClient::new(tx, rx),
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
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }
    }
}
