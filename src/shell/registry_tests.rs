#[test]
fn may_drive_reaches_the_users_shells_from_chat_only() {
    let chat = Owner::Chat("a".into());
    assert!(chat.may_drive("chat:a"), "its own shell");
    assert!(chat.may_drive("user"), "the user's shell, through approval");
    assert!(!chat.may_drive("chat:b"), "another session's shell");
    assert!(
        !chat.may_drive("ghost:a"),
        "a ghost's shell, even with the same id"
    );
    let ghost = Owner::Ghost("g".into());
    assert!(ghost.may_drive("ghost:g"));
    assert!(
        !ghost.may_drive("user"),
        "a ghost never drives the user's shell"
    );
    assert!(!chat.may_drive("adopted"));
}

use super::*;
use crate::config::Config;
use crate::test_home_guard;

fn record(index: u32, owner: Owner) -> ShellRecord {
    ShellRecord {
        id: ShellId::from_index(index),
        owner,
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
    }
}

/// Point the probe / adoption / sweep helpers at a throwaway `dir` and
/// `logs` pair (they are plain temp dirs, not the configured ones).
fn fixture_dirs() -> (tempfile::TempDir, tempfile::TempDir) {
    (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap())
}

fn write(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), "fixture").unwrap();
}

fn make_dir(dir: &Path, name: &str) {
    std::fs::create_dir(dir.join(name)).unwrap();
}

/// Bind a **real** AF_UNIX socket at `<dir>/<name>`. The returned listener
/// must stay alive for the rest of the test: dropping it unlinks the
/// socket. A real socket is the production entry type the `fs::write`
/// fixtures never reproduced — the gap that hid bug-10-1.
fn bind_socket(dir: &Path, name: &str) -> std::os::unix::net::UnixListener {
    std::os::unix::net::UnixListener::bind(dir.join(name)).unwrap()
}

#[test]
fn registry_host_is_alive_reports_a_held_lock_as_alive() {
    let dir = tempfile::tempdir().unwrap();
    let lock = dir.path().join("s0.lock");
    let held = crate::instance::InstanceLock::acquire(&lock).unwrap();
    assert!(
        host_is_alive(&lock),
        "a held lock must read as alive (the flock is the liveness oracle)"
    );
    drop(held);
    assert!(
        !host_is_alive(&lock),
        "after the holder drops, the same path must read as dead"
    );
}

#[test]
fn registry_host_is_alive_fails_closed_on_an_unreadable_lock() {
    let dir = tempfile::tempdir().unwrap();
    let lock = dir.path().join("s0.lock");
    make_dir(dir.path(), "s0.lock");
    assert!(
        host_is_alive(&lock),
        "a probe that cannot prove death must not report death"
    );
}

#[test]
fn registry_owner_adopted_key_does_not_collide() {
    let adopted = Owner::Adopted.key();
    assert_ne!(
        adopted,
        Owner::Chat("adopted".into()).key(),
        "adopted must not collide with a Chat whose id is literally 'adopted'"
    );
    assert_ne!(
        adopted,
        Owner::Ghost("adopted".into()).key(),
        "adopted must not collide with a Ghost whose id is literally 'adopted'"
    );
    assert_eq!(adopted, "adopted");
}

#[test]
fn registry_scan_shell_ids_ignores_non_shell_entries() {
    let dir = tempfile::tempdir().unwrap();
    for name in [
        "s0.sock",
        "s2.sock",
        "evil.sock",
        "s1.sock.bak",
        "s1.lock",
        "S1.sock",
        "s1234567890.sock",
    ] {
        write(dir.path(), name);
    }
    make_dir(dir.path(), "s3.sock");

    let scanned = scan_shell_ids(dir.path());
    let ids: Vec<&str> = scanned.iter().map(|id| id.as_str()).collect();
    assert_eq!(ids, vec!["s0", "s2"]);
}

#[test]
fn scan_shell_ids_finds_a_real_socket() {
    let dir = tempfile::tempdir().unwrap();
    let _listener = bind_socket(dir.path(), "s0.sock");

    let scanned = scan_shell_ids(dir.path());
    let ids: Vec<&str> = scanned.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["s0"],
        "a real AF_UNIX socket named s0.sock must be found — bug-10-1"
    );
}

#[test]
fn scan_shell_ids_still_skips_a_directory_named_like_a_socket() {
    let dir = tempfile::tempdir().unwrap();
    make_dir(dir.path(), "s0.sock");

    let scanned = scan_shell_ids(dir.path());
    assert!(
        scanned.is_empty(),
        "a directory named s0.sock is not a shell socket and must be skipped"
    );
}

#[test]
fn registry_parse_cast_name_accepts_and_rejects() {
    let parsed = parse_cast_name("s3-1788699323.cast");
    let (id, ts) = parsed.expect("s3-1788699323.cast must parse");
    assert_eq!(id.as_str(), "s3");
    assert_eq!(ts, 1788699323);

    for bad in [
        "s3.cast",
        "s3-abc.cast",
        "s3-.cast",
        "-17.cast",
        "notashell-17.cast",
        "s3-17.txt",
        "s3-17-9.cast",
    ] {
        assert!(parse_cast_name(bad).is_none(), "must reject {bad:?}");
    }
}

#[test]
fn registry_adopt_inserts_live_hosts_with_owner_adopted() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    write(logs.path(), "s0-1788699323.cast");
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    let adopted = adopt_at_startup(&reg, dir.path(), logs.path());
    assert_eq!(adopted.len(), 1);
    assert_eq!(adopted[0].as_str(), "s0");

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert!(matches!(record.owner, Owner::Adopted));
    assert_eq!(record.started_unix, 1788699323);
}

