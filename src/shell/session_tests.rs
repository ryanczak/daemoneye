use super::*;
use crate::shell::PtyBackend;
use crate::shell::client;
use crate::shell::host;
use crate::shell::now_unix;
use crate::shell::registry::ShellRecord;
use crate::shell::registry::spawn_for_in_sandbox;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The `spawn` substitute tests pass instead of `spawn_detached_host`
/// (F4): an in-process host that serves the *configured* socket for `id`
/// and holds (leaked) the per-id instance lock, so it reads as alive to
/// later `host_is_alive` probes exactly as a real host would. The caller's
/// `test_home` guard must still be held when this runs.
async fn spawn_in_process_host(id: ShellId) -> anyhow::Result<()> {
    let dir = tempfile::tempdir().context("tempdir for cast")?;
    let cast = dir.path().join(format!("{}.cast", id.as_str()));
    let backend = PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0).context("spawning bash")?;
    let lock = crate::instance::InstanceLock::acquire(&launch::lock_path(id.as_str()))
        .context("holding the per-id instance lock")?;
    let socket = launch::socket_path(id.as_str());
    let listener = host::bind(&socket)
        .await
        .context("binding the in-process host's socket")?;
    tokio::spawn(host::serve(listener, Arc::clone(&backend)));
    std::mem::forget(lock);
    std::mem::forget(dir);
    Ok(())
}

#[tokio::test]
async fn session_creates_a_shell_when_the_owner_has_none() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("a".into());

    let (id, socket) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("a fresh owner gets a shell");

    assert_eq!(socket, launch::socket_path(id.as_str()));

    let outcome = client::run_command(
        &socket,
        "printf 'SESSION_OK\\n'; sh -c 'exit 7'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the command completes inside the timeout");
    assert_eq!(outcome.exit_code, 7);
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("SESSION_OK"),
        "output must contain the command's bytes: {text:?}"
    );

    let guard = reg.try_lock().unwrap();
    let record = guard.get(id.as_str()).expect("the record is registered");
    assert!(matches!(record.owner, Owner::Chat(ref o) if o == "a"));
}

#[tokio::test]
async fn session_reuses_the_owners_live_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("b".into());
    let spawn_calls = Arc::new(AtomicUsize::new(0));

    let host_spawn = {
        let counter = Arc::clone(&spawn_calls);
        move |id: ShellId| {
            counter.fetch_add(1, Ordering::SeqCst);
            spawn_in_process_host(id)
        }
    };

    let (first_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        host_spawn,
    )
    .await
    .expect("the first request creates a shell");

    let (second_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        |_id| async { Ok(()) },
    )
    .await
    .expect("the second request reuses the shell");

    assert_eq!(
        first_id.as_str(),
        second_id.as_str(),
        "the same owner keeps its shell id"
    );
    assert_eq!(
        spawn_calls.load(Ordering::SeqCst),
        1,
        "the live shell must be reused, not respawned"
    );
}

