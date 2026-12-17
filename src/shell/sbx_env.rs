//! The create-time environment: `-e KEY=VALUE` and `--env-file <path>`
//! flags inserted into a `sbx create` argv before its workload. A child
//! module of `src/shell/mod.rs`, re-exported from `shell::sbx`, the way
//! `sbx_inspect`'s `insert_publish_args` is.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::config::{SandboxConfig, SandboxProfile};

/// Insert, before the workload (the argv's last element), `-e KEY=VALUE`
/// for each env entry in key order, then `--env-file <path>` for each file
/// in order. sbx applies create-time `-e` over a file's same key, and both
/// reach every later `exec`.
pub fn insert_env_args(
    argv: &mut Vec<String>,
    env: &BTreeMap<String, String>,
    env_files: &[PathBuf],
) {
    if env.is_empty() && env_files.is_empty() {
        return;
    }
    let workload = argv.pop();
    for (key, value) in env {
        argv.push("-e".to_string());
        argv.push(format!("{key}={value}"));
    }
    for path in env_files {
        argv.push("--env-file".to_string());
        argv.push(path.display().to_string());
    }
    if let Some(workload) = workload {
        argv.push(workload);
    }
}

/// The exec-time options a sandbox profile carries: the working directory
/// and the user every command in the sandbox runs as, applied at
/// `sbx exec` (`-w <dir>`, `-u <user>`). A cloud profile carries neither
/// (10a refuses a cloud profile's `user` at load), so `default()` is
/// correct there too.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecOpts {
    pub workdir: Option<String>,
    pub user: Option<String>,
}

impl ExecOpts {
    /// The options of `profile`, each taken only when set.
    pub fn from_profile(profile: &SandboxProfile) -> ExecOpts {
        ExecOpts {
            workdir: profile.workdir.clone(),
            user: profile.user.clone(),
        }
    }

    /// The options of the profile `name` names, following the
    /// `profile_for` rule: an unknown or absent name gives the default.
    pub fn for_profile_name(cfg: &SandboxConfig, name: Option<&str>) -> ExecOpts {
        name.and_then(|n| cfg.profile.get(n))
            .map(Self::from_profile)
            .unwrap_or_default()
    }
}

/// The exec flags for `opts`, in the order the parser pins: `-u <user>`
/// then `-w <dir>`, each only when set.
pub fn exec_opt_args(opts: &ExecOpts) -> Vec<String> {
    let mut args = Vec::new();
    if let Some(user) = &opts.user {
        args.push("-u".to_string());
        args.push(user.clone());
    }
    if let Some(dir) = &opts.workdir {
        args.push("-w".to_string());
        args.push(dir.clone());
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn env_args_go_before_the_workload() {
        let mut argv: Vec<String> = ["create", "--name", "n", "shell"]
            .into_iter()
            .map(str::to_string)
            .collect();
        insert_env_args(
            &mut argv,
            &BTreeMap::from([
                ("B".to_string(), "2".to_string()),
                ("A".to_string(), "1".to_string()),
            ]),
            &[PathBuf::from("/h/x.env")],
        );
        assert_eq!(
            argv,
            vec![
                "create",
                "--name",
                "n",
                "-e",
                "A=1",
                "-e",
                "B=2",
                "--env-file",
                "/h/x.env",
                "shell"
            ]
        );
    }

    // ── exec options (M50 10b)

    #[test]
    fn exec_opts_come_from_the_named_profile() {
        let mut cfg = crate::config::SandboxConfig::default();
        cfg.profile.insert(
            "rooted".to_string(),
            crate::config::SandboxProfile {
                workdir: Some("/srv".to_string()),
                user: Some("root".to_string()),
                ..Default::default()
            },
        );
        assert_eq!(
            ExecOpts::for_profile_name(&cfg, Some("rooted")),
            ExecOpts {
                workdir: Some("/srv".to_string()),
                user: Some("root".to_string())
            },
            "the named profile's workdir and user"
        );
        assert_eq!(
            ExecOpts::for_profile_name(&cfg, None),
            ExecOpts::default(),
            "an absent name gives the default"
        );
        assert_eq!(
            ExecOpts::for_profile_name(&cfg, Some("nosuch")),
            ExecOpts::default(),
            "an unknown name gives the default"
        );
        let both = ExecOpts {
            workdir: Some("/srv".to_string()),
            user: Some("root".to_string()),
        };
        assert_eq!(
            exec_opt_args(&both),
            vec!["-u", "root", "-w", "/srv"],
            "user before workdir"
        );
        assert_eq!(
            exec_opt_args(&ExecOpts {
                workdir: Some("/srv".to_string()),
                user: None
            }),
            vec!["-w", "/srv"],
            "workdir alone"
        );
        assert_eq!(exec_opt_args(&ExecOpts::default()), Vec::<String>::new());
    }
}
