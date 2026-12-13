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
                "Stale: the unmodified copy upgrades to the built-in at the next start.\n",
            ),
            SeedState::Modified | SeedState::Unrecorded => text.push_str(
                "Kept: daemoneye setup --overwrite-all replaces your copy with the built-in.\n",
            ),
            _ => {}
        }
        return Err((text, 1));
    }
    Ok(())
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
    }
}
