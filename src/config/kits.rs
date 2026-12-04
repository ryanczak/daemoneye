//! The sbx kits store: listing and reading the kit directories under
//! `~/.daemoneye/kits/`. A kit is a directory whose name is the kit name and
//! whose spec is the `kit.yaml` inside it (kit-spec v3).

use std::fs;
use std::path::Path;

/// A kit directory's name must be 1–63 characters from `[a-z0-9_-]`,
/// starting with a letter or digit. Refuses `.`, `..`, path separators,
/// capitals and a leading `-` or `_`.
pub fn kit_name_is_valid(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 63 {
        return false;
    }
    if !bytes[0].is_ascii_lowercase() && !bytes[0].is_ascii_digit() {
        return false;
    }
    name.bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// What `list_kits` reports about one kit.
#[derive(Debug, Clone, PartialEq)]
pub struct KitInfo {
    pub name: String,
    pub kind: Option<String>,
    pub display_name: Option<String>,
    pub description: Option<String>,
    /// The kit directory's regular files other than `kit.yaml`, sorted, by name.
    pub files: Vec<String>,
}

/// Read one top-level `key: value` line out of kit-spec text: the line starts
/// in column 0 and its value may be quoted. Absent means `None`.
fn top_level_field(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let Some(rest) = line.strip_prefix(key) else {
            continue;
        };
        let Some(value) = rest.strip_prefix(':') else {
            continue;
        };
        let value = value.trim();
        for quote in ['"', '\''] {
            if let Some(inner) = value
                .strip_prefix(quote)
                .and_then(|v| v.strip_suffix(quote))
            {
                return Some(inner.to_string());
            }
        }
        return Some(value.to_string());
    }
    None
}

/// The `kit.yaml` of the kit directory at `dir`, when `dir` is a real
/// directory (not a symlink) holding a regular `kit.yaml` (not a symlink).
/// The kits dir is the boundary: a symlink would let a kit name read a file
/// anywhere the user can, so the store never follows one.
fn plain_kit_yaml(dir: &Path) -> Option<std::path::PathBuf> {
    let dir_meta = fs::symlink_metadata(dir).ok()?;
    if !dir_meta.file_type().is_dir() {
        return None;
    }
    let spec = dir.join("kit.yaml");
    let spec_meta = fs::symlink_metadata(&spec).ok()?;
    spec_meta.file_type().is_file().then_some(spec)
}

/// Every subdirectory of `kits_dir` that holds a `kit.yaml` and whose name is
/// a valid kit name, sorted by name. A missing kits dir is an empty list;
/// other entries, symlinks included, are skipped.
pub fn list_kits(kits_dir: &Path) -> Vec<KitInfo> {
    let Ok(entries) = fs::read_dir(kits_dir) else {
        return Vec::new();
    };
    let mut kits = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !kit_name_is_valid(name) {
            continue;
        }
        let Some(spec_path) = plain_kit_yaml(&path) else {
            continue;
        };
        let Ok(spec) = fs::read_to_string(spec_path) else {
            continue;
        };
        let mut files = fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let is_plain_file = e.file_type().ok()?.is_file();
                let fname = e.file_name().to_str()?.to_string();
                (is_plain_file && fname != "kit.yaml").then_some(fname)
            })
            .collect::<Vec<_>>();
        files.sort();
        kits.push(KitInfo {
            name: name.to_string(),
            kind: top_level_field(&spec, "kind"),
            display_name: top_level_field(&spec, "displayName"),
            description: top_level_field(&spec, "description"),
            files,
        });
    }
    kits.sort_by(|a, b| a.name.cmp(&b.name));
    kits
}

