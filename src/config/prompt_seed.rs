//! The seed record for a built-in role (`~/.daemoneye/etc/prompts/
//! <name>.md`), and the state of the on-disk copy relative to it. Handled
//! the way a package manager handles a config file: the hash of the
//! built-in text the copy was written from is recorded beside it in
//! `.<name>.md.seed`, so an unmodified copy can upgrade itself when the
//! built-in changes and a modified copy is kept, and flagged.

/// The state of the on-disk role file against the record and the built-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedState {
    /// No role file on disk.
    Missing,
    /// The file equals the built-in text.
    Current,
    /// The file's hash equals the record, and the file is not the built-in:
    /// an unmodified copy of an older built-in, which can upgrade itself.
    Stale,
    /// There is a record, and the file's hash is neither the record nor the
    /// built-in's: the user edited their copy.
    Modified,
    /// There is no record, and the file is not the built-in: a copy from
    /// before the seed record existed. Never overwritten — nothing proves
    /// it was unedited.
    Unrecorded,
}

/// The pure classifier. `on_disk` is the text of the role file (`None` when
/// it is missing), `record` the text of `.<name>.md.seed` (`None` when
/// missing).
pub fn seed_state(on_disk: Option<&str>, record: Option<&str>, builtin: &str) -> SeedState {
    let Some(text) = on_disk else {
        return SeedState::Missing;
    };
    if text == builtin {
        return SeedState::Current;
    }
    match record.map(str::trim).filter(|r| !r.is_empty()) {
        Some(r) if r == sha256_hex(text.as_bytes()) => SeedState::Stale,
        Some(_) => SeedState::Modified,
        None => SeedState::Unrecorded,
    }
}

