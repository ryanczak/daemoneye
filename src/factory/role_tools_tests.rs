use std::time::{Duration, Instant};

use crate::ai::{CallKind, FileCall, PendingCall};
use crate::factory::role_loop::RoleTools;
use crate::factory::role_tools::{CommandPlace, EditScope, HostTools};

const KEY: &str = "sk-ant-api03-AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

fn path_env() -> Vec<(String, String)> {
    vec![(
        "PATH".to_string(),
        std::env::var("PATH").unwrap_or_default(),
    )]
}

fn base_env_with(secret: &str) -> Vec<(String, String)> {
    let mut env = path_env();
    env.push(("SECRET_X".to_string(), secret.to_string()));
    env
}

struct Fixture {
    _dir: tempfile::TempDir,
    tools: HostTools,
    root: std::path::PathBuf,
    home: std::path::PathBuf,
}

fn fixture_with_docs(scope: Option<EditScope>) -> Fixture {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("checkout");
    std::fs::create_dir(&root).expect("mkdir checkout");
    std::fs::write(root.join("src.txt"), "one\ntwo\nthree\nfour\nfive\n").expect("seed file");
    std::fs::create_dir_all(root.join("docs/dev")).expect("docs dir");
    std::fs::create_dir_all(root.join("docs/devx")).expect("docsx dir");
    std::fs::create_dir_all(root.join("src")).expect("src dir");
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("main.rs");
    let home = dir.path().join("home");
    std::fs::create_dir(&home).expect("mkdir home");
    let tools = HostTools::new(root.clone(), home.clone(), scope, path_env());
    Fixture {
        _dir: dir,
        tools,
        root,
        home,
    }
}

fn fixture() -> Fixture {
    fixture_with_docs(Some(EditScope {
        root: "docs/dev".to_string(),
        protected: vec!["docs/dev/STANDARDS.md".to_string()],
    }))
}

fn read_call(path: &str) -> PendingCall {
    PendingCall {
        id: "c".to_string(),
        thought_signature: None,
        kind: CallKind::File(FileCall::ReadFile {
            path: path.to_string(),
            offset: None,
            limit: None,
            pattern: None,
            host: None,
        }),
    }
}

fn read_call_full(
    path: &str,
    offset: Option<u64>,
    limit: Option<u64>,
    pattern: Option<&str>,
    host: Option<&str>,
) -> PendingCall {
    PendingCall {
        id: "c".to_string(),
        thought_signature: None,
        kind: CallKind::File(FileCall::ReadFile {
            path: path.to_string(),
            offset,
            limit,
            pattern: pattern.map(|p| p.to_string()),
            host: host.map(|h| h.to_string()),
        }),
    }
}

fn edit_call(
    path: &str,
    operation: &str,
    old_string: Option<&str>,
    new_string: Option<&str>,
    content: Option<&str>,
    dest_path: Option<&str>,
    sudo: Option<bool>,
) -> PendingCall {
    PendingCall {
        id: "c".to_string(),
        thought_signature: None,
        kind: CallKind::File(FileCall::EditFile {
            path: path.to_string(),
            operation: operation.to_string(),
            old_string: old_string.map(|s| s.to_string()),
            new_string: new_string.map(|s| s.to_string()),
            content: content.map(|s| s.to_string()),
            dest_path: dest_path.map(|s| s.to_string()),
            host: None,
            sudo,
        }),
    }
}

fn cmd_call(
    cmd: &str,
    host: Option<&str>,
    shell: Option<&str>,
    timeout_secs: Option<u64>,
) -> PendingCall {
    PendingCall {
        id: "c".to_string(),
        thought_signature: None,
        kind: CallKind::Foreground {
            cmd: cmd.to_string(),
            shell: shell.map(|s| s.to_string()),
            host: host.map(|h| h.to_string()),
            timeout_secs,
            interactive: false,
        },
    }
}

