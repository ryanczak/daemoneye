//! `inspect_sandbox` (M50 09b), the port tools `publish_port` /
//! `unpublish_port` (M50 09c) and `save_template` (M50 11c): a deferred
//! group, `sandboxes`.

use super::{SessionCtx, ToolCallOutcome, call_owner};
use crate::ai::filter::mask_sensitive;
use crate::ai::types::{CallKind, PendingCall};
use crate::config::sandbox_template::template_tag_is_valid;
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::knowledge::artifact_gate::Asker;
use crate::daemon::session::SessionStore;
use crate::shell::sbx::{
    PublishedPort, SandboxInspect, inspect_args, parse_inspect_json, parse_port_ls_json,
    parse_template_ls_json, port_ls_args, port_publish_args, port_unpublish_args, stop_args,
    template_ls_args, template_save_args,
};
use crate::shell::{Owner, SbxRunner, ShellRegistry, VmRun, with_shells};

/// One port of a `ports:` block, shared with the port tools' results.
pub(crate) fn render_ports(ports: &[PublishedPort]) -> String {
    if ports.is_empty() {
        return "ports: none".to_string();
    }
    let mut out = String::from("ports:");
    for p in ports {
        out.push_str(&format!(
            "\n  {}:{} -> {}/{}",
            p.host_ip, p.host_port, p.sandbox_port, p.protocol
        ));
    }
    out
}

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
    out.push('\n');
    out.push_str(&render_ports(ports));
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

/// The shared target check (M50 09c): the refusals the three sandboxes
/// tools give before anything else, factored out of `inspect_sandbox_with`.
/// Returns the sandbox's name and profile, or the refusal text. `tool`
/// names the caller in the refusals.
fn sandbox_target(
    reg: &ShellRegistry,
    shell: &str,
    caller: &Owner,
    is_ghost: bool,
    tool: &str,
) -> Result<(String, Option<String>), String> {
    if is_ghost {
        return Err(format!("Error: {tool} is not available to a Ghost Shell."));
    }
    let Some(record) = target(reg, shell) else {
        return Err(crate::daemon::executor::knowledge::unknown_shell_error(
            reg, shell,
        ));
    };
    if record.exited {
        return Err(crate::daemon::executor::knowledge::unknown_shell_error(
            reg, shell,
        ));
    }
    if record.owner_key != caller.key() && record.owner_key != Owner::User.key() {
        let verb = if tool == "inspect_sandbox" {
            "reads"
        } else {
            "changes"
        };
        return Err(format!(
            "Error: shell {shell} is not yours (it belongs to {}); \
             {tool} {verb} only this session's sandboxes.",
            record.owner_key
        ));
    }
    let Some(name) = record.sandbox else {
        return Err(format!("Error: shell {shell} is not a sandbox shell."));
    };
    Ok((name, record.profile))
}

/// The refusals, then the two sbx calls, the parse and the masked render.
pub(crate) async fn inspect_sandbox_with(
    reg: &ShellRegistry,
    run: &SbxRunner,
    shell: &str,
    caller: &Owner,
    is_ghost: bool,
) -> String {
    let (name, profile) = match sandbox_target(reg, shell, caller, is_ghost, "inspect_sandbox") {
        Ok(found) => found,
        Err(refusal) => return refusal,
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
    mask_sensitive(&render_inspect(shell, profile.as_deref(), &inspect, &ports))
}

/// The port tools' seam (M50 09c): the shared target check, the spec check,
/// the prompt and the answers, then the sbx change and the `port ls` render.
/// `publish` picks `port publish` or `port unpublish`. The result is masked
/// as a whole.
#[allow(clippy::too_many_arguments)] // 9 params: the seam the spec pins; each names one input the port tools share
pub(crate) async fn port_change_with<C: super::client::ToolClient>(
    reg: &ShellRegistry,
    run: &SbxRunner,
    client: &mut C,
    who: Asker<'_>,
    sessions: &SessionStore,
    shell: &str,
    spec: &str,
    publish: bool,
    caller: &Owner,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let tool = if publish {
        "publish_port"
    } else {
        "unpublish_port"
    };
    let (name, _profile) = match sandbox_target(reg, shell, caller, is_ghost, tool) {
        Ok(found) => found,
        Err(refusal) => return Ok(ToolCallOutcome::Result(refusal)),
    };
    let spec = match crate::config::sandbox_ports::PortSpec::parse(spec, false) {
        Ok(parsed) => parsed.to_arg(),
        Err(refusal) => return Ok(ToolCallOutcome::Result(format!("Error: {refusal}"))),
    };
    let action = format!(
        "{} port {spec} from sandbox {name} (shell {shell})",
        if publish { "publish" } else { "unpublish" }
    );
    let lines = if publish {
        vec!["reachable from this machine only (127.0.0.1)".to_string()]
    } else {
        Vec::new()
    };
    let title = if publish {
        "Publish port"
    } else {
        "Unpublish port"
    };
    if let Err(outcome) = super::shell_sandbox::ask_sandbox_gate(
        who,
        Gate::SandboxChanges,
        tool,
        &name,
        title,
        name.clone(),
        lines,
        None,
        Some(&action),
        sessions,
        client,
    )
    .await?
    {
        return Ok(outcome);
    }
    let verb = if publish { "publish" } else { "unpublish" };
    let direction = if publish { "on" } else { "from" };
    let change_argv = if publish {
        port_publish_args(&name, std::slice::from_ref(&spec))
    } else {
        port_unpublish_args(&name, std::slice::from_ref(&spec))
    };
    let change_run = run(change_argv).await;
    if change_run.code != Some(0) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sbx port {verb} failed: {}",
            first_error_line(&change_run)
        )));
    }
    let ls_run = run(port_ls_args(&name)).await;
    let ports_block = if ls_run.code != Some(0) {
        format!(
            "ports: unknown (sbx port ls failed: {})",
            first_error_line(&ls_run)
        )
    } else {
        match parse_port_ls_json(&ls_run.stdout) {
            Some(ports) => render_ports(&ports),
            None => format!(
                "ports: unknown (sbx port ls failed: {})",
                first_error_line(&ls_run)
            ),
        }
    };
    let result =
        format!("{verb}ed {spec} {direction} sandbox {name} (shell {shell})\n{ports_block}");
    Ok(ToolCallOutcome::Result(mask_sensitive(&result)))
}

