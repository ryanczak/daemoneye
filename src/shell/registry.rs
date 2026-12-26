//! The in-memory shell registry: id grammar, ownership, per-owner caps, and
//! slot allocation with spawn-outside-the-lock, plus startup adoption of the
//! shells surviving a daemon restart, the sweep of dead hosts' leftovers, and
//! the record reaper for exited shells.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use crate::shell::foreground::Foreground;
use crate::util::UnpoisonExt;

/// A canonical shell id: `s` followed by 1–9 ASCII digits. The grammar is
/// owned by `launch::validate_shell_id`; `parse` delegates to it rather than
/// duplicating a second security boundary that would drift.
#[derive(Clone, Debug)]
pub struct ShellId(String);

impl ShellId {
    pub fn parse(s: &str) -> anyhow::Result<ShellId> {
        super::launch::validate_shell_id(s)?;
        Ok(ShellId(s.to_string()))
    }

    pub fn from_index(n: u32) -> ShellId {
        ShellId(format!("s{n}"))
    }

    /// The numeric part of the id.
    pub fn index(&self) -> u32 {
        let digits = &self.0[1..];
        // Both constructors guarantee a numeric suffix via the shared grammar,
        // so the split is always parseable.
        digits.parse().unwrap_or(0)
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ShellId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Who owns a shell, and the unit per-owner caps are enforced over.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Owner {
    Chat(String),
    Ghost(String),
    /// A scheduled job's shells (`ActionOn::Script`), keyed by the job id.
    Scheduler(String),
    /// A shell adopted at daemon startup from a live host left behind by a
    /// previous daemon. When the shell was spawned by this release or a
    /// later one, its owner and host were recorded in the `<id>.owner`
    /// sidecar and adoption restores both; a shell spawned before the
    /// sidecar existed keeps this value and the implicit local host, so a
    /// shell adopted with neither record is owned by nobody — which is why
    /// any chat session may close it, while a ghost, scheduler or user caller
    /// may not.
    Adopted,
    /// A shell the user opened with `/shell` (M23), from any chat session.
    User,
}

impl Owner {
    /// The cap-grouping key. The kind prefix makes a chat session and a ghost
    /// job that share an id string distinct owners.
    pub fn key(&self) -> String {
        match self {
            Owner::Chat(id) => format!("chat:{id}"),
            Owner::Ghost(id) => format!("ghost:{id}"),
            Owner::Scheduler(id) => format!("scheduler:{id}"),
            Owner::Adopted => "adopted".to_string(),
            Owner::User => "user".to_string(),
        }
    }

    /// Whether this caller may run commands in, or type into, a shell whose
    /// owner key is `shell_owner`: its own shells, and — for a chat session —
    /// the user's (`/shell`), which every such action reaches only through an
    /// approval that is always asked. A ghost never drives the user's shells.
    pub fn may_drive(&self, shell_owner: &str) -> bool {
        shell_owner == self.key()
            || (shell_owner == Owner::User.key() && matches!(self, Owner::Chat(_)))
    }

    /// The inverse of [`key`](Self::key) for the four kinds a spawn can
    /// have: `chat:<id>`, `ghost:<id>`, `scheduler:<id>` and `user`.
    /// Anything else is `None` — an unknown kind, an id that is empty, no
    /// colon on a kind that carries an id, or `adopted`, which a spawn never
    /// writes (adoption derives it when the sidecar is absent, never from a
    /// key).
    pub fn from_key(key: &str) -> Option<Owner> {
        if key == Owner::User.key() {
            return Some(Owner::User);
        }
        // `user` above has no colon by shape; every other key must carry one.
        let (kind, id) = key.split_once(':')?;
        if id.is_empty() {
            return None;
        }
        match kind {
            "chat" => Some(Owner::Chat(id.to_string())),
            "ghost" => Some(Owner::Ghost(id.to_string())),
            "scheduler" => Some(Owner::Scheduler(id.to_string())),
            _ => None,
        }
    }
}

/// Whether `id` names a shell the user owns (opened with `/shell`).
pub fn is_user_shell(reg: &ShellRegistry, id: &str) -> bool {
    with_shells(reg, |store| {
        store
            .get(id)
            .is_some_and(|record| matches!(record.owner, Owner::User))
    })
}

/// One entry in the registry, keyed in the underlying map by the id string.
#[derive(Debug)]
pub struct ShellRecord {
    pub id: ShellId,
    pub owner: Owner,
    /// Where this shell runs. `HostId::Local` for every shell the daemon
    /// spawns today; a named host arrives with the SSH spawn.
    pub host: crate::host::HostId,
    /// The sbx sandbox this shell's child runs in (`sbx exec -it <sandbox> bash`),
    /// or `None` for a shell on the host itself. A sandbox shell is only ever
    /// handed to a caller that asks for that sandbox.
    pub sandbox: Option<String>,
    /// The `[sandbox.profile.<name>]` this sandbox shell was opened from, or
    /// `None` for a host shell, a ghost's or chat's sandbox shell, or an
    /// adopted shell whose sidecar names no profile.
    pub profile: Option<String>,
    pub started_unix: u64,
    /// Set when this shell was created to serve exactly one command for its
    /// whole life — a background run. Unlike `interactive` this is decided at
    /// creation, not discovered later: the shell is never offered to another
    /// command, so a background job and the owner's foreground commands can
    /// never land in the same shell (08b's poisoning rule).
    pub dedicated: bool,
    /// Unix seconds when this shell's host was **first observed** dead, set by
    /// the reaper. `None` while the host is alive. The record is kept for
    /// `[shells] exited_retention` after this, so an operator can still
    /// see that the shell existed.
    pub exited_unix: Option<u64>,
    /// The most recent `Foreground` the daemon observed on this shell, with
    /// the unix second it was observed at. Written by every `Status`-probing
    /// read (`read_shell_screen` today), never asserted — the classification
    /// is an observation the prompt block and phase 02's decisions read, and
    /// decisions always probe live rather than trust it.
    pub last_foreground: Option<(Foreground, u64)>,
    /// The marker-wrapped command the daemon currently has outstanding on
    /// this shell, and the unix second it started. Set immediately before a
    /// wrapped command is written and cleared on every way the run ends, so
    /// it is the daemon's own "this shell is busy with *this*" fact; a
    /// transport shell's classification reads it (D3) because the local
    /// terminal cannot say anything there.
    pub in_flight: Option<InFlight>,
    /// The OSC 7501 program-status records the shell host's last live
    /// `Status` probe carried, as a bounded live refresh stored them.
    /// Formatting reads only what is stored, never the socket.
    pub last_programs: Vec<crate::shell::program_status::Record>,
    /// Unix second sudo last said it was authorized in this shell, asked with
    /// `sudo -n -v` after a sudo command ended there. sudo caches the
    /// credential per tty, and every PTY shell is its own tty, so this marks the shell
    /// whose sudo session may still be live (see `[shells] sudo_window`).
    pub sudo_ok_unix: Option<u64>,
    /// The last command launched interactively on this shell
    /// (`run_terminal_command(interactive: true)`), masked, with the unix
    /// second the launch happened. A launch is typed input, not a
    /// marker-wrapped command, so the recording's index never lists it; this
    /// field is how the shell list can still show a last command for the
    /// shell (issue #41). `None` until a launch happens on the shell.
    pub last_launch: Option<(String, u64)>,
}

/// A wrapped command the daemon has outstanding on a shell: what it is and
/// when it was written. `handed_off` marks a foreground command handed to
/// the `wait: false` watcher (M53 01a): it counts as a background line even on a
/// non-dedicated shell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFlight {
    pub cmd: String,
    pub started_unix: u64,
    pub handed_off: bool,
}

/// Shared registry of live shells.
///
/// A newtype rather than an alias so the inner mutex cannot be locked from
/// outside this module: `with_shells` is the only way in, which is what keeps
/// blocking work out of the critical section.
#[derive(Clone, Debug, Default)]
pub struct ShellRegistry(Arc<Mutex<HashMap<String, ShellRecord>>>);

impl ShellRegistry {
    /// Test-only escape hatch for asserting the guard was released.
    ///
    /// Deliberately `#[cfg(test)]`: production code must go through
    /// `with_shells`, and a non-blocking peek is only ever needed to prove a
    /// lock is *not* held.
    #[cfg(test)]
    pub fn try_lock(
        &self,
    ) -> std::sync::TryLockResult<std::sync::MutexGuard<'_, HashMap<String, ShellRecord>>> {
        self.0.try_lock()
    }
}

