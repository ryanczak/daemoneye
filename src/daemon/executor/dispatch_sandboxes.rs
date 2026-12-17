//! `inspect_sandbox` (M50 09b): a read tool reporting what a session's live
//! sandbox looks like from sbx's side. One deferred group, `sandboxes`.

use super::{SessionCtx, ToolCallOutcome, call_owner};
use crate::ai::filter::mask_sensitive;
use crate::ai::types::{CallKind, PendingCall};
use crate::shell::sbx::{
    PublishedPort, SandboxInspect, inspect_args, parse_inspect_json, parse_port_ls_json,
    port_ls_args,
};
use crate::shell::{Owner, SbxRunner, ShellRegistry, VmRun};

/// Render one sandbox inspection. `ports` are the published ports from
/// `sbx port ls`, in its order — never `inspect`'s own port strings.
pub(crate) fn render_inspect(
    shell_id: &str,
    profile: Option<&str>,
    inspect: &SandboxInspect,
    ports: &[PublishedPort],
) -> String {
    let profile_note = match profile {
        Some(p) => format!("(profile {p})"),
        None => "(no profile)".to_string(),
    };
    let mut out = format!(
        "sandbox {} {profile_note}, shell {}\n\
         state: {}, up {}\n\
         agent: {}\n\
         cpus: {}, memory: {}\n\
         workdir: {}\n\
         sessions: {}\n\
         kits: {}",
        inspect.name,
        shell_id,
        inspect.state,
        inspect.uptime,
        inspect.agent,
        inspect.cpus,
        inspect.memory,
        inspect.effective_working_dir,
        inspect.sessions,
        inspect.kits.join(", "),
    );
    if ports.is_empty() {
        out.push_str("\nports: none");
    } else {
        out.push_str("\nports:");
        for p in ports {
            out.push_str(&format!(
                "\n  {}:{} -> {}/{}",
                p.host_ip, p.host_port, p.sandbox_port, p.protocol
            ));
        }
    }
    out
}

/// First non-empty line of a failed sbx call, from `stderr` then `stdout`.
fn first_error_line(run: &VmRun) -> String {
    run.stderr
        .lines()
        .chain(run.stdout.lines())
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default()
        .to_string()
}

/// What the tool needs out of the record, copied under the registry lock
/// (`ShellRecord` itself is not `Clone`).
struct Target {
    owner_key: String,
    sandbox: Option<String>,
    profile: Option<String>,
    exited: bool,
}

fn target(reg: &ShellRegistry, shell: &str) -> Option<Target> {
    crate::shell::with_shells(reg, |store| {
        store.get(shell).map(|r| Target {
            owner_key: r.owner.key(),
            sandbox: r.sandbox.clone(),
            profile: r.profile.clone(),
            exited: r.exited_unix.is_some(),
        })
    })
}

/// The refusals, then the two sbx calls, the parse and the masked render.
pub(crate) async fn inspect_sandbox_with(
    reg: &ShellRegistry,
    run: &SbxRunner,
    shell: &str,
    caller: &Owner,
    is_ghost: bool,
) -> String {
    if is_ghost {
        return "Error: inspect_sandbox is not available to a Ghost Shell.".to_string();
    }
    let Some(record) = target(reg, shell) else {
        return crate::daemon::executor::knowledge::unknown_shell_error(reg, shell);
    };
    if record.exited {
        return crate::daemon::executor::knowledge::unknown_shell_error(reg, shell);
    }
    if record.owner_key != caller.key() && record.owner_key != Owner::User.key() {
        return format!(
            "Error: shell {shell} is not yours (it belongs to {}); \
             inspect_sandbox reads only this session's sandboxes.",
            record.owner_key
        );
    }
    let Some(name) = record.sandbox else {
        return format!("Error: shell {shell} is not a sandbox shell.");
    };
    let inspect_run = run(inspect_args(&name)).await;
    let inspect = if inspect_run.code != Some(0) {
        return format!(
            "Error: sbx inspect failed: {}",
            first_error_line(&inspect_run)
        );
    } else {
        match parse_inspect_json(&inspect_run.stdout) {
            Some(inspect) => inspect,
            None => {
                return format!(
                    "Error: sbx inspect failed: {}",
                    first_error_line(&inspect_run)
                );
            }
        }
    };
    let ports_run = run(port_ls_args(&name)).await;
    let ports = if ports_run.code != Some(0) {
        return format!(
            "Error: sbx port ls failed: {}",
            first_error_line(&ports_run)
        );
    } else {
        match parse_port_ls_json(&ports_run.stdout) {
            Some(ports) => ports,
            None => {
                return format!(
                    "Error: sbx port ls failed: {}",
                    first_error_line(&ports_run)
                );
            }
        }
    };
    mask_sensitive(&render_inspect(
        shell,
        record.profile.as_deref(),
        &inspect,
        &ports,
    ))
}

pub(super) async fn dispatch(
    call: &PendingCall,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let CallKind::InspectSandbox { shell } = &call.kind else {
        return Ok(ToolCallOutcome::Result(
            "Error: inspect_sandbox dispatch reached with a non-inspect call.".to_string(),
        ));
    };
    let caller = call_owner(is_ghost, ctx.session_id);
    let run = ctx.sandboxes.sbx_runner();
    let reg = ctx.shells;
    let shell = shell.clone();
    Ok(ToolCallOutcome::Result(
        inspect_sandbox_with(reg, &run, &shell, &caller, is_ghost).await,
    ))
}

#[cfg(test)]
mod tests {
    // ── inspect_sandbox (M50 09b)
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::{fake, run};
    use crate::shell::{ShellId, ShellRecord, with_shells};

