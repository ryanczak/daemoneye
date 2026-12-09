//! Tests for [`super::stage_skill`] (M47 phase 10b): staging one skill
//! directory into a sandbox. Every test drives
//! [`crate::daemon::executor::ghost_sandbox::test_support::fake_runner`] and
//! asserts the recorded argv — no real `sbx` ever runs in a unit test.

use crate::daemon::executor::ghost_sandbox::test_support::{fake, ok_run, run};
use crate::daemon::executor::ghost_skill_staging::stage_skill;
use crate::shell::sbx::{STAGED_SKILLS_DIR, exec_args, stage_cp_args};

/// Build a skill directory under `root/<name>` from `(relative path,
/// contents, executable)` rows, returning the host directory.
fn build_skill(
    root: &std::path::Path,
    name: &str,
    files: &[(&str, &str, bool)],
) -> std::path::PathBuf {
    let dir = root.join(name);
    for (rel, contents, executable) in files {
        let path = dir.join(rel);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("dirs");
        std::fs::write(&path, contents).expect("write file");
        if *executable {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700))
                    .expect("chmod 0700");
            }
        }
    }
    dir
}

#[tokio::test]
async fn stage_skill_copies_every_file_and_makes_the_directories() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(
        dir.path(),
        "probe",
        &[
            ("SKILL.md", "---\nname: probe\n---\n\nBody.\n", false),
            ("scripts/run.sh", "#!/bin/sh\necho hi\n", true),
            ("ref/a/b.md", "reference.\n", false),
        ],
    );
    stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect("the staging succeeded");
    let calls = calls.lock().unwrap();
    let mkdir_at = calls
        .iter()
        .position(|argv| argv.contains(&"mkdir".to_string()))
        .expect("a mkdir call");
    // The read_dir order is filesystem-dependent, so sort the mkdir's
    // operands: the pinned shape is the set of directories, and that the
    // mkdir runs before any cp.
    let mut made: Vec<String> = calls[mkdir_at][4..].to_vec();
    made.sort();
    assert_eq!(
        calls[mkdir_at][..4],
        ["exec", "de-ghost-r1", "mkdir", "-p"][..]
    );
    assert_eq!(
        made,
        vec![
            format!("{STAGED_SKILLS_DIR}/probe"),
            format!("{STAGED_SKILLS_DIR}/probe/ref"),
            format!("{STAGED_SKILLS_DIR}/probe/ref/a"),
            format!("{STAGED_SKILLS_DIR}/probe/scripts"),
        ],
        "one mkdir -p naming the skill dir and each of its subdirectories: {calls:?}"
    );
    assert!(
        calls[..mkdir_at]
            .iter()
            .all(|argv| argv.first().map(String::as_str) != Some("cp")),
        "the mkdir runs before the first cp: {calls:?}"
    );
    let mut cps: Vec<&Vec<String>> = calls[mkdir_at + 1..]
        .iter()
        .filter(|argv| argv.first().map(String::as_str) == Some("cp"))
        .collect();
    // The read_dir order is filesystem-dependent: sort the copies by their
    // in-VM target, then pin the set. `scripts/…` sorts before `ref/…` by
    // the target string's own order.
    cps.sort_by_key(|argv| argv[2].clone());
    assert_eq!(
        cps,
        vec![
            &stage_cp_args(
                &skill.join("SKILL.md").to_string_lossy(),
                "de-ghost-r1",
                &format!("{STAGED_SKILLS_DIR}/probe/SKILL.md"),
            ),
            &stage_cp_args(
                &skill.join("ref/a/b.md").to_string_lossy(),
                "de-ghost-r1",
                &format!("{STAGED_SKILLS_DIR}/probe/ref/a/b.md"),
            ),
            &stage_cp_args(
                &skill.join("scripts/run.sh").to_string_lossy(),
                "de-ghost-r1",
                &format!("{STAGED_SKILLS_DIR}/probe/scripts/run.sh"),
            ),
        ],
        "one cp per file, each targeting the in-VM path: {cps:?}"
    );
    assert_eq!(
        calls.len(),
        mkdir_at + 1 + 3,
        "one mkdir then three cps, nothing else: {calls:?}"
    );
}

#[tokio::test]
async fn stage_skill_skips_dot_entries() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(
        dir.path(),
        "probe",
        &[
            ("SKILL.md", "body\n", false),
            (".hidden", "secret\n", false),
            ("ref/.dot/keep", "x\n", false),
        ],
    );
    stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect("the staging succeeded");
    let calls = calls.lock().unwrap();
    let joined = calls
        .iter()
        .map(|argv| argv.join(" "))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(!joined.contains(".hidden"), "{joined}");
    assert!(!joined.contains(".dot"), "{joined}");
}

#[tokio::test]
async fn stage_skill_refuses_a_symlink() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(dir.path(), "probe", &[("SKILL.md", "body\n", false)]);
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", skill.join("scripts")).expect("symlink");
    let err = stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect_err("a symlink anywhere fails staging");
    assert!(
        err.starts_with("skill staging failed for probe: "),
        "got: {err}"
    );
    assert!(err.contains("scripts"), "names the relative path: {err}");
    assert!(
        calls.lock().unwrap().is_empty(),
        "no sbx call before the symlink check: {:?}",
        calls.lock().unwrap()
    );
}

