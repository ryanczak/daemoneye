//! Tests for `Source::parse`: the accepted path shapes and the refusals.
//! The `~/` case moves `HOME` with `crate::test_home()` — taken once per
//! test, dropped before the test ends.

use std::fs;

use super::super::Refusal;
use super::Source;

#[test]
fn an_absolute_path_parses_to_its_canonical_form() {
    let base = unique_temp("abs");
    let dir = base.join("src");
    fs::create_dir_all(&dir).expect("dir");
    let src = Source::parse(&dir.to_string_lossy()).expect("absolute");
    assert_eq!(
        src.spec_path(),
        dir.canonicalize().expect("canonical"),
        "the path is canonicalised"
    );
    assert_eq!(src.spec(), dir.to_string_lossy().as_ref());
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_dot_relative_path_parses() {
    let base = unique_temp("dot");
    let dir = base.join("src");
    fs::create_dir_all(&dir).expect("dir");
    let spec = format!("{}/./src", base.to_string_lossy());
    let src = Source::parse(&spec).expect("./ path");
    assert_eq!(src.spec_path(), dir.canonicalize().expect("canonical"));
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn a_home_relative_path_expands_home() {
    let (guard, home) = crate::test_home();
    let dir = home.path().join("myskill");
    fs::create_dir_all(&dir).expect("dir");
    let src = Source::parse("~/myskill").expect("~/ path");
    assert_eq!(
        src.spec_path(),
        dir.canonicalize().expect("canonical"),
        "~/ expands from HOME"
    );
    drop(guard);
}

#[test]
fn a_bare_home_tilde_expands() {
    let (guard, home) = crate::test_home();
    let src = Source::parse("~").expect("bare ~");
    assert_eq!(src.spec_path(), home.path().canonicalize().expect("canon"));
    drop(guard);
}

#[test]
fn anything_else_is_refused_as_local_only() {
    for bad in ["anthropics/skills", "https://example.com/skill.zip", "pdf"] {
        let Refusal(message) = Source::parse(bad).expect_err(bad);
        assert!(
            message.contains("only local directories are supported so far"),
            "{bad:?} is refused with the local-only note: {message}"
        );
    }
}

#[test]
fn an_empty_spec_is_refused() {
    let Refusal(message) = Source::parse("").expect_err("empty");
    assert!(message.contains("empty"), "{message}");
}

#[test]
fn a_dot_slash_prefix_is_a_relative_path() {
    let cwd_file = "./Cargo.toml";
    let Refusal(message) = Source::parse(cwd_file).expect_err("a file, not a directory");
    assert!(
        message.contains("only local directories are supported so far"),
        "a `./` path that is not a directory is refused: {message}"
    );
}

fn unique_temp(tag: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "de_source_test_{}_{}_{}",
        tag,
        std::process::id(),
        n
    ));
    fs::create_dir_all(&p).expect("temp dir");
    p
}