/// Run `f` with exclusive access to the shell map. The guard's lifetime is the
/// closure body, so it cannot escape or be held across an `.await`. Never call
/// anything inside `f` that takes this lock again: `std::sync::Mutex` is not
/// reentrant and a nested acquisition would deadlock every IPC handler that
/// touches the registry. Collect what you need, return it, and act after the
/// closure returns.
pub fn with_shells<T>(
    reg: &ShellRegistry,
    f: impl FnOnce(&mut HashMap<String, ShellRecord>) -> T,
) -> T {
    let mut store = reg.0.lock().unwrap_or_log();
    f(&mut store)
}

/// Record that `cmd` is now outstanding on `id`'s shell: called immediately
/// before the wrapped command is written. A no-op when the id is not in the
/// registry.
pub fn set_in_flight(reg: &ShellRegistry, id: &ShellId, cmd: &str, started_unix: u64) {
    set_in_flight_handed_off(reg, id, cmd, started_unix, false);
}

/// [`set_in_flight`] with the hand-off mark: a foreground command handed to
/// the `wait: false` watcher (M53 01b1) shows as a background line even on the
/// session's ordinary shell. A no-op when the id is not in the registry.
pub fn set_in_flight_handed_off(
    reg: &ShellRegistry,
    id: &ShellId,
    cmd: &str,
    started_unix: u64,
    handed_off: bool,
) {
    with_shells(reg, |store| {
        if let Some(record) = store.get_mut(id.as_str()) {
            record.in_flight = Some(InFlight {
                cmd: cmd.to_string(),
                started_unix,
                handed_off,
            });
        }
    });
}