/// Lowercase hex SHA-256 over the file's bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{builtin_role_of, overwrite_sre_prompt, role_seed_path};

    fn builtin_hash(name: &str) -> String {
        sha256_hex(builtin_role_of(name).unwrap_or_default().as_bytes())
    }

    fn read(path: &std::path::Path) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }

    #[test]
    fn seed_state_classifies_each_case() {
        let builtin = "built-in\n";
        let older = "older text\n";
        let hash = sha256_hex(older.as_bytes());
        let record = &hash;

        assert_eq!(
            seed_state(None, None, builtin),
            SeedState::Missing,
            "no role file at all"
        );
        assert_eq!(
            seed_state(Some(builtin), None, builtin),
            SeedState::Current,
            "the file equals the built-in, even with no record yet"
        );
        assert_eq!(
            seed_state(Some(older), Some(record), builtin),
            SeedState::Stale,
            "the file matches the record, but not the new built-in"
        );
        assert_eq!(
            seed_state(Some("edited\n"), Some(record), builtin),
            SeedState::Modified,
            "a record exists and the file matches neither it nor the built-in"
        );
        assert_eq!(
            seed_state(Some("edited\n"), None, builtin),
            SeedState::Unrecorded,
            "a pre-seed-record copy is never presumed unedited"
        );
    }

    /// `ensure_dirs` seeds both built-in role files with their records.
    #[test]
    fn the_builtin_roles_are_seeded_and_upgraded() {
        let (_guard, home) = crate::test_home();
        let prompts = home.path().join(".daemoneye/etc/prompts");

        // A missing role file: written from the built-in, with a record.
        let daemoneye = prompts.join("daemoneye.md");
        let daemoneye_record = prompts.join(".daemoneye.md.seed");
        assert_eq!(
            read(&daemoneye),
            builtin_role_of("daemoneye").unwrap_or_default(),
            "a missing role file is written from the built-in"
        );
        assert_eq!(
            read(&daemoneye_record),
            builtin_hash("daemoneye"),
            "the record is the built-in's hash"
        );

        // An unmodified stale role file: upgraded, its record rewritten.
        let sre = prompts.join("sre.md");
        let sre_record = prompts.join(".sre.md.seed");
        let old = "old built-in\n";
        std::fs::write(&sre, old).unwrap();
        std::fs::write(&sre_record, sha256_hex(old.as_bytes())).unwrap();
        crate::config::Config::ensure_dirs().unwrap();
        assert_eq!(
            read(&sre),
            builtin_role_of("sre").unwrap_or_default(),
            "the stale copy is upgraded"
        );
        assert_eq!(read(&sre_record), builtin_hash("sre"), "the record follows");

        // A user-edited role file: left alone, byte for byte.
        let edited = "the user's edits\n";
        std::fs::write(&sre, edited).unwrap();
        std::fs::write(&sre_record, builtin_hash("sre")).unwrap();
        crate::config::Config::ensure_dirs().unwrap();
        assert_eq!(
            read(&sre),
            edited,
            "a modified copy must never be overwritten"
        );
        assert_eq!(
            read(&sre_record),
            builtin_hash("sre"),
            "the record is untouched"
        );

        // A copy from before the seed record existed is never overwritten.
        let old = "a pre-seed-record copy\n";
        std::fs::write(&sre, old).unwrap();
        std::fs::remove_file(&sre_record).unwrap();
        crate::config::Config::ensure_dirs().unwrap();
        assert_eq!(read(&sre), old, "an unrecorded copy is left alone");
        assert!(
            !sre_record.exists(),
            "no record is invented for a copy that may be edited"
        );

        // An `sre.toml` from before the roles is untouched by the same sync.
        let sre_toml = prompts.join("sre.toml");
        std::fs::write(&sre_toml, "the old sre.toml\n").unwrap();
        crate::config::Config::ensure_dirs().unwrap();
        assert_eq!(
            read(&sre_toml),
            "the old sre.toml\n",
            "sre.toml is never seeded, synced or deleted by the role sync"
        );
    }

    /// An identical copy with no record (e.g. the record was deleted) is
    /// adopted: the record is written, the role file itself untouched.
    #[test]
    fn ensure_dirs_adopts_an_identical_copy() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.md");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.md.seed");
        std::fs::remove_file(&record).unwrap();
        let before = read(&sre);

        crate::config::Config::ensure_dirs().unwrap();

        assert_eq!(read(&record), builtin_hash("sre"), "the record is written");
        assert_eq!(read(&sre), before, "the role file itself is untouched");
    }

    /// `overwrite_sre_prompt` (`setup --overwrite-all`) rewrites both role
    /// files from the built-ins and points their records at them.
    #[test]
    fn overwrite_sre_prompt_rewrites_the_roles_and_the_records() {
        let (_guard, home) = crate::test_home();
        let prompts = home.path().join(".daemoneye/etc/prompts");
        let sre = prompts.join("sre.md");
        let sre_record = prompts.join(".sre.md.seed");
        let daemoneye = prompts.join("daemoneye.md");
        let daemoneye_record = prompts.join(".daemoneye.md.seed");
        std::fs::write(&sre, "edited\n").unwrap();
        std::fs::write(&sre_record, "not-a-hash").unwrap();
        std::fs::write(&daemoneye, "also edited\n").unwrap();
        std::fs::remove_file(&daemoneye_record).unwrap();

        overwrite_sre_prompt().unwrap();

        for (path, record, name) in [
            (&sre, &sre_record, "sre"),
            (&daemoneye, &daemoneye_record, "daemoneye"),
        ] {
            assert_eq!(
                read(path),
                builtin_role_of(name).unwrap_or_default(),
                "{name}'s file is rewritten from the built-in"
            );
            assert_eq!(read(record), builtin_hash(name), "{name}'s record follows");
        }
    }

    /// The seed records live beside the files they describe, with the
    /// `.<name>.md.seed` name the sync reads back.
    #[test]
    fn role_seed_paths_sit_beside_their_files() {
        let (_guard, home) = crate::test_home();
        assert_eq!(
            role_seed_path("sre"),
            home.path().join(".daemoneye/etc/prompts/.sre.md.seed"),
        );
    }
}
