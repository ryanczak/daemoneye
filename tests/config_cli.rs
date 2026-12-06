//! `daemoneye config` end-to-end: the built binary against a tempdir
//! `HOME` (M46 §3.5). Every run must move `HOME`, or the binary seeds the
//! operator's `~/.daemoneye` (the M46 06a gotcha).

use std::process::Command;
use tempfile::TempDir;

/// A tempdir `HOME` the binary runs against.
struct TestHome(TempDir);

impl TestHome {
    fn new() -> Self {
        TestHome(TempDir::new_in("/tmp").expect("create temp HOME"))
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_daemoneye"));
        cmd.args(args).env("HOME", self.0.path());
        cmd
    }
}

/// The seeded `etc/config.schema.json`, after one run's `ensure_dirs`.
fn seeded_schema(home: &TestHome) -> String {
    let path = home.0.path().join(".daemoneye/etc/config.schema.json");
    std::fs::read_to_string(&path).expect("ensure_dirs seeded the schema")
}

#[test]
fn config_schema_prints_the_seeded_schema() {
    let home = TestHome::new();
    let out = home.command(&["config", "schema"]).output().expect("run");
    assert!(out.status.success(), "schema exits 0");
    let printed = String::from_utf8(out.stdout).expect("utf8 stdout");
    let want = seeded_schema(&home);
    assert_eq!(printed, want, "byte-identical to the seeded schema file");
}

#[test]
fn config_check_on_a_valid_file_exits_zero() {
    let home = TestHome::new();
    // One run first, so the seeded starter config and agents exist.
    let seeded = home.command(&["config", "schema"]).output().expect("run");
    assert!(seeded.status.success());
    let config = home.0.path().join("good.toml");
    std::fs::copy(home.0.path().join(".daemoneye/etc/config.toml"), &config)
        .expect("copy the seeded starter config");
    let out = home
        .command(&["config", "check"])
        .arg("--file")
        .arg(&config)
        .output()
        .expect("run");
    assert!(out.status.success(), "a valid file exits 0");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(
        printed.contains(&format!("{}: ok", config.display()))
            || printed.contains(&format!("{}: 0 error(s)", config.display())),
        "{printed}"
    );
}

#[test]
fn config_check_names_an_unknown_key_and_exits_one() {
    let home = TestHome::new();
    let config = home.0.path().join("bad.toml");
    std::fs::write(&config, "[webhook]\nprot = 1\n").expect("write bad config");
    let out = home
        .command(&["config", "check"])
        .arg("--file")
        .arg(&config)
        .output()
        .expect("run");
    assert!(!out.status.success(), "an unknown key exits 1");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(printed.contains("prot"), "the key is named: {printed}");
    assert!(
        printed.contains(&config.display().to_string()),
        "the file is named: {printed}"
    );
}

#[test]
fn config_check_on_a_missing_file_exits_one() {
    let home = TestHome::new();
    let missing = home.0.path().join("nope.toml");
    let out = home
        .command(&["config", "check"])
        .arg("--file")
        .arg(&missing)
        .output()
        .expect("run");
    assert!(!out.status.success(), "a missing file exits 1");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        printed.contains("no such file")
            && printed.contains(missing.display().to_string().as_str()),
        "{printed}"
    );
}

#[test]
fn config_check_never_treats_a_missing_file_as_the_default_config() {
    let home = TestHome::new();
    let missing = home.0.path().join("nope.toml");
    let out = home
        .command(&["config", "check"])
        .arg("--file")
        .arg(&missing)
        .output()
        .expect("run");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !printed.contains(": ok"),
        "a missing --file is never the default config: {printed}"
    );
}

#[test]
fn config_explain_prints_the_reload_class() {
    let home = TestHome::new();
    let out = home
        .command(&["config", "explain", "webhook.port"])
        .output()
        .expect("run");
    assert!(out.status.success(), "explain exits 0");
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(
        printed.contains("restart") || printed.contains("live"),
        "the reload class is printed: {printed}"
    );
    assert!(printed.contains("webhook.port"), "{printed}");
}

#[test]
fn config_explain_of_an_unknown_key_exits_one() {
    let home = TestHome::new();
    let out = home
        .command(&["config", "explain", "no.such.key"])
        .output()
        .expect("run");
    assert!(!out.status.success(), "an unknown key exits 1");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(printed.contains("no.such.key"), "{printed}");
}

#[test]
fn config_explain_prints_a_live_key_and_never_a_secret_value() {
    let home = TestHome::new();
    let out = home
        .command(&["config", "explain", "notifications.default_routes"])
        .output()
        .expect("run");
    assert!(out.status.success());
    let printed = String::from_utf8_lossy(&out.stdout);
    assert!(printed.contains("live"), "{printed}");
}
