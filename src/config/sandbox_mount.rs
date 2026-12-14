//! The `[sandbox.profile.<name>.mounts]` key: each mount is an **sbx
//! workspace** on the local create — a host directory bound at a sandbox
//! path, with no kit declaration anywhere. A workspace is read-only unless
//! the mount says `writable = true`. The refused set is the paths the PE
//! ruled never mountable — the daemon's own state (which holds
//! `etc/secrets/`), sbx's own state, `/` and `$HOME`.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One declared host mount (`[[sandbox.profile.<name>.mounts]]`): a host
/// directory bound as an sbx workspace on the local create — sbx mounts the
/// host directory at the sandbox path, with no kit declaration anywhere.
/// The host side is absolute (or `~/…`); a workspace is read-only unless
/// `writable` is true, which a fit sets only when a trial showed the target
/// writing there. Default: read-only.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct SandboxMount {
    /// The host directory to bind: absolute, or `~/…` expanded against the
    /// daemon's `$HOME`. Refused when it is the daemon's own state, sbx's
    /// own state, `$HOME` itself, or `/`.
    pub host: String,
    /// The sandbox path the workspace appears as inside the sandbox.
    /// Absolute; never `/`, never `/de` or inside it (DaemonEye stages its
    /// own scripts and skills there, and a workspace would shadow them).
    pub path: String,
    /// `true` makes the workspace read-write; `false` (the default) makes
    /// it read-only. A fit sets `writable = true` only when a trial showed
    /// the target writing there.
    #[serde(default)]
    pub writable: bool,
}

/// Is `candidate` inside `root` or an ancestor of it? A mount of a parent
/// exposes the child, so both directions are refused.
fn inside_or_ancestor(candidate: &Path, root: &Path) -> bool {
    candidate.starts_with(root) || root.starts_with(candidate)
}

/// The reason `host` must never be mounted, or `None` when it is
/// mountable. Pure: the caller passes `home` (`$HOME`), no file system and
/// no `HOME` read. Refused: `/` and `home` itself; anything inside or an
/// ancestor of the daemon's own state (`home/.daemoneye`, which holds
/// `etc/secrets/`) and of sbx's own state (`home/.sbx`,
/// `home/.local/share/sandboxes`, `home/.local/state/sandboxes`,
/// `home/.config/sbx` — its daemon socket and credential binding).
pub fn refused_mount(host: &Path, home: &Path) -> Option<String> {
    if host == Path::new("/") {
        return Some(format!(
            "{} is the filesystem root: mounting it exposes every host path",
            host.display()
        ));
    }
    if host == home {
        return Some(format!(
            "{} is $HOME: mounting it exposes every host path under the daemon's user",
            host.display()
        ));
    }
    let daemoneye = home.join(".daemoneye");
    let sbx_state = [
        home.join(".sbx"),
        home.join(".local/share/sandboxes"),
        home.join(".local/state/sandboxes"),
        home.join(".config/sbx"),
    ];
    if inside_or_ancestor(host, &daemoneye) {
        return Some(format!(
            "{} is inside or contains the daemon's own state ({}), which holds etc/secrets/",
            host.display(),
            daemoneye.display()
        ));
    }
    if let Some(root) = sbx_state.iter().find(|root| inside_or_ancestor(host, root)) {
        return Some(format!(
            "{} is inside or contains sbx's own state ({}), which holds its daemon socket \
             and its credential binding",
            host.display(),
            root.display()
        ));
    }
    None
}