/// Clear the outstanding-command mark on `id`'s shell. A no-op when the id is
/// not in the registry.
pub fn clear_in_flight(reg: &ShellRegistry, id: &ShellId) {
    with_shells(reg, |store| {
        if let Some(record) = store.get_mut(id.as_str()) {
            record.in_flight = None;
        }
    });
}

/// A guard holding `in_flight` on one shell: set on construction, cleared on
/// **every** exit — including an early `?` — by its `Drop`, so no run can end
/// with the mark still set.
pub struct InFlightGuard<'a> {
    reg: &'a ShellRegistry,
    id: ShellId,
}

impl<'a> InFlightGuard<'a> {
    pub fn new(reg: &'a ShellRegistry, id: ShellId, cmd: &str, started_unix: u64) -> Self {
        set_in_flight(reg, &id, cmd, started_unix);
        Self { reg, id }
    }

    /// The shell this guard holds the mark on.
    pub fn id(&self) -> &ShellId {
        &self.id
    }
}

impl Drop for InFlightGuard<'_> {
    fn drop(&mut self) {
        clear_in_flight(self.reg, &self.id);
    }
}

/// The current unix second, `0` if the clock is somehow before the epoch.
pub fn now_unix() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The lowest unused index, starting at 0. Fills holes: `{0, 1, 3}` yields `2`.
pub fn allocate_index(occupied: &HashSet<u32>) -> u32 {
    let mut candidate = 0;
    while occupied.contains(&candidate) {
        candidate += 1;
    }
    candidate
}

/// A refusal because the owner already holds its cap of shells. Typed so
/// callers can tell it apart from a spawn failure in the error chain.
#[derive(Debug)]
pub struct OwnerCapExceeded {
    pub owner: String,
    pub held: u32,
    pub max_per_owner: u32,
}

impl fmt::Display for OwnerCapExceeded {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "owner '{}' already holds {} shells (cap {})",
            self.owner, self.held, self.max_per_owner
        )
    }
}

impl std::error::Error for OwnerCapExceeded {}

/// `Ok(())` when `owner` may take one more shell. `max_per_owner == 0` means
/// unlimited.
pub fn check_owner_cap(
    existing: &HashMap<String, ShellRecord>,
    owner: &Owner,
    max_per_owner: u32,
) -> anyhow::Result<()> {
    if max_per_owner == 0 {
        return Ok(());
    }
    let owner_key = owner.key();
    let held = existing
        .values()
        .filter(|record| record.owner.key() == owner_key)
        .filter(|record| record.exited_unix.is_none())
        .count() as u32;
    if held >= max_per_owner {
        return Err(anyhow::Error::new(OwnerCapExceeded {
            owner: owner_key.to_string(),
            held,
            max_per_owner,
        }));
    }
    Ok(())
}

