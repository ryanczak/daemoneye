//! The dead-host sweeps beside the registry: `sweep_stale` runs once at
//! startup; `sweep_orphaned` runs on the maintenance tick,
//! `reap_and_sweep` is the tick's reaper + sweeper in one call, and
//! `stamp_dead_hosts` (M52 09a) is the stamp-only pass the 1 s counters
//! tick runs so a shell whose host died on its own leaves the counters at
//! once instead of waiting for the hourly reap.

use super::launch;
use super::registry::{
    ShellId, ShellRegistry, host_is_alive, owner_sidecar_path, reap_exited, sandbox_sidecar_path,
    scan_shell_ids, with_shells,
};
use std::path::Path;

/// The stamp-only half of `reap_exited` (issue #42): for every record whose
/// `exited_unix` is `None`, probe `host_is_alive`; the dead ones get
/// `exited_unix = now_unix`, so the shell list, `top`, `list_shells` and the
/// status bar's counters stop counting a shell whose host died on its own —
/// an `sbx stop` by hand, a VM crash, a killed host — the same second
/// instead of at the hourly reap.
///
/// It never removes a record and never clears a stamp: removal and
/// unstamping stay with `reap_exited` on the hourly maintenance tick. The
/// probes run outside the registry lock, exactly as `reap_exited_with`'s
/// do; the store pass stamps in one acquisition. `host_is_alive` fails
/// closed (an unreadable lock reads alive), so only a host whose lock
/// nobody holds is stamped.
///
/// A record younger than [`STAMP_GRACE_SECS`] is skipped. `spawn_for`
/// inserts the record before the host process starts and takes its lock,
/// so a probe in that gap would stamp a shell that is still starting (and
/// a stamped sandbox shell no longer holds its sandbox). A probe also
/// takes the lock itself for a moment, and the grace keeps that away from
/// a host about to acquire it.
pub fn stamp_dead_hosts(reg: &ShellRegistry, now_unix: u64) -> usize {
    stamp_dead_hosts_with(reg, now_unix, host_is_alive)
}

/// How old a record must be before the stamp pass probes it: past the
/// host's ready wait (10 s in `launch::spawn_detached`'s caller), with room
/// to spare.
pub(crate) const STAMP_GRACE_SECS: u64 = 15;

/// [`stamp_dead_hosts`] over an injected probe — the seam tests drive, the
/// way [`reap_exited_with`] takes one.
pub(crate) fn stamp_dead_hosts_with(
    reg: &ShellRegistry,
    now_unix: u64,
    probe: impl Fn(&Path) -> bool,
) -> usize {
    let unstamped: Vec<String> = with_shells(reg, |store| {
        store
            .values()
            .filter(|record| {
                record.exited_unix.is_none()
                    && now_unix.saturating_sub(record.started_unix) > STAMP_GRACE_SECS
            })
            .map(|record| record.id.as_str().to_string())
            .collect()
    });
    let outcomes: Vec<(String, bool)> = unstamped
        .into_iter()
        .map(|key| {
            let alive = probe(&launch::lock_path(&key));
            (key, alive)
        })
        .collect();
    with_shells(reg, |store| {
        let mut stamped = 0usize;
        for (key, alive) in &outcomes {
            if *alive {
                continue;
            }
            if let Some(record) = store.get_mut(key.as_str())
                && record.exited_unix.is_none()
            {
                record.exited_unix = Some(now_unix);
                stamped += 1;
            }
        }
        stamped
    })
}

/// Remove the socket and lock of every DEAD host in `dir`; return the ids
/// swept. A live host's files are never removed — the same probe that
/// authorizes adoption *denies* the deletion here.
pub fn sweep_stale(dir: &Path) -> Vec<ShellId> {
    let mut swept = Vec::new();
    for id in scan_shell_ids(dir) {
        if host_is_alive(&dir.join(format!("{}.lock", id.as_str()))) {
            continue;
        }
        sweep_files(dir, &id);
        swept.push(id);
    }
    swept
}

/// The file half of both sweeps: remove `<id>.sock`, `<id>.lock` and the
/// two sidecars. The caller has already decided the host is dead.
fn sweep_files(dir: &Path, id: &ShellId) {
    let _ = std::fs::remove_file(dir.join(format!("{}.sock", id.as_str())));
    let _ = std::fs::remove_file(dir.join(format!("{}.lock", id.as_str())));
    // Most shells have no sidecar; ignore the error there.
    let _ = std::fs::remove_file(sandbox_sidecar_path(dir, id.as_str()));
    let _ = std::fs::remove_file(owner_sidecar_path(dir, id.as_str()));
}

/// Sweep the files of dead hosts the registry no longer holds: for every id
/// `scan_shell_ids` finds in `dir` that has **no record** in `reg` and whose
/// host is dead, remove the same files `sweep_stale` removes, and return the
/// ids swept. Where `sweep_stale` runs once at startup, this runs on the
/// maintenance tick — a reaped record leaves its files behind, and without
/// this they would accumulate while the daemon runs.
///
/// The fence is "no record", not "exited": a probe re-creates a missing
/// `<id>.lock`, so touching the files of an id the registry still holds would
/// cycle — swept one tick, back the next. An id with a record — live, exited
/// or in flight — is never touched, nor is a live host's. Ids are collected
/// under one `with_shells` acquisition; every probe and `remove_file` runs
/// with the lock released — the collect-then-act shape.
pub fn sweep_orphaned(reg: &ShellRegistry, dir: &Path) -> Vec<ShellId> {
    let scanned = scan_shell_ids(dir);
    let orphaned: Vec<ShellId> = with_shells(reg, |store| {
        scanned
            .into_iter()
            .filter(|id| !store.contains_key(id.as_str()))
            .collect()
    });
    let mut swept = Vec::new();
    for id in orphaned {
        if host_is_alive(&dir.join(format!("{}.lock", id.as_str()))) {
            continue;
        }
        sweep_files(dir, &id);
        swept.push(id);
    }
    swept
}

/// The maintenance tick's reaper + sweeper in one call: reap the records past
/// their exit retention, then sweep the files of any dead host the registry
/// no longer holds — including the records just reaped, so a shell reaped on
/// this tick has its files swept on the same tick rather than the next.
pub fn reap_and_sweep(
    reg: &ShellRegistry,
    dir: &Path,
    retention_secs: u64,
    now_unix: u64,
) -> Vec<ShellId> {
    let _reaped = reap_exited(reg, retention_secs, now_unix);
    sweep_orphaned(reg, dir)
}
