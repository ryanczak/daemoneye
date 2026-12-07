//! `daemoneye config set-secret KEY [--move-literal]` (M46 10c): store a
//! secret in `etc/secrets/<key>` (`0600`, the directory `0700`) and point
//! the key at it through the edit core, with no daemon needed. The value is
//! read from stdin — echo off on a terminal, to EOF from a pipe — or, with
//! `--move-literal`, taken from the literal config.toml already holds. It
//! never reaches a command line, a log or the output.
//!
//! The order is the daemon's (`set_config_secret`): plan first, so a config
//! that would be refused asks for and writes nothing; then the file; then a
//! strict re-plan and the config write. A refusal after the file is written
//! puts the secrets directory back as it was, a previous value included. A
//! child module of `config_cmd.rs`.

use std::path::Path;
use std::process;

use tokio::io::{AsyncRead, AsyncReadExt as _};
use zeroize::Zeroizing;

use crate::config::edit::{
    Edit, EditError, EditPlan, plan_edit, plan_edit_with_pending_secret_file,
    write_config_atomically,
};
use crate::config::schema::ReloadClass;
use crate::config::secret_store::{
    holds_reference, is_secret_key, read_literal, secret_file_name, store_secret_file, typed_value,
};

/// A key's `{ file = … }` reference, checked and planned before any value
/// is read or written.
pub(super) struct Planned {
    name: String,
    reference: String,
    edit: Edit,
    /// The key already names its file: only the value changes.
    rotation: bool,
}

/// Check `key` and plan its reference against `current`. `Err` is the
/// refusal text; nothing has been read or written.
pub(super) fn plan_reference(path: &Path, current: &str, key: &str) -> Result<Planned, String> {
    if !is_secret_key(key) {
        return Err(format!(
            "Error: {key} is not a secret — use `daemoneye config set`."
        ));
    }
    let Some(name) = secret_file_name(key) else {
        return Err(format!("Error: {key} cannot name a secret file."));
    };
    let reference = format!("~/.daemoneye/etc/secrets/{name}");
    let edit = Edit::Set {
        key: key.to_string(),
        value: format!("{{ file = {reference:?} }}"),
    };
    let plan = plan_edit_with_pending_secret_file(path, current, &edit, &reference)
        .map_err(refusal_text)?;
    Ok(Planned {
        name,
        reference,
        edit,
        rotation: plan.diff.is_empty(),
    })
}

/// The literal `key` holds in `current`, for `--move-literal`; `Err` names
/// what it holds instead, never a value.
pub(super) fn literal_to_move(current: &str, key: &str) -> Result<Zeroizing<Vec<u8>>, String> {
    match read_literal(current, key) {
        Some(literal) => Ok(Zeroizing::new(literal.as_bytes().to_vec())),
        None => {
            let holds = holds_reference(current, key)
                .unwrap_or_else(|| "it is not set, or is not a string".to_string());
            Err(format!(
                "move-literal: {key} holds no literal ({holds}) — nothing to move"
            ))
        }
    }
}

/// Write the secret file, re-plan strictly (the file exists now, so every
/// other error is seen) and write config.toml unless this is a rotation.
/// Any refusal restores the secrets directory and leaves config.toml as it
/// was. `secrets_dir` is `config::secrets_dir()` outside the tests.
pub(super) fn apply(
    path: &Path,
    current: &str,
    secrets_dir: &Path,
    planned: &Planned,
    value: Zeroizing<Vec<u8>>,
) -> Result<EditPlan, String> {
    let stored = store_secret_file(secrets_dir, &planned.name, &value)?;
    drop(value);
    let plan = match plan_edit(path, current, &planned.edit) {
        Ok(plan) => plan,
        Err(e) => {
            stored.undo();
            return Err(refusal_text(e));
        }
    };
    if !planned.rotation
        && let Err(e) = write_config_atomically(path, current, &plan.candidate)
    {
        stored.undo();
        return Err(format!("Error: {e:#} — config.toml is unchanged."));
    }
    Ok(plan)
}

/// An edit-core refusal, one line per diagnostic.
fn refusal_text(e: EditError) -> String {
    match e {
        EditError::Invalid(reason) => format!("{reason}\nrefused: config.toml is unchanged"),
        EditError::Refused(errors) => {
            let mut lines: Vec<String> = errors.iter().map(ToString::to_string).collect();
            lines.push("refused: config.toml is unchanged".to_string());
            lines.join("\n")
        }
    }
}

fn fail(text: &str) -> ! {
    eprintln!("{text}");
    process::exit(1);
}

