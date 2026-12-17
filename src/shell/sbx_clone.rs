//! The create-time clone: `--clone <repo> <repo> [HOST:PATH:ro …]`
//! inserted into a `sbx create` argv before its workload. A child
//! module of `src/shell/mod.rs`, re-exported from `shell::sbx`, the way
//! `sbx_env`'s `insert_env_args` is.

/// Insert `--clone` immediately before the workload (the argv's last
/// element), then append `repo` and every mount after the workload, so
/// the repository is the first workspace (sbx v0.56.0, measured).
pub fn insert_clone_args(argv: &mut Vec<String>, repo: &str, mounts: &[String]) {
    let workload = argv.pop();
    argv.push("--clone".to_string());
    if let Some(workload) = workload {
        argv.push(workload);
    }
    argv.push(repo.to_string());
    argv.extend(mounts.iter().cloned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clone_args_put_the_repo_first() {
        let mut argv: Vec<String> = ["create", "--name", "n", "--no-progress", "shell"]
            .into_iter()
            .map(str::to_string)
            .collect();
        insert_clone_args(&mut argv, "/r", &["/m:/mnt/m:ro".to_string()]);
        assert_eq!(
            argv,
            vec![
                "create",
                "--name",
                "n",
                "--no-progress",
                "--clone",
                "shell",
                "/r",
                "/m:/mnt/m:ro"
            ]
        );
    }
}
