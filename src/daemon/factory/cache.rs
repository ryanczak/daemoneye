//! The build cache of a repository's checks: a directory on this host that
//! each of their local sandboxes has at `/cache`. A repository has one run at a
//! time and a run one sandbox, so nothing shares it at the same time.
//!
//! The code under review writes here, so nothing on this host follows a link in
//! it or runs anything from it, and the executor does not get it.

use std::collections::HashSet;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::config::{Config, SandboxConfig, SandboxMount, check_mount};

#[cfg(test)]
#[path = "cache_tests.rs"]
mod tests;

/// Where a sandbox has it.
const INSIDE: &str = "/cache";

/// What brings each toolchain there. Go's modules are read-only otherwise.
const ENV: &[(&str, &str)] = &[
    ("CARGO_HOME", "/cache/cargo"),
    ("CARGO_TARGET_DIR", "/cache/target"),
    ("GOCACHE", "/cache/go-build"),
    ("GOMODCACHE", "/cache/go-mod"),
    ("GOFLAGS", "-modcacherw"),
    ("PIP_CACHE_DIR", "/cache/pip"),
    ("npm_config_cache", "/cache/npm"),
];

/// Where a repository's cache is, and how much it may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildCache {
    dir: PathBuf,
    max: u64,
}

impl BuildCache {
    /// The cache for the checks of `repo`, or none when the configuration
    /// turns it off.
    pub fn of(config: &Config, home: &Path, repo: &Path) -> Option<BuildCache> {
        let max = config.factory.sandboxes.cache_max.get();
        let hash = Sha256::digest(repo.as_os_str().as_encoded_bytes());
        let hash: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
        // A `:` would end the path in sbx's words for a mount.
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
        let name = repo.file_name().unwrap_or_default().to_string_lossy();
        let name: String = name
            .chars()
            .map(|c| if plain(c) { c } else { '-' })
            .collect();
        let root = config.factory.workspace_root_against(home);
        let dir = root.join(".cache").join(format!("{name}-{hash}"));
        (max > 0).then(|| BuildCache {
            dir: dir.join("checks"),
            max,
        })
    }

    /// `config` with the cache in its profile `name`, for a sandbox that
    /// opens now. A cloud profile stays as it is, and so does one that already
    /// has something at the cache's place. Without a cache a build is slow, not
    /// wrong, so a problem with it is only logged.
    pub fn into_profile(&self, config: &SandboxConfig, name: &str) -> SandboxConfig {
        let mut config = config.clone();
        let Some(mut profile) = config.factory_profile(name) else {
            return config;
        };
        let taken = |mount: &SandboxMount| Path::new(&mount.path).starts_with(INSIDE);
        if profile.cloud.is_some() || profile.mounts.iter().any(taken) {
            return config;
        }
        let mount = SandboxMount {
            host: self.dir.to_string_lossy().into_owned(),
            path: INSIDE.to_string(),
            writable: true,
        };
        let home = crate::daemon::executor::sbx_lifecycle::mount_home();
        let ready = check_mount(&mount, &home).and_then(|_| self.make_ready());
        if let Err(e) = ready {
            log::warn!("no build cache for this sandbox: {e}");
            return config;
        }
        profile.mounts.push(mount);
        for (key, value) in ENV {
            let entry = profile.env.entry(key.to_string());
            entry.or_insert_with(|| value.to_string());
        }
        config.profile.insert(name.to_string(), profile);
        config
    }

    /// The directory is there and holds no more than it may.
    fn make_ready(&self) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        let size = size_of(&self.dir);
        if size > self.max {
            log::info!("emptying {}: it holds {size} bytes", self.dir.display());
            empty(&self.dir).map_err(failed)?;
        }
        std::fs::create_dir_all(&self.dir).map_err(failed)
    }
}

/// The disk space of what is under `dir`. A file with several names counts
/// once, a link is not followed, and what cannot be read counts as nothing.
fn size_of(dir: &Path) -> u64 {
    let (mut size, mut seen, mut left) = (0, HashSet::new(), vec![dir.to_path_buf()]);
    while let Some(dir) = left.pop() {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_dir() {
                left.push(entry.path());
            } else if meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino())) {
                size += meta.blocks() * 512;
            }
        }
    }
    size
}

/// Removes `dir` with all that is in it, also from directories that are
/// read-only.
fn empty(dir: &Path) -> std::io::Result<()> {
    let mut left = vec![dir.to_path_buf()];
    while let Some(dir) = left.pop() {
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
        for entry in std::fs::read_dir(&dir)? {
            let entry = entry?;
            // Not that of a link's target.
            if entry.file_type()?.is_dir() {
                left.push(entry.path());
            }
        }
    }
    std::fs::remove_dir_all(dir)
}
