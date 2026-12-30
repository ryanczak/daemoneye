use super::{
    ArtifactCall, CallKind, ConfigCall, FileCall, MemoryCall, PendingCall, RunLogCall,
    ScheduleCall, ShellCall, SkillCall,
};

impl PendingCall {
    /// Returns a short human-readable argument summary for the `ToolStarted` event.
    pub fn summary(&self) -> String {
        if let Some(s) = self.shell_summary() {
            return s;
        }
        match &self.kind {
            CallKind::Schedule(ScheduleCall::CancelSchedule { job_id, .. })
            | CallKind::Schedule(ScheduleCall::DeleteSchedule { job_id, .. }) => job_id.clone(),
            CallKind::Schedule(ScheduleCall::ScheduleCommand { name, .. }) => name.clone(),
            CallKind::Schedule(ScheduleCall::UpdateSchedule { job_id, sandbox }) => {
                format!("{job_id} sandbox={sandbox}")
            }
            CallKind::Artifact(ArtifactCall::ReadScript { script_name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteScript { script_name, .. }) => {
                script_name.clone()
            }
            CallKind::File(FileCall::ReadFile {
                path,
                offset,
                limit,
                pattern,
                ..
            }) => {
                let mut s = path.clone();
                match (offset, limit) {
                    (Some(o), Some(l)) if *o > 0 || *l > 0 => {
                        s.push_str(&format!(" lines={}-{}", o, o + l));
                    }
                    (Some(o), None) if *o > 0 => {
                        s.push_str(&format!(" offset={o}"));
                    }
                    _ => {}
                }
                if let Some(pat) = pattern {
                    s.push_str(&format!(" grep=\"{pat}\""));
                }
                s
            }
            CallKind::Config(ConfigCall::RestartDaemon { cancel_running }) => {
                if *cancel_running {
                    "cancel_running=true".to_string()
                } else {
                    String::new()
                }
            }
            CallKind::Config(ConfigCall::FindConfigKeys { query }) => query.clone(),
            CallKind::Config(ConfigCall::ExplainConfigKey { key })
            | CallKind::Config(ConfigCall::UnsetConfig { key })
            | CallKind::Config(ConfigCall::SetConfigSecret { key, .. })
            | CallKind::Config(ConfigCall::SetConfig { key, .. }) => key.clone(),
            CallKind::Memory(MemoryCall::AddMemory { key, category, .. })
            | CallKind::Memory(MemoryCall::UpdateMemory { key, category, .. })
            | CallKind::Memory(MemoryCall::DeleteMemory { key, category, .. })
            | CallKind::Memory(MemoryCall::ReadMemory { key, category, .. }) => {
                format!("{category}/{key}")
            }
            CallKind::Memory(MemoryCall::ListMemories { category, .. }) => {
                category.as_deref().unwrap_or("all").to_string()
            }
            CallKind::Memory(MemoryCall::SearchRepository { query, .. }) => {
                let q = crate::util::truncate_chars(query, 40);
                format!("\"{q}\"")
            }
            CallKind::SpawnGhost { runbook, .. } => runbook.clone(),
            CallKind::Artifact(ArtifactCall::CreateAgent(call)) => call.name.clone(),
            CallKind::Artifact(ArtifactCall::ReadAgent { name, .. })
            | CallKind::Artifact(ArtifactCall::DeleteAgent { name, .. }) => name.clone(),
            CallKind::Artifact(ArtifactCall::ListAgents { .. })
            | CallKind::Artifact(ArtifactCall::ListRoles { .. }) => String::new(),
            CallKind::Memory(MemoryCall::AwaitAgentResult { job_id, .. }) => job_id.clone(),
            CallKind::LoadTools { groups, .. } => {
                format!("load_tools: {}", groups.join(", "))
            }
            CallKind::ActivateSkill { name, arguments } => match arguments {
                Some(arguments) => {
                    let q = crate::util::truncate_chars(arguments, 60);
                    format!("{name} \"{q}\"")
                }
                None => name.clone(),
            },
            CallKind::TrialSandbox { target, .. } => target.clone(),
            CallKind::ApplySandboxFit { target } => target.clone(),
            CallKind::RunSandbox { command, .. } => {
                let q = crate::util::truncate_chars(command, 60);
                q.to_string()
            }
            CallKind::Factory(call) => call.summary(),
            CallKind::Skill(SkillCall::List {}) => String::new(),
            CallKind::Skill(SkillCall::Install { source, name }) => match name {
                Some(name) => format!("{source} name={name}"),
                None => source.clone(),
            },
            CallKind::Skill(SkillCall::Update { name, .. }) => name.clone(),
            CallKind::Skill(SkillCall::Remove { name }) => name.clone(),
            CallKind::Skill(SkillCall::Write { name, path, .. }) => match path {
                Some(path) => format!("{name} {path}"),
                None => name.clone(),
            },
            CallKind::RunLog(RunLogCall::RunLogTail { run_id, limit, .. }) => match limit {
                Some(n) => format!("tail {run_id} limit={n}"),
                None => format!("tail {run_id} (default limit)"),
            },
            CallKind::RunLog(RunLogCall::RunLogSearch { run_id, query, .. }) => {
                format!("search {run_id} \"{query}\"")
            }
            CallKind::RunLog(RunLogCall::GetTurn { run_id, turn, .. }) => {
                format!("turn {turn} of {run_id}")
            }
            CallKind::InvalidArgs { name, .. } => format!("invalid arguments for {name}"),
            CallKind::Mcp { name, arguments } => {
                let args = arguments.to_string();
                format!("{name} {}", crate::util::truncate_chars(&args, 120))
            }
            CallKind::Background { .. } | CallKind::File(FileCall::EditFile { .. }) => {
                self.named_target()
            }
            CallKind::Artifact(
                ArtifactCall::WriteScript { .. }
                | ArtifactCall::WriteRunbook { .. }
                | ArtifactCall::DeleteRunbook { .. }
                | ArtifactCall::ReadRunbook { .. }
                | ArtifactCall::WriteKit { .. }
                | ArtifactCall::DeleteKit { .. }
                | ArtifactCall::ReadKit { .. }
                | ArtifactCall::WriteRole { .. }
                | ArtifactCall::DeleteRole { .. },
            ) => self.artifact_name(),
            CallKind::Memory(MemoryCall::RecallContext { .. }) => self.recall_summary(),
            _ => String::new(),
        }
    }

    /// A background command names itself like the foreground one, with
    /// `background`; an edit names its operation and path, and the host
    /// when named.
    fn named_target(&self) -> String {
        match &self.kind {
            CallKind::Background { cmd, host } => {
                let q = crate::util::truncate_chars(cmd, 40);
                match host {
                    Some(h) => format!("\"{q}\" on {h} background"),
                    None => format!("\"{q}\" background"),
                }
            }
            CallKind::File(FileCall::EditFile {
                path,
                operation,
                dest_path,
                host,
                ..
            }) => {
                // Only a copy reads `dest_path`; naming it on any other
                // operation would name a file the call never touches.
                let target = match dest_path.as_deref() {
                    Some(dest) if operation == "copy" => format!("{path} to {dest}"),
                    _ => path.clone(),
                };
                match host {
                    Some(h) => format!("{operation} {target} on {h}"),
                    None => format!("{operation} {target}"),
                }
            }
            _ => String::new(),
        }
    }

    /// The script, runbook and kit writers and readers name the artifact.
    fn artifact_name(&self) -> String {
        match &self.kind {
            CallKind::Artifact(ArtifactCall::WriteScript { script_name, .. })
            | CallKind::Artifact(ArtifactCall::WriteRunbook {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::DeleteRunbook {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::ReadRunbook {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::WriteKit {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::DeleteKit {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::ReadKit {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::WriteRole {
                name: script_name, ..
            })
            | CallKind::Artifact(ArtifactCall::DeleteRole {
                name: script_name, ..
            }) => script_name.clone(),
            _ => String::new(),
        }
    }

    /// A recall names its query, or the turn range it spans.
    fn recall_summary(&self) -> String {
        let CallKind::Memory(MemoryCall::RecallContext {
            query,
            turn_start,
            turn_end,
            ..
        }) = &self.kind
        else {
            return String::new();
        };
        if let Some(q) = query.as_deref().filter(|q| !q.is_empty()) {
            let q = crate::util::truncate_chars(q, 40);
            return format!("\"{q}\"");
        }
        match (turn_start, turn_end) {
            (Some(a), Some(b)) => format!("turns {a}-{b}"),
            (Some(a), None) => format!("turns {a} on"),
            (None, Some(b)) => format!("turns up to {b}"),
            (None, None) => String::new(),
        }
    }

    fn shell_summary(&self) -> Option<String> {
        let s = match &self.kind {
            // A foreground run may name the shell it targets and the host it
            // runs on; both are what the user watching the line needs to know
            // — a panel that says only "run a command" for a remote command is
            // the wrong summary.
            CallKind::Foreground {
                cmd, shell, host, ..
            } => {
                let q = crate::util::truncate_chars(cmd, 40);
                match (shell, host) {
                    (Some(s), Some(h)) => format!("\"{q}\" in {s} on {h}"),
                    (Some(s), None) => format!("\"{q}\" in {s}"),
                    (None, Some(h)) => format!("\"{q}\" on {h}"),
                    (None, None) => format!("\"{q}\""),
                }
            }
            CallKind::Shell(ShellCall::WatchShell {
                shell,
                timeout_secs,
                pattern,
                background,
            }) => {
                let bg = if *background { " background" } else { "" };
                if let Some(pat) = pattern {
                    format!("{shell} pattern=\"{pat}\"{bg}")
                } else {
                    format!("{shell} {timeout_secs}s{bg}")
                }
            }
            CallKind::GetShellContext { .. } => String::new(),
            CallKind::Shell(ShellCall::ListShells { scope }) => scope.clone().unwrap_or_default(),
            // A close shows which shell; an open shows which host, when one
            // was named — the ordinary case is local, i.e. nothing to show.
            // A sandbox open names the profile and workload instead: that is
            // what the user watching the line needs to see.
            CallKind::OpenShell {
                sandbox: Some(p),
                agent,
                ..
            } => match agent {
                Some(a) => format!("sandbox={p} agent={a}"),
                None => format!("sandbox={p}"),
            },
            CallKind::OpenShell {
                host,
                rows: Some(r),
                cols: Some(c),
                ..
            } => format!("{host:?} rows={r} cols={c}"),
            CallKind::OpenShell { host, .. } => host.clone().unwrap_or_default(),
            CallKind::InspectSandbox { shell } => shell.clone(),
            CallKind::ListSandboxes { .. } => String::new(),
            CallKind::StopSandbox { name } | CallKind::RemoveSandbox { name } => name.clone(),
            CallKind::PublishPort { shell, spec } | CallKind::UnpublishPort { shell, spec } => {
                format!("{shell} {spec}")
            }
            CallKind::SaveTemplate { shell, tag } => format!("{shell} {tag}"),
            CallKind::Shell(ShellCall::CloseShell { shell })
            | CallKind::SendInput { shell, .. } => shell.clone(),
            CallKind::Shell(ShellCall::ReadShell {
                shell,
                lines,
                since_command,
                filter,
            }) => {
                let mut s = shell.clone();
                if let Some(n) = lines {
                    s.push_str(&format!(" lines={n}"));
                }
                if let Some(i) = since_command {
                    s.push_str(&format!(" since_command={i}"));
                }
                if let Some(f) = filter {
                    s.push_str(&format!(" filter=\"{f}\""));
                }
                s
            }
            CallKind::Shell(ShellCall::ReadShellScreen {
                shell,
                lines,
                scrollback,
                pattern,
                wait_for,
                settle_ms,
                background,
                ..
            }) => {
                let mut s = shell.clone();
                if let Some(n) = lines {
                    s.push_str(&format!(" lines={n}"));
                }
                if let Some(n) = scrollback {
                    s.push_str(&format!(" scrollback={n}"));
                }
                if let Some(p) = pattern {
                    s.push_str(&format!(" pattern=\"{p}\""));
                }
                if let Some(p) = wait_for {
                    s.push_str(&format!(" wait_for=\"{p}\""));
                }
                if let Some(n) = settle_ms {
                    s.push_str(&format!(" settle_ms={n}"));
                }
                if *background {
                    s.push_str(" background");
                }
                s
            }
            CallKind::Shell(ShellCall::FindInShells { pattern, scope }) => match scope {
                Some(s) => format!("/{pattern}/ scope={s}"),
                None => format!("/{pattern}/"),
            },
            CallKind::Shell(ShellCall::ListShellLogs { since, limit }) => match (since, limit) {
                (Some(s), Some(l)) => format!("since {s} limit={l}"),
                (Some(s), None) => format!("since {s}"),
                (None, Some(l)) => format!("limit={l}"),
                (None, None) => String::new(),
            },
            CallKind::Shell(ShellCall::ReadShellLog {
                log,
                command_index,
                lines,
                filter,
            }) => {
                let mut s = log.clone();
                if let Some(i) = command_index {
                    s.push_str(&format!(" command_index={i}"));
                }
                if let Some(n) = lines {
                    s.push_str(&format!(" lines={n}"));
                }
                if let Some(f) = filter {
                    s.push_str(&format!(" filter=\"{f}\""));
                }
                s
            }
            _ => return None,
        };
        Some(s)
    }
}