/// `config set-secret KEY [--move-literal]`: plan, take the value, store
/// it, write the reference, print the masked diff and reload a running
/// daemon (a rotation too: secret files are read when the config loads).
pub(super) async fn run_config_set_secret(key: &str, move_literal: bool) -> anyhow::Result<()> {
    use std::io::IsTerminal as _;
    let path = crate::config::config_path();
    let current = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => fail(&format!("reading {}: {e}", path.display())),
    };
    let planned = plan_reference(&path, &current, key).unwrap_or_else(|t| fail(&t));
    let value = if move_literal {
        literal_to_move(&current, key).unwrap_or_else(|t| fail(&t))
    } else {
        let read = if std::io::stdin().is_terminal() {
            read_secret_line_echo_off(key).await
        } else {
            read_piped(tokio::io::stdin()).await
        };
        read.unwrap_or_else(|| fail("cancelled — nothing was written"))
    };
    let plan = apply(
        &path,
        &current,
        &crate::config::secrets_dir(),
        &planned,
        value,
    )
    .unwrap_or_else(|t| fail(&t));
    if planned.rotation {
        println!(
            "Replaced the secret for {key} in {} (config.toml already names it).",
            planned.reference
        );
    } else {
        print!("{}", plan.diff);
        for warning in &plan.warnings {
            println!("{warning}");
        }
        println!("Stored the secret for {key} in {}.", planned.reference);
    }
    println!(
        "takes effect: {}",
        match plan.reload {
            ReloadClass::Live => "live (on reload)",
            ReloadClass::Restart => "restart (at the next daemon start)",
        }
    );
    let (message, failed) = super::reload_message(&super::reload_running_daemon().await);
    if failed {
        fail(&message);
    }
    println!("{message}");
    Ok(())
}

/// Everything `input` holds, trailing line endings trimmed. `None` when
/// nothing is left (an empty value cancels) or the read fails.
pub(super) async fn read_piped<R: AsyncRead + Unpin>(mut input: R) -> Option<Zeroizing<Vec<u8>>> {
    let mut bytes = Zeroizing::new(Vec::with_capacity(256));
    input.read_to_end(&mut bytes).await.ok()?;
    typed_value(bytes)
}

/// What one raw byte does to the line being read.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Step {
    More,
    Done,
    Cancel,
}

/// Fold one raw-mode byte into `line`: Enter, Ctrl-D or the end of input
/// ends the line, Ctrl-C (0x03 in raw mode) cancels, Backspace (0x7f or
/// 0x08) erases the last byte.
pub(super) fn fold_byte(line: &mut Zeroizing<Vec<u8>>, byte: Option<u8>) -> Step {
    match byte {
        None | Some(b'\r' | b'\n' | 0x04) => Step::Done,
        Some(0x03) => Step::Cancel,
        Some(0x7f | 0x08) => {
            line.pop();
            Step::More
        }
        Some(byte) => {
            line.push(byte);
            Step::More
        }
    }
}

/// Read one line through `next_byte` with [`fold_byte`]. `None` on a
/// cancel or an empty line; the bytes are zeroized either way.
pub(super) async fn read_line_with<F, Fut>(mut next_byte: F) -> Option<Zeroizing<Vec<u8>>>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = Option<u8>>,
{
    let mut line = Zeroizing::new(Vec::with_capacity(256));
    loop {
        match fold_byte(&mut line, next_byte().await) {
            Step::More => {}
            Step::Done => return (!line.is_empty()).then_some(line),
            Step::Cancel => return None,
        }
    }
}

/// One line from the terminal with echo off: raw mode, byte at a time
/// through [`read_line_with`], termios restored on every path out.
async fn read_secret_line_echo_off(key: &str) -> Option<Zeroizing<Vec<u8>>> {
    use crate::cli::input::{AsyncStdin, restore_termios, set_raw_mode};
    use std::io::Write as _;
    eprint!("Value for {key} (echo off): ");
    std::io::stderr().flush().ok();
    let saved = match set_raw_mode() {
        Ok(saved) => saved,
        Err(e) => {
            eprintln!("cannot read with echo off: {e}");
            return None;
        }
    };
    let stdin = match AsyncStdin::new() {
        Ok(stdin) => stdin,
        Err(e) => {
            restore_termios(Some(saved));
            eprintln!("cannot read from the terminal: {e}");
            return None;
        }
    };
    let stdin = &stdin;
    let line = read_line_with(|| stdin.read_byte()).await;
    restore_termios(Some(saved));
    eprintln!();
    line
}

#[cfg(test)]
#[path = "config_set_secret_tests.rs"]
mod tests;
