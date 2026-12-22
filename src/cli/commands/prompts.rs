//! `daemoneye prompts` — the listing, plus `diff` and `export` for a
//! built-in role's seed (M52 05b1: `daemoneye` by default). `diff` compares
//! the on-disk `etc/prompts/<role>.md` with the built-in text, prints a
//! unified diff and exits 1 when they differ, naming the seed state;
//! `export` prints the built-in byte for byte. `setup --overwrite-all`
//! reuses the same diff before it replaces a modified copy.

use std::process;

use anyhow::Result;
use clap::Subcommand;

use crate::config::roles::builtin_role_of;
use crate::config::{SeedState, prompts_dir, role_seed_path, seed_state};

/// The `daemoneye prompts` subcommands.
#[derive(Subcommand)]
pub enum PromptsCommands {
    /// List available roles in ~/.daemoneye/etc/prompts/
    List,
    /// Compare the on-disk role file with the built-in text. Prints a
    /// unified diff and exits 1 when they differ; says so and exits 0 when
    /// they match.
    Diff {
        /// The role to compare (a built-in: `daemoneye` or `sre`)
        role: Option<String>,
    },
    /// Print the built-in role's text to stdout, byte for byte
    Export {
        /// The role to export (a built-in: `daemoneye` or `sre`)
        role: Option<String>,
    },
}

/// The compiled-in text of the built-in role `role` (`daemoneye` when
/// omitted), never the file on disk; the error names a role that does not
/// ship, for the exit 2.
pub fn builtin_role(role: Option<&str>) -> Result<&'static str, String> {
    let name = role.unwrap_or("daemoneye");
    builtin_role_of(name)
        .ok_or_else(|| format!("✗ '{name}' is not a built-in role (run `daemoneye prompts list`)"))
}

/// The unified diff from the user's copy to the built-in, or `None` when
/// the two are equal. The headers name which side is which.
pub fn prompt_diff(old: &str, new: &str, name: &str) -> Option<String> {
    if old == new {
        return None;
    }
    Some(
        similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header(&format!("{name}.md (yours)"), "built-in")
            .to_string(),
    )
}

/// What `prompts diff` prints and exits with, from the files on disk.
/// `Ok(())` is the matching case; `Err((text, code))` carries the diff and
/// the exit 1.
pub fn prompts_diff_report(name: &str) -> Result<(), (String, i32)> {
    // The built-in check comes first: it refuses an unknown role, and any
    // name that is not a built-in, before a path is joined from it.
    let builtin = builtin_role(Some(name)).map_err(|e| (format!("{e}\n"), 2))?;
    let path = prompts_dir().join(format!("{name}.md"));
    let on_disk = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(_) => {
            return Err((
                format!("no {} — nothing seeded to compare\n", path.display()),
                1,
            ));
        }
    };
    if let Some(diff) = prompt_diff(&on_disk, builtin, name) {
        let record = std::fs::read_to_string(role_seed_path(name)).ok();
        let state = seed_state(Some(&on_disk), record.as_deref(), builtin);
        let mut text = diff;
        match state {
            SeedState::Stale => text.push_str(
                "Stale: this unmodified copy upgrades to the built-in at the next start.\n",
            ),
            SeedState::Modified => text.push_str(
                "Modified: your edited copy is kept; `daemoneye setup --overwrite-all` \
                 replaces it with the built-in.\n",
            ),
            SeedState::Unrecorded => text.push_str(
                "Unrecorded: this copy predates the seed record, so it is kept; \
                 `daemoneye setup --overwrite-all` replaces it with the built-in.\n",
            ),
            SeedState::Missing | SeedState::Current => {}
        }
        return Err((text, 1));
    }
    Ok(())
}

/// What `setup --overwrite-all` prints before it replaces a role file: the
/// replace line and the diff of what is discarded, for a copy the user may
/// have edited (`Modified` or `Unrecorded`). `None` for a copy that is the
/// built-in, or an unmodified `Stale` one: replacing those discards nothing.
pub fn overwrite_notice(
    path: &std::path::Path,
    on_disk: &str,
    builtin: &str,
    record: Option<&str>,
) -> Option<String> {
    match seed_state(Some(on_disk), record, builtin) {
        SeedState::Modified | SeedState::Unrecorded => {
            let name = path.file_stem().and_then(|s| s.to_str()).unwrap_or("role");
            let diff = prompt_diff(on_disk, builtin, name)?;
            Some(format!("Replacing your edited {}:\n{diff}", path.display()))
        }
        SeedState::Missing | SeedState::Current | SeedState::Stale => None,
    }
}

