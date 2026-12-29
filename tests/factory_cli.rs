//! `daemoneye factory check` against a socket that answers as the daemon does.

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;

/// The command's exit code, its output, and the request it sent.
fn check_with(answer: &'static str) -> (Option<i32>, String, String) {
    let home = tempfile::tempdir().expect("home");
    let run = home.path().join(".daemoneye/var/run");
    std::fs::create_dir_all(&run).expect("mkdir");
    std::fs::create_dir(home.path().join("app")).expect("mkdir");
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
        .args(["factory", "check", "app"])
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
    let (code, shown, request) = check_with(
        r#"{"FactoryKeys":{"probes":[{"role":"reviewer","model":"openai","error":"401"}]}}"#,
    );
    assert_eq!(code, Some(1), "{shown}");
    assert!(shown.contains("FAIL  reviewer"), "{shown}");
    assert!(request.contains("/app\""), "an absolute path: {request}");

    let (code, shown, _) = check_with(
        r#"{"FactoryKeys":{"probes":[{"role":"reviewer","model":"openai","error":null}]}}"#,
    );
    assert_eq!(code, Some(0), "{shown}");
}