/// The production file type, end to end at the registry layer: a real
/// bound socket plus a held lock must adopt through the same path the
/// daemon runs at startup. The existing adoption tests use `fs::write`
/// stand-ins for the socket, which is why 24 tests were green while
/// production adopted nothing (bug-10-1).
#[test]
fn adopt_at_startup_adopts_a_real_socket_host() {
    let (dir, logs) = fixture_dirs();
    let _listener = bind_socket(dir.path(), "s0.sock");
    write(logs.path(), "s0-1788699323.cast");
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    let adopted = adopt_at_startup(&reg, dir.path(), logs.path());
    let ids: Vec<&str> = adopted.iter().map(|id| id.as_str()).collect();
    assert_eq!(ids, vec!["s0"]);

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert!(matches!(record.owner, Owner::Adopted));
    assert_eq!(record.started_unix, 1788699323);
}

#[test]
fn registry_adopt_uses_zero_when_no_cast_file_matches() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert_eq!(record.started_unix, 0, "no matching cast must pin to 0");
}

#[test]
fn registry_adopt_skips_dead_hosts() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");

    let reg = ShellRegistry::default();
    let adopted = adopt_at_startup(&reg, dir.path(), logs.path());
    assert!(adopted.is_empty(), "a dead host must not be adopted");

    let guard = reg.try_lock().unwrap();
    assert!(
        guard.is_empty(),
        "no record may be inserted for a dead host"
    );
}

#[test]
fn registry_sweep_never_touches_a_live_host() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "s0.sock");
    write(dir.path(), "s1.sock");
    let _held_live = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let swept = sweep_stale(dir.path());
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].as_str(), "s1");

    assert!(
        !dir.path().join("s1.sock").exists() && !dir.path().join("s1.lock").exists(),
        "the dead host's socket and lock must both be removed"
    );
    assert!(
        dir.path().join("s0.sock").exists() && dir.path().join("s0.lock").exists(),
        "the live host's files must both survive"
    );
}

#[test]
fn sandbox_sidecar_round_trips() {
    let dir = tempfile::tempdir().unwrap();
    write_sandbox_sidecar(dir.path(), "s3", "de-ghost-r1", None).unwrap();

    assert_eq!(
        std::fs::read_to_string(dir.path().join("s3.sandbox")).unwrap(),
        "de-ghost-r1\n",
        "the file content must be exactly the name plus a newline"
    );
    assert_eq!(
        read_sandbox_sidecar(dir.path(), "s3"),
        SandboxSidecar::Sandbox("de-ghost-r1".into(), None),
        "the written name must read back"
    );
}

#[test]
fn sandbox_sidecar_absent_when_missing() {
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(
        read_sandbox_sidecar(dir.path(), "s0"),
        SandboxSidecar::Absent,
        "no sidecar file must read as Absent"
    );
}

#[test]
fn sandbox_sidecar_rejects_foreign_or_empty_names() {
    for content in ["", "   \n", "de-probe-a\n", "claude-x\n"] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("s0.sandbox"), content).unwrap();
        assert_eq!(
            read_sandbox_sidecar(dir.path(), "s0"),
            SandboxSidecar::Invalid,
            "`{content:?}` must not read as a daemon sandbox"
        );
    }
}

#[test]
fn adopt_at_startup_recovers_the_sandbox_from_its_sidecar() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    write_sandbox_sidecar(dir.path(), "s0", "de-ghost-r1", None).unwrap();
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert_eq!(
        record.sandbox,
        Some("de-ghost-r1".to_string()),
        "the sidecar's sandbox must be recovered"
    );
    assert!(!record.dedicated, "a known sandbox shell stays reusable");
}

#[test]
fn adopt_at_startup_without_a_sidecar_has_no_sandbox() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert_eq!(record.sandbox, None, "no sidecar means no sandbox");
    assert!(!record.dedicated, "today's behaviour: still reusable");
}

#[test]
fn adopt_at_startup_marks_a_bad_sidecar_dedicated() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    std::fs::write(dir.path().join("s0.sandbox"), "claude-x\n").unwrap();
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let guard = reg.try_lock().unwrap();
    let record = guard.get("s0").expect("s0 must be adopted");
    assert_eq!(
        record.sandbox, None,
        "an invalid sidecar must not name a sandbox"
    );
    assert!(
        record.dedicated,
        "an invalid sidecar fails closed: the shell must never be reused"
    );
}

#[test]
fn sweep_stale_removes_a_dead_hosts_sandbox_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "s0.sock");
    write(dir.path(), "s1.sock");
    write_sandbox_sidecar(dir.path(), "s0", "de-ghost-r1", None).unwrap();
    write_sandbox_sidecar(dir.path(), "s1", "de-ghost-r2", None).unwrap();
    let _held_live = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let swept = sweep_stale(dir.path());
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].as_str(), "s1");

    assert!(
        !dir.path().join("s1.sandbox").exists(),
        "the dead host's sidecar must be removed"
    );
    assert!(
        dir.path().join("s0.sandbox").exists(),
        "the live host's sidecar must survive"
    );
}

#[test]
fn registry_allocate_index_fills_holes() {
    assert_eq!(allocate_index(&HashSet::new()), 0);
    assert_eq!(allocate_index(&[0, 1, 3].into_iter().collect()), 2);
    assert_eq!(allocate_index(&[0, 1, 2].into_iter().collect()), 3);
}

#[test]
fn registry_shell_id_parse_delegates_to_the_shared_validator() {
    for id in ["s0", "s7", "s123456789"] {
        assert!(ShellId::parse(id).is_ok(), "must accept {id}");
    }
    for id in [
        "",
        ".",
        "..",
        "../etc/passwd",
        "s1/x",
        "s",
        "s-1",
        "S1",
        "shell",
        "s1.sock",
        "s1234567890",
    ] {
        assert!(ShellId::parse(id).is_err(), "must reject {id:?}");
    }
}

