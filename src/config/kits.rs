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
        let value = value.strip_prefix('"').unwrap_or(value);
        let value = value.strip_suffix('"').unwrap_or(value);
        return Some(value.to_string());
    }
    None
}

/// Every subdirectory of `kits_dir` that holds a `kit.yaml` and whose name is
/// a valid kit name, sorted by name. A missing kits dir is an empty list;
/// other entries are skipped.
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
        let Ok(meta) = fs::metadata(&path) else {
            continue;
        };
        if !meta.is_dir() {
            continue;
        }
        let Ok(spec) = fs::read_to_string(path.join("kit.yaml")) else {
            continue;
        };
        let files = fs::read_dir(&path)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| {
                let p = e.path();
                let is_plain_file = p.is_file();
                let fname = p.file_name()?.to_str()?.to_string();
                (is_plain_file && fname != "kit.yaml").then_some(fname)
            })
            .collect::<Vec<_>>();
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
/// touching the filesystem; a missing kit is an error naming the kit and the
/// kits dir.
pub fn read_kit(kits_dir: &Path, name: &str) -> Result<String, String> {
    if !kit_name_is_valid(name) {
        return Err(format!(
            "invalid kit name '{name}': 1-63 characters from [a-z0-9_-], starting with a letter or digit"
        ));
    }
    let path = kits_dir.join(name).join("kit.yaml");
    fs::read_to_string(&path)
        .map_err(|_| format!("kit '{name}' not found in {}", kits_dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture_kits() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/sbx/v0.55.0/kits")
    }

    fn temp_kits_dir() -> PathBuf {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().to_path_buf();
        std::mem::forget(dir);
        path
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
        assert_eq!(kits.len(), 2, "got: {kits:?}");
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
        let dir = temp_kits_dir();
        std::fs::write(dir.join("plainfile"), "x").expect("write file");
        std::fs::create_dir(dir.join("emptydir")).expect("mkdir");
        std::fs::create_dir(dir.join("BadName")).expect("mkdir");
        std::fs::create_dir(dir.join("ok-name")).expect("mkdir");
        let kits = list_kits(&dir);
        assert!(kits.is_empty(), "got: {kits:?}");
        std::fs::write(dir.join("ok-name").join("kit.yaml"), "kind: mixin").expect("write kit");
        let kits = list_kits(&dir);
        assert_eq!(kits.len(), 1, "got: {kits:?}");
        assert_eq!(kits[0].name, "ok-name");
    }

    #[test]
    fn list_kits_of_a_missing_dir_is_empty() {
        let dir = temp_kits_dir().join("does-not-exist");
        assert!(list_kits(&dir).is_empty());
    }

    #[test]
    fn read_kit_refuses_an_invalid_name() {
        let dir = temp_kits_dir();
        let err = read_kit(&dir, "../etc").expect_err("must be refused");
        assert!(err.contains("invalid kit name"), "got: {err}");
        assert!(
            !dir.parent().unwrap().join("etc").exists(),
            "nothing outside the kits dir was read"
        );
    }

    #[test]
    fn read_kit_reports_a_missing_kit() {
        let dir = temp_kits_dir();
        let err = read_kit(&dir, "nothere").expect_err("must be missing");
        assert!(err.contains("kit 'nothere' not found"), "got: {err}");
        assert!(
            err.contains(&dir.to_string_lossy().to_string()),
            "got: {err}"
        );
    }

    #[test]
    fn read_kit_returns_the_fixture_spec() {
        let spec = read_kit(&fixture_kits(), "daemoneye").expect("fixture kit");
        assert!(spec.contains("kind: mixin"), "got: {spec}");
    }
}
