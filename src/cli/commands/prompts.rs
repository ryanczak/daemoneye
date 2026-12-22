//! `daemoneye prompts` — the listing, plus `diff` and `export` for a
//! built-in role's seed (M52 05b1: `daemoneye` by default). `diff` compares
//! the on-disk `etc/prompts/<role>.md` with the built-in text, prints a
//! unified diff and exits 1 when they differ, naming the seed state;
//! `export` prints the built-in byte for byte. `setup --overwrite-all`
//! reuses the same diff before it replaces a modified copy.
//!
//! M52 08b1 adds `show`, `create`, `edit` and `delete`, the same rules the
//! agent's role tools use (`config::roles`). Every core returns its text
//! and exit code; `run_prompts_cmd` is the only place that prints and
//! exits.

use std::process;

use anyhow::Result;
use clap::Subcommand;

use crate::config::roles::builtin_role_of;
use crate::config::roles::{DeletePlan, atomic_write};
use crate::config::{
    SeedState, check_role_content, check_role_name, delete_plan, prompts_dir, role_file,
    role_seed_path, role_text, seed_state,
};

/// The `daemoneye prompts` subcommands.
#[derive(Subcommand)]
pub enum PromptsCommands {
    /// List available roles in ~/.daemoneye/etc/prompts/
    List,
    /// Print a role's text: its file, or the built-in when there is no file
    Show {
        /// The role to show
        role: String,
    },
    /// Create a new role. `--from <file>` seeds it (`-` = stdin); without
    /// it the editor opens on an empty file.
    Create {
        /// The new role's name
        name: String,
        /// Take the role's text from this file (`-` = stdin) instead of the
        /// editor
        #[arg(long)]
        from: Option<String>,
    },
    /// Edit a role in your $VISUAL/$EDITOR: the file, or the built-in's
    /// text for a built-in with no file
    Edit {
        /// The role to edit
        name: String,
    },
    /// Remove a custom role's file, or restore a modified built-in to its
    /// shipped text. Asks y/N on a terminal unless --yes.
    Delete {
        /// The role to delete
        name: String,
        /// Skip the y/N question
        #[arg(long)]
        yes: bool,
    },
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

/// The text a role's editor starts from: the file when it exists, else the
/// built-in's shipped text. `Err` carries the exit-2 message for a name
/// that is neither (it names the subcommand that applies).
fn editable_text(name: &str, unknown_hint: &str) -> Result<String, (String, i32)> {
    if check_role_name(name).is_err() {
        return Err((
            format!("✗ '{name}' is not a valid role name ({unknown_hint})\n"),
            2,
        ));
    }
    let path = role_file(name);
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(text),
        Err(_) => match builtin_role_of(name) {
            Some(text) => Ok(text.to_string()),
            None => Err((format!("✗ no such role '{name}' — {unknown_hint}\n"), 2)),
        },
    }
}

/// The editor command: `$VISUAL`, then `$EDITOR`, then `vi`. Never set by
/// tests — they pass the command as a parameter to the cores.
fn editor_command() -> String {
    for var in ["VISUAL", "EDITOR"] {
        if let Ok(v) = std::env::var(var)
            && !v.trim().is_empty()
        {
            return v;
        }
    }
    "vi".to_string()
}

/// Run `editor` on `path` as `sh -c '<editor> "$1"' sh <path>`, so an
/// editor with arguments (`code -w`) works. `Err` on a failed launch or a
/// non-zero exit.
fn run_editor(editor: &str, path: &std::path::Path) -> Result<(), String> {
    let script = format!(r#"{editor} "$1""#);
    let status = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .arg("sh")
        .arg(path)
        .status()
        .map_err(|e| format!("cannot launch '{editor}': {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!(
            "'{editor}' exited with {} — nothing was written",
            status.code().unwrap_or(-1)
        ))
    }
}

