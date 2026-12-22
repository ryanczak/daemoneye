//! `execute_tool_call`'s arms for the script, runbook, kit, agent and role tools: `WriteScript`, `ListScripts`, `ReadScript`, `DeleteScript`, `WriteRunbook`, `DeleteRunbook`, `ReadRunbook`, `ListRunbooks`, `ReadKit`, `ListKits`, `WriteKit`, `DeleteKit`, `CreateAgent`, `ReadAgent`, `ListAgents`, `DeleteAgent`, `ListRoles`, `WriteRole`, `DeleteRole`.
//! A child module of `src/daemon/executor/mod.rs`.

use super::*;
use crate::ai::ArtifactCall;

#[allow(clippy::too_many_arguments)]
pub(super) async fn dispatch<C>(
    call: &ArtifactCall,
    id: &str,
    client: &mut C,
    is_ghost: bool,
    schedule_store: &Arc<ScheduleStore>,
    artifact_ctx: &knowledge::ArtifactCtx<'_>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::client::ToolClient,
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
                sessions,
                human,
                client,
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
                sessions,
                human,
                client,
            )
            .await
        }

        ArtifactCall::WriteRunbook { name, content } => {
            knowledge::write_runbook(id, name, content, artifact_ctx, sessions, human, client).await
        }

        ArtifactCall::DeleteRunbook { name } => {
            knowledge::delete_runbook(
                id,
                name,
                is_ghost,
                session_id,
                schedule_store,
                sessions,
                human,
                client,
            )
            .await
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
            knowledge::write_kit(
                id,
                name,
                content,
                artifact_ctx,
                &run,
                &kits_dir,
                sessions,
                human,
                client,
            )
            .await
        }

        ArtifactCall::DeleteKit { name } => {
            knowledge::delete_kit(
                id,
                name,
                artifact_ctx,
                &crate::config::kits_dir(),
                sessions,
                human,
                client,
            )
            .await
        }

        ArtifactCall::CreateAgent(call) => {
            knowledge::create_agent(
                knowledge::CreateAgentArgs {
                    id,
                    name: &call.name,
                    description: call.description.as_deref(),
                    prompt: call.prompt.as_deref(),
                    model: call.model.as_deref(),
                    sandbox: call.sandbox.as_deref(),
                    memory_namespace: call.memory_namespace.as_deref(),
                    max_turns: call.max_turns,
                    auto_approve_read_only: call.auto_approve_read_only,
                    auto_approve_scripts: call.auto_approve_scripts.as_deref(),
                    read_namespaces: call.read_namespaces.as_deref(),
                    skills: call.skills.as_deref(),
                    tools_allow: call.tools_allow.as_deref(),
                    tools_deny: call.tools_deny.as_deref(),
                },
                artifact_ctx,
                sessions,
                human,
                client,
            )
            .await
        }

        ArtifactCall::ReadAgent { name } => {
            Ok(ToolCallOutcome::Result(knowledge::read_agent(name)))
        }

        ArtifactCall::ListAgents {} => knowledge::list_agents_tool().await,

        ArtifactCall::DeleteAgent { name } => {
            knowledge::delete_agent(id, name, is_ghost, session_id, sessions, human, client).await
        }

        ArtifactCall::ListRoles {} => knowledge::roles::list_roles(is_ghost).await,

        ArtifactCall::WriteRole { name, content } => {
            knowledge::roles::write_role(id, name, content, artifact_ctx, sessions, human, client)
                .await
        }

        ArtifactCall::DeleteRole { name } => {
            knowledge::roles::delete_role(id, name, artifact_ctx, sessions, human, client).await
        }
    }
}