#[test]
fn registry_shell_id_round_trips_index_and_string() {
    let id = ShellId::from_index(42);
    assert_eq!(id.as_str(), "s42");
    assert_eq!(id.index(), 42);
    assert_eq!(id.to_string(), "s42");
}

#[test]
fn registry_owner_keys_do_not_collide_across_kinds() {
    let chat = Owner::Chat("x".into()).key();
    let ghost = Owner::Ghost("x".into()).key();
    assert_ne!(
        chat, ghost,
        "a chat session and a ghost sharing an id string are different owners"
    );
}

#[test]
fn registry_check_owner_cap_counts_only_that_owner() {
    let mut existing = HashMap::new();
    existing.insert("s0".into(), record(0, Owner::Chat("a".into())));
    existing.insert("s1".into(), record(1, Owner::Chat("a".into())));
    existing.insert("s2".into(), record(2, Owner::Chat("b".into())));

    assert!(
        check_owner_cap(&existing, &Owner::Chat("a".into()), 2).is_err(),
        "owner a holds two shells and the cap is two; a third must be refused"
    );
    assert!(
        check_owner_cap(&existing, &Owner::Chat("b".into()), 2).is_ok(),
        "owner b holds one shell; one more must be allowed"
    );
}

#[test]
fn registry_check_owner_cap_zero_means_unlimited() {
    let mut existing = HashMap::new();
    for i in 0..5 {
        existing.insert(format!("s{i}"), record(i, Owner::Chat("a".into())));
    }
    assert!(
        check_owner_cap(&existing, &Owner::Chat("a".into()), 0).is_ok(),
        "cap 0 (unlimited) must allow a further shell"
    );
}

#[test]
fn check_owner_cap_ignores_exited_records() {
    let mut existing = HashMap::new();
    let mut exited = record(0, Owner::Chat("a".into()));
    exited.exited_unix = Some(1234);
    existing.insert("s0".into(), exited);

    assert!(
        check_owner_cap(&existing, &Owner::Chat("a".into()), 1).is_ok(),
        "one exited record must not count against the cap: closing a shell frees its slot"
    );

    let mut existing = HashMap::new();
    existing.insert("s0".into(), record(0, Owner::Chat("a".into())));
    let refused = check_owner_cap(&existing, &Owner::Chat("a".into()), 1)
        .expect_err("one live record at cap one must refuse");
    assert!(
        refused.downcast_ref::<OwnerCapExceeded>().is_some(),
        "the refusal stays a typed OwnerCapExceeded"
    );
}

#[test]
fn cap_refusal_is_typed() {
    let mut existing = HashMap::new();
    existing.insert("s0".into(), record(0, Owner::Chat("a".into())));
    existing.insert("s1".into(), record(1, Owner::Chat("a".into())));
    let err = check_owner_cap(&existing, &Owner::Chat("a".into()), 2)
        .expect_err("two held shells at cap two must refuse");
    let typed = err
        .downcast_ref::<OwnerCapExceeded>()
        .expect("the cap refusal is a typed error");
    assert_eq!(typed.owner, "chat:a", "the refusal names the owner");
    assert_eq!(typed.held, 2);
    assert_eq!(typed.max_per_owner, 2);
    assert_eq!(
        err.to_string(),
        "owner 'chat:a' already holds 2 shells (cap 2)",
        "the text matches the string the bail! used to give"
    );
}

/// Point `HOME` at a fresh temp dir so `reap_exited`'s probes resolve
/// `<id>.lock` under that dir, serialised against every other
/// HOME-touching test. The `TempDir` must stay bound for the whole test —
/// it deletes the tree when dropped — so return both.
fn reaper_home() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let guard = test_home_guard();
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("HOME", dir.path());
    }
    Config::ensure_dirs().expect("reaper test HOME setup must create the dirs");
    (guard, dir)
}

#[test]
fn registry_reap_removes_a_dead_shell_past_its_retention() {
    let (_home, _home_dir) = reaper_home();
    // No lock file at all → the probe reads the host dead.
    let reg = ShellRegistry::default();
    let dead = record(0, Owner::Chat("a".into()));
    let dead_id = dead.id.clone();
    with_shells(&reg, |store| {
        store.insert(dead_id.as_str().to_string(), dead);
    });

    // First pass: the death is *observed* — stamped, not removed.
    let reaped = reap_exited(&reg, 300, 1_000);
    assert!(
        reaped.is_empty(),
        "the first sighting must not reap; retention starts here"
    );
    let exited = with_shells(&reg, |store| {
        store.get(dead_id.as_str()).map(|r| r.exited_unix)
    });
    assert_eq!(
        exited,
        Some(Some(1_000)),
        "the first sight of a dead host must stamp the record with now_unix"
    );

    // Second pass inside the retention: still there.
    let reaped = reap_exited(&reg, 300, 1_000 + 299);
    assert!(
        reaped.is_empty(),
        "299 s into a 300 s retention is too early"
    );
    let still_listed = with_shells(&reg, |store| store.contains_key(dead_id.as_str()));
    assert!(still_listed, "the record must outlive its retention");

    // Third pass at the retention boundary: reaped.
    let reaped = reap_exited(&reg, 300, 1_000 + 300);
    assert_eq!(reaped.len(), 1, "exactly the retention boundary reaps");
    assert_eq!(reaped[0].as_str(), "s0");
    let gone = with_shells(&reg, |store| store.contains_key(dead_id.as_str()));
    assert!(!gone, "the reaped record must be removed from the registry");
}

