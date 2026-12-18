mod agents;
mod artifacts;
mod ghost;
mod kit_writes;
mod memory;
mod shell;

pub(super) use agents::{
    CreateAgentArgs, await_agent_result, create_agent, delete_agent, list_agents_tool, read_agent,
};
pub(super) use artifacts::{
    delete_runbook, delete_script, list_kits, list_runbooks, list_scripts, read_kit, read_runbook,
    read_script, write_runbook, write_script,
};
pub(super) use ghost::spawn_ghost;
pub(super) use kit_writes::{delete_kit, write_kit};
pub(super) use memory::{
    UpdateMemoryRequest, add_memory, delete_memory, list_memories, read_memory, search_repository,
    update_memory,
};
pub(crate) use shell::format_err_chain;
pub(crate) use shell::reap_idle_shells;
// The bounded OSC 7501 refresh and its one renderer, for the shell-list
// callers outside this module tree (`daemon/server/shells.rs`'s `top`).
pub(crate) use shell::{program_line, refresh_programs};
// The top dashboard's Shells panel reads one recorded line of output through
// the same cleaner the prompt block uses.
pub(crate) use shell::INPUT_TIMEOUT;
pub(crate) use shell::visible_text;
pub(crate) use shell::{WATCH_POLL, WATCH_START_GRACE};
pub(super) use shell::{
    compose_input, find_in_shells, input_panel, list_shell_logs, list_shells, open_shell,
    read_shell_log, send_input_with,
};
// `read_shell_screen_in` is the injected-registry form the interactive
// launch (`shell_exec.rs`) reads the screen through — wider than the group
// above for the same reason `format_err_chain` is.
pub(crate) use shell::SCREEN_TIMEOUT;
pub(crate) use shell::read_shell;
pub(crate) use shell::read_shell_screen_in;
pub(crate) use shell::watch_shell_with;
pub(crate) use shell::{read_shell_screen_precheck, watch_shell_precheck};
// The launch's change-wait prefix (`wait_screen_change`) and its baseline
// read (`screen_text`) are the same caller's, for the same reason.
pub(crate) use shell::{screen_text, wait_screen_change};
// Wider than the group above on purpose: the prompt builders reach it from
// `daemon`, and a `pub(super)` binding cannot be widened on re-export.
pub use shell::{
    hosts_context_block, open_shell_id, resolve_size, shell_context_block, shells_only_context,
};

pub(crate) use shell::SIGNAL_TIMEOUT;
/// `close_shell_with` is `pub(crate)` in `shell.rs`; the sandboxed chat
/// background path (07) and the read-file live test (07a) reach it through
/// this re-export. Not cfg(test)-gated: the chat path is production code.
pub(crate) use shell::close_shell_with;

/// The one "no shell with id" refusal every shell tool shows. The
/// `send_input` executor arm (`dispatch_send_input.rs`) shows it too, for an
/// id the registry does not hold.
pub(crate) use shell::unknown_shell_error;

/// The send_input sudo decision: the text the shell will receive, then
/// whether it types `sudo` at a command position. `command_has_sudo` is
/// used as it is (its quote/backslash refinements are phase 05); the
/// decision text's real newlines are what make it see sudo there.
pub(crate) use shell::sudo_decision_text;

/// The 08c ghost teardown: close a ghost's shells when its turn ends. Only
/// the owner's records are touched (test 6 pins that); wired `pub(crate)`
/// because `daemon/ghost.rs` sits outside this module tree.
pub(crate) use shell::close_owner_shells;

/// The M36 phase-17a detach-close: a chat session's non-dedicated shells are
/// closed after its last presence detach, unless the session re-attaches
/// within the grace. Wired `pub(crate)` because `daemon/server/
/// chat_presence.rs` sits outside this module tree.
pub(crate) use shell::close_after_detach;

/// The live check's ssh spawn fixture, re-exported for `file_ops/read.rs`'s
/// ignored pinky test — same reason as `close_shell_with` above.
#[cfg(test)]
pub(crate) use shell::spawn_pinky_ssh;

use crate::daemon::session::{SessionStore, with_sessions};

// ── ArtifactCtx + track_artifact moved verbatim from old lines 20–46 ──
pub(super) struct ArtifactCtx<'a> {
    pub session_id: Option<&'a str>,
    pub sessions: &'a SessionStore,
    pub saved_name: Option<&'a str>,
    pub turn_count: usize,
    pub is_ghost: bool,
    pub namespaces: &'a [&'a str],
}

impl<'a> ArtifactCtx<'a> {
    /// The one construction site, so route's dispatch body stays at its cap.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn build(
        session_id: Option<&'a str>,
        sessions: &'a SessionStore,
        snap_saved_name: Option<&'a str>,
        snap_turn_count: usize,
        is_ghost: bool,
        namespaces: &'a [&'a str],
    ) -> Self {
        Self {
            session_id,
            sessions,
            saved_name: snap_saved_name,
            turn_count: snap_turn_count,
            is_ghost,
            namespaces,
        }
    }
}

fn track_artifact(ctx: &ArtifactCtx<'_>, kind: &str, name: &str) {
    if ctx.is_ghost {
        return;
    }
    let Some(sid) = ctx.session_id else { return };
    with_sessions(ctx.sessions, |store| {
        if let Some(entry) = store.get_mut(sid) {
            entry
                .persistence
                .artifacts_created
                .push(crate::session_store::ArtifactRef {
                    kind: kind.to_string(),
                    name: name.to_string(),
                    at_turn: ctx.turn_count,
                });
        }
    });
}

// ---------------------------------------------------------------------------
// Shared test utilities (test-only)
// ---------------------------------------------------------------------------

#[cfg(test)]
pub(crate) mod testutil {

    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    pub struct TmpHome(std::path::PathBuf);

    impl TmpHome {
        pub fn new() -> Self {
            let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let p = std::env::temp_dir().join(format!("de_know_test_{}_{}", std::process::id(), n));
            std::fs::create_dir_all(&p).unwrap();
            TmpHome(p)
        }
        pub fn path(&self) -> &std::path::Path {
            &self.0
        }
    }

    impl Drop for TmpHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    pub fn with_home<F: FnOnce()>(tmp: &TmpHome, f: F) {
        let _guard = crate::test_home_guard();
        let old = std::env::var("HOME").ok();
        unsafe {
            std::env::set_var("HOME", tmp.path());
        }
        f();
        match old {
            Some(v) => unsafe {
                std::env::set_var("HOME", v);
            },
            None => unsafe {
                std::env::remove_var("HOME");
            },
        }
    }
}