/// Stamp the `exited_unix` of every shell `sbx stop <name>` just ended: the
/// shells the prompt listed as ending (the same filter as `shell_list` — the
/// same sandbox, not yet exited). After a successful stop each shell's host
/// is gone, but the host releases its lock asynchronously, so poll up to
/// 1.5 s and stamp only hosts observed dead; a host still alive at the
/// deadline may still be running and is left unstamped. No registry lock is
/// held while probing or sleeping; each stamp is one short acquisition.
async fn stamp_shells_ended_by_stop(reg: &ShellRegistry, name: &str) {
    let locks: Vec<(String, std::path::PathBuf)> = with_shells(reg, |store| {
        store
            .values()
            .filter(|r| r.sandbox.as_deref() == Some(name) && r.exited_unix.is_none())
            .map(|r| {
                (
                    r.id.as_str().to_string(),
                    crate::shell::lock_path(r.id.as_str()),
                )
            })
            .collect()
    });
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    loop {
        let gone: Vec<&(String, std::path::PathBuf)> = locks
            .iter()
            .filter(|(_, lock)| !crate::shell::host_is_alive(lock))
            .collect();
        if !gone.is_empty() {
            let now = crate::shell::now_unix();
            with_shells(reg, |store| {
                for (id, _) in &gone {
                    if let Some(record) = store.get_mut(id.as_str()) {
                        record.exited_unix.get_or_insert(now);
                    }
                }
            });
        }
        if gone.len() == locks.len() || std::time::Instant::now() >= deadline {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
}

/// `save_template`'s seam (M50 11c): the shared target check, the tag check,
/// the shell list, the prompt, then the three sbx calls — stop, template
/// save, template ls — and the masked result. Saving needs a stopped
/// sandbox, so stopping is the first approved step; it ends every shell in
/// that sandbox, which the prompt names.
#[allow(clippy::too_many_arguments)] // 9 params: the seam the spec pins, shaped like `port_change_with`
pub(crate) async fn save_template_with<C: super::client::ToolClient>(
    reg: &ShellRegistry,
    run: &SbxRunner,
    client: &mut C,
    who: Asker<'_>,
    sessions: &SessionStore,
    shell: &str,
    tag: &str,
    caller: &Owner,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let (name, _profile) = match sandbox_target(reg, shell, caller, is_ghost, "save_template") {
        Ok(found) => found,
        Err(refusal) => return Ok(ToolCallOutcome::Result(refusal)),
    };
    if !template_tag_is_valid(tag) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: template \"{tag}\": an image tag, such as my-env:v1"
        )));
    }
    let shell_list: String = with_shells(reg, |store| {
        let mut ids: Vec<(u32, String)> = store
            .values()
            .filter(|r| r.sandbox.as_deref() == Some(name.as_str()) && r.exited_unix.is_none())
            .map(|r| (r.id.index(), r.id.as_str().to_string()))
            .collect();
        ids.sort();
        ids.into_iter()
            .map(|(_, id)| id)
            .collect::<Vec<String>>()
            .join(", ")
    });
    let action = format!("save sandbox {name} (shell {shell}) as template {tag}");
    let lines = vec![
        format!("stops the sandbox first: its shells end ({shell_list})"),
        format!("a profile builds from it with template = \"{tag}\""),
    ];
    if let Err(outcome) = super::shell_sandbox::ask_sandbox_gate(
        who,
        Gate::SandboxChanges,
        "save_template",
        &name,
        "Save sandbox template",
        name.clone(),
        lines,
        None,
        Some(&action),
        sessions,
        client,
    )
    .await?
    {
        return Ok(outcome);
    }
    let stop_run = run(stop_args(std::slice::from_ref(&name))).await;
    if stop_run.code != Some(0) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sbx stop failed: {}",
            first_error_line(&stop_run)
        )));
    }
    stamp_shells_ended_by_stop(reg, &name).await;
    let save_argv = template_save_args(&name, tag);
    let save_run = super::client::with_keepalive_client(client, run(save_argv)).await?;
    if save_run.code != Some(0) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sbx template save failed: {}. \
             The sandbox {name} is stopped; its shells ended.",
            first_error_line(&save_run)
        )));
    }
    let ls_run = run(template_ls_args()).await;
    let listed = if ls_run.code != Some(0) {
        Err(format!(
            "sbx template ls failed: {}",
            first_error_line(&ls_run)
        ))
    } else {
        match parse_template_ls_json(&ls_run.stdout) {
            Some(images) => images
                .iter()
                .find(|image| {
                    image.short_ref() == tag
                        || (tag.rsplit_once(':').is_none()
                            && image.short_ref() == format!("{tag}:latest"))
                })
                .map(|image| (image.short_ref(), image.size))
                .ok_or_else(|| "no such tag in sbx template ls".to_string()),
            None => Err("unrecognised sbx template ls output".to_string()),
        }
    };
    let first = match listed {
        Ok((short_ref, size)) => {
            format!(
                "saved sandbox {name} (shell {shell}) as template {short_ref}, \
                 {:.1} MB",
                size as f64 / 1_000_000.0
            )
        }
        Err(reason) => {
            format!("saved sandbox {name} (shell {shell}) as template {tag} (not listed: {reason})")
        }
    };
    let result = format!(
        "{first}\n\
         The sandbox is stopped and its shells ended ({shell_list}). \
         A profile builds from it with template = \"{tag}\" (pull defaults \
         to never with a template)."
    );
    Ok(ToolCallOutcome::Result(mask_sensitive(&result)))
}

