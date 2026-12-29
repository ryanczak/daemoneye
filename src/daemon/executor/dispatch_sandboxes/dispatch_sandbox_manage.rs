//! `stop_sandbox` and `remove_sandbox` (M52 07b2): the two write-side
//! companions of `list_sandboxes`, asked through the `sandbox_changes` gate
//! and acting only on the set `list_sandboxes` shows. A Ghost Shell, a
//! switched-off sandbox, a failed preflight, a foreign name and a run in
//! flight are each refused before anything is asked; only then does the
//! prompt ride, and only an approval reaches `sbx`.

use super::{ToolCallOutcome, first_error_line, stamp_shells_ended_by_stop};
use crate::ai::types::{CallKind, PendingCall};
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::client::ToolClient;
use crate::daemon::executor::ghost_sandbox::{self, SandboxState};
use crate::daemon::executor::knowledge::artifact_gate::Asker;
use crate::daemon::executor::sbx_lifecycle::{self, Teardown};
use crate::daemon::session::SessionStore;
use crate::shell::sbx::{self, stop_args};
use crate::shell::{SbxRunner, ShellRegistry, with_shells};
use crate::util::UnpoisonExt;

const NOT_OURS: &str =
    "is not one this daemon created. list_sandboxes shows what can be stopped or removed.";

/// The sorted, still-live shell ids whose record names `name`'s sandbox.
fn live_shells(reg: &ShellRegistry, name: &str) -> Vec<String> {
    let mut shells: Vec<String> = with_shells(reg, |store| {
        store
            .values()
            .filter(|r| r.sandbox.as_deref() == Some(name) && r.exited_unix.is_none())
            .map(|r| r.id.as_str().to_string())
            .collect()
    });
    shells.sort();
    shells
}

fn shell_clause(shells: &[String]) -> String {
    if shells.is_empty() {
        "no shell is running in it".to_string()
    } else {
        format!("its live shells end: {}", shells.join(", "))
    }
}

fn ended_clause(shells: &[String]) -> String {
    if shells.is_empty() {
        "no shell was running in it".to_string()
    } else {
        format!("its shells ended: {}", shells.join(", "))
    }
}

/// True for a name `SandboxState`'s created set holds that belongs to a run
/// in flight (`de-ghost-`, `de-cloud-`, `de-run-`, `de-factory-`, `de-fit-`): the run
/// tears its own sandbox down when it ends. A chat or shell sandbox in the
/// set is the caller's to stop or remove.
fn belongs_to_a_run_in_flight(sandboxes: &SandboxState, name: &str) -> bool {
    ghost_sandbox::is_created(sandboxes, name)
        && (name.starts_with("de-ghost-")
            || sbx::is_cloud_sandbox(name)
            || sbx::is_run_sandbox(name)
            || sbx::is_factory_sandbox(name)
            || sbx::is_fit_sandbox(name))
}