#[test]
fn registry_reap_keeps_a_live_shell_forever() {
    let (_home, _home_dir) = reaper_home();
    let lock_path = crate::config::shells_dir().join("s2.lock");
    let _held = crate::instance::InstanceLock::acquire(&lock_path).unwrap();
    let reg = ShellRegistry::default();
    let live = record(2, Owner::Chat("a".into()));
    let live_id = live.id.clone();
    with_shells(&reg, |store| {
        store.insert(live_id.as_str().to_string(), live);
    });

    for now in [1_000u64, 1_000 + 300, 1_000 + 100_000] {
        let reaped = reap_exited(&reg, 300, now);
        assert!(reaped.is_empty(), "a live shell must never be reaped");
    }

    let (shell_listed, stamped) = with_shells(&reg, |store| {
        let stamped = store.get(live_id.as_str()).map(|r| r.exited_unix);
        (store.contains_key(live_id.as_str()), stamped)
    });
    assert!(shell_listed, "the live shell's record must survive");
    assert_eq!(
        stamped,
        Some(None),
        "a live shell must never be stamped exited"
    );
}

#[test]
fn registry_reap_clears_the_stamp_when_a_host_reads_alive_again() {
    let (_home, _home_dir) = reaper_home();
    let lock_path = crate::config::shells_dir().join("s1.lock");
    let reg = ShellRegistry::default();
    let flappy = record(1, Owner::Ghost("g".into()));
    let flappy_id = flappy.id.clone();
    with_shells(&reg, |store| {
        store.insert(flappy_id.as_str().to_string(), flappy);
    });

    // Pass 1: dead (nothing holds the lock), so the record is stamped.
    let reaped = reap_exited(&reg, 300, 1_000);
    assert!(reaped.is_empty());
    let stamped = with_shells(&reg, |store| {
        store.get(flappy_id.as_str()).map(|r| r.exited_unix)
    });
    assert_eq!(stamped, Some(Some(1_000)));

    // Pass 2: the lock is now held — a probe failure reads *alive*. The
    // stale stamp must be cleared, not trusted, or a later pass would
    // reap a live shell.
    let recovered = crate::instance::InstanceLock::acquire(&lock_path).unwrap();
    let reaped = reap_exited(&reg, 300, 1_000 + 400);
    assert!(reaped.is_empty());
    let unstamped = with_shells(&reg, |store| {
        store.get(flappy_id.as_str()).map(|r| r.exited_unix)
    });
    assert_eq!(
        unstamped,
        Some(None),
        "a host that reads alive again must have its exit stamp cleared"
    );

    // Pass 3: far past where the stale stamp would have reaped — and the
    // shell survives, because the fresh probe keeps saying alive.
    let reaped = reap_exited(&reg, 300, 1_000 + 400 + 100_000);
    assert!(
        reaped.is_empty(),
        "the cleared stamp must protect the shell"
    );
    let still_listed = with_shells(&reg, |store| store.contains_key(flappy_id.as_str()));
    assert!(still_listed);
    drop(recovered);
}

#[test]
fn registry_reap_with_zero_retention_removes_on_the_pass_after_stamping() {
    let (_home, _home_dir) = reaper_home();
    let reg = ShellRegistry::default();
    let dead = record(0, Owner::Chat("a".into()));
    let dead_id = dead.id.clone();
    with_shells(&reg, |store| {
        store.insert(dead_id.as_str().to_string(), dead);
    });

    // Pass 1: stamped, retained — even with retention 0 the death has to
    // be *seen* before anything is removed, so a caller that acquires a
    // lock between two passes cannot lose a shell it never saw die.
    let reaped = reap_exited(&reg, 0, 5_000);
    assert!(reaped.is_empty(), "the stamping pass must not also reap");

    // Pass 2: the boundary the doc comment names.
    let reaped = reap_exited(&reg, 0, 5_000);
    assert_eq!(
        reaped.len(),
        1,
        "retention 0 removes a dead shell on the pass right after the stamp"
    );
    assert_eq!(reaped[0].as_str(), "s0");
    let gone = with_shells(&reg, |store| store.contains_key(dead_id.as_str()));
    assert!(!gone);
}

#[test]
fn registry_reap_probes_with_the_registry_unlocked() {
    let (_home, _home_dir) = reaper_home();
    let reg = ShellRegistry::default();
    for index in [0u32, 1u32] {
        let r = record(index, Owner::Chat("a".into()));
        let id = r.id.clone();
        with_shells(&reg, |store| {
            store.insert(id.as_str().to_string(), r);
        });
    }

    let lock_states: Arc<Mutex<Vec<bool>>> = Arc::new(Mutex::new(Vec::new()));
    let lock_states_probe = Arc::clone(&lock_states);
    let inner = Arc::clone(&reg.0);
    let reaped = reap_exited_with(&reg, 300, 1_000, move |_lock| {
        lock_states_probe
            .lock()
            .unwrap()
            .push(inner.try_lock().is_ok());
        false
    });

    assert!(
        reaped.is_empty(),
        "the probe returns false, so the records are stamped, not reaped"
    );
    assert_eq!(
        *lock_states.lock().unwrap(),
        vec![true, true],
        "every probe must run with the ShellRegistry lock released"
    );
}

#[test]
fn registry_reap_reports_removed_ids_in_id_order() {
    let (_home, _home_dir) = reaper_home();
    let reg = ShellRegistry::default();
    for index in [3u32, 1u32, 2u32] {
        let r = record(index, Owner::Chat("a".into()));
        let id = r.id.clone();
        with_shells(&reg, |store| {
            store.insert(id.as_str().to_string(), r);
        });
    }
    let _stamp_pass = reap_exited(&reg, 0, 100);
    let reaped = reap_exited(&reg, 0, 100);
    let ids: Vec<&str> = reaped.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["s1", "s2", "s3"],
        "the removed ids must come back in id order regardless of map order"
    );
}