/// Reserve a slot for `owner` under the lock, then run the caller-provided
/// spawn against that id with the lock released. On a failed spawn the
/// reservation is undone before returning the error, so a slow or failing
/// spawn never stalls the registry and never leaks its slot.
///
/// The spawn is a parameter precisely so a caller decides what "spawn" means:
/// production passes a closure wrapping the detached host launch, tests pass
/// stubs over the pure registry state.
pub async fn spawn_for<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    dedicated: bool,
    spawn: F,
) -> anyhow::Result<ShellId>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    spawn_for_on_host(
        reg,
        owner,
        max_per_owner,
        crate::host::HostId::Local,
        dedicated,
        spawn,
    )
    .await
}

/// `spawn_for` on a named host: the record it stamps carries `host`, so every
/// reader of `record.host` (`marker_shell_name`, the `[SHELLS]` block) treats
/// the shell as remote. Additive over `spawn_for` on purpose — the local form
/// stays a one-line delegation, keeping its twelve call sites compiling
/// untouched.
pub async fn spawn_for_on_host<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    host: crate::host::HostId,
    dedicated: bool,
    spawn: F,
) -> anyhow::Result<ShellId>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    spawn_for_placed(reg, owner, max_per_owner, host, None, dedicated, spawn).await
}

/// `spawn_for` for a shell whose child runs inside the sbx sandbox `sandbox`.
/// The shell process itself is local; its commands run in the VM.
pub async fn spawn_for_in_sandbox<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    sandbox: String,
    dedicated: bool,
    spawn: F,
) -> anyhow::Result<ShellId>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    spawn_for_placed(
        reg,
        owner,
        max_per_owner,
        crate::host::HostId::Local,
        Some(sandbox),
        dedicated,
        spawn,
    )
    .await
}

async fn spawn_for_placed<F, Fut>(
    reg: &ShellRegistry,
    owner: Owner,
    max_per_owner: u32,
    host: crate::host::HostId,
    sandbox: Option<String>,
    dedicated: bool,
    spawn: F,
) -> anyhow::Result<ShellId>
where
    F: FnOnce(ShellId) -> Fut,
    Fut: std::future::Future<Output = anyhow::Result<()>>,
{
    let id = with_shells(reg, |store| -> anyhow::Result<ShellId> {
        check_owner_cap(store, &owner, max_per_owner)?;
        let occupied = store.values().map(|record| record.id.index()).collect();
        let id = ShellId::from_index(allocate_index(&occupied));
        let started_unix = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        store.insert(
            id.as_str().to_string(),
            ShellRecord {
                id: id.clone(),
                owner: owner.clone(),
                host: host.clone(),
                sandbox,
                profile: None,
                started_unix,
                dedicated,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
        Ok(id)
    })?;

    if let Err(e) = spawn(id.clone()).await {
        with_shells(reg, |store| {
            store.remove(id.as_str());
        });
        return Err(e);
    }
    // Best-effort: the shell is live; a write failure loses only its
    // recovery after a daemon restart, so it must not fail the spawn.
    if let Err(e) = write_owner_sidecar(&crate::config::shells_dir(), id.as_str(), &owner, &host) {
        log::warn!(
            "shell {}: owner sidecar write failed ({}), the shell will be \
             adopted without its owner after a restart",
            id.as_str(),
            e
        );
    }
    Ok(id)
}

/// Whether the host identified by `lock` is still alive. The flock is the
/// liveness oracle, not a socket connect: a bound-but-unserved socket is
/// indistinguishable from a healthy one mid-startup. A `Held` outcome means a
/// live host holds the lock; `Ok` means nobody does. An unreadable lock fails
/// **closed** — we could not prove the host dead, and the caller deletes files
/// based on this answer, so a probe that cannot verify must not report death.
pub fn host_is_alive(lock: &Path) -> bool {
    match crate::instance::InstanceLock::acquire(lock) {
        Ok(guard) => {
            drop(guard);
            false
        }
        Err(crate::instance::AcquireError::Held { .. }) => true,
        Err(crate::instance::AcquireError::Io(_)) => true,
    }
}

/// Shell ids with a socket in `dir`, sorted by index. Ignores anything whose
/// stem is not a valid shell id. The name grammar is the identity gate: a
/// production shell socket is a real AF_UNIX socket, for which
/// `FileType::is_file()` is false, so an entry that is neither a regular file
/// nor a socket (a directory, most obviously) is skipped.
pub fn scan_shell_ids(dir: &Path) -> Vec<ShellId> {
    use std::os::unix::fs::FileTypeExt;

    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for entry in entries.flatten() {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if !file_type.is_file() && !file_type.is_socket() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let Some(stem) = name.strip_suffix(".sock") else {
            continue;
        };
        if let Ok(id) = ShellId::parse(stem) {
            ids.push(id);
        }
    }
    ids.sort_by_key(|id| id.index());
    ids
}

/// `(id, started_unix)` parsed from a cast filename like
/// `s3-1788699323.cast`, or `None` for anything else. The timestamp part is
/// parsed as bare digits so `s3-17-9.cast` and `s3-abc.cast` both fail.
pub fn parse_cast_name(name: &str) -> Option<(ShellId, u64)> {
    let body = name.strip_suffix(".cast")?;
    let (id_part, ts_part) = body.rsplit_once('-')?;
    let id = ShellId::parse(id_part).ok()?;
    let started_unix = ts_part.parse::<u64>().ok()?;
    Some((id, started_unix))
}

/// The most recent `started_unix` recorded for each shell id in `logs` (a cast
/// named `<id>-<started_unix>.cast`), so adoption does not invent a timestamp.
/// Empty when the directory is unreadable or has no matching casts.
fn recover_started_unix(logs: &Path) -> HashMap<String, u64> {
    let mut by_id = HashMap::new();
    if let Ok(entries) = std::fs::read_dir(logs) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some((id, ts)) = parse_cast_name(&name.to_string_lossy()) else {
                continue;
            };
            by_id
                .entry(id.as_str().to_string())
                .and_modify(|cur| {
                    if ts > *cur {
                        *cur = ts;
                    }
                })
                .or_insert(ts);
        }
    }
    by_id
}

