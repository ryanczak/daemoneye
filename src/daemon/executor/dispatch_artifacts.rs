//! `execute_tool_call`'s arms for the script, runbook and agent tools: `WriteScript`, `ListScripts`, `ReadScript`, `DeleteScript`, `WriteRunbook`, `DeleteRunbook`, `ReadRunbook`, `ListRunbooks`, `CreateAgent`, `ReadAgent`, `ListAgents`, `DeleteAgent`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::ArtifactCall;

pub(super) async fn dispatch<W, R>(
    call: &ArtifactCall,
    id: &str,
    tx: &mut W,
    rx: &mut R,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    artifact_ctx: &knowledge::ArtifactCtx<'_>,
) -> anyhow::Result<ToolCallOutcome>
where
    W: tokio::io::AsyncWriteExt + Unpin + Send,
    R: tokio::io::AsyncBufReadExt + Unpin + Send,
{
    let session_id = artifact_ctx.session_id;
    match call {
        ArtifactCall::WriteScript {
            script_name,
            content,
        } => {
            knowledge::write_script(
                id,
                script_name,
                content,
                artifact_ctx,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }

        ArtifactCall::ListScripts {} => knowledge::list_scripts().await,

        ArtifactCall::ReadScript { script_name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_script(script_name)))
        }

        ArtifactCall::DeleteScript { script_name } => {
            knowledge::delete_script(
                id,
                script_name,
                is_ghost,
                session_id,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }

        ArtifactCall::WriteRunbook { name, content } => {
            knowledge::write_runbook(
                id,
                name,
                content,
                artifact_ctx,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }

        ArtifactCall::DeleteRunbook { name } => {
            knowledge::delete_runbook(
                id,
                name,
                is_ghost,
                session_id,
                schedule_store,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }

        ArtifactCall::ReadRunbook { name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_runbook(name)))
        }

        ArtifactCall::ListRunbooks {} => knowledge::list_runbooks().await,

        ArtifactCall::CreateAgent {
            name,
            description,
            prompt,
            model,
            memory_namespace,
            max_turns,
            auto_approve_read_only,
            auto_approve_scripts,
        } => {
            knowledge::create_agent(
                knowledge::CreateAgentArgs {
                    id,
                    name,
                    description,
                    prompt,
                    model: model.as_deref(),
                    memory_namespace,
                    max_turns: *max_turns,
                    auto_approve_read_only: *auto_approve_read_only,
                    auto_approve_scripts,
                },
                artifact_ctx,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }

        ArtifactCall::ReadAgent { name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_agent(name)))
        }

        ArtifactCall::ListAgents {} => knowledge::list_agents_tool().await,

        ArtifactCall::DeleteAgent { name } => {
            knowledge::delete_agent(
                id,
                name,
                is_ghost,
                session_id,
                &mut super::client::StreamClient::new(tx, rx),
            )
            .await
        }
    }
}