/// Issue #42: the stamp-only pass stamps exactly the records whose host the
/// probe reads dead — a record the probe says is alive is left unstamped, a
/// record already stamped keeps its old stamp, and no record is removed.
#[test]
fn stamp_dead_hosts_stamps_only_the_dead() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    for index in [1u32, 2u32, 3u32] {
        let r = record(index, Owner::Chat("a".into()));
        let id = r.id.clone();
        with_shells(&reg, |store| {
            store.insert(id.as_str().to_string(), r);
        });
    }
    // s3 is already stamped: its old stamp must survive untouched.
    with_shells(&reg, |store| {
        store.get_mut("s3").unwrap().exited_unix = Some(500);
    });
    let reaper = |lock: &std::path::Path| !lock.to_string_lossy().ends_with("s2.lock");
    let stamped = stamp_dead_hosts_with(&reg, 1_000, reaper);
    assert_eq!(stamped, 1, "only the dead host is stamped");
    let stamps: Vec<Option<u64>> = with_shells(&reg, |store| {
        ["s1", "s2", "s3"]
            .iter()
            .map(|id| store.get(*id).and_then(|r| r.exited_unix))
            .collect()
    });
    assert_eq!(
        stamps,
        vec![None, Some(1_000), Some(500)],
        "s2 is stamped now, s1 stays unstamped, s3 keeps its old stamp"
    );
    let still_there = with_shells(&reg, |store| store.len());
    assert_eq!(still_there, 3, "the stamp pass never removes a record");
}

/// A record inserted moments ago may be a shell whose host has not started
/// yet (`spawn_for` inserts before it spawns), so the stamp pass leaves it
/// alone until it is older than the grace, even when the probe says dead.
#[test]
fn stamp_dead_hosts_spares_a_shell_still_starting() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let mut r = record(1, Owner::Chat("a".into()));
    r.started_unix = 1_000;
    with_shells(&reg, |store| {
        store.insert("s1".to_string(), r);
    });
    let dead = |_: &std::path::Path| false;
    assert_eq!(
        stamp_dead_hosts_with(&reg, 1_000 + STAMP_GRACE_SECS, dead),
        0,
        "a record within the grace is not probed"
    );
    assert_eq!(
        with_shells(&reg, |store| store["s1"].exited_unix),
        None,
        "the starting shell stays unstamped"
    );
    let later = 1_000 + STAMP_GRACE_SECS + 1;
    assert_eq!(
        stamp_dead_hosts_with(&reg, later, dead),
        1,
        "past the grace it is"
    );
    assert_eq!(
        with_shells(&reg, |store| store["s1"].exited_unix),
        Some(later)
    );
}

#[tokio::test]
async fn registry_spawn_for_does_not_hold_the_lock_across_the_spawn() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let (started_tx, started_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = tokio::sync::oneshot::channel::<()>();
    let reg_in_task = reg.clone();

    let task = tokio::spawn(async move {
        spawn_for(
            &reg_in_task,
            Owner::Chat("a".into()),
            5,
            false,
            move |_id| async move {
                let _ = started_tx.send(());
                let _ = release_rx.await;
                Ok(())
            },
        )
        .await
    });

    started_rx.await.expect("the stub spawn must be running");

    {
        let guard = reg
            .try_lock()
            .expect("the registry lock must be free while the spawn is in flight");
        assert!(
            guard.contains_key("s0"),
            "the slot must be reserved before the spawn runs"
        );
    }

    let _ = release_tx.send(());
    let id = task
        .await
        .expect("spawn_for task must complete")
        .expect("the stub spawn must succeed");
    assert_eq!(id.as_str(), "s0");
}

/// The named-host form stamps the record with the host it was given, so
/// every reader of `record.host` (`marker_shell_name`, the `[SHELLS]`
/// block) can tell a remote shell from a local one.
#[tokio::test]
async fn spawn_for_on_host_records_the_named_host() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for_on_host(
        &reg,
        Owner::Chat("a".into()),
        5,
        crate::host::HostId::Named("pinky".to_string()),
        false,
        |_id| async { Ok(()) },
    )
    .await
    .expect("the stub spawn must succeed");

    let guard = reg.try_lock().unwrap();
    let saved = guard.get(id.as_str()).expect("the record is registered");
    assert_eq!(
        saved.host,
        crate::host::HostId::Named("pinky".to_string()),
        "the record must carry the host the spawn named"
    );
}

/// Task 2: the sandbox form stamps the record with the sandbox its child
/// runs in, while the shell process itself stays on the local host.
#[tokio::test]
async fn spawn_for_in_sandbox_records_the_sandbox() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for_in_sandbox(
        &reg,
        Owner::Chat("a".into()),
        5,
        "de-ghost-r1".into(),
        false,
        |_id| async { Ok(()) },
    )
    .await
    .expect("the stub spawn must succeed");

    let guard = reg.try_lock().unwrap();
    let saved = guard.get(id.as_str()).expect("the record is registered");
    assert_eq!(
        saved.sandbox,
        Some("de-ghost-r1".to_string()),
        "the record must carry the sandbox the spawn named"
    );
    assert_eq!(
        saved.host,
        crate::host::HostId::Local,
        "the shell process itself is local; only its commands run in the VM"
    );
}

/// The named-host form must keep leaving `sandbox` empty: a sandbox name
/// arrives only from the sandbox spawn.
#[tokio::test]
async fn spawn_for_on_host_records_no_sandbox() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for_on_host(
        &reg,
        Owner::Chat("a".into()),
        5,
        crate::host::HostId::Named("pinky".to_string()),
        false,
        |_id| async { Ok(()) },
    )
    .await
    .expect("the stub spawn must succeed");

    let guard = reg.try_lock().unwrap();
    let saved = guard.get(id.as_str()).expect("the record is registered");
    assert_eq!(saved.sandbox, None, "a host spawn records no sandbox");
}

