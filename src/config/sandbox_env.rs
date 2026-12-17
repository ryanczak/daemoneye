//! The `[sandbox.profile.<name>]` environment keys — `env`, `env_file`,
//! `workdir` and `user` — checked lexically before any `sbx` call, the way
//! `sandbox_ports` checks a port spec. Each problem is one message; the
//! caller decides what to do with it.

use std::path::{Path, PathBuf};

/// `[A-Za-z_][A-Za-z0-9_]*` — the shape both sbx and every shell need.
fn env_name_is_valid(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_one_line(value: &str) -> bool {
    !value.contains('\n') && !value.contains('\r') && !value.contains('\0')
}

/// The upper-cased names that mark an env entry as a secret in disguise.
const SECRET_TOKENS: &[&str] = &[
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "PRIVATE_KEY",
    "CREDENTIAL",
];

/// One env entry's problems, as whole messages: a bad name, the daemon's
/// own name, a multi-line value, and a warning when the name looks like a
/// secret. Pure.
pub fn env_entry_problems(name: &str, key: &str, value: &str) -> Vec<String> {
    let prefix = format!("[sandbox] profile.{name} env \"{key}\": ");
    let mut out = Vec::new();
    if !env_name_is_valid(key) {
        out.push(format!(
            "{prefix}a name is letters, digits and _, not starting with a digit"
        ));
    }
    if key == "DE_SHELL" {
        out.push(format!("{prefix}the name is the daemon's own"));
    }
    if !is_one_line(value) {
        out.push(format!("{prefix}a value is one line"));
    }
    out.extend(secret_warning(name, key));
    out
}

/// The warning for an env name that looks like a secret, or `None`.
fn secret_warning(name: &str, key: &str) -> Option<String> {
    let upper = key.to_ascii_uppercase();
    SECRET_TOKENS.iter().any(|t| upper.contains(t)).then(|| {
        format!(
            "[sandbox] profile.{name} env \"{key}\" looks like a secret: env values sit in \
             config.toml and in sbx's argv; use [[sandbox.profile.{name}.secrets]] or env_file"
        )
    })
}

/// The profile's secret-looking-name warnings, exactly as
/// [`profile_env_problems`] words them: the one env problem that is a
/// `Warning`. The caller classifies by equality with these, never by the
/// message text, which interpolates the operator's own key.
pub fn env_secret_warnings(name: &str, profile: &crate::config::SandboxProfile) -> Vec<String> {
    profile
        .env
        .keys()
        .filter_map(|key| secret_warning(name, key))
        .collect()
}

/// Expand one `env_file` entry: `~/x` becomes `home.join("x")`, an absolute
/// path is kept, and anything else is refused with the `env_file` reason.
pub fn expand_env_file(entry: &str, home: &Path) -> Result<PathBuf, String> {
    if let Some(rest) = entry.strip_prefix("~/") {
        Ok(home.join(rest))
    } else if Path::new(entry).is_absolute() {
        Ok(PathBuf::from(entry))
    } else {
        Err(format!(
            "env_file entry \"{entry}\": a path is absolute or starts with ~/"
        ))
    }
}

/// Expand every `env_file` entry of `profile`, in order; the first refused
/// entry fails the list with [`expand_env_file`]'s own reason, unwrapped.
pub fn expand_env_files(
    profile: &crate::config::SandboxProfile,
    home: &Path,
) -> Result<Vec<PathBuf>, String> {
    profile
        .env_file
        .iter()
        .map(|entry| expand_env_file(entry, home))
        .collect()
}

/// One profile's env, env_file, workdir and user problems, as
/// `(key, message)` pairs in this order: env (by key), env_file (by index),
/// workdir, user. `key` is the config key the diagnostic sits at.
pub fn profile_env_problems(
    name: &str,
    profile: &crate::config::SandboxProfile,
) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, value) in &profile.env {
        out.extend(
            env_entry_problems(name, key, value)
                .into_iter()
                .map(|m| ("env".to_string(), m)),
        );
    }
    for (index, entry) in profile.env_file.iter().enumerate() {
        if expand_env_file(entry, Path::new("/")).is_err() {
            out.push((
                "env_file".to_string(),
                format!(
                    "[sandbox] profile.{name} env_file[{index}] \"{entry}\": a path is \
                     absolute or starts with ~/"
                ),
            ));
        }
    }
    if let Some(workdir) = &profile.workdir
        && (!workdir.starts_with('/') || !is_one_line(workdir))
    {
        out.push((
            "workdir".to_string(),
            format!(
                "[sandbox] profile.{name} workdir \"{workdir}\": an absolute path inside \
                 the sandbox"
            ),
        ));
    }
    if let Some(user) = &profile.user {
        if profile.cloud.is_some() {
            out.push((
                "user".to_string(),
                format!(
                    "[sandbox] profile.{name} user: a cloud sandbox runs commands as its \
                     own user (sbx exec --user is local-only)"
                ),
            ));
        } else if !user_shape_is_valid(user) {
            out.push((
                "user".to_string(),
                format!("[sandbox] profile.{name} user \"{user}\": <name|uid>[:<group|gid>]"),
            ));
        }
    }
    out
}