/// The `list_sandboxes` seam's child module (M52 07b1).
mod dispatch_sandbox_list;
pub(crate) use dispatch_sandbox_list::dispatch_list;

/// The `stop_sandbox` / `remove_sandbox` seam's child module (M52 07b2).
mod dispatch_sandbox_manage;
pub(crate) use dispatch_sandbox_manage::{dispatch_manage_remove, dispatch_manage_stop};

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

/// The two port tools (M50 09c): only fetches the owner, the runner and the
/// registry, as `dispatch` does, then hands the call to the seam.
pub(super) async fn dispatch_port<C: super::client::ToolClient>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let (shell, spec, publish) = match &call.kind {
        CallKind::PublishPort { shell, spec } => (shell, spec, true),
        CallKind::UnpublishPort { shell, spec } => (shell, spec, false),
        _ => {
            return Ok(ToolCallOutcome::Result(
                "Error: port-tool dispatch reached with a non-port call.".to_string(),
            ));
        }
    };
    let caller = call_owner(is_ghost, ctx.session_id);
    let run = ctx.sandboxes.sbx_runner();
    let who = Asker {
        id: &call.id,
        session_id: ctx.session_id,
        human: ctx.human,
    };
    port_change_with(
        ctx.shells,
        &run,
        client,
        who,
        ctx.sessions,
        shell,
        spec,
        publish,
        &caller,
        is_ghost,
    )
    .await
}

