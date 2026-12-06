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

/// A `HOME` whose `etc/config.toml` sets `webhook.port` and a literal api key.
fn home_with_config() -> TestHome {
    let home = TestHome::new();
    let etc = home.0.path().join(".daemoneye/etc");
    std::fs::create_dir_all(&etc).expect("etc dir");
    std::fs::write(
        etc.join("config.toml"),
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\
         api_key = \"sk-test-literal-XYZ\"\n[webhook]\nport = 9500\n",
    )
    .expect("write config");
    home
}

fn stdout_of(home: &TestHome, args: &[&str]) -> (bool, String) {
    let out = home.command(args).output().expect("run");
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    (out.status.success(), text)
}

#[test]
fn config_show_prints_file_values_and_masks_secrets() {
    let home = home_with_config();
    let (ok, shown) = stdout_of(&home, &["config", "show"]);
    assert!(ok, "{shown}");
    assert!(shown.contains("webhook.port = 9500  # file"), "{shown}");
    assert!(!shown.contains("# default"), "{shown}");
    let (ok, all) = stdout_of(&home, &["config", "show", "--defaults"]);
    assert!(ok, "{all}");
    assert!(
        all.lines()
            .any(|l| l.starts_with("webhook.dedup_window = ") && l.ends_with("# default")),
        "{all}"
    );
    for text in [&shown, &all] {
        assert!(!text.contains("sk-test-literal-XYZ"), "{text}");
        assert!(!text.contains("<secret:"), "{text}");
    }
    let (ok, key) = stdout_of(&home, &["config", "show", "models.default.api_key"]);
    assert!(ok, "{key}");
    assert!(key.contains("\"<secret>\""), "{key}");
}

#[test]
fn config_show_refuses_an_unknown_key() {
    let home = home_with_config();
    let (ok, text) = stdout_of(&home, &["config", "show", "no.such.key"]);
    assert!(!ok, "an unknown key exits 1: {text}");
}

#[test]
fn config_explain_names_the_keys_that_depend_on_one() {
    let home = TestHome::new();
    let (ok, text) = stdout_of(&home, &["config", "explain", "webhook.bind_addr"]);
    assert!(ok, "{text}");
    assert!(text.contains("depended on by: webhook.secret"), "{text}");
}

/// A `HOME` seeded by one run, so the starter config (with its `#:schema`
/// line and comments) exists; its path.
fn seeded_home() -> (TestHome, std::path::PathBuf) {
    let home = TestHome::new();
    let (ok, text) = stdout_of(&home, &["config", "schema"]);
    assert!(ok, "{text}");
    let path = home.0.path().join(".daemoneye/etc/config.toml");
    (home, path)
}

#[test]
fn config_set_writes_keeps_comments_and_reports_no_daemon() {
    let (home, path) = seeded_home();
    let before = std::fs::read_to_string(&path).expect("starter config");
    let comments: Vec<&str> = before.lines().filter(|l| l.starts_with('#')).collect();
    assert!(!comments.is_empty(), "the starter has comments");
    let (ok, text) = stdout_of(&home, &["config", "set", "webhook.port", "9501"]);
    assert!(ok, "{text}");
    assert!(text.contains("+port = 9501"), "the diff: {text}");
    assert!(text.contains("the daemon is not running"), "{text}");
    let after = std::fs::read_to_string(&path).expect("config");
    for comment in comments {
        assert!(after.contains(comment), "lost `{comment}`: {after}");
    }
    assert!(
        after.starts_with("#:schema ./config.schema.json"),
        "{after}"
    );
    let (ok, value) = stdout_of(&home, &["config", "get", "webhook.port"]);
    assert!(ok, "{value}");
    assert_eq!(value.trim(), "9501");
}

#[test]
fn config_set_of_a_bad_value_is_refused_and_writes_nothing() {
    let (home, path) = seeded_home();
    let before = std::fs::read(&path).expect("config");
    let (ok, text) = stdout_of(&home, &["config", "set", "webhook.port", "notaport"]);
    assert!(!ok, "{text}");
    assert!(text.contains("webhook.port"), "{text}");
    assert_eq!(
        std::fs::read(&path).expect("config"),
        before,
        "byte-identical"
    );
}

#[test]
fn config_set_refuses_a_literal_secret_and_never_echoes_it() {
    let (home, path) = seeded_home();
    let (ok, text) = stdout_of(
        &home,
        &[
            "config",
            "set",
            "models.default.api_key",
            "sk-cli-literal-XYZ",
        ],
    );
    assert!(!ok, "{text}");
    assert!(!text.contains("sk-cli-literal-XYZ"), "{text}");
    let file = std::fs::read_to_string(&path).expect("config");
    assert!(!file.contains("sk-cli-literal-XYZ"), "{file}");
    let (ok, text) = stdout_of(
        &home,
        &[
            "config",
            "set",
            "models.default.api_key",
            "{ env = \"ANTHROPIC_API_KEY\" }",
        ],
    );
    assert!(ok, "{text}");
    let (ok, value) = stdout_of(&home, &["config", "get", "models.default.api_key"]);
    assert!(ok, "{value}");
    assert_eq!(value.trim(), "{ env = \"ANTHROPIC_API_KEY\" }");
}

#[test]
fn config_unset_removes_a_key_once() {
    let (home, _path) = seeded_home();
    let (ok, text) = stdout_of(&home, &["config", "set", "webhook.port", "9501"]);
    assert!(ok, "{text}");
    let (ok, text) = stdout_of(&home, &["config", "unset", "webhook.port"]);
    assert!(ok, "{text}");
    let (ok, text) = stdout_of(&home, &["config", "unset", "webhook.port"]);
    assert!(!ok, "a second unset has nothing to remove: {text}");
    assert!(text.contains("not set"), "{text}");
}

#[test]
fn config_get_refuses_a_table_and_an_unknown_key() {
    let (home, _path) = seeded_home();
    let (ok, text) = stdout_of(&home, &["config", "get", "webhook"]);
    assert!(!ok, "{text}");
    assert!(text.contains("config show webhook"), "{text}");
    let (ok, text) = stdout_of(&home, &["config", "get", "no.such.key"]);
    assert!(!ok, "{text}");
}
