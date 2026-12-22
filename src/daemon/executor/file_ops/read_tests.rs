use crate::daemon::executor::ToolCallOutcome;
use std::env;
use std::io::Write as _;

static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

struct TmpHome(std::path::PathBuf);
impl TmpHome {
    fn new() -> Self {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("de_fops_test_{}_{}", std::process::id(), n));
        std::fs::create_dir_all(&p).unwrap();
        TmpHome(p)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}
impl Drop for TmpHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Hold the temp `HOME` for the whole body of an async test: the body runs
/// inside the future, so every check that reads `HOME` — including the
/// guards' canonicalize calls — sees the temp dir until the body ends.
async fn with_home<F, Fut>(tmp: &TmpHome, f: F)
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future,
{
    let _guard = crate::test_home_guard();
    let old = env::var("HOME").ok();
    unsafe {
        env::set_var("HOME", &tmp.0);
    }
    f().await;
    match old {
        Some(v) => unsafe {
            env::set_var("HOME", v);
        },
        None => unsafe {
            env::remove_var("HOME");
        },
    }
}

fn simulate_read_file(lines: &[&str]) -> (TmpHome, std::path::PathBuf) {
    let tmp = TmpHome::new();
    let path = tmp.0.join("test_file.txt");
    std::fs::write(&path, lines.join("\n")).unwrap();
    (tmp, path)
}

#[tokio::test]
async fn read_file_offset_skips_lines() {
    // Use zero-padded names to avoid "line1" being a substring of "line10".
    let lines: Vec<String> = (1..=10).map(|i| format!("line{:02}", i)).collect();
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let (tmp, path) = simulate_read_file(&refs);
    with_home(&tmp, || async {
        let result =
            super::run_read_file(&reg(), path.to_str().unwrap(), Some(5), None, None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(!s.contains("line01"), "offset should skip line01");
        assert!(s.contains("line05"), "should start from line05");
    })
    .await;
}

#[tokio::test]
async fn read_file_limit_caps_output() {
    let lines: Vec<String> = (1..=20).map(|i| format!("line{}", i)).collect();
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let (tmp, path) = simulate_read_file(&refs);
    with_home(&tmp, || async {
        let result =
            super::run_read_file(&reg(), path.to_str().unwrap(), None, Some(3), None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("line1"));
        assert!(s.contains("line3"));
        assert!(!s.contains("line4"), "limit=3 should not include line4");
    })
    .await;
}

#[tokio::test]
async fn read_file_limit_capped_at_max() {
    let lines: Vec<String> = (1..=600).map(|i| format!("line{}", i)).collect();
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let (tmp, path) = simulate_read_file(&refs);
    with_home(&tmp, || async {
        let result =
            super::run_read_file(&reg(), path.to_str().unwrap(), None, Some(600), None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        // MAX_LINES = 500; line501 should not appear
        assert!(!s.contains("line501"), "should be capped at 500 lines");
    })
    .await;
}

#[tokio::test]
async fn read_file_pattern_grep_mode_header() {
    let (tmp, path) = simulate_read_file(&["apple", "banana", "cherry"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(
            &reg(),
            path.to_str().unwrap(),
            None,
            None,
            Some("banana"),
            None,
        )
        .await
        .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("matching lines"));
        assert!(s.contains("banana"));
    })
    .await;
}

#[tokio::test]
async fn read_file_pattern_no_match_returns_message() {
    let (tmp, path) = simulate_read_file(&["apple", "banana"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(
            &reg(),
            path.to_str().unwrap(),
            None,
            None,
            Some("xyzzy_not_found"),
            None,
        )
        .await
        .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("no lines matched"));
    })
    .await;
}

#[tokio::test]
async fn read_file_rejects_control_chars_in_path() {
    let (tmp, path) = simulate_read_file(&["line1"]);
    with_home(&tmp, || async {
        let evil = format!("{}\n; touch /tmp/pwned; echo", path.display());
        let result = super::run_read_file(&reg(), &evil, None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("control characters"), "got: {s}");
        assert!(!std::path::Path::new("/tmp/pwned").exists());
    })
    .await;
}

#[tokio::test]
async fn read_file_rejects_control_chars_in_pattern() {
    let (tmp, path) = simulate_read_file(&["line1"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(
            &reg(),
            path.to_str().unwrap(),
            None,
            None,
            Some("banana\n; touch /tmp/pwned2; echo"),
            None,
        )
        .await
        .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("control characters"), "got: {s}");
        assert!(!std::path::Path::new("/tmp/pwned2").exists());
    })
    .await;
}

