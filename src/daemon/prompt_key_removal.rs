//! The `[ai] prompt` removal at daemon start (M52 05b2): once the instance
//! lock is held, a `config.toml` that still holds the key removed in 2.24.0
//! loses that one line through the edit core — comments and every other
//! line are kept — and the daemon logs the removal. A failed plan or write
//! is a `warn` and the start goes on: the key stays and keeps warning.

use crate::config::edit::write_config_atomically;

/// The dotted key the daemon removes from `config.toml` at start.
const REMOVED_KEY: &str = "ai.prompt";

/// Remove `[ai] prompt` from `config.toml` when it is there. Returns the
/// old value when the file changed, `None` when it did not (no key, or a
/// failed plan or write — each logged, never fatal).
pub fn remove_old_prompt_key() -> Option<String> {
    let path = crate::config::etc_dir().join("config.toml");
    let current = std::fs::read_to_string(&path).ok()?;
    let table = current.parse::<toml::Table>().ok()?;
    let old = table.get("ai").and_then(|a| a.get("prompt")).map(|p| {
        p.as_str()
            .map(String::from)
            .unwrap_or_else(|| p.to_string())
    })?;
    // The edit core's plan refuses a key the schema no longer has, so the
    // one line is removed here with the same tools: `toml_edit` keeps the
    // comments and every other line, the candidate must pass the config
    // check with no `Error`, and the write is the core's atomic one.
    let candidate = match candidate_without_key(&path, &current) {
        Ok(candidate) => candidate,
        Err(e) => {
            log::warn!(
                "could not remove [ai] prompt from config.toml at start: {e}; \
                 it keeps warning until the line is removed by hand"
            );
            return None;
        }
    };
    if let Err(e) = write_config_atomically(&path, &current, &candidate) {
        log::warn!(
            "could not remove [ai] prompt from config.toml at start: {e:#}; \
             it keeps warning until the line is removed by hand"
        );
        return None;
    }
    let role = crate::config::current().ai.role.clone();
    let sre_note = if crate::config::prompts_dir().join("sre.toml").exists() {
        " etc/prompts/sre.toml is no longer read."
    } else {
        ""
    };
    log::info!(
        "config.toml: removed the key [ai] prompt = \"{old}\" (roles replaced \
         prompts in 2.24.0); the daemon now uses the role `{role}`.{sre_note}"
    );
    crate::daemon::utils::log_event(
        "config_edit",
        serde_json::json!({ "session": "-", "key": REMOVED_KEY, "op": "unset" }),
    );
    Some(old)
}

/// `current` without `[ai] prompt`, or why not: a file `toml_edit` cannot
/// parse, or a candidate the config check finds an `Error` in.
fn candidate_without_key(path: &std::path::Path, current: &str) -> Result<String, String> {
    let mut document: toml_edit::DocumentMut = current
        .parse()
        .map_err(|e| format!("config.toml does not parse: {e}"))?;
    document
        .get_mut("ai")
        .and_then(|ai| ai.as_table_like_mut())
        .and_then(|ai| ai.remove("prompt"))
        .ok_or_else(|| "no [ai] prompt to remove".to_string())?;
    let candidate = document.to_string();
    let check = crate::config::check_config_text(path, &candidate);
    let errors: Vec<String> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .map(|d| d.to_string())
        .collect();
    if errors.is_empty() {
        Ok(candidate)
    } else {
        Err(errors.join("; "))
    }
}

#[cfg(test)]
mod tests {
    use super::remove_old_prompt_key;

    fn write_config(text: &str) {
        let path = crate::config::etc_dir().join("config.toml");
        std::fs::write(&path, text).expect("write config.toml");
    }

    fn read_config() -> String {
        std::fs::read_to_string(crate::config::etc_dir().join("config.toml")).expect("read config")
    }

    const WITH_PROMPT: &str = "\
# my only comment
[models.default]
provider = \"anthropic\"

[ai]
prompt = \"sre\"
first_token_timeout = \"5m\"
";

    #[test]
    fn the_daemon_removes_the_old_prompt_key() {
        let (_guard, _home) = crate::test_home();
        write_config(WITH_PROMPT);

        let removed = remove_old_prompt_key();
        assert_eq!(removed.as_deref(), Some("sre"));

        let text = read_config();
        assert!(text.contains("# my only comment"), "{text}");
        assert!(text.contains("provider = \"anthropic\""), "{text}");
        assert!(text.contains("first_token_timeout = \"5m\""), "{text}");
        assert!(!text.contains("prompt"), "{text}");

        let path = crate::config::etc_dir().join("config.toml");
        let check = crate::config::check_config_text(&path, &text);
        assert!(
            check
                .diagnostics
                .iter()
                .all(|d| d.path.to_string() != "ai.prompt"
                    && d.severity != crate::config::Severity::Error),
            "no report at the removed key, nothing refused: {:#?}",
            check.diagnostics
        );

        // A second run changes nothing.
        let before = read_config();
        assert_eq!(remove_old_prompt_key(), None);
        assert_eq!(read_config(), before);
    }

    #[test]
    fn a_config_without_the_old_key_is_untouched() {
        let (_guard, _home) = crate::test_home();
        write_config("[models.default]\nprovider = \"anthropic\"\n");
        assert_eq!(remove_old_prompt_key(), None);
    }

    #[test]
    fn a_missing_config_is_not_a_failure() {
        let (_guard, _home) = crate::test_home();
        assert_eq!(remove_old_prompt_key(), None);
    }

    #[test]
    fn a_non_string_prompt_value_is_removed_too() {
        let (_guard, _home) = crate::test_home();
        write_config("[ai]\nprompt = 3\n[models.default]\nprovider = \"anthropic\"\n");
        assert_eq!(remove_old_prompt_key().as_deref(), Some("3"));
        assert!(!read_config().contains("prompt"), "{}", read_config());
    }

    #[test]
    fn a_config_check_error_keeps_the_key() {
        let (_guard, _home) = crate::test_home();
        // An unknown key is an Error the removal cannot fix, so the file is
        // left as it is.
        let text = "[ai]\nprompt = \"sre\"\nno_such_key = 1\n";
        write_config(text);
        assert_eq!(remove_old_prompt_key(), None);
        assert_eq!(read_config(), text);
    }
}
