//! The prompt roles: every system prompt is a role on top of one built-in
//! base (M52 05b1). A role is a name; its text is read from
//! `etc/prompts/<name>.md` when that file exists, and otherwise comes from
//! the built-in text for the roles that ship (`daemoneye`, `sre`). The base
//! is compiled in and never written to disk.

/// The compiled-in base every system prompt ends with.
pub const BASE_PROMPT: &str = include_str!("../../assets/prompts/base.md");

/// The built-in roles, in listing order. Each is written to
/// `etc/prompts/<name>.md` on first start (see `config::seeds`).
pub const BUILTIN_ROLES: &[&str] = &["daemoneye", "sre"];

const ROLE_DAEMONEYE: &str = include_str!("../../assets/prompts/roles/daemoneye.md");
const ROLE_SRE: &str = include_str!("../../assets/prompts/roles/sre.md");

fn builtin_role_text(name: &str) -> Option<&'static str> {
    match name {
        "daemoneye" => Some(ROLE_DAEMONEYE),
        "sre" => Some(ROLE_SRE),
        _ => None,
    }
}

/// The compiled-in text for a built-in role, ignoring any file on disk.
/// The seeding and overwrite paths must always write this, never the file.
pub fn builtin_role_of(name: &str) -> Option<&'static str> {
    builtin_role_text(name)
}

/// The role's text: the file `etc/prompts/<name>.md` when it exists, else
/// the built-in for a role that ships. `None` for a name that fails
/// `validate_path_name`, or that has neither a file nor a built-in.
pub fn role_text(name: &str) -> Option<String> {
    // An invalid name would join into a path outside etc/prompts/. The
    // read path accepts every name `validate_path_name` takes — a
    // hand-made `Upper.md` has text; the write paths and the CLI's
    // create, edit and delete keep the stricter `check_role_name`.
    crate::util::validate_path_name("role name", name).ok()?;
    match std::fs::read_to_string(prompts_dir_role_file(name)) {
        Ok(text) => Some(text),
        Err(_) => builtin_role_text(name).map(str::to_string),
    }
}

fn prompts_dir_role_file(name: &str) -> std::path::PathBuf {
    crate::config::prompts_dir().join(format!("{name}.md"))
}

/// The role file's path under `etc/prompts/`. Only reached with a name
/// `check_role_name` has already passed.
pub fn role_file(name: &str) -> std::path::PathBuf {
    prompts_dir_role_file(name)
}

/// The words refused as role names: they are the subcommands of
/// `daemoneye prompts` and of the chat's `/prompt`.
const RESERVED_ROLE_WORDS: &[&str] = &[
    "list", "show", "create", "edit", "delete", "diff", "export", "default", "none",
];

/// The role-name check: lowercase letters, digits, `-` and `_`, starting
/// with a letter or digit, at most 64 characters, and never one of the
/// reserved subcommand words. Tightened to refuse anything that would leave
/// `etc/prompts/` or hide as a dotfile.
pub fn check_role_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("the name is empty".to_string());
    }
    if name.len() > 64 {
        return Err(format!(
            "the name is {} characters; at most 64",
            name.chars().count()
        ));
    }
    let ok_first = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    if !ok_first(name.chars().next().unwrap_or_default()) {
        return Err(format!(
            "the name must start with a letter or digit, not '{:.1}'",
            name
        ));
    }
    if let Some(bad) = name
        .chars()
        .find(|c| !(c.is_ascii_lowercase() || c.is_ascii_digit() || *c == '-' || *c == '_'))
    {
        return Err(format!("'{}' is not allowed in the name", bad));
    }
    if RESERVED_ROLE_WORDS.contains(&name) {
        return Err(format!(
            "'{name}' is a reserved word (a prompts subcommand)"
        ));
    }
    Ok(())
}

/// The largest role text, in bytes.
pub const MAX_ROLE_BYTES: usize = 16 * 1024;

/// The role-content check: not empty after trimming, at most
/// [`MAX_ROLE_BYTES`].
pub fn check_role_content(content: &str) -> Result<(), String> {
    if content.trim().is_empty() {
        return Err("the content is empty.".to_string());
    }
    if content.len() > MAX_ROLE_BYTES {
        return Err(format!(
            "the content is {} bytes; at most {}",
            content.len(),
            MAX_ROLE_BYTES
        ));
    }
    Ok(())
}

/// One listing row: a role's name, whether it is built-in, the state for a
/// built-in only (`shipped` / `modified`), whether it is the configured
/// role, and its file path.
pub struct RoleRow {
    pub name: String,
    pub built_in: bool,
    /// `Some("shipped")` / `Some("modified")` for a built-in; `None` for a
    /// custom role, which has no shipped text to compare with.
    pub state: Option<&'static str>,
    pub configured: bool,
    pub path: std::path::PathBuf,
}