#[tokio::test]
async fn session_gives_different_owners_different_shells() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();

    let (ida, _) = shell_for_owner(
        &reg,
        Owner::Chat("a".into()),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner a gets a shell");
    let (idb, _) = shell_for_owner(
        &reg,
        Owner::Chat("b".into()),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner b gets a shell");

    assert_ne!(
        ida.as_str(),
        idb.as_str(),
        "distinct owners must not share a shell"
    );
    let guard = reg.try_lock().unwrap();
    assert_eq!(guard.len(), 2, "the registry holds both records");
}

/// A shell on a named host runs commands *there*; handing it to a caller
/// that asked for no host would silently relocate the command, so the
/// reuse filter excludes it even for its own owner.
#[tokio::test]
async fn a_remote_shell_is_never_reused_for_a_local_command() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("a".into());

    with_shells(&reg, |store| {
        store.insert(
            "s2".to_string(),
            ShellRecord {
                id: ShellId::from_index(2),
                owner: owner.clone(),
                host: crate::host::HostId::Named("pinky".to_string()),
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
    });
    let (id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the local request must create a fresh shell");

    assert_ne!(
        id.as_str(),
        "s2",
        "the remote shell must not be handed to a caller that named no host"
    );
    let still_there = with_shells(&reg, |store| {
        store
            .get("s2")
            .map(|r| matches!(r.host, crate::host::HostId::Named(ref n) if n == "pinky"))
    });
    assert_eq!(
        still_there,
        Some(true),
        "the remote shell must stay registered and untouched"
    );
}

#[tokio::test]
async fn session_replaces_a_shell_whose_host_is_dead() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("a".into());

    // Seed a stale record at a high index whose lock file has no live
    // holder. The reuse scan finds it dead, drops it, and the fresh
    // allocation fills the hole at 0 — a different id from the stale one.
    with_shells(&reg, |store| {
        store.insert(
            "s5".to_string(),
            ShellRecord {
                id: ShellId::from_index(5),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
    });

    let (id, socket) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("a dead host is replaced by a fresh shell");

    assert_ne!(id.as_str(), "s5", "the stale id must not be returned");
    assert_eq!(socket, launch::socket_path(id.as_str()));

    let guard = reg.try_lock().unwrap();
    assert!(
        guard.get("s5").is_none(),
        "the stale record must be dropped"
    );
    assert!(
        guard.get(id.as_str()).is_some(),
        "the fresh record must be registered"
    );
    assert_eq!(guard.len(), 1, "no extra records left behind");
}

#[tokio::test]
async fn session_honours_the_per_owner_cap() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("a".into());

    // The owner holds a live shell under a different id (s1) than the
    // dead lower-indexed one the reuse scan hits first (s0). The scan
    // drops the dead s0 and falls through to create; the cap then counts
    // the live s1 and refuses.
    with_shells(&reg, |store| {
        store.insert(
            "s0".to_string(),
            ShellRecord {
                id: ShellId::from_index(0),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
        store.insert(
            "s1".to_string(),
            ShellRecord {
                id: ShellId::from_index(1),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
    });
    let lock = launch::lock_path("s1");
    let _held = crate::instance::InstanceLock::acquire(&lock).expect("hold s1");

    let result = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        1,
        Duration::from_secs(15),
        |_id| async { Ok(()) },
    )
    .await;

    let err = result.expect_err("a request over the cap must Err, not panic");
    let msg = format!("{err:#}");
    assert!(
        msg.contains("cap") && msg.contains("1"),
        "the error must name the cap: {msg}"
    );
}

#[tokio::test]
async fn session_rolls_back_the_record_when_readiness_times_out() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("a".into());

    // The spawn succeeds without binding a socket, so `await_ready` cannot
    // succeed and must time out.
    let result = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_millis(50),
        |_id| async { Ok(()) },
    )
    .await;

    assert!(result.is_err(), "a host that never becomes ready must Err");
    let guard = reg.try_lock().unwrap();
    assert!(
        guard.is_empty(),
        "the failed shell's record must be rolled back"
    );
}

#[tokio::test]
async fn session_dedicated_shell_is_never_reused_by_shell_for_owner() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("bg".into());

    // Seed the owner a live-looking shell that had been created for
    // exactly one command's use.
    with_shells(&reg, |store| {
        store.insert(
            "s0".to_string(),
            ShellRecord {
                id: ShellId::from_index(0),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: true,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: None,
                last_launch: None,
            },
        );
    });
    let lock = launch::lock_path("s0");
    let _held = crate::instance::InstanceLock::acquire(&lock).expect("hold s0");

    let (next_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's foreground command must get a shell");

    assert_ne!(
        next_id.as_str(),
        "s0",
        "a dedicated shell is one command's exclusive property; the owner's next foreground command must not land in it"
    );

    let outcome = client::run_command(
        &launch::socket_path(next_id.as_str()),
        "printf 'FRESH_FOREGROUND\\n'",
        "bash",
        Duration::from_secs(10),
    )
    .await
    .expect("the fresh shell answers");
    let text = String::from_utf8_lossy(&outcome.output);
    assert!(
        text.contains("FRESH_FOREGROUND"),
        "the replacement shell must be usable: {text:?}"
    );
}

#[tokio::test]
async fn session_spawn_dedicated_for_creates_a_new_shell_even_when_one_is_reusable() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("bg".into());

    let (reusable_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's first shell comes up and looks reusable");

    let (dedicated_id, _) = spawn_dedicated_for(
        &reg,
        owner.clone(),
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("a background command gets its own shell");

    assert_ne!(
        reusable_id.as_str(),
        dedicated_id.as_str(),
        "spawn_dedicated_for must never reuse, even a perfectly reusable shell"
    );

    let guard = reg.try_lock().unwrap();
    let record = guard
        .get(dedicated_id.as_str())
        .expect("the dedicated shell's record is registered");
    assert!(
        record.dedicated,
        "the shell it allocated must carry the dedicated flag"
    );
    assert!(
        !guard
            .get(reusable_id.as_str())
            .expect("the foreground record must be untouched")
            .dedicated,
        "the pre-existing foreground shell keeps its status"
    );
}

#[tokio::test]
async fn session_spawn_dedicated_for_removes_the_record_when_readiness_never_arrives() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("bg".into());

    // The spawn succeeds without binding a socket, so only the readiness
    // wait can fail — exactly the case the rollback exists for.
    let result = spawn_dedicated_for(&reg, owner, 5, Duration::from_millis(50), |_id| async {
        Ok(())
    })
    .await;

    assert!(result.is_err(), "a host that never becomes ready must Err");
    let guard = reg.try_lock().unwrap();
    assert!(
        guard.is_empty(),
        "a record for a host that never came up must be rolled back, not handed to the next caller"
    );
}

/// Set `$SHELL` to fish for the assertion inside, then restore it. The
/// fish value is what mutation B must turn red on; the test itself owns
/// both the set and the cleanup because the caller cannot observe it.
fn with_fish_shell(f: impl FnOnce()) {
    let entry = std::env::var_os("SHELL");
    unsafe {
        std::env::set_var("SHELL", "/usr/bin/fish");
    }
    f();
    unsafe {
        match &entry {
            Some(value) => std::env::set_var("SHELL", value),
            None => std::env::remove_var("SHELL"),
        }
    }
}

#[test]
fn with_fish_shell_restores_the_previous_shell() {
    let _guard = crate::test_home_guard();
    let entry = std::env::var_os("SHELL");
    unsafe {
        std::env::set_var("SHELL", "/bin/probe-shell");
    }
    with_fish_shell(|| {});
    let shell = std::env::var("SHELL");
    assert_eq!(
        shell.as_deref(),
        Ok("/bin/probe-shell"),
        "with_fish_shell must restore the caller's $SHELL, not drop it: {shell:?}"
    );
    unsafe {
        match &entry {
            Some(value) => std::env::set_var("SHELL", value),
            None => std::env::remove_var("SHELL"),
        }
    }
}

/// The bug this phase exists for: a **remote** shell's marker must use
/// POSIX `$?` even when the daemon host's `$SHELL` is fish, because the
/// remote shell — not the daemon's — interprets the marker. fish's
/// `$status`, expanded by bash on the far side, is empty and no exit code
/// would ever parse.
#[test]
fn a_remote_shell_uses_the_posix_exit_variable() {
    let _guard = crate::test_home_guard();
    let named = crate::host::HostId::Named("pinky".to_string());
    with_fish_shell(|| {
        assert_eq!(
            crate::shell::pty::exit_var(&marker_shell_name(&named)),
            "$?",
            "a remote shell must ride POSIX $?, not the daemon's $SHELL"
        );
    });
    // Without the env var set the answer is the same, but the test above
    // is the load-bearing one: it is exactly the state mutation B turns
    // red in.
    assert_eq!(
        crate::shell::pty::exit_var(&marker_shell_name(&named)),
        "$?"
    );
}

/// A local shell's marker name is the daemon's login shell, unchanged from
/// before hosts existed: `exit_var` keeps mapping fish/csh/tcsh to
/// `$status`. Pinned because the remote branch must not leak into it.
#[test]
fn a_local_shell_still_uses_the_login_shell() {
    let _guard = crate::test_home_guard();
    let entry = std::env::var_os("SHELL");
    unsafe {
        std::env::set_var("SHELL", "/usr/bin/fish");
    }
    let name = marker_shell_name(&crate::host::HostId::Local);
    assert_eq!(name, "/usr/bin/fish", "a local shell names login_shell()");
    assert_eq!(
        crate::shell::pty::exit_var(&name),
        "$status",
        "local fish keeps $status"
    );
    unsafe {
        std::env::remove_var("SHELL");
    }
    assert_eq!(
        marker_shell_name(&crate::host::HostId::Local),
        "bash",
        "no $SHELL falls back to bash, as login_shell always did"
    );
    unsafe {
        match &entry {
            Some(value) => std::env::set_var("SHELL", value),
            None => std::env::remove_var("SHELL"),
        }
    }
}

/// A sandbox shell's child is always `bash`, so its marker name is POSIX
/// `"sh"` (`$?`) regardless of the daemon's `$SHELL` — the same rule a
/// remote shell gets. A record with no sandbox keeps the host's name.
#[test]
fn shell_marker_name_is_posix_inside_a_sandbox() {
    let _guard = crate::test_home_guard();
    let boxed = ShellRecord {
        id: ShellId::from_index(9),
        owner: Owner::Chat("a".into()),
        host: crate::host::HostId::Local,
        sandbox: Some("de-ghost-r1".to_string()),
        profile: None,
        started_unix: 0,
        dedicated: false,
        exited_unix: None,
        last_foreground: None,
        in_flight: None,
        last_programs: Vec::new(),
        sudo_ok_unix: None,
        last_launch: None,
    };
    let plain = ShellRecord {
        id: ShellId::from_index(10),
        owner: Owner::Chat("a".into()),
        host: crate::host::HostId::Local,
        sandbox: None,
        profile: None,
        started_unix: 0,
        dedicated: false,
        exited_unix: None,
        last_foreground: None,
        in_flight: None,
        last_programs: Vec::new(),
        sudo_ok_unix: None,
        last_launch: None,
    };
    with_fish_shell(|| {
        assert_eq!(
            shell_marker_name(&boxed),
            "sh",
            "a sandbox shell's child is bash; its marker must ride POSIX $?"
        );
        assert_eq!(
            shell_marker_name(&plain),
            login_shell(),
            "a shell with no sandbox keeps its host's marker name"
        );
    });
}

/// A host the config does not carry is refused by name, and the refusal
/// lists the ones that *are* configured so the model can correct itself
/// in one turn.
#[test]
fn an_unknown_host_is_refused_by_name() {
    let (_home, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.web01]\n\
             ssh = \"matt@web01.lan\"\n\n[hosts.db01]\nssh = \"db01\"\n",
    )
    .expect("write config");
    let err = host_entry("pinkly").expect_err("an unknown host is refused");
    let msg = err.to_string();
    assert!(
        msg.contains("pinkly"),
        "the refusal must name the unknown host: {msg}"
    );
    assert!(
        msg.contains("web01") && msg.contains("db01"),
        "the refusal must list the configured hosts: {msg}"
    );
}

/// The implicit local host is not a `[hosts]` entry and this spawn path is
/// for named hosts only; the message points at the local path that already
/// exists instead of trying to ssh loopback.
#[test]
fn the_local_host_is_refused_here() {
    let _guard = crate::test_home_guard();
    for spelling in ["local", "Local", "LOCAL", "lOcAl"] {
        let err = host_entry(spelling).expect_err("the local host is refused");
        let msg = err.to_string();
        assert!(
            msg.contains("local"),
            "the refusal must name the local host: {msg}"
        );
        assert!(
            msg.contains("implicit") || msg.contains("already runs"),
            "the refusal must point at the existing local path: {msg}"
        );
    }
}

// ── host_entry_or_bare (M21 phase-06c) ──────────────────────────────────

#[test]
fn a_configured_host_returns_its_configured_entry() {
    let (_home, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.pinky]\n\
             ssh = \"pinky-real\"\n",
    )
    .expect("write config");
    let entry = host_entry_or_bare("pinky").expect("a configured host resolves permissively");
    assert_eq!(
        entry.ssh, "pinky-real",
        "configuration still wins: the entry's own destination, not the bare name"
    );
}

#[test]
fn an_unconfigured_host_becomes_its_own_ssh_destination() {
    let (_home, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n",
    )
    .expect("write config");
    let entry = host_entry_or_bare("nope").expect("an unconfigured host is allowed");
    assert_eq!(
        entry.ssh, "nope",
        "the bare name is its own ssh(1) destination, honouring ~/.ssh/config"
    );
    assert!(
        entry.tags.is_empty() && entry.sudo_scripts.is_empty(),
        "a synthesised entry carries nothing else"
    );
}

#[test]
fn a_configured_host_with_an_empty_ssh_is_still_an_error() {
    let (_home, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.half]\n",
    )
    .expect("write config");
    let err =
        host_entry_or_bare("half").expect_err("a half-written entry is an error, not a guess");
    let msg = err.to_string();
    assert!(
        msg.contains("half") && msg.contains("ssh destination is empty"),
        "the refusal names the entry and its empty destination: {msg}"
    );
    assert!(
        !msg.contains("half\""),
        "the empty destination must never be replaced by the bare name: {msg}"
    );
}

#[test]
fn the_local_host_is_still_refused_by_the_permissive_lookup() {
    let _guard = crate::test_home_guard();
    for spelling in ["local", "LOCAL", "Local"] {
        let err =
            host_entry_or_bare(spelling).expect_err("the local host is never a remote destination");
        let msg = err.to_string();
        assert!(
            msg.contains("implicit"),
            "{spelling}'s refusal must point at the implicit host: {msg}"
        );
    }
}

#[test]
fn the_strict_lookup_still_refuses_an_unconfigured_host() {
    let (_home, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n",
    )
    .expect("write config");
    let err = host_entry("nope").expect_err("the strict lookup refuses an unknown host");
    let msg = err.to_string();
    assert!(
        msg.contains("unknown host"),
        "host_entry keeps its own refusal wording: {msg}"
    );
    assert!(
        msg.contains("no hosts are configured"),
        "the strict refusal still tells the model what to do: {msg}"
    );
}

/// Task 3's positive case: a caller asking for the shell's own host gets
/// that shell back, reused, without a spawn.
#[tokio::test]
async fn shell_for_owner_reuses_a_shell_on_the_requested_host() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("hosted".into());

    let (opened, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Named("pinky".into()),
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's pinky shell comes up");

    let (asked, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Named("pinky".into()),
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the second request on the same host is answered");

    assert_eq!(
        asked.as_str(),
        opened.as_str(),
        "a caller asking for the host a live shell runs on reuses that shell"
    );
}

/// Task 3's negative case: a host the shell is not on must not be handed
/// out — the caller gets a new shell, and the remote shell is *skipped*,
/// left in the registry for later work that names its host.
#[tokio::test]
async fn shell_for_owner_does_not_reuse_a_shell_from_another_host() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("mixed".into());

    let (remote_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Named("pinky".into()),
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's pinky shell comes up");

    let (local_id, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the local request is answered with a shell");

    assert_ne!(
        local_id.as_str(),
        remote_id.as_str(),
        "the local caller must not land in the pinky shell"
    );

    let (remote_rows, local_rows) = with_shells(&reg, |store| {
        (
            store
                .values()
                .filter(|r| r.id.as_str() == remote_id.as_str())
                .count(),
            store
                .values()
                .filter(|r| r.id.as_str() == local_id.as_str())
                .count(),
        )
    });
    assert_eq!(
        remote_rows, 1,
        "the pinky shell must be skipped, not reaped: it is still in the registry"
    );
    assert_eq!(
        local_rows, 1,
        "the fresh local shell is the one the local caller got"
    );
}

/// Wait until `probe_foreground` reports a running program on `id`'s
/// shell: the busy state the reuse skip and the refusal probe against.
/// The busy maker is a plain `sleep 30` typed at the prompt.
async fn busy_until_running(reg: &ShellRegistry, id: &ShellId) -> Foreground {
    let socket = launch::socket_path(id.as_str());
    client::send_input(&socket, b"sleep 30\n", Duration::from_secs(5))
        .await
        .expect("the shell accepts input");
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        let fg = probe_foreground(reg, id, PROBE_TIMEOUT).await;
        if matches!(fg, Foreground::Program { .. }) {
            return fg;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the shell never read busy: {fg:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// End the `sleep 30` a test started, with the byte that cancels it.
async fn cancel_busy(id: &ShellId) {
    let socket = launch::socket_path(id.as_str());
    client::send_input(&socket, b"\x03", Duration::from_secs(5))
        .await
        .expect("the shell accepts the cancel");
}

/// Task 3, read half: an idle shell probes as `Prompt` — the shell owns
/// its own terminal, which is the reuse answer.
#[tokio::test]
async fn probe_foreground_reads_a_prompt_on_an_idle_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("probe-idle".into());
    let (id, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the shell comes up");
    let fg = probe_foreground(&reg, &id, PROBE_TIMEOUT).await;
    assert_eq!(fg, Foreground::Prompt, "an idle shell is at a prompt");
    let stored = with_shells(&reg, |store| {
        store
            .get(id.as_str())
            .and_then(|r| r.last_foreground.clone())
    });
    assert_eq!(
        stored.map(|(fg, _)| fg),
        Some(Foreground::Prompt),
        "the probe stores what it observed"
    );
}

/// Task 3, busy half: a shell running `sleep 30` probes as
/// `Program { cmd: "sleep" }` — non-tui, cooked mode.
#[tokio::test]
async fn probe_foreground_names_a_running_program() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("probe-busy".into());
    let (id, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the shell comes up");
    let fg = busy_until_running(&reg, &id).await;
    assert_eq!(
        fg,
        Foreground::Program {
            cmd: "sleep".into(),
            tui: false,
        },
        "the running job is named"
    );
    cancel_busy(&id).await;
}

/// Task 3's headline case: the owner's only shell is busy with `sleep`,
/// so the caller gets a **fresh** shell and the busy one stays in the
/// registry, untouched and still running its job.
#[tokio::test]
async fn shell_for_owner_skips_a_busy_lowest_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("busy-lowest".into());
    let (busy, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's only shell comes up");
    busy_until_running(&reg, &busy).await;

    let spawn_calls = Arc::new(AtomicUsize::new(0));
    let host_spawn = {
        let counter = Arc::clone(&spawn_calls);
        move |id: ShellId| {
            counter.fetch_add(1, Ordering::SeqCst);
            spawn_in_process_host(id)
        }
    };
    let (fresh, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        host_spawn,
    )
    .await
    .expect("a busy lowest shell is skipped for a fresh one");

    assert_ne!(
        fresh.as_str(),
        busy.as_str(),
        "the busy shell must not be handed to the caller"
    );
    assert_eq!(
        spawn_calls.load(Ordering::SeqCst),
        1,
        "a fresh shell was created, not a reuse of the busy one"
    );
    let still = with_shells(&reg, |store| store.contains_key(busy.as_str()));
    assert!(still, "the busy shell is skipped, never removed");
    cancel_busy(&busy).await;
}

/// Task 3's walk case: the owner's lowest shell is busy, the next one is
/// idle, so the caller gets the **idle** one — the reuse rule walks the
/// owner's shells in index order.
#[tokio::test]
async fn shell_for_owner_reuses_the_next_idle_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("next-idle".into());
    let (lowest, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the lowest shell comes up");
    busy_until_running(&reg, &lowest).await;
    let (next, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the busy lowest shell is skipped and this one is created");
    assert_ne!(
        lowest.as_str(),
        next.as_str(),
        "fixture: two distinct shells, lowest index first"
    );

    let (got, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        |_id| async { Ok(()) },
    )
    .await
    .expect("the reuse rule answers without spawning");

    assert_eq!(
        got.as_str(),
        next.as_str(),
        "the busy lowest shell is skipped and the next idle one is reused"
    );
    cancel_busy(&lowest).await;
}

/// Task 4's negative case: an ordinary `shell_for_owner` caller is never
/// handed a shell that lives in a sandbox — its commands would run in a
/// VM. The sandbox shell is skipped, left in the registry for later work
/// that asks for that sandbox by name, and the caller gets a fresh host
/// shell.
#[tokio::test]
async fn shell_for_owner_never_reuses_a_sandbox_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("boxed".into());

    let boxed_id = spawn_for_in_sandbox(
        &reg,
        owner.clone(),
        5,
        "de-chat-t".into(),
        false,
        spawn_in_process_host,
    )
    .await
    .expect("the sandbox shell's host comes up");
    launch::await_ready(
        &launch::socket_path(boxed_id.as_str()),
        std::time::Instant::now() + Duration::from_secs(15),
    )
    .await
    .expect("the sandbox shell's host must be alive, or the filter is not under test");

    let (local_id, _) = shell_for_owner(
        &reg,
        owner,
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the local request is answered with a shell");

    assert_ne!(
        local_id.as_str(),
        boxed_id.as_str(),
        "an ordinary caller must not land in a sandbox shell"
    );

    let boxed_rows = with_shells(&reg, |store| {
        store
            .values()
            .filter(|r| r.id.as_str() == boxed_id.as_str())
            .count()
    });
    assert_eq!(
        boxed_rows, 1,
        "the sandbox shell must be skipped, not reaped: it is still in the registry"
    );
}

// ── shell_for_owner_in_sandbox (M26 phase-06b) ──────────────────────────

#[tokio::test]
async fn shell_for_owner_in_sandbox_creates_then_reuses() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("boxed".into());
    let spawn_calls = Arc::new(AtomicUsize::new(0));

    let host_spawn = {
        let counter = Arc::clone(&spawn_calls);
        move |id: ShellId| {
            counter.fetch_add(1, Ordering::SeqCst);
            spawn_in_process_host(id)
        }
    };

    let (first, _) = shell_for_owner_in_sandbox(
        &reg,
        owner.clone(),
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        host_spawn,
    )
    .await
    .expect("the first request creates the owner's sandbox shell");

    let (second, socket) = shell_for_owner_in_sandbox(
        &reg,
        owner,
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the second request is answered");

    assert_eq!(
        second.as_str(),
        first.as_str(),
        "the same owner asking twice for the same sandbox must get the same shell"
    );
    assert_eq!(socket, launch::socket_path(second.as_str()));

    assert_eq!(
        spawn_calls.load(Ordering::SeqCst),
        1,
        "the live sandbox shell must be reused, not respawned"
    );

    let sandbox = with_shells(&reg, |store| {
        store.get(second.as_str()).and_then(|r| r.sandbox.clone())
    });
    assert_eq!(
        sandbox.as_deref(),
        Some("de-ghost-a"),
        "the record must carry the sandbox its child runs in"
    );
}

#[tokio::test]
async fn shell_for_owner_in_sandbox_keeps_sandboxes_apart() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("boxed".into());

    let (in_a, _) = shell_for_owner_in_sandbox(
        &reg,
        owner.clone(),
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner's shell in de-ghost-a comes up");

    let (in_b, _) = shell_for_owner_in_sandbox(
        &reg,
        owner,
        "de-ghost-b",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner's shell in de-ghost-b comes up");

    assert_ne!(
        in_a.as_str(),
        in_b.as_str(),
        "two sandboxes must never share the owner's shell — each runs a \
             different VM"
    );

    let (sandbox_a, sandbox_b) = with_shells(&reg, |store| {
        (
            store.get(in_a.as_str()).and_then(|r| r.sandbox.clone()),
            store.get(in_b.as_str()).and_then(|r| r.sandbox.clone()),
        )
    });
    assert_eq!(sandbox_a.as_deref(), Some("de-ghost-a"));
    assert_eq!(sandbox_b.as_deref(), Some("de-ghost-b"));
}

#[tokio::test]
async fn shell_for_owner_in_sandbox_never_returns_a_host_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("boxed".into());

    let (plain, _) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the owner's host shell comes up");

    let (boxed, _) = shell_for_owner_in_sandbox(
        &reg,
        owner,
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("the sandbox request must create its own shell, not reuse the host one");

    assert_ne!(
        boxed.as_str(),
        plain.as_str(),
        "a sandbox command must never land in a host shell — its commands \
             would run on the daemon host, outside the VM"
    );

    let (plain_sandbox, plain_host) = with_shells(&reg, |store| {
        store
            .get(plain.as_str())
            .map(|r| (r.sandbox.clone(), r.host.clone()))
    })
    .expect("the host shell's record stays registered");
    assert_eq!(
        plain_sandbox, None,
        "the host shell keeps its plain (no-sandbox) record"
    );
    assert!(
        matches!(plain_host, crate::host::HostId::Local),
        "the host shell is untouched by the sandbox request"
    );
}

#[tokio::test]
async fn shell_for_owner_in_sandbox_ignores_another_owners_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner_a = Owner::Chat("a".into());
    let owner_b = Owner::Chat("b".into());

    let (a_shell, _) = shell_for_owner_in_sandbox(
        &reg,
        owner_a,
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner A's sandbox shell comes up");

    let (b_shell, _) = shell_for_owner_in_sandbox(
        &reg,
        owner_b,
        "de-ghost-a",
        5,
        Duration::from_secs(15),
        spawn_in_process_host,
    )
    .await
    .expect("owner B's request in the same sandbox is answered with its own shell");

    assert_ne!(
        b_shell.as_str(),
        a_shell.as_str(),
        "owner B must never be handed owner A's shell, even in the same sandbox"
    );

    let a_owner_key = with_shells(&reg, |store| {
        store
            .get(a_shell.as_str())
            .map(|r| r.owner.key().to_string())
    });
    assert_ne!(
        a_owner_key.as_deref(),
        Some(Owner::Chat("b".into()).key().as_str()),
        "owner A's record keeps owner A"
    );
}

#[test]
fn clear_sandbox_sidecar_removes_only_that_ids_sidecar() {
    let _home = crate::test_home_guard();
    let dir = tempfile::tempdir().expect("tempdir");
    write_sandbox_sidecar(dir.path(), "s1", "de-ghost-r1", None).expect("sidecar s1 writable");
    write_sandbox_sidecar(dir.path(), "s2", "de-ghost-r2", None).expect("sidecar s2 writable");

    clear_sandbox_sidecar(dir.path(), "s1");

    assert!(
        !sandbox_sidecar_path(dir.path(), "s1").exists(),
        "s1's sidecar must be gone"
    );
    assert!(
        sandbox_sidecar_path(dir.path(), "s2").exists(),
        "s2's sidecar must survive"
    );

    clear_sandbox_sidecar(dir.path(), "s1");

    assert!(
        sandbox_sidecar_path(dir.path(), "s2").exists(),
        "clearing a missing sidecar must not touch the others"
    );
}

// ── live_sudo_shell_for_owner (M48 phase-07c) ───────────────────────────

/// The owner holds two idle shells; only the higher-numbered one carries a
/// fresh sudo record. The live-sudo rule hands back that shell, while the
/// reuse rule — lowest index first — hands back the lower one.
#[tokio::test]
async fn live_sudo_shell_prefers_the_shell_holding_sudo() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-route".into());

    for index in [0u32, 1] {
        let id = ShellId::from_index(index);
        spawn_in_process_host(id.clone())
            .await
            .unwrap_or_else(|e| panic!("shell s{index} spawns: {e:#}"));
        with_shells(&reg, |store| {
            store.insert(
                id.as_str().to_string(),
                ShellRecord {
                    id: id.clone(),
                    owner: owner.clone(),
                    host: crate::host::HostId::Local,
                    sandbox: None,
                    profile: None,
                    started_unix: 0,
                    dedicated: false,
                    exited_unix: None,
                    last_foreground: None,
                    in_flight: None,
                    last_programs: Vec::new(),
                    sudo_ok_unix: if index == 1 { Some(now_unix()) } else { None },
                    last_launch: None,
                },
            );
        });
    }

    let picked = live_sudo_shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        now_unix(),
        900,
    )
    .await
    .expect("the shell holding sudo is handed back");
    assert_eq!(
        picked.as_str(),
        "s1",
        "the fresh sudo record decides, not the index order: {picked}"
    );
    let reused = reusable_shell_for_owner(&reg, owner, crate::host::HostId::Local)
        .await
        .expect("an idle shell is reused");
    assert_eq!(
        reused.as_str(),
        "s0",
        "the reuse rule still prefers the lowest idle shell: {reused}"
    );
}

/// Both shells hold an in-window sudo record; the **lower**-numbered one's
/// is the more recent. The rule orders by the record, most recent first,
/// never by index: the lower shell is handed back.
#[tokio::test]
async fn live_sudo_shell_prefers_the_most_recent_sudo() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-recent".into());
    let now = now_unix();

    for (index, age) in [(0u32, 10u64), (1, 600)] {
        let id = ShellId::from_index(index);
        spawn_in_process_host(id.clone())
            .await
            .unwrap_or_else(|e| panic!("shell s{index} spawns: {e:#}"));
        with_shells(&reg, |store| {
            store.insert(
                id.as_str().to_string(),
                ShellRecord {
                    id: id.clone(),
                    owner: owner.clone(),
                    host: crate::host::HostId::Local,
                    sandbox: None,
                    profile: None,
                    started_unix: 0,
                    dedicated: false,
                    exited_unix: None,
                    last_foreground: None,
                    in_flight: None,
                    last_programs: Vec::new(),
                    sudo_ok_unix: Some(now - age),
                    last_launch: None,
                },
            );
        });
    }

    let picked = live_sudo_shell_for_owner(&reg, owner, crate::host::HostId::Local, now, 900)
        .await
        .expect("an in-window sudo shell is handed back");
    assert_eq!(
        picked.as_str(),
        "s0",
        "the most recent sudo decides, not the index: {picked}"
    );
}

/// A sudo record double the window old is not a live sudo session: the
/// rule returns `None` rather than route to a shell whose credential may
/// have expired. The age is past the probed band, so no `sudo` runs.
#[tokio::test]
async fn live_sudo_shell_ignores_an_expired_record() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-expired".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    with_shells(&reg, |store| {
        store.insert(
            id.as_str().to_string(),
            ShellRecord {
                id: id.clone(),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: Some(now_unix() - 1801),
                last_launch: None,
            },
        );
    });
    let picked =
        live_sudo_shell_for_owner(&reg, owner, crate::host::HostId::Local, now_unix(), 900).await;
    assert!(
        picked.is_none(),
        "a record outside the window is not a live sudo session: {picked:?}"
    );
}

/// Another owner's shell is never a candidate, however fresh its sudo
/// record: sudo's credential belongs to the session that entered it.
#[tokio::test]
async fn live_sudo_shell_skips_another_owners_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-mine".into());
    let other = Owner::Chat("sudo-theirs".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    with_shells(&reg, |store| {
        store.insert(
            id.as_str().to_string(),
            ShellRecord {
                id: id.clone(),
                owner: other,
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: Some(now_unix()),
                last_launch: None,
            },
        );
    });
    let picked =
        live_sudo_shell_for_owner(&reg, owner, crate::host::HostId::Local, now_unix(), 900).await;
    assert!(
        picked.is_none(),
        "another owner's shell is never routed to: {picked:?}"
    );
}

/// A dedicated shell is excluded from the candidates exactly as the reuse
/// rule excludes it: it belongs to exactly one command.
#[tokio::test]
async fn live_sudo_shell_skips_a_dedicated_shell() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-dedicated".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    with_shells(&reg, |store| {
        store.insert(
            id.as_str().to_string(),
            ShellRecord {
                id: id.clone(),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: true,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: Some(now_unix()),
                last_launch: None,
            },
        );
    });
    let picked =
        live_sudo_shell_for_owner(&reg, owner, crate::host::HostId::Local, now_unix(), 900).await;
    assert!(
        picked.is_none(),
        "a dedicated shell is never offered: {picked:?}"
    );
}