/// `^[A-Za-z0-9_][A-Za-z0-9_.-]*(:[A-Za-z0-9_][A-Za-z0-9_.-]*)?$`.
fn user_shape_is_valid(user: &str) -> bool {
    let part = |s: &str| {
        let mut chars = s.chars();
        matches!(chars.next(), Some(c) if c.is_ascii_alphanumeric() || c == '_')
            && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))
    };
    match user.split_once(':') {
        Some((name, group)) => part(name) && part(group),
        None => part(user),
    }
}

#[cfg(test)]
mod tests {
    // ── env, workdir and user (M50 10a)
    use super::*;

    fn problems(pairs: Vec<(&str, String)>) -> Vec<(String, String)> {
        pairs.into_iter().map(|(k, m)| (k.to_string(), m)).collect()
    }

    fn profile_with(
        env: &[(&str, &str)],
        env_file: &[&str],
        workdir: Option<&str>,
        user: Option<&str>,
    ) -> crate::config::SandboxProfile {
        crate::config::SandboxProfile {
            env: env
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            env_file: env_file.iter().map(|e| e.to_string()).collect(),
            workdir: workdir.map(str::to_string),
            user: user.map(str::to_string),
            ..Default::default()
        }
    }

    #[test]
    fn env_keys_are_names() {
        let profile = profile_with(
            &[
                ("1X", "v"),
                ("A-B", "v"),
                ("DE_SHELL", "v"),
                ("PATH_EXTRA", "v"),
                ("_x", "v"),
            ],
            &[],
            None,
            None,
        );
        assert_eq!(
            profile_env_problems("p", &profile),
            problems(vec![
                (
                    "env",
                    "[sandbox] profile.p env \"1X\": a name is letters, digits and _, not \
                     starting with a digit"
                        .to_string()
                ),
                (
                    "env",
                    "[sandbox] profile.p env \"A-B\": a name is letters, digits and _, not \
                     starting with a digit"
                        .to_string()
                ),
                (
                    "env",
                    "[sandbox] profile.p env \"DE_SHELL\": the name is the daemon's own"
                        .to_string()
                ),
            ])
        );
    }

    #[test]
    fn an_env_value_is_one_line() {
        let profile = profile_with(&[("A", "a\nb")], &[], None, None);
        assert_eq!(
            profile_env_problems("p", &profile),
            problems(vec![(
                "env",
                "[sandbox] profile.p env \"A\": a value is one line".to_string(),
            )])
        );
    }

    #[test]
    fn a_secret_looking_env_key_warns() {
        let expected = |key: &str| {
            (
                "env",
                format!(
                    "[sandbox] profile.p env \"{key}\" looks like a secret: env values sit in \
                     config.toml and in sbx's argv; use [[sandbox.profile.p.secrets]] or \
                     env_file"
                ),
            )
        };
        let profile = profile_with(
            &[
                ("GITHUB_TOKEN", "v"),
                ("db_password", "v"),
                ("MY_API_KEY", "v"),
            ],
            &[],
            None,
            None,
        );
        assert_eq!(
            profile_env_problems("p", &profile),
            problems(vec![
                expected("GITHUB_TOKEN"),
                expected("MY_API_KEY"),
                expected("db_password"),
            ])
        );
        let clean = profile_with(&[("LOG_LEVEL", "v")], &[], None, None);
        assert_eq!(profile_env_problems("p", &clean), vec![]);
    }

    #[test]
    fn env_files_expand_against_home() {
        let home = Path::new("/h");
        assert_eq!(
            expand_env_file("~/x.env", home),
            Ok(PathBuf::from("/h/x.env"))
        );
        assert_eq!(
            expand_env_file("/etc/app.env", home),
            Ok(PathBuf::from("/etc/app.env"))
        );
        assert_eq!(
            expand_env_file("rel.env", home),
            Err("env_file entry \"rel.env\": a path is absolute or starts with ~/".to_string())
        );
    }

    #[test]
    fn a_workdir_is_absolute() {
        let ok = profile_with(&[], &[], Some("/srv/app"), None);
        assert_eq!(profile_env_problems("p", &ok), vec![]);
        let relative = profile_with(&[], &[], Some("srv"), None);
        assert_eq!(
            profile_env_problems("p", &relative),
            problems(vec![(
                "workdir",
                "[sandbox] profile.p workdir \"srv\": an absolute path inside the sandbox"
                    .to_string()
            )])
        );
        let multiline = profile_with(&[], &[], Some("/a\nb"), None);
        assert_eq!(
            profile_env_problems("p", &multiline),
            problems(vec![(
                "workdir",
                "[sandbox] profile.p workdir \"/a\nb\": an absolute path inside the sandbox"
                    .to_string()
            )])
        );
    }

    #[test]
    fn a_user_is_name_or_uid_with_an_optional_group() {
        for user in ["root", "1000", "agent:agent", "1000:1000"] {
            let ok = profile_with(&[], &[], None, Some(user));
            assert_eq!(profile_env_problems("p", &ok), vec![], "user {user}");
        }
        for user in ["a b", ":g", "u:"] {
            let bad = profile_with(&[], &[], None, Some(user));
            assert_eq!(
                profile_env_problems("p", &bad),
                problems(vec![(
                    "user",
                    format!("[sandbox] profile.p user \"{user}\": <name|uid>[:<group|gid>]")
                )]),
                "user {user}"
            );
        }
    }
}