/// The two tools' seam (M52 07b2): the five refusals, then the
/// `sandbox_changes` prompt, then the one sbx action and the masked result.
/// `remove` selects `remove_sandbox`'s teardown path.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn manage_sandbox_with<C: ToolClient>(
    reg: &ShellRegistry,
    sandboxes: &SandboxState,
    run: &SbxRunner,
    client: &mut C,
    who: Asker<'_>,
    sessions: &SessionStore,
    tool: &str,
    name: &str,
    enabled: bool,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let remove = tool == "remove_sandbox";
    if is_ghost {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: {tool} is not available to a Ghost Shell."
        )));
    }
    if !enabled {
        return Ok(ToolCallOutcome::Result(
            "The sandbox is off ([sandbox] enabled = false), so there are no sandboxes \
             to list."
                .to_string(),
        ));
    }
    if let Err(reason) = sbx_lifecycle::preflight(run).await {
        return Ok(ToolCallOutcome::Result(sbx::describe_unavailable(&reason)));
    }
    let rows = match super::dispatch_sandbox_list::daemon_sandbox_set(run).await {
        Ok((rows, _)) => rows,
        Err(reason) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: {reason} This daemon cannot tell which sandboxes are its own, \
                 so nothing was changed."
            )));
        }
    };
    let Some((_, status)) = rows.iter().find(|(n, _)| n == name).cloned() else {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sandbox {name} {NOT_OURS}"
        )));
    };
    if !remove && status == "gone" {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sandbox {name} {NOT_OURS}"
        )));
    }
    if belongs_to_a_run_in_flight(sandboxes, name) {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: sandbox {name} belongs to a run in flight; the run removes it \
             when it ends."
        )));
    }
    let kind = super::dispatch_sandbox_list::kind_word(name);
    let shells = live_shells(reg, name);
    let verb = if remove { "remove" } else { "stop" };
    let title = if remove {
        "Remove sandbox"
    } else {
        "Stop sandbox"
    };
    let mut lines = vec![
        format!("sandbox {name} ({kind}, {status})"),
        shell_clause(&shells),
    ];
    if remove {
        lines.push("its files are gone for good".to_string());
    } else {
        lines.push(
            "the sandbox and its tracking stay: sbx starts it again on its next exec".to_string(),
        );
    }
    let action = format!("{verb} sandbox {name}");
    if let Err(outcome) = crate::daemon::executor::shell_sandbox::ask_sandbox_gate(
        who,
        Gate::SandboxChanges,
        tool,
        name,
        title,
        name.to_string(),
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
    if remove {
        Ok(remove_approved(reg, sandboxes, run, name, kind, &shells).await)
    } else {
        let stop_run = run(stop_args(std::slice::from_ref(&name.to_string()))).await;
        if stop_run.code != Some(0) {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: sbx stop failed: {}",
                first_error_line(&stop_run)
            )));
        }
        // A stopped sandbox holds no memory: drop its record so a create can
        // take the budget it releases (the refusal names stop_sandbox as the
        // way to make room). A failed stop keeps it, since the VM still runs.
        crate::daemon::executor::sbx_budget::forget_record(sandboxes, name);
        stamp_shells_ended_by_stop(reg, name).await;
        let result = format!(
            "stopped sandbox {name} ({kind}, {status})\n{}",
            ended_clause(&shells)
        );
        Ok(ToolCallOutcome::Result(crate::ai::mask_sensitive(&result)))
    }
}

/// The approved `remove_sandbox` action: forget the name from the created
/// set, tear the sandbox down (rm, falling back to stop — a kept sandbox is
/// really removed, unlike `forget_and_teardown`'s stop), forget a removed
/// cloud name from the ledger, then stamp the shells the removal ended. For
/// a chat sandbox the lifecycle lock is held across the forget and the
/// teardown, so the idle reaper cannot race `ensure_chat_sandbox`.
async fn remove_approved(
    reg: &ShellRegistry,
    sandboxes: &SandboxState,
    run: &SbxRunner,
    name: &str,
    kind: &'static str,
    shells: &[String],
) -> ToolCallOutcome {
    let chat = name.starts_with("de-chat-");
    let teardown = if chat {
        let _lifecycle = sandboxes.lifecycle.lock().await;
        forget_created(sandboxes, name);
        sbx_lifecycle::teardown_sandbox(run, name).await
    } else {
        forget_created(sandboxes, name);
        sbx_lifecycle::teardown_sandbox(run, name).await
    };
    if teardown == Teardown::Removed && sbx::is_cloud_sandbox(name) {
        crate::daemon::executor::sbx_cloud_ledger::forget(name);
    }
    stamp_shells_ended_by_stop(reg, name).await;
    let result = match teardown {
        Teardown::Removed => {
            let ledger = if sbx::is_cloud_sandbox(name) {
                "; the ledger forgets it"
            } else {
                ""
            };
            format!(
                "removed sandbox {name} ({kind}){ledger}\n{}",
                ended_clause(shells)
            )
        }
        Teardown::StoppedOnly { rm_error } => format!(
            "stopped sandbox {name} ({kind}) but could not remove it ({rm_error}); \
             the next sweep removes it\n{}",
            ended_clause(shells)
        ),
        Teardown::Failed { error } => {
            return ToolCallOutcome::Result(format!("Error: sbx rm failed: {error}"));
        }
        // teardown_sandbox answers Kept for no name today (only
        // forget_and_teardown stops a kept sandbox), but say so plainly if it
        // ever does.
        Teardown::Kept => format!(
            "stopped sandbox {name} ({kind}); sbx kept it rather than removing it\n{}",
            ended_clause(shells)
        ),
    };
    ToolCallOutcome::Result(crate::ai::mask_sensitive(&result))
}