#[tokio::test]
async fn read_file_stays_in_the_checkout() {
    let f = fixture();
    let relative = f.tools.run(&read_call("src.txt")).await;
    assert!(
        relative.contains("one") && relative.contains("lines 1-5 of 5"),
        "relative read: {relative}"
    );
    let absolute_path = f.root.join("src.txt");
    let absolute = f
        .tools
        .run(&read_call(&absolute_path.to_string_lossy()))
        .await;
    assert!(
        absolute.contains("one") && absolute.contains("lines 1-5 of 5"),
        "absolute read: {absolute}"
    );
    let outside = tempfile::tempdir().expect("tempdir");
    let outside_file = outside.path().join("secret.txt");
    std::fs::write(&outside_file, "OUTSIDE_TEXT").expect("write outside");
    for path in ["../x", "/etc/hostname"] {
        let result = f.tools.run(&read_call(path)).await;
        assert!(result.starts_with("Error:"), "{path}: {result}");
        assert!(!result.contains("OUTSIDE_TEXT"), "{path}: {result}");
    }
    let link = f.root.join("leak.txt");
    std::os::unix::fs::symlink(&outside_file, &link).expect("symlink");
    let result = f.tools.run(&read_call("leak.txt")).await;
    assert!(result.starts_with("Error:"), "symlinked read: {result}");
    assert!(!result.contains("OUTSIDE_TEXT"), "symlinked read: {result}");
    let result = f.tools.run(&read_call("docs/dev")).await;
    assert!(
        result.starts_with("Error:") && result.contains("not a regular file"),
        "directory read: {result}"
    );
}

#[tokio::test]
async fn read_file_pages_and_filters() {
    let f = fixture();
    let paged = f
        .tools
        .run(&read_call_full("src.txt", Some(3), Some(2), None, None))
        .await;
    assert!(
        paged.contains("three") && paged.contains("four") && paged.contains("of 5"),
        "paged read: {paged}"
    );
    assert!(!paged.contains("one\n"), "paged read: {paged}");
    let filtered = f
        .tools
        .run(&read_call_full("src.txt", None, None, Some("t.?o"), None))
        .await;
    assert!(filtered.contains("two"), "filtered read: {filtered}");
    assert!(
        !filtered.contains("three") && !filtered.contains("one"),
        "only the matching lines are kept: {filtered}"
    );
    let bad = f
        .tools
        .run(&read_call_full("src.txt", None, None, Some("("), None))
        .await;
    assert!(bad.starts_with("Error:"), "invalid regex: {bad}");
}

