//! `execute_tool_call`'s arms for the schedule tools: `ScheduleCommand`, `ListSchedules`, `CancelSchedule`, `DeleteSchedule`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;

pub(super) async fn dispatch<W, R>(
    call: &PendingCall,
    tx: &mut W,
    rx: &mut R,
    session_id: Option<&str>,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
) -> anyhow::Result<ToolCallOutcome>
where
    W: tokio::io::AsyncWriteExt + Unpin,
    R: tokio::io::AsyncBufReadExt + Unpin,
{
    let call_id = &call.id;
    match &call.kind {
        CallKind::ScheduleCommand {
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
                tx,
                rx,
            )
            .await
        }

        CallKind::ListSchedules { .. } => schedule::list_schedules(schedule_store, tx).await,

        CallKind::CancelSchedule { job_id, .. } => {
            schedule::cancel_schedule(
                call_id,
                job_id,
                is_ghost,
                schedule_store,
                session_id,
                tx,
                rx,
            )
            .await
        }

        CallKind::DeleteSchedule { job_id, .. } => {
            schedule::delete_schedule(
                call_id,
                job_id,
                is_ghost,
                schedule_store,
                session_id,
                tx,
                rx,
            )
            .await
        }

        _ => anyhow::bail!("{} is not one of the schedule tools", call.tool_name()),
    }
}