/// Check one declared mount lexically and return the expanded host path:
/// a `~/…` host expands against `home`; everything else must already be
/// absolute. Refused: a relative (non-`~/`) host, a sandbox path that is
/// not absolute or is `/`, a `..` component in either, a `:` in either
/// (which would break the `HOST:SANDBOX_PATH` workspace spec), and whatever
/// [`refused_mount`] refuses on the expanded host.
pub fn check_mount(mount: &SandboxMount, home: &Path) -> Result<PathBuf, String> {
    let host = Path::new(&mount.host);
    let expanded = if let Ok(rest) = host.strip_prefix("~") {
        if rest == Path::new("") {
            home.to_path_buf()
        } else {
            home.join(rest)
        }
    } else if host.is_absolute() {
        host.to_path_buf()
    } else {
        return Err(format!(
            "host {:?} is neither absolute nor `~/…` — an absolute path, or one \
             starting with `~/`",
            mount.host
        ));
    };
    for (name, value) in [("host", &mount.host), ("path", &mount.path)] {
        if value.contains(':') {
            return Err(format!(
                "{name} {value:?} contains a `:`, which would break the \
                 `HOST:SANDBOX_PATH` workspace spec"
            ));
        }
        if Path::new(value)
            .components()
            .any(|c| c == std::path::Component::ParentDir)
        {
            return Err(format!("{name} {value:?} contains a `..` path component"));
        }
    }
    let path = Path::new(&mount.path);
    if path != Path::new("/") && !path.is_absolute() {
        return Err(format!(
            "path {:?} is not absolute — the sandbox path is the workspace's \
             mount point inside the sandbox",
            mount.path
        ));
    }
    if path == Path::new("/") {
        return Err("path \"/\" is the sandbox root — mount a directory below it".to_string());
    }
    if path == Path::new("/de") || path.starts_with("/de/") {
        return Err(format!(
            "path {:?} is /de or inside it — DaemonEye stages its scripts and \
             skills there, and a workspace would shadow them",
            mount.path
        ));
    }
    match refused_mount(&expanded, home) {
        Some(reason) => Err(format!("host {}: {reason}", mount.host)),
        None => Ok(expanded),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn home() -> &'static Path {
        Path::new("/home/u")
    }

    fn mount(host: &str, path: &str) -> SandboxMount {
        SandboxMount {
            host: host.to_string(),
            path: path.to_string(),
            writable: false,
        }
    }

    #[test]
    fn refused_mount_refuses_root_home_and_daemoneye() {
        for host in [
            "/",
            "/home/u",
            "/home/u/.daemoneye",
            "/home/u/.daemoneye/etc/secrets",
            "/home",
        ] {
            let reason = refused_mount(Path::new(host), home());
            assert!(reason.is_some(), "{host} must be refused, got {reason:?}");
            assert!(
                reason.as_deref().unwrap_or_default().contains(host),
                "the refusal names the host path: {reason:?}"
            );
        }
    }

    #[test]
    fn refused_mount_refuses_sbx_state() {
        for host in [
            "/home/u/.sbx",
            "/home/u/.local/share/sandboxes",
            "/home/u/.local/state/sandboxes",
            "/home/u/.config/sbx",
            "/home/u/.local",
        ] {
            let reason = refused_mount(Path::new(host), home());
            assert!(reason.is_some(), "{host} must be refused, got {reason:?}");
        }
    }

    #[test]
    fn refused_mount_allows_an_unrelated_directory() {
        for host in ["/srv/reports", "/home/u/projects/data"] {
            assert_eq!(
                refused_mount(Path::new(host), home()),
                None,
                "{host} is mountable"
            );
        }
    }

    #[test]
    fn check_mount_refuses_relative_dotdot_colon_and_root_path() {
        let home = home();
        // A relative host that is not `~/…`.
        assert_eq!(
            check_mount(&mount("srv/reports", "/mnt/reports"), home).err(),
            Some(
                "host \"srv/reports\" is neither absolute nor `~/…` — an absolute path, \
                 or one starting with `~/`"
                    .to_string()
            )
        );
        // A non-absolute sandbox path.
        assert_eq!(
            check_mount(&mount("/srv/reports", "mnt/reports"), home).err(),
            Some(
                "path \"mnt/reports\" is not absolute — the sandbox path is the \
                 workspace's mount point inside the sandbox"
                    .to_string()
            )
        );
        // A `/` sandbox path.
        assert_eq!(
            check_mount(&mount("/srv/reports", "/"), home).err(),
            Some("path \"/\" is the sandbox root — mount a directory below it".to_string())
        );
        // A `..` in the host and in the path.
        assert_eq!(
            check_mount(&mount("/srv/../etc", "/mnt/x"), home).err(),
            Some("host \"/srv/../etc\" contains a `..` path component".to_string())
        );
        assert_eq!(
            check_mount(&mount("/srv/reports", "/mnt/../x"), home).err(),
            Some("path \"/mnt/../x\" contains a `..` path component".to_string())
        );
        // A `:` in the host and in the path.
        assert_eq!(
            check_mount(&mount("/srv/reports:x", "/mnt/x"), home).err(),
            Some(
                "host \"/srv/reports:x\" contains a `:`, which would break the \
                 `HOST:SANDBOX_PATH` workspace spec"
                    .to_string()
            )
        );
        assert_eq!(
            check_mount(&mount("/srv/reports", "/mnt/x:y"), home).err(),
            Some(
                "path \"/mnt/x:y\" contains a `:`, which would break the \
                 `HOST:SANDBOX_PATH` workspace spec"
                    .to_string()
            )
        );
        // A refused host, after expansion.
        let refused = check_mount(&mount("/home/u/.daemoneye", "/mnt/x"), home)
            .err()
            .unwrap_or_default();
        assert!(
            refused.contains("/home/u/.daemoneye"),
            "a daemon-state mount is refused naming the path: {refused}"
        );
        // `~/data` expands to `/home/u/data`, which is mountable.
        assert_eq!(
            check_mount(&mount("~/data", "/mnt/data"), home),
            Ok(PathBuf::from("/home/u/data"))
        );
    }

    #[test]
    fn check_mount_refuses_a_path_under_de() {
        let home = home();
        for path in ["/de", "/de/scripts"] {
            let got = check_mount(&mount("/srv/x", path), home)
                .err()
                .unwrap_or_else(|| format!("{path} must be refused"));
            assert!(got.contains(path), "the refusal names the path: {got}");
        }
        assert_eq!(
            check_mount(&mount("/srv/x", "/del/x"), home),
            Ok(PathBuf::from("/srv/x")),
            "/del/x is not /de"
        );
        assert_eq!(
            check_mount(&mount("/srv/x", "/data"), home),
            Ok(PathBuf::from("/srv/x")),
            "/data is not /de"
        );
    }

    #[test]
    fn sandbox_mount_defaults_to_read_only() {
        let got: SandboxMount = toml::from_str("host = \"/srv/x\"\npath = \"/mnt/x\"\n").unwrap();
        assert!(!got.writable, "writable defaults to false");
        let got: SandboxMount =
            toml::from_str("host = \"/srv/x\"\npath = \"/mnt/x\"\nwritable = true\n").unwrap();
        assert!(got.writable, "`writable = true` parses");
    }
}