#[tokio::test]
async fn read_file_rejects_credential_paths() {
    let _guard = crate::test_home_guard();
    let tmp = TmpHome::new();
    unsafe { env::set_var("HOME", &tmp.0) };
    let home = crate::config::config_dir().parent().unwrap().to_path_buf();

    // $HOME/.ssh (every file under it, including pubkeys/known_hosts)
    let ssh = home.join(".ssh");
    std::fs::create_dir_all(&ssh).unwrap();
    for f in ["id_ed25519", "id_rsa.pub", "config", "known_hosts"] {
        let p = ssh.join(f);
        std::fs::write(&p, "secret").unwrap();
        let result = super::run_read_file(&reg(), p.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            s.contains("credential"),
            "expected credential-block error for {f}, got: {s}"
        );
    }
    // .env file anywhere
    let env_file = tmp.0.join(".env");
    std::fs::write(&env_file, "SECRET=1").unwrap();
    let result = super::run_read_file(&reg(), env_file.to_str().unwrap(), None, None, None, None)
        .await
        .unwrap();
    let ToolCallOutcome::Result(s) = result else {
        panic!()
    };
    assert!(s.contains("credential"), "got: {s}");
}

#[tokio::test]
async fn read_file_allows_normal_dotfiles() {
    let _guard = crate::test_home_guard();
    let tmp = TmpHome::new();
    unsafe { env::set_var("HOME", &tmp.0) };
    let ok = tmp.0.join(".bashrc");
    std::fs::write(&ok, "alias a=b").unwrap();
    let result = super::run_read_file(&reg(), ok.to_str().unwrap(), None, None, None, None)
        .await
        .unwrap();
    let ToolCallOutcome::Result(s) = result else {
        panic!()
    };
    assert!(s.contains("alias a=b"), "got: {s}");
}

#[tokio::test]
async fn read_file_offset_beyond_eof_returns_empty() {
    let (tmp, path) = simulate_read_file(&["line1", "line2"]);
    with_home(&tmp, || async {
        let result =
            super::run_read_file(&reg(), path.to_str().unwrap(), Some(1000), None, None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("no lines matched"));
    })
    .await;
}

// ── M36 phase-14: read bounds (S8) and the symlinked-home guard (S7) ─────

#[tokio::test]
async fn read_bounds_refuses_device() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let result = super::run_read_file(&reg(), "/dev/null", None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("not a regular file"), "got: {s}");
        assert!(!s.contains("no lines matched"), "got: {s}");
    })
    .await;
}

#[tokio::test]
async fn read_bounds_refuses_directory() {
    let (tmp, _path) = simulate_read_file(&["line1"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(&reg(), tmp.0.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("not a regular file"), "got: {s}");
    })
    .await;
}

#[tokio::test]
async fn read_bounds_large_file_total_is_open() {
    let tmp = TmpHome::new();
    let path = tmp.0.join("large.log");
    {
        let f = std::fs::File::create(&path).unwrap();
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        let mut written = 0usize;
        let mut n = 0u64;
        while written < 10 * 1024 * 1024 {
            let line = format!("line{n:08}");
            w.write_all(line.as_bytes()).unwrap();
            w.write_all(b"\n").unwrap();
            written += line.len() + 1;
            n += 1;
        }
        w.flush().unwrap();
    }
    with_home(&tmp, || async {
        let result =
            super::run_read_file(&reg(), path.to_str().unwrap(), None, Some(10), None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        let header = s.lines().next().unwrap();
        assert!(header.contains("(lines 1-10 of "), "{header}");
        let total = header.split(" of ").nth(1).unwrap().trim_end_matches("):");
        assert_eq!(
            total.chars().last().unwrap(),
            '+',
            "the total must be open-ended (N+): {header}"
        );
        assert!(
            total.trim_end_matches('+').parse::<usize>().is_ok(),
            "the open total is a line count: {header}"
        );
    })
    .await;
}

#[tokio::test]
async fn read_bounds_byte_cap_single_line() {
    let tmp = TmpHome::new();
    let path = tmp.0.join("oneline.log");
    {
        let f = std::fs::File::create(&path).unwrap();
        let mut w = std::io::BufWriter::with_capacity(1 << 20, f);
        let chunk = [b'x'; 65536];
        for _ in 0..(20 * 1024 * 1024 / chunk.len()) {
            w.write_all(&chunk).unwrap();
        }
        w.flush().unwrap();
    }
    with_home(&tmp, || async {
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("[read stopped at the 8 MiB cap]"), "got: {s}");
        assert!(
            s.len() < 1024 * 1024,
            "the result must not carry the whole 20 MiB line ({} bytes)",
            s.len()
        );
    })
    .await;
}

/// A symlinked `~/.daemoneye` pointing to the real one: the config at its
/// real path is admitted (it is the file) and comes back masked — the
/// phase-14 preservation now carries the phase-20a admission.
#[tokio::test]
async fn read_bounds_symlinked_home_admits_the_masked_config() {
    let _guard = crate::test_home_guard();
    let tmp = TmpHome::new();
    let real = tmp.0.join("de-real");
    std::fs::create_dir_all(real.join("etc")).unwrap();
    std::os::unix::fs::symlink(&real, tmp.0.join(".daemoneye")).unwrap();
    let cfg = real.join("etc").join("config.toml");
    std::fs::write(&cfg, "api_key = \"sk-secret\"\n").unwrap();
    unsafe { env::set_var("HOME", &tmp.0) };
    let result = super::run_read_file(&reg(), cfg.to_str().unwrap(), None, None, None, None)
        .await
        .unwrap();
    let ToolCallOutcome::Result(s) = result else {
        panic!()
    };
    assert!(
        !s.contains("sk-secret"),
        "the key file's secret is masked: {s}"
    );
    assert!(
        s.contains("<REDACTED>"),
        "the masking runs on the admitted config: {s}"
    );
}

