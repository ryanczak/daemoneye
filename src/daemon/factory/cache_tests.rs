use super::*;
use crate::config::{ByteSize, CloudProfile, SandboxProfile};

fn cache(dir: &Path, max: u64) -> BuildCache {
    BuildCache {
        dir: dir.join("repo/checks"),
        max,
    }
}

/// How many mounts each profile has.
fn mounts(config: &SandboxConfig) -> std::collections::BTreeMap<&str, usize> {
    let of = |(name, profile): (_, &SandboxProfile)| (String::as_str(name), profile.mounts.len());
    config.profile.iter().map(of).collect()
}

#[test]
fn each_repository_has_its_own_cache() {
    let mut config = Config::default();
    config.factory.workspace_root = "~/runs".into();
    let of = |config: &Config, repo: &str| {
        let cache = BuildCache::of(config, Path::new("/home/x"), Path::new(repo), Part::Checks);
        cache.map(|cache| cache.dir.to_string_lossy().into_owned())
    };
    let one = of(&config, "/a/a:b c").expect("a cache");
    assert!(one.starts_with("/home/x/runs/.cache/a-b-c-"), "{one}");
    assert!(one.ends_with("/checks"), "{one}");
    assert_eq!(of(&config, "/a/a:b c").as_ref(), Some(&one));
    assert_ne!(of(&config, "/b/a:b c").as_ref(), Some(&one));
    config.factory.sandboxes.cache_max = ByteSize::from_bytes(0);
    assert_eq!(of(&config, "/a/a:b c"), None);
}

#[test]
fn a_profile_gets_the_cache_and_keeps_its_own_words() {
    let (_guard, _home) = crate::test_home();
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache = cache(tmp.path(), 1 << 20);
    let mut config = SandboxConfig::default();
    // Built in, so it is not in the configuration.
    let with = cache.into_profile(&config, "factory");
    let profile = &with.profile["factory"];
    let [mount] = &profile.mounts[..] else {
        panic!("one mount: {:?}", profile.mounts);
    };
    assert_eq!(Path::new(&mount.host), cache.dir);
    assert_eq!((mount.path.as_str(), mount.writable), ("/cache", true));
    assert_eq!(profile.env["CARGO_TARGET_DIR"], "/cache/target");
    assert_eq!(profile.mixins, ["daemoneye-factory"]);
    assert!(cache.dir.is_dir());

    let mut own = SandboxProfile::default();
    own.env.insert("CARGO_HOME".into(), "/mine".into());
    config.profile.insert("own".into(), own);
    let with = cache.into_profile(&config, "own");
    assert_eq!(with.profile["own"].env["CARGO_HOME"], "/mine");
    assert_eq!(with.profile["own"].mounts.len(), 1);
}

#[test]
fn a_profile_with_no_room_for_the_cache_stays_as_it_is() {
    let (_guard, home) = crate::test_home();
    let tmp = tempfile::tempdir().expect("tempdir");
    let mut config = SandboxConfig::default();
    let cloudy = SandboxProfile {
        cloud: Some(CloudProfile::default()),
        ..Default::default()
    };
    let mut taken = SandboxProfile::default();
    taken.mounts.push(SandboxMount {
        host: "/srv".into(),
        path: "/cache/x".into(),
        writable: false,
    });
    config.profile.insert("sky".into(), cloudy);
    config.profile.insert("taken".into(), taken);
    let good = cache(tmp.path(), 1 << 20);
    for name in ["sky", "taken", "nope"] {
        let with = good.into_profile(&config, name);
        assert_eq!(mounts(&with), mounts(&config), "{name}");
        assert!(with.profile.values().all(|p| p.env.is_empty()));
    }
    assert!(!good.dir.exists());
    // Never in the daemon's own directory, wherever the runs are.
    let own = cache(&home.path().join(".daemoneye"), 1 << 20);
    let with = own.into_profile(&config, "factory");
    assert_eq!(mounts(&with), mounts(&config));
}

