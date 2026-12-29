//! Shell engine building blocks shared by the M20 phases.
//!
//! `pty.rs` holds the two primitives every later phase builds on: a PTY-backed
//! shell spawned through `portable-pty`, and the marker protocol that returns a
//! command's real exit code and its exact output bytes.

mod backend;
mod client;
mod foreground;
mod host;
pub mod keys;
mod launch;
mod log;
pub mod program_status;
pub mod prompt_kind;
mod proto;
mod pty;
mod registry;
mod registry_sweep;
pub mod sbx;
mod sbx_backend;
mod sbx_clone;
mod sbx_env;
mod sbx_inspect;
mod sbx_kit;
mod sbx_names;
mod sbx_secret;
mod sbx_template;
mod screen;
mod session;
pub mod status;

pub use backend::PtyBackend;
pub use client::{
    CommandHandle, CommandTimedOut, PromptGivenUp, PromptReply, ShellExited, close_or_term,
    programs, run_command, run_command_with_prompts, screen, send_input, send_resize, send_signal,
    spawn_command, status,
};
pub use foreground::{Foreground, classify, classify_record, classify_transport};
pub use host::{ShellBackend, bind, serve, serve_until_exit};
pub use keys::{EncodedKeys, ShellModes, encode_keys, paste_bytes};
pub use launch::{
    await_ready, cast_path, lock_path, resolve_cast, run_host, socket_path, spawn_detached,
};
pub use log::{
    CastTail, CastWriter, CommandRecord, MetaIndex, marked_inner_range, meta_path_for,
    read_cast_tail, read_command_output, read_output_since,
};
#[cfg(test)]
pub(crate) use log::{decode_payload, extend_output_line};
pub use prompt_kind::PromptKind;
pub use proto::{ShellRequest, ShellResponse, ShellSignal, ShellState, encode};
pub use pty::{
    CommandOutcome, Nonce, PtyShell, exit_var, parse_outcome, strip_markers, wrap_command,
};
#[cfg(test)]
pub(crate) use pty::{test_begin_marker, test_end_marker};
pub use registry::{
    InFlight, InFlightGuard, Owner, OwnerCapExceeded, OwnerSidecar, ShellId, ShellRecord,
    ShellRegistry, adopt_at_startup, allocate_index, check_owner_cap, clear_in_flight,
    host_is_alive, is_user_shell, now_unix, owner_sidecar_path, parse_cast_name,
    read_owner_sidecar, read_sandbox_sidecar, reap_exited, sandbox_sidecar_path, scan_shell_ids,
    set_in_flight, set_in_flight_handed_off, spawn_for, spawn_for_in_sandbox, spawn_for_on_host,
    stamp_dead_hosts, sweep_stale, with_shells, write_owner_sidecar, write_sandbox_sidecar,
};
pub use registry::{reap_and_sweep, sweep_orphaned};
pub use sbx_backend::{
    FACTORY_EXEC_SECS, RUN_SANDBOX_MAX_SECS, SbxBackend, SbxRunner, SbxStdinRunner, TRIAL_RUN_SECS,
    VmRun, real_runner, real_stdin_runner,
};
pub use screen::ShellScreen;
pub use session::{
    PROBE_TIMEOUT, clear_sandbox_sidecar, clear_sudo_ok, host_entry, host_entry_or_bare,
    live_sudo_shell_for_owner, login_shell, marker_shell_name, master_running, probe_foreground,
    refresh_sudo_ok, reusable_shell_for_owner, set_sudo_ok, shell_for_owner,
    shell_for_owner_in_sandbox, shell_marker_name, spawn_dedicated_for, spawn_detached_host,
    spawn_ghost_ssh_host, spawn_sbx_host, spawn_size, spawn_ssh_host, which_sbx, which_ssh,
};

#[cfg(test)]
use std::sync::OnceLock;

#[cfg(test)]
static REGISTRY: OnceLock<ShellRegistry> = OnceLock::new();

/// The registry the unit tests share. The daemon's live registry lives in
/// `DaemonState.shells`; production code no longer reads this static.
#[cfg(test)]
pub fn registry() -> &'static ShellRegistry {
    REGISTRY.get_or_init(ShellRegistry::default)
}

/// The first shell id `owner` currently holds in `reg`, if any. Read-only
/// convenience so error paths can name the shell without reopening the
/// registry lock themselves.
pub fn registry_lookup<T>(
    reg: &ShellRegistry,
    owner: &Owner,
    f: impl FnOnce(&ShellId) -> T,
) -> Option<T> {
    let key = owner.key();
    let mut result: Option<T> = None;
    with_shells(reg, |store| {
        if let Some(record) = store.values().find(|record| record.owner.key() == key) {
            result = Some(f(&record.id));
        }
    });
    result
}