/// Forget `name` from `SandboxState`'s created set, as `remove_approved`
/// does before the teardown. Its memory record goes too: a stopped sandbox
/// holds no budget headroom.
fn forget_created(sandboxes: &SandboxState, name: &str) {
    sandboxes.created.lock().unwrap_or_log().remove(name);
    sandboxes.memory.lock().unwrap_or_log().remove(name);
}

/// `stop_sandbox` (M52 07b2): fetches the owner, the runner, the registry
/// and the enabled flag, as `dispatch_save_template` does, then hands the
/// call to the seam.
pub(crate) async fn dispatch_manage_stop<C: ToolClient>(
    call: &PendingCall,
    client: &mut C,
    ctx: super::SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    manage_dispatch(call, client, ctx, is_ghost, "stop_sandbox").await
}

/// `remove_sandbox` (M52 07b2), shaped as `dispatch_manage_stop`.
pub(crate) async fn dispatch_manage_remove<C: ToolClient>(
    call: &PendingCall,
    client: &mut C,
    ctx: super::SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    manage_dispatch(call, client, ctx, is_ghost, "remove_sandbox").await
}

async fn manage_dispatch<C: ToolClient>(
    call: &PendingCall,
    client: &mut C,
    ctx: super::SessionCtx<'_>,
    is_ghost: bool,
    tool: &str,
) -> anyhow::Result<ToolCallOutcome> {
    let name = match &call.kind {
        CallKind::StopSandbox { name } if tool == "stop_sandbox" => name,
        CallKind::RemoveSandbox { name } if tool == "remove_sandbox" => name,
        _ => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: {tool} dispatch reached with a non-matching call."
            )));
        }
    };
    let run = ctx.sandboxes.sbx_runner();
    let who = Asker {
        id: &call.id,
        session_id: ctx.session_id,
        human: ctx.human,
    };
    let enabled = crate::config::current().sandbox.enabled;
    manage_sandbox_with(
        ctx.shells,
        ctx.sandboxes,
        &run,
        client,
        who,
        ctx.sessions,
        tool,
        name,
        enabled,
        is_ghost,
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_factory_sandbox_in_use_is_not_removed() {
        let state = SandboxState::default();
        for name in ["de-factory-u1", "de-chat-u1"] {
            assert!(!belongs_to_a_run_in_flight(&state, name), "{name}");
            ghost_sandbox::adopt_created(&state, name);
        }
        assert!(belongs_to_a_run_in_flight(&state, "de-factory-u1"));
        assert!(!belongs_to_a_run_in_flight(&state, "de-chat-u1"));
    }
    use crate::daemon::executor::ghost_sandbox::test_support::{
        CreatedSet, fake, ok_run, push_ready, run,
    };
    use crate::shell::{ShellId, ShellRecord};

    const LS_ONE_SHELL: &str = "[\n  {\"name\": \"de-shell-m52a\", \"status\": \"running\"}\n]\n";
    const LS_KEEP: &str = "[\n  {\"name\": \"de-shell-keep-m52b\", \"status\": \"stopped\"}\n]\n";
    const LS_FOREIGN_AND_GHOST: &str = "[\n  {\"name\": \"someone-else\", \"status\": \"running\"},\n  \
         {\"name\": \"de-ghost-m52c\", \"status\": \"running\"}\n]\n";

    fn record(index: u32, sandbox: Option<String>, exited: bool) -> ShellRecord {
        ShellRecord {
            id: ShellId::from_index(index),
            owner: crate::shell::Owner::Chat("sess-a".to_string()),
            host: crate::host::HostId::Local,
            sandbox,
            profile: None,
            started_unix: 1,
            dedicated: false,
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

    /// Collects what `send` writes so the test can read the frames back.
    struct FrameWriter(Vec<u8>);

    impl tokio::io::AsyncWrite for FrameWriter {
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

    struct Managed {
        outcome: ToolCallOutcome,
        frames: Vec<crate::ipc::Response>,
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_manage(
        reg: &ShellRegistry,
        sandboxes: &SandboxState,
        runner: &SbxRunner,
        canned: Vec<u8>,
        tool: &str,
        name: &str,
        enabled: bool,
        is_ghost: bool,
    ) -> Managed {
        let mut writer = FrameWriter(Vec::new());
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(canned));
        let mut client =
            crate::daemon::executor::client::StreamClient::new(&mut writer, &mut reader);
        let who = Asker {
            id: "sm-1",
            session_id: Some("sess-a"),
            human: true,
        };
        let sessions = SessionStore::default();
        let outcome = manage_sandbox_with(
            reg,
            sandboxes,
            runner,
            &mut client,
            who,
            &sessions,
            tool,
            name,
            enabled,
            is_ghost,
        )
        .await
        .expect("the manage call must not error");
        let frames: Vec<crate::ipc::Response> = String::from_utf8_lossy(&writer.0)
            .lines()
            .filter_map(|l| serde_json::from_str(l).ok())
            .collect();
        Managed { outcome, frames }
    }

    fn reply_bytes(approved: bool) -> Vec<u8> {
        let answer = if approved {
            crate::ipc::ApprovalAnswer::Once
        } else {
            crate::ipc::ApprovalAnswer::Deny
        };
        let line = serde_json::to_string(&crate::ipc::Request::ApprovalResponse {
            id: "sm-1".to_string(),
            answer,
        })
        .unwrap();
        format!("{line}\n").into_bytes()
    }

    fn tokio_block<F: std::future::Future>(fut: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(fut)
    }

    #[test]
    fn stop_sandbox_asks_then_stops_and_ends_its_shells() {
        let (_home, _dir) = crate::test_home();
        let name = "de-shell-m52a".to_string();
        let _guard = CreatedSet::from_name(&name);
        let reg = registry_with(vec![record(3, Some(name.clone()), false)]);
        let sandboxes = SandboxState::default();
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), LS_ONE_SHELL, ""));
        canned.lock().unwrap().push(ok_run(""));
        let Managed { outcome, frames } = tokio_block(run_manage(
            &reg,
            &sandboxes,
            &runner,
            reply_bytes(true),
            "stop_sandbox",
            &name,
            true,
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        let crate::ipc::Response::ApprovalPrompt(frame) = &frames[0] else {
            panic!("expected an ApprovalPrompt, got {:?}", frames[0]);
        };
        assert_eq!(frame.gate, "sandbox_changes");
        assert_eq!(frame.tool, "stop_sandbox");
        assert_eq!(frame.title, "Stop sandbox");
        assert_eq!(frame.where_label.as_deref(), Some(name.as_str()));
        assert_eq!(
            frame.session_offer, None,
            "sandbox_changes is not grantable"
        );
        assert!(
            frame.lines.iter().any(|l| l.contains("s3")),
            "the panel names the shell it ends: {:?}",
            frame.lines
        );
        let recorded = calls.lock().unwrap().clone();
        assert_eq!(
            recorded.last(),
            Some(&sbx::stop_args(std::slice::from_ref(&name))),
            "the runner sees the stop argv: {recorded:?}"
        );
        assert!(
            !recorded
                .iter()
                .any(|argv| argv == &sbx::rm_args(std::slice::from_ref(&name))),
            "no rm call: {recorded:?}"
        );
        let ToolCallOutcome::Result(text) = &outcome else {
            panic!("expected a Result, got {outcome:?}");
        };
        assert!(
            text.contains(&name),
            "the result names the sandbox: {text:?}"
        );
        assert!(text.contains("s3"), "the result names the shell: {text:?}");
    }

    #[test]
    fn a_stopped_sandbox_frees_its_memory() {
        // The stop_sandbox path itself drops the record once `sbx stop`
        // succeeds, so the next create can take the budget it released; a
        // failed stop keeps it (bug-09f4-1).
        let (_home, _dir) = crate::test_home();
        let name = "de-shell-m52a".to_string(); // the name LS_ONE_SHELL lists
        let _guard = CreatedSet::from_name(&name);
        for (stop_code, freed) in [(Some(0), true), (Some(1), false)] {
            let reg = registry_with(vec![record(3, Some(name.clone()), false)]);
            let sandboxes = SandboxState::default();
            sandboxes.created.lock().unwrap().insert(name.clone());
            sandboxes
                .memory
                .lock()
                .unwrap()
                .insert(name.clone(), 1024 * 1024 * 1024);
            let (runner, _calls, canned) = fake();
            push_ready(&canned);
            canned.lock().unwrap().push(run(Some(0), LS_ONE_SHELL, ""));
            canned
                .lock()
                .unwrap()
                .push(run(stop_code, "", "stop refused"));
            let _ = tokio_block(run_manage(
                &reg,
                &sandboxes,
                &runner,
                reply_bytes(true),
                "stop_sandbox",
                &name,
                true,
                false,
            ));
            assert_eq!(
                crate::daemon::executor::sbx_budget::running_memory(&sandboxes).is_empty(),
                freed,
                "stop exit {stop_code:?}: the record is dropped only by a stop that ran"
            );
        }
    }

    #[test]
    fn remove_sandbox_removes_a_kept_sandbox_and_forgets_it() {
        let (_home, _dir) = crate::test_home();
        let name = "de-shell-keep-m52b".to_string();
        let _guard = CreatedSet::from_name(&name);
        ghost_sandbox::adopt_created(sandboxes_state(), &name);
        let reg = registry_with(Vec::new());
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), LS_KEEP, ""));
        let Managed { outcome: _, frames } = tokio_block(run_manage(
            &reg,
            sandboxes_state(),
            &runner,
            reply_bytes(true),
            "remove_sandbox",
            &name,
            true,
            false,
        ));
        assert_eq!(frames.len(), 1, "exactly one prompt frame: {frames:?}");
        let recorded = calls.lock().unwrap().clone();
        assert_eq!(
            recorded.last(),
            Some(&sbx::rm_args(std::slice::from_ref(&name))),
            "the runner sees the rm argv: {recorded:?}"
        );
        assert!(
            !ghost_sandbox::is_created(sandboxes_state(), &name),
            "the created set no longer holds the name"
        );
    }

    static TEST_STATE: std::sync::OnceLock<SandboxState> = std::sync::OnceLock::new();

    fn state() -> &'static SandboxState {
        TEST_STATE.get_or_init(SandboxState::default)
    }

    fn sandboxes_state() -> &'static SandboxState {
        state()
    }

    #[test]
    fn stop_and_remove_refuse_what_the_daemon_did_not_make() {
        let (_home, _dir) = crate::test_home();
        let ghost_name = "de-ghost-m52c".to_string();
        let _guard = CreatedSet::from_name(&ghost_name);
        for tool in ["stop_sandbox", "remove_sandbox"] {
            // A sandbox `sbx ls` shows that is not DaemonEye's.
            let reg = registry_with(Vec::new());
            let (runner, calls, canned) = fake();
            push_ready(&canned);
            canned
                .lock()
                .unwrap()
                .push(run(Some(0), LS_FOREIGN_AND_GHOST, ""));
            let Managed { outcome, frames } = tokio_block(run_manage(
                &reg,
                state(),
                &runner,
                reply_bytes(true),
                tool,
                "someone-else",
                true,
                false,
            ));
            let ToolCallOutcome::Result(text) = &outcome else {
                panic!("expected a Result, got {outcome:?}");
            };
            assert!(
                text.contains("list_sandboxes"),
                "{tool}: the refusal names list_sandboxes: {text:?}"
            );
            assert!(frames.is_empty(), "{tool}: no prompt frame: {frames:?}");
            assert!(
                !calls
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|argv| { argv.iter().any(|a| a == "stop" || a == "rm") }),
                "{tool}: no stop or rm call"
            );

            // A name not listed at all.
            let (runner, calls, canned) = fake();
            push_ready(&canned);
            canned.lock().unwrap().push(run(Some(0), "[]", ""));
            let Managed { outcome: _, frames } = tokio_block(run_manage(
                &reg,
                state(),
                &runner,
                reply_bytes(true),
                tool,
                "no-such-sbx",
                true,
                false,
            ));
            assert!(frames.is_empty(), "{tool}: no prompt frame: {frames:?}");
            assert!(
                calls
                    .lock()
                    .unwrap()
                    .last()
                    .is_none_or(|argv| argv == &sbx::ls_args()),
                "{tool}: the last call is the listing, not a stop or rm"
            );

            // A ghost sandbox listed and in the created set: a run in flight.
            ghost_sandbox::adopt_created(state(), &ghost_name);
            let (runner, calls, canned) = fake();
            push_ready(&canned);
            canned
                .lock()
                .unwrap()
                .push(run(Some(0), LS_FOREIGN_AND_GHOST, ""));
            let Managed { outcome, frames } = tokio_block(run_manage(
                &reg,
                state(),
                &runner,
                reply_bytes(true),
                tool,
                &ghost_name,
                true,
                false,
            ));
            let ToolCallOutcome::Result(text) = &outcome else {
                panic!("expected a Result, got {outcome:?}");
            };
            assert!(
                text.contains("run in flight"),
                "{tool}: the in-flight refusal: {text:?}"
            );
            assert!(frames.is_empty(), "{tool}: no prompt frame: {frames:?}");
            assert!(
                !calls
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|argv| { argv.iter().any(|a| a == "stop" || a == "rm") }),
                "{tool}: no stop or rm call"
            );
            ghost_sandbox_forget(ghost_name.as_str());
        }

        // A Ghost Shell's call is refused before anything runs.
        let reg = registry_with(Vec::new());
        let (runner, calls, _canned) = fake();
        let Managed { outcome, frames } = tokio_block(run_manage(
            &reg,
            state(),
            &runner,
            reply_bytes(true),
            "stop_sandbox",
            "de-shell-m52a",
            true,
            true,
        ));
        let ToolCallOutcome::Result(text) = &outcome else {
            panic!("expected a Result, got {outcome:?}");
        };
        assert_eq!(
            text,
            "Error: stop_sandbox is not available to a Ghost Shell."
        );
        assert!(frames.is_empty());
        assert!(calls.lock().unwrap().is_empty(), "no sbx call at all");

        // With the sandbox disabled, the off sentence comes back and no sbx
        // call is made.
        let (runner, calls, _canned) = fake();
        let Managed { outcome, frames: _ } = tokio_block(run_manage(
            &reg,
            state(),
            &runner,
            reply_bytes(true),
            "stop_sandbox",
            "de-shell-m52a",
            false,
            false,
        ));
        let ToolCallOutcome::Result(text) = &outcome else {
            panic!("expected a Result, got {outcome:?}");
        };
        assert!(
            text.contains("enabled = false"),
            "the off sentence: {text:?}"
        );
        assert!(calls.lock().unwrap().is_empty(), "no sbx call while off");
    }

    fn ghost_sandbox_forget(name: &str) {
        state().created.lock().unwrap_or_log().remove(name);
    }

    #[test]
    fn a_declined_remove_makes_no_sbx_call() {
        let (_home, _dir) = crate::test_home();
        let name = "de-shell-keep-m52b".to_string();
        let _guard = CreatedSet::from_name(&name);
        ghost_sandbox::adopt_created(state(), &name);
        let reg = registry_with(Vec::new());
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), LS_KEEP, ""));
        let Managed { outcome, frames } = tokio_block(run_manage(
            &reg,
            state(),
            &runner,
            reply_bytes(false),
            "remove_sandbox",
            &name,
            true,
            false,
        ));
        assert_eq!(frames.len(), 1, "the prompt is still asked: {frames:?}");
        assert_eq!(
            outcome,
            ToolCallOutcome::Result("Error: remove_sandbox was denied by the user.".to_string()),
            "the gate's denied text"
        );
        let recorded = calls.lock().unwrap().clone();
        assert!(
            !recorded.iter().any(|argv| argv
                .first()
                .is_some_and(|a| { a.ends_with("stop") || a.ends_with("rm") })),
            "no stop or rm call: {recorded:?}"
        );
        assert!(
            ghost_sandbox::is_created(state(), &name),
            "the created set is unchanged"
        );
    }

    #[test]
    fn stop_and_remove_are_core_and_gated() {
        let selected = crate::ai::tools::schema::select_tools(&[]);
        for tool in ["stop_sandbox", "remove_sandbox"] {
            assert!(selected.iter().any(|t| t.name == tool), "{tool} is core");
            assert!(
                crate::ai::tools::APPROVAL_GATED_TOOLS.contains(&tool),
                "{tool} is approval-gated"
            );
        }
    }
}