/// Adopt every live shell in `dir` into `reg`; return the ids adopted.
///
/// The flock probe is the death decision, and it runs before the registry lock
/// is taken — the collected ids are inserted in a single `with_shells` call so
/// the probe is never serialized against the registry. Adoption bypasses
/// `check_owner_cap`: these shells already exist, and refusing to adopt one
/// would orphan a live process.
pub fn adopt_at_startup(reg: &ShellRegistry, dir: &Path, logs: &Path) -> Vec<ShellId> {
    let started = recover_started_unix(logs);
    let adopted: Vec<ShellId> = scan_shell_ids(dir)
        .into_iter()
        .filter(|id| host_is_alive(&dir.join(format!("{}.lock", id.as_str()))))
        .collect();
    // File I/O stays outside `with_shells`: collect `(id, sidecar)` and
    // `(id, owner sidecar)` pairs first, then insert under the lock.
    let sidecars: Vec<(ShellId, SandboxSidecar)> = adopted
        .iter()
        .map(|id| (id.clone(), read_sandbox_sidecar(dir, id.as_str())))
        .collect();
    let owners: Vec<(ShellId, OwnerSidecar)> = adopted
        .iter()
        .map(|id| (id.clone(), read_owner_sidecar(dir, id.as_str())))
        .collect();
    for (id, sidecar) in &sidecars {
        if matches!(sidecar, SandboxSidecar::Invalid) {
            log::warn!(
                "shell {id}: sandbox sidecar was unreadable or invalid, adopting as \
                 dedicated so it is never reused",
            );
        }
    }
    for (id, own) in &owners {
        if matches!(own, OwnerSidecar::Invalid) {
            log::warn!(
                "shell {id}: owner sidecar was unreadable or invalid, adopting as \
                 `Adopted` on the local host",
            );
        }
    }
    with_shells(reg, |store| {
        for ((id, sidecar), (_, own)) in sidecars.iter().zip(owners.iter()) {
            let started_unix = started.get(id.as_str()).copied().unwrap_or(0);
            let (sandbox, dedicated, profile) = match sidecar {
                // No sidecar: a shell on the host itself.
                SandboxSidecar::Absent => (None, false, None),
                SandboxSidecar::Sandbox(name, profile) => {
                    (Some(name.clone()), false, profile.clone())
                }
                // A bad sidecar fails closed: the child is probably in a VM
                // but which one is unknown, so the shell must never be
                // handed to another command.
                SandboxSidecar::Invalid => (None, true, None),
            };
            // No sidecar means the shell predates the owner record: today's
            // adoption, `Adopted` on the implicit local host. A bad one fails
            // closed the same way, with one warn naming the id.
            let (owner, host) = match own {
                OwnerSidecar::Record((owner, host)) => (owner.clone(), host.clone()),
                OwnerSidecar::Absent | OwnerSidecar::Invalid => {
                    (Owner::Adopted, crate::host::HostId::Local)
                }
            };
            store.insert(
                id.as_str().to_string(),
                ShellRecord {
                    id: id.clone(),
                    owner,
                    host,
                    sandbox,
                    profile,
                    started_unix,
                    // An adopted shell's `dedicated` carries its sidecar's
                    // verdict: a bad sidecar fails closed (see above), so a
                    // probably-in-a-VM child is never reused for another
                    // command; a good one keeps the shell reusable, which is
                    // today's behaviour.
                    dedicated,
                    exited_unix: None,
                    last_foreground: None,
                    in_flight: None,
                    last_programs: Vec::new(),
                    sudo_ok_unix: None,
                    last_launch: None,
                },
            );
        }
    });
    adopted
}

