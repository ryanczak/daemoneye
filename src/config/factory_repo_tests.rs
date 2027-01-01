//! Tests for `factory_repo.rs`.

use super::*;

fn resolve(text: &str) -> Result<RepoConfig, Vec<String>> {
    resolve_factory_repo(text)
}

fn refusals(text: &str) -> Vec<String> {
    resolve(text).expect_err("the file is refused")
}

fn rust_only() -> String {
    "preset = \"rust\"\n".to_string()
}

#[test]
fn each_preset_fills_its_gates() {
    let rust = resolve(&rust_only()).expect("rust resolves");
    assert_eq!(rust.preset, RepoPreset::Rust);
    assert_eq!(rust.setup, Vec::<String>::new());
    assert_eq!(rust.format, "cargo fmt --all -- --check");
    assert_eq!(rust.build, "cargo build");
    assert_eq!(rust.lint, "cargo clippy --all-targets -- -D warnings");
    assert_eq!(rust.test, "cargo test");
    assert_eq!(rust.manifests, vec!["Cargo.toml", "Cargo.lock"]);

    for (preset, test_command, manifests) in [
        ("go", "go test ./...", vec!["go.mod", "go.sum"]),
        (
            "python",
            "pytest",
            vec![
                "pyproject.toml",
                "requirements.txt",
                "uv.lock",
                "poetry.lock",
            ],
        ),
        (
            "typescript",
            "npm test",
            vec![
                "package.json",
                "package-lock.json",
                "pnpm-lock.yaml",
                "yarn.lock",
            ],
        ),
    ] {
        let cfg = resolve(&format!("preset = \"{preset}\"\n")).expect("the preset resolves");
        assert_eq!(cfg.test, test_command, "{preset}");
        assert_eq!(cfg.manifests, manifests, "{preset}");
    }
    let ts = resolve("preset = \"typescript\"\n").expect("typescript resolves");
    assert_eq!(ts.setup, vec!["npm ci"]);
}

#[test]
fn explicit_gates_override_the_preset() {
    let text = "preset = \"rust\"\n[gates]\ntest = \"cargo nextest run\"\n";
    let cfg = resolve(text).expect("the file resolves");
    assert_eq!(cfg.test, "cargo nextest run");
    assert_eq!(cfg.format, "cargo fmt --all -- --check");
    assert_eq!(cfg.build, "cargo build");
    assert_eq!(cfg.lint, "cargo clippy --all-targets -- -D warnings");
}

#[test]
fn a_custom_preset_needs_every_gate() {
    let text = "preset = \"custom\"\n\
                [gates]\n\
                format = \"fmt\"\n\
                build = \"build\"\n\
                lint = \"lint\"\n";
    let found = refusals(text);
    assert!(
        found.iter().any(|m| m.contains("gates.test")),
        "the refusal names gates.test: {found:?}"
    );

    let text = text
        .trim_end_matches('\n')
        .replace("lint = \"lint\"", "lint = \"lint\"\ntest = \"test\"");
    let cfg = resolve(&text).expect("a complete custom preset resolves");
    assert_eq!(cfg.format, "fmt");
    assert_eq!(cfg.build, "build");
    assert_eq!(cfg.lint, "lint");
    assert_eq!(cfg.test, "test");
    assert!(cfg.manifests.is_empty(), "custom has no manifests");
}

#[test]
fn an_unknown_repo_key_is_refused() {
    let found = refusals("preset = \"rust\"\n[gates]\ntests = \"x\"\n");
    assert!(
        found.iter().any(|m| m.contains("tests")),
        "the refusal names the unknown key: {found:?}"
    );

    let found = refusals("preset = \"java\"\n");
    assert!(!found.is_empty(), "an unknown preset is refused: {found:?}");

    let found = refusals("[gates]\ntest = \"t\"\n");
    assert!(
        found.iter().any(|m| m.contains("preset")),
        "the refusal names preset: {found:?}"
    );
}

#[test]
fn a_blank_gate_command_is_refused() {
    let found = refusals("preset = \"rust\"\n[gates]\nbuild = \"   \"\n");
    assert!(
        found.iter().any(|m| m.contains("gates.build")),
        "the refusal names gates.build: {found:?}"
    );

    let found = refusals("preset = \"rust\"\n[gates]\nsetup = [\"\"]\n");
    assert!(
        found.iter().any(|m| m.contains("gates.setup")),
        "the refusal names gates.setup: {found:?}"
    );
}