/// `daemoneye prompts …` — dispatch the group's subcommands. The only place
/// that prints and exits, so the cores above stay testable.
pub fn run_prompts_cmd(cmd: Option<PromptsCommands>) -> Result<()> {
    match cmd {
        None | Some(PromptsCommands::List) => crate::cli::local_cmds::run_prompts(),
        Some(PromptsCommands::Export { role }) => {
            use std::io::Write;
            let builtin = match builtin_role(role.as_deref()) {
                Ok(text) => text,
                Err(e) => {
                    eprintln!("{e}");
                    process::exit(2);
                }
            };
            std::io::stdout()
                .write_all(builtin.as_bytes())
                .map_err(|e| anyhow::anyhow!("writing the built-in prompt: {e}"))
        }
        Some(PromptsCommands::Diff { role }) => {
            let name = role.unwrap_or_else(|| "daemoneye".to_string());
            match prompts_diff_report(&name) {
                Ok(()) => {
                    println!("{name}.md matches the built-in prompt");
                    Ok(())
                }
                Err((text, code)) => {
                    print!("{text}");
                    process::exit(code);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_diff_shows_an_edited_line() {
        let diff = prompt_diff("yours\n", "built-in\n", "sre").expect("unequal texts differ");
        assert!(diff.contains("sre.md (yours)"), "{diff}");
        assert!(diff.contains("built-in"), "{diff}");
        assert!(diff.contains("-yours\n"), "{diff}");
        assert!(diff.contains("+built-in\n"), "{diff}");
    }

    #[test]
    fn prompt_diff_is_none_for_equal_texts() {
        assert_eq!(prompt_diff("same\n", "same\n", "sre"), None);
    }

    #[test]
    fn prompts_diff_report_passes_on_the_builtin() {
        let (_guard, _dir) = crate::test_home();
        assert!(
            prompts_diff_report("sre").is_ok(),
            "the seeded copy is the built-in, so the report passes"
        );
    }

    #[test]
    fn prompts_diff_report_fails_on_a_modified_copy() {
        let (_guard, _dir) = crate::test_home();
        std::fs::write(
            crate::config::prompts_dir().join("sre.md"),
            "the user's edit\n",
        )
        .unwrap_or_else(|e| panic!("write the edited copy: {e}"));
        let report = prompts_diff_report("sre");
        let (text, code) = report.expect_err("a modified copy must fail the report");
        assert_eq!(code, 1, "a modified copy exits 1: {text}");
        assert!(text.contains("sre.md (yours)"), "{text}");
        assert!(text.contains("setup --overwrite-all"), "{text}");
    }

    #[test]
    fn prompts_diff_report_names_an_unrecorded_copy() {
        let (_guard, _dir) = crate::test_home();
        let sre = crate::config::prompts_dir().join("sre.md");
        std::fs::write(&sre, "a pre-record copy\n")
            .unwrap_or_else(|e| panic!("write the copy: {e}"));
        std::fs::remove_file(role_seed_path("sre"))
            .unwrap_or_else(|e| panic!("drop the record: {e}"));
        let (text, code) =
            prompts_diff_report("sre").expect_err("an unrecorded copy must fail the report");
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("setup --overwrite-all"), "{text}");
        assert!(text.contains("Unrecorded:"), "the state is named: {text}");
    }

    fn sre() -> std::path::PathBuf {
        crate::config::prompts_dir().join("sre.md")
    }

    fn builtin_sre() -> String {
        builtin_role_of("sre")
            .expect("the built-in sre role has text")
            .to_string()
    }

    #[test]
    fn prompts_export_is_the_builtin_not_the_file() {
        let (_guard, _dir) = crate::test_home();
        std::fs::write(sre(), "MY EDITED SRE\n").unwrap_or_else(|e| panic!("write the edit: {e}"));
        assert_eq!(builtin_role(Some("sre")), Ok(builtin_sre().as_str()));
        assert_eq!(
            builtin_role(None),
            Ok(builtin_role_of("daemoneye").expect("daemoneye ships"))
        );
        std::fs::write(crate::config::prompts_dir().join("mine.md"), "mine\n")
            .unwrap_or_else(|e| panic!("write mine.md: {e}"));
        assert!(
            builtin_role(Some("mine")).is_err(),
            "a user role is not a built-in"
        );
    }

    #[test]
    fn prompts_diff_refuses_an_unknown_role() {
        let (_guard, _dir) = crate::test_home();
        for name in ["nope", "../../x"] {
            let (text, code) = prompts_diff_report(name).expect_err("an unknown role is refused");
            assert_eq!(code, 2, "{name}: {text}");
            assert!(text.contains("not a built-in role"), "{text}");
        }
        std::fs::write(crate::config::prompts_dir().join("mine.md"), "mine\n")
            .unwrap_or_else(|e| panic!("write mine.md: {e}"));
        let (_, code) = prompts_diff_report("mine").expect_err("a user role has no built-in");
        assert_eq!(code, 2);
    }

    #[test]
    fn overwrite_notice_names_the_role_file() {
        let path = crate::config::prompts_dir().join("daemoneye.md");
        let builtin = builtin_role_of("daemoneye").expect("daemoneye ships");
        let notice = overwrite_notice(&path, "an edit\n", builtin, None).expect("unrecorded");
        assert!(notice.contains("--- daemoneye.md (yours)"), "{notice}");
    }

    #[test]
    fn overwrite_notice_shows_the_diff_for_a_modified_copy() {
        let edited = "the user's edit\n";
        let record = crate::config::prompt_seed::sha256_hex(builtin_sre().as_bytes());
        let notice = overwrite_notice(&sre(), edited, &builtin_sre(), Some(&record))
            .expect("a modified copy gets the notice");
        assert!(notice.starts_with("Replacing your edited "), "{notice}");
        assert!(notice.contains("--- sre.md (yours)"), "{notice}");
        assert!(notice.contains("-the user's edit"), "{notice}");
        assert!(
            !notice.contains("Kept:") && !notice.contains("Stale:"),
            "no state line: the copy is being replaced, not kept: {notice}"
        );
    }

    #[test]
    fn overwrite_notice_shows_the_diff_for_an_unrecorded_copy() {
        let notice = overwrite_notice(&sre(), "a pre-record copy\n", &builtin_sre(), None)
            .expect("an unrecorded copy gets the notice");
        assert!(notice.contains("-a pre-record copy"), "{notice}");
    }

    #[test]
    fn overwrite_notice_is_none_for_a_stale_copy() {
        let old = "an older built-in\n";
        let record = crate::config::prompt_seed::sha256_hex(old.as_bytes());
        assert_eq!(
            overwrite_notice(&sre(), old, &builtin_sre(), Some(&record)),
            None
        );
        assert_eq!(
            overwrite_notice(&sre(), &builtin_sre(), &builtin_sre(), None),
            None,
            "the built-in itself discards nothing"
        );
    }
}
