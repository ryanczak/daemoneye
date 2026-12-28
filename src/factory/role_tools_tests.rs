use std::time::{Duration, Instant};

use crate::ai::{CallKind, FileCall, PendingCall};
use crate::factory::role_loop::RoleTools;
use crate::factory::role_tools::{DocsScope, HostTools};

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

fn fixture_with_docs(docs: Option<DocsScope>) -> Fixture {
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
    let tools = HostTools::new(root.clone(), home.clone(), docs, path_env());
    Fixture {
        _dir: dir,
        tools,
        root,
        home,
    }
}

fn fixture() -> Fixture {
    fixture_with_docs(Some(DocsScope {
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
        Some(DocsScope {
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
    assert!(result.contains("early"), "{result}");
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
    let filler = "x".repeat(10);
    let result = f
        .tools
        .run(&cmd_call(
            "echo FIRST_MARKER; for i in $(seq 1 20000); do echo $(printf 'x%.0s' $(seq 1 10)); done; echo LAST_MARKER",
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
    drop(filler);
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
