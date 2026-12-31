use std::collections::VecDeque;
use std::sync::Mutex;

use super::output::{COUNT_LINES, FAILURE, LINE_CHARS, WELL, is_like};
use super::*;
use crate::ai::FileCall;
use crate::config::resolve_factory_repo;

/// The text in a command, the files after it, its exit code and its output.
type Does = (&'static str, &'static str, Option<i32>, String);

/// A checkout whose files are one word, with a shell that says what the test
/// tells it to.
#[derive(Default)]
struct World {
    files: Mutex<String>,
    ran: Mutex<Vec<String>>,
    /// What a command with that text does, once.
    does: Mutex<VecDeque<Does>>,
    /// What `edit_file` leaves the files as.
    edits: Mutex<VecDeque<&'static str>>,
    good: Mutex<Option<String>>,
}

impl World {
    fn at(files: &str) -> World {
        World {
            files: Mutex::new(files.into()),
            ..World::default()
        }
    }

    fn does(&self, what: &'static str, files: &'static str, code: Option<i32>, says: &str) {
        let what = (what, files, code, says.to_string());
        self.does.lock().unwrap().push_back(what);
    }

    /// The names of the checks that ran since the last call.
    fn ran(&self) -> Vec<String> {
        std::mem::take(&mut *self.ran.lock().unwrap())
    }
}

#[async_trait]
impl Shell for World {
    async fn command(&self, command: &str, _: u64) -> Result<Ran, String> {
        let name = command.split("~/checks/").nth(1).unwrap_or("?");
        let name = name.split(".log").next().unwrap_or("?").to_string();
        self.ran.lock().unwrap().push(name);
        let mut does = self.does.lock().unwrap();
        let at = does.iter().position(|(what, ..)| command.contains(what));
        let Some((_, files, code, output)) = at.and_then(|at| does.remove(at)) else {
            return Ok(ran(Some(0), ""));
        };
        if code == Some(-1) {
            return Err("the sandbox is gone".into());
        }
        if !files.is_empty() {
            *self.files.lock().unwrap() = files.into();
        }
        Ok(ran(code, &output))
    }
}

fn ran(code: Option<i32>, output: &str) -> Ran {
    Ran {
        code,
        end: code.map_or("timed out after 1800 s".into(), |c| format!("exit {c}")),
        output: output.into(),
    }
}

#[async_trait]
impl Files for World {
    async fn now(&self) -> Result<String, String> {
        Ok(self.files.lock().unwrap().clone())
    }

    async fn changed(&self, _: &str, to: &str) -> Result<Vec<String>, String> {
        Ok(vec![format!("{to}.rs")])
    }

    async fn first(&self) -> Result<String, String> {
        Ok("begin".into())
    }

    async fn keep(&self, files: &str) -> Result<(), String> {
        *self.good.lock().unwrap() = Some(files.into());
        Ok(())
    }

    async fn kept(&self) -> Result<Option<String>, String> {
        Ok(self.good.lock().unwrap().clone())
    }

    async fn go_back(&self, to: &str) -> Result<(), String> {
        *self.files.lock().unwrap() = to.into();
        Ok(())
    }
}

#[async_trait]
impl RoleTools for World {
    async fn run(&self, _: &PendingCall) -> String {
        if let Some(files) = self.edits.lock().unwrap().pop_front() {
            *self.files.lock().unwrap() = files.into();
        }
        "ok".into()
    }
}

fn call(kind: CallKind) -> PendingCall {
    PendingCall {
        id: "1".into(),
        thought_signature: None,
        kind,
    }
}

fn run_checks(arguments: Value) -> PendingCall {
    call(CallKind::Mcp {
        name: RUN_CHECKS.into(),
        arguments,
    })
}

fn edit() -> PendingCall {
    call(CallKind::File(FileCall::EditFile {
        path: "a.rs".into(),
        operation: "edit".into(),
        old_string: None,
        new_string: None,
        content: None,
        dest_path: None,
        host: None,
        sudo: None,
    }))
}