#[tokio::test]
async fn read_bounds_guard_follows_symlink() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let real = tmp.0.join("de-real");
        std::fs::create_dir_all(real.join("etc")).unwrap();
        std::os::unix::fs::symlink(&real, tmp.0.join(".daemoneye")).unwrap();
        let probe = real.join("etc").join("x");
        assert!(
            super::super::in_daemoneye_dir(probe.to_str().unwrap()),
            "{probe:?} (behind a symlinked ~/.daemoneye) must resolve into the guard root"
        );
    })
    .await;
}

#[tokio::test]
async fn read_fifo_refused() {
    let tmp = TmpHome::new();
    let fifo = tmp.0.join("pipe");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo runs");
    assert!(status.success(), "mkfifo failed: {status}");
    with_home(&tmp, || async {
        let started = std::time::Instant::now();
        let result = super::run_read_file(&reg(), fifo.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("not a regular file"), "got: {s}");
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "a FIFO must be refused at once, not opened"
        );
    })
    .await;
}

// ── Defect A: sentinel collision ──

#[test]
fn extract_marked_ignores_embedded_end_marker() {
    let snap = [
        "other stuff",
        "__DE_S__",
        "line one",
        "some content with __DE_E__ embedded",
        "line three",
        "__DE_E__",
        "trailing",
    ]
    .join("\n");
    let body = super::extract_marked(&snap, "__DE_S__", "__DE_E__").unwrap();
    assert!(
        body.contains("some content with __DE_E__ embedded"),
        "embedded marker should not truncate the body"
    );
    assert!(
        body.contains("line three"),
        "body should include all lines up to the real sentinel"
    );
}

#[test]
fn extract_marked_exact_line_only() {
    let snap = ["__DE_S__", "line one", "__DE_E__", "after sentinel"].join("\n");
    let body = super::extract_marked(&snap, "__DE_S__", "__DE_E__").unwrap();
    assert_eq!(
        body, "line one",
        "standalone marker line must still be treated as a boundary"
    );
}

// ── S7: credential guard resolves symlinks ──────────────────────────────────

#[tokio::test]
async fn read_file_refuses_a_symlink_to_an_ssh_key() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let home = crate::config::config_dir().parent().unwrap().to_path_buf();
        let ssh = home.join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        let key = ssh.join("id_rsa");
        std::fs::write(&key, "PRIVATE KEY").unwrap();

        let innocent = tmp.path().join("innocent.txt");
        std::os::unix::fs::symlink(&key, &innocent).unwrap();

        let result =
            super::run_read_file(&reg(), innocent.to_str().unwrap(), None, None, None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            s.contains("credential"),
            "a symlink to ~/.ssh/id_rsa is refused: {s}"
        );
    })
    .await;
}

#[tokio::test]
async fn read_file_refuses_a_file_under_a_symlinked_ssh_dir() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let home = crate::config::config_dir().parent().unwrap().to_path_buf();
        let ssh = home.join(".ssh");
        std::fs::create_dir_all(&ssh).unwrap();
        let cfg = ssh.join("config");
        std::fs::write(&cfg, "Host foo\n  User bar").unwrap();

        let sshdir = tmp.path().join("sshdir");
        std::os::unix::fs::symlink(&ssh, &sshdir).unwrap();

        let path = sshdir.join("config");
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            s.contains("credential"),
            "a file reached through a symlinked ~/.ssh dir is refused: {s}"
        );
    })
    .await;
}

#[tokio::test]
async fn path_guards_still_allow_ordinary_symlinks_and_missing_dirs() {
    let tmp = TmpHome::new();
    let real = tmp.path().join("real.txt");
    std::fs::write(&real, "plain notes").unwrap();
    let notes = tmp.path().join("notes.txt");
    std::os::unix::fs::symlink(&real, &notes).unwrap();

    let config = tmp.path().join("config");
    std::fs::write(&config, "app config").unwrap();

    let probe = tmp.path().join("x").join("y").join("z.txt");

    with_home(&tmp, || async {
        // An ordinary file symlink is read as its target.
        let result = super::run_read_file(&reg(), notes.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            s.contains("plain notes"),
            "an ordinary file symlink stays allowed: {s}"
        );

        // A file named `config` outside `.ssh` stays allowed.
        let result = super::run_read_file(&reg(), config.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            !s.contains("credential"),
            "a `config` leaf outside .ssh stays allowed: {s}"
        );

        // A missing directory chain with no symlink is not a daemoneye dir.
        assert!(
            !super::super::in_daemoneye_dir(probe.to_str().unwrap()),
            "a missing, non-symlinked path is not inside the guard root"
        );
    })
    .await;
}