// ── live_sudo_shell_with (M48 phase-07d) ────────────────────────────────

/// A counting check closure that answers `ok` every time it is called and
/// remembers how many times that was. No test runs a real `sudo`.
fn counting_check(
    ok: bool,
) -> (
    impl FnMut(&ShellId) -> std::future::Ready<bool> + 'static,
    Arc<AtomicUsize>,
) {
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let check = move |_: &ShellId| {
        counter.fetch_add(1, Ordering::SeqCst);
        std::future::ready(ok)
    };
    (check, calls)
}

fn seed_sudo_shell(reg: &ShellRegistry, owner: &Owner, index: u32, age: u64) -> ShellId {
    let id = ShellId::from_index(index);
    with_shells(reg, |store| {
        store.insert(
            id.as_str().to_string(),
            ShellRecord {
                id: id.clone(),
                owner: owner.clone(),
                host: crate::host::HostId::Local,
                sandbox: None,
                profile: None,
                started_unix: 0,
                dedicated: false,
                exited_unix: None,
                last_foreground: None,
                in_flight: None,
                last_programs: Vec::new(),
                sudo_ok_unix: Some(now_unix() - age),
                last_launch: None,
            },
        );
    });
    id
}

fn sudo_record(reg: &ShellRegistry, id: &ShellId) -> Option<u64> {
    with_shells(reg, |store| {
        store.get(id.as_str()).and_then(|r| r.sudo_ok_unix)
    })
}

