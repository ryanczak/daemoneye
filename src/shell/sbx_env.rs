//! The create-time environment: `-e KEY=VALUE` and `--env-file <path>`
//! flags inserted into a `sbx create` argv before its workload. A child
//! module of `src/shell/mod.rs`, re-exported from `shell::sbx`, the way
//! `sbx_inspect`'s `insert_publish_args` is.

use std::collections::BTreeMap;
use std::path::PathBuf;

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
}
