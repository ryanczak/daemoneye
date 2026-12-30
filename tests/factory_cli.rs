//! `daemoneye factory` against a socket that answers as the daemon does.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;

/// The command's exit code, its output, and the request it sent.
fn factory(args: &[&str], answer: &'static str) -> (Option<i32>, String, String) {
    let home = tempfile::tempdir().expect("home");
    let run = home.path().join(".daemoneye/var/run");
    std::fs::create_dir_all(&run).expect("mkdir");
    for directory in ["app", "shop"] {
        std::fs::create_dir(home.path().join(directory)).expect("mkdir");
    }
    let identity = "[user]\nname = t\nemail = t@example.invalid\n";
    std::fs::write(home.path().join(".gitconfig"), identity).expect("write");
    let factory = home.path().join(".daemoneye/var/factory");
    std::fs::create_dir_all(&factory).expect("mkdir");
    let shop = r#"[{"name":"shop","repo":"/src/shop","added":"2027-01-01T00:00:00Z"}]"#;
    std::fs::write(factory.join("projects.json"), shop).expect("write");
    let socket = UnixListener::bind(run.join("daemoneye.sock")).expect("bind");
    let daemon = std::thread::spawn(move || {
        let (mut stream, _) = socket.accept().expect("a client");
        let mut request = String::new();
        let mut lines = BufReader::new(stream.try_clone().expect("clone"));
        lines.read_line(&mut request).expect("a request");
        writeln!(stream, "{answer}").expect("answer");
        request
    });
    let out = Command::new(env!("CARGO_BIN_EXE_daemoneye"))
        .arg("factory")
        .args(args)
        .current_dir(home.path())
        .env("HOME", home.path())
        .output()
        .expect("daemoneye runs");
    let shown = String::from_utf8_lossy(&out.stdout).into_owned();
    // A client that never came would leave the thread at `accept`.
    assert!(
        !shown.is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code(), shown, daemon.join().expect("served"))
}

#[test]
fn factory_check_exits_with_1_when_a_role_fails() {
    let (code, shown, request) = factory(
        &["check", "app"],
        r#"{"FactoryKeys":{"probes":[{"role":"reviewer","model":"openai","error":"401"}]}}"#,
    );
    assert_eq!(code, Some(1), "{shown}");
    assert!(shown.contains("FAIL  reviewer"), "{shown}");
    assert!(request.contains("/app\""), "an absolute path: {request}");

    let (code, shown, _) = factory(
        &["check", "app"],
        r#"{"FactoryKeys":{"probes":[{"role":"reviewer","model":"openai","error":null}]}}"#,
    );
    assert_eq!(code, Some(0), "{shown}");
}