#[tokio::test]
async fn edit_file_writes_only_the_docs() {
    let f = fixture();
    let created = f
        .tools
        .run(&edit_call(
            "docs/dev/new.md",
            "create",
            None,
            None,
            Some("# new"),
            None,
            None,
        ))
        .await;
    assert!(created.contains("Created"), "{created}");
    assert_eq!(
        std::fs::read_to_string(f.root.join("docs/dev/new.md")).expect("new.md"),
        "# new"
    );
    let edited = f
        .tools
        .run(&edit_call(
            "docs/dev/new.md",
            "edit",
            Some("# new"),
            Some("# newer"),
            None,
            None,
            None,
        ))
        .await;
    assert!(edited.contains("Edited"), "{edited}");
    assert_eq!(
        std::fs::read_to_string(f.root.join("docs/dev/new.md")).expect("new.md"),
        "# newer"
    );
    let copied = f
        .tools
        .run(&edit_call(
            "docs/dev/new.md",
            "copy",
            None,
            None,
            None,
            Some("docs/dev/copy.md"),
            None,
        ))
        .await;
    assert!(copied.contains("Copied"), "{copied}");
    assert_eq!(
        std::fs::read_to_string(f.root.join("docs/dev/copy.md")).expect("copy.md"),
        "# newer"
    );
    let deleted = f
        .tools
        .run(&edit_call(
            "docs/dev/copy.md",
            "delete",
            None,
            None,
            None,
            None,
            None,
        ))
        .await;
    assert!(deleted.contains("Deleted"), "{deleted}");
    assert!(!f.root.join("docs/dev/copy.md").exists());

    std::fs::write(f.root.join("src/main.rs"), "fn main() {}\n").expect("reset main.rs");
    for path in [
        "src/main.rs",
        "docs/devx/a.md",
        "docs/dev/STANDARDS.md",
        "docs/dev/../../x",
    ] {
        let result = f
            .tools
            .run(&edit_call(
                path,
                "create",
                None,
                None,
                Some("should not land"),
                None,
                None,
            ))
            .await;
        assert!(result.starts_with("Error:"), "{path}: {result}");
    }
    assert_eq!(
        std::fs::read_to_string(f.root.join("src/main.rs")).expect("main.rs"),
        "fn main() {}\n",
        "src/main.rs unchanged"
    );
    assert!(
        !f.root.join("docs/devx/a.md").exists(),
        "docs/devx stayed empty"
    );
    assert!(
        std::fs::read_to_string(f.root.join("docs/dev/STANDARDS.md"))
            .map(|s| s.is_empty() || !s.contains("should not land"))
            .unwrap_or(true),
        "the protected file is unchanged"
    );
    assert!(!f.root.join("x").exists(), "docs/dev/../.. stayed empty");

    let target = f.root.join("docs/dev/target-dir");
    std::fs::create_dir_all(&target).expect("target dir");
    let link = f.root.join("docs/dev/linked");
    std::os::unix::fs::symlink(&target, &link).expect("symlink");
    let result = f
        .tools
        .run(&edit_call(
            "docs/dev/linked/through.md",
            "create",
            None,
            None,
            Some("should not land"),
            None,
            None,
        ))
        .await;
    assert!(result.starts_with("Error:"), "symlinked write: {result}");
    assert!(
        std::fs::read_dir(&target).expect("target dir").count() == 0,
        "the symlink's target directory stays empty"
    );

    let bare = fixture_with_docs(None);
    let result = bare
        .tools
        .run(&edit_call(
            "docs/dev/new.md",
            "create",
            None,
            None,
            Some("# nope"),
            None,
            None,
        ))
        .await;
    assert!(result.starts_with("Error:"), "docs: None write: {result}");
    assert!(!bare.root.join("docs/dev/new.md").exists());
}

#[tokio::test]
async fn edit_needs_exactly_one_match() {
    let f = fixture();
    std::fs::write(f.root.join("docs/dev/file.md"), "aa\nbb\n").expect("file.md");
    let none = f
        .tools
        .run(&edit_call(
            "docs/dev/file.md",
            "edit",
            Some("zz"),
            Some("q"),
            None,
            None,
            None,
        ))
        .await;
    assert!(
        none.starts_with("Error:") && none.contains("not found"),
        "{none}"
    );
    let two = f
        .tools
        .run(&edit_call(
            "docs/dev/file.md",
            "edit",
            Some("a"),
            Some("q"),
            None,
            None,
            None,
        ))
        .await;
    assert!(two.starts_with("Error:") && two.contains('2'), "{two}");
    let empty = f
        .tools
        .run(&edit_call(
            "docs/dev/file.md",
            "edit",
            Some(""),
            Some("q"),
            None,
            None,
            None,
        ))
        .await;
    assert!(empty.starts_with("Error:"), "{empty}");
    assert_eq!(
        std::fs::read_to_string(f.root.join("docs/dev/file.md")).expect("file.md"),
        "aa\nbb\n",
        "the file is unchanged"
    );
}

