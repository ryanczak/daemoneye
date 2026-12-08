//! Tests for the archive extraction: archives built here with
//! `zip::ZipWriter`, `tar::Builder` and `flate2::write::GzEncoder`,
//! extracted into a subdirectory of a held temp dir.

use std::fs;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::{ArchiveKind, Caps, extract_archive};
use crate::skills::install::Refusal;

/// A temp dir holding the archive and the extraction target `out/`.
struct Bed {
    dir: tempfile::TempDir,
}

impl Bed {
    fn new() -> Self {
        Bed {
            dir: tempfile::Builder::new()
                .prefix("de_extract_test_")
                .tempdir()
                .expect("temp dir"),
        }
    }

    fn out(&self) -> PathBuf {
        let out = self.dir.path().join("work").join("out");
        fs::create_dir_all(&out).expect("out");
        out
    }

    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.dir.path().join(name);
        fs::write(&path, bytes).expect("archive");
        path
    }

    /// Nothing named `name` exists anywhere under the temp dir outside
    /// the extraction target.
    fn nothing_escaped(&self, name: &str) -> bool {
        fn walk(dir: &Path, skip: &Path, name: &str) -> bool {
            for entry in fs::read_dir(dir).expect("read dir").flatten() {
                let path = entry.path();
                if path == skip {
                    continue;
                }
                if entry.file_name() == name {
                    return false;
                }
                if path.is_dir() && !path.is_symlink() && !walk(&path, skip, name) {
                    return false;
                }
            }
            true
        }
        let out = self.dir.path().join("work").join("out");
        walk(self.dir.path(), &out, name)
    }
}

const CAPS: Caps = Caps {
    files: 100,
    bytes: 1 << 20,
};

/// A zip of `(name, body, mode)` files.
fn zip_of(files: &[(&str, &[u8], u32)]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, body, mode) in files {
            let options = zip::write::SimpleFileOptions::default().unix_permissions(*mode);
            w.start_file(*name, options).expect("start file");
            w.write_all(body).expect("write");
        }
        w.finish().expect("finish");
    }
    buf.into_inner()
}

/// A gzip-compressed tar of raw headers: each entry's name is written
/// into the header's bytes as is, so `..` and absolute names survive.
fn tar_gz_of(entries: &[(&str, tar::EntryType, &[u8], u32)]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, kind, body, mode) in entries {
        let mut header = tar::Header::new_gnu();
        let raw = name.as_bytes();
        header.as_old_mut().name[..raw.len()].copy_from_slice(raw);
        header.set_size(body.len() as u64);
        header.set_mode(*mode);
        header.set_entry_type(*kind);
        if matches!(kind, tar::EntryType::Symlink | tar::EntryType::Link) {
            header.set_link_name("target").expect("link name");
        }
        header.set_cksum();
        builder.append(&header, *body).expect("append");
    }
    let tar = builder.into_inner().expect("tar");
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).expect("gzip");
    gz.finish().expect("gzip finish")
}

fn refused(archive: &Path, kind: ArchiveKind, out: &Path, caps: Caps) -> String {
    match extract_archive(archive, kind, out, caps) {
        Ok(outcome) => panic!("expected a refusal, extracted {outcome:?}"),
        Err(Refusal(message)) => message,
    }
}

fn mode_of(path: &Path) -> u32 {
    fs::metadata(path).expect("metadata").permissions().mode() & 0o7777
}

#[test]
fn archive_kinds_come_from_the_suffix() {
    assert_eq!(ArchiveKind::from_name("a.zip"), Some(ArchiveKind::Zip));
    assert_eq!(ArchiveKind::from_name("a.SKILL"), Some(ArchiveKind::Zip));
    assert_eq!(ArchiveKind::from_name("a.tar.gz"), Some(ArchiveKind::TarGz));
    assert_eq!(ArchiveKind::from_name("a.TGZ"), Some(ArchiveKind::TarGz));
    assert_eq!(ArchiveKind::from_name("a.tar"), None);
    assert_eq!(ArchiveKind::from_name("SKILL.md"), None);
}