/// A record well inside the window is trusted on the clock alone: the check
/// is never called, and the shell is chosen.
#[tokio::test]
async fn live_sudo_shell_trusts_a_fresh_record_without_probing() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-trust".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    seed_sudo_shell(&reg, &owner, 0, 10);
    let (mut check, calls) = counting_check(true);

    let picked = live_sudo_shell_with(
        &reg,
        owner,
        crate::host::HostId::Local,
        now_unix(),
        900,
        &mut check,
    )
    .await
    .expect("a fresh record is chosen on the clock");

    assert_eq!(picked.as_str(), "s0", "the trusted shell is handed back");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a trusted record must not be probed"
    );
}

/// A record at the window's edge — sudo's own timeout may differ — is
/// checked with the injected probe before it is trusted. A passing probe
/// renews the record to `now` and the shell is chosen.
#[tokio::test]
async fn live_sudo_shell_probes_a_record_at_the_edge() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-edge".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    let now = now_unix();
    seed_sudo_shell(&reg, &owner, 0, 860);
    let (mut check, calls) = counting_check(true);

    let picked = live_sudo_shell_with(
        &reg,
        owner,
        crate::host::HostId::Local,
        now,
        900,
        &mut check,
    )
    .await
    .expect("a probe-passed record is chosen");

    assert_eq!(
        picked.as_str(),
        "s0",
        "the edge shell is handed back: {picked}"
    );
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the edge record is probed once"
    );
    assert_eq!(
        sudo_record(&reg, &id),
        Some(now),
        "a passing probe renews the record to now"
    );
}

