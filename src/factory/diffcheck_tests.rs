use crate::config::resolve_factory_repo;
use crate::factory::diffcheck::check;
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