#[test]
fn a_zip_extracts_files_and_keeps_modes() {
    let bed = Bed::new();
    let archive = bed.write(
        "s.zip",
        &zip_of(&[
            ("probe/SKILL.md", b"---\nname: probe\n---\n", 0o644),
            ("./probe/scripts/run.sh", b"echo hi\n", 0o755),
        ]),
    );
    let out = bed.out();
    let outcome = extract_archive(&archive, ArchiveKind::Zip, &out, CAPS).expect("extract");
    assert_eq!(outcome.files, 2);
    assert!(outcome.offenders.is_empty(), "{outcome:?}");
    assert_eq!(
        fs::read_to_string(out.join("probe/SKILL.md")).expect("SKILL.md"),
        "---\nname: probe\n---\n"
    );
    assert_eq!(mode_of(&out.join("probe/scripts/run.sh")), 0o755);
    assert_eq!(mode_of(&out.join("probe/SKILL.md")), 0o644);
}

#[test]
fn a_tar_gz_extracts_files_and_masks_modes() {
    let bed = Bed::new();
    let archive = bed.write(
        "s.tgz",
        &tar_gz_of(&[
            ("probe/", tar::EntryType::Directory, b"", 0o755),
            ("probe/SKILL.md", tar::EntryType::Regular, b"body\n", 0o644),
            ("probe/suid", tar::EntryType::Regular, b"x", 0o4755),
            ("probe/locked", tar::EntryType::Regular, b"y", 0o000),
        ]),
    );
    let out = bed.out();
    let outcome = extract_archive(&archive, ArchiveKind::TarGz, &out, CAPS).expect("extract");
    assert_eq!(outcome.files, 3);
    assert_eq!(outcome.bytes, 7);
    assert_eq!(mode_of(&out.join("probe/suid")), 0o755, "setuid is dropped");
    assert_eq!(
        mode_of(&out.join("probe/locked")),
        0o600,
        "owner read and write are added"
    );
    assert_eq!(
        fs::read_to_string(out.join("probe/SKILL.md")).expect("SKILL.md"),
        "body\n"
    );
}

#[test]
fn archive_traversal_entries_are_refused() {
    for (name, escaped, needle) in [
        ("../evil", "evil", "`..`"),
        ("/abs", "abs", "absolute"),
        ("a\\b", "b", "backslash"),
        ("probe/../../evil", "evil", "`..`"),
    ] {
        let bed = Bed::new();
        let archive = bed.write("s.zip", &zip_of(&[(name, b"x", 0o644)]));
        let message = refused(&archive, ArchiveKind::Zip, &bed.out(), CAPS);
        assert!(message.contains(needle), "zip {name:?}: {message}");
        assert!(bed.nothing_escaped(escaped), "zip {name:?} wrote {escaped}");
        assert!(
            !Path::new("/abs").exists(),
            "nothing at the filesystem root"
        );
    }
    for (name, escaped, needle) in [("../evil", "evil", "`..`"), ("/abs", "abs", "absolute")] {
        let bed = Bed::new();
        let archive = bed.write(
            "s.tar.gz",
            &tar_gz_of(&[(name, tar::EntryType::Regular, b"x", 0o644)]),
        );
        let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), CAPS);
        assert!(message.contains(needle), "tar {name:?}: {message}");
        assert!(bed.nothing_escaped(escaped), "tar {name:?} wrote {escaped}");
    }
}

#[test]
fn archive_links_and_devices_are_recorded_not_written() {
    let bed = Bed::new();
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        w.start_file("probe/SKILL.md", options).expect("start");
        w.write_all(b"body").expect("write");
        w.add_symlink("probe/link", "/etc/hostname", options)
            .expect("symlink");
        w.finish().expect("finish");
    }
    let archive = bed.write("s.zip", &buf.into_inner());
    let out = bed.out();
    let outcome = extract_archive(&archive, ArchiveKind::Zip, &out, CAPS).expect("extract");
    assert_eq!(outcome.offenders, vec!["probe/link".to_string()]);
    assert!(out.join("probe/link").symlink_metadata().is_err());

    let bed = Bed::new();
    let archive = bed.write(
        "s.tgz",
        &tar_gz_of(&[
            ("probe/SKILL.md", tar::EntryType::Regular, b"body", 0o644),
            ("probe/sym", tar::EntryType::Symlink, b"", 0o777),
            ("probe/hard", tar::EntryType::Link, b"", 0o644),
            ("probe/fifo", tar::EntryType::Fifo, b"", 0o644),
            ("probe/chr", tar::EntryType::Char, b"", 0o644),
        ]),
    );
    let out = bed.out();
    let outcome = extract_archive(&archive, ArchiveKind::TarGz, &out, CAPS).expect("extract");
    assert_eq!(
        outcome.offenders,
        ["probe/chr", "probe/fifo", "probe/hard", "probe/sym"].map(String::from)
    );
    for name in ["sym", "hard", "fifo", "chr"] {
        assert!(
            out.join("probe").join(name).symlink_metadata().is_err(),
            "{name}"
        );
    }
}

