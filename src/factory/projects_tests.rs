use super::*;

fn repo(parent: &Path, name: &str) -> std::path::PathBuf {
    let repo = parent.join(name);
    std::fs::create_dir_all(&repo).expect("mkdir");
    repo
}

#[test]
fn a_repository_is_registered_once_under_its_directorys_name() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("factory");
    assert_eq!(load(&root), Ok(vec![]), "none yet");
    let app = repo(dir.path(), "a/My App");
    let first = register(&root, &app, None).expect("registered");
    assert_eq!(first.name, "my-app");
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&app, &link).expect("link");
    assert_eq!(register(&root, &link, None), Ok(first.clone()));
    let other = repo(dir.path(), "b/my-app");
    let second = register(&root, &other, None).expect("registered");
    assert_eq!(second.name, "my-app-2");
    let all = load(&root).expect("loads");
    assert_eq!(all, [first.clone(), second]);
    assert_eq!(find(&all, "My-App"), Some(&first));
    assert_eq!(of_repo(&all, &first.repo), Some(&first));
    assert_eq!(find(&all, "nope"), None);
}

#[test]
fn a_chosen_name_must_be_free_and_fit() {
    let dir = tempfile::tempdir().expect("tempdir");
    let app = repo(dir.path(), "app");
    let web = repo(dir.path(), "web");
    for bad in [
        "",
        "-x",
        "a b",
        "App",
        "a/b",
        "status",
        "r20261227-101500-ab12",
    ] {
        let refused = register(dir.path(), &app, Some(bad));
        assert!(refused.is_err(), "{bad:?}");
    }
    assert!(register(dir.path(), &app, Some(&"x".repeat(41))).is_err());
    register(dir.path(), &app, Some("shop")).expect("registered");
    let refused = register(dir.path(), &web, Some("shop")).expect_err("taken");
    assert!(refused.contains("/app"), "{refused}");
    let refused = register(dir.path(), &app, Some("other")).expect_err("has one");
    assert!(refused.contains("shop"), "{refused}");
    assert_eq!(load(dir.path()).expect("loads").len(), 1);
}

#[test]
fn every_directory_gets_a_name_that_fits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let long = "x".repeat(80);
    for (directory, name) in [
        ("status", "status-2"),
        ("___", "project"),
        ("r20261227-101500-ab12", "project-2"),
        ("Größe", "gr--e"),
        (long.as_str(), &long[..34]),
    ] {
        let given = register(dir.path(), &repo(dir.path(), directory), None).expect(directory);
        assert_eq!(given.name, name);
        assert_eq!(check_name(&given.name), Ok(()));
    }
}

#[test]
fn a_registry_that_cannot_be_read_is_not_written_over() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join(FILE);
    std::fs::write(&file, "[{\"name\": ").expect("write");
    let refused = register(dir.path(), &repo(dir.path(), "app"), None).expect_err("torn");
    assert!(refused.contains("projects.json"), "{refused}");
    let left = std::fs::read_to_string(&file).expect("read");
    assert_eq!(left, "[{\"name\": ");
}

#[test]
fn writers_at_one_time_lose_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("factory");
    std::thread::scope(|scope| {
        for n in 0..16 {
            let (root, app) = (&root, repo(dir.path(), &format!("{n}/app")));
            scope.spawn(move || register(root, &app, None).expect("registered"));
        }
    });
    let mut names: Vec<_> = load(&root).expect("loads");
    names.sort_by(|a, b| a.name.cmp(&b.name));
    names.dedup_by(|a, b| a.name == b.name);
    assert_eq!(names.len(), 16);
}