/// Read one kit's `kit.yaml` text by name. An invalid name is refused without
/// touching the filesystem; a missing kit, or one whose directory or
/// `kit.yaml` is a symlink, is an error naming the kit and the kits dir.
pub fn read_kit(kits_dir: &Path, name: &str) -> Result<String, String> {
    if !kit_name_is_valid(name) {
        return Err(format!(
            "invalid kit name '{name}': 1-63 characters from [a-z0-9_-], starting with a letter or digit"
        ));
    }
    let not_found = || format!("kit '{name}' not found in {}", kits_dir.display());
    let path = plain_kit_yaml(&kits_dir.join(name)).ok_or_else(not_found)?;
    fs::read_to_string(&path).map_err(|_| not_found())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_kits() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sbx/v0.55.0/kits")
    }

    fn temp_kits_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    #[test]
    fn kit_name_is_valid_refuses_paths_and_capitals() {
        assert!(kit_name_is_valid("daemoneye"));
        assert!(kit_name_is_valid("arg-kit_2"));
        assert!(!kit_name_is_valid(""));
        assert!(!kit_name_is_valid("."));
        assert!(!kit_name_is_valid(".."));
        assert!(!kit_name_is_valid("a/b"));
        assert!(!kit_name_is_valid("A"));
        assert!(!kit_name_is_valid("-x"));
        assert!(!kit_name_is_valid("_x"));
        assert!(!kit_name_is_valid("../etc"));
        assert!(!kit_name_is_valid(&"a".repeat(64)));
    }

    #[test]
    fn list_kits_reads_the_fixture_kits() {
        let kits = list_kits(&fixture_kits());
        let names: Vec<&str> = kits.iter().map(|k| k.name.as_str()).collect();
        assert_eq!(
            names,
            ["argkit", "badfield", "daemoneye", "reqkit"],
            "every fixture kit, sorted by name"
        );
        let daemon = kits.iter().find(|k| k.name == "daemoneye").unwrap();
        assert_eq!(daemon.kind.as_deref(), Some("mixin"));
        assert_eq!(daemon.display_name.as_deref(), Some("DaemonEye"));
        assert!(daemon.description.is_some());
        let argkit = kits.iter().find(|k| k.name == "argkit").unwrap();
        assert_eq!(argkit.kind.as_deref(), Some("mixin"));
        assert_eq!(argkit.display_name, None);
    }

    #[test]
    fn list_kits_skips_entries_without_a_kit_yaml() {
        let tmp = temp_kits_dir();
        let dir = tmp.path();
        std::fs::write(dir.join("plainfile"), "x").expect("write file");
        std::fs::create_dir(dir.join("emptydir")).expect("mkdir");
        // A complete kit whose name is invalid: only the name check skips it.
        std::fs::create_dir(dir.join("BadName")).expect("mkdir");
        std::fs::write(dir.join("BadName").join("kit.yaml"), "kind: mixin").expect("write kit");
        std::fs::create_dir(dir.join("ok-name")).expect("mkdir");
        let kits = list_kits(dir);
        assert!(kits.is_empty(), "got: {kits:?}");
        std::fs::write(dir.join("ok-name").join("kit.yaml"), "kind: mixin").expect("write kit");
        let kits = list_kits(dir);
        assert_eq!(kits.len(), 1, "got: {kits:?}");
        assert_eq!(kits[0].name, "ok-name");
    }

    #[test]
    fn list_kits_of_a_missing_dir_is_empty() {
        let tmp = temp_kits_dir();
        assert!(list_kits(&tmp.path().join("does-not-exist")).is_empty());
    }

    #[test]
    fn read_kit_refuses_an_invalid_name() {
        // A readable kit.yaml sits one level above the kits dir.
        let tmp = temp_kits_dir();
        let kits = tmp.path().join("kits");
        std::fs::create_dir(&kits).expect("kits dir");
        std::fs::create_dir(tmp.path().join("etc")).expect("outside dir");
        std::fs::write(tmp.path().join("etc").join("kit.yaml"), "OUTSIDE").expect("write");
        let err = read_kit(&kits, "../etc").expect_err("must be refused");
        assert!(err.contains("invalid kit name"), "got: {err}");
        assert!(!err.contains("OUTSIDE"), "nothing outside was read: {err}");
    }

    #[test]
    fn read_kit_reports_a_missing_kit() {
        let tmp = temp_kits_dir();
        let err = read_kit(tmp.path(), "nothere").expect_err("must be missing");
        assert!(err.contains("kit 'nothere' not found"), "got: {err}");
        assert!(
            err.contains(&tmp.path().to_string_lossy().to_string()),
            "got: {err}"
        );
    }

    #[test]
    fn read_kit_returns_the_fixture_spec() {
        let spec = read_kit(&fixture_kits(), "daemoneye").expect("fixture kit");
        assert!(spec.contains("kind: mixin"), "got: {spec}");
    }

    #[test]
    fn the_store_never_follows_a_symlink() {
        let tmp = temp_kits_dir();
        let kits = tmp.path().join("kits");
        let outside = tmp.path().join("outside");
        std::fs::create_dir(&kits).expect("kits dir");
        std::fs::create_dir(&outside).expect("outside dir");
        std::fs::write(outside.join("kit.yaml"), "kind: OUTSIDE").expect("write");
        std::fs::write(outside.join("secret.txt"), "OUTSIDE").expect("write");
        // A kit dir that is a symlink, and a real dir whose kit.yaml is one.
        std::os::unix::fs::symlink(&outside, kits.join("linked")).expect("dir link");
        std::fs::create_dir(kits.join("half")).expect("mkdir");
        std::os::unix::fs::symlink(
            outside.join("secret.txt"),
            kits.join("half").join("kit.yaml"),
        )
        .expect("file link");

        assert!(list_kits(&kits).is_empty(), "no symlinked kit is listed");
        for name in ["linked", "half"] {
            let err = read_kit(&kits, name).expect_err("a symlinked kit is not read");
            assert!(err.contains("not found"), "{name}: {err}");
            assert!(!err.contains("OUTSIDE"), "{name}: {err}");
        }
    }
}