#[tokio::test]
async fn a_command_runs_in_the_checkout_with_a_throwaway_home() {
    let f = fixture();
    let tools = HostTools::new(
        f.root.clone(),
        f.home.clone(),
        Some(EditScope {
            root: "docs/dev".to_string(),
            protected: vec![],
        }),
        base_env_with("s3cret"),
    );
    let result = tools
        .run(&cmd_call(
            "pwd; echo \"$HOME\"; echo \"[$SECRET_X]\"; echo \"$GIT_SSH_COMMAND\"",
            None,
            None,
            None,
        ))
        .await;
    let canon = std::fs::canonicalize(&f.root).expect("canonical root");
    assert!(
        result.starts_with("exit 0\n"),
        "the first line is the exit: {result}"
    );
    assert!(
        result.contains(canon.to_string_lossy().as_ref()),
        "{result}"
    );
    let home = std::fs::canonicalize(&f.home).expect("canonical home");
    assert!(result.contains(home.to_string_lossy().as_ref()), "{result}");
    assert!(result.contains("\n[]"), "SECRET_X absent: {result}");
    assert!(
        result.contains("\nfalse"),
        "GIT_SSH_COMMAND=false: {result}"
    );
    assert!(!result.contains("s3cret"), "the secret is masked: {result}");
}

#[tokio::test]
async fn a_command_reports_its_exit_and_both_streams() {
    let f = fixture();
    let result = f
        .tools
        .run(&cmd_call(
            "echo out; echo err >&2; exit 3",
            None,
            None,
            None,
        ))
        .await;
    assert!(
        result.starts_with("exit 3\n"),
        "the first line is the exit code: {result}"
    );
    let body = result.trim_start_matches("exit 3\n");
    assert!(body.contains("out") && body.contains("err"), "{result}");
    let out_pos = body.find("out").expect("out present");
    let err_pos = body.find("err").expect("err present");
    assert!(out_pos < err_pos, "stdout before stderr: {result}");
}

#[tokio::test]
async fn a_timed_out_command_keeps_its_output() {
    let f = fixture();
    let start = Instant::now();
    let result = f
        .tools
        .run(&cmd_call("echo early; sleep 60", None, None, Some(1)))
        .await;
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "returned in {:?}",
        start.elapsed()
    );
    assert!(result.contains("timed out after 1 s"), "{result}");
    assert!(result.contains("early\n[Its limit ended it."), "{result}");
    assert!(!result.contains("is lost"), "{result}");
    let quick = f.tools.run(&cmd_call("echo early", None, None, None)).await;
    assert!(!quick.contains("limit"), "{quick}");
    let piped = "(echo early; sleep 60) | tail -5";
    let result = f.tools.run(&cmd_call(piped, None, None, Some(1))).await;
    assert!(!result.contains("early"), "{result}");
    assert!(result.contains("is lost: `tail`"), "{result}");
}