// ── Defect C: path guard symlink resolution ──
#[tokio::test]
async fn path_guard_follows_symlink_parent_into_config_dir() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let de_dir = crate::config::config_dir();
        let real_subdir = de_dir.join("etc");
        std::fs::create_dir_all(&real_subdir).unwrap();

        let link_parent = tmp.0.join("symlink_parent");
        std::fs::create_dir(&link_parent).unwrap();
        let symlink_path = link_parent.join("evil_link");
        std::os::unix::fs::symlink(&real_subdir, &symlink_path).unwrap();

        let leaf = symlink_path.join("new_file.txt");
        let resolved = super::super::resolve_path_for_guard(leaf.to_str().unwrap());
        assert!(
            resolved.starts_with(&de_dir),
            "resolved path {resolved:?} should be under config dir {de_dir:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn path_guard_resolves_through_missing_dirs_under_a_symlink() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let de_dir = crate::config::config_dir();
        std::fs::create_dir_all(&de_dir).unwrap();

        let lnk = tmp.0.join("lnk");
        std::os::unix::fs::symlink(&de_dir, &lnk).unwrap();

        let leaf = lnk.join("a").join("b").join("f.txt");
        let resolved = super::super::resolve_path_for_guard(leaf.to_str().unwrap());
        let canonical_de = std::fs::canonicalize(&de_dir).unwrap();
        assert!(
            resolved.starts_with(&canonical_de),
            "resolved path {resolved:?} should be under canonical config dir {canonical_de:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn path_guard_keeps_every_missing_component() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let de_dir = crate::config::config_dir();
        std::fs::create_dir_all(&de_dir).unwrap();

        let lnk = tmp.0.join("lnk");
        std::os::unix::fs::symlink(&de_dir, &lnk).unwrap();
        let canonical_de = std::fs::canonicalize(&de_dir).unwrap();

        let one = lnk.join("f.txt");
        let resolved = super::super::resolve_path_for_guard(one.to_str().unwrap());
        assert_eq!(
            resolved,
            canonical_de.join("f.txt"),
            "a single missing component is kept: {resolved:?}"
        );

        let deep = lnk.join("a").join("b").join("f.txt");
        let resolved = super::super::resolve_path_for_guard(deep.to_str().unwrap());
        assert_eq!(
            resolved,
            canonical_de.join("a").join("b").join("f.txt"),
            "every missing component is kept, in order: {resolved:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn path_guard_allows_nonexistent_leaf_under_real_parent() {
    let tmp = TmpHome::new();
    with_home(&tmp, || async {
        let de_dir = crate::config::config_dir();
        std::fs::create_dir_all(&de_dir).unwrap();

        let real_parent = tmp.0.join("real_parent");
        std::fs::create_dir(&real_parent).unwrap();

        let leaf = real_parent.join("brand_new.txt");
        let resolved = super::super::resolve_path_for_guard(leaf.to_str().unwrap());
        assert!(
            !resolved.starts_with(&de_dir),
            "resolved path {resolved:?} should NOT be under config dir {de_dir:?}"
        );
    })
    .await;
}

// ── M21 phase-07a: read_file { host? } ───────────────────────────────── (x3)

#[tokio::test]
async fn read_file_default_reads_from_start() {
    let (tmp, path) = simulate_read_file(&["line1", "line2", "line3"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(s.contains("line1"), "default read starts at line1: {s}");
        assert!(s.contains("line3"), "default read includes line3: {s}");
    })
    .await;
}

/// Preservation: the command the new transport runs is byte-for-byte the
/// one the pane path ran. The markers, the `sed` range and the quoted path
/// are a contract with `extract_marked`; a silent change here would make a
/// remote read return the whole screen.
#[test]
fn build_remote_read_cmd_is_unchanged() {
    let cmd = super::build_remote_read_cmd("/var/log/app.log", 10, 20, None);
    assert_eq!(
        cmd,
        "echo '__DE_S__'; sed -n '10,20p' '/var/log/app.log' 2>&1; \
             echo '__DE_E__'; echo '__DE_DONE__'",
        "the wire format must not drift"
    );
    let with_grep = super::build_remote_read_cmd("/tmp/f", 1, 5, Some("er+r?or"));
    assert_eq!(
        with_grep,
        "echo '__DE_S__'; sed -n '1,5p' '/tmp/f' 2>&1 | grep -E -e 'er+r?or'; \
             echo '__DE_E__'; echo '__DE_DONE__'",
        "the grep suffix is part of the same wire format"
    );
}

/// Preservation of the extraction the new transport feeds: the body is
/// strictly between the two sentinels.
#[test]
fn extract_marked_cuts_between_the_sentinels() {
    let snap = [
        "ssh banner noise",
        "__DE_S__",
        "alpha",
        "bravo",
        "__DE_E__",
        "__DE_DONE__",
    ]
    .join("\n");
    assert_eq!(
        super::extract_marked(&snap, "__DE_S__", "__DE_E__").unwrap(),
        "alpha\nbravo",
        "the cut is between the sentinels only"
    );
    let empty = ["__DE_S__", "__DE_E__"].join("\n");
    assert_eq!(
        super::extract_marked(&empty, "__DE_S__", "__DE_E__").unwrap(),
        "",
        "an empty range is an empty body, not None"
    );
    let missing = "no markers at all".to_string();
    assert!(
        super::extract_marked(&missing, "__DE_S__", "__DE_E__").is_none(),
        "no sentinels means no extraction — the caller's fallback decides"
    );
}

/// A malformed host name is refused with `HostId::parse`'s own message,
/// before any shell is opened.
#[tokio::test]
async fn a_malformed_host_is_refused_by_read_file() {
    let result = super::run_read_file(&reg(), "/tmp/whatever", None, None, None, Some("bad host!"))
        .await
        .unwrap();
    let ToolCallOutcome::Result(s) = result else {
        panic!()
    };
    assert!(s.contains("bad host!"), "the refusal echoes the name: {s}");
    assert!(
        s.contains("[A-Za-z0-9._-]"),
        "the refusal is HostId::parse's shape message: {s}"
    );
}

/// `None` means the daemon host: the local filesystem read, unchanged.
#[tokio::test]
async fn read_file_without_a_host_takes_the_local_path() {
    let (tmp, path) = simulate_read_file(&["local-only-line"]);
    with_home(&tmp, || async {
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!()
        };
        assert!(
            s.contains("local-only-line"),
            "the content came from the local file: {s}"
        );
        assert!(
            !s.contains("on host"),
            "the local label carries no host clause: {s}"
        );
    })
    .await;
}

/// `"local"` in any case parses to `HostId::Local` and takes the same
/// local path.
#[tokio::test]
async fn read_file_host_local_takes_the_local_path() {
    for spelling in ["local", "Local", "LOCAL"] {
        let (tmp, path) = simulate_read_file(&["still-local-line"]);
        with_home(&tmp, || async {
            let result = super::run_read_file(
                &reg(),
                path.to_str().unwrap(),
                None,
                None,
                None,
                Some(spelling),
            )
            .await
            .unwrap();
            let ToolCallOutcome::Result(s) = result else {
                panic!()
            };
            assert!(
                s.contains("still-local-line"),
                "{spelling:?} read the local file: {s}"
            );
            assert!(
                !s.contains("on host"),
                "{spelling:?} must not label a host: {s}"
            );
        })
        .await;
    }
}

/// Preservation: the local read path produces the same result text it did
/// before this row — the label shape and the pagination clamps are what a
/// model's parsing already depends on.
#[tokio::test]
async fn the_local_read_path_is_unchanged() {
    let lines: Vec<String> = (1..=10).map(|i| format!("line{:02}", i)).collect();
    let refs: Vec<&str> = lines.iter().map(|s| s.as_str()).collect();
    let (tmp, path) = simulate_read_file(&refs);
    with_home(&tmp, || async {
        let plain = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(plain) = plain else {
            panic!()
        };
        let expected_body = (1..=10)
            .map(|i| format!("line{i:02}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert_eq!(
            plain,
            format!("{} (lines 1-10 of 10):\n{}", path.display(), expected_body),
            "the plain label is byte-identical to the pre-07a shape"
        );

        let offset =
            super::run_read_file(&reg(), path.to_str().unwrap(), Some(3), Some(2), None, None)
                .await
                .unwrap();
        let ToolCallOutcome::Result(offset) = offset else {
            panic!()
        };
        assert!(
            offset.starts_with(&format!("{} (lines 3-4 of 10):", path.display())),
            "offset+limit clamp unchanged: {offset:?}"
        );
        assert!(offset.contains("line03") && offset.contains("line04"));

        let grep = super::run_read_file(
            &reg(),
            path.to_str().unwrap(),
            None,
            None,
            Some("line0[12]"),
            None,
        )
        .await
        .unwrap();
        let ToolCallOutcome::Result(grep) = grep else {
            panic!()
        };
        assert!(
            grep.starts_with(&format!("{} (2 matching lines", path.display())),
            "the grep label is unchanged: {grep:?}"
        );
    })
    .await;
}

/// The in-process PTY host the transport tests drive, the same fixture
/// `shell_exec.rs` and `bg_shell.rs` hold their own copies of: a real bash
/// session serving the id's socket, per-id instance lock held so the shell
/// reads as live. `spawn_detached_host` re-invokes `current_exe()`, which
/// under a test binary is not the daemon.
async fn spawn_in_process_host(id: crate::shell::ShellId) -> anyhow::Result<()> {
    use anyhow::Context as _;
    use std::sync::Arc;

    let dir = tempfile::tempdir().context("tempdir for cast")?;
    let cast = dir.path().join(format!("{}.cast", id.as_str()));
    let backend = crate::shell::PtyBackend::spawn("bash", &[], 24, 80, 100, &cast, 0)
        .context("spawning bash")?;
    let lock =
        crate::daemon::instance::InstanceLock::acquire(&crate::shell::lock_path(id.as_str()))
            .context("holding the per-id instance lock")?;
    let socket = crate::shell::socket_path(id.as_str());
    let listener = crate::shell::bind(&socket)
        .await
        .context("binding the in-process host's socket")?;
    tokio::spawn(crate::shell::serve(listener, Arc::clone(&backend)));
    std::mem::forget(lock);
    std::mem::forget(dir);
    Ok(())
}

/// A test `HOME` with `[hosts.web01]` configured, so the transport's
/// `host_entry_or_bare` resolves against something real.
fn remote_read_test_home() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let guard = crate::test_home_guard();
    let dir = tempfile::tempdir().unwrap();
    unsafe {
        std::env::set_var("HOME", dir.path());
    }
    crate::config::Config::ensure_dirs().ok();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.web01]\n\
             ssh = \"matt@web01.lan\"\n",
    )
    .unwrap();
    (guard, dir)
}

