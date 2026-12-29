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

#[test]
fn factory_init_registers_the_project() {
    let home = tempfile::tempdir().expect("home");
    let registry = home.path().join(".daemoneye/var/factory/projects.json");
    let init = |directory: &str, more: &[&str]| {
        let repo = home.path().join(directory);
        std::fs::create_dir_all(repo.join(".git")).expect("mkdir");
        std::fs::write(repo.join("Cargo.toml"), "[package]\nname = \"x\"\n").expect("write");
        let out = Command::new(env!("CARGO_BIN_EXE_daemoneye"))
            .args(["factory", "init", directory, "--yes"])
            .args(more)
            .current_dir(home.path())
            .env("HOME", home.path())
            .output()
            .expect("daemoneye runs");
        let wrote = repo.join(".daemoneye/factory.toml").exists();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), wrote, said)
    };
    let names = || -> Vec<String> {
        let text = std::fs::read_to_string(&registry).expect("the registry");
        let all: Vec<serde_json::Value> = serde_json::from_str(&text).expect("a list");
        let name = |p: &serde_json::Value| p["name"].as_str().map(str::to_string);
        all.iter().filter_map(name).collect()
    };
    let (done, wrote, said) = init("web", &["--name", "status"]);
    assert!(!done && !wrote, "{said}");
    assert!(!registry.exists(), "{said}");
    let (done, wrote, said) = init("web", &["--name", "shop"]);
    assert!(done && wrote, "{said}");
    assert_eq!(names(), ["shop"]);
    let (done, wrote, said) = init("api", &["--name", "shop"]);
    assert!(!done && !wrote, "{said}");
    let (done, _, said) = init("api", &[]);
    assert!(done, "{said}");
    assert_eq!(names(), ["shop", "api"]);
}