/// A probe that refuses — sudo no longer live, or the check erroring or
/// timing out — drops the record and the shell is not chosen.
#[tokio::test]
async fn live_sudo_shell_clears_a_record_the_probe_refuses() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-refuse".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    seed_sudo_shell(&reg, &owner, 0, 860);
    let (mut check, calls) = counting_check(false);

    let picked = live_sudo_shell_with(
        &reg,
        owner,
        crate::host::HostId::Local,
        now_unix(),
        900,
        &mut check,
    )
    .await;

    assert!(picked.is_none(), "a refused probe is not handed back");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        1,
        "the edge record was probed"
    );
    assert_eq!(
        sudo_record(&reg, &id),
        None,
        "a refused probe clears the record"
    );
}

/// A shell busy with a running program is never probed, even at the
/// edge: the check would be typed into the program. It is skipped, and its
/// record is left as it was for when the shell is idle again.
#[tokio::test]
async fn live_sudo_shell_does_not_probe_a_busy_shell_at_the_edge() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-busy-edge".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    seed_sudo_shell(&reg, &owner, 0, 860);
    busy_until_running(&reg, &id).await;
    let before = sudo_record(&reg, &id);
    let (mut check, calls) = counting_check(true);

    let picked = live_sudo_shell_with(
        &reg,
        owner,
        crate::host::HostId::Local,
        now_unix(),
        900,
        &mut check,
    )
    .await;
    cancel_busy(&id).await;

    assert!(picked.is_none(), "a busy shell is not handed back");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "a busy shell at the edge must not be probed"
    );
    assert!(before.is_some(), "the seeded record is there");
    assert_eq!(
        sudo_record(&reg, &id),
        before,
        "a busy shell's record is left as it was"
    );
}