#[tokio::test]
async fn nothing_outlives_a_command() {
    let f = fixture();
    let start = Instant::now();
    let result = f
        .tools
        .run(&cmd_call("sleep 300 & echo $!", None, None, None))
        .await;
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "returned in {:?}",
        start.elapsed()
    );
    let pid = result
        .lines()
        .find(|l| l.chars().all(|c| c.is_ascii_digit()) && !l.is_empty())
        .expect("a pid in the output")
        .trim()
        .to_string();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok();
        let alive = stat.is_some_and(|s| {
            matches!(
                s.rsplit(')').next().unwrap_or("").split_whitespace().next(),
                Some("S") | Some("R") | Some("T") | Some("D")
            )
        });
        if !alive {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the background pid {pid} is still running: {:?}",
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[tokio::test]
async fn long_output_keeps_its_head_and_tail() {
    let f = fixture();
    let result = f
        .tools
        .run(&cmd_call(
            "echo FIRST_MARKER; seq 1 40000; echo LAST_MARKER",
            None,
            None,
            None,
        ))
        .await;
    assert!(
        result.len() < 70_000,
        "the result is under 70,000 bytes: {}",
        result.len()
    );
    assert!(
        result.contains("FIRST_MARKER"),
        "{first}",
        first = &result[..200.min(result.len())]
    );
    assert!(result.contains("LAST_MARKER"), "{result}");
    assert!(result.contains("bytes not shown"), "{result}");
}

#[tokio::test]
async fn results_are_masked() {
    let f = fixture();
    std::fs::write(f.root.join("docs/dev/key.md"), KEY).expect("key.md");
    let read = f.tools.run(&read_call("docs/dev/key.md")).await;
    assert!(!read.contains(KEY), "the file result is masked: {read}");
    let command = f
        .tools
        .run(&cmd_call(&format!("echo {KEY}"), None, None, None))
        .await;
    assert!(
        !command.contains(KEY),
        "the command result is masked: {command}"
    );
}

#[tokio::test]
async fn a_call_aimed_elsewhere_is_refused() {
    let f = fixture();
    let refused_cmd = f
        .tools
        .run(&cmd_call("touch refused.txt", Some("web01"), None, None))
        .await;
    assert!(refused_cmd.starts_with("Error:"), "{refused_cmd}");
    assert!(!f.root.join("refused.txt").exists());
    let shell = f.tools.run(&cmd_call("true", None, Some("s3"), None)).await;
    assert!(shell.starts_with("Error:"), "{shell}");
    let refused_read = f
        .tools
        .run(&read_call_full("src.txt", None, None, None, Some("web01")))
        .await;
    assert!(refused_read.starts_with("Error:"), "{refused_read}");
    let sudo_edit = f
        .tools
        .run(&edit_call(
            "docs/dev/new.md",
            "create",
            None,
            None,
            Some("x"),
            None,
            Some(true),
        ))
        .await;
    assert!(sudo_edit.starts_with("Error:"), "{sudo_edit}");
}

#[tokio::test]
async fn a_background_writer_stops_at_the_output_limit() {
    let f = fixture();
    let start = Instant::now();
    let result = f
        .tools
        .run(&cmd_call(
            "(yes | head -c 400000000) & sleep 0.005",
            None,
            None,
            None,
        ))
        .await;
    assert!(
        start.elapsed() < Duration::from_secs(20),
        "returned in {:?}",
        start.elapsed()
    );
    if let Some(note) = result.split("[… ").nth(1) {
        let hidden: u64 = note
            .split(' ')
            .next()
            .and_then(|n| n.parse().ok())
            .expect("a hidden byte count");
        assert!(hidden < 200_000_000, "{hidden} bytes were written");
    }
    let left = std::fs::read_dir(&f.home).expect("home").count();
    assert_eq!(left, 0, "the output file is removed");
}

#[tokio::test]
async fn edit_never_damages_a_file() {
    let f = fixture();
    let path = f.root.join("docs/dev/a.md");
    let edit = |new: Option<&str>| {
        edit_call(
            "docs/dev/a.md",
            "edit",
            Some("DROP "),
            new,
            None,
            None,
            None,
        )
    };
    std::fs::write(&path, "keep DROP keep").expect("a.md");
    let missing = f.tools.run(&edit(None)).await;
    assert!(
        missing.starts_with("Error:") && missing.contains("new_string"),
        "{missing}"
    );
    assert_eq!(std::fs::read(&path).expect("a.md"), b"keep DROP keep");
    let empty = f.tools.run(&edit(Some(""))).await;
    assert!(empty.starts_with("Edited"), "{empty}");
    assert_eq!(std::fs::read(&path).expect("a.md"), b"keep keep");
    let latin1 = b"caf\xe9 DROP keep";
    std::fs::write(&path, latin1).expect("a.md");
    let refused = f.tools.run(&edit(Some("new "))).await;
    assert!(
        refused.starts_with("Error:") && refused.contains("UTF-8"),
        "{refused}"
    );
    assert_eq!(std::fs::read(&path).expect("a.md"), latin1);
}

#[tokio::test]
async fn edit_file_takes_a_symlinked_checkout() {
    let dir = tempfile::tempdir().expect("tempdir");
    let base = std::fs::canonicalize(dir.path()).expect("canonical tempdir");
    // The checkout sits below a `.daemoneye` directory, and a link leads to it.
    let real = base.join(".daemoneye/checkout");
    let link = base.join("link");
    let outside = base.join("outside");
    let home = base.join("home");
    for d in [&real.join("docs/dev"), &outside, &home] {
        std::fs::create_dir_all(d).expect("mkdir");
    }
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    std::os::unix::fs::symlink(&outside, real.join("docs/dev/out")).expect("symlink");
    std::fs::write(real.join("docs/dev/STANDARDS.md"), "rules").expect("protected");
    let forms = |name: &str| {
        let rel = format!("docs/dev/{name}");
        [
            rel.clone(),
            link.join(&rel).to_string_lossy().into_owned(),
            real.join(&rel).to_string_lossy().into_owned(),
        ]
    };
    for root in [&link, &real] {
        let docs = EditScope {
            root: "docs/dev".to_string(),
            protected: vec!["docs/dev/STANDARDS.md".to_string()],
        };
        let tools = HostTools::new(root.clone(), home.clone(), Some(docs), path_env());
        let create = |path: &str| edit_call(path, "create", None, None, Some("new"), None, None);
        for (i, path) in forms("n.md").iter().enumerate() {
            // The link's own path is outside a checkout given in its real form.
            if root == &real && i == 1 {
                continue;
            }
            let created = tools.run(&create(path)).await;
            assert_eq!(created, "Created docs/dev/n.md.", "{path}");
            std::fs::remove_file(real.join("docs/dev/n.md")).expect("n.md was created");
        }
        for path in forms("STANDARDS.md") {
            let edit = edit_call(&path, "edit", Some("rules"), Some("x"), None, None, None);
            let refused = tools.run(&edit).await;
            assert!(refused.starts_with("Error:"), "{path}: {refused}");
            let kept = std::fs::read_to_string(real.join("docs/dev/STANDARDS.md"));
            assert_eq!(kept.expect("protected"), "rules", "{path}");
        }
        let git = tools.run(&create("docs/dev/.git/x")).await;
        assert!(git.starts_with("Error:"), "{git}");
        assert!(!real.join("docs/dev/.git").exists());
        let through = tools.run(&create("docs/dev/out/x")).await;
        assert!(through.contains("symlink"), "{through}");
        assert!(
            !through.contains(&*base.to_string_lossy()),
            "the refusal names a relative path: {through}"
        );
        assert_eq!(std::fs::read_dir(&outside).expect("outside").count(), 0);
    }
}

#[tokio::test]
async fn a_secret_across_the_cut_is_masked() {
    let f = fixture();
    let key_block = format!(
        "-----BEGIN RSA PRIVATE KEY-----\n{}-----END RSA PRIVATE KEY-----\n",
        format!("{}\n", "Q".repeat(64)).repeat(40)
    );
    // The middle is short enough to be read whole, then too long for that.
    for middle in [100_000, 1_000_000] {
        for (secret, tail) in [(KEY, 44_980), (key_block.as_str(), 44_000)] {
            let text = format!(
                "FIRST {} {secret} {} {secret} {} LAST",
                "h".repeat(14_970),
                "m".repeat(middle),
                "t".repeat(tail)
            );
            std::fs::write(f.root.join("long.txt"), text).expect("long.txt");
            let result = f
                .tools
                .run(&cmd_call("cat long.txt", None, None, None))
                .await;
            assert!(result.starts_with("exit 0\nFIRST"), "the head is kept");
            assert!(result.ends_with("LAST"), "the tail is kept");
            assert!(result.contains("bytes not shown"));
            assert!(
                !result.contains("AAAAAAAA") && !result.contains("QQQQQQQQ"),
                "part of a secret is shown (middle {middle}, tail {tail})"
            );
        }
    }
}

#[tokio::test]
async fn file_operations_open_only_regular_files() {
    let f = fixture();
    let docs = f.root.join("docs/dev");
    let made = std::process::Command::new("mkfifo")
        .arg(docs.join("pipe"))
        .status()
        .expect("mkfifo");
    assert!(made.success());
    // A writer comes after 3 s, so a tree that opens the pipe fails, not hangs.
    let pipe = docs.join("pipe");
    let writer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let _ = std::process::Command::new("timeout")
            .args(["2", "bash", "-c", "echo a > \"$0\""])
            .arg(&pipe)
            .status();
    });
    let call = edit_call(
        "docs/dev/pipe",
        "edit",
        Some("a"),
        Some("b"),
        None,
        None,
        None,
    );
    let start = Instant::now();
    let piped = f.tools.run(&call).await;
    let took = start.elapsed();
    writer.join().expect("writer");
    assert!(took < Duration::from_secs(2), "blocked for {took:?}");
    assert!(piped.contains("not a regular file"), "{piped}");

    let big = std::fs::File::create(f.root.join("big")).expect("big");
    big.set_len(8 * 1024 * 1024 + 1).expect("set_len");
    let copy = edit_call("big", "copy", None, None, None, Some("docs/dev/big"), None);
    let copied = f.tools.run(&copy).await;
    assert!(copied.contains("8 MiB"), "{copied}");
    assert!(!docs.join("big").exists());

    let outside = tempfile::tempdir().expect("tempdir");
    let target = outside.path().join("target");
    std::os::unix::fs::symlink(&target, docs.join(".a.md.de_tmp")).expect("symlink");
    std::fs::write(docs.join("a.md"), "old").expect("a.md");
    let call = edit_call(
        "docs/dev/a.md",
        "edit",
        Some("old"),
        Some("new"),
        None,
        None,
        None,
    );
    let edited = f.tools.run(&call).await;
    assert!(edited.starts_with("Edited"), "{edited}");
    assert!(
        !target.exists(),
        "the edit was written outside the checkout"
    );
    let meta = std::fs::symlink_metadata(docs.join("a.md")).expect("a.md");
    assert!(meta.is_file(), "a.md is still a regular file");
    assert_eq!(std::fs::read(docs.join("a.md")).expect("a.md"), b"new");
}

