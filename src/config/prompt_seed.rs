//! The seed record for the built-in SRE prompt (`~/.daemoneye/etc/prompts/
//! sre.toml`), and the state of the on-disk copy relative to it. Handled the
//! way a package manager handles a config file: the hash of the built-in
//! text the copy was written from is recorded beside it in `.sre.toml.seed`,
//! so an unmodified copy can upgrade itself when the built-in changes and a
//! modified copy is kept, and flagged.

/// The state of the on-disk `sre.toml` against the record and the built-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SeedState {
    /// No `sre.toml` on disk.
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

/// The pure classifier. `on_disk` is the text of `sre.toml` (`None` when it
/// is missing), `record` the text of `.sre.toml.seed` (`None` when missing).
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
    use crate::config::{SRE_PROMPT_TOML, overwrite_sre_prompt};

    fn builtin_hash() -> String {
        sha256_hex(SRE_PROMPT_TOML.as_bytes())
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
            "no sre.toml at all"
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

    /// `ensure_dirs` seeds a missing `sre.toml` and writes its seed record.
    #[test]
    fn ensure_dirs_records_the_seed() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        std::fs::remove_file(&sre).expect("test_home's ensure_dirs seeded the prompt");
        std::fs::remove_file(&record).ok();

        crate::config::Config::ensure_dirs().expect("ensure_dirs seeds the prompt");

        assert_eq!(
            read(&sre),
            SRE_PROMPT_TOML,
            "a missing prompt is written from the built-in"
        );
        assert_eq!(
            read(&record),
            builtin_hash(),
            "the record is the built-in's hash"
        );
    }

    /// An unmodified copy of an older built-in upgrades itself, and its
    /// record is rewritten to the new built-in's hash.
    #[test]
    fn ensure_dirs_upgrades_an_unmodified_copy() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        let old = "old built-in\n";
        std::fs::write(&sre, old).expect("write the old copy");
        std::fs::write(&record, sha256_hex(old.as_bytes())).expect("write the old record");

        crate::config::Config::ensure_dirs().expect("ensure_dirs upgrades");

        assert_eq!(read(&sre), SRE_PROMPT_TOML, "the stale copy is upgraded");
        assert_eq!(read(&record), builtin_hash(), "the record follows");
    }

    /// A modified copy (record present, file differs from both the record
    /// and the built-in) is kept byte-for-byte, record included.
    #[test]
    fn ensure_dirs_keeps_a_modified_copy() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        let edited = "the user's edits\n";
        std::fs::write(&sre, edited).expect("write the edited copy");
        let record_text = builtin_hash();
        std::fs::write(&record, &record_text).expect("write the record");

        crate::config::Config::ensure_dirs().expect("ensure_dirs runs");

        assert_eq!(
            read(&sre),
            edited,
            "a modified copy must never be overwritten"
        );
        assert_eq!(read(&record), record_text, "the record is untouched");
    }

    /// A copy from before the seed record existed is never overwritten:
    /// nothing proves it was unedited.
    #[test]
    fn ensure_dirs_keeps_an_unrecorded_copy() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        let old = "a pre-seed-record copy\n";
        std::fs::write(&sre, old).expect("write the old copy");
        std::fs::remove_file(&record).ok();

        crate::config::Config::ensure_dirs().expect("ensure_dirs runs");

        assert_eq!(read(&sre), old, "an unrecorded copy is left alone");
        assert!(
            !record.exists(),
            "no record is invented for a copy that may be edited"
        );
    }

    /// An identical copy with no record (e.g. the record was deleted) is
    /// adopted: the record is written, the prompt itself untouched.
    #[test]
    fn ensure_dirs_adopts_an_identical_copy() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        std::fs::remove_file(&record).expect("test_home's ensure_dirs wrote the record");
        let before = read(&sre);
        assert_eq!(before, SRE_PROMPT_TOML, "the copy is the built-in");

        crate::config::Config::ensure_dirs().expect("ensure_dirs runs");

        assert_eq!(read(&record), builtin_hash(), "the record is written");
        assert_eq!(read(&sre), before, "the prompt itself is untouched");
    }

    /// `overwrite_sre_prompt` (`setup --overwrite-all`) rewrites the prompt
    /// from the built-in and points the record at it.
    #[test]
    fn overwrite_sre_prompt_rewrites_the_prompt_and_the_record() {
        let (_guard, home) = crate::test_home();
        let sre = home.path().join(".daemoneye/etc/prompts/sre.toml");
        let record = home.path().join(".daemoneye/etc/prompts/.sre.toml.seed");
        std::fs::write(&sre, "edited\n").expect("an edited copy to overwrite");
        std::fs::write(&record, "not-a-hash").expect("a stale record");

        overwrite_sre_prompt().expect("overwrite_sre_prompt runs");

        assert_eq!(read(&sre), SRE_PROMPT_TOML);
        assert_eq!(read(&record), builtin_hash());
    }
}