#[test]
fn repo_paths_stay_inside_the_repo() {
    let found = refusals("preset = \"rust\"\n[docs]\nroot = \"/etc\"\n");
    assert!(
        found.iter().any(|m| m.contains("docs.root")),
        "the refusal names docs.root: {found:?}"
    );

    let found = refusals("preset = \"rust\"\n[watch]\nprotected = [\"../x\"]\n");
    assert!(
        found.iter().any(|m| m.contains("watch.protected")),
        "the refusal names watch.protected: {found:?}"
    );

    let found = refusals("preset = \"rust\"\n[watch]\nmanifests = [\"/abs\"]\n");
    assert!(
        found.iter().any(|m| m.contains("watch.manifests")),
        "the refusal names watch.manifests: {found:?}"
    );

    let cfg = resolve("preset = \"rust\"\n[watch]\nprotected = [\"a/b.md\"]\n")
        .expect("a relative protected path resolves");
    assert_eq!(cfg.protected, vec!["a/b.md"]);
}

#[test]
fn the_protected_paths_follow_the_docs_root() {
    let text = "preset = \"rust\"\n[docs]\nroot = \"doc\"\n";
    let cfg = resolve(text).expect("the file resolves");
    assert_eq!(
        cfg.protected,
        vec![
            "doc/STANDARDS.md",
            "doc/WORKFLOW.md",
            "docs/architecture.md"
        ]
    );

    let text = "preset = \"rust\"\n[docs]\nroot = \"doc\"\n\
                [watch]\nprotected = [\"other.md\"]\n";
    let cfg = resolve(text).expect("the file resolves");
    assert_eq!(cfg.protected, vec!["other.md"]);
}

#[test]
fn toolchain_detection_reads_the_marker_files() {
    for (marker, expected) in [
        ("Cargo.toml", RepoPreset::Rust),
        ("go.mod", RepoPreset::Go),
        ("pyproject.toml", RepoPreset::Python),
        ("package.json", RepoPreset::TypeScript),
    ] {
        let dir = tempfile::tempdir().expect("a temp dir");
        std::fs::write(dir.path().join(marker), "").expect("the marker is written");
        assert_eq!(
            detect_preset(dir.path()),
            Some(expected),
            "{marker} names its preset"
        );
    }

    let dir = tempfile::tempdir().expect("a temp dir");
    std::fs::write(dir.path().join("Cargo.toml"), "").expect("written");
    std::fs::write(dir.path().join("package.json"), "").expect("written");
    assert_eq!(detect_preset(dir.path()), Some(RepoPreset::Rust));

    let dir = tempfile::tempdir().expect("a temp dir");
    assert_eq!(detect_preset(dir.path()), None);

    assert_eq!(
        detect_preset(Path::new(env!("CARGO_MANIFEST_DIR"))),
        Some(RepoPreset::Rust)
    );
}

#[test]
fn an_executor_table_of_before_is_refused_with_what_to_do() {
    let found = refusals("preset = \"rust\"\n[executor]\nproject_id = \"28f9c994\"\n");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("delete the table"), "{found:?}");
}

#[test]
fn each_preset_text_resolves_back() {
    for preset in [
        RepoPreset::Rust,
        RepoPreset::Go,
        RepoPreset::Python,
        RepoPreset::TypeScript,
    ] {
        let text = generate_factory_toml(preset).expect("a toolchain's preset has gates");
        let gates = text.split_once("[gates]").expect("the gates").1;
        assert!(
            gates.contains("lint = "),
            "they are there to be changed: {text}"
        );
        let plain = format!("preset = \"{}\"\n", preset.as_str());
        assert_eq!(resolve_factory_repo(&text), resolve_factory_repo(&plain));
    }
    let refused = generate_factory_toml(RepoPreset::Custom).expect_err("it has none");
    assert!(refused.contains("[gates]"), "{refused}");
}