/// `daemoneye prompts show <role>`: the role's text — its file, or the
/// built-in when there is no file. An unknown name exits 2 and names
/// `daemoneye prompts list`.
pub fn prompts_show(role: &str) -> Result<i32> {
    match editable_text(role, "run `daemoneye prompts list`") {
        Ok(text) => {
            print!("{text}");
            Ok(0)
        }
        Err((text, code)) => {
            eprint!("{text}");
            Ok(code)
        }
    }
}

/// Read the `--from` source: a file's text, or stdin for `-`.
fn from_source(from: &str) -> Result<String> {
    if from == "-" {
        use std::io::Read;
        let mut buf = String::new();
        std::io::stdin()
            .read_to_string(&mut buf)
            .map_err(|e| anyhow::anyhow!("reading stdin: {e}"))?;
        Ok(buf)
    } else {
        std::fs::read_to_string(from).map_err(|e| anyhow::anyhow!("reading {from}: {e}"))
    }
}

/// `daemoneye prompts create <name> [--from <file>]`: write a new role.
/// The name and content checks run first; an existing role (a file, or a
/// built-in name) is refused with a pointer to `edit`; an empty result
/// writes nothing. All refusals exit 1.
pub fn prompts_create(name: &str, from: Option<&str>, editor: &str) -> Result<i32> {
    if let Err(e) = check_role_name(name) {
        eprintln!("✗ '{name}' is not a valid role name: {e}");
        return Ok(1);
    }
    if role_text(name).is_some() {
        eprintln!("✗ '{name}' already exists — edit it with `daemoneye prompts edit {name}`");
        return Ok(1);
    }
    let content = match from {
        Some(source) => from_source(source)?,
        None => {
            let path = prompts_dir().join(format!(".{name}.md.edit"));
            let _ = std::fs::remove_file(&path);
            std::fs::write(&path, "")
                .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
            if let Err(e) = run_editor(editor, &path) {
                let _ = std::fs::remove_file(&path);
                eprintln!("✗ {e}");
                return Ok(1);
            }
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            let _ = std::fs::remove_file(&path);
            text
        }
    };
    if let Err(e) = check_role_content(&content) {
        eprintln!("✗ '{name}' was not written: {e}");
        return Ok(1);
    }
    let path = role_file(name);
    atomic_write(&path, &content)
        .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
    println!("✓ wrote {}", path.display());
    Ok(0)
}

/// `daemoneye prompts edit <name>`: the editor opens on a copy of the
/// role's text in `etc/prompts/.<name>.md.edit`; when it changed and
/// passes the content check, it is renamed onto the role file. The `.edit`
/// copy is removed on every path. "No change" exits 0; an empty or too
/// large result exits 1; an unknown name exits 2 and names `create`.
pub fn prompts_edit(name: &str, editor: &str) -> Result<i32> {
    let unknown_hint = "create it with `daemoneye prompts create`";
    let original = match editable_text(name, unknown_hint) {
        Ok(text) => text,
        Err((text, code)) => {
            eprint!("{text}");
            return Ok(code);
        }
    };
    let edit_path = prompts_dir().join(format!(".{name}.md.edit"));
    let cleanup = |p: &std::path::Path| {
        let _ = std::fs::remove_file(p);
    };
    let result: Result<i32> = (|| {
        std::fs::write(&edit_path, &original)
            .map_err(|e| anyhow::anyhow!("writing {}: {e}", edit_path.display()))?;
        if let Err(e) = run_editor(editor, &edit_path) {
            eprintln!("✗ {e}");
            return Ok(1);
        }
        let edited = std::fs::read_to_string(&edit_path)
            .map_err(|e| anyhow::anyhow!("reading {}: {e}", edit_path.display()))?;
        if edited == original {
            println!("no change");
            return Ok(0);
        }
        if let Err(e) = check_role_content(&edited) {
            eprintln!("✗ '{name}' was not written: {e}");
            return Ok(1);
        }
        let path = role_file(name);
        atomic_write(&path, &edited)
            .map_err(|e| anyhow::anyhow!("writing {}: {e}", path.display()))?;
        println!("✓ wrote {}", path.display());
        Ok(0)
    })();
    cleanup(&edit_path);
    result
}