/// A record double the window old is expired: the record is cleared and the
/// shell skipped without spending a probe on it.
#[tokio::test]
async fn live_sudo_shell_clears_an_expired_record_without_probing() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("sudo-expired-2x".into());
    let id = ShellId::from_index(0);
    spawn_in_process_host(id.clone())
        .await
        .expect("the shell spawns");
    seed_sudo_shell(&reg, &owner, 0, 1800);
    let (mut check, calls) = counting_check(true);

    let picked = live_sudo_shell_with(
        &reg,
        owner,
        crate::host::HostId::Local,
        now_unix(),
        900,
        &mut check,
    )
    .await;

    assert!(picked.is_none(), "an expired record is not handed back");
    assert_eq!(
        calls.load(Ordering::SeqCst),
        0,
        "an expired record is dropped without a probe"
    );
    assert_eq!(sudo_record(&reg, &id), None, "an expired record is cleared");
}

/// A shell whose program ends within the second is worth the wait: a new one
/// has no directory, variables or sudo authorization. One that stays busy is
/// given up on.
#[tokio::test]
async fn a_shell_that_frees_up_is_reused() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("frees-up".into());
    let (id, socket) = shell_for_owner(
        &reg,
        owner.clone(),
        crate::host::HostId::Local,
        5,
        Duration::from_secs(5),
        spawn_in_process_host,
    )
    .await
    .expect("the shell spawns");
    let hold = |secs: &'static str| {
        let (reg, id, socket) = (&reg, &id, &socket);
        async move {
            crate::shell::send_input(socket, secs.as_bytes(), Duration::from_secs(2))
                .await
                .expect("the program is typed in");
            for _ in 0..100 {
                let held = probe_foreground(reg, id, PROBE_TIMEOUT).await;
                if matches!(held, crate::shell::Foreground::Program { tui: false, .. }) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("the program never held the shell");
        }
    };
    let pick = || reusable_shell_for_owner(&reg, owner.clone(), crate::host::HostId::Local);

    hold("sleep 0.5\r").await;
    let picked = pick().await.map(|id| id.to_string());
    assert_eq!(picked, Some(id.to_string()), "the shell freed up");

    hold("sleep 8\r").await;
    let asked = std::time::Instant::now();
    assert!(pick().await.is_none(), "a busy shell is not handed out");
    assert!(asked.elapsed() < Duration::from_secs(3));
}

