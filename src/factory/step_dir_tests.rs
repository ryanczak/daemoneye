// Included by `step_dir.rs` behind `#[cfg(test)]`, so this file is test code
// even though it has no `#[cfg(test)]` of its own.
use super::*;

fn a_step_dir() -> (tempfile::TempDir, StepDir) {
    let tmp = tempfile::tempdir().expect("tempdir");
    let dir = StepDir::open(tmp.path(), "p01-draft-1").expect("open");
    (tmp, dir)
}

#[test]
fn a_step_directory_keeps_its_records() {
    let (tmp, dir) = a_step_dir();
    assert!(
        tmp.path().join("steps/p01-draft-1").is_dir(),
        "the directory is there"
    );

    dir.write_brief("do the thing").expect("write brief");
    dir.write_start("abc123").expect("write start");
    dir.write_result(&StepRecord {
        outcome: OutcomeResult::Drafted {
            phase_id: "p03".into(),
            doc: "docs/dev/phase-03.md".into(),
        },
        cost_usd: 0.42,
        facts: None,
    })
    .expect("write result");

    let again = StepDir::open(tmp.path(), "p01-draft-1").expect("second open");
    assert_eq!(
        again.read_brief().expect("read brief").as_deref(),
        Some("do the thing"),
        "the brief reads back"
    );
    assert_eq!(
        again.read_start().expect("read start").as_deref(),
        Some("abc123"),
        "the start commit reads back"
    );
    assert_eq!(
        again.read_result().expect("read result"),
        Some(StepRecord {
            outcome: OutcomeResult::Drafted {
                phase_id: "p03".into(),
                doc: "docs/dev/phase-03.md".into(),
            },
            cost_usd: 0.42,
            facts: None,
        }),
        "the result reads back"
    );

    let empty = StepDir::open(tmp.path(), "p02-draft-1").expect("other step");
    assert!(
        empty.read_brief().expect("read brief").is_none(),
        "a missing brief is None"
    );
    assert!(
        empty.read_start().expect("read start").is_none(),
        "a missing start is None"
    );
    assert!(
        empty.read_result().expect("read result").is_none(),
        "a missing result is None"
    );

    let result_path = dir.path().join("result.json");
    std::fs::write(&result_path, "{not json").expect("damage result");
    let err = StepDir::open(tmp.path(), "p01-draft-1")
        .expect("third open")
        .read_result()
        .expect_err("a damaged result is an error");
    assert!(
        err.to_string()
            .contains(result_path.to_str().expect("utf-8")),
        "the error names the path: {err}"
    );
}

#[cfg(unix)]
#[test]
fn a_step_directory_is_private() {
    use std::os::unix::fs::PermissionsExt;
    let (tmp, dir) = a_step_dir();
    let mode = std::fs::metadata(dir.path())
        .expect("stat")
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o700, "mode 0700: {mode:o}");
    drop(tmp);
}

#[test]
fn a_step_refuses_an_id_outside_a_z0_9_dash() {
    let tmp = tempfile::tempdir().expect("tempdir");
    for bad in ["../x", "", "P01"] {
        let err = StepDir::open(tmp.path(), bad)
            .err()
            .unwrap_or_else(|| panic!("step id {bad:?} is refused"));
        assert!(
            !tmp.path().join("steps").join(bad).exists(),
            "no directory for {bad:?}"
        );
        assert!(
            err.to_string().contains(bad),
            "the error names the id: {err}"
        );
    }
}

#[test]
fn the_drop_patch_number_starts_free_and_counts_up() {
    let (_tmp, dir) = a_step_dir();
    assert_eq!(dir.next_drop_number(), 1, "the first free number is 1");
    std::fs::write(dir.drop_patch_path(1), b"one").expect("write");
    assert_eq!(dir.next_drop_number(), 2);
    std::fs::write(dir.drop_patch_path(2), b"two").expect("write");
    assert_eq!(dir.next_drop_number(), 3);
}