#[test]
fn factory_status_without_a_name_is_the_overview() {
    let (code, shown, request) = factory(
        &["status"],
        r#"{"FactoryProjects":{"projects":[{"name":"shop","repo":"/src/shop","present":true,"run":null}]}}"#,
    );
    assert_eq!(code, Some(0), "{shown}");
    assert_eq!(shown, "IDLE\n  shop  no run yet\n");
    assert_eq!(request.trim(), r#""FactoryProjects""#);
}

#[test]
fn factory_show_prints_the_projects_page() {
    let (code, shown, request) = factory(
        &["show", "shop"],
        r#"{"FactoryView":{"view":{"project":{"name":"shop","repo":"/src/shop","present":true,"run":null}}}}"#,
    );
    assert_eq!(code, Some(0), "{shown}");
    assert_eq!(shown, "shop · no run yet\n  repository  /src/shop\n");
    assert_eq!(request.trim(), r#"{"FactoryView":{"project":"shop"}}"#);
}

#[test]
fn factory_start_sends_a_projects_name_as_it_is() {
    let started = r#"{"FactoryStarted":{"run":"r1","queued":false}}"#;
    let (code, _, request) = factory(&["start", "shop", "M1"], started);
    assert_eq!(code, Some(0));
    assert!(request.contains(r#""repo":"shop""#), "{request}");
    let (_, _, request) = factory(&["start", "app", "M1"], started);
    assert!(request.contains(r#"/app""#), "{request}");
}

#[test]
fn a_projects_name_wins_over_a_directory() {
    let started = r#"{"FactoryStarted":{"run":"r1","queued":false}}"#;
    // The helper's home has a directory `shop` too.
    let (_, _, request) = factory(&["start", "shop", "M1"], started);
    assert!(request.contains(r#""repo":"shop""#), "{request}");
    let (_, _, request) = factory(&["start", "./shop", "M1"], started);
    assert!(request.contains(r#"/shop""#), "{request}");
}

/// `daemoneye factory` with no daemon, in `home`: whether it went well, and
/// what it said.
fn setup(home: &std::path::Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_daemoneye"))
        .arg("factory")
        .args(args)
        .current_dir(home)
        .env("HOME", home)
        .stdin(std::process::Stdio::null())
        .output()
        .expect("daemoneye runs");
    let said = [out.stdout, out.stderr].concat();
    let said = String::from_utf8_lossy(&said).into_owned();
    (out.status.success(), said)
}

#[test]
fn factory_init_registers_the_project() {
    let home = tempfile::tempdir().expect("home");
    let identity = "[user]\nname = t\nemail = t@example.invalid\n";
    std::fs::write(home.path().join(".gitconfig"), identity).expect("write");
    let registry = home.path().join(".daemoneye/var/factory/projects.json");
    let names = || -> Vec<String> {
        let text = std::fs::read_to_string(&registry).expect("the registry");
        let all: Vec<serde_json::Value> = serde_json::from_str(&text).expect("a list");
        let name = |p: &serde_json::Value| p["name"].as_str().map(str::to_string);
        all.iter().filter_map(name).collect()
    };
    let web = home.path().join("web");
    let (done, said) = setup(home.path(), &["new", "web"]);
    assert!(!done && said.contains("--yes"), "{said}");
    assert!(said.contains("writes: .daemoneye/factory.toml"), "{said}");
    let (done, said) = setup(home.path(), &["new", "web", "--name", "status", "--yes"]);
    assert!(!done, "{said}");
    assert!(!web.exists() && !registry.exists(), "{said}");
    let (done, said) = setup(home.path(), &["new", "web", "--name", "shop", "--yes"]);
    assert!(
        done && web.join(".daemoneye/factory.toml").exists(),
        "{said}"
    );
    assert_eq!(names(), ["shop"]);

    let api = home.path().join("api");
    std::fs::create_dir(&api).expect("mkdir");
    let init = Command::new("git").arg("init").arg("-q").arg(&api).status();
    assert!(init.expect("git runs").success());
    let (done, said) = setup(home.path(), &["add", "api", "--name", "shop", "--yes"]);
    assert!(!done && !api.join(".daemoneye").exists(), "{said}");
    // The old name of `add`.
    let args = ["init", "api", "--preset", "go", "--yes"];
    let (done, said) = setup(home.path(), &args);
    assert!(
        done && api.join(".daemoneye/factory.toml").exists(),
        "{said}"
    );
    assert_eq!(names(), ["shop", "api"]);
}

#[test]
fn a_run_starts_from_a_goal() {
    let started = r#"{"FactoryStarted":{"run":"r1","queued":false}}"#;
    let goal = r#""milestone":"","goal":"a login page""#;
    let (code, _, request) = factory(&["start", "shop", "--goal", "a login page"], started);
    assert_eq!(code, Some(0));
    assert!(request.contains(goal), "{request}");

    // A new project goes straight on to its first run.
    let new = ["new", "web", "--yes", "--goal", "a login page"];
    let (code, shown, request) = factory(&new, started);
    assert_eq!(code, Some(0), "{shown}");
    assert!(
        shown.ends_with("The project web is ready\nstarted r1\n"),
        "{shown}"
    );
    assert!(
        request.contains(r#""repo":"web""#) && request.contains(goal),
        "{request}"
    );

    let home = tempfile::tempdir().expect("home");
    for args in [
        &["start", "shop"][..],
        &["start", "shop", ""],
        &["start", "shop", "M1", "--goal", "x"],
    ] {
        let (done, said) = setup(home.path(), args);
        assert!(!done && said.contains("--goal"), "{said}");
    }
}