/// `save_template` (M50 11c): only fetches the owner, the runner and the
/// registry, as `dispatch_port` does, then hands the call to the seam.
pub(super) async fn dispatch_save_template<C: super::client::ToolClient>(
    call: &PendingCall,
    client: &mut C,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let CallKind::SaveTemplate { shell, tag } = &call.kind else {
        return Ok(ToolCallOutcome::Result(
            "Error: save_template dispatch reached with a non-save_template call.".to_string(),
        ));
    };
    let caller = call_owner(is_ghost, ctx.session_id);
    let run = ctx.sandboxes.sbx_runner();
    let who = Asker {
        id: &call.id,
        session_id: ctx.session_id,
        human: ctx.human,
    };
    save_template_with(
        ctx.shells,
        &run,
        client,
        who,
        ctx.sessions,
        shell,
        tag,
        &caller,
        is_ghost,
    )
    .await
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
            last_launch: None,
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

    // ── port tools (M50 09c)

    const PUBLISH_STDOUT: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/port-publish-stdout.txt");
    const PORT_LS_ONE: &str = include_str!("../../../tests/fixtures/sbx/v0.56.0/port-ls-one.json");
    const PORT_LS_EMPTY: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/port-ls-empty.json");
    const UNPUBLISH_STDOUT: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/port-unpublish-stdout.txt");
    const PUBLISH_BAD_SPEC_STDERR: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/port-publish-bad-spec-stderr.txt");

    fn profiled_sandbox_record(index: u32, owner: Owner, profile: Option<&str>) -> ShellRecord {
        ShellRecord {
            sandbox: Some("m50-probe-ports".to_string()),
            profile: profile.map(str::to_string),
            ..record(index, owner, false, false)
        }
    }

    /// Collects what `send` writes so the test can read the frames back.
    struct PortWriter(Vec<u8>);

    impl tokio::io::AsyncWrite for PortWriter {
        fn poll_write(
            mut self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
            buf: &[u8],
        ) -> std::task::Poll<std::io::Result<usize>> {
            self.0.extend_from_slice(buf);
            std::task::Poll::Ready(Ok(buf.len()))
        }

        fn poll_flush(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }

        fn poll_shutdown(
            self: std::pin::Pin<&mut Self>,
            _cx: &mut std::task::Context<'_>,
        ) -> std::task::Poll<std::io::Result<()>> {
            std::task::Poll::Ready(Ok(()))
        }
    }

    /// The seam driven the way production drives it: canned reply bytes in,
    /// the outcome and every `Response` frame out.
    struct PortRun {
        outcome: ToolCallOutcome,
        frames: Vec<crate::ipc::Response>,
    }

    async fn run_port_change(
        reg: &ShellRegistry,
        runner: &SbxRunner,
        canned: Vec<u8>,
        publish: bool,
        caller: &Owner,
        spec: &str,
        is_ghost: bool,
    ) -> PortRun {
        let mut writer = PortWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(canned));
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        let who = Asker {
            id: "pc-1",
            session_id: Some("sess-a"),
            human: true,
        };
        let sessions = SessionStore::default();
        let outcome = port_change_with(
            reg,
            runner,
            &mut client,
            who,
            &sessions,
            "s3",
            spec,
            publish,
            caller,
            is_ghost,
        )
        .await
        .expect("the port change must not error");
        let frames: Vec<crate::ipc::Response> = String::from_utf8_lossy(&writer.0)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        PortRun { outcome, frames }
    }

    fn reply_bytes(approved: bool, msg: Option<&str>) -> Vec<u8> {
        let answer = match msg {
            Some(text) => crate::ipc::ApprovalAnswer::Redirect {
                text: text.to_string(),
            },
            None if approved => crate::ipc::ApprovalAnswer::Once,
            None => crate::ipc::ApprovalAnswer::Deny,
        };
        let line = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: "pc-1".to_string(),
            answer,
        })
        .unwrap();
        format!("{line}\n").into_bytes()
    }

    #[test]
    fn publish_port_asks_then_publishes_and_lists() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            Some("web"),
        )]);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), PUBLISH_STDOUT, ""));
        canned.lock().unwrap().push(run(Some(0), PORT_LS_ONE, ""));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            true,
            &caller,
            "08080",
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
            panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
        };
        assert_eq!(frame.id, "pc-1");
        assert_eq!(frame.gate, "sandbox_changes");
        assert_eq!(frame.tool, "publish_port");
        assert_eq!(frame.title, "Publish port");
        assert_eq!(frame.where_label.as_deref(), Some("m50-probe-ports"));
        assert_eq!(
            frame.session_offer, None,
            "sandbox_changes is not grantable"
        );
        assert_eq!(
            frame.lines,
            vec![
                "reachable from this machine only (127.0.0.1)".to_string(),
                "action: publish port 8080 from sandbox m50-probe-ports (shell s3)".to_string(),
            ]
        );
        assert!(frame.diff.is_none());
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                port_publish_args("m50-probe-ports", &["8080".to_string()]),
                port_ls_args("m50-probe-ports"),
            ]
        );
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "published 8080 on sandbox m50-probe-ports (shell s3)\n\
                 ports:\n\
                 \x20 127.0.0.1:32768 -> 8080/tcp4"
                    .to_string()
            )
        );
    }

    #[test]
    fn unpublish_port_asks_then_unpublishes_and_lists() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), UNPUBLISH_STDOUT, ""));
        canned.lock().unwrap().push(run(Some(0), PORT_LS_EMPTY, ""));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            false,
            &caller,
            "8080",
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
            panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
        };
        assert_eq!(frame.id, "pc-1");
        assert_eq!(frame.gate, "sandbox_changes");
        assert_eq!(frame.tool, "unpublish_port");
        assert_eq!(frame.title, "Unpublish port");
        assert_eq!(frame.where_label.as_deref(), Some("m50-probe-ports"));
        assert_eq!(
            frame.lines,
            vec!["action: unpublish port 8080 from sandbox m50-probe-ports (shell s3)".to_string()],
            "only the action line rides the unpublish panel"
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                port_unpublish_args("m50-probe-ports", &["8080".to_string()]),
                port_ls_args("m50-probe-ports"),
            ]
        );
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "unpublished 8080 from sandbox m50-probe-ports (shell s3)\nports: none".to_string()
            )
        );
    }

    #[test]
    fn a_declined_publish_makes_no_sbx_call() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(false, None),
            true,
            &caller,
            "8080",
            false,
        ));
        assert_eq!(frames.len(), 1, "the prompt is still asked: {frames:?}");
        assert_eq!(
            outcome,
            ToolCallOutcome::Result("Error: publish_port was denied by the user.".to_string()),
            "the gate's denied text"
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_redirected_publish_returns_the_users_message() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames: _ } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(false, Some("use a fixed port")),
            true,
            &caller,
            "8080",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::UserMessage("use a fixed port".to_string())
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_bad_spec_is_refused_before_the_prompt() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            true,
            &caller,
            "0.0.0.0:80:80",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: port spec \"0.0.0.0:80:80\": only loopback (127.0.0.1) is published; \
                 publish another address by hand with sbx port publish"
                    .to_string()
            )
        );
        assert_eq!(frames.len(), 0, "no prompt: {frames:?}");
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_failed_publish_reports_sbxs_error() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", PUBLISH_BAD_SPEC_STDERR));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames: _ } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            true,
            &caller,
            "8080",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: sbx port publish failed: error: invalid port spec \"notaport\": \
                 invalid sandbox port: \"notaport\" is not a valid port number"
                    .to_string()
            )
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![port_publish_args("m50-probe-ports", &["8080".to_string()])],
            "port ls is never called after a failed publish"
        );
    }

    #[test]
    fn port_tools_refuse_a_ghost_and_another_sessions_shell() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-b".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let ghost_caller = call_owner(true, Some("gsid-1"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            true,
            &ghost_caller,
            "8080",
            true,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: publish_port is not available to a Ghost Shell.".to_string()
            )
        );
        assert_eq!(frames.len(), 0, "no prompt: {frames:?}");

        let other_caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_port_change(
            &reg,
            &runner,
            reply_bytes(true, None),
            true,
            &other_caller,
            "8080",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: shell s3 is not yours (it belongs to chat:sess-b); \
                 publish_port changes only this session's sandboxes."
                    .to_string()
            )
        );
        assert_eq!(frames.len(), 0, "no prompt: {frames:?}");
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn inspect_sandbox_names_the_shells_profile() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            Some("web"),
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
            result,
            "sandbox m50-probe-ports (profile web), shell s3\n\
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
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                inspect_args("m50-probe-ports"),
                port_ls_args("m50-probe-ports")
            ]
        );
    }

    // ── save_template (M50 11c)

    const STOP_STDOUT: &str = include_str!("../../../tests/fixtures/sbx/v0.56.0/stop-stdout.txt");
    const TEMPLATE_SAVE_STDOUT: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/template-save-stdout.txt");
    const TEMPLATE_LS_ONE: &str =
        include_str!("../../../tests/fixtures/sbx/v0.56.0/template-ls-one.json");
    const TEMPLATE_SAVE_RUNNING_STDERR: &str = include_str!(
        "../../../tests/fixtures/sbx/v0.56.0/template-save-running-noinput-stderr.txt"
    );

    /// The seam driven the way production drives it: canned reply bytes in,
    /// the outcome and every `Response` frame out.
    async fn run_save_template(
        reg: &ShellRegistry,
        runner: &SbxRunner,
        canned: Vec<u8>,
        caller: &Owner,
        tag: &str,
        is_ghost: bool,
    ) -> PortRun {
        let mut writer = PortWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(canned));
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        let who = Asker {
            id: "st-1",
            session_id: Some("sess-a"),
            human: true,
        };
        let sessions = SessionStore::default();
        let outcome = save_template_with(
            reg,
            runner,
            &mut client,
            who,
            &sessions,
            "s3",
            tag,
            caller,
            is_ghost,
        )
        .await
        .expect("the save must not error");
        let frames: Vec<crate::ipc::Response> = String::from_utf8_lossy(&writer.0)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        PortRun { outcome, frames }
    }

    fn save_reply_bytes(approved: bool, msg: Option<&str>) -> Vec<u8> {
        let answer = match msg {
            Some(text) => crate::ipc::ApprovalAnswer::Redirect {
                text: text.to_string(),
            },
            None if approved => crate::ipc::ApprovalAnswer::Once,
            None => crate::ipc::ApprovalAnswer::Deny,
        };
        let line = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: "st-1".to_string(),
            answer,
        })
        .unwrap();
        format!("{line}\n").into_bytes()
    }

    #[test]
    fn save_template_stops_then_saves_and_lists() {
        let (_guard, _home) = crate::test_home();
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            Some("web"),
        )]);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_SAVE_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_LS_ONE, ""));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "m50-probe-tpl:v1",
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                stop_args(&["m50-probe-ports".to_string()]),
                template_save_args("m50-probe-ports", "m50-probe-tpl:v1"),
                template_ls_args(),
            ]
        );
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "saved sandbox m50-probe-ports (shell s3) as template \
                 m50-probe-tpl:v1, 233.4 MB\n\
                 The sandbox is stopped and its shells ended (s3). A profile \
                 builds from it with template = \"m50-probe-tpl:v1\" (pull \
                 defaults to never with a template)."
                    .to_string()
            )
        );
    }

    #[test]
    fn save_template_names_the_shells_it_ends() {
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![
            profiled_sandbox_record(3, owner.clone(), Some("web")),
            sandbox_record(4, owner.clone(), Some("m50-probe-ports".to_string()), true),
            sandbox_record(
                10,
                owner.clone(),
                Some("m50-probe-ports".to_string()),
                false,
            ),
            sandbox_record(
                5,
                Owner::Chat("sess-b".to_string()),
                Some("other-sbx".to_string()),
                false,
            ),
        ]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome: _, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(false, None),
            &caller,
            "my-env:v1",
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
            panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
        };
        assert_eq!(frame.id, "st-1");
        assert_eq!(frame.gate, "sandbox_changes");
        assert_eq!(frame.tool, "save_template");
        assert_eq!(frame.title, "Save sandbox template");
        assert_eq!(frame.where_label.as_deref(), Some("m50-probe-ports"));
        assert_eq!(
            frame.session_offer, None,
            "sandbox_changes is not grantable"
        );
        assert_eq!(
            frame.lines,
            vec![
                "stops the sandbox first: its shells end (s3, s10)".to_string(),
                "a profile builds from it with template = \"my-env:v1\"".to_string(),
                "action: save sandbox m50-probe-ports (shell s3) as template my-env:v1".to_string(),
            ]
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    /// A live host holds its per-id lock the way the `shell_life` close tests
    /// hold one: an acquired and leaked `InstanceLock` under the test `HOME`.
    fn hold_shell_lock(id: &str) -> crate::instance::InstanceLock {
        crate::instance::InstanceLock::acquire(&crate::shell::lock_path(id))
            .expect("holding the per-id instance lock")
    }

    #[tokio::test]
    async fn save_template_stamps_the_shells_it_ended() {
        let (_guard, _home) = crate::test_home();
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![
            profiled_sandbox_record(3, owner.clone(), Some("web")),
            sandbox_record(
                10,
                owner.clone(),
                Some("m50-probe-ports".to_string()),
                false,
            ),
            sandbox_record(
                5,
                Owner::Chat("sess-b".to_string()),
                Some("other-sbx".to_string()),
                false,
            ),
        ]);
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_SAVE_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_LS_ONE, ""));
        let caller = call_owner(false, Some("sess-a"));
        // No lock held for s5: its host reads as gone, so only the sandbox
        // filter keeps it unstamped.
        let PortRun {
            outcome: _,
            frames: _,
        } = run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "my-env:v1",
            false,
        )
        .await;

        let (s3, s10, s5) = with_shells(&reg, |store| {
            (
                store.get("s3").and_then(|r| r.exited_unix),
                store.get("s10").and_then(|r| r.exited_unix),
                store.get("s5").and_then(|r| r.exited_unix),
            )
        });
        assert!(
            s3.is_some() && s10.is_some(),
            "the shells of the stopped sandbox are stamped: s3={s3:?} s10={s10:?}"
        );
        assert!(
            s5.is_none(),
            "a shell of another sandbox stays unstamped: s5={s5:?}"
        );
    }

    #[tokio::test]
    async fn a_failed_save_still_stamps_the_ended_shells() {
        let (_guard, _home) = crate::test_home();
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "save blew up"));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames: _ } = run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "my-env:v1",
            false,
        )
        .await;
        assert!(
            matches!(outcome, ToolCallOutcome::Result(ref t) if t.contains("template save failed")),
            "the save failed: {outcome:?}"
        );
        let stamped = with_shells(&reg, |store| {
            store.get("s3").and_then(|r| r.exited_unix).is_some()
        });
        assert!(stamped, "the stop succeeded, so the shell is stamped");
    }

    #[tokio::test]
    async fn a_declined_save_stamps_nothing() {
        let (_guard, _home) = crate::test_home();
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames: _ } = run_save_template(
            &reg,
            &runner,
            save_reply_bytes(false, None),
            &caller,
            "my-env:v1",
            false,
        )
        .await;
        assert_eq!(
            outcome,
            ToolCallOutcome::Result("Error: save_template was denied by the user.".to_string()),
            "the gate's denied text"
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            Vec::<Vec<String>>::new(),
            "a decline makes no sbx call"
        );
        let stamped = with_shells(&reg, |store| {
            store.get("s3").and_then(|r| r.exited_unix).is_some()
        });
        assert!(!stamped, "nothing was stopped, so nothing is stamped");
    }

    /// A host still alive at the deadline is left unstamped, since it may
    /// still be alive.
    #[tokio::test]
    async fn a_live_host_is_not_stamped() {
        let (_guard, _home) = crate::test_home();
        let owner = Owner::Chat("sess-a".to_string());
        let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
        let (runner, _calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_SAVE_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_LS_ONE, ""));
        let caller = call_owner(false, Some("sess-a"));
        let _keep = hold_shell_lock("s3");
        let PortRun {
            outcome: _,
            frames: _,
        } = run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "my-env:v1",
            false,
        )
        .await;
        let stamped = with_shells(&reg, |store| {
            store.get("s3").and_then(|r| r.exited_unix).is_some()
        });
        assert!(
            !stamped,
            "the lock is still held, so the host may be alive and the shell is not stamped"
        );
    }

    #[test]
    fn save_template_refuses_a_bad_tag_before_asking() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "Bad Tag",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: template \"Bad Tag\": an image tag, such as my-env:v1".to_string()
            )
        );
        assert_eq!(frames.len(), 0, "no prompt: {frames:?}");
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_declined_save_changes_nothing() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(false, None),
            &caller,
            "my-env:v1",
            false,
        ));
        assert_eq!(frames.len(), 1, "the prompt is still asked: {frames:?}");
        assert_eq!(
            outcome,
            ToolCallOutcome::Result("Error: save_template was denied by the user.".to_string()),
            "the gate's denied text"
        );
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    #[test]
    fn a_failed_save_says_the_sandbox_is_stopped() {
        let (_guard, _home) = crate::test_home();
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", TEMPLATE_SAVE_RUNNING_STDERR));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "my-env:v1",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: sbx template save failed: error: prompts are disabled \
                 by --no-input; run without --no-input to answer the prompt. \
                 The sandbox m50-probe-ports is stopped; its shells ended."
                    .to_string()
            )
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                stop_args(&["m50-probe-ports".to_string()]),
                template_save_args("m50-probe-ports", "my-env:v1"),
            ]
        );
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
    }

    #[test]
    fn a_save_whose_tag_is_not_listed_says_so() {
        let (_guard, _home) = crate::test_home();
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, canned) = fake();
        canned.lock().unwrap().push(run(Some(0), STOP_STDOUT, ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(0), TEMPLATE_SAVE_STDOUT, ""));
        canned.lock().unwrap().push(run(Some(0), "[]", ""));
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames: _ } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &caller,
            "my-env:v1",
            false,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "saved sandbox m50-probe-ports (shell s3) as template my-env:v1 \
                 (not listed: no such tag in sbx template ls)\n\
                 The sandbox is stopped and its shells ended (s3). A profile \
                 builds from it with template = \"my-env:v1\" (pull defaults \
                 to never with a template)."
                    .to_string()
            )
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                stop_args(&["m50-probe-ports".to_string()]),
                template_save_args("m50-probe-ports", "my-env:v1"),
                template_ls_args(),
            ]
        );
    }

    #[test]
    fn save_template_is_refused_to_ghosts() {
        let reg = registry_with(vec![profiled_sandbox_record(
            3,
            Owner::Chat("sess-a".to_string()),
            None,
        )]);
        let (runner, calls, _canned) = fake();
        let ghost_caller = call_owner(true, Some("gsid-1"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(true, None),
            &ghost_caller,
            "my-env:v1",
            true,
        ));
        assert_eq!(
            outcome,
            ToolCallOutcome::Result(
                "Error: save_template is not available to a Ghost Shell.".to_string()
            )
        );
        assert_eq!(frames.len(), 0, "no prompt: {frames:?}");
        assert_eq!(calls.lock().unwrap().clone(), Vec::<Vec<String>>::new());
    }

    /// Each change tool sends exactly one `sandbox_changes` frame with an
    /// `action: ` line; a `Deny` answer makes no change `sbx` call.
    #[test]
    fn port_and_template_changes_ask_the_sandbox_changes_gate() {
        let _guard = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                sandbox_changes: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let owner = Owner::Chat("sess-a".to_string());

        for (publish, tool, title) in [
            (true, "publish_port", "Publish port"),
            (false, "unpublish_port", "Unpublish port"),
        ] {
            let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
            let (runner, calls, _canned) = fake();
            let caller = call_owner(false, Some("sess-a"));
            let PortRun { outcome, frames } = tokio_block(run_port_change(
                &reg,
                &runner,
                reply_bytes(false, None),
                publish,
                &caller,
                "8080",
                false,
            ));
            assert_eq!(frames.len(), 1, "{tool}: one frame: {frames:?}");
            let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
                panic!("{tool}: expected an ApprovalPrompt, got {:?}", frames[0]);
            };
            assert_eq!(frame.gate, "sandbox_changes", "{tool}");
            assert_eq!(frame.tool, tool, "{tool}");
            assert_eq!(frame.title, title, "{tool}");
            assert!(
                frame.lines.iter().any(|l| l.starts_with("action: ")),
                "{tool}: the action rides as a line: {:?}",
                frame.lines
            );
            assert_eq!(
                outcome,
                ToolCallOutcome::Result(format!("Error: {tool} was denied by the user.")),
                "{tool}: the gate's denied text"
            );
            assert_eq!(
                calls.lock().unwrap().clone(),
                Vec::<Vec<String>>::new(),
                "{tool}: a deny makes no sbx call"
            );
        }

        let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
        let (runner, calls, _canned) = fake();
        let caller = call_owner(false, Some("sess-a"));
        let PortRun { outcome, frames } = tokio_block(run_save_template(
            &reg,
            &runner,
            save_reply_bytes(false, None),
            &caller,
            "my-env:v1",
            false,
        ));
        assert_eq!(frames.len(), 1, "one frame: {frames:?}");
        let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
            panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
        };
        assert_eq!(frame.gate, "sandbox_changes");
        assert_eq!(frame.tool, "save_template");
        assert_eq!(frame.title, "Save sandbox template");
        assert!(
            frame.lines.iter().any(|l| l.starts_with("action: ")),
            "the action rides as a line: {:?}",
            frame.lines
        );
        assert_eq!(
            outcome,
            ToolCallOutcome::Result("Error: save_template was denied by the user.".to_string()),
            "the gate's denied text"
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            Vec::<Vec<String>>::new(),
            "a deny makes no sbx call"
        );
    }

    /// An unattended port change or template save is refused with no frame
    /// and no change `sbx` call.
    #[test]
    fn an_unattended_sandbox_change_refuses() {
        let _guard = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                sandbox_changes: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let owner = Owner::Chat("sess-a".to_string());
        let caller = call_owner(false, Some("sess-a"));

        for (publish, tool) in [(true, "publish_port"), (false, "unpublish_port")] {
            let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
            let (runner, calls, _canned) = fake();
            let mut writer = PortWriter(Vec::new());
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
            let who = Asker {
                id: "pc-un",
                session_id: Some("sess-a"),
                human: false,
            };
            let sessions = SessionStore::default();
            let outcome = tokio_block(port_change_with(
                &reg,
                &runner,
                &mut client,
                who,
                &sessions,
                "s3",
                "8080",
                publish,
                &caller,
                false,
            ))
            .expect("the refusal must not error");
            let text = match &outcome {
                ToolCallOutcome::Result(t) => t.clone(),
                other => panic!("{tool}: expected a refusal, got {other:?}"),
            };
            assert!(text.contains("/approvals"), "{tool}: {text}");
            assert!(
                String::from_utf8_lossy(&writer.0).trim().is_empty(),
                "{tool}: no frame: {:?}",
                writer.0
            );
            assert_eq!(
                calls.lock().unwrap().clone(),
                Vec::<Vec<String>>::new(),
                "{tool}: no sbx call"
            );
        }

        let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
        let (runner, calls, _canned) = fake();
        let mut writer = PortWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        let who = Asker {
            id: "st-un",
            session_id: Some("sess-a"),
            human: false,
        };
        let sessions = SessionStore::default();
        let outcome = tokio_block(save_template_with(
            &reg,
            &runner,
            &mut client,
            who,
            &sessions,
            "s3",
            "my-env:v1",
            &caller,
            false,
        ))
        .expect("the refusal must not error");
        let text = match &outcome {
            ToolCallOutcome::Result(t) => t.clone(),
            other => panic!("expected a refusal, got {other:?}"),
        };
        assert!(text.contains("/approvals"), "{text}");
        assert!(
            String::from_utf8_lossy(&writer.0).trim().is_empty(),
            "no frame: {:?}",
            writer.0
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            Vec::<Vec<String>>::new(),
            "no sbx call"
        );
    }

    /// The three change tools' dispatch arms carry the turn's `human` into
    /// the gate (M51 05d1 bug-05d1-1): driven through `execute_tool_call`
    /// with a `SessionCtx` whose `human` is `false`, each is refused with
    /// the `/approvals` hint, sends no frame and makes no sbx call.
    #[test]
    fn the_sandbox_change_routes_carry_the_turns_human() {
        let _guard = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                sandbox_changes: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let owner = Owner::Chat("sess-a".to_string());
        let calls_of = [
            (
                "publish_port",
                CallKind::PublishPort {
                    shell: "s3".to_string(),
                    spec: "8080".to_string(),
                },
            ),
            (
                "unpublish_port",
                CallKind::UnpublishPort {
                    shell: "s3".to_string(),
                    spec: "8080".to_string(),
                },
            ),
            (
                "save_template",
                CallKind::SaveTemplate {
                    shell: "s3".to_string(),
                    tag: "my-env:v1".to_string(),
                },
            ),
        ];
        for (tool, kind) in calls_of {
            let reg = registry_with(vec![profiled_sandbox_record(3, owner.clone(), Some("web"))]);
            let (runner, calls, _canned) = fake();
            let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
            *sandboxes.sbx_runner.lock().unwrap() = Some(runner);
            let sessions = SessionStore::default();
            let mut writer = PortWriter(Vec::new());
            let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
            let outcome = {
                let mut client =
                    crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
                tokio_block(crate::daemon::executor::execute_tool_call(
                    &PendingCall {
                        id: format!("rh-{tool}"),
                        thought_signature: None,
                        kind,
                    },
                    &mut client,
                    SessionCtx {
                        session_id: Some("sess-a"),
                        sessions: &sessions,
                        shells: &reg,
                        bus: crate::bus::global(),
                        sandboxes: &sandboxes,
                        mcp: &crate::mcp::McpSupervisor::new(),
                        cancel: None,
                        daemon: None,
                        runs: &crate::daemon::run::RunRegistry::default(),
                        human: false,
                    },
                    &std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty()),
                ))
                .expect("the route must not error")
            };
            let text = match &outcome {
                ToolCallOutcome::Result(t) => t.clone(),
                other => panic!("{tool}: expected a refusal, got {other:?}"),
            };
            assert!(text.contains("/approvals"), "{tool}: {text}");
            let sent = String::from_utf8_lossy(&writer.0).to_string();
            assert!(
                !sent.contains("ApprovalPrompt"),
                "{tool}: no approval prompt is sent: {sent}"
            );
            assert_eq!(
                calls.lock().unwrap().clone(),
                Vec::<Vec<String>>::new(),
                "{tool}: no sbx call"
            );
        }
    }

    // ── The fit routes carry the turn's human (M51 05d2)

    /// A first `trial_sandbox` and an `apply_sandbox_fit` whose draft
    /// passed, each driven through `execute_tool_call` with `human: false`,
    /// are refused by the fit gate with the `/approvals` hint, send no
    /// `ApprovalPrompt` and make no sbx call / apply write. Files go where
    /// `FitPaths::from_config()` points (the test `HOME`).
    #[test]
    fn the_fit_routes_carry_the_turns_human() {
        let _guard = crate::test_home();
        let _approvals = super::super::command_gate::approvals_guard(
            crate::config::approvals::ApprovalsConfig {
                fit: crate::config::approvals::GateSetting::new(
                    crate::config::approvals::ApprovalMode::Ask,
                ),
                ..crate::config::approvals::ApprovalsConfig::default()
            },
        );
        let sessions = crate::daemon::session::SessionStore::default();
        crate::daemon::session::with_sessions(&sessions, |store| {
            store.insert(
                "sess-a".to_string(),
                crate::daemon::session::SessionEntry::new_interactive(),
            );
        });
        let sandboxes = crate::daemon::executor::ghost_sandbox::SandboxState::default();
        let (runner, calls, _canned) = fake();
        *sandboxes.sbx_runner.lock().unwrap() = Some(runner);
        let schedule_store = std::sync::Arc::new(crate::scheduler::ScheduleStore::new_empty());
        let job_id = schedule_store
            .add(crate::scheduler::ScheduledJob::new(
                "check".to_string(),
                crate::scheduler::ScheduleKind::Once {
                    at: chrono::Utc::now(),
                },
                crate::scheduler::ActionOn::Script("check.sh".to_string()),
                None,
            ))
            .expect("add job");
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(
            crate::config::scripts_dir().join("check.sh"),
            "#!/bin/sh\ncurl https://api.example.com\n",
        )
        .expect("check.sh written");
        std::fs::write(crate::config::config_path(), "[sandbox]\nenabled = true\n")
            .expect("config written");
        let kit_yaml = r#"schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/network-policy@2
    config:
      runtime:
        allow: [api.example.com]
  - type: com.docker.sandbox/volume@1
    config:
      tmpfs: true
"#;
        let profile_toml = format!(
            "network = {{ proxy = {{}} }}\nmixins = [\"fit-job-{}\"]\n",
            job_id.to_lowercase()
        );
        crate::config::fit_drafts::write_draft(
            &crate::config::fit_drafts_dir(),
            &crate::config::fit_drafts::FitTarget::parse(&format!("job:{job_id}")).expect("target"),
            kit_yaml,
            &profile_toml,
        )
        .expect("draft written");
        crate::daemon::session::with_sessions(&sessions, |store| {
            store.get_mut("sess-a").expect("session").fit_passed.insert(
                format!("job:{job_id}"),
                (kit_yaml.to_string(), profile_toml.clone()),
            );
        });
        let target = format!("job:{job_id}");

        let mut writer = PortWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let sent = {
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
            tokio_block(crate::daemon::executor::execute_tool_call(
                &PendingCall {
                    id: "rf-trial".to_string(),
                    thought_signature: None,
                    kind: CallKind::TrialSandbox {
                        target: target.clone(),
                        kit_yaml: kit_yaml.to_string(),
                        profile_toml: profile_toml.clone(),
                    },
                },
                &mut client,
                crate::daemon::executor::SessionCtx {
                    session_id: Some("sess-a"),
                    sessions: &sessions,
                    shells: &crate::shell::ShellRegistry::default(),
                    bus: crate::bus::global(),
                    sandboxes: &sandboxes,
                    mcp: &crate::mcp::McpSupervisor::new(),
                    cancel: None,
                    daemon: None,
                    runs: &crate::daemon::run::RunRegistry::default(),
                    human: false,
                },
                &schedule_store,
            ))
            .expect("the route must not error")
        };
        assert!(
            matches!(
                &sent,
                crate::daemon::executor::ToolCallOutcome::Result(text)
                    if text.contains("/approvals")
            ),
            "trial: refused with the hint: {sent:?}"
        );
        assert!(
            !String::from_utf8_lossy(&writer.0).contains("ApprovalPrompt"),
            "trial: no approval prompt is sent"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "trial: no sbx call on a refusal"
        );

        let mut writer = PortWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let sent = {
            let mut client =
                crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
            tokio_block(crate::daemon::executor::execute_tool_call(
                &PendingCall {
                    id: "rf-apply".to_string(),
                    thought_signature: None,
                    kind: CallKind::ApplySandboxFit {
                        target: target.clone(),
                    },
                },
                &mut client,
                crate::daemon::executor::SessionCtx {
                    session_id: Some("sess-a"),
                    sessions: &sessions,
                    shells: &crate::shell::ShellRegistry::default(),
                    bus: crate::bus::global(),
                    sandboxes: &sandboxes,
                    mcp: &crate::mcp::McpSupervisor::new(),
                    cancel: None,
                    daemon: None,
                    runs: &crate::daemon::run::RunRegistry::default(),
                    human: false,
                },
                &schedule_store,
            ))
            .expect("the route must not error")
        };
        assert!(
            matches!(
                &sent,
                crate::daemon::executor::ToolCallOutcome::Result(text)
                    if text.contains("/approvals")
            ),
            "apply: refused with the hint: {sent:?}"
        );
        assert!(
            !String::from_utf8_lossy(&writer.0).contains("ApprovalPrompt"),
            "apply: no approval prompt is sent"
        );
        assert!(
            !crate::config::kits_dir()
                .join(format!("fit-job-{job_id}"))
                .exists(),
            "apply: nothing was written"
        );
    }
}