/// Two reads on the same host land in **one** shell, not two: the second
/// call reuses the shell the first created, which is the whole reason the
/// transport goes through `shell_for_owner`.
#[tokio::test]
async fn the_read_transport_reuses_an_idle_shell_on_the_host() {
    let (_home, _dir) = remote_read_test_home();
    let reg = crate::shell::ShellRegistry::default();

    let first = super::super::run_in_host_shell(
        &reg,
        crate::shell::Owner::Chat("read-file".into()),
        crate::host::HostId::Named("web01".to_string()),
        "echo TRANSPORT_ONE",
        20,
        spawn_in_process_host,
    )
    .await
    .expect("the first remote read runs");
    assert!(
        first.contains("TRANSPORT_ONE"),
        "the command really ran in the shell: {first:?}"
    );

    let held: Vec<String> = crate::shell::with_shells(&reg, |store| {
        let mut ids: Vec<String> = store.values().map(|r| r.id.as_str().to_string()).collect();
        ids.sort();
        ids
    });
    assert_eq!(held.len(), 1, "one read opens exactly one shell: {held:?}");

    let second = super::super::run_in_host_shell(
        &reg,
        crate::shell::Owner::Chat("read-file".into()),
        crate::host::HostId::Named("web01".to_string()),
        "echo TRANSPORT_TWO",
        20,
        spawn_in_process_host,
    )
    .await
    .expect("the second remote read runs");
    assert!(
        second.contains("TRANSPORT_TWO"),
        "the second command really ran: {second:?}"
    );

    let held_after: Vec<String> = crate::shell::with_shells(&reg, |store| {
        let mut ids: Vec<String> = store.values().map(|r| r.id.as_str().to_string()).collect();
        ids.sort();
        ids
    });
    assert_eq!(
        held_after, held,
        "the second read reused the first read's shell — no second shell was opened"
    );
}