/// The seed state of a built-in role's file on disk, for the listing:
/// `modified` for a built-in whose file was edited, otherwise `shipped`
/// (a missing file included).
fn listed_state(name: &str, on_disk: Option<&str>) -> Option<&'static str> {
    if !BUILTIN_ROLES.contains(&name) {
        return None;
    }
    let record = std::fs::read_to_string(crate::config::role_seed_path(name))
        .ok()
        .map(|r| r.trim().to_string());
    let builtin = builtin_role_of(name).unwrap_or_default();
    Some(
        match crate::config::seed_state(on_disk, record.as_deref(), builtin) {
            crate::config::SeedState::Modified | crate::config::SeedState::Unrecorded => "modified",
            _ => "shipped",
        },
    )
}

/// The listing rows, sorted by name: every role `role_names` finds, with
/// its kind, state, configured mark and path.
pub fn role_rows(configured: &str) -> Vec<RoleRow> {
    role_names()
        .into_iter()
        .map(|name| {
            let path = role_file(&name);
            let on_disk = std::fs::read_to_string(&path).ok();
            let state = listed_state(&name, on_disk.as_deref());
            RoleRow {
                configured: configured == name,
                built_in: BUILTIN_ROLES.contains(&name.as_str()),
                state,
                path,
                name,
            }
        })
        .collect()
}

