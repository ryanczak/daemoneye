//! Fit drafts (M49 phase 06): the per-target draft store under
//! `~/.daemoneye/var/fit-drafts/`, outside the config and the kits dir.
//! A draft is one mixin kit plus one profile fragment for one target —
//! a scheduled job or a runbook — and grants nothing until phase 09
//! applies it. Validation is [`check_draft`] here (DaemonEye's own
//! checks) plus `sbx kit validate` in
//! [`crate::daemon::executor::sbx_fit`].

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

use super::kits::kit_name_is_valid;

/// The thing one draft fits: one scheduled job or one runbook. One
/// profile per target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FitTarget {
    Job(String),
    Runbook(String),
}

impl FitTarget {
    /// Parse `job:<id>` (1–36 characters of ASCII hex digits and `-`) or
    /// `runbook:<name>` (the rules of runbook naming: non-empty, no `/`,
    /// no NUL, not `.` or `..`).
    pub fn parse(s: &str) -> Result<FitTarget, String> {
        let Some((kind, value)) = s.split_once(':') else {
            return Err(format!(
                "a fit target is job:<id> or runbook:<name>, got '{s}'"
            ));
        };
        match kind {
            "job" => {
                if value.is_empty() || value.len() > 36 {
                    return Err(format!(
                        "a fit target is job:<id> or runbook:<name>, got '{s}'"
                    ));
                }
                if !value.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-') {
                    return Err(format!(
                        "a fit target is job:<id> or runbook:<name>, got '{s}'"
                    ));
                }
                Ok(FitTarget::Job(value.to_string()))
            }
            "runbook" => {
                if value.is_empty()
                    || value.contains('/')
                    || value.contains('\0')
                    || value == "."
                    || value == ".."
                {
                    return Err(format!(
                        "a fit target is job:<id> or runbook:<name>, got '{s}'"
                    ));
                }
                Ok(FitTarget::Runbook(value.to_string()))
            }
            _ => Err(format!(
                "a fit target is job:<id> or runbook:<name>, got '{s}'"
            )),
        }
    }

    /// The draft name: the kit's name and the profile name phase 09
    /// binds. Always a valid kit name (`kit_name_is_valid`).
    pub fn draft_name(&self) -> String {
        match self {
            FitTarget::Job(id) => format!("fit-job-{}", id.to_lowercase()),
            FitTarget::Runbook(name) => {
                let mut slug: String = name
                    .to_lowercase()
                    .chars()
                    .map(|c| {
                        if c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_' {
                            c
                        } else {
                            '-'
                        }
                    })
                    .collect();
                slug.truncate(56);
                format!("fit-rb-{slug}")
            }
        }
    }
}

impl fmt::Display for FitTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FitTarget::Job(id) => write!(f, "job:{id}"),
            FitTarget::Runbook(name) => write!(f, "runbook:{name}"),
        }
    }
}

/// One drafted fit: the target it fits, its draft name (the kit's name and
/// the profile name phase 09 binds), the directory it lives in, and the
/// two texts it holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FitDraft {
    pub target: FitTarget,
    pub name: String,
    pub dir: PathBuf,
    pub kit_yaml: String,
    pub profile_toml: String,
}

impl FitDraft {
    /// The draft's kit directory: its basename is the kit's name, the way
    /// sbx names a local kit.
    pub fn kit_dir(&self) -> PathBuf {
        self.dir.join("kits").join(&self.name)
    }
}

/// The file a draft's target is recorded in.
const TARGET_FILE: &str = "target";
/// The file a draft's profile fragment is written to.
const PROFILE_FILE: &str = "profile.toml";
/// The file a draft's kit is written to.
const KIT_FILE: &str = "kit.yaml";

/// Refuse `path` when it is a symlink, or exists and is not a directory.
/// The draft store is a boundary like the kits store: a symlink would let
/// a draft name read or write anywhere the user can.
fn plain_dir(path: &Path) -> Result<(), String> {
    let Ok(meta) = fs::symlink_metadata(path) else {
        return Ok(());
    };
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(format!("{} is not a plain directory", path.display()));
    }
    Ok(())
}