/// The one-line delegation is what every existing caller still goes
/// through, so it must keep stamping `Local` exactly as before.
#[tokio::test]
async fn spawn_for_still_records_the_local_host() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for(&reg, Owner::Chat("a".into()), 5, false, |_id| async {
        Ok(())
    })
    .await
    .expect("the stub spawn must succeed");

    let guard = reg.try_lock().unwrap();
    let saved = guard.get(id.as_str()).expect("the record is registered");
    assert_eq!(
        saved.host,
        crate::host::HostId::Local,
        "the delegating form must leave the local stamp unchanged"
    );
}

#[tokio::test]
async fn registry_spawn_for_releases_the_slot_when_the_spawn_fails() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let result = spawn_for(&reg, Owner::Chat("a".into()), 5, false, |_id| async {
        Err(anyhow::anyhow!("boom"))
    })
    .await;
    assert!(result.is_err(), "a failed spawn must propagate its error");

    let guard = reg.try_lock().unwrap();
    assert!(
        guard.is_empty(),
        "no record may remain after a failed spawn"
    );
    let occupied: HashSet<u32> = guard.values().map(|record| record.id.index()).collect();
    assert_eq!(
        allocate_index(&occupied),
        0,
        "the released slot must be reallocatable"
    );
}

#[tokio::test]
async fn spawn_for_takes_the_slot_a_closed_shell_freed() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let first = spawn_for(&reg, Owner::Chat("a".into()), 1, false, |_id| async {
        Ok(())
    })
    .await
    .expect("the first spawn at cap one must succeed");

    with_shells(&reg, |store| {
        let record = store.get_mut(first.as_str()).expect("the record exists");
        record.exited_unix = Some(1234);
    });

    let second = spawn_for(&reg, Owner::Chat("a".into()), 1, false, |_id| async {
        Ok(())
    })
    .await
    .expect("a closed shell's slot must be spawnable again at cap one");

    with_shells(&reg, |store| {
        assert_eq!(
            store.len(),
            2,
            "both records stay until the reaper removes them"
        );
        assert!(
            store.contains_key(first.as_str()),
            "the closed shell's record survives the spawn, so read_shell keeps working"
        );
    });
    assert_ne!(
        first.as_str(),
        second.as_str(),
        "the new spawn must take a fresh id, not the closed shell's"
    );
}

#[tokio::test]
async fn registry_spawn_for_sets_dedicated_from_its_argument() {
    let (_home, _dir) = crate::test_home();
    let foreground = ShellRegistry::default();
    assert!(
        spawn_for(
            &foreground,
            Owner::Chat("a".into()),
            5,
            false,
            |_id| async { Ok(()) }
        )
        .await
        .is_ok(),
        "the foreground spawn must succeed"
    );
    let background = ShellRegistry::default();
    assert!(
        spawn_for(&background, Owner::Chat("a".into()), 5, true, |_id| async {
            Ok(())
        })
        .await
        .is_ok(),
        "the dedicated spawn must succeed"
    );
    let fg_flag = with_shells(&foreground, |store| {
        store.get("s0").map(|record| record.dedicated)
    });
    let bg_flag = with_shells(&background, |store| {
        store.get("s0").map(|record| record.dedicated)
    });
    assert_eq!(
        fg_flag,
        Some(false),
        "spawn_for's caller decides; a foreground shell must not carry the flag"
    );
    assert_eq!(
        bg_flag,
        Some(true),
        "the pair is the behaviour: the same one constructor site must yield both"
    );
}

#[tokio::test]
async fn a_spawned_shell_records_the_local_host() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for(&reg, Owner::Chat("a".into()), 5, false, |_id| async {
        Ok(())
    })
    .await
    .expect("the stub spawn must succeed");
    let host = with_shells(&reg, |store| {
        store.get(id.as_str()).map(|record| record.host.clone())
    });
    assert_eq!(
        host,
        Some(crate::host::HostId::Local),
        "the record the normal path creates must carry the implicit local host"
    );
}

// ── Phase 17b: the owner sidecar ────────────────────────────────────────

#[test]
fn owner_sidecar_round_trips_every_owner_kind() {
    let dir = tempfile::tempdir().unwrap();
    let owners = [
        Owner::Chat("sess-1".into()),
        Owner::Ghost("job-2".into()),
        Owner::Scheduler("job-3".into()),
        Owner::User,
    ];
    for (i, owner) in owners.iter().enumerate() {
        let id = ShellId::from_index(i as u32);
        for host in [
            crate::host::HostId::Local,
            crate::host::HostId::Named("zoidberg".to_string()),
        ] {
            write_owner_sidecar(dir.path(), id.as_str(), owner, &host)
                .unwrap_or_else(|e| panic!("sidecar for {} on {host}: {e}", id.as_str()));
            match read_owner_sidecar(dir.path(), id.as_str()) {
                OwnerSidecar::Record((parsed_owner, parsed_host)) => {
                    assert_eq!(
                        parsed_owner.key(),
                        owner.key(),
                        "{} on {host}: owner key must round-trip",
                        id.as_str()
                    );
                    assert_eq!(parsed_host, host, "{}: host must round-trip", id.as_str());
                }
                other => panic!(
                    "{} on {host}: expected a parsed record, got {other:?}",
                    id.as_str()
                ),
            }
        }
    }
}

#[test]
fn owner_from_key_rejects_malformed_keys() {
    for key in ["robot:x", "chat:", "chat", "adopted"] {
        assert!(
            Owner::from_key(key).is_none(),
            "{key:?} is not a kind a spawn can have and must be rejected"
        );
    }
}