/// `daemoneye prompts delete <name> [--yes]`: the shared `delete_plan` —
/// remove a custom role, restore a modified built-in, nothing to do
/// (exit 0), or refused. A remove or restore asks `y/N` on a terminal;
/// off a terminal without `--yes` it refuses, as `daemoneye skill remove`
/// does.
pub fn prompts_delete(name: &str, yes: bool, configured: &str) -> Result<i32> {
    match delete_plan(name, configured) {
        DeletePlan::Nothing { message } => {
            println!("{message}");
            Ok(0)
        }
        DeletePlan::Refused { message } => {
            eprintln!("{message}");
            Ok(1)
        }
        plan @ (DeletePlan::Remove { .. } | DeletePlan::Restore { .. }) => {
            if !yes {
                if !crate::cli::commands::skill::stdin_is_terminal() {
                    return crate::cli::commands::skill::off_terminal_refusal("delete a role");
                }
                let question = match &plan {
                    DeletePlan::Restore { name } => {
                        format!("Restore the built-in role '{name}' to its shipped text? [y/N]")
                    }
                    DeletePlan::Remove { path } => {
                        format!("Delete {}? [y/N]", path.display())
                    }
                    _ => unreachable!("matched above"),
                };
                if !crate::cli::commands::skill::confirm(&question) {
                    println!("Cancelled.");
                    return Ok(1);
                }
            }
            match plan {
                DeletePlan::Remove { path } => {
                    std::fs::remove_file(&path)
                        .map_err(|e| anyhow::anyhow!("removing {}: {e}", path.display()))?;
                    println!("✓ deleted {}", path.display());
                }
                DeletePlan::Restore { name } => {
                    crate::config::restore_builtin_role(&name)?;
                    println!("✓ restored the built-in role '{name}' to its shipped text");
                }
                _ => unreachable!("matched above"),
            }
            Ok(0)
        }
    }
}