/// Write one file atomically: a temp file beside it, renamed over the
/// target, as `write_kit_yaml` does.
fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    let tmp = path.with_extension("de_tmp");
    fs::write(&tmp, content).map_err(|e| format!("writing {}: {e}", tmp.display()))?;
    fs::rename(&tmp, path).map_err(|e| {
        let _ = fs::remove_file(&tmp);
        format!("replacing {}: {e}", path.display())
    })
}

/// Write the draft for `target` under `root`: `root/<name>/target` (the
/// target's `Display` form), `root/<name>/profile.toml` and
/// `root/<name>/kits/<name>/kit.yaml`, all atomically, replacing any
/// earlier draft of the same target. Refused, with nothing written, when a
/// draft path exists as a symlink or not a directory, or when the name is
/// already taken by a different target.
pub fn write_draft(
    root: &Path,
    target: &FitTarget,
    kit_yaml: &str,
    profile_toml: &str,
) -> Result<FitDraft, String> {
    let name = target.draft_name();
    let dir = root.join(&name);
    plain_dir(&dir)?;
    plain_dir(&dir.join("kits"))?;
    plain_dir(&dir.join("kits").join(&name))?;
    let target_path = dir.join(TARGET_FILE);
    if let Ok(existing) = fs::read_to_string(&target_path)
        && let Ok(other) = FitTarget::parse(recorded_target(&existing))
        && other != *target
    {
        return Err(format!("draft name {name} is already used by {other}"));
    }
    fs::create_dir_all(dir.join("kits").join(&name))
        .map_err(|e| format!("creating {}: {e}", dir.join("kits").join(&name).display()))?;
    set_owner_only(root)?;
    set_owner_only(&dir)?;
    let draft = FitDraft {
        target: target.clone(),
        name: name.clone(),
        dir,
        kit_yaml: kit_yaml.to_string(),
        profile_toml: profile_toml.to_string(),
    };
    atomic_write(&target_path, &format!("{}\n", target))?;
    atomic_write(&draft.dir.join(PROFILE_FILE), profile_toml)?;
    atomic_write(&draft.kit_dir().join(KIT_FILE), kit_yaml)?;
    Ok(draft)
}

/// Set `path`'s mode to `0700`; `create_dir_all` does not apply a mode.
fn set_owner_only(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o700))
        .map_err(|e| format!("setting {} to 0700: {e}", path.display()))
}

/// The target a `target` file records: its text without the one `'\n'`
/// [`write_draft`] ends it with. Nothing else is stripped, so a runbook name
/// that ends in whitespace reads back as itself.
fn recorded_target(text: &str) -> &str {
    text.strip_suffix('\n').unwrap_or(text)
}

/// Read the draft `target` wrote under `root`. An error naming the target
/// when there is no draft, when the draft's paths are not plain, or when
/// the `target` file names another target.
pub fn read_draft(root: &Path, target: &FitTarget) -> Result<FitDraft, String> {
    let name = target.draft_name();
    let dir = root.join(&name);
    let not_found = || format!("no draft for {target} in {}", root.display());
    plain_dir(&dir).map_err(|_| not_found())?;
    plain_dir(&dir.join("kits")).map_err(|_| not_found())?;
    plain_dir(&dir.join("kits").join(&name)).map_err(|_| not_found())?;
    let recorded = fs::read_to_string(dir.join(TARGET_FILE)).map_err(|_| not_found())?;
    let owner = FitTarget::parse(recorded_target(&recorded)).map_err(|_| not_found())?;
    if owner != *target {
        return Err(format!("draft name {name} is already used by {owner}"));
    }
    let kit_yaml =
        fs::read_to_string(dir.join("kits").join(&name).join(KIT_FILE)).map_err(|_| not_found())?;
    let profile_toml = fs::read_to_string(dir.join(PROFILE_FILE)).map_err(|_| not_found())?;
    Ok(FitDraft {
        target: target.clone(),
        name,
        dir,
        kit_yaml,
        profile_toml,
    })
}