/// A remote shell's prompt draws a moment after its command ended. Until then
/// nothing tells it from a program that holds the terminal, and a new shell
/// would lose the directory and the variables.
#[tokio::test]
async fn a_remote_shell_whose_prompt_is_on_its_way_is_reused() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let owner = Owner::Chat("on-its-way".into());
    let host = crate::host::HostId::Named("pinky".into());
    let limit = Duration::from_secs(15);
    let (id, socket) = shell_for_owner(
        &reg,
        owner.clone(),
        host.clone(),
        5,
        limit,
        spawn_in_process_host,
    )
    .await
    .expect("the shell spawns");
    for (typed, picked) in [("sleep 0.5\r", Some(id.as_str())), ("sleep 8\r", None)] {
        crate::shell::send_input(&socket, typed.as_bytes(), Duration::from_secs(2))
            .await
            .expect("it is typed in");
        let give_up = std::time::Instant::now() + Duration::from_secs(5);
        while probe_foreground(&reg, &id, PROBE_TIMEOUT).await == Foreground::Prompt {
            assert!(std::time::Instant::now() < give_up, "it never ran");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let asked = std::time::Instant::now();
        let got = reusable_shell_for_owner(&reg, owner.clone(), host.clone()).await;
        assert_eq!(got.as_ref().map(ShellId::as_str), picked, "{typed:?}");
        assert!(asked.elapsed() < Duration::from_secs(4), "{typed:?}");
    }
}

