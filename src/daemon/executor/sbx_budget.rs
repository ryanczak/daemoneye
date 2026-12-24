//! The sandbox memory budget (`[sandbox] max_memory`, M52 09f4): the pure
//! decision a local sandbox create consults before any `sbx create` argv
//! reaches the runner, plus the meminfo parse and the refusal message. The
//! caller reads `/proc/meminfo`; nothing here touches the filesystem, the
//! runner or the clock. Pure.

use crate::config::ByteSize;
use crate::daemon::executor::ghost_sandbox::SandboxState;
use crate::daemon::executor::sbx::is_cloud_sandbox;
use crate::util::UnpoisonExt;

/// The memory one local create holds: the profile's `memory`, else
/// `[sandbox.limits] memory`. A cloud sandbox takes none (its size comes
/// from `cloud.size`), and the caller never asks for one.
pub fn create_memory(limits_memory: &ByteSize, profile: &crate::config::SandboxProfile) -> u64 {
    profile
        .memory
        .as_ref()
        .map_or(limits_memory.get(), ByteSize::get)
}

/// The running local sandboxes and the memory each holds, as the budget
/// check reads them: every name in `created`, with the memory `state`
/// recorded at its create, or `[sandbox.limits] memory` for a name the
/// daemon holds but never recorded (one adopted at startup). Cloud names
/// take none. Sorted by name.
pub fn running_memory(state: &SandboxState, limits_memory: &ByteSize) -> Vec<(String, u64)> {
    let created = state.created.lock().unwrap_or_log();
    let recorded = state.memory.lock().unwrap_or_log();
    let mut out: Vec<(String, u64)> = created
        .iter()
        .filter(|name| !is_cloud_sandbox(name))
        .map(|name| {
            (
                name.clone(),
                recorded
                    .get(name)
                    .copied()
                    .unwrap_or_else(|| limits_memory.get()),
            )
        })
        .collect();
    out.sort();
    out
}

/// The budget in bytes: a sized key is its size, `auto` is half of
/// `MemTotal` in `meminfo_text`. When `meminfo_text` is unreadable or
/// unparseable (not Linux), `auto` is four times `[sandbox.limits] memory`.
/// Pure.
pub fn budget_bytes(
    max_memory: &crate::config::MaxMemory,
    meminfo_text: Option<&str>,
    limits_memory: &ByteSize,
) -> u64 {
    match max_memory {
        crate::config::MaxMemory::Sized(bytes) => *bytes,
        crate::config::MaxMemory::Auto => meminfo_text
            .and_then(mem_total_bytes)
            .map_or_else(|| limits_memory.get().saturating_mul(4), |total| total / 2),
    }
}

/// `MemTotal`'s byte count from the text of `/proc/meminfo`: the first line
/// that begins `MemTotal:` (a `kB` column, kibibytes). `None` when the text
/// names no readable `MemTotal`. Pure.
fn mem_total_bytes(meminfo_text: &str) -> Option<u64> {
    for line in meminfo_text.lines() {
        let Some(rest) = line.strip_prefix("MemTotal:") else {
            continue;
        };
        let fields: Vec<&str> = rest.split_whitespace().collect();
        if fields.len() < 2 || fields[1] != "kB" {
            return None;
        }
        return fields[0].parse::<u64>().ok().map(|kb| kb * 1024);
    }
    None
}

/// The refusal when the budget cannot hold one more sandbox: the budget, the
/// memory already in use, each running sandbox with its size, and the two
/// tools that free memory. Starts `sandbox unavailable:` — the reason is
/// handed to the model, never raised. Pure.
fn refusal(budget: u64, running: &[(String, u64)]) -> String {
    let in_use: u64 = running.iter().map(|(_, bytes)| bytes).sum();
    let rows: Vec<String> = running
        .iter()
        .map(|(name, bytes)| format!("{name} ({})", ByteSize::from_bytes(*bytes)))
        .collect();
    format!(
        "sandbox unavailable: the sandbox memory budget [sandbox] max_memory = {} \
         cannot hold another sandbox: {} of {} in use by {} — stop one with \
         stop_sandbox or remove one with remove_sandbox to make room",
        ByteSize::from_bytes(budget),
        ByteSize::from_bytes(in_use),
        running.len(),
        rows.join(", "),
    )
}

/// May a local sandbox of `new_bytes` be created while `running` hold their
/// memory within `budget`? `Err` carries the operator-facing refusal. An
/// exact fit passes: the budget bounds what the running set holds plus the
/// new sandbox, not strict less-than. Pure.
pub fn check_budget(budget: u64, running: &[(String, u64)], new: u64) -> Result<(), String> {
    let in_use: u64 = running.iter().map(|(_, bytes)| bytes).sum();
    if in_use.saturating_add(new) <= budget {
        return Ok(());
    }
    Err(refusal(budget, running))
}

/// The text of `/proc/meminfo`, or `None` when it cannot be read (not
/// Linux, or an unreadable `/proc`). The caller of [`budget_bytes`] reads
/// the file; this is the one production reader.
pub fn meminfo() -> Option<String> {
    std::fs::read_to_string("/proc/meminfo").ok()
}

/// The sandbox state a create reads its running set from: in a unit test,
/// the shared state the test helpers reach (standing in for the daemon's
/// `DaemonState.sandboxes`, which a test cannot install); in a daemon, the
/// state `run_daemon` created.
pub(crate) fn state_default() -> &'static SandboxState {
    #[cfg(test)]
    return super::ghost_sandbox::test_sandboxes();
    #[cfg(not(test))]
    {
        static STATE: std::sync::OnceLock<SandboxState> = std::sync::OnceLock::new();
        STATE.get_or_init(SandboxState::default)
    }
}

/// The running set from the process-wide sandbox state: the shared state the
/// unit tests reach, standing in for the daemon's `DaemonState.sandboxes`.
pub(crate) fn running_from_default(cfg: &crate::config::SandboxConfig) -> Vec<(String, u64)> {
    running_memory(state_default(), &cfg.limits.memory)
}

/// The one-call form `create_with` uses: reads the meminfo text and the
/// process-wide running set itself, and answers `Err(reason)` when the
/// budget refuses the create.
pub(crate) fn refuse_over_budget(
    cfg: &crate::config::SandboxConfig,
    name: &str,
    profile: &crate::config::SandboxProfile,
) -> Result<(), anyhow::Error> {
    match create_refusal(
        cfg,
        name,
        profile,
        meminfo().as_deref(),
        &running_from_default(cfg),
    ) {
        Some(reason) => Err(anyhow::Error::msg(reason)),
        None => Ok(()),
    }
}

/// The check a local create runs: `None` means the create may proceed (the
/// budget holds, or the create is not the budget's concern — a `de-cloud-*`
/// name or a cloud profile). `Some(reason)` is the refusal, handed to the
/// caller before any sbx call. Pure.
pub fn create_refusal(
    cfg: &crate::config::SandboxConfig,
    name: &str,
    profile: &crate::config::SandboxProfile,
    meminfo_text: Option<&str>,
    running: &[(String, u64)],
) -> Option<String> {
    if profile.cloud.is_some() || is_cloud_sandbox(name) {
        return None;
    }
    let budget = budget_bytes(&cfg.max_memory, meminfo_text, &cfg.limits.memory);
    let new = create_memory(&cfg.limits.memory, profile);
    check_budget(budget, running, new).err()
}

#[cfg(test)]
#[path = "sbx_budget_tests.rs"]
mod tests;