#[test]
fn adopt_at_startup_restores_owner_and_host_from_the_sidecar() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    std::fs::write(dir.path().join("s0.owner"), "chat:s-abc\nzoidberg\n").unwrap();
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let record = with_shells(&reg, |store| {
        store
            .get("s0")
            .map(|r| (r.owner.clone(), r.host.clone()))
            .expect("s0 must be adopted")
    });
    assert_eq!(
        record.0.key(),
        Owner::Chat("s-abc".into()).key(),
        "the sidecar's owner key must be restored"
    );
    assert_eq!(
        record.1,
        crate::host::HostId::Named("zoidberg".to_string()),
        "the sidecar's host must be restored"
    );
}

#[test]
fn adopt_at_startup_without_an_owner_sidecar_stays_adopted_and_local() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let record = with_shells(&reg, |store| {
        store
            .get("s0")
            .map(|r| (r.owner.clone(), r.host.clone()))
            .expect("s0 must be adopted")
    });
    assert_eq!(
        record.0,
        Owner::Adopted,
        "a shell spawned before this phase has no sidecar and stays adopted"
    );
    assert_eq!(
        record.1,
        crate::host::HostId::Local,
        "today's behaviour: the host stamp is local"
    );
}

#[test]
fn adopt_at_startup_treats_an_invalid_owner_sidecar_as_adopted() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    std::fs::write(dir.path().join("s0.owner"), "robot:x\nlocal\n").unwrap();
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let record = with_shells(&reg, |store| {
        store
            .get("s0")
            .map(|r| (r.owner.clone(), r.host.clone()))
            .expect("s0 must be adopted")
    });
    assert_eq!(
        record.0,
        Owner::Adopted,
        "an owner kind a spawn can never have must not be adopted as that owner"
    );
}

#[tokio::test]
async fn spawn_writes_the_owner_sidecar() {
    let (_home, _dir) = crate::test_home();
    let reg = ShellRegistry::default();
    let id = spawn_for_on_host(
        &reg,
        Owner::Chat("a".into()),
        5,
        crate::host::HostId::Local,
        false,
        |_id| async { Ok(()) },
    )
    .await
    .expect("the stub spawn must succeed");

    let content = std::fs::read_to_string(owner_sidecar_path(
        &crate::config::shells_dir(),
        id.as_str(),
    ))
    .expect("the spawn must write the owner sidecar beside the socket");
    let mut lines = content.lines();
    assert_eq!(
        lines.next(),
        Some("chat:a"),
        "the first line must be the owner key"
    );
    assert_eq!(
        lines.next(),
        Some("local"),
        "the second line must be the host's name"
    );
}

