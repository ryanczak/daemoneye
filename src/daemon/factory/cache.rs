//! A repository's build caches: directories on this host that its local
//! sandboxes have at `/cache`, one for the checks, one for the executor and one for
//! the architect. A repository has one run at a time, and a run one sandbox of
//! each kind, so nothing shares a cache at the same time.
//!
//! The code under review writes here, and a sandbox that could not be removed
//! may still do so. So nothing on this host follows a link in it or runs
//! anything from it, and no command of the executor or the architect reaches the one of the
//! checks. The code they wrote does, when the gates run it.

use std::collections::HashSet;
use std::fs::{OpenOptions, Permissions};
use std::io::ErrorKind;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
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

/// Whose sandboxes a cache is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// The gates and the reviewer's commands.
    Checks,
    Executor,
    /// The commands of the architect, who takes over code.
    Architect,
}

/// Where a cache is, and how much it may hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildCache {
    dir: PathBuf,
    max: u64,
}

impl BuildCache {
    /// The cache of `repo` for `part`, or none when the configuration turns it
    /// off.
    pub fn of(config: &Config, home: &Path, repo: &Path, part: Part) -> Option<BuildCache> {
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
            dir: dir.join(match part {
                Part::Checks => "checks",
                Part::Executor => "executor",
                Part::Architect => "architect",
            }),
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

    /// The directory is there and holds no more than it may. When its size
    /// cannot be told, it is an error.
    fn make_ready(&self) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("{}: {e}", self.dir.display());
        let size = match size_of(&self.dir, 0, &mut HashSet::new()) {
            Err(e) if e.kind() == ErrorKind::NotFound => 0,
            size => size.map_err(failed)?,
        };
        if size > self.max {
            log::info!("emptying {}: it holds {size} bytes", self.dir.display());
            // It follows no link either, and the look has opened each
            // directory.
            std::fs::remove_dir_all(&self.dir).map_err(failed)?;
        }
        std::fs::create_dir_all(&self.dir).map_err(failed)
    }
}

/// How deep the cache's directories go. What removes them needs stack and a
/// descriptor for each.
const DEEPEST: usize = 200;

/// The disk space of what is under `dir`; a file with several names counts
/// once. A directory that the daemon could not read or change is opened to it.
///
/// Each step goes through a descriptor of the directory it is in, so a link
/// is not followed, also one that takes a directory's place meanwhile.
fn size_of(dir: &Path, depth: usize, seen: &mut HashSet<(u64, u64)>) -> std::io::Result<u64> {
    if depth > DEEPEST {
        return Err(std::io::Error::other("its directories go too deep"));
    }
    let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_DIRECTORY;
    let opened = OpenOptions::new()
        .read(true)
        .custom_flags(flags)
        .open(dir)?;
    let inside = PathBuf::from(format!("/proc/self/fd/{}", opened.as_raw_fd()));
    let mode = opened.metadata()?.mode();
    if mode & 0o700 != 0o700 {
        std::fs::set_permissions(&inside, Permissions::from_mode(mode & 0o777 | 0o700))?;
    }
    let mut size = 0;
    for entry in std::fs::read_dir(&inside)? {
        let entry = entry?;
        let found = entry.metadata().and_then(|meta| {
            if meta.is_dir() {
                size_of(&entry.path(), depth + 1, seen)
            } else if meta.nlink() == 1 || seen.insert((meta.dev(), meta.ino())) {
                Ok(meta.blocks() * 512)
            } else {
                Ok(0)
            }
        });
        size += match found {
            // Gone since, or something else took its place.
            Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => 0,
            found => found?,
        };
    }
    Ok(size)
}
