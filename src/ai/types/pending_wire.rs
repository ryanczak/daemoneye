use serde_json::{Value, json};

use super::wire::ToolCall;
use super::{
    ArtifactCall, CallKind, ConfigCall, FileCall, MemoryCall, PendingCall, RunLogCall,
    ScheduleCall, ShellCall, SkillCall,
};

/// Serialize a tool-call argument object, omitting entries whose value is
/// JSON `null`. Optional parameters the model did not pass must not be
/// echoed back into conversation history: models imitate `"grep": null`
/// as the string `"null"` on later calls, which then filters pane reads
/// to lines containing "null".
fn args_to_string(mut v: Value) -> String {
    if let Value::Object(map) = &mut v {
        map.retain(|_, val| !val.is_null());
    }
    v.to_string()
}

impl PendingCall {
    pub fn to_tool_call(&self) -> ToolCall {
        let arguments = match &self.kind {
            CallKind::InvalidArgs { arguments, .. } => arguments.clone(),
            CallKind::Mcp { arguments, .. } => arguments.to_string(),
            _ => args_to_string(self.arguments_value()),
        };
        ToolCall {
            id: self.id().to_string(),
            thought_signature: self.thought_signature().map(str::to_string),
            name: self.wire_name().to_string(),
            arguments,
        }
    }