#[test]
fn a_cache_over_its_limit_is_emptied_and_nothing_else() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let other = tmp.path().join("other");
    std::fs::create_dir(&other).expect("mkdir");
    std::fs::write(other.join("kept"), vec![1; 300_000]).expect("write");
    let mode = |mode| std::fs::Permissions::from_mode(mode);
    std::fs::set_permissions(&other, mode(0o750)).expect("chmod");
    let cache = cache(tmp.path(), 200_000);
    let deep = cache.dir.join("a/b");
    std::fs::create_dir_all(&deep).expect("mkdir");
    std::fs::write(deep.join("one"), vec![1; 120_000]).expect("write");
    // Neither a second name nor a link's target counts.
    std::fs::hard_link(deep.join("one"), deep.join("two")).expect("link");
    std::os::unix::fs::symlink(&other, deep.join("away")).expect("symlink");
    cache.make_ready().expect("ready");
    assert!(deep.join("one").exists(), "it is under its limit");

    std::fs::write(deep.join("three"), vec![1; 120_000]).expect("write");
    std::fs::set_permissions(&deep, std::fs::Permissions::from_mode(0o500)).expect("chmod");
    cache.make_ready().expect("ready");
    let left = std::fs::read_dir(&cache.dir).expect("the cache").count();
    assert_eq!(left, 0);
    assert!(other.join("kept").exists(), "a link is not followed");
    let after = other.metadata().expect("other").mode() & 0o777;
    assert_eq!(after, 0o750, "nor are its target's permissions changed");
}

#[test]
fn a_directory_that_cannot_be_read_does_not_hide_its_size() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache = cache(tmp.path(), 200_000);
    let shut = cache.dir.join("shut");
    std::fs::create_dir_all(&shut).expect("mkdir");
    std::fs::write(shut.join("big"), vec![1; 900_000]).expect("write");
    std::fs::set_permissions(&shut, std::fs::Permissions::from_mode(0o000)).expect("chmod");
    cache.make_ready().expect("ready");
    assert!(!shut.exists(), "900 kB passed a limit of 200 kB");
}

#[test]
fn a_cache_that_goes_too_deep_is_not_used() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let cache = cache(tmp.path(), 200_000);
    let deep = cache.dir.join("d/".repeat(DEEPEST + 1));
    std::fs::create_dir_all(&deep).expect("mkdir");
    let said = cache.make_ready().expect_err("too deep");
    assert!(said.contains("too deep"), "{said}");
}

#[test]
fn emptying_follows_no_link_that_appears_meanwhile() {
    let tmp = tempfile::tempdir().expect("tempdir");
    let other = tmp.path().join("other");
    std::fs::create_dir(&other).expect("mkdir");
    std::fs::write(other.join("kept"), "x").expect("write");
    let shut = std::fs::Permissions::from_mode(0o500);
    std::fs::set_permissions(&other, shut).expect("chmod");
    // Any file is more than it may hold.
    let cache = cache(tmp.path(), 0);
    let stop = std::sync::atomic::AtomicBool::new(false);
    let relaxed = std::sync::atomic::Ordering::Relaxed;
    let mode = || other.metadata().expect("other").mode() & 0o777;
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // Both words of a swap can fail while the other side empties.
            let place = cache.dir.join("a");
            while !stop.load(relaxed) {
                let _ = std::fs::create_dir_all(&place);
                let _ = std::fs::write(place.join("file"), "x");
                let _ = std::fs::remove_file(place.join("file"));
                let _ = std::fs::remove_dir(&place);
                let _ = std::os::unix::fs::symlink(&other, &place);
                let _ = std::fs::remove_file(&place);
            }
        });
        let end = std::time::Instant::now() + std::time::Duration::from_secs(3);
        while std::time::Instant::now() < end && mode() == 0o500 {
            let _ = cache.make_ready();
        }
        stop.store(true, relaxed);
    });
    let after = mode();
    // Or the temporary directory cannot be removed.
    std::fs::set_permissions(&other, std::fs::Permissions::from_mode(0o700)).expect("chmod");
    assert_eq!(after, 0o500, "a directory outside the cache was changed");
    assert!(other.join("kept").exists());
}