/// Every draft under `root` whose `target` file parses and whose name is
/// its directory, sorted by draft name. A missing root is an empty list;
/// anything else is skipped.
pub fn list_drafts(root: &Path) -> Vec<FitTarget> {
    let Ok(entries) = fs::read_dir(root) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !kit_name_is_valid(name) || !name.starts_with("fit-") {
            continue;
        }
        let Ok(recorded) = fs::read_to_string(path.join(TARGET_FILE)) else {
            continue;
        };
        let Ok(target) = FitTarget::parse(recorded_target(&recorded)) else {
            continue;
        };
        if target.draft_name() != name {
            continue;
        }
        out.push(target);
    }
    out.sort_by_key(|t| t.draft_name());
    out
}

/// Remove the draft `target` whole. A missing draft is an error; a
/// symlinked draft directory is refused and left in place.
pub fn remove_draft(root: &Path, target: &FitTarget) -> Result<(), String> {
    let name = target.draft_name();
    let dir = root.join(&name);
    let missing = || format!("no draft for {target} in {}", root.display());
    let meta = fs::symlink_metadata(&dir).map_err(|_| missing())?;
    if meta.file_type().is_symlink() {
        return Err(format!("{} is not a plain directory", dir.display()));
    }
    if !meta.is_dir() {
        return Err(missing());
    }
    fs::remove_dir_all(&dir).map_err(|e| format!("removing {}: {e}", dir.display()))
}

/// How serious one [`DraftProblem`] is. An Error blocks the sbx
/// validation and any trial; a Warning does not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftSeverity {
    Error,
    Warning,
}

/// One problem `check_draft` found with a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftProblem {
    pub severity: DraftSeverity,
    pub message: String,
}

fn error(message: String) -> DraftProblem {
    DraftProblem {
        severity: DraftSeverity::Error,
        message,
    }
}

/// P1–P5: the profile's own checks. `None` when the profile does not parse
/// (P1 is pushed then, and P2–P5 are skipped).
fn check_profile(
    draft: &FitDraft,
    home: &Path,
    problems: &mut Vec<DraftProblem>,
) -> Option<crate::config::SandboxProfile> {
    let profile = match toml::from_str::<crate::config::SandboxProfile>(&draft.profile_toml) {
        Ok(profile) => profile,
        Err(e) => {
            problems.push(error(format!("profile.toml: {e}")));
            return None;
        }
    };
    if !profile.mixins.iter().any(|m| m == &draft.name) {
        problems.push(error(format!(
            "profile.toml: mixins must name the draft's kit {}",
            draft.name
        )));
    }
    if !profile.secrets.is_empty() {
        problems.push(error(
            "profile.toml: secrets: a fitted profile grants secrets through its kit's \
             credential@1, never secrets"
                .to_string(),
        ));
    }
    if let crate::config::SandboxNetwork::Proxy(rules) = &profile.network
        && !rules.allow.is_empty()
    {
        problems.push(error(
            "profile.toml: network: the hosts a fit allows belong in its kit's network-policy, \
             not the profile's proxy allow"
                .to_string(),
        ));
    }
    for (index, mount) in profile.mounts.iter().enumerate() {
        if let Err(reason) = crate::config::sandbox_mount::check_mount(mount, home) {
            problems.push(error(format!("profile.toml: mounts[{index}]: {reason}")));
        }
    }
    if profile.cloud.is_some() && !profile.mounts.is_empty() {
        problems.push(error(
            "profile.toml: mounts: a cloud sandbox has no host mounts".to_string(),
        ));
    }
    Some(profile)
}