    fn arguments_value(&self) -> Value {
        if let Some(v) = self.shell_arguments_value() {
            return v;
        }
        if let Some(v) = self.knowledge_arguments_value() {
            return v;
        }
        match &self.kind {
            CallKind::Schedule(ScheduleCall::ScheduleCommand {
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
            }) => json!({
                "name": name,
                "command": command,
                "is_script": is_script,
                "run_at": run_at,
                "interval": interval,
                "runbook": runbook,
                "ghost_runbook": ghost_runbook,
                "cron": cron,
                "tz": tz,
                "sandbox": sandbox,
            }),
            CallKind::Schedule(ScheduleCall::ListSchedules { .. })
            | CallKind::Artifact(ArtifactCall::ListScripts { .. })
            | CallKind::Artifact(ArtifactCall::ListRunbooks { .. })
            | CallKind::Artifact(ArtifactCall::ListKits { .. })
            | CallKind::Artifact(ArtifactCall::ListAgents { .. })
            | CallKind::Artifact(ArtifactCall::ListRoles { .. })
            | CallKind::InvalidArgs { .. } => json!({}),
            CallKind::LoadTools { groups, .. } => json!({ "groups": groups }),
            CallKind::ActivateSkill { name, arguments } => match arguments {
                Some(arguments) => json!({ "name": name, "arguments": arguments }),
                None => json!({ "name": name }),
            },
            CallKind::TrialSandbox {
                target,
                kit_yaml,
                profile_toml,
            } => json!({
                "target": target,
                "kit_yaml": kit_yaml,
                "profile_toml": profile_toml,
            }),
            CallKind::ApplySandboxFit { target } => json!({ "target": target }),
            CallKind::RunSandbox {
                profile,
                command,
                timeout_secs,
            } => json!({
                "profile": profile,
                "command": command,
                "timeout_secs": timeout_secs,
            }),
            CallKind::Factory(call) => call.arguments(),
            CallKind::Skill(SkillCall::List {}) => json!({}),
            CallKind::Skill(SkillCall::Install { source, name }) => match name {
                Some(name) => json!({ "source": source, "name": name }),
                None => json!({ "source": source }),
            },
            CallKind::Skill(SkillCall::Update { name, r#ref, force }) => match r#ref {
                Some(r#ref) => json!({ "name": name, "ref": r#ref, "force": force }),
                None => json!({ "name": name, "force": force }),
            },
            CallKind::Skill(SkillCall::Remove { name }) => json!({ "name": name }),
            CallKind::Skill(SkillCall::Write {
                name,
                path,
                content,
            }) => match path {
                Some(path) => json!({ "name": name, "path": path, "content": content }),
                None => json!({ "name": name, "content": content }),
            },
            CallKind::Config(ConfigCall::FindConfigKeys { query }) => json!({ "query": query }),
            CallKind::Config(ConfigCall::RestartDaemon { cancel_running }) => {
                json!({ "cancel_running": cancel_running })
            }
            CallKind::Config(ConfigCall::ExplainConfigKey { key })
            | CallKind::Config(ConfigCall::UnsetConfig { key }) => json!({ "key": key }),
            CallKind::Config(ConfigCall::SetConfigSecret { key, move_literal }) => {
                json!({ "key": key, "move_literal": move_literal })
            }
            CallKind::Config(ConfigCall::SetConfig { key, value }) => {
                json!({ "key": key, "value": value })
            }
            CallKind::Schedule(ScheduleCall::CancelSchedule { job_id, .. })
            | CallKind::Schedule(ScheduleCall::DeleteSchedule { job_id, .. }) => {
                json!({ "id": job_id })
            }
            CallKind::Schedule(ScheduleCall::UpdateSchedule { job_id, sandbox }) => {
                json!({ "job_id": job_id, "sandbox": sandbox })
            }
            CallKind::Artifact(ArtifactCall::WriteScript {
                script_name,
                content,
                ..
            }) => json!({ "script_name": script_name, "content": content }),
            CallKind::Artifact(ArtifactCall::ReadScript { script_name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteScript { script_name, .. }) => {
                json!({ "script_name": script_name })
            }
            CallKind::File(FileCall::ReadFile {
                path,
                offset,
                limit,
                pattern,
                host,
            }) => json!({
                "path": path,
                "offset": offset,
                "limit": limit,
                "pattern": pattern,
                "host": host,
            }),
            CallKind::File(FileCall::EditFile {
                path,
                operation,
                old_string,
                new_string,
                content,
                dest_path,
                host,
                sudo,
            }) => json!({
                "path": path,
                "operation": operation,
                "old_string": old_string,
                "new_string": new_string,
                "content": content,
                "dest_path": dest_path,
                "host": host,
                "sudo": sudo,
            }),
            CallKind::Artifact(ArtifactCall::WriteRunbook { name, content, .. })
            | CallKind::Artifact(ArtifactCall::WriteKit { name, content, .. })
            | CallKind::Artifact(ArtifactCall::WriteRole { name, content, .. }) => {
                json!({ "name": name, "content": content })
            }
            CallKind::Artifact(ArtifactCall::DeleteRunbook { name, .. })
            | CallKind::Artifact(ArtifactCall::ReadRunbook { name, .. })
            | CallKind::Artifact(ArtifactCall::ReadKit { name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteKit { name, .. })
            | CallKind::Artifact(ArtifactCall::ReadAgent { name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteAgent { name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteRole { name, .. }) => {
                json!({ "name": name })
            }
            CallKind::RunLog(RunLogCall::RunLogTail { run_id, limit, .. }) => {
                json!({ "run_id": run_id, "limit": limit })
            }
            CallKind::RunLog(RunLogCall::RunLogSearch {
                run_id,
                query,
                limit,
                ..
            }) => json!({ "run_id": run_id, "query": query, "limit": limit }),
            CallKind::RunLog(RunLogCall::GetTurn { run_id, turn, .. }) => {
                json!({ "run_id": run_id, "turn": turn })
            }
            _ => unreachable!("all other variants handled by shell/knowledge helpers"),
        }
    }

    fn knowledge_arguments_value(&self) -> Option<Value> {
        let v = match &self.kind {
            CallKind::Memory(MemoryCall::AddMemory {
                key,
                value,
                category,
                ..
            }) => json!({ "key": key, "value": value, "category": category }),
            CallKind::Memory(MemoryCall::UpdateMemory {
                key,
                category,
                body,
                append,
                tags,
                summary,
                relates_to,
                expires,
                ..
            }) => json!({
                "key": key,
                "category": category,
                "body": body,
                "append": append,
                "tags": tags,
                "summary": summary,
                "relates_to": relates_to,
                "expires": expires,
            }),
            CallKind::Memory(MemoryCall::DeleteMemory { key, category, .. })
            | CallKind::Memory(MemoryCall::ReadMemory { key, category, .. }) => {
                json!({ "key": key, "category": category })
            }
            CallKind::Memory(MemoryCall::ListMemories { category, .. }) => {
                json!({ "category": category })
            }
            CallKind::Memory(MemoryCall::SearchRepository { query, kind, .. }) => {
                json!({ "query": query, "kind": kind })
            }
            CallKind::Memory(MemoryCall::RecallContext {
                query,
                turn_start,
                turn_end,
                scope,
                ..
            }) => json!({
                "query": query,
                "turn_start": turn_start,
                "turn_end": turn_end,
                "scope": scope,
            }),
            CallKind::SpawnGhost {
                runbook,
                message,
                agent,
                host,
                ..
            } => json!({
                "runbook": runbook,
                "message": message,
                "agent": agent,
                "host": host,
            }),
            CallKind::Artifact(ArtifactCall::CreateAgent(call)) => json!({
                "name": call.name,
                "description": call.description,
                "prompt": call.prompt,
                "model": call.model,
                "sandbox": call.sandbox,
                "memory_namespace": call.memory_namespace,
                "max_turns": call.max_turns,
                "auto_approve_read_only": call.auto_approve_read_only,
                "auto_approve_scripts": call.auto_approve_scripts,
                "read_namespaces": call.read_namespaces,
                "skills": call.skills,
                "tools_allow": call.tools_allow,
                "tools_deny": call.tools_deny,
            }),
            CallKind::Memory(MemoryCall::AwaitAgentResult {
                job_id,
                agent_name,
                timeout_secs,
                ..
            }) => json!({
                "job_id": job_id,
                "agent_name": agent_name,
                "timeout_secs": timeout_secs,
            }),
            _ => return None,
        };
        Some(v)
    }

    fn shell_arguments_value(&self) -> Option<Value> {
        let v = match &self.kind {
            CallKind::Foreground {
                cmd,
                shell,
                host,
                timeout_secs,
                interactive,
                ..
            } => json!({
                "command": cmd,
                "background": false,
                "interactive": interactive,
                "shell": shell,
                "host": host,
                "timeout_secs": timeout_secs,
            }),
            CallKind::Background { cmd, host, .. } => json!({
                "command": cmd,
                "background": true,
                "host": host,
            }),
            CallKind::Shell(ShellCall::WatchShell {
                shell,
                timeout_secs,
                pattern,
                background,
            }) => json!({
                "shell": shell,
                "timeout_secs": timeout_secs,
                "pattern": pattern,
                "background": background,
            }),
            CallKind::SendInput {
                shell,
                text,
                keys,
                paste,
                enter,
                ..
            } => {
                // Every field goes back in: a resumed or replayed history
                // that dropped `keys` or `paste` would re-run a different
                // call from the one the user approved.
                json!({
                    "shell": shell,
                    "text": text,
                    "keys": keys,
                    "paste": paste,
                    "enter": enter,
                })
            }
            CallKind::Shell(ShellCall::ListShellLogs { since, limit }) => {
                json!({ "since": since, "limit": limit })
            }
            CallKind::Shell(ShellCall::ReadShellLog {
                log,
                command_index,
                lines,
                filter,
            }) => json!({
                "log": log,
                "command_index": command_index,
                "lines": lines,
                "filter": filter,
            }),
            CallKind::GetShellContext { .. } => json!({}),
            CallKind::Shell(ShellCall::ListShells { scope }) => json!({ "scope": scope }),
            CallKind::Shell(ShellCall::ReadShell {
                shell,
                lines,
                since_command,
                filter,
            }) => json!({
                "shell": shell,
                "lines": lines,
                "since_command": since_command,
                "filter": filter,
            }),
            CallKind::Shell(ShellCall::ReadShellScreen {
                shell,
                lines,
                scrollback,
                pattern,
                annotated,
                wait_for,
                settle_ms,
                timeout_secs,
                background,
            }) => json!({
                "shell": shell,
                "lines": lines,
                "scrollback": scrollback,
                "pattern": pattern,
                "annotated": annotated,
                "wait_for": wait_for,
                "settle_ms": settle_ms,
                "timeout_secs": timeout_secs,
                "background": background,
            }),
            CallKind::Shell(ShellCall::FindInShells { pattern, scope }) => json!({
                "pattern": pattern,
                "scope": scope,
            }),
            CallKind::OpenShell {
                host,
                rows,
                cols,
                sandbox,
                agent,
            } => json!({
                "host": host,
                "rows": rows,
                "cols": cols,
                "sandbox": sandbox,
                "agent": agent,
            }),
            CallKind::InspectSandbox { shell } => json!({ "shell": shell }),
            CallKind::ListSandboxes { .. } => json!({}),
            CallKind::StopSandbox { name } | CallKind::RemoveSandbox { name } => {
                json!({ "name": name })
            }
            CallKind::PublishPort { shell, spec } | CallKind::UnpublishPort { shell, spec } => {
                json!({
                    "shell": shell,
                    "spec": spec,
                })
            }
            CallKind::SaveTemplate { shell, tag } => {
                json!({
                    "shell": shell,
                    "tag": tag,
                })
            }
            CallKind::Shell(ShellCall::CloseShell { shell }) => json!({ "shell": shell }),
            _ => return None,
        };
        Some(v)
    }
}
