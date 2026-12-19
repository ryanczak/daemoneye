//! `write_kit` and `delete_kit`: the approval-gated write side of the sbx kit
//! store (M45 02d). A kit runs install hooks as root inside every sandbox that
//! names it, so every write is validated by sbx first and then asked through
//! the one `kits` gate: no session approval covers one. A child module of
//! `knowledge/mod.rs`.

use super::super::ToolCallOutcome;
use super::ArtifactCtx;
use super::artifact_gate::{self, Asker};
use crate::config::kits as store;
use crate::daemon::approval::gate::Gate;
use crate::daemon::executor::sbx::{self, KitValidation};
use crate::daemon::session::SessionStore;
use crate::daemon::utils::log_event;
use crate::shell::SbxRunner;
use std::path::Path;

fn result(text: String) -> anyhow::Result<ToolCallOutcome> {
    Ok(ToolCallOutcome::Result(text))
}

/// What sbx said about the staged content, read for a write: `Ok(notes)` to
/// go on (warnings, or the required-arg note), `Err(text)` to refuse with.
fn judge(name: &str, answer: KitValidation) -> Result<Vec<String>, String> {
    match answer {
        KitValidation::Valid { warnings } => Ok(warnings
            .into_iter()
            .map(|w| format!("sbx warning: {w}"))
            .collect()),
        KitValidation::Invalid { error } => match sbx::missing_arg_value(&error) {
            Some(arg) => Ok(vec![format!(
                "argument {arg} has no default; a profile using this kit must set \
                 kit_args.{name}.{arg}"
            )]),
            None => Err(format!(
                "Kit '{name}' not written: sbx refused it: {}",
                sbx::error_summary(&error)
            )),
        },
        KitValidation::Unchecked { reason } => Err(format!(
            "Kit '{name}' not written: it could not be validated ({reason}). Start the sbx \
             daemon with `sbx daemon start --detach` and retry."
        )),
    }
}

/// Create or replace kit `name`'s `kit.yaml`. In order: a ghost is refused;
/// the store's refusals (bad name, `daemoneye`, a symlink); sbx validates the
/// content in a staging dir (an invalid or unchecked kit is refused with no
/// prompt); the `kits` gate, never session-granted; the write.
#[allow(clippy::too_many_arguments)]
pub async fn write_kit<C>(
    id: &str,
    name: &str,
    content: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    run: &SbxRunner,
    kits_dir: &Path,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if artifact_ctx.is_ghost {
        return result(
            "Error: cannot write kits in a Ghost Shell (requires user approval).".to_string(),
        );
    }
    if let Err(e) = store::check_kit_writable(kits_dir, name) {
        return result(format!("Kit '{name}' not written: {e}"));
    }
    let staged = match store::stage_for_validation(kits_dir, name, content) {
        Ok(dir) => dir,
        Err(e) => return result(format!("Kit '{name}' not written: {e}")),
    };
    let answer = crate::daemon::executor::sbx_lifecycle::validate_kit(
        run,
        &staged.to_string_lossy(),
        &Default::default(),
    )
    .await;
    store::remove_staging(&staged);
    let notes = match judge(name, answer) {
        Ok(notes) => notes,
        Err(refusal) => return result(refusal),
    };

    let existing = store::read_kit(kits_dir, name).ok();
    let spec_path = kits_dir.join(name).join("kit.yaml");
    let where_label = spec_path.display().to_string();
    let mut call = artifact_gate::gate_call(
        Asker {
            id,
            session_id: artifact_ctx.session_id,
            human,
        },
        "write_kit",
        Gate::Kits,
        name,
        "Write kit",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(
        &where_label,
        existing
            .as_deref()
            .map(crate::ai::filter::mask_sensitive)
            .as_deref(),
        &crate::ai::filter::mask_sensitive(content),
    );
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }

    match store::write_kit_yaml(kits_dir, name, content) {
        Ok(()) => {
            log::info!("Kit '{name}' written");
            log_event(
                "kit_write",
                serde_json::json!({ "session": artifact_ctx.session_id.unwrap_or("-"), "kit": name }),
            );
            let mut text = format!(
                "Kit '{name}' written to ~/.daemoneye/kits/{name}/kit.yaml (validated by sbx)"
            );
            for note in notes {
                text.push('\n');
                text.push_str(&note);
            }
            result(text)
        }
        Err(e) => result(format!("Failed to write kit '{name}': {e}")),
    }
}

/// Delete kit `name`'s directory. A ghost is refused; the store's refusals
/// and a missing kit come before the prompt; the prompt is always asked.
pub async fn delete_kit<C>(
    id: &str,
    name: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    kits_dir: &Path,
    sessions: &SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if artifact_ctx.is_ghost {
        return result(
            "Error: cannot delete kits in a Ghost Shell (requires user approval).".to_string(),
        );
    }
    if let Err(e) = store::check_kit_writable(kits_dir, name) {
        return result(format!("Kit '{name}' not deleted: {e}"));
    }
    let existing = match store::read_kit(kits_dir, name) {
        Ok(spec) => spec,
        Err(e) => return result(format!("Kit '{name}' not deleted: {e}")),
    };
    let where_label = format!(
        "{}/ (the whole kit directory)",
        kits_dir.join(name).display()
    );
    let mut call = artifact_gate::gate_call(
        Asker {
            id,
            session_id: artifact_ctx.session_id,
            human,
        },
        "delete_kit",
        Gate::Kits,
        name,
        "Delete kit",
        name,
        where_label.clone(),
    );
    call.diff = artifact_gate::writer_diff(
        &where_label,
        Some(&crate::ai::filter::mask_sensitive(&existing)),
        "",
    );
    if let Err(outcome) = artifact_gate::ask_counted(&call, sessions, client).await? {
        return Ok(outcome);
    }
    match store::delete_kit_dir(kits_dir, name) {
        Ok(held) => {
            log::info!("Kit '{name}' deleted");
            log_event(
                "kit_delete",
                serde_json::json!({ "session": artifact_ctx.session_id.unwrap_or("-"), "kit": name }),
            );
            result(format!("Kit '{name}' deleted; removed {}", held.join(", ")))
        }
        Err(e) => result(format!("Failed to delete kit '{name}': {e}")),
    }
}

#[cfg(test)]
#[path = "kit_writes_tests.rs"]
mod tests;