#[tokio::test]
async fn a_dropped_command_ends_at_once() {
    let f = fixture();
    let pid_file = f.home.join("dropped.pid");
    let call = cmd_call(
        "sleep 300 & echo $! > $HOME/dropped.pid; sleep 300",
        None,
        None,
        None,
    );
    // Boxed, so that `drop` drops the future itself. `tokio::pin!` would leave
    // a reference here, and dropping that ends nothing.
    let mut fut = Box::pin(f.tools.run(&call));
    let mut pid = String::new();
    for _ in 0..500 {
        let polled = tokio::time::timeout(Duration::from_millis(10), fut.as_mut()).await;
        assert!(polled.is_err(), "the command ended by itself: {polled:?}");
        pid = std::fs::read_to_string(&pid_file)
            .unwrap_or_default()
            .trim()
            .to_string();
        if !pid.is_empty() {
            break;
        }
    }
    assert!(!pid.is_empty(), "the background pid was written");
    let start = Instant::now();
    drop(fut);
    let drop_took = start.elapsed();
    assert!(
        drop_took < Duration::from_millis(300),
        "the drop took {drop_took:?}"
    );
    // The pid is gone, or it is a zombie: killed, not yet reaped, so it
    // cannot outlive the call. Its state is the third field of
    // /proc/<pid>/stat, after the `)` that closes the command name.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok();
        let running = stat.is_some_and(|s| {
            matches!(
                s.rsplit(')').next().unwrap_or("").split_whitespace().next(),
                Some("S") | Some("R") | Some("T") | Some("D")
            )
        });
        if !running {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "pid {pid} is still running after the drop: {:?}",
            std::fs::read_to_string(format!("/proc/{pid}/stat"))
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let left: Vec<_> = std::fs::read_dir(&f.home)
        .expect("home listed")
        .filter_map(|e| e.ok())
        .filter(|e| e.file_name().to_string_lossy().starts_with("cmd-"))
        .collect();
    assert!(left.is_empty(), "an output file is left: {left:?}");
}

#[tokio::test]
async fn deleting_the_output_file_keeps_the_limit() {
    let f = fixture();
    let start = Instant::now();
    let result = f
        .tools
        .run(&cmd_call(
            "rm -f \"$HOME\"/cmd-*; yes",
            None,
            None,
            Some(60),
        ))
        .await;
    assert!(
        start.elapsed() < Duration::from_secs(30),
        "took {:?}",
        start.elapsed()
    );
    assert!(
        result.contains("over 64 MiB"),
        "the limit ends the command: {result}"
    );
}

#[tokio::test]
async fn a_role_command_gets_no_registry_login() {
    let person = tempfile::tempdir().expect("person's home");
    let root = person.path().join("src/run");
    std::fs::create_dir_all(&root).expect("checkout");
    std::fs::create_dir(person.path().join(".cargo")).expect(".cargo");
    std::fs::write(
        person.path().join(".cargo/config.toml"),
        "[registries.mine]\ntoken = \"T\"\n",
    )
    .expect("config.toml");
    // Outside the person's home, so only the checkout leads to the config.
    let home = tempfile::tempdir().expect("step home");
    let tools = HostTools::new(root, home.path().to_path_buf(), None, path_env());
    // The command judges the variable: a printed token line would be masked.
    let result = tools
        .run(&cmd_call(
            "test -z \"${CARGO_REGISTRIES_MINE_TOKEN-unset}\" && echo it-is-empty",
            None,
            None,
            None,
        ))
        .await;
    assert!(
        result.contains("it-is-empty"),
        "the command's registry token is set empty: {result}"
    );
}

/// A place that gives one answer and keeps what it was asked.
struct Elsewhere(
    Result<(Option<i32>, String), String>,
    std::sync::Mutex<Vec<(String, Duration)>>,
);

#[async_trait::async_trait]
impl CommandPlace for Elsewhere {
    async fn run(&self, command: &str, limit: Duration) -> Result<(Option<i32>, String), String> {
        let mut asked = self.1.lock().expect("asked");
        asked.push((command.to_string(), limit));
        self.0.clone()
    }
}

#[tokio::test]
async fn a_command_elsewhere_reads_as_one_here() {
    let long = format!("{KEY}\n{}", "x".repeat(70_000));
    for (answer, first, last) in [
        (Ok((Some(3), "out\n".to_string())), "exit 3\nout\n", "out\n"),
        (
            Ok((None, "begun\n".into())),
            "timed out after 9 s\nbegun\n",
            "that ends.]",
        ),
        (Ok((Some(0), long)), "exit 0\n<REDACTED>\nxx", "xx"),
        (
            Err("the place is gone".into()),
            "Error: the place is gone",
            "gone",
        ),
    ] {
        let mut f = fixture();
        let place = std::sync::Arc::new(Elsewhere(answer, Default::default()));
        f.tools = f.tools.with_commands_in(place.clone());
        let result = f
            .tools
            .run(&cmd_call("touch here", None, None, Some(9)))
            .await;
        assert!(
            result.starts_with(first),
            "{}",
            &result[..result.len().min(200)]
        );
        assert!(result.ends_with(last));
        assert!(result.len() < 61_000, "{}", result.len());
        assert!(!f.root.join("here").exists());
        let asked = place.1.lock().expect("asked");
        assert_eq!(*asked, [("touch here".to_string(), Duration::from_secs(9))]);
        assert_eq!(std::fs::read_dir(&f.home).expect("home").count(), 0);
    }
    let f = fixture();
    let place = std::sync::Arc::new(Elsewhere(Err(String::new()), Default::default()));
    let tools = f.tools.with_commands_in(place.clone());
    let refused = tools.run(&cmd_call("true", None, Some("web"), None)).await;
    assert!(refused.starts_with("Error"), "{refused}");
    assert!(place.1.lock().expect("asked").is_empty());
}
