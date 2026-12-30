use crate::config::resolve_factory_repo;
use crate::factory::diffcheck::{check, check_work, names_no_dependency};
use crate::factory::ledger::{ParkGate, StepKind};

fn config() -> crate::config::RepoConfig {
    resolve_factory_repo(
        "preset = \"custom\"\n\
         [watch]\n\
         manifests = [\"Cargo.toml\"]\n\
         [gates]\n\
         format = \"true\"\n\
         build = \"true\"\n\
         lint = \"true\"\n\
         test = \"true\"\n",
    )
    .expect("custom resolves")
}

#[test]
fn the_diff_checks_name_their_park() {
    let config = config();

    let (gate, why) =
        check(StepKind::Review, &["src/x.rs".to_string()], &config).expect("review parks");
    assert_eq!(gate, ParkGate::Blocker);
    assert_eq!(why, "the reviewer changed 1 file(s): src/x.rs");

    let (gate, _) =
        check(StepKind::Draft, &["src/x.rs".to_string()], &config).expect("draft leaves docs");
    assert_eq!(gate, ParkGate::ContractDoc);

    assert_eq!(
        check(StepKind::Draft, &["docs/dev/p.md".to_string()], &config),
        None
    );

    assert_eq!(
        check(StepKind::Draft, &["docs/devx/a.md".to_string()], &config).map(|(g, _)| g),
        Some(ParkGate::ContractDoc),
        "docs/devx is not under docs/dev"
    );

    let (gate, why) = check(
        StepKind::Dispatch,
        &["crates/a/Cargo.toml".to_string()],
        &config,
    )
    .expect("manifest parks");
    assert_eq!(gate, ParkGate::Dependency);
    assert_eq!(why, "a dependency manifest changed: crates/a/Cargo.toml");

    let protected = format!("{}/STANDARDS.md", config.docs_root);
    let (gate, why) = check(
        StepKind::Dispatch,
        &[format!("{}/STANDARDS.md", config.docs_root)],
        &config,
    )
    .expect("protected parks");
    assert_eq!(gate, ParkGate::ContractDoc);
    assert_eq!(why, format!("a protected path changed: {protected}"));

    assert_eq!(
        check(StepKind::Dispatch, &["src/lib.rs".to_string()], &config),
        None
    );

    let five = ["a.rs", "b.rs", "c.rs", "d.rs", "e.rs"]
        .iter()
        .map(|s| s.to_string())
        .collect::<Vec<_>>();
    let (_, why) = check(StepKind::Review, &five, &config).expect("five paths park");
    assert!(why.ends_with("and 2 more"), "tail: {why}");
    assert!(why.contains("a.rs, b.rs, c.rs"), "head: {why}");
}

#[test]
fn a_protected_directory_protects_what_is_in_it() {
    let mut config = resolve_factory_repo("preset = \"rust\"\n").expect("resolves");
    for (entry, path, parks) in [
        ("docs/design", "docs/design/a/x.md", true),
        ("docs/design/", "docs/design/x.md", true),
        ("./docs/design/x.md", "docs/design/x.md", true),
        ("docs/design", "docs/designs.md", false),
        ("docs/design/x.md", "docs/design/y.md", false),
    ] {
        config.protected = vec![entry.to_string()];
        let found = check(StepKind::Dispatch, &[path.to_string()], &config);
        let gate = found.map(|(gate, _)| gate);
        assert_eq!(
            gate,
            parks.then_some(ParkGate::ContractDoc),
            "{entry} {path}"
        );
    }
}

#[test]
fn a_first_manifest_without_a_dependency_asks_nobody() {
    let config = resolve_factory_repo("preset = \"rust\"\n").expect("resolves");
    let paths = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let gate = |step, names: &[&str], none: &[&str]| {
        check_work(step, &paths(names), &config, |path| none.contains(&path))
    };
    let both = ["Cargo.lock", "Cargo.toml", "src/main.rs"];
    assert_eq!(
        gate(StepKind::Dispatch, &both, &["Cargo.lock", "Cargo.toml"]),
        None
    );
    let (asks, why) = gate(StepKind::Dispatch, &both, &["Cargo.toml"]).expect("the lock asks");
    assert_eq!(asks, ParkGate::Dependency);
    assert!(why.ends_with("Cargo.lock"), "{why}");
    // It answers for no other rule.
    let step = gate(StepKind::Escalate, &both, &both).map(|(g, _)| g);
    assert_eq!(step, Some(ParkGate::ContractDoc));
    let protected = ["Cargo.toml", "docs/architecture.md"];
    let step = gate(StepKind::Dispatch, &protected, &protected).map(|(g, _)| g);
    assert_eq!(step, Some(ParkGate::ContractDoc));
}

#[test]
fn a_manifest_names_no_dependency_only_when_that_is_sure() {
    let package = "[package]\nname = \"a\"\nversion = \"0.1.0\"\n";
    for (name, text, sure) in [
        ("Cargo.toml", "", true),
        ("Cargo.toml", "[dependencies]\n[dev-dependencies]\n", true),
        ("Cargo.toml", "[dependencies]\nserde = \"1\"\n", false),
        ("Cargo.toml", "dependencies.serde = \"1\"\n", false),
        ("Cargo.toml", "[dev-dependencies]\nserde = \"1\"\n", false),
        ("Cargo.toml", "[build_dependencies]\ncc = \"1\"\n", false),
        (
            "Cargo.toml",
            "[target.'cfg(unix)'.dependencies]\nlibc = \"1\"\n",
            false,
        ),
        (
            "Cargo.toml",
            "[workspace.dependencies]\nserde = \"1\"\n",
            false,
        ),
        (
            "Cargo.toml",
            "[patch.crates-io]\nx = { path = \"x\" }\n",
            false,
        ),
        (
            "Cargo.toml",
            "[replace]\n\"x:1.0.0\" = { path = \"x\" }\n",
            false,
        ),
        ("Cargo.toml", "[workspace]\nmembers = [\"a\"]\n", true),
        ("Cargo.toml", "[workspace]\nmembers = [\"../a\"]\n", false),
        ("Cargo.toml", "[lib]\npath = \"/x/lib.rs\"\n", false),
        ("Cargo.toml", "[dependencies\n", false),
        (
            "Cargo.lock",
            "version = 4\n[[package]]\nname = \"a\"\nversion = \"0.1.0\"\n",
            true,
        ),
        (
            "Cargo.lock",
            "[[package]]\nname = \"a\"\n[[package]]\nname = \"b\"\nsource = \"registry+x\"\n",
            false,
        ),
        ("Cargo.lock", "package = \"a\"\n", false),
        ("package.json", "{}", false),
        ("pyproject.toml", "[project]\n", false),
    ] {
        let text = match name == "Cargo.toml" {
            true => format!("{text}\n{package}"),
            false => text.to_string(),
        };
        assert_eq!(names_no_dependency(name, &text), sure, "{name}: {text}");
    }
}