/// `daemoneye prompts …` — dispatch the group's subcommands. The only place
/// that prints and exits, so the cores above stay testable.
pub fn run_prompts_cmd(cmd: Option<PromptsCommands>) -> Result<()> {
    match cmd {
        None | Some(PromptsCommands::List) => crate::cli::local_cmds::run_prompts(),
        Some(PromptsCommands::Show { role }) => {
            let code = prompts_show(&role)?;
            if code != 0 {
                process::exit(code);
            }
            Ok(())
        }
        Some(PromptsCommands::Create { name, from }) => {
            let code = prompts_create(&name, from.as_deref(), &editor_command())?;
            if code != 0 {
                process::exit(code);
            }
            Ok(())
        }
        Some(PromptsCommands::Edit { name }) => {
            let code = prompts_edit(&name, &editor_command())?;
            if code != 0 {
                process::exit(code);
            }
            Ok(())
        }
        Some(PromptsCommands::Delete { name, yes }) => {
            let configured = crate::config::current().ai.role.clone();
            let code = prompts_delete(&name, yes, &configured)?;
            if code != 0 {
                process::exit(code);
            }
            Ok(())
        }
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
    use std::os::unix::fs::PermissionsExt;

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

    // --- M52 08b1: show, create, edit, delete ---------------------------

    #[test]
    fn prompts_show_prints_the_file_or_the_built_in() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(role_file("sre"), "an edited sre role\n").unwrap();

        let code = prompts_show("sre").expect("show of an edited role is Ok");
        assert_eq!(code, 0);
        assert_eq!(
            std::fs::read_to_string(role_file("sre")).unwrap(),
            "an edited sre role\n"
        );
        std::fs::remove_file(role_file("sre")).unwrap();

        let code = prompts_show("sre").expect("show of a built-in is Ok");
        assert_eq!(code, 0);

        let code = prompts_show("nosuchrole").expect("show of an unknown role returns Ok");
        assert_eq!(code, 2, "an unknown name exits 2");
    }

    #[test]
    fn prompts_create_writes_a_new_role_and_refuses_an_existing_one() {
        let (_guard, home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        let src = home.path().join("src.md");
        std::fs::write(&src, "You are the on-call engineer.\n").unwrap();

        let code = prompts_create("oncall", Some(src.to_str().unwrap()), "false")
            .expect("create --from is Ok");
        assert_eq!(code, 0);
        assert_eq!(
            std::fs::read_to_string(role_file("oncall")).unwrap(),
            "You are the on-call engineer.\n"
        );

        // A second create of the same name is refused and changes nothing.
        let code = prompts_create("oncall", Some(src.to_str().unwrap()), "false")
            .expect("the refused create still returns Ok");
        assert_eq!(code, 1);
        assert_eq!(
            std::fs::read_to_string(role_file("oncall")).unwrap(),
            "You are the on-call engineer.\n",
            "the refusal left the file alone"
        );

        // A create of a built-in name is refused too. The seeding wrote
        // sre.md; the refusal must leave it at the shipped text.
        let code = prompts_create("sre", Some(src.to_str().unwrap()), "false").expect("Ok");
        assert_eq!(code, 1);
        assert_eq!(
            std::fs::read_to_string(role_file("sre")).unwrap(),
            builtin_role_of("sre").unwrap_or_default(),
            "the built-in refusal wrote nothing"
        );
    }

    #[test]
    fn prompts_edit_writes_back_what_the_editor_saved() {
        let (_guard, home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(role_file("oncall"), "the old text\n").unwrap();

        let editor = home.path().join("ed.sh");
        std::fs::write(&editor, "#!/bin/sh\nprintf 'the new text\\n' > \"$1\"\n").unwrap();
        std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();

        let code = prompts_edit("oncall", editor.to_str().unwrap()).expect("edit is Ok");
        assert_eq!(code, 0);
        assert_eq!(
            std::fs::read_to_string(role_file("oncall")).unwrap(),
            "the new text\n",
            "the role file holds what the editor saved"
        );
        assert!(
            !prompts_dir().join(".oncall.md.edit").exists(),
            "the .edit copy is cleaned up"
        );
    }

    #[test]
    fn prompts_edit_leaves_the_file_alone_when_the_editor_changes_nothing() {
        let (_guard, home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        std::fs::write(role_file("oncall"), "the old text\n").unwrap();

        let editor = home.path().join("noop.sh");
        std::fs::write(&editor, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&editor, std::fs::Permissions::from_mode(0o755)).unwrap();

        let code = prompts_edit("oncall", editor.to_str().unwrap()).expect("edit is Ok");
        assert_eq!(code, 0);
        assert_eq!(
            std::fs::read_to_string(role_file("oncall")).unwrap(),
            "the old text\n",
            "an unchanged edit writes nothing"
        );
        assert!(
            !prompts_dir().join(".oncall.md.edit").exists(),
            "the .edit copy is cleaned up on the no-change path"
        );
    }

    #[test]
    fn prompts_delete_removes_a_custom_role_and_restores_a_built_in() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        let custom = role_file("oncall");
        std::fs::write(&custom, "You are the on-call engineer.\n").unwrap();
        let shipped = builtin_role_of("sre").unwrap_or_default();
        std::fs::write(role_file("sre"), "an edited sre role\n").unwrap();

        let code = prompts_delete("oncall", true, "").expect("the delete is Ok");
        assert_eq!(code, 0);
        assert!(!custom.exists(), "the custom role's file is gone");

        let code = prompts_delete("sre", true, "").expect("the restore is Ok");
        assert_eq!(code, 0);
        assert_eq!(
            std::fs::read_to_string(role_file("sre")).unwrap(),
            shipped,
            "the modified built-in holds the shipped text again"
        );
    }

    #[test]
    fn prompts_delete_refuses_the_configured_role() {
        let (_guard, _home) = crate::test_home();
        std::fs::create_dir_all(prompts_dir()).unwrap();
        let custom = role_file("oncall");
        std::fs::write(&custom, "You are the on-call engineer.\n").unwrap();

        let code = prompts_delete("oncall", true, "oncall").expect("the refusal still returns Ok");
        assert_eq!(code, 1);
        assert!(custom.exists(), "the configured role's file stays");
    }
}