/// The negative of the reuse rule: a shell whose foreground the read
/// transport cannot prove idle is **not** taken. The busy maker here is a
/// real `sleep 30` typed into the held shell — the same state an
/// interactive command leaves behind — so the read must get a different
/// (fresh) one rather than type its `sed` into the sleeping program.
#[tokio::test]
async fn the_read_transport_never_opens_an_interactive_shell() {
    let (_home, _dir) = remote_read_test_home();
    let reg = crate::shell::ShellRegistry::default();
    let owner = crate::shell::Owner::Chat("read-file".into());
    let host = crate::host::HostId::Named("web01".to_string());

    let first = super::super::run_in_host_shell(
        &reg,
        owner.clone(),
        host.clone(),
        "echo FIRST_READ",
        20,
        spawn_in_process_host,
    )
    .await
    .expect("the first read runs");
    assert!(first.contains("FIRST_READ"), "sanity: {first:?}");

    let held: Vec<String> = crate::shell::with_shells(&reg, |store| {
        store.values().map(|r| r.id.as_str().to_string()).collect()
    });
    for id in &held {
        let id = crate::shell::ShellId::parse(id).expect("a held id parses");
        let socket = crate::shell::socket_path(id.as_str());
        crate::shell::send_input(&socket, b"sleep 30\n", std::time::Duration::from_secs(5))
            .await
            .expect("the held shell accepts the busy maker");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            let fg = crate::shell::probe_foreground(&reg, &id, crate::shell::PROBE_TIMEOUT).await;
            if !matches!(fg, crate::shell::Foreground::Prompt) {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "the held shell never read busy: {fg:?}"
            );
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }

    let second = super::super::run_in_host_shell(
        &reg,
        owner,
        host,
        "echo SECOND_READ",
        20,
        spawn_in_process_host,
    )
    .await
    .expect("the read gets a shell of its own");
    assert!(
        second.contains("SECOND_READ"),
        "the busy shell's owner keeps it: {second:?}"
    );

    let held_after: std::collections::BTreeSet<String> = crate::shell::with_shells(&reg, |store| {
        store
            .values()
            .map(|r| r.id.as_str().to_string())
            .collect::<std::collections::BTreeSet<_>>()
    });
    assert!(
        held_after.len() > held.len(),
        "a fresh shell was opened for the read, not the busy one: {held_after:?}"
    );

    for id in &held {
        let socket = crate::shell::socket_path(id.as_str());
        crate::shell::send_input(&socket, b"\x03", std::time::Duration::from_secs(5))
            .await
            .expect("the held shell accepts the cancel");
    }
}