#[test]
fn an_encrypted_zip_entry_is_refused() {
    let bed = Bed::new();
    let mut bytes = zip_of(&[("probe/SKILL.md", b"body", 0o644)]);
    // Set the general-purpose "encrypted" bit in the local header (at
    // offset 6) and in the central directory header (offset 8).
    bytes[6] |= 1;
    let central = bytes
        .windows(4)
        .position(|w| w == [0x50, 0x4b, 0x01, 0x02])
        .expect("central directory");
    bytes[central + 8] |= 1;
    let archive = bed.write("s.zip", &bytes);
    let message = refused(&archive, ArchiveKind::Zip, &bed.out(), CAPS);
    assert!(
        message.contains("encrypted") || message.contains("password"),
        "{message}"
    );
}

#[test]
fn archive_caps_are_enforced() {
    let two_files: &[(&str, &[u8], u32)] = &[("a", b"1", 0o644), ("b", b"2", 0o644)];
    let one_file_cap = Caps {
        files: 1,
        bytes: 1 << 20,
    };
    let big = vec![b'z'; 4096];
    let small_bytes = Caps {
        files: 100,
        bytes: 1000,
    };

    let bed = Bed::new();
    let archive = bed.write("files.zip", &zip_of(two_files));
    let message = refused(&archive, ArchiveKind::Zip, &bed.out(), one_file_cap);
    assert!(
        message.contains("files") || message.contains("entries"),
        "{message}"
    );

    let bed = Bed::new();
    let archive = bed.write("bytes.zip", &zip_of(&[("big", &big, 0o644)]));
    let message = refused(&archive, ArchiveKind::Zip, &bed.out(), small_bytes);
    assert!(message.contains("bytes"), "{message}");

    let bed = Bed::new();
    let archive = bed.write(
        "files.tgz",
        &tar_gz_of(&[
            ("a", tar::EntryType::Regular, b"1", 0o644),
            ("b", tar::EntryType::Regular, b"2", 0o644),
        ]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), one_file_cap);
    assert!(message.contains("files"), "{message}");

    let bed = Bed::new();
    let archive = bed.write(
        "bytes.tgz",
        &tar_gz_of(&[("big", tar::EntryType::Regular, &big, 0o644)]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), small_bytes);
    assert!(message.contains("bytes"), "{message}");

    // Several entries that each fit but together do not.
    let bed = Bed::new();
    let chunk = vec![b'y'; 600];
    let archive = bed.write(
        "sum.tgz",
        &tar_gz_of(&[
            ("a", tar::EntryType::Regular, &chunk, 0o644),
            ("b", tar::EntryType::Regular, &chunk, 0o644),
        ]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), small_bytes);
    assert!(message.contains("bytes"), "{message}");
}

#[test]
fn a_duplicate_archive_entry_is_refused() {
    let bed = Bed::new();
    let archive = bed.write(
        "dup.tgz",
        &tar_gz_of(&[
            ("probe/SKILL.md", tar::EntryType::Regular, b"one", 0o644),
            ("probe/SKILL.md", tar::EntryType::Regular, b"two", 0o644),
        ]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), CAPS);
    assert!(message.contains("twice"), "{message}");

    // A file where a directory goes.
    let bed = Bed::new();
    let archive = bed.write(
        "clash.tgz",
        &tar_gz_of(&[
            ("probe", tar::EntryType::Regular, b"file", 0o644),
            ("probe/SKILL.md", tar::EntryType::Regular, b"x", 0o644),
        ]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), CAPS);
    assert!(message.contains("under the file"), "{message}");
}

#[test]
fn a_corrupt_archive_is_refused() {
    let bed = Bed::new();
    let junk = b"this is not an archive at all".repeat(20);
    let zip = bed.write("junk.zip", &junk);
    let message = refused(&zip, ArchiveKind::Zip, &bed.out(), CAPS);
    assert!(
        message.contains("zip archive could not be read"),
        "{message}"
    );
    let tgz = bed.write("junk.tgz", &junk);
    let message = refused(&tgz, ArchiveKind::TarGz, &bed.out(), CAPS);
    assert!(
        message.contains("tar.gz archive could not be read"),
        "{message}"
    );

    // An entry type outside the list (here an unknown `Z`) is refused.
    let bed = Bed::new();
    let archive = bed.write(
        "sparse.tgz",
        &tar_gz_of(&[("s", tar::EntryType::new(b'Z'), b"", 0o644)]),
    );
    let message = refused(&archive, ArchiveKind::TarGz, &bed.out(), CAPS);
    assert!(message.contains("unsupported type"), "{message}");
}