fn repo(more: &str) -> RepoConfig {
    resolve_factory_repo(&format!("preset = \"rust\"\n{more}")).expect("a config")
}

fn asked_for(repo: &RepoConfig, args: Value) -> Result<Vec<String>, String> {
    asked(repo, &args).map(|checks| checks.into_iter().map(|c| c.command).collect())
}

#[test]
fn a_call_names_the_gates_it_wants() {
    let repo = repo("");
    let all = [
        "cargo fmt --all -- --check",
        "cargo build",
        "cargo clippy --all-targets -- -D warnings",
        "cargo test",
    ];
    for every in [
        json!({}),
        Value::Null,
        json!({"checks": [], "filter": ""}),
        json!({"checks": null, "filter": null}),
    ] {
        assert_eq!(asked_for(&repo, every).unwrap(), all);
    }
    assert_eq!(
        asked_for(&repo, json!({"checks": ["test", "build"]})).unwrap(),
        ["cargo build", "cargo test"],
        "in the order of the gates"
    );
    for one in [
        json!({"filter": "it's"}),
        json!({"checks": ["test"], "filter": "it's"}),
    ] {
        assert_eq!(asked_for(&repo, one).unwrap(), [r"cargo test 'it'\''s'"]);
    }
    for (wrong, says) in [
        (json!({"checks": ["clippy"]}), "unknown check `clippy`"),
        (json!({"checks": ["lint"], "filter": "x"}), "`test` alone"),
        (
            json!({"checks": ["lint", "test"], "filter": "x"}),
            "`test` alone",
        ),
        (json!({"gates": ["lint"]}), "unknown field"),
    ] {
        let said = asked_for(&repo, wrong).unwrap_err();
        assert!(said.contains(says), "{said}");
    }
}

#[test]
fn a_repository_that_names_no_filter_is_told_what_to_do() {
    let own = repo("[gates]\ntest = \"just test\"\n");
    let said = asked_for(&own, json!({"filter": "x"})).unwrap_err();
    assert!(said.contains("run_terminal_command"), "{said}");
}