/// The remote read's result names the host it came from, so a model
/// reading two files from two machines can tell them apart.
#[tokio::test]
async fn a_remote_read_labels_the_host() {
    let (_home, dir) = remote_read_test_home();
    let reg = crate::shell::ShellRegistry::default();

    let out = super::super::run_in_host_shell(
        &reg,
        crate::shell::Owner::Chat("read-file".into()),
        crate::host::HostId::Named("web01".to_string()),
        "echo '__DE_S__'; echo 'alpha-remote-content'; echo '__DE_E__'; echo '__DE_DONE__'",
        20,
        spawn_in_process_host,
    )
    .await
    .expect("the marked command runs");
    let extracted =
        super::extract_marked(&out, "__DE_S__", "__DE_E__").unwrap_or_else(|| out.clone());
    let probe_path = dir.path().join("probe.txt");
    let labelled = super::format_remote_read_result(
        probe_path.to_str().unwrap(),
        "web01",
        1,
        200,
        None,
        &extracted,
    );
    let ToolCallOutcome::Result(s) = labelled else {
        panic!()
    };
    assert!(
        s.contains("web01"),
        "the host name must appear in the result: {s:?}"
    );
    assert!(
        s.contains("alpha-remote-content"),
        "the extracted body is what is shown: {s:?}"
    );
    assert!(
        s.starts_with(&format!(
            "{} on host web01 (lines 1-200):",
            probe_path.display()
        )),
        "the label puts the host before the body: {s:?}"
    );
}

/// The retirement: `target_pane` is gone from `read_file`'s schema. This
/// asserts against the `ToolDef`, not a grep, so the test fails if the
/// parameter comes back under any spelling.
#[test]
fn read_file_no_longer_accepts_target_pane() {
    let def = crate::ai::tools::TOOLS
        .iter()
        .find(|t| t.name == "read_file")
        .unwrap_or_else(|| panic!("read_file is in TOOLS"));
    let param_names: Vec<&str> = def.params.iter().map(|p| p.name).collect();
    assert!(
        !param_names.contains(&"target_pane"),
        "read_file must not carry target_pane any more: {param_names:?}"
    );
    assert!(
        param_names.contains(&"host"),
        "read_file carries host in its place: {param_names:?}"
    );
}

/// The live check (M21 phase-07a Task 7), in the style of
/// `run_terminal_command_on_pinky_end_to_end`: the transport reads a file
/// that really exists on `pinky`, over the real ssh argv, and the read
/// reuses the shell the first read opened. Same preconditions as that
/// test: the live host `pinky` reachable over ssh with key auth.
#[tokio::test]
#[ignore = "requires the configured host `pinky` reachable over ssh"]
async fn read_file_on_pinky_end_to_end() {
    let (_home, dir) = {
        let g = crate::test_home_guard();
        let dir = tempfile::tempdir().unwrap();
        unsafe { std::env::set_var("HOME", dir.path()) }
        crate::config::Config::ensure_dirs().ok();
        (g, dir)
    };
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"ollama\"\n\n[hosts.pinky]\nssh = \"pinky\"\n",
    )
    .expect("write config");
    crate::config::ssh_dir();

    let reg = crate::shell::ShellRegistry::default();
    let owner = crate::shell::Owner::Chat("read-file-e2e".into());

    // The transport under the tool's own spawn step: the real ssh argv,
    // in-process, exactly as `spawn_pinky_ssh` does for the foreground
    // tool's live check.
    let result = super::super::run_in_host_shell(
        &reg,
        owner.clone(),
        crate::host::HostId::Named("pinky".to_string()),
        &super::build_remote_read_cmd("/etc/hostname", 1, 200, None),
        60,
        |id| std::boxed::Box::pin(crate::daemon::executor::knowledge::spawn_pinky_ssh(id)),
    )
    .await
    .expect("the pinky read resolves");
    let extracted =
        super::extract_marked(&result, "__DE_S__", "__DE_E__").unwrap_or_else(|| result.clone());
    let labelled =
        super::format_remote_read_result("/etc/hostname", "pinky", 1, 200, None, &extracted);
    let ToolCallOutcome::Result(text) = labelled else {
        panic!()
    };
    assert!(
        text.contains("on host pinky"),
        "the result names the host it came from: {text:?}"
    );
    assert!(
        !text.trim_end().ends_with("(lines 1-200):\n"),
        "a real remote file carries content: {text:?}"
    );
    let hostname = extracted.trim().to_string();
    assert!(
        !hostname.is_empty(),
        "/etc/hostname on pinky is non-empty: {extracted:?}"
    );
    println!("PASTE MATCH >>>\nread_file_on_pinky hostname={hostname:?}\n<<<");

    let _ = crate::daemon::executor::knowledge::close_shell_with(
        &reg,
        crate::shell::registry_lookup(&reg, &owner, |id| id.to_string())
            .unwrap_or_default()
            .as_str(),
        &owner,
        std::time::Duration::from_millis(3000),
    )
    .await;
    let cp = crate::config::ssh_dir();
    let _ = std::process::Command::new("ssh")
        .args([
            "-O",
            "exit",
            "-o",
            &format!("ControlPath={}/%C", cp.display()),
            "pinky",
        ])
        .status();
    let _ = (_home, dir);
}

// ── M36 phase-20a: the daemon's own config.toml is the admitted file ──────

