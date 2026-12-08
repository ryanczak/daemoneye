//! Tests for `Source::parse`: the accepted path shapes and the refusals.
//! The `~/` case moves `HOME` with `crate::test_home()` — taken once per
//! test, dropped before the test ends. Relative specs are built from the
//! test's own cwd; `std::env::set_current_dir` is never called (it is
//! process-global and races the other tests).

use std::fs;
use std::path::PathBuf;

use super::super::Refusal;
use super::Source;

/// Own a temp tree so every test cleans up what it creates.
struct Tree(PathBuf);

impl Tree {
    fn new(tag: &str) -> Self {
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!(
            "de_source_test_{}_{}_{}",
            tag,
            std::process::id(),
            n
        ));
        fs::create_dir_all(&p).expect("temp dir");
        Tree(p)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl std::ops::Deref for Tree {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

#[test]
fn an_absolute_path_parses_to_its_canonical_form() {
    let tree = Tree::new("abs");
    let dir = tree.0.join("src");
    fs::create_dir_all(&dir).expect("dir");
    let src = Source::parse(&dir.to_string_lossy()).expect("absolute");
    assert_eq!(
        src.spec_path(),
        Some(dir.canonicalize().expect("canonical").as_path()),
        "the path is canonicalised"
    );
    assert_eq!(
        src.spec(),
        dir.canonicalize()
            .expect("canonical")
            .to_string_lossy()
            .as_ref(),
        "the lock's spec is the canonical path"
    );
}

#[test]
fn a_relative_dot_path_parses() {
    // `./…` and `../…` specs resolve against the cwd. Build the relative
    // path from the test's own cwd so `set_current_dir` is never called.
    let tree = Tree::new("dot");
    let dir = tree.0.join("src");
    fs::create_dir_all(&dir).expect("dir");

    let cwd = std::env::current_dir().expect("cwd");
    // A `./` spec names a directory under the cwd, so this half needs one
    // there: a temp dir under the cwd's `target/` (cargo runs the tests
    // from the package root), removed when it drops.
    let under_cwd_root = cwd.join("target");
    fs::create_dir_all(&under_cwd_root).expect("target dir");
    let under_cwd = tempfile::Builder::new()
        .prefix("de_dot_test_")
        .tempdir_in(&under_cwd_root)
        .expect("temp dir under the cwd");
    let rel_dot = pathdiff_relative(&cwd, under_cwd.path());
    assert!(
        !rel_dot.starts_with(".."),
        "the temp dir is under the cwd: {rel_dot}"
    );
    let dot_spec = format!("./{rel_dot}");
    let src = Source::parse(&dot_spec).expect("./ spec resolves against the cwd");
    assert_eq!(
        src.spec_path(),
        Some(
            under_cwd
                .path()
                .canonicalize()
                .expect("canonical")
                .as_path()
        ),
        "./ spec: {dot_spec}"
    );
    assert_eq!(
        src.spec(),
        under_cwd
            .path()
            .canonicalize()
            .expect("canonical")
            .to_string_lossy()
            .as_ref(),
        "the ./ spec is recorded canonicalised"
    );

    let parent = cwd
        .parent()
        .map(|p| p.to_path_buf())
        .unwrap_or_else(|| PathBuf::from("/"));
    // `../…` resolves against the cwd; the relative path must start one
    // level up, so it is computed from the parent and prefixed `../`.
    let rel_parent = pathdiff_relative(&parent, &dir);
    let parent_spec = format!("../{rel_parent}");
    let src = Source::parse(&parent_spec).expect("../ spec resolves against the cwd");
    assert_eq!(
        src.spec_path(),
        Some(dir.canonicalize().expect("canonical").as_path()),
        "../ spec: {parent_spec}"
    );
    assert_eq!(
        src.spec(),
        dir.canonicalize()
            .expect("canonical")
            .to_string_lossy()
            .as_ref(),
        "the relative spec is recorded canonicalised"
    );
}

/// A relative path from `from` to `to`, both absolute, using `..` where
/// needed. Sufficient for these tests: same filesystem, real directories.
fn pathdiff_relative(from: &std::path::Path, to: &std::path::Path) -> String {
    let from_parts: Vec<_> = from.components().collect();
    let to_parts: Vec<_> = to.components().collect();
    let common = from_parts
        .iter()
        .zip(to_parts.iter())
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts: Vec<_> = vec!["..".to_string(); from_parts.len() - common];
    parts.extend(
        to_parts[common..]
            .iter()
            .map(|c| c.as_os_str().to_string_lossy().into_owned()),
    );
    parts.join("/")
}

#[test]
fn a_home_relative_path_expands_home() {
    let (guard, home) = crate::test_home();
    let dir = home.path().join("myskill");
    fs::create_dir_all(&dir).expect("dir");
    let src = Source::parse("~/myskill").expect("~/ path");
    assert_eq!(
        src.spec_path(),
        Some(dir.canonicalize().expect("canonical").as_path()),
        "~/ expands from HOME"
    );
    assert_eq!(
        src.spec(),
        dir.canonicalize()
            .expect("canonical")
            .to_string_lossy()
            .as_ref(),
        "~/ is recorded canonicalised, not as `~/myskill`"
    );
    drop(guard);
}

#[test]
fn a_bare_home_tilde_expands() {
    let (guard, home) = crate::test_home();
    let src = Source::parse("~").expect("bare ~");
    assert_eq!(
        src.spec_path(),
        Some(home.path().canonicalize().expect("canon").as_path())
    );
    drop(guard);
}

#[test]
fn a_bare_shorthand_now_parses_git() {
    // The git source is live, so a valid shorthand parses instead of
    // being refused.
    let src = Source::parse("anthropics/skills").expect("shorthand");
    assert!(matches!(src, Source::Git { .. }), "{src:?}");
    let src = Source::parse("pdf").expect_err("bare word");
    assert!(
        src.0.contains("does not name a source"),
        "a bare word is refused: {src}"
    );
    // An archive URL is a download (phase 05b), not a git URL.
    let src = Source::parse("https://example.com/skill.zip").expect("zip");
    assert!(matches!(src, Source::Download { .. }), "{src:?}");
}

#[test]
fn an_empty_spec_is_refused() {
    let Refusal(message) = Source::parse("").expect_err("empty");
    assert!(message.contains("empty"), "{message}");
}

#[test]
fn a_dot_slash_prefix_that_is_not_a_directory_is_refused() {
    let Refusal(message) = Source::parse("./Cargo.toml").expect_err("a file, not a directory");
    assert!(
        message.contains("is not an existing directory"),
        "a `./` path that is not a directory is refused: {message}"
    );
}

#[test]
fn a_relative_path_outside_the_cwd_names_a_real_directory() {
    // `../…` with several levels up: build the spec from the test cwd's
    // own parent without chdir.
    let tree = Tree::new("updown");
    let dir = tree.0.join("deep").join("skill");
    fs::create_dir_all(&dir).expect("dir");
    let cwd = std::env::current_dir().expect("cwd");
    let cwd_parent = cwd.parent().unwrap_or(&cwd).to_path_buf();
    let rel = pathdiff_relative(&cwd_parent, &tree.0);
    // The spec resolves against the cwd, which is one level deeper than
    // the path the rel was computed from — prefix one more `..`.
    let spec = format!("../{rel}/deep/skill");
    let src = Source::parse(&spec).expect("../ spec");
    assert_eq!(
        src.spec_path(),
        Some(dir.canonicalize().expect("canonical").as_path())
    );
}
