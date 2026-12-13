//! `daemoneye prompts` — the listing (unchanged), plus `diff` and `export`
//! for the built-in SRE prompt's seed. `diff` compares the on-disk
//! `sre.toml` with the built-in text, prints a unified diff and exits 1 when
//! they differ, naming the seed state; `export` prints the built-in byte
//! for byte. `setup --overwrite-all` reuses the same diff before it replaces
//! a modified copy.

use std::process;

use anyhow::Result;
use clap::Subcommand;

use crate::config::{SRE_PROMPT_TOML, SeedState, prompts_dir, seed_state, sre_seed_path};

/// The `daemoneye prompts` subcommands.
#[derive(Subcommand)]
pub enum PromptsCommands {
    /// List available prompts in ~/.daemoneye/prompts/
    List,
    /// Compare etc/prompts/sre.toml with the built-in prompt. Prints a
    /// unified diff and exits 1 when they differ; says so and exits 0 when
    /// they match.
    Diff,
    /// Print the built-in SRE prompt to stdout, byte for byte
    Export,
}

/// The unified diff from the user's copy to the built-in, or `None` when
/// the two are equal. The headers name which side is which.
pub fn prompt_diff(old: &str, new: &str) -> Option<String> {
    if old == new {
        return None;
    }
    Some(
        similar::TextDiff::from_lines(old, new)
            .unified_diff()
            .context_radius(3)
            .header("sre.toml (yours)", "built-in")
            .to_string(),
    )
}

/// What `prompts diff` prints and exits with, from the files on disk.
/// `Ok(())` is the matching case; `Err((text, code))` carries the diff and
/// the exit 1.
pub fn prompts_diff_report() -> Result<(), (String, i32)> {
    let sre_path = prompts_dir().join("sre.toml");
    let on_disk = match std::fs::read_to_string(&sre_path) {
        Ok(text) => text,
        Err(_) => {
            return Err((
                format!("no {} — nothing seeded to compare", sre_path.display()),
                1,
            ));
        }
    };
    if let Some(diff) = prompt_diff(&on_disk, SRE_PROMPT_TOML) {
        let record = std::fs::read_to_string(sre_seed_path()).ok();
        let state = seed_state(Some(&on_disk), record.as_deref(), SRE_PROMPT_TOML);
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

/// What `setup --overwrite-all` prints before it replaces `sre.toml`: the
/// replace line and the diff of what is discarded, for a copy the user may
/// have edited (`Modified` or `Unrecorded`). `None` for a copy that is the
/// built-in, or an unmodified `Stale` one: replacing those discards nothing.
pub fn overwrite_notice(
    path: &std::path::Path,
    on_disk: &str,
    record: Option<&str>,
) -> Option<String> {
    match seed_state(Some(on_disk), record, SRE_PROMPT_TOML) {
        SeedState::Modified | SeedState::Unrecorded => {
            let diff = prompt_diff(on_disk, SRE_PROMPT_TOML)?;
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
        Some(PromptsCommands::Export) => {
            use std::io::Write;
            std::io::stdout()
                .write_all(SRE_PROMPT_TOML.as_bytes())
                .map_err(|e| anyhow::anyhow!("writing the built-in prompt: {e}"))
        }
        Some(PromptsCommands::Diff) => match prompts_diff_report() {
            Ok(()) => {
                println!("sre.toml matches the built-in prompt");
                Ok(())
            }
            Err((text, code)) => {
                print!("{text}");
                process::exit(code);
            }
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prompt_diff_shows_an_edited_line() {
        let diff = prompt_diff("yours\n", "built-in\n").expect("unequal texts differ");
        assert!(diff.contains("sre.toml (yours)"), "{diff}");
        assert!(diff.contains("built-in"), "{diff}");
        assert!(diff.contains("-yours\n"), "{diff}");
        assert!(diff.contains("+built-in\n"), "{diff}");
    }

    #[test]
    fn prompt_diff_is_none_for_equal_texts() {
        assert_eq!(prompt_diff("same\n", "same\n"), None);
    }

    #[test]
    fn prompts_diff_report_passes_on_the_builtin() {
        let (_guard, _dir) = crate::test_home();
        assert!(
            prompts_diff_report().is_ok(),
            "the seeded copy is the built-in, so the report passes"
        );
    }

    #[test]
    fn prompts_diff_report_fails_on_a_modified_copy() {
        let (_guard, _dir) = crate::test_home();
        std::fs::write(
            crate::config::prompts_dir().join("sre.toml"),
            "the user's edit\n",
        )
        .unwrap_or_else(|e| panic!("write the edited copy: {e}"));
        let report = prompts_diff_report();
        let (text, code) = report.expect_err("a modified copy must fail the report");
        assert_eq!(code, 1, "a modified copy exits 1: {text}");
        assert!(text.contains("sre.toml (yours)"), "{text}");
        assert!(text.contains("setup --overwrite-all"), "{text}");
    }

    #[test]
    fn prompts_diff_report_names_an_unrecorded_copy() {
        let (_guard, _dir) = crate::test_home();
        let sre = crate::config::prompts_dir().join("sre.toml");
        std::fs::write(&sre, "a pre-record copy\n")
            .unwrap_or_else(|e| panic!("write the copy: {e}"));
        std::fs::remove_file(sre_seed_path()).unwrap_or_else(|e| panic!("drop the record: {e}"));
        let (text, code) =
            prompts_diff_report().expect_err("an unrecorded copy must fail the report");
        assert_eq!(code, 1, "{text}");
        assert!(text.contains("setup --overwrite-all"), "{text}");
        assert!(text.contains("Unrecorded:"), "the state is named: {text}");
    }

    fn sre() -> std::path::PathBuf {
        crate::config::prompts_dir().join("sre.toml")
    }

    #[test]
    fn overwrite_notice_shows_the_diff_for_a_modified_copy() {
        let edited = "the user's edit\n";
        let record = crate::config::prompt_seed::sha256_hex(SRE_PROMPT_TOML.as_bytes());
        let notice = overwrite_notice(&sre(), edited, Some(&record))
            .expect("a modified copy gets the notice");
        assert!(notice.starts_with("Replacing your edited "), "{notice}");
        assert!(notice.contains("--- sre.toml (yours)"), "{notice}");
        assert!(notice.contains("-the user's edit"), "{notice}");
        assert!(
            !notice.contains("Kept:") && !notice.contains("Stale:"),
            "no state line: the copy is being replaced, not kept: {notice}"
        );
    }

    #[test]
    fn overwrite_notice_shows_the_diff_for_an_unrecorded_copy() {
        let notice = overwrite_notice(&sre(), "a pre-record copy\n", None)
            .expect("an unrecorded copy gets the notice");
        assert!(notice.contains("-a pre-record copy"), "{notice}");
    }

    #[test]
    fn overwrite_notice_is_none_for_a_stale_copy() {
        let old = "an older built-in\n";
        let record = crate::config::prompt_seed::sha256_hex(old.as_bytes());
        assert_eq!(overwrite_notice(&sre(), old, Some(&record)), None);
        assert_eq!(
            overwrite_notice(&sre(), SRE_PROMPT_TOML, None),
            None,
            "the built-in itself discards nothing"
        );
    }
}