#[test]
fn sweep_stale_removes_a_dead_hosts_owner_sidecar() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "s0.sock");
    write(dir.path(), "s1.sock");
    write_owner_sidecar(
        dir.path(),
        "s0",
        &Owner::Chat("a".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();
    write_owner_sidecar(
        dir.path(),
        "s1",
        &Owner::User,
        &crate::host::HostId::Named("zoidberg".to_string()),
    )
    .unwrap();
    let _held_live = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let swept = sweep_stale(dir.path());
    assert_eq!(swept.len(), 1);
    assert_eq!(swept[0].as_str(), "s1");

    assert!(
        !dir.path().join("s1.owner").exists(),
        "the dead host's owner sidecar must be removed"
    );
    assert!(
        dir.path().join("s0.owner").exists(),
        "the live host's owner sidecar must survive"
    );
}

// ── Phase 05: the maintenance tick's orphan sweep ────────────────────────

#[test]
fn sweep_orphaned_removes_a_recordless_dead_hosts_files() {
    let (dir, _logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    write_sandbox_sidecar(dir.path(), "s0", "de-ghost-r1", None).unwrap();
    write_owner_sidecar(
        dir.path(),
        "s0",
        &Owner::Chat("gone".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();
    // The record was reaped (or the host predates the daemon): no record.

    let reg = ShellRegistry::default();
    let swept = sweep_orphaned(&reg, dir.path());

    let ids: Vec<&str> = swept.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["s0"],
        "the recordless dead host's id is what comes back"
    );
    for name in ["s0.sock", "s0.lock", "s0.sandbox", "s0.owner"] {
        assert!(
            !dir.path().join(name).exists(),
            "{name} must be gone after the sweep"
        );
    }
}

#[test]
fn sweep_orphaned_leaves_an_id_the_registry_holds() {
    let (dir, _logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    // A lock file nobody holds: the shape of a dead host — a probe both
    // reads it dead and leaves the file behind, so its presence is no
    // signal of the fence under test.
    write(dir.path(), "s0.lock");
    write_sandbox_sidecar(dir.path(), "s0", "de-ghost-r1", None).unwrap();
    write_owner_sidecar(
        dir.path(),
        "s0",
        &Owner::Chat("a".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();
    // A dead host with an exit stamp: exactly what the reaper holds onto
    // through its retention. The fence is the record, not the exit — this is
    // the case the sweep must skip: its host reads dead (nothing holds the
    // lock — a held lock would let the liveness probe short-circuit the path
    // under test, bug-05-1), so the record alone must be fence enough.
    let reg = ShellRegistry::default();
    let mut rec = record(0, Owner::Chat("a".into()));
    rec.exited_unix = Some(1_000);
    let id = rec.id.clone();
    with_shells(&reg, |store| {
        store.insert(id.as_str().to_string(), rec);
    });

    let swept = sweep_orphaned(&reg, dir.path());

    assert!(
        swept.is_empty(),
        "an id the registry holds must never be swept, whatever its state"
    );
    for name in ["s0.sock", "s0.lock", "s0.sandbox", "s0.owner"] {
        assert!(
            dir.path().join(name).exists(),
            "{name} must survive the sweep"
        );
    }
}

#[test]
fn sweep_orphaned_never_touches_a_live_host() {
    let dir = tempfile::tempdir().unwrap();
    write(dir.path(), "s0.sock");
    write_sandbox_sidecar(dir.path(), "s0", "de-ghost-r1", None).unwrap();
    write_owner_sidecar(
        dir.path(),
        "s0",
        &Owner::Chat("a".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();
    let _held_live = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    let swept = sweep_orphaned(&reg, dir.path());

    assert!(
        swept.is_empty(),
        "a live host's files must never be swept, record or no record"
    );
    for name in ["s0.sock", "s0.lock", "s0.sandbox", "s0.owner"] {
        assert!(dir.path().join(name).exists(), "{name} must survive");
    }
}

#[test]
fn reap_and_sweep_sweeps_the_files_of_the_record_it_reaps() {
    let (_home, _home_dir) = reaper_home();
    let dir = crate::config::shells_dir();
    let reg = ShellRegistry::default();
    let mut rec = record(0, Owner::Chat("a".into()));
    // Past any retention the caller names.
    rec.exited_unix = Some(0);
    let id = rec.id.clone();
    with_shells(&reg, |store| {
        store.insert(id.as_str().to_string(), rec);
    });
    write(&dir, "s0.sock");
    write_sandbox_sidecar(&dir, "s0", "de-ghost-r1", None).unwrap();
    write_owner_sidecar(
        &dir,
        "s0",
        &Owner::Chat("a".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();

    let swept = reap_and_sweep(&reg, &dir, 300, 1_000);

    let gone = with_shells(&reg, |store| store.contains_key(id.as_str()));
    assert!(
        !gone,
        "the record past its retention must be reaped by the same call"
    );
    let ids: Vec<&str> = swept.iter().map(|id| id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["s0"],
        "the files of the record just reaped must be swept on the same call"
    );
    for name in ["s0.sock", "s0.lock", "s0.sandbox", "s0.owner"] {
        assert!(
            !dir.join(name).exists(),
            "{name} must be gone after one reap_and_sweep"
        );
    }
}

// ── M50 phase-05a: the sidecar's optional second profile line ────────────

#[test]
fn a_sidecar_with_a_profile_line_reads_both() {
    let dir = tempfile::tempdir().unwrap();
    write_sandbox_sidecar(dir.path(), "s7", "de-shell-0123456789ab", Some("dev")).unwrap();
    assert_eq!(
        std::fs::read_to_string(sandbox_sidecar_path(dir.path(), "s7")).unwrap(),
        "de-shell-0123456789ab\ndev\n",
        "the write puts the profile on the second line"
    );

    assert_eq!(
        read_sandbox_sidecar(dir.path(), "s7"),
        SandboxSidecar::Sandbox("de-shell-0123456789ab".into(), Some("dev".into())),
        "the sandbox and the profile both come out of the two-line sidecar"
    );
}

#[test]
fn a_one_line_sidecar_reads_with_no_profile() {
    let dir = tempfile::tempdir().unwrap();
    write_sandbox_sidecar(dir.path(), "s7", "de-shell-0123456789ab", None).unwrap();

    assert_eq!(
        std::fs::read_to_string(sandbox_sidecar_path(dir.path(), "s7")).unwrap(),
        "de-shell-0123456789ab\n",
        "a no-profile write is byte-for-byte the old one-line format"
    );
    assert_eq!(
        read_sandbox_sidecar(dir.path(), "s7"),
        SandboxSidecar::Sandbox("de-shell-0123456789ab".into(), None),
        "the old format still reads, with no profile"
    );
}

#[test]
fn a_bad_profile_line_keeps_the_sandbox() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(
        sandbox_sidecar_path(dir.path(), "s7"),
        "de-shell-0123456789ab\n../x\n",
    )
    .unwrap();

    assert_eq!(
        read_sandbox_sidecar(dir.path(), "s7"),
        SandboxSidecar::Sandbox("de-shell-0123456789ab".into(), None),
        "an invalid profile line is ignored, the sandbox line stays the gate"
    );
}

#[test]
fn adoption_restores_the_profile() {
    let (dir, logs) = fixture_dirs();
    write(dir.path(), "s0.sock");
    std::fs::write(
        sandbox_sidecar_path(dir.path(), "s0"),
        "de-shell-0123456789ab\ndev\n",
    )
    .unwrap();
    write_owner_sidecar(
        dir.path(),
        "s0",
        &Owner::Chat("c".into()),
        &crate::host::HostId::Local,
    )
    .unwrap();
    let _held = crate::instance::InstanceLock::acquire(&dir.path().join("s0.lock")).unwrap();

    let reg = ShellRegistry::default();
    adopt_at_startup(&reg, dir.path(), logs.path());

    let (sandbox, profile) = with_shells(&reg, |store| {
        let r = store.get("s0").expect("the live host is adopted");
        (r.sandbox.clone(), r.profile.clone())
    });
    assert_eq!(sandbox.as_deref(), Some("de-shell-0123456789ab"));
    assert_eq!(profile.as_deref(), Some("dev"), "the profile is restored");
}

#[test]
fn a_factory_owner_round_trips_and_drives_only_its_own() {
    let owner = Owner::Factory("r1".into());
    assert_eq!(owner.key(), "factory:r1");
    assert_eq!(Owner::from_key("factory:r1"), Some(owner.clone()));
    assert_eq!(Owner::from_key("factory:"), None, "an empty run id");
    assert!(owner.may_drive("factory:r1"), "its own shell");
    assert!(!owner.may_drive("factory:r2"), "another run's shell");
    assert!(!owner.may_drive("user"), "never the user's shell");
}