// the archive source through the pipeline -----------------------------------

fn skill_md(body: &str) -> String {
    format!("---\nname: probe\ndescription: An archive test skill.\n---\n{body}\n")
}

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The skills dir and the quarantine root inside the bed's temp dir.
fn roots(bed: &Bed) -> (PathBuf, PathBuf) {
    let skills = bed.dir.path().join("skills");
    let quarantine = bed.dir.path().join("var").join("skills-quarantine");
    fs::create_dir_all(&skills).expect("skills");
    fs::create_dir_all(&quarantine).expect("quarantine");
    (skills, quarantine)
}

fn is_empty(dir: &Path) -> bool {
    fs::read_dir(dir).expect("read dir").count() == 0
}

#[test]
fn archive_specs_parse() {
    use crate::skills::install::Source;
    let bed = Bed::new();
    for (name, kind) in [
        ("a.zip", ArchiveKind::Zip),
        ("a.skill", ArchiveKind::Zip),
        ("A.SKILL", ArchiveKind::Zip),
        ("a.tar.gz", ArchiveKind::TarGz),
        ("a.tgz", ArchiveKind::TarGz),
    ] {
        let path = bed.write(name, b"bytes");
        match Source::parse(&path.to_string_lossy()).expect(name) {
            Source::Archive {
                spec,
                path: parsed,
                kind: parsed_kind,
            } => {
                assert_eq!(parsed_kind, kind, "{name}");
                let canonical = path.canonicalize().expect("canonical");
                assert_eq!(parsed, canonical, "{name}");
                assert_eq!(spec, canonical.to_string_lossy(), "{name}");
            }
            other => panic!("{name} parses as an archive: {other:?}"),
        }
    }

    // A file with another suffix is refused.
    let notes = bed.write("notes.txt", b"text");
    let Refusal(message) = Source::parse(&notes.to_string_lossy()).expect_err("notes.txt");
    assert!(
        message.contains(".zip / .skill / .tar.gz / .tgz"),
        "{message}"
    );

    // A directory named like an archive is a local directory.
    let dir = bed.dir.path().join("x.zip");
    fs::create_dir_all(&dir).expect("dir");
    assert!(
        matches!(
            Source::parse(&dir.to_string_lossy()).expect("x.zip dir"),
            Source::Local { .. }
        ),
        "a directory named x.zip stays local"
    );
}

#[test]
fn install_from_a_zip_file_records_the_archive_and_sha256() {
    use crate::skills::lock::{LockSourceKind, read_lock};
    let bed = Bed::new();
    let (skills, quarantine) = roots(&bed);
    let bytes = zip_of(&[("probe/SKILL.md", skill_md("first-text").as_bytes(), 0o644)]);
    let archive = bed.write("probe.zip", &bytes);

    let prepared = crate::skills::install::prepare_install(
        &archive.to_string_lossy(),
        None,
        &skills,
        &quarantine,
    )
    .expect("prepare");
    assert_eq!(prepared.plan.name, "probe");
    assert_eq!(prepared.plan.source_kind, "archive");
    assert!(prepared.render_plan().contains(&hex_sha256(&bytes)));
    crate::skills::install::commit_install(prepared, &skills).expect("commit");

    let (lock, diagnostics) = read_lock(&skills);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let entry = lock.skills.get("probe").expect("entry");
    let source = entry.source.as_ref().expect("source");
    assert_eq!(source.kind, LockSourceKind::Archive);
    assert_eq!(
        source.spec,
        archive.canonicalize().expect("canonical").to_string_lossy()
    );
    assert_eq!(entry.commit, None);
    assert_eq!(entry.sha256.as_deref(), Some(hex_sha256(&bytes).as_str()));
    assert!(
        fs::read_to_string(skills.join("probe/SKILL.md"))
            .expect("SKILL.md")
            .contains("first-text")
    );
    assert!(is_empty(&quarantine), "the quarantine is swept");
}