#[test]
fn a_missing_factory_toml_says_how_to_make_one() {
    let dir = tempfile::tempdir().expect("a temp dir");
    let found = load_factory_repo(dir.path()).expect_err("nothing is there");
    let joined = found.join("\n");
    assert!(
        joined.contains(".daemoneye/factory.toml"),
        "the refusal names the path: {found:?}"
    );
    assert!(
        joined.contains("daemoneye factory add"),
        "the refusal says how to make one: {found:?}"
    );

    let nested = dir.path().join(".daemoneye");
    std::fs::create_dir(&nested).expect("the dir is made");
    std::fs::write(nested.join("factory.toml"), rust_only()).expect("the file is written");
    let cfg = load_factory_repo(dir.path()).expect("a valid file loads");
    assert_eq!(cfg.preset, RepoPreset::Rust);
}

#[test]
fn a_watch_entry_that_matches_nothing_is_refused() {
    let load = |key: &str, entry: &str| {
        resolve_factory_repo(&format!(
            "preset = \"rust\"\n[watch]\n{key} = ['{entry}']\n"
        ))
    };
    for entry in ["docs/**", "docs/?.md", "!docs", "docs\\a", " docs", "docs "] {
        let refused = load("protected", entry).expect_err(entry).join("\n");
        assert!(refused.contains("not a plain path"), "{entry}: {refused}");
    }
    for entry in ["docs/design", "./docs/design/", "app/[id]/a b.md"] {
        assert_eq!(load("protected", entry).expect(entry).protected, [entry]);
    }
    for entry in ["crates/a/Cargo.toml", "./Cargo.toml", "*.toml"] {
        let refused = load("manifests", entry).expect_err(entry).join("\n");
        assert!(refused.contains("not a file name"), "{entry}: {refused}");
    }
    for entry in ["", ".", "!Cargo.toml"] {
        let refused = load("manifests", entry).expect_err(entry).join("\n");
        assert!(refused.contains("not a file name"), "{entry}: {refused}");
    }
    assert_eq!(load("manifests", "/abs").expect_err("absolute").len(), 1);
    assert!(load("manifests", "Cargo.toml").is_ok());
    // What the person did not write is not held against them there.
    assert!(resolve_factory_repo("preset = \"rust\"\n[docs]\nroot = 'docs?'\n").is_ok());
}

/// The format fix, the quick check and the test filter go with their gates.
#[test]
fn a_preset_helps_only_with_its_own_gates() {
    let aids = |text: &str| {
        let repo = resolve(text).expect("it resolves");
        [repo.fix, repo.check, repo.filter]
    };
    let rust = ["cargo fmt --all", "cargo check --all-targets", "{}"];
    assert_eq!(aids(&rust_only()), rust);
    assert_eq!(
        aids(
            "preset = \"custom\"\n[gates]\nformat = \"a\"\nbuild = \"b\"\nlint = \"c\"\ntest = \"d\"\n"
        ),
        ["", "", ""]
    );
    for preset in ["go", "python", "typescript"] {
        let aids = aids(&format!("preset = \"{preset}\"\n"));
        assert!(aids.iter().all(|aid| !aid.is_empty()), "{preset}: {aids:?}");
        assert!(aids[2].contains("{}"), "{preset}: {aids:?}");
    }
    for (gate, left) in [
        ("format", ["", rust[1], rust[2]]),
        ("build", [rust[0], "", rust[2]]),
        ("lint", rust),
        ("test", [rust[0], rust[1], ""]),
    ] {
        let own = aids(&format!(
            "preset = \"rust\"\n[gates]\n{gate} = \"make {gate}\"\n"
        ));
        assert_eq!(own, left, "{gate}");
    }
    // The preset's own command, written out, is no other one.
    let same = "preset = \"rust\"\n[gates]\ntest = \"cargo test\"\n";
    assert_eq!(aids(same), rust);
    let own =
        "preset = \"rust\"\n[gates]\nfix = \"\"\ncheck = \"just check\"\nfilter = \"-k {}\"\n";
    assert_eq!(aids(own), ["", "just check", "-k {}"]);
}

#[test]
fn a_filter_says_where_the_name_goes() {
    let said = refusals("preset = \"rust\"\n[gates]\nfilter = \"--only\"\n");
    assert!(said[0].contains("gates.filter `--only`"), "{said:?}");
}