/// A test `HOME` with the config seeded and a secret in it: the shape the
/// masked read test drives.
fn config_read_test_home() -> (crate::TestHomeGuard, tempfile::TempDir) {
    let (guard, dir) = crate::test_home();
    std::fs::write(
        dir.path().join(".daemoneye/etc/config.toml"),
        "[models.default]\nprovider = \"anthropic\"\napi_key = \"sk-ant-secret-value-0001\"\n\
         model = \"claude\"\n\n[hosts.web01]\nssh = \"matt@web01.lan\"\npassword = \"hunter2\"\n",
    )
    .unwrap();
    (guard, dir)
}

/// The config's contents come back through the same masking every read
/// gets: the api_key value and the host's password never appear.
#[tokio::test]
async fn read_file_admits_the_config_with_secrets_masked() {
    let (_home, dir) = config_read_test_home();
    let cfg = dir.path().join(".daemoneye/etc/config.toml");
    let result = super::run_read_file(&reg(), cfg.to_str().unwrap(), None, None, None, None)
        .await
        .unwrap();
    let ToolCallOutcome::Result(s) = result else {
        panic!()
    };
    assert!(
        s.contains("provider = \"anthropic\""),
        "the admitted file's non-secret content is visible: {s:?}"
    );
    assert!(
        !s.contains("sk-ant-secret-value-0001"),
        "the api_key value must never appear: {s:?}"
    );
    assert!(
        !s.contains("hunter2"),
        "the host password must never appear: {s:?}"
    );
    assert!(
        s.contains("<REDACTED>"),
        "the secret value is masked in place: {s:?}"
    );
}

/// `read_file` reads a role file: `etc/prompts/sre.md` and the legacy
/// `etc/prompts/sre.toml` both come back as text, not a refusal.
#[tokio::test]
async fn read_file_reads_a_role_file() {
    let (_home, dir) = crate::test_home();
    let prompts = dir.path().join(".daemoneye/etc/prompts");
    std::fs::create_dir_all(&prompts).unwrap();
    for (name, text) in [
        ("sre.md", "# The SRE role\nkeep the pager quiet\n"),
        ("sre.toml", "an old prompt file\n"),
    ] {
        let path = prompts.join(name);
        std::fs::write(&path, text).unwrap();
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!("expected a Result")
        };
        let expected = if name.ends_with(".md") {
            "keep the pager quiet"
        } else {
            "an old prompt file"
        };
        assert!(s.contains(expected), "{name} reads back as text: {s:?}");
        assert!(!s.contains("credential"), "{name} is not refused: {s:?}");
    }
}

#[test]
fn read_text_capped_refuses_a_fifo_at_once() {
    let tmp = TmpHome::new();
    let fifo = tmp.0.join("pipe");
    let status = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .expect("mkfifo runs");
    assert!(status.success(), "mkfifo failed: {status}");
    let started = std::time::Instant::now();
    let err = super::read_text_capped(&fifo).expect_err("a FIFO must be refused");
    assert!(err.contains("not a regular file"), "got: {err}");
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "a FIFO must be refused at once, not opened"
    );
}

#[test]
fn read_text_capped_takes_exactly_the_cap() {
    let tmp = TmpHome::new();
    let at_cap = tmp.0.join("at-cap.bin");
    std::fs::write(&at_cap, vec![b'x'; super::READ_BYTE_CAP]).unwrap();
    let ok = super::read_text_capped(&at_cap);
    assert!(
        ok.is_ok(),
        "a file of exactly the cap must read: {:?}",
        ok.err()
    );
    let over = tmp.0.join("over-cap.bin");
    let mut bytes = vec![b'x'; super::READ_BYTE_CAP];
    bytes.push(b'y');
    std::fs::write(&over, &bytes).unwrap();
    let err = super::read_text_capped(&over).expect_err("cap + 1 must be refused");
    assert!(
        err.contains("8388608") && err.contains("run_terminal_command"),
        "the refusal must name the cap and the remedy: {err}"
    );
}

#[cfg(test)]
fn reg() -> crate::shell::ShellRegistry {
    crate::shell::registry().clone()
}

/// M46 08d: every file under `etc/secrets/` is refused, directly and
/// through a symlink, and the refusal never carries the content.
#[tokio::test]
async fn read_file_refuses_the_secrets_directory() {
    let (_guard, dir) = crate::test_home();
    let secrets = dir.path().join(".daemoneye/etc/secrets");
    std::fs::create_dir_all(&secrets).unwrap();
    let file = secrets.join("models.default.api_key");
    std::fs::write(&file, "sk-stored-secret-08d").unwrap();
    let link = dir.path().join("innocent.txt");
    std::os::unix::fs::symlink(&file, &link).unwrap();
    for path in [&file, &link] {
        let result = super::run_read_file(&reg(), path.to_str().unwrap(), None, None, None, None)
            .await
            .unwrap();
        let ToolCallOutcome::Result(s) = result else {
            panic!("expected a Result")
        };
        assert!(s.contains("etc/secrets/"), "{s}");
        assert!(!s.contains("sk-stored-secret-08d"), "the refusal leaks");
    }
}