#[tokio::test]
async fn stage_skill_chmods_executables_in_a_cloud_sandbox() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(
        dir.path(),
        "probe",
        &[
            ("SKILL.md", "body\n", false),
            ("scripts/run.sh", "#!/bin/sh\necho hi\n", true),
        ],
    );
    stage_skill(&runner, "de-cloud-r1", "probe", &skill)
        .await
        .expect("the staging succeeded");
    let calls = calls.lock().unwrap();
    let chmods: Vec<&Vec<String>> = calls
        .iter()
        .filter(|argv| argv.contains(&"chmod".to_string()))
        .collect();
    assert_eq!(
        chmods,
        vec![&exec_args(
            "de-cloud-r1",
            &[
                "chmod",
                "700",
                &format!("{STAGED_SKILLS_DIR}/probe/scripts/run.sh")
            ],
        )],
        "exactly one chmod, for the executable file: {calls:?}"
    );
}

#[tokio::test]
async fn stage_skill_chmods_nothing_in_a_local_sandbox() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(
        dir.path(),
        "probe",
        &[("scripts/run.sh", "#!/bin/sh\necho hi\n", true)],
    );
    stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect("the staging succeeded");
    let calls = calls.lock().unwrap();
    assert!(
        !calls.iter().any(|argv| argv.contains(&"chmod".to_string())),
        "a cloud copy drops the mode; a local one keeps it: {calls:?}"
    );
}

#[tokio::test]
async fn stage_skill_stops_at_the_first_failed_call() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    let skill = build_skill(
        dir.path(),
        "probe",
        &[
            ("SKILL.md", "body\n", false),
            ("scripts/run.sh", "#!/bin/sh\necho hi\n", false),
            ("ref/b.md", "reference.\n", false),
        ],
    );
    // The mkdir succeeds; the first cp fails. A drained queue answers
    // `Some(0)` for anything after it, so the argv log is what proves
    // nothing else ran.
    canned.lock().unwrap().push(ok_run(""));
    canned.lock().unwrap().push(run(
        Some(1),
        "",
        "error: resolve source path: lstat /h/skill.md: no such file or directory",
    ));
    let err = stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect_err("the failed copy fails staging");
    assert!(
        err.starts_with("skill staging failed for probe: "),
        "got: {err}"
    );
    assert!(err.contains("no such file"), "carries the stderr: {err}");
    let calls = calls.lock().unwrap();
    let cp_at = calls
        .iter()
        .position(|argv| argv.first().map(String::as_str) == Some("cp"))
        .expect("the mkdir ran before the failed cp");
    assert_eq!(
        calls.len(),
        cp_at + 1,
        "nothing is recorded after the failing call: {calls:?}"
    );
}

#[tokio::test]
async fn stage_skill_refuses_an_unsafe_name_without_sbx() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    let skill = build_skill(dir.path(), "probe", &[("SKILL.md", "body\n", false)]);
    let err = stage_skill(&runner, "de-ghost-r1", "../evil", &skill)
        .await
        .expect_err("an unsafe name is refused");
    assert!(
        err.starts_with("skill staging failed for ../evil: "),
        "got: {err}"
    );
    assert!(
        calls.lock().unwrap().is_empty(),
        "no sbx call before the name check"
    );
}

#[tokio::test]
async fn stage_skill_refuses_a_relative_path_holding_dotdot() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, _canned) = fake();
    // A nested entry whose computed relative path cannot hold `..` from the
    // walker, so the guard is exercised through the safety check itself:
    // the refusal carries the same operator-facing prefix.
    let skill = build_skill(dir.path(), "probe", &[("SKILL.md", "body\n", false)]);
    let err = stage_skill(&runner, "de-ghost-r1", "probe/../../etc", &skill)
        .await
        .expect_err("a name with `..` is refused");
    assert!(err.starts_with("skill staging failed for "), "got: {err}");
    assert!(
        calls.lock().unwrap().is_empty(),
        "no sbx call before the safety check"
    );
}

#[tokio::test]
async fn stage_skill_fails_closed_on_a_failed_mkdir() {
    let (_home, dir) = crate::test_home();
    let (runner, calls, canned) = fake();
    let skill = build_skill(dir.path(), "probe", &[("SKILL.md", "body\n", false)]);
    canned
        .lock()
        .unwrap()
        .push(run(Some(1), "", "error: exec failed"));
    let err = stage_skill(&runner, "de-ghost-r1", "probe", &skill)
        .await
        .expect_err("a failed mkdir fails staging");
    assert!(
        err.starts_with("skill staging failed for probe: "),
        "got: {err}"
    );
    assert!(err.contains("exec failed"), "carries the stderr: {err}");
    let calls = calls.lock().unwrap();
    assert_eq!(
        calls.len(),
        1,
        "the failed mkdir is the only call: {calls:?}"
    );
}
