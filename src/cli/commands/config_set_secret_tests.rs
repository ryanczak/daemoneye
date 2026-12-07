//! Tests for `config_set_secret.rs` (M46 10c, bug-10c-1).

use super::*;

const KEY: &str = "models.default.api_key";
const OLD: &[u8] = b"sk-test-old-0123456789";
const NEW: &[u8] = b"sk-test-new-9876543210";

/// A test `HOME` whose config points `models.default.api_key` at its
/// secrets file, which holds `OLD`. `extra` is appended to the config.
fn home_with_stored_secret(
    extra: &str,
) -> (crate::TestHomeGuard, tempfile::TempDir, std::path::PathBuf) {
    let (guard, dir) = crate::test_home();
    let path = dir.path().join(".daemoneye/etc/config.toml");
    std::fs::write(&path, config_text(extra)).expect("write config");
    crate::config::secret_store::write_secret_file(&secrets(&dir), KEY, OLD)
        .expect("seed the secret");
    (guard, dir, path)
}

fn config_text(extra: &str) -> String {
    format!(
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude\"\n\
         api_key = {{ file = \"~/.daemoneye/etc/secrets/{KEY}\" }}\n{extra}"
    )
}

fn secrets(dir: &tempfile::TempDir) -> std::path::PathBuf {
    dir.path().join(".daemoneye/etc/secrets")
}

#[test]
fn a_refused_plan_keeps_an_existing_secret_file() {
    let bad = "\n[webhook]\nbogus_key_zz = 1\n";
    let (_g, dir, path) = home_with_stored_secret(bad);
    let current = config_text(bad);

    // The first plan sees the unrelated error: nothing is read or written.
    let refusal = plan_reference(&path, &current, KEY)
        .err()
        .expect("a config with an error is refused");
    assert!(refusal.contains("bogus_key_zz"), "{refusal}");
    assert!(refusal.contains("config.toml is unchanged"), "{refusal}");
    assert_eq!(std::fs::read(secrets(&dir).join(KEY)).expect("file"), OLD);

    // A refusal after the file is written (the strict re-plan) puts the
    // previous value back.
    let planned = plan_reference(&path, &config_text(""), KEY).expect("a clean config plans");
    let refusal = apply(
        &path,
        &current,
        &secrets(&dir),
        &planned,
        Zeroizing::new(NEW.to_vec()),
    )
    .expect_err("the strict re-plan refuses");
    assert!(refusal.contains("bogus_key_zz"), "{refusal}");
    assert_eq!(
        std::fs::read(secrets(&dir).join(KEY)).expect("the old file is still there"),
        OLD
    );
    assert_eq!(std::fs::read_to_string(&path).expect("config"), current);
}

#[test]
fn a_rotation_replaces_the_value_and_keeps_the_config() {
    let (_g, dir, path) = home_with_stored_secret("");
    let current = config_text("");
    let planned = plan_reference(&path, &current, KEY).expect("plans");
    assert!(planned.rotation, "the key already names its file");
    let plan = apply(
        &path,
        &current,
        &secrets(&dir),
        &planned,
        Zeroizing::new(NEW.to_vec()),
    )
    .expect("a rotation applies");
    assert!(plan.diff.is_empty());
    assert_eq!(std::fs::read(secrets(&dir).join(KEY)).expect("file"), NEW);
    assert_eq!(std::fs::read_to_string(&path).expect("config"), current);
}

#[test]
fn a_key_that_is_no_secret_is_refused_before_anything() {
    let (_g, _dir, path) = home_with_stored_secret("");
    let refusal = plan_reference(&path, &config_text(""), "webhook.port")
        .err()
        .expect("not a secret");
    assert!(refusal.contains("is not a secret"), "{refusal}");
}

#[test]
fn move_literal_names_the_reference_a_key_holds_instead() {
    let refusal = literal_to_move(&config_text(""), KEY).expect_err("no literal");
    assert!(refusal.contains("holds no literal"), "{refusal}");
    assert!(refusal.contains("it holds the file"), "{refusal}");
    let literal = "[models.lit]\napi_key = \"sk-test-literal\"\n";
    assert_eq!(
        literal_to_move(literal, "models.lit.api_key")
            .expect("a literal")
            .as_slice(),
        b"sk-test-literal"
    );
}

#[tokio::test]
async fn set_secret_reads_a_piped_value() {
    let value = read_piped(&b"sk-test-0123456789abcdef\n"[..])
        .await
        .expect("a value");
    assert_eq!(value.as_slice(), b"sk-test-0123456789abcdef");
    let value = read_piped(&b"sk-test-crlf\r\n"[..]).await.expect("a value");
    assert_eq!(value.as_slice(), b"sk-test-crlf");
}

#[tokio::test]
async fn an_empty_value_cancels() {
    assert!(
        read_piped(&b"\n"[..]).await.is_none(),
        "Enter alone cancels"
    );
    assert!(read_piped(&b""[..]).await.is_none(), "no input cancels");
}

/// Drive the production line reader with `bytes`, as a terminal would
/// deliver them in raw mode.
async fn read_bytes(bytes: &[u8]) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = bytes.iter().copied();
    read_line_with(|| std::future::ready(bytes.next())).await
}

#[tokio::test]
async fn the_echo_off_reader_handles_backspace_and_ctrl_c() {
    let line = read_bytes(b"ab\x7fc\x08d\r").await.expect("a line");
    assert_eq!(line.as_slice(), b"ad", "0x7f and 0x08 each erase one byte");
    assert_eq!(
        read_bytes(b"secret\x03more\r").await,
        None,
        "Ctrl-C in raw mode cancels"
    );
    assert_eq!(read_bytes(b"\r").await, None, "an empty line cancels");
    assert_eq!(
        read_bytes(b"to-eof").await.expect("a line").as_slice(),
        b"to-eof",
        "the end of input ends the line"
    );
}