    const INSPECT_WITH_PORTS: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/inspect-with-ports.json");
    const INSPECT: &str = include_str!("../../../tests/fixtures/sbx/v0.56.0/inspect.json");
    const PORT_LS_TWO: &str = include_str!("../../../tests/fixtures/sbx/v0.56.0/port-ls-two.json");
    const INSPECT_MISSING_STDERR: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/inspect-missing-stderr.txt");

    fn record(index: u32, owner: Owner, dedicated: bool, exited: bool) -> ShellRecord {
        ShellRecord {
            id: ShellId::from_index(index),
            owner,
            host: crate::host::HostId::Local,
            sandbox: None,
            profile: None,
            started_unix: 1,
            dedicated,
            exited_unix: if exited { Some(2) } else { None },
            last_foreground: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
        }
    }

    fn registry_with(records: Vec<ShellRecord>) -> ShellRegistry {
        let reg = ShellRegistry::default();
        with_shells(&reg, |store| {
            for r in records {
                store.insert(r.id.as_str().to_string(), r);
            }
        });
        reg
    }

    fn sandbox_record(
        index: u32,
        owner: Owner,
        sandbox: Option<String>,
        exited: bool,
    ) -> ShellRecord {
        ShellRecord {
            sandbox,
            ..record(index, owner, false, exited)
        }
    }

    fn fixture_inspect() -> SandboxInspect {
        parse_inspect_json(INSPECT_WITH_PORTS).unwrap()
    }

    fn fixture_ports() -> Vec<PublishedPort> {
        parse_port_ls_json(PORT_LS_TWO).unwrap()
    }

    #[test]
    fn render_inspect_names_everything() {
        let rendered = render_inspect("s3", Some("default"), &fixture_inspect(), &fixture_ports());
        assert_eq!(
            rendered,
            "sandbox m50-probe-ports (profile default), shell s3\n\
             state: running, up 4s\n\
             agent: shell\n\
             cpus: 1, memory: 1g\n\
             workdir: /home/agent/workspace\n\
             sessions: 0\n\
             kits: docker.io/sbx/shell@sha256:0644abf3258111ab8aa5e6378ba149bb987de2216f3649d70f31bd9f1d564acc\n\
             ports:\n\
             \x20 127.0.0.1:18081 -> 9090/tcp\n\
             \x20 127.0.0.1:32768 -> 8080/tcp4"
        );
    }

    #[test]
    fn render_inspect_with_no_ports_or_profile() {
        let inspect = parse_inspect_json(INSPECT).unwrap();
        let rendered = render_inspect("s3", None, &inspect, &[]);
        assert_eq!(
            rendered,
            "sandbox m50-probe-ports (no profile), shell s3\n\
             state: running, up 1s\n\
             agent: shell\n\
             cpus: 1, memory: 1g\n\
             workdir: /home/agent/workspace\n\
             sessions: 0\n\
             kits: docker.io/sbx/shell@sha256:0644abf3258111ab8aa5e6378ba149bb987de2216f3649d70f31bd9f1d564acc\n\
             ports: none"
        );
    }

    #[test]
    fn inspect_sandbox_runs_inspect_then_port_ls() {
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![sandbox_record(
            3,
            owner.clone(),
            Some("m50-probe-ports".to_string()),
            false,
        )]);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), INSPECT_WITH_PORTS, ""));
        canned.lock().unwrap().push(run(Some(0), PORT_LS_TWO, ""));
        let caller = call_owner(false, Some("sess-a"));
        let result = tokio_block(inspect_sandbox_with(&reg, &runner, "s3", &caller, false));
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                inspect_args("m50-probe-ports"),
                port_ls_args("m50-probe-ports")
            ]
        );
        assert_eq!(
            result,
            mask_sensitive(&render_inspect(
                "s3",
                None,
                &fixture_inspect(),
                &fixture_ports()
            ))
        );
    }

    #[test]
    fn inspect_sandbox_refuses_a_host_shell() {
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![record(3, owner.clone(), false, false)]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let result = tokio_block(inspect_sandbox_with(&reg, &runner, "s3", &caller, false));
        assert_eq!(
            result,
            "Error: shell s3 is not a sandbox shell.".to_string()
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn inspect_sandbox_refuses_another_sessions_shell() {
        let reg = registry_with(vec![sandbox_record(
            3,
            Owner::Chat("sess-b".to_string()),
            Some("m50-probe-ports".to_string()),
            false,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let result = tokio_block(inspect_sandbox_with(&reg, &runner, "s3", &caller, false));
        assert_eq!(
            result,
            "Error: shell s3 is not yours (it belongs to chat:sess-b); \
             inspect_sandbox reads only this session's sandboxes."
                .to_string()
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn inspect_sandbox_refuses_a_ghost() {
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![sandbox_record(
            3,
            owner,
            Some("m50-probe-ports".to_string()),
            false,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(true, Some("gsid-1"));
        let result = tokio_block(inspect_sandbox_with(&reg, &runner, "s3", &caller, true));
        assert_eq!(
            result,
            "Error: inspect_sandbox is not available to a Ghost Shell.".to_string()
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_failed_inspect_reports_sbxs_error() {
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![sandbox_record(
            3,
            owner,
            Some("m50-probe-nonexistent".to_string()),
            false,
        )]);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", INSPECT_MISSING_STDERR));
        let caller = call_owner(false, Some("sess-a"));
        let result = tokio_block(inspect_sandbox_with(&reg, &runner, "s3", &caller, false));
        assert_eq!(
            result,
            "Error: sbx inspect failed: error: sandbox 'm50-probe-nonexistent' not found"
                .to_string()
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![inspect_args("m50-probe-nonexistent")]
        );
    }

    fn tokio_block<F: std::future::Future>(fut: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(fut)
    }
}