#[tokio::test]
async fn a_failed_check_is_shown_and_the_ones_after_it_do_not_run() {
    let (world, repo) = (World::at("a"), repo(""));
    world.does("cargo fmt", "", Some(1), "Diff in a.rs");
    world.does("cargo build", "", Some(101), "error: no such thing");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    let said = checks.run(&run_checks(json!({}))).await;
    assert_eq!(
        world.ran(),
        ["format", "build"],
        "a wrong format stops nothing"
    );
    for part in [
        "format (`cargo fmt --all -- --check`): FAILED, exit 1",
        "Diff in a.rs",
        "error: no such thing",
        "lint: not run\ntest: not run",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
}

#[tokio::test]
async fn nothing_runs_twice_on_the_same_files() {
    let (world, repo) = (World::at("a"), repo(""));
    world.does("cargo test", "", Some(1), "it broke");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    let first = checks.run(&run_checks(json!({}))).await;
    assert_eq!(world.ran().len(), 4);
    assert!(!first.contains("Nothing changed"), "{first}");

    let again = checks.run(&run_checks(json!({}))).await;
    assert_eq!(world.ran(), [""; 0]);
    assert!(again.starts_with("Nothing changed since"), "{again}");
    assert!(again.contains("it broke"), "{again}");

    // One test of them is another check.
    let one = checks.run(&run_checks(json!({"filter": "x"}))).await;
    assert_eq!(world.ran(), ["one-test"]);
    assert!(one.contains("passed"), "{one}");

    world.edits.lock().unwrap().push_back("b");
    checks.run(&edit()).await;
    let new = checks.run(&run_checks(json!({"checks": ["test"]}))).await;
    assert_eq!(world.ran(), ["test"]);
    assert!(
        new.contains("passed") && !new.contains("Nothing changed"),
        "{new}"
    );
}

/// A check that writes a lock file saw the files that it left.
#[tokio::test]
async fn a_file_that_a_check_writes_is_no_change() {
    let (world, repo) = (World::at("a"), repo(""));
    world.does("cargo build", "a+lock", Some(0), "");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    let build = json!({"checks": ["build"]});
    checks.run(&run_checks(build.clone())).await;
    checks.run(&run_checks(build)).await;
    assert_eq!(world.ran(), ["build"]);
    checks.run(&edit()).await;
    assert_eq!(checks.after_reply().await, None, "the edit changed nothing");
}

/// What did not run to its end says nothing of the files.
#[tokio::test]
async fn a_check_that_was_ended_runs_again() {
    let (world, repo) = (World::at("a"), repo(""));
    world.does("cargo test", "", None, "");
    world.does(
        "tail -c",
        "",
        Some(0),
        "test slow has been running for over 60 seconds",
    );
    world.does("cargo test", "", Some(-1), "");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    let test = || run_checks(json!({"checks": ["test"]}));
    let ended = checks.run(&test()).await;
    assert!(ended.contains("FAILED, timed out after 1800 s"), "{ended}");
    assert!(
        ended.contains("test slow has been"),
        "its log is read: {ended}"
    );
    assert!(ended.contains("`~/checks/test.log`"), "{ended}");
    let gone = checks.run(&test()).await;
    assert!(
        gone.contains("it did not run: the sandbox is gone"),
        "{gone}"
    );
    let third = checks.run(&test()).await;
    assert!(third.contains("passed"), "{third}");
}

#[tokio::test]
async fn a_changed_file_is_formatted_and_checked_once_for_the_reply() {
    let (world, repo) = (World::at("a"), repo(""));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    assert_eq!(checks.begin().await, None);
    assert_eq!(checks.after_reply().await, None, "no call");
    checks.run(&edit()).await;
    assert_eq!(checks.after_reply().await, None, "a refused edit");
    assert_eq!(world.ran(), [""; 0]);

    world.edits.lock().unwrap().extend(["b", "c"]);
    world.does("cargo fmt --all", "d", Some(0), "");
    world.does("cargo check", "", Some(101), "error[E0425]");
    checks.run(&edit()).await;
    checks.run(&edit()).await;
    let said = checks.after_reply().await.expect("something to say");
    assert_eq!(world.ran(), ["fix", "check"]);
    for part in [
        "[After this reply's changes]",
        "`cargo fmt --all` changed the format of `d.rs`",
        "check (`cargo check --all-targets`): FAILED",
        "error[E0425]",
        "go on with it",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    checks.run(&edit()).await;
    assert_eq!(
        checks.after_reply().await,
        None,
        "what the fix did is known"
    );
}

/// Code that does not parse fails the fix and the check with the same words.
#[tokio::test]
async fn a_failed_fix_is_told_once() {
    for (own, check_fails, told) in [
        ("", true, 1),
        ("", false, 2),
        ("[gates]\ncheck = \"\"\n", false, 2),
    ] {
        let (world, repo) = (World::at("a"), repo(own));
        world.edits.lock().unwrap().push_back("b");
        world.does("cargo fmt", "", Some(1), "expected `}`");
        if check_fails {
            world.does("cargo check", "", Some(1), "expected `}`");
        }
        let checks = WithChecks::new(&repo, &world, &world, &world);
        checks.begin().await;
        checks.run(&edit()).await;
        let said = checks.after_reply().await.expect("something to say");
        assert_eq!(said.matches("expected `}`").count(), 1, "{said}");
        assert_eq!(said.contains("fix ("), told == 2, "{said}");
    }
}

#[tokio::test]
async fn gates_that_passed_on_the_files_stand_for_the_check() {
    let (world, repo) = (World::at("a"), repo(""));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    for (gates, then) in [
        (
            json!({"checks": ["build", "lint"]}),
            vec!["build", "lint", "fix"],
        ),
        (json!({"checks": ["build"]}), vec!["build", "fix", "check"]),
    ] {
        let next = if then.len() == 3 && then[2] == "fix" {
            "b"
        } else {
            "c"
        };
        world.edits.lock().unwrap().push_back(next);
        checks.run(&edit()).await;
        checks.run(&run_checks(gates)).await;
        checks.after_reply().await;
        assert_eq!(world.ran(), then);
    }
}

#[tokio::test]
async fn an_empty_command_turns_it_off() {
    let (world, repo) = (World::at("a"), repo("[gates]\nfix = \"\"\ncheck = \"\"\n"));
    world.edits.lock().unwrap().push_back("b");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    checks.run(&edit()).await;
    assert_eq!(checks.after_reply().await, None);
    assert_eq!(world.ran(), [""; 0]);
}

/// The step's checkout is a new one, and the gates need what the setup makes.
#[tokio::test]
async fn the_setup_runs_first_and_until_it_works() {
    let (world, repo) = (World::at("a"), repo("[gates]\nsetup = [\"npm ci\"]\n"));
    world.does("npm ci", "", Some(1), "no network");
    world.does("npm ci", "", Some(1), "no network yet");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    let said = checks.begin().await.expect("the setup failed");
    assert!(said.contains("no network"), "{said}");
    let build = || run_checks(json!({"checks": ["build"]}));
    let said = checks.run(&build()).await;
    assert!(said.starts_with("No check ran"), "{said}");
    checks.run(&build()).await;
    checks.run(&build()).await;
    assert_eq!(world.ran(), ["setup-1", "setup-1", "setup-1", "build"]);
}

#[test]
fn a_short_output_is_shown_as_it_is() {
    let shown = excerpt("test a ... ok\nerror: b\n");
    assert_eq!(shown.text, "test a ... ok\nerror: b\n");
    assert!(!shown.is_cut);
}

#[test]
fn a_long_output_shows_its_first_failure_and_its_end() {
    let mut out: Vec<String> = Vec::new();
    out.push("   Compiling thiserror v2.0.0".into());
    out.extend((0..200).map(|n| format!("note {n}")));
    out.push("test parse::error_case ... ok".into());
    out.push("test result: ok. 9 passed; 0 failed; 0 ignored".into());
    out.push("test it_breaks ... FAILED".into());
    out.extend((0..300).map(|n| format!("after {n}")));
    out.push(format!("error: {}", "é".repeat(LINE_CHARS)));
    let shown = excerpt(&out.join("\n"));
    assert!(shown.is_cut);
    for part in [
        "[3 lines of what went well are left out]\n[… 200 lines …]\ntest it_breaks ... FAILED\nafter 0\n",
        "after 58\n[… 202 lines …]\nafter 261\n",
        "after 299\nerror: é",
    ] {
        assert!(shown.text.contains(part), "{part} in {}", shown.text);
    }
    assert!(shown.text.ends_with('…'));
    assert!(shown.text.lines().count() < 110);

    // Without a failure in it, the end is what there is.
    let quiet: Vec<String> = (0..200).map(|n| format!("note {n}")).collect();
    let shown = excerpt(&quiet.join("\n")).text;
    assert!(shown.starts_with("[… 160 lines …]\nnote 160\n"), "{shown}");
}

#[test]
fn the_words_of_the_usual_tools_are_known() {
    for line in [
        "error[E0425]: cannot find value",
        "--- FAIL: TestX (0.00s)",
        "E   AssertionError: assert 1 == 2",
        "Traceback (most recent call last):",
        "thread 'a' panicked at src/lib.rs:3:5:",
        "src/a.ts(3,5): error TS2304: Cannot find name 'x'.",
        "./a.go:3:2: undefined: x",
        "test a ... FAILED",
    ] {
        assert!(is_like(line, &FAILURE) && !is_like(line, &WELL), "{line}");
    }
    for line in [
        "   Compiling thiserror v2.0.0",
        "test a::error ... ok",
        "test result: ok. 3 passed; 0 failed; 0 ignored",
        "test_a.py::test_error PASSED                 [ 50%]",
        "--- PASS: TestX (0.00s)",
    ] {
        assert!(is_like(line, &WELL), "{line}");
    }
}

fn done() -> StepEnd {
    StepEnd::Work(WorkResult::Done {
        summary: "s".into(),
        notes: None,
    })
}

fn criteria(list: &str) -> Vec<Criterion> {
    crate::factory::criteria::criteria_of(&format!("## Acceptance criteria\n\n{list}"))
}

#[tokio::test]
async fn work_is_done_when_the_gates_pass() {
    let (world, repo) = (World::at("a"), repo(""));
    world.does("cargo clippy", "", Some(1), "unused import");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    let blocked = StepEnd::Work(WorkResult::Blocked {
        blocker: "b".into(),
    });
    assert_eq!(checks.refuse_end(&blocked).await, None, "it says so itself");
    assert_eq!(world.ran(), [""; 0]);
    let said = checks.refuse_end(&done()).await.expect("a red gate");
    for part in [
        "not done yet",
        "unused import",
        "test: not run",
        "submit `blocked`",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    world.ran();
    world.edits.lock().unwrap().push_back("b");
    world.does("cargo fmt --all", "c", Some(0), "");
    checks.run(&edit()).await;
    assert_eq!(checks.refuse_end(&done()).await, None);
    let all = ["fix", "format", "build", "lint", "test"];
    assert_eq!(
        world.ran(),
        all,
        "an edit of the same reply is formatted first"
    );
    assert_eq!(checks.refuse_end(&done()).await, None);
    assert_eq!(world.ran(), [""; 0], "what is known counts");
}

#[tokio::test]
async fn each_criterion_with_a_check_has_to_hold() {
    let (world, repo) = (World::at("a"), repo(""));
    let list = "- One. Check: tests `there`, `gone`\n- Two. Check: test `slow`\n\
                - Three. Check: run `ls docs/x`\n- Four. Check: run `true`\n\
                - Five. Check: reviewer\n- Six\n";
    let log = "3\ntest a::there ... ok\ntest a::slow ... ignored\n";
    world.does("grep -acE", "", Some(0), log);
    world.does("ls docs/x", "", Some(2), "no such file");
    let checks = WithChecks::new(&repo, &world, &world, &world).that_need(criteria(list));
    let said = checks.refuse_end(&done()).await.expect("three do not hold");
    for part in [
        "These acceptance criteria do not hold:",
        "- One. Check: tests `there`, `gone`\n  `gone`: the test gate ran no test of this name",
        "- Two. Check: test `slow`\n  `slow`: the test gate passed over it",
        "- Three. Check: run `ls docs/x`\ncriterion-3 (`ls docs/x`): FAILED, exit 2",
        "no such file",
    ] {
        assert!(said.contains(part), "{part} in {said}");
    }
    for holds in ["`there`:", "Four", "Five", "Six"] {
        assert!(!said.contains(holds), "{holds} in {said}");
    }
}

/// A test tool that names no test in its output: the name has to be in the
/// code. In a real shell and repository.
#[tokio::test]
async fn a_test_that_no_log_names_has_to_be_in_the_code() {
    let dir = tempfile::tempdir().expect("a directory");
    let (root, home) = (dir.path().join("root"), dir.path().join("home"));
    std::fs::create_dir_all(root.join("docs/dev")).unwrap();
    std::fs::create_dir(&home).unwrap();
    let git = std::process::Command::new("git")
        .args(["init", "-q"])
        .current_dir(&root)
        .status();
    assert!(git.unwrap().success());
    std::fs::write(root.join("a_test.go"), "func TestThere(t *testing.T) {}\n").unwrap();
    std::fs::write(root.join("docs/dev/p.md"), "TestGone\n").unwrap();
    let path = vec![("PATH".to_string(), std::env::var("PATH").unwrap())];
    let tools = crate::factory::role_tools::HostTools::new(root, home, None, path);
    let own = resolve_factory_repo(
        "preset = \"custom\"\n[gates]\nformat = \"true\"\nbuild = \"true\"\nlint = \"true\"\n\
         test = \"echo ok x 0.1s; echo $SAID\"\n",
    );
    let mut own = own.expect("a config");
    let world = World::at("a");
    let list = "- One. Check: test `TestThere`\n- Two. Check: tests `TestGone`, `TestTher`\n\
                - Three. Check: test `a_test.go::TestThere/empty`\n";
    let looked = |repo: RepoConfig| {
        let (tools, world) = (&tools, &world);
        async move {
            let checks = WithChecks::new(&repo, tools, tools, world).that_need(criteria(list));
            checks.refuse_end(&done()).await.expect("two are missing")
        }
    };
    let said = looked(own.clone()).await;
    assert!(!said.contains("`TestThere`:"), "{said}");
    assert!(!said.contains("TestThere/empty`:"), "{said}");
    for gone in ["TestGone", "TestTher"] {
        let part = format!("`{gone}`: no file has a test of this name");
        assert!(said.contains(&part), "{part} in {said}");
    }
    // One that names its tests has to name these.
    own.test = "echo '--- PASS: TestGone (0.1s)'".into();
    let said = looked(own).await;
    assert!(
        said.contains("`TestThere`: the test gate ran no test"),
        "{said}"
    );
    assert!(!said.contains("`TestGone`:"), "{said}");
}

/// A run with a filter leaves the log of the whole gate as it was.
#[tokio::test]
async fn a_filtered_run_has_a_log_of_its_own() {
    let (world, repo) = (World::at("a"), repo(""));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.run(&run_checks(json!({"filter": "x"}))).await;
    assert_eq!(world.ran(), ["one-test"]);
}

/// So the executor need not run the tests again to see how many there are.
#[tokio::test]
async fn passed_tests_are_counted() {
    let (world, repo) = (World::at("a"), repo(""));
    let none = "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 9 filtered out\n\n";
    world.does("cargo test", "", Some(0), none);
    world.does("cargo clippy", "", Some(0), "3 passed");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    let said = checks.run(&run_checks(json!({"filter": "nope"}))).await;
    let counted = "  running 0 tests\n  test result: ok. 0 passed; 0 failed; 9 filtered out\n";
    assert!(said.ends_with(&format!("s\n{counted}")), "{said}");
    let lint = checks.run(&run_checks(json!({"checks": ["lint"]}))).await;
    assert!(!lint.contains("3 passed"), "{lint}");

    assert_eq!(
        counts("a\nb\nok  \tx\t0.1s\nok  \ty\t0.2s\n\n"),
        "  b\n  ok  \tx\t0.1s\n  ok  \ty\t0.2s\n"
    );
    let many = "test result: ok. 1 passed\n".repeat(50);
    assert_eq!(counts(&many).lines().count(), COUNT_LINES);
    assert_eq!(counts(""), "");
}

/// The wrapper in a real shell: the driver's `sh`, all output in the log, and
/// the command's own exit code.
#[tokio::test]
async fn a_check_runs_as_a_gate_does_and_keeps_its_log() {
    let dir = tempfile::tempdir().expect("a directory");
    let (root, home) = (dir.path().join("root"), dir.path().join("home"));
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(&home).unwrap();
    let path = vec![("PATH".to_string(), std::env::var("PATH").unwrap())];
    let tools = crate::factory::role_tools::HostTools::new(root, home.clone(), None, path);
    let command = "echo \"it's $0\"; echo wrong >&2; (exit 3) # done";
    let ran = tools.command(&logged("lint", command), 30).await.unwrap();
    assert_eq!((ran.code, ran.end.as_str()), (Some(3), "exit 3"));
    assert_eq!(ran.output, "it's sh\nwrong\n");
    let log = std::fs::read_to_string(home.join("checks/lint.log")).unwrap();
    assert_eq!(log, ran.output);
}

#[tokio::test]
async fn the_files_go_back_to_where_the_check_last_passed() {
    let (world, repo) = (World::at("begin"), repo("[gates]\nfix = \"\"\n"));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    let back = run_checks(json!({"go_back": true}));
    let said = checks.run(&back).await;
    assert!(said.starts_with("Error: neither"), "{said}");

    world.edits.lock().unwrap().extend(["good", "bad", "begin"]);
    checks.run(&edit()).await;
    let said = checks.after_reply().await.expect("the check");
    assert!(!said.contains("is gone"), "{said}");
    world.does("cargo check", "", Some(1), "error: no");
    checks.run(&edit()).await;
    checks.after_reply().await;
    assert_eq!(world.good.lock().unwrap().as_deref(), Some("good"));
    let said = checks.run(&back).await;
    assert!(said.contains("That changed `good.rs`"), "{said}");
    assert_eq!(world.files.lock().unwrap().as_str(), "good");
    let said = checks.run(&back).await;
    assert_eq!(
        said,
        "The files are as they were when the check last passed."
    );

    // What a command throws away is told, and is not lost, not even over a
    // restart.
    checks.run(&edit()).await;
    let said = checks.after_reply().await.expect("a word");
    assert!(said.contains("is gone from the files"), "{said}");
    let checks = WithChecks::new(&repo, &world, &world, &world);
    *world.good.lock().unwrap() = Some("good".into());
    checks.begin().await;
    checks.run(&back).await;
    assert_eq!(world.files.lock().unwrap().as_str(), "good");
    // A model that fills in every field.
    let all = run_checks(json!({"go_back": false, "filter": "", "checks": []}));
    assert!(checks.run(&all).await.contains("test (`"));
}

fn by_command() -> PendingCall {
    call(CallKind::Foreground {
        cmd: "npm install".into(),
        shell: None,
        host: None,
        timeout_secs: None,
        interactive: false,
    })
}

/// The cause can be one that git does not see.
#[tokio::test]
async fn a_failure_is_not_held_against_the_files() {
    let (world, repo) = (World::at("a"), repo(""));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    let lint = run_checks(json!({"checks": ["lint"]}));
    world.does("cargo clippy", "", Some(127), "not found");
    assert!(checks.run(&lint).await.contains("exit 127"));
    assert!(checks.run(&lint).await.contains("Nothing changed since"));
    assert_eq!(world.ran(), ["lint"], "it says the same for now");
    checks.run(&by_command()).await;
    assert!(checks.run(&lint).await.contains("passed"));

    // One that failed by chance does not keep the work from its end.
    world.does("cargo test", "", Some(1), "it hung");
    let test = run_checks(json!({"checks": ["test"]}));
    assert!(checks.run(&test).await.contains("it hung"));
    world.ran();
    assert_eq!(checks.refuse_end(&done()).await, None);
    assert_eq!(world.ran(), ["format", "build", "test"], "a pass counts");
}

#[tokio::test]
async fn a_change_by_a_command_is_checked_too() {
    let (world, repo) = (World::at("a"), repo(""));
    let checks = WithChecks::new(&repo, &world, &world, &world);
    checks.begin().await;
    world.edits.lock().unwrap().push_back("b");
    checks.run(&by_command()).await;
    let said = checks.after_reply().await.expect("the check ran");
    assert!(said.contains("cargo check"), "{said}");
}

/// Two gates can be one command. Each has its name, and the log is found.
#[tokio::test]
async fn gates_with_the_same_command_run_once() {
    let mut own = repo("");
    own.build = own.test.clone();
    let world = World::at("a");
    let list = "- One. Check: test `there`\n";
    let checks = WithChecks::new(&own, &world, &world, &world).that_need(criteria(list));
    let said = checks.run(&run_checks(Value::Null)).await;
    for name in ["format (`", "build (`", "lint (`", "test (`"] {
        assert_eq!(said.matches(name).count(), 1, "{name} in {said}");
    }
    world.does("build.log", "", Some(0), "1\ntest there ... ok\n");
    assert_eq!(checks.refuse_end(&done()).await, None);
    world.does("build.log", "", Some(1), "no such file");
    let said = checks.refuse_end(&done()).await.expect("no log");
    assert!(said.contains("cannot be read: no such file"), "{said}");
}