/// What `<dir>/<id>.sandbox` says about a shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxSidecar {
    /// No sidecar: a shell on the host itself.
    Absent,
    /// The sandbox this shell's child runs in, plus — when the sidecar's
    /// second line names a valid profile — the `[sandbox.profile.<name>]`
    /// the shell was opened from.
    Sandbox(String, Option<String>),
    /// A sidecar exists but is unreadable or does not name a daemon sandbox.
    Invalid,
}

/// The sidecar path recording which sandbox `<id>`'s shell child runs in.
pub fn sandbox_sidecar_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.sandbox"))
}

/// Write the sandbox sidecar for `id`: the sandbox name on the first line
/// and, when `profile` is given, the profile name on the second, each
/// followed by a newline. Does not create `dir`; the caller does.
pub fn write_sandbox_sidecar(
    dir: &Path,
    id: &str,
    sandbox: &str,
    profile: Option<&str>,
) -> std::io::Result<()> {
    let mut content = format!("{sandbox}\n");
    if let Some(p) = profile {
        content.push_str(p);
        content.push('\n');
    }
    std::fs::write(sandbox_sidecar_path(dir, id), content.into_bytes())
}

/// Read the sandbox sidecar for `id`. `NotFound` means no sidecar was ever
/// written (a plain shell host) and reads as `Absent`; any other read error
/// fails closed as `Invalid`, as does content that does not name a daemon
/// sandbox — the same gate the sandbox sweep deletes by, so a file an
/// operator wrote can never be adopted as a sandbox shell. The optional
/// second line is the `[sandbox.profile.<name>]` the shell was opened from:
/// a name that is not a valid profile name is ignored with one warn, and a
/// one-line sidecar (the pre-05a format) reads with no profile.
pub fn read_sandbox_sidecar(dir: &Path, id: &str) -> SandboxSidecar {
    match std::fs::read_to_string(sandbox_sidecar_path(dir, id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SandboxSidecar::Absent,
        Err(_) => SandboxSidecar::Invalid,
        Ok(content) => {
            let mut lines = content.lines();
            let sandbox = lines.next().map(str::trim);
            match sandbox {
                Some(name) if crate::shell::sbx::is_daemon_sandbox(name) => {
                    let profile = lines.next().map(str::trim);
                    match profile {
                        Some(p) if valid_profile_name(p) => {
                            SandboxSidecar::Sandbox(name.to_string(), Some(p.to_string()))
                        }
                        Some(p) => {
                            log::warn!(
                                "shell {id}: sandbox sidecar's profile line \
                                 `{p}` is not a valid profile name, ignoring it"
                            );
                            SandboxSidecar::Sandbox(name.to_string(), None)
                        }
                        None => SandboxSidecar::Sandbox(name.to_string(), None),
                    }
                }
                _ => SandboxSidecar::Invalid,
            }
        }
    }
}

/// A profile name as `[sandbox.profile.<name>]` keys accept: non-empty
/// `[A-Za-z0-9_-]+`.
fn valid_profile_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// What `<dir>/<id>.owner` says about a shell.
#[derive(Debug, Clone)]
pub enum OwnerSidecar {
    /// No sidecar: a shell spawned before the sidecar existed.
    Absent,
    /// The owner and host the sidecar records.
    Record((Owner, crate::host::HostId)),
    /// A sidecar exists but is unreadable, malformed, or names an owner kind
    /// a spawn can never have (`Owner::from_key` refuses it) or a host
    /// `HostId::parse` rejects.
    Invalid,
}

/// The sidecar path recording which owner and host `<id>`'s shell belongs to.
pub fn owner_sidecar_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.owner"))
}

