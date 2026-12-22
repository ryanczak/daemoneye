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
    // An invalid name would join into a path outside etc/prompts/.
    crate::util::validate_path_name("role name", name).ok()?;
    match std::fs::read_to_string(prompts_dir_role_file(name)) {
        Ok(text) => Some(text),
        Err(_) => builtin_role_text(name).map(str::to_string),
    }
}

fn prompts_dir_role_file(name: &str) -> std::path::PathBuf {
    crate::config::prompts_dir().join(format!("{name}.md"))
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
}