#[test]
fn install_from_a_tar_gz_with_a_wrapper_directory() {
    let bed = Bed::new();
    let (skills, quarantine) = roots(&bed);
    let body = skill_md("wrapped");
    let archive = bed.write(
        "repo.tar.gz",
        &tar_gz_of(&[
            ("repo-main/", tar::EntryType::Directory, b"", 0o755),
            (
                "repo-main/README.md",
                tar::EntryType::Regular,
                b"readme",
                0o644,
            ),
            (
                "repo-main/skills/probe/SKILL.md",
                tar::EntryType::Regular,
                body.as_bytes(),
                0o644,
            ),
        ]),
    );
    let prepared = crate::skills::install::prepare_install(
        &archive.to_string_lossy(),
        None,
        &skills,
        &quarantine,
    )
    .expect("prepare");
    assert_eq!(prepared.plan.name, "probe");
    assert_eq!(prepared.plan.files, vec!["SKILL.md".to_string()]);
    crate::skills::install::commit_install(prepared, &skills).expect("commit");
    assert_eq!(
        fs::read_to_string(skills.join("probe/SKILL.md")).expect("SKILL.md"),
        body
    );
    assert!(is_empty(&quarantine), "the quarantine is swept");
}

#[test]
fn a_symlink_inside_an_archived_skill_is_refused() {
    let bed = Bed::new();
    let (skills, quarantine) = roots(&bed);
    let mut buf = Cursor::new(Vec::new());
    {
        let mut w = zip::ZipWriter::new(&mut buf);
        let options = zip::write::SimpleFileOptions::default();
        w.start_file("probe/SKILL.md", options).expect("start");
        w.write_all(skill_md("x").as_bytes()).expect("write");
        w.add_symlink("probe/link", "/etc/hostname", options)
            .expect("symlink");
        w.finish().expect("finish");
    }
    let archive = bed.write("probe.skill", &buf.into_inner());
    let Refusal(message) = crate::skills::install::prepare_install(
        &archive.to_string_lossy(),
        None,
        &skills,
        &quarantine,
    )
    .expect_err("a symlink in the skill");
    assert!(message.contains("link"), "{message}");
    assert!(is_empty(&quarantine), "the quarantine is swept");
    assert!(is_empty(&skills), "nothing was installed");
}

#[test]
fn update_from_an_archive_file_brings_the_new_content() {
    use crate::skills::install::{UpdateOutcome, commit_update, prepare_update};
    use crate::skills::lock::read_lock;
    let bed = Bed::new();
    let (skills, quarantine) = roots(&bed);
    let first = zip_of(&[("probe/SKILL.md", skill_md("first-text").as_bytes(), 0o644)]);
    let archive = bed.write("probe.zip", &first);
    let prepared = crate::skills::install::prepare_install(
        &archive.to_string_lossy(),
        None,
        &skills,
        &quarantine,
    )
    .expect("prepare");
    crate::skills::install::commit_install(prepared, &skills).expect("commit");

    // Unchanged archive: up to date.
    match prepare_update("probe", None, false, &skills, &quarantine).expect("update") {
        UpdateOutcome::UpToDate(_) => {}
        UpdateOutcome::Prepared(_) => panic!("an unchanged archive is up to date"),
    }

    // The archive is rewritten in place with different text.
    let second = zip_of(&[("probe/SKILL.md", skill_md("second-text").as_bytes(), 0o644)]);
    fs::write(&archive, &second).expect("rewrite");
    let prepared = match prepare_update("probe", None, false, &skills, &quarantine).expect("update")
    {
        UpdateOutcome::Prepared(p) => p,
        UpdateOutcome::UpToDate(u) => panic!("a changed archive is not up to date: {u:?}"),
    };
    commit_update(*prepared, &skills).expect("commit update");

    let body = fs::read_to_string(skills.join("probe/SKILL.md")).expect("SKILL.md");
    assert!(
        body.contains("second-text") && !body.contains("first-text"),
        "{body}"
    );
    let (lock, _) = read_lock(&skills);
    let entry = lock.skills.get("probe").expect("entry");
    assert_eq!(entry.sha256.as_deref(), Some(hex_sha256(&second).as_str()));
    assert_ne!(hex_sha256(&first), hex_sha256(&second));
    assert_eq!(
        entry.source.as_ref().expect("source").kind,
        crate::skills::lock::LockSourceKind::Archive
    );
    assert!(is_empty(&quarantine), "the quarantine is swept");
}