/// A sandbox's shell the same.
#[tokio::test]
async fn a_sandbox_shell_whose_prompt_is_on_its_way_is_reused() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let limit = Duration::from_secs(15);
    let ask = || {
        let owner = Owner::Chat("boxed-on-its-way".into());
        shell_for_owner_in_sandbox(&reg, owner, "de-x", 5, limit, spawn_in_process_host)
    };
    let (id, socket) = ask().await.expect("the shell spawns");
    crate::shell::send_input(&socket, b"sleep 0.5\r", Duration::from_secs(2))
        .await
        .expect("it is typed in");
    let give_up = std::time::Instant::now() + Duration::from_secs(5);
    while probe_foreground(&reg, &id, PROBE_TIMEOUT).await == Foreground::Prompt {
        assert!(std::time::Instant::now() < give_up, "it never ran");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    let (again, _) = ask().await.expect("it is answered");
    assert_eq!(again.as_str(), id.as_str());
}

/// `localhost` is a spelling of the implicit daemon host (M52 11d): the
/// strict lookup refuses it with the same implicit-host sentence `local`
/// gets — the model is pointed at the local path that already exists, never
/// toward ssh loopback.
#[test]
fn host_entry_refuses_localhost() {
    let _guard = crate::test_home_guard();
    for spelling in ["localhost", "LOCALHOST", "LocalHost"] {
        let err = host_entry(spelling).expect_err("the local host is refused");
        let msg = err.to_string();
        assert!(
            msg.contains("implicit") || msg.contains("already runs"),
            "{spelling}'s refusal must be the implicit-host sentence: {msg}"
        );
        assert!(
            !msg.contains("unknown host"),
            "a local spelling is known, just not a destination: {msg}"
        );
    }
}