/// Write the owner sidecar for `id`: the owner key on the first line and the
/// host's name on the second, each followed by a newline. Does not create
/// `dir`; the caller does.
pub fn write_owner_sidecar(
    dir: &Path,
    id: &str,
    owner: &Owner,
    host: &crate::host::HostId,
) -> std::io::Result<()> {
    std::fs::write(
        owner_sidecar_path(dir, id),
        format!("{}\n{}\n", owner.key(), host.as_str()).into_bytes(),
    )
}

/// Read the owner sidecar for `id`. `NotFound` means no sidecar was ever
/// written (a shell spawned before the sidecar existed) and reads as
/// `Absent`; any other read error, a shape that is not two lines, an owner
/// kind `Owner::from_key` refuses, or a host `HostId::parse` rejects fails
/// closed as `Invalid`.
pub fn read_owner_sidecar(dir: &Path, id: &str) -> OwnerSidecar {
    match std::fs::read_to_string(owner_sidecar_path(dir, id)) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => OwnerSidecar::Absent,
        Err(_) => OwnerSidecar::Invalid,
        Ok(content) => {
            let mut lines = content.lines();
            let owner = lines.next().and_then(Owner::from_key);
            let host = lines
                .next()
                .and_then(|name| crate::host::HostId::parse(name).ok());
            match (owner, host) {
                (Some(owner), Some(host)) => OwnerSidecar::Record((owner, host)),
                _ => OwnerSidecar::Invalid,
            }
        }
    }
}

/// Reap exited shells. For each record: probe its host; a live host clears any
/// exit stamp, a newly dead host is stamped with `now_unix`, and a host
/// stamped `retention_secs` or more ago has its record removed (so
/// `retention_secs == 0` removes a dead shell on the pass after it was
/// stamped). Returns the ids removed. The host's socket, lock and `.cast` log
/// have their own lifecycles (`sweep_stale`, the daemon's log sweep) and are
/// left alone here.
pub fn reap_exited(reg: &ShellRegistry, retention_secs: u64, now_unix: u64) -> Vec<ShellId> {
    reap_exited_with(reg, retention_secs, now_unix, host_is_alive)
}

pub(crate) fn reap_exited_with(
    reg: &ShellRegistry,
    retention_secs: u64,
    now_unix: u64,
    probe: impl Fn(&Path) -> bool,
) -> Vec<ShellId> {
    let keys: Vec<String> = with_shells(reg, |store| store.keys().cloned().collect());
    let outcomes: HashMap<String, bool> = keys
        .iter()
        .map(|key| {
            let lock = super::launch::lock_path(key);
            (key.clone(), probe(&lock))
        })
        .collect();
    let mut reaped = with_shells(reg, |store| {
        let mut reaped: Vec<ShellId> = Vec::new();
        for (key, record) in store.iter_mut() {
            let Some(alive) = outcomes.get(key) else {
                continue;
            };
            if *alive {
                // The probe fails closed. A transient read failure must not
                // leave a stale stamp that reaps a live shell later.
                record.exited_unix = None;
                continue;
            }
            match record.exited_unix {
                None => record.exited_unix = Some(now_unix),
                Some(stamp) if now_unix.saturating_sub(stamp) >= retention_secs => {
                    reaped.push(record.id.clone());
                }
                Some(_) => {}
            }
        }
        for id in &reaped {
            store.remove(id.as_str());
        }
        reaped
    });
    reaped.sort_by_key(|id| id.index());
    if !reaped.is_empty() {
        let ids: Vec<&str> = reaped.iter().map(|id| id.as_str()).collect();
        log::info!(
            "shell registry: reaped {} exited shell(s): {ids:?}",
            reaped.len()
        );
    }
    reaped
}

// The dead-host sweeps live in the `registry_sweep` child module; they are
// re-exported here so `registry`'s callers and tests see one surface. The
// M52 09a stamp pass (`stamp_dead_hosts*`) lives there too, keeping
// `registry.rs` inside its hygiene allowlist line.
pub use super::registry_sweep::{reap_and_sweep, stamp_dead_hosts, sweep_orphaned, sweep_stale};

#[cfg(test)]
pub(crate) use super::registry_sweep::{STAMP_GRACE_SECS, stamp_dead_hosts_with};

#[cfg(test)]
#[path = "registry_tests.rs"]
mod tests;
