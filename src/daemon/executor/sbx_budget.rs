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
/// check reads them: the state's memory records — one per local sandbox
/// this daemon created, adopted or answered "already exists" for — dropped
/// when the sandbox is stopped or removed. A `de-cloud-*` name holds no
/// local memory and never appears. Sorted by name.
pub fn running_memory(state: &SandboxState) -> Vec<(String, u64)> {
    let mut out: Vec<(String, u64)> = state
        .memory
        .lock()
        .unwrap_or_log()
        .iter()
        .filter(|(name, _)| !is_cloud_sandbox(name))
        .map(|(name, bytes)| (name.clone(), *bytes))
        .collect();
    out.sort();
    out
}

/// Record `name` as holding `bytes` of local sandbox memory, beside its
/// entry in the created set: the write side of [`running_memory`].
pub fn record_created(state: &SandboxState, name: &str, bytes: u64) {
    state
        .memory
        .lock()
        .unwrap_or_log()
        .insert(name.to_string(), bytes);
}

/// Count a sandbox the created set already answers for (a reuse, not a
/// create) when it holds no record: a stopped sandbox dropped its record,
/// and the exec the reuse leads to starts it again. A record already there
/// stays as it is; a cloud sandbox takes none.
pub fn record_reused(
    state: &SandboxState,
    cfg: &crate::config::SandboxConfig,
    name: &str,
    profile: &crate::config::SandboxProfile,
) {
    if profile.cloud.is_some() || is_cloud_sandbox(name) {
        return;
    }
    state
        .memory
        .lock()
        .unwrap_or_log()
        .entry(name.to_string())
        .or_insert_with(|| create_memory(&cfg.limits.memory, profile));
}

/// Drop `name`'s memory record: a stopped or removed sandbox frees its
/// memory, so the next create can take the budget it released.
pub fn forget_record(state: &SandboxState, name: &str) {
    state.memory.lock().unwrap_or_log().remove(name);
}

/// The budget mutex's guard, taken across check → create → record on every
/// local create path (`ensure_sandbox`, the trial create): two creates
/// cannot both pass on the same headroom, because the second reads the
/// running set only after the first has recorded its own memory.
pub async fn budget_gate(state: &SandboxState) -> tokio::sync::MutexGuard<'_, ()> {
    state.budget.lock().await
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

/// The refusal when the budget cannot hold one more sandbox: the budget,
/// the memory in use, each running sandbox with its size, and the tools
/// that free memory or show what is running. Starts
/// `sandbox unavailable:` — the reason is handed to the model, never
/// raised, and never wrapped again by a caller. Pure.
fn refusal(budget: u64, running: &[(String, u64)]) -> String {
    let in_use: u64 = running.iter().map(|(_, bytes)| bytes).sum();
    let rows: Vec<String> = running
        .iter()
        .map(|(name, bytes)| format!("{name} ({})", ByteSize::from_bytes(*bytes)))
        .collect();
    format!(
        "sandbox unavailable: the sandbox memory budget [sandbox] max_memory = {} is \
         full: {} is in use by {} — free some with stop_sandbox (list_sandboxes \
         shows what is running) or remove one with remove_sandbox to make room",
        ByteSize::from_bytes(budget),
        ByteSize::from_bytes(in_use),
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

/// The budget check a local create runs, against the running set the
/// caller's own `SandboxState` holds: `None` means the create may proceed
/// (the budget holds, or the create is not the budget's concern — a
/// `de-cloud-*` name or a cloud profile); `Some(reason)` is the refusal.
/// Pure over `running`; the caller reads the state under the budget gate.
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
