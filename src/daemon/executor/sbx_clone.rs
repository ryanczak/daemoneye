//! The create-time clone resolution: which host Git repository a kept
//! sandbox shell clones, checked lexically against `home`, the way
//! `resolve_mounts` is. A child module of `src/daemon/executor/mod.rs`.

/// The host repository `name`'s sandbox clones, or `None` when it is not a
/// kept sandbox shell or its profile takes no clone. `~/` is expanded
/// against `home` and the path canonicalized; a missing path or a refused
/// mount is an `Err`, carrying the profile's `clone` value as written.
/// The path is not checked to be a Git repository: sbx refuses that at
/// create.
pub fn clone_for(
    name: &str,
    profile: &crate::config::SandboxProfile,
    home: &std::path::Path,
) -> Result<Option<String>, String> {
    let written = match (&profile.clone, crate::shell::sbx::is_kept_sandbox(name)) {
        (Some(clone), true) => clone,
        _ => return Ok(None),
    };
    let expanded = match std::path::Path::new(written).strip_prefix("~") {
        Ok(rest) if rest.as_os_str().is_empty() => home.to_path_buf(),
        Ok(rest) => home.join(rest),
        Err(_) => std::path::PathBuf::from(written),
    };
    let canonical = std::fs::canonicalize(&expanded).map_err(|_| {
        format!("clone {written}: does not exist — create it, or fix the profile's clone")
    })?;
    let canonical_home = home.canonicalize().unwrap_or_else(|_| home.to_path_buf());
    if let Some(reason) = crate::config::sandbox_mount::refused_mount(&canonical, &canonical_home) {
        return Err(format!("clone {written}: {reason}"));
    }
    Ok(Some(canonical.display().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_home;

    fn clone_profile(clone: &str) -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            keep: true,
            clone: Some(clone.to_string()),
            ..Default::default()
        }
    }

    #[test]
    fn clone_applies_only_to_a_kept_sandbox() {
        let (_guard, home) = test_home();
        let dir = tempfile::tempdir().expect("tempdir");
        let profile = clone_profile(dir.path().to_str().expect("utf-8"));
        let canonical = std::fs::canonicalize(dir.path()).expect("canonical");
        for name in ["de-ghost-x", "de-shell-0123456789ab", "de-run-x"] {
            assert_eq!(
                clone_for(name, &profile, home.path()),
                Ok(None),
                "{name} is not a kept sandbox shell"
            );
        }
        assert_eq!(
            clone_for("de-shell-keep-web", &profile, home.path()),
            Ok(Some(canonical.display().to_string())),
            "a kept sandbox shell clones"
        );
    }

    #[test]
    fn a_missing_or_refused_clone_is_an_error() {
        let (_guard, home) = test_home();
        let missing = clone_profile("~/nosuch-repo-anywhere");
        assert_eq!(
            clone_for("de-shell-keep-web", &missing, home.path()),
            Err(
                "clone ~/nosuch-repo-anywhere: does not exist — create it, or fix the profile's \
                 clone"
                    .to_string()
            ),
            "a missing path"
        );
        let home_clone = clone_profile("~");
        let canonical_home = home
            .path()
            .canonicalize()
            .unwrap_or_else(|_| home.path().to_path_buf());
        let reason = crate::config::sandbox_mount::refused_mount(&canonical_home, &canonical_home)
            .expect("home is a refused mount");
        assert_eq!(
            clone_for("de-shell-keep-web", &home_clone, home.path()),
            Err(format!("clone ~: {reason}")),
            "home itself is refused"
        );
    }
}
