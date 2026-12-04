pub use crate::shell::sbx::*;

/// The approved script `cmd` invokes, as `(name, args_tail)`; never under
/// sudo. `script_exists` answers whether `~/.daemoneye/scripts/<name>` is a
/// real script (production passes `resolve_script(..).is_ok()`). `None` is
/// an ordinary command: run it as it stands.
pub fn script_invocation(
    cmd: &str,
    script_exists: impl Fn(&str) -> bool,
) -> Option<(String, String)> {
    if crate::daemon::utils::command_has_sudo(cmd) {
        return None;
    }
    let cmd = canonicalize_scripts_dir_path(cmd);
    let (name, args_tail) = crate::scripts::parse_script_invocation(&cmd)?;
    if !script_exists(&name) {
        return None;
    }
    Some((name, args_tail))
}

/// The command `cmd` with a leading absolute path under the scripts
/// directory replaced by the bare script name, so
/// [`crate::scripts::parse_script_invocation`] stages and rewrites a
/// resolved `<scripts_dir>/<name>` exactly as it does a bare `name`; any
/// other absolute path is returned untouched and stays `None`.
fn canonicalize_scripts_dir_path(cmd: &str) -> String {
    let cmd = cmd.strip_prefix("sudo ").unwrap_or(cmd).trim_start();
    let first = cmd.split(char::is_whitespace).next().unwrap_or_default();
    let dir = crate::config::scripts_dir();
    let path = std::path::Path::new(first);
    if path.parent().and_then(|p| p.to_str()) == dir.to_str()
        && let Some(name) = path.file_name().and_then(|n| n.to_str())
    {
        let tail = cmd[first.len()..].to_string();
        return format!("{name}{tail}");
    }
    cmd.to_string()
}

#[cfg(test)]
#[path = "sbx_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sbx_create_tests.rs"]
mod create_tests;