/// K1–K3: the kit's own checks. `None` when the kit does not parse (K1 is
/// pushed then); otherwise whether it declares a network-policy capability.
fn check_kit(draft: &FitDraft, problems: &mut Vec<DraftProblem>) -> Option<bool> {
    let kit = match serde_saphyr::from_str::<serde_json::Value>(&draft.kit_yaml) {
        Ok(kit) => kit,
        Err(e) => {
            problems.push(error(format!("kit.yaml: {e}")));
            return None;
        }
    };
    if kit.get("kind").and_then(serde_json::Value::as_str) != Some("mixin") {
        problems.push(error(
            "kit.yaml: kind must be mixin (a fit is a mixin on the profile's workload)".to_string(),
        ));
    }
    let capabilities = kit
        .get("capabilities")
        .and_then(serde_json::Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut has_network_policy = false;
    for (index, capability) in capabilities.iter().enumerate() {
        let Some(capability_type) = capability.get("type").and_then(serde_json::Value::as_str)
        else {
            continue;
        };
        let suffix = capability_type
            .rsplit_once('/')
            .map_or("", |(_, suffix)| suffix);
        match suffix {
            "host-mount@1" => problems.push(error(format!(
                "kit.yaml: capabilities[{index}]: host-mount@1 is not used; declare host \
                 directories in the profile's mounts"
            ))),
            "volume@1" => {
                let tmpfs = capability
                    .get("config")
                    .and_then(|c| c.get("tmpfs"))
                    .and_then(serde_json::Value::as_bool);
                if tmpfs != Some(true) {
                    problems.push(error(format!(
                        "kit.yaml: capabilities[{index}]: a volume@1 without tmpfs: true \
                         survives sbx rm; set tmpfs: true"
                    )));
                }
            }
            "resources@1" => problems.push(DraftProblem {
                severity: DraftSeverity::Warning,
                message: format!(
                    "kit.yaml: capabilities[{index}]: sbx ignores resources@1 on a mixin; set \
                     the profile's limits"
                ),
            }),
            "network-policy@1" | "network-policy@2" => has_network_policy = true,
            _ => {}
        }
    }
    Some(has_network_policy)
}

/// DaemonEye's own checks on a draft, in the order P1–P5, K1–K3 (in
/// capability order), then at most one X1. Pure: `home` is the `$HOME`
/// mount checks resolve `~/` against. Every message starts with the file it
/// is about.
pub fn check_draft(draft: &FitDraft, home: &Path) -> Vec<DraftProblem> {
    let mut problems = Vec::new();
    let profile = check_profile(draft, home, &mut problems);
    let has_network_policy = check_kit(draft, &mut problems);
    if let (Some(profile), Some(true)) = (&profile, has_network_policy)
        && profile.network == crate::config::SandboxNetwork::None
    {
        problems.push(error(
            "profile.toml: network = \"none\" denies every host the kit's network-policy \
             allows; use network = \"proxy\""
                .to_string(),
        ));
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fit_target_parses_both_forms_and_refuses_others() {
        let job = FitTarget::parse("job:3f2a9c1e-0b7d-4e8a-9f00-1234567890ab")
            .expect("job id of hex digits and dashes");
        assert_eq!(
            job,
            FitTarget::Job("3f2a9c1e-0b7d-4e8a-9f00-1234567890ab".into())
        );
        let rb = FitTarget::parse("runbook:Disk Check").expect("runbook name");
        assert_eq!(rb, FitTarget::Runbook("Disk Check".into()));
        for bad in [
            "script:x",
            "job:",
            "job:xyz!",
            "runbook:",
            "runbook:a/b",
            "runbook:..",
            "disk",
        ] {
            let err = FitTarget::parse(bad).expect_err(bad);
            assert!(
                err.contains("a fit target is job:<id> or runbook:<name>"),
                "{bad}: {err}"
            );
        }
        assert_eq!(
            FitTarget::parse(&job.to_string()).expect("job round-trip"),
            job
        );
        assert_eq!(
            FitTarget::parse(&rb.to_string()).expect("runbook round-trip"),
            rb
        );
    }

    #[test]
    fn draft_names_are_kit_names() {
        let job = FitTarget::parse("job:3F2A9C1E-0B7D-4E8A-9F00-1234567890AB").expect("job");
        assert_eq!(
            job.draft_name(),
            "fit-job-3f2a9c1e-0b7d-4e8a-9f00-1234567890ab"
        );
        assert_eq!(
            FitTarget::parse("runbook:Disk Check.v2")
                .expect("runbook")
                .draft_name(),
            "fit-rb-disk-check-v2"
        );
        let long = FitTarget::Runbook("x".repeat(100));
        assert_eq!(long.draft_name().len(), 63);
        for name in [
            "fit-job-3f2a9c1e-0b7d-4e8a-9f00-1234567890ab".to_string(),
            "fit-rb-disk-check-v2".to_string(),
            long.draft_name(),
        ] {
            assert!(kit_name_is_valid(&name), "{name}");
        }
    }

    #[test]
    fn write_read_round_trip_and_modes() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        let target = FitTarget::parse("runbook:Disk Check").expect("target");
        let draft = write_draft(root, &target, "kind: mixin\n", "network = \"none\"\n")
            .expect("first write");
        let back = read_draft(root, &target).expect("read back");
        assert_eq!(back.kit_yaml, "kind: mixin\n");
        assert_eq!(back.profile_toml, "network = \"none\"\n");
        assert_eq!(back.target, target);
        assert_eq!(back.dir, draft.dir);
        assert_eq!(
            fs::read_to_string(draft.dir.join("target")).expect("target file"),
            "runbook:Disk Check\n"
        );
        assert!(draft.dir.join("profile.toml").is_file());
        assert!(draft.kit_dir().join("kit.yaml").is_file());
        assert_eq!(
            draft.dir.metadata().expect("dir meta").permissions().mode() & 0o777,
            0o700
        );
        write_draft(
            root,
            &target,
            "kind: mixin\nschemaVersion: \"3\"\n",
            "network = \"proxy\"\n",
        )
        .expect("replace");
        let replaced = read_draft(root, &target).expect("read replaced");
        assert_eq!(replaced.kit_yaml, "kind: mixin\nschemaVersion: \"3\"\n");
        assert_eq!(replaced.profile_toml, "network = \"proxy\"\n");
    }

    #[test]
    fn a_draft_name_taken_by_another_target_is_refused() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        let first = FitTarget::parse("runbook:Disk Check").expect("target");
        write_draft(root, &first, "kind: mixin\n", "network = \"none\"\n").expect("first write");
        let colliding = FitTarget::parse("runbook:disk-check").expect("colliding target");
        let err = write_draft(root, &colliding, "kind: mixin\n", "network = \"none\"\n")
            .expect_err("same slug");
        assert!(
            err.contains("runbook:Disk Check"),
            "error must name the owner: {err}"
        );
        let back = read_draft(root, &first).expect("first draft unchanged");
        assert_eq!(back.kit_yaml, "kind: mixin\n");
        assert_eq!(back.profile_toml, "network = \"none\"\n");
    }

    #[test]
    fn a_symlinked_draft_dir_is_refused() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let other = tempfile::tempdir().expect("other temp dir");
        let root = tmp.path();
        let target = FitTarget::parse("runbook:Disk Check").expect("target");
        let link = root.join(target.draft_name());
        std::os::unix::fs::symlink(other.path(), &link).expect("symlink");
        let err = write_draft(root, &target, "kind: mixin\n", "network = \"none\"\n")
            .expect_err("symlinked draft dir");
        assert!(err.contains("not a plain directory"), "{err}");
        assert_eq!(fs::read_dir(other.path()).expect("read").count(), 0);
        let err = remove_draft(root, &target).expect_err("symlinked remove");
        assert!(err.contains("not a plain directory"), "{err}");
        assert!(
            fs::symlink_metadata(&link)
                .expect("link still there")
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn list_and_remove() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        assert!(list_drafts(root).is_empty());
        let check = FitTarget::parse("runbook:aa check").expect("check");
        let disk = FitTarget::parse("runbook:Disk Check").expect("disk");
        write_draft(root, &check, "kind: mixin\n", "network = \"none\"\n").expect("check");
        write_draft(root, &disk, "kind: mixin\n", "network = \"none\"\n").expect("disk");
        let listed = list_drafts(root);
        assert_eq!(listed, vec![check.clone(), disk.clone()]);
        remove_draft(root, &check).expect("remove check");
        assert_eq!(list_drafts(root), vec![disk.clone()]);
        assert!(remove_draft(root, &check).is_err());
    }

    /// A draft that passes every check: a mixin kit with a network-policy@2
    /// (allowing api.example.com) and a tmpfs volume@1, and a proxy profile
    /// naming the kit in `mixins` with one read-only mount inside `home`.
    fn good_draft(home: &Path) -> FitDraft {
        let kit_yaml = r#"schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/network-policy@2
    config:
      runtime:
        allow: [api.example.com]
  - type: com.docker.sandbox/volume@1
    config:
      tmpfs: true
"#;
        let profile_toml = format!(
            "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n\n[[mounts]]\nhost = \
             \"{}/work\"\npath = \"/work\"\n",
            home.display()
        );
        FitDraft {
            target: FitTarget::Runbook("Disk Check".into()),
            name: "fit-rb-disk-check".into(),
            dir: PathBuf::from("/unused"),
            kit_yaml: kit_yaml.into(),
            profile_toml,
        }
    }

    #[test]
    fn check_draft_passes_a_good_draft() {
        let home = tempfile::tempdir().expect("temp home");
        assert!(check_draft(&good_draft(home.path()), home.path()).is_empty());
    }

    #[test]
    fn check_draft_names_each_problem() {
        let home = tempfile::tempdir().expect("temp home");
        type Mutate = Box<dyn Fn(&mut FitDraft)>;
        let cases: Vec<(&str, DraftSeverity, &str, Mutate)> = vec![
            (
                "P1 not toml",
                DraftSeverity::Error,
                "profile.toml:",
                Box::new(|d| d.profile_toml = "network = ".into()),
            ),
            (
                "P1 unknown key",
                DraftSeverity::Error,
                "profile.toml:",
                Box::new(|d| {
                    d.profile_toml =
                        "network = \"none\"\nmixins = [\"fit-rb-disk-check\"]\nnope = 1\n".into()
                }),
            ),
            (
                "P2",
                DraftSeverity::Error,
                "profile.toml: mixins must name the draft's kit fit-rb-disk-check",
                Box::new(|d| d.profile_toml = "network = \"proxy\"\nmixins = [\"other\"]\n".into()),
            ),
            (
                "P3",
                DraftSeverity::Error,
                "profile.toml: secrets: a fitted profile grants secrets through its kit's \
                 credential@1, never secrets",
                Box::new(|d| {
                    d.profile_toml = "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n\n\
                                      [[secrets]]\nservice = \"github\"\nsource = { from_env = \
                                      \"GH_TOKEN\" }\n"
                        .into()
                }),
            ),
            (
                "P4",
                DraftSeverity::Error,
                "profile.toml: network: the hosts a fit allows belong in its kit's \
                 network-policy, not the profile's proxy allow",
                Box::new(|d| {
                    d.profile_toml = "network = { proxy = { allow = [\"a.example.com\"] } \
                                      }\nmixins = [\"fit-rb-disk-check\"]\n"
                        .into()
                }),
            ),
            (
                "P5 refused host",
                DraftSeverity::Error,
                "profile.toml: mounts[0]:",
                Box::new(|d| {
                    d.profile_toml = "network = \"proxy\"\nmixins = [\"fit-rb-disk-check\"]\n\n\
                                      [[mounts]]\nhost = \"~/.daemoneye\"\npath = \"/state\"\n"
                        .into()
                }),
            ),
            (
                "K1",
                DraftSeverity::Error,
                "kit.yaml:",
                Box::new(|d| d.kit_yaml = "kind: [mixin\n".into()),
            ),
            (
                "K2",
                DraftSeverity::Error,
                "kit.yaml: kind must be mixin (a fit is a mixin on the profile's workload)",
                Box::new(|d| d.kit_yaml = d.kit_yaml.replace("kind: mixin", "kind: workload")),
            ),
            (
                "K3 host-mount",
                DraftSeverity::Error,
                "kit.yaml: capabilities[2]: host-mount@1 is not used; declare host directories \
                 in the profile's mounts",
                Box::new(|d| {
                    d.kit_yaml = format!(
                        "{}  - type: com.docker.sandbox/host-mount@1\n    config: {{}}\n",
                        d.kit_yaml
                    );
                }),
            ),
            (
                "K3 volume without tmpfs",
                DraftSeverity::Error,
                "kit.yaml: capabilities[2]: a volume@1 without tmpfs: true survives sbx rm; set \
                 tmpfs: true",
                Box::new(|d| {
                    d.kit_yaml = format!(
                        "{}  - type: com.docker.sandbox/volume@1\n    config: {{}}\n",
                        d.kit_yaml
                    );
                }),
            ),
            (
                "K3 resources",
                DraftSeverity::Warning,
                "kit.yaml: capabilities[2]: sbx ignores resources@1 on a mixin; set the \
                 profile's limits",
                Box::new(|d| {
                    d.kit_yaml = format!(
                        "{}  - type: com.docker.sandbox/resources@1\n    config: {{}}\n",
                        d.kit_yaml
                    );
                }),
            ),
            (
                "X1",
                DraftSeverity::Error,
                "profile.toml: network = \"none\" denies every host the kit's network-policy \
                 allows; use network = \"proxy\"",
                Box::new(|d| d.profile_toml = "mixins = [\"fit-rb-disk-check\"]\n".into()),
            ),
        ];
        for (name, severity, needle, mutate) in cases {
            let mut draft = good_draft(home.path());
            mutate(&mut draft);
            let problems = check_draft(&draft, home.path());
            assert_eq!(
                problems.len(),
                1,
                "{name}: expected exactly one problem, got {problems:?}"
            );
            assert_eq!(problems[0].severity, severity, "{name}");
            assert!(
                problems[0].message.contains(needle),
                "{name}: '{}' does not contain '{needle}'",
                problems[0].message
            );
        }
    }

    /// Assert `problems` is exactly `want`, in order: the same length, and
    /// each problem with that severity and a message starting with that prefix.
    fn assert_shape(problems: &[DraftProblem], want: &[(DraftSeverity, &str)]) {
        assert_eq!(problems.len(), want.len(), "got {problems:?}");
        for (got, (severity, prefix)) in problems.iter().zip(want) {
            assert_eq!(got.severity, *severity, "{got:?}");
            assert!(
                got.message.starts_with(prefix),
                "'{}' does not start with '{prefix}'",
                got.message
            );
        }
    }

    #[test]
    fn check_draft_orders_problems_and_reports_x1_once() {
        let home = tempfile::tempdir().expect("temp home");
        let x1 = "profile.toml: network = \"none\" denies every host";
        let none_profile = "mixins = [\"fit-rb-disk-check\"]\n".to_string();
        let policy = "  - type: com.docker.sandbox/network-policy@2\n    config: {}\n";

        // Two network-policy capabilities under network = "none": one X1.
        let mut two = good_draft(home.path());
        two.profile_toml = none_profile.clone();
        two.kit_yaml = format!("{}{policy}", two.kit_yaml);
        assert_shape(
            &check_draft(&two, home.path()),
            &[(DraftSeverity::Error, x1)],
        );

        // [network-policy@2, host-mount@1] under network = "none": K3, then X1.
        let mut mixed = good_draft(home.path());
        mixed.profile_toml = none_profile;
        mixed.kit_yaml = format!(
            "schemaVersion: \"3\"\nkind: mixin\ncapabilities:\n{policy}  - type: \
             com.docker.sandbox/host-mount@1\n    config: {{}}\n"
        );
        assert_shape(
            &check_draft(&mixed, home.path()),
            &[
                (
                    DraftSeverity::Error,
                    "kit.yaml: capabilities[1]: host-mount@1 is not used",
                ),
                (DraftSeverity::Error, x1),
            ],
        );

        // No mixins and an unparseable kit: P2, then K1.
        let mut both = good_draft(home.path());
        both.profile_toml = "network = \"proxy\"\n".into();
        both.kit_yaml = "kind: [mixin\n".into();
        assert_shape(
            &check_draft(&both, home.path()),
            &[
                (
                    DraftSeverity::Error,
                    "profile.toml: mixins must name the draft's kit",
                ),
                (DraftSeverity::Error, "kit.yaml: "),
            ],
        );
    }

    #[test]
    fn write_draft_makes_a_new_root_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path().join("drafts");
        let target = FitTarget::parse("runbook:Disk Check").expect("target");
        let draft = write_draft(&root, &target, "kind: mixin\n", "network = \"none\"\n")
            .expect("write into a new root");
        for dir in [&root, &draft.dir] {
            let mode = fs::metadata(dir).expect("meta").permissions().mode() & 0o777;
            assert_eq!(mode, 0o700, "{}", dir.display());
        }
    }

    #[test]
    fn a_runbook_name_with_trailing_whitespace_round_trips() {
        let tmp = tempfile::tempdir().expect("temp dir");
        let root = tmp.path();
        let target = FitTarget::parse("runbook:x ").expect("trailing space is a valid name");
        write_draft(root, &target, "kind: mixin\n", "network = \"none\"\n").expect("write");
        let back = read_draft(root, &target).expect("read back");
        assert_eq!(back.target, target);
        assert_eq!(list_drafts(root), vec![target]);
    }
}