/// Temp file + rename in the same directory, so a reader never sees a
/// partial role file.
pub fn atomic_write(path: &std::path::Path, content: &str) -> std::io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    std::fs::create_dir_all(dir)?;
    let tmp = dir.join(format!(
        ".{}.de_tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("role")
    ));
    std::fs::write(&tmp, content)?;
    match std::fs::rename(&tmp, path) {
        Ok(()) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

/// What `delete_role` / `daemoneye prompts delete` do with one role.
#[derive(Debug)]
pub enum DeletePlan {
    /// Remove the custom role's file.
    Remove { path: std::path::PathBuf },
    /// Restore a modified built-in to its shipped text.
    Restore { name: String },
    /// Nothing to do: a built-in already has the shipped text, or has no
    /// file. The message says so.
    Nothing { message: String },
    /// Refused: an unknown name (the message lists the roles) or the
    /// configured custom role.
    Refused { message: String },
}

/// The delete decision, shared by the agent's `delete_role` and
/// `daemoneye prompts delete`. `configured` is the `[ai] role` the current
/// config names.
pub fn delete_plan(name: &str, configured: &str) -> DeletePlan {
    if let Err(e) = check_role_name(name) {
        return DeletePlan::Refused {
            message: format!("Role '{name}' not deleted: {e}"),
        };
    }
    let path = role_file(name);
    if BUILTIN_ROLES.contains(&name) {
        let shipped = builtin_role_of(name).unwrap_or_default();
        let on_disk = std::fs::read_to_string(&path).ok();
        if on_disk.is_none() {
            return DeletePlan::Nothing {
                message: format!(
                    "Nothing to delete: '{name}' is a built-in role with no file on disk, so it \
                     already uses the shipped text."
                ),
            };
        }
        if on_disk.as_deref() == Some(shipped) {
            return DeletePlan::Nothing {
                message: format!(
                    "Nothing to delete: '{name}' is a built-in role and its file already holds \
                     the shipped text."
                ),
            };
        }
        return DeletePlan::Restore {
            name: name.to_string(),
        };
    }
    if role_text(name).is_none() {
        let names = role_names().join(", ");
        return DeletePlan::Refused {
            message: format!("Role '{name}' not deleted: no such role. The roles are: {names}."),
        };
    }
    if configured == name {
        return DeletePlan::Refused {
            message: format!(
                "Role '{name}' not deleted: it is the configured [ai] role. Set another role \
                 first with set_config ai.role <name>."
            ),
        };
    }
    DeletePlan::Remove { path }
}

/// The system prompt for `role`: the role's text, one blank line, then the
/// base. A role with no text uses the `daemoneye` role's text in its place,
/// with one `warn` naming the role.
pub fn system_prompt(role: &str) -> String {
    let text = match role_text(role) {
        Some(text) => text,
        None => {
            log::warn!(
                "[ai] role names '{role}', which has no role text; falling \
                 back to the daemoneye role"
            );
            ROLE_DAEMONEYE.to_string()
        }
    };
    system_prompt_for_text(&text)
}

/// The system prompt for a role's text in hand: the text, one blank line,
/// then the base — the same shape [`system_prompt`] builds. An agent's
/// `prompt` takes this path in place of the configured role's text.
pub fn system_prompt_for_text(text: &str) -> String {
    format!("{}\n\n{}", text.trim_end(), BASE_PROMPT)
}

/// The listing: the `*.md` stems in `etc/prompts/` plus the built-in names,
/// sorted, without duplicates.
pub fn role_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(crate::config::prompts_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) == Some("md") {
                p.file_stem().and_then(|s| s.to_str()).map(String::from)
            } else {
                None
            }
        })
        .chain(BUILTIN_ROLES.iter().map(|s| s.to_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_builtin_role_has_text() {
        for name in super::BUILTIN_ROLES {
            assert!(
                super::builtin_role_of(name).is_some(),
                "the built-in role '{name}' has no compiled-in text"
            );
        }
    }

    use super::*;
    use crate::config::prompts_dir;

    #[test]
    fn a_role_file_wins_over_the_builtin() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        let sre_path = prompts_dir().join("sre.md");

        assert_eq!(
            role_text("sre"),
            Some(ROLE_SRE.to_string()),
            "without a file, the built-in role text comes back"
        );

        std::fs::write(&sre_path, "the user's sre role\n").unwrap();
        assert_eq!(
            role_text("sre"),
            Some("the user's sre role\n".to_string()),
            "a role file on disk wins over the built-in"
        );

        assert_eq!(role_text("nope"), None, "no file, no built-in");
        assert_eq!(role_text("../x"), None, "a traversing name has no text");
    }

    #[test]
    fn role_text_reads_a_hand_made_role_with_capitals() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(prompts_dir().join("Upper.md"), "hand-made role\n").unwrap();

        assert_eq!(
            role_text("Upper"),
            Some("hand-made role\n".to_string()),
            "a name validate_path_name takes has text, whatever its case"
        );
    }

    #[test]
    fn every_system_prompt_carries_the_base() {
        let (_guard, _home) = crate::test_home();

        for role in ["daemoneye", "sre", "no-such-role"] {
            let prompt = system_prompt(role);
            assert!(
                prompt.ends_with(BASE_PROMPT),
                "{role}'s system prompt must end with the base"
            );
            assert!(
                prompt.len() > BASE_PROMPT.len(),
                "{role}'s system prompt carries role text before the base"
            );
        }

        let sre = system_prompt("sre");
        assert!(
            sre.starts_with(ROLE_SRE.trim_end()),
            "the sre role's text comes first"
        );
        let unknown = system_prompt("no-such-role");
        assert!(
            unknown.starts_with(ROLE_DAEMONEYE.trim_end()),
            "an unknown role starts with the daemoneye role's text"
        );
    }

    #[test]
    fn system_prompt_for_text_puts_the_text_before_the_base() {
        let (_guard, _home) = crate::test_home();

        let text = "You are a custom agent.\n";
        let prompt = system_prompt_for_text(text);
        assert!(
            prompt.starts_with("You are a custom agent."),
            "the given text comes first: {prompt}"
        );
        assert!(
            prompt.ends_with(BASE_PROMPT),
            "the prompt ends with the base: {prompt}"
        );
        assert_eq!(
            system_prompt("sre"),
            system_prompt_for_text(&role_text("sre").unwrap_or_default()),
            "system_prompt is the new function applied to the sre role's text"
        );
    }

    #[test]
    fn roles_are_listed_once() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(prompts_dir().join("sre.md"), "on disk\n").unwrap();
        std::fs::write(prompts_dir().join("mine.md"), "mine\n").unwrap();
        std::fs::write(prompts_dir().join("sre.toml"), "an old prompt file\n").unwrap();

        assert_eq!(
            role_names(),
            vec![
                "daemoneye".to_string(),
                "mine".to_string(),
                "sre".to_string()
            ],
            "*.md stems plus the built-ins, sorted, without duplicates; \
             the old sre.toml is not a role"
        );
    }

    #[test]
    fn check_role_name_refuses_the_subcommand_words() {
        for bad in [
            "list", "show", "create", "edit", "delete", "diff", "export", "default", "none",
        ] {
            assert!(
                check_role_name(bad).is_err(),
                "'{bad}' is a prompts subcommand and is refused"
            );
        }
        for good in ["ops", "my-role", "a1_b"] {
            assert!(
                check_role_name(good).is_ok(),
                "'{good}' is not reserved and passes"
            );
        }
    }

    #[test]
    fn role_rows_mark_built_in_custom_and_configured() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(prompts_dir().join("sre.md"), "an edited sre role\n").unwrap();
        std::fs::write(prompts_dir().join("mine.md"), "my own role\n").unwrap();

        let rows = role_rows("mine");
        let find = |name: &str| {
            rows.iter()
                .find(|r| r.name == name)
                .unwrap_or_else(|| panic!("no row for '{name}'"))
        };
        let sre = find("sre");
        assert!(sre.built_in, "sre is built-in");
        assert_eq!(sre.state, Some("modified"), "the edited sre.md is modified");
        let mine = find("mine");
        assert!(!mine.built_in, "mine is custom");
        assert_eq!(mine.state, None, "a custom role has no shipped state");
        assert!(mine.configured, "mine is the configured role");
        assert!(!sre.configured, "sre is not the configured role");
        assert!(!find("daemoneye").configured, "only one row is configured");
        assert_eq!(mine.path, role_file("mine"), "the row carries the path");
    }

    #[test]
    fn delete_plan_refuses_an_unknown_name_with_the_role_list() {
        let (_guard, _home) = crate::test_home();
        match delete_plan("nosuchrole", "") {
            DeletePlan::Refused { message } => {
                assert!(message.contains("no such role"), "{message}");
                assert!(
                    message.contains("daemoneye"),
                    "the refusal lists the roles: {message}"
                );
            }
            other => panic!("expected Refused, got {other:?}"),
        }
    }
}
