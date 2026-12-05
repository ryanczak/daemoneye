//! `execute_tool_call`'s arms for the script, runbook, kit and agent tools: `WriteScript`, `ListScripts`, `ReadScript`, `DeleteScript`, `WriteRunbook`, `DeleteRunbook`, `ReadRunbook`, `ListRunbooks`, `ReadKit`, `ListKits`, `WriteKit`, `DeleteKit`, `CreateAgent`, `ReadAgent`, `ListAgents`, `DeleteAgent`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::ArtifactCall;

pub(super) async fn dispatch<C>(
    call: &ArtifactCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    artifact_ctx: &knowledge::ArtifactCtx<'_>,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
{
    let session_id = artifact_ctx.session_id;
    match call {
        ArtifactCall::WriteScript {
            script_name,
            content,
        } => knowledge::write_script(id, script_name, content, artifact_ctx, client).await,

        ArtifactCall::ListScripts {} => knowledge::list_scripts().await,

        ArtifactCall::ReadScript { script_name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_script(script_name)))
        }

        ArtifactCall::DeleteScript { script_name } => {
            knowledge::delete_script(id, script_name, is_ghost, session_id, client).await
        }

        ArtifactCall::WriteRunbook { name, content } => {
            knowledge::write_runbook(id, name, content, artifact_ctx, client).await
        }

        ArtifactCall::DeleteRunbook { name } => {
            knowledge::delete_runbook(id, name, is_ghost, session_id, schedule_store, client).await
        }

        ArtifactCall::ReadRunbook { name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_runbook(name)))
        }

        ArtifactCall::ListRunbooks {} => knowledge::list_runbooks().await,

        ArtifactCall::ReadKit { name } => Ok(ToolCallOutcome::Result(knowledge::read_kit(name))),

        ArtifactCall::ListKits {} => knowledge::list_kits().await,

        ArtifactCall::WriteKit { name, content } => {
            let run = crate::shell::real_runner(
                crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string()),
            );
            let kits_dir = crate::config::kits_dir();
            knowledge::write_kit(id, name, content, artifact_ctx, &run, &kits_dir, client).await
        }

        ArtifactCall::DeleteKit { name } => {
            knowledge::delete_kit(id, name, artifact_ctx, &crate::config::kits_dir(), client).await
        }

        ArtifactCall::CreateAgent {
            name,
            description,
            prompt,
            model,
            sandbox,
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
                    sandbox: sandbox.as_deref(),
                    memory_namespace,
                    max_turns: *max_turns,
                    auto_approve_read_only: *auto_approve_read_only,
                    auto_approve_scripts,
                },
                artifact_ctx,
                client,
            )
            .await
        }

        ArtifactCall::ReadAgent { name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_agent(name)))
        }

        ArtifactCall::ListAgents {} => knowledge::list_agents_tool().await,

        ArtifactCall::DeleteAgent { name } => {
            knowledge::delete_agent(id, name, is_ghost, session_id, client).await
        }
    }
}
