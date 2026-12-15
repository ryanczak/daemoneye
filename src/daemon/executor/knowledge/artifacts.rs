use super::super::{ToolCallOutcome, USER_PROMPT_TIMEOUT, reply_approval};
use super::{ArtifactCtx, track_artifact};
use crate::daemon::utils::log_event;
use crate::ipc::Response;
use crate::scheduler::ScheduleStore;
use crate::scripts;
use std::sync::Arc;

// ---------------------------------------------------------------------------
// Scripts
// ---------------------------------------------------------------------------

pub async fn write_script<C>(
    id: &str,
    script_name: &str,
    content: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if artifact_ctx.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot write scripts in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    let existing_content = scripts::read_script(script_name).ok();
    client
        .send(Response::ScriptWritePrompt {
            id: id.to_string(),
            script_name: script_name.to_string(),
            content: content.to_string(),
            existing_content,
            agent: false,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "script write"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "script reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        crate::daemon::stats::inc_scripts_approved();
        let stamped = match artifact_ctx.saved_name {
            Some(origin) => crate::header::inject_comment_session_origin(content, origin),
            None => content.to_string(),
        };
        match scripts::write_script(script_name, &stamped) {
            Ok(()) => {
                track_artifact(artifact_ctx, "script", script_name);
                let run_with_sudo = crate::header::parse_comment_header(&stamped)
                    .0
                    .extras
                    .get("run_with_sudo")
                    .map(|v| v == "true")
                    .unwrap_or(false);
                log_event(
                    "script_write",
                    serde_json::json!({
                        "session": artifact_ctx.session_id.unwrap_or("-"),
                        "script": script_name,
                        "run_with_sudo": run_with_sudo,
                    }),
                );
                let copy = scripts::root_script_path(script_name);
                let drift = scripts::copy_drift(&copy, &scripts::scripts_dir().join(script_name));
                let note = sudo_copy_note(script_name, drift).unwrap_or_default();
                Ok(ToolCallOutcome::Result(format!(
                    "Script '{}' written successfully{sep}{note}",
                    script_name,
                    sep = if note.is_empty() { "" } else { "\n" }
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to write script: {}",
                e
            ))),
        }
    } else {
        crate::daemon::stats::inc_scripts_denied();
        Ok(ToolCallOutcome::Result(
            "Script write denied by user".to_string(),
        ))
    }
}

/// The sentence `write_script` appends when the script just written has an
/// installed root-owned sudo copy that now differs from it. `None` unless
/// the copy is stale: with no copy, or a current copy, the result text is
/// exactly what it was before.
pub fn sudo_copy_note(
    script_name: &str,
    drift: Option<crate::scripts::CopyDrift>,
) -> Option<String> {
    match drift? {
        crate::scripts::CopyDrift::Stale => Some(format!(
            "Note: `sudo {name}` still runs the copy installed by install-sudoers, \
             which differs from ~/.daemoneye/scripts/{name}. Re-run \
             `daemoneye install-sudoers {name}` to update the installed copy.",
            name = script_name
        )),
        _ => None,
    }
}

pub async fn list_scripts() -> anyhow::Result<ToolCallOutcome> {
    let script_list = scripts::list_scripts().unwrap_or_default();
    let count = script_list.len();
    Ok(ToolCallOutcome::Result(format!(
        "{} script(s) in ~/.daemoneye/scripts/",
        count
    )))
}

pub fn read_script(script_name: &str) -> String {
    match scripts::read_script(script_name) {
        Ok(content) => content,
        Err(e) => format!("Error reading script '{}': {}", script_name, e),
    }
}

pub async fn delete_script<C>(
    id: &str,
    script_name: &str,
    is_ghost: bool,
    session_id: Option<&str>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot delete scripts in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    client
        .send(Response::ScriptDeletePrompt {
            id: id.to_string(),
            script_name: script_name.to_string(),
            agent: false,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "script delete"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "script reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        match scripts::delete_script(script_name) {
            Ok(()) => {
                log::info!("Script '{}' deleted", script_name);
                log_event(
                    "script_delete",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "script": script_name }),
                );
                Ok(ToolCallOutcome::Result(format!(
                    "Script '{}' deleted",
                    script_name
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to delete script '{}': {}",
                script_name, e
            ))),
        }
    } else {
        Ok(ToolCallOutcome::Result(
            "Script deletion denied by user".to_string(),
        ))
    }
}

// ---------------------------------------------------------------------------
// Runbooks
// ---------------------------------------------------------------------------

pub async fn write_runbook<C>(
    id: &str,
    name: &str,
    content: &str,
    artifact_ctx: &ArtifactCtx<'_>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    if artifact_ctx.is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot write runbooks in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    // The whole file, frontmatter included: the new `content` is a whole
    // file, so a body-only old side shows an unchanged frontmatter as added.
    let existing_content = crate::runbook::read_runbook_file(name).ok();
    client
        .send(Response::RunbookWritePrompt {
            id: id.to_string(),
            runbook_name: name.to_string(),
            content: content.to_string(),
            existing_content,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "runbook write"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "runbook reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        crate::daemon::stats::inc_runbooks_approved();
        let stamped = match artifact_ctx.saved_name {
            Some(origin) => crate::header::inject_yaml_session_origin(content, origin),
            None => content.to_string(),
        };
        match crate::runbook::write_runbook(name, &stamped) {
            Ok(()) => {
                log::info!("Runbook '{}' written", name);
                log_event(
                    "runbook_write",
                    serde_json::json!({ "session": artifact_ctx.session_id.unwrap_or("-"), "runbook": name }),
                );
                track_artifact(artifact_ctx, "runbook", name);
                Ok(ToolCallOutcome::Result(format!(
                    "Runbook '{}' written to ~/.daemoneye/runbooks/{}.md",
                    name, name
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to write runbook: {}",
                e
            ))),
        }
    } else {
        crate::daemon::stats::inc_runbooks_denied();
        Ok(ToolCallOutcome::Result(
            "Runbook write denied by user".to_string(),
        ))
    }
}

pub async fn delete_runbook<C>(
    id: &str,
    name: &str,
    is_ghost: bool,
    session_id: Option<&str>,
    schedule_store: &Arc<ScheduleStore>,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: crate::daemon::executor::client::ToolClient,
{
    let active_jobs: Vec<String> = schedule_store
        .list()
        .into_iter()
        .filter(|j| j.runbook.as_deref() == Some(name))
        .map(|j| j.name)
        .collect();

    if is_ghost {
        return Ok(ToolCallOutcome::Result(
            "Error: cannot delete runbooks in a Ghost Shell (requires user approval).".to_string(),
        ));
    }
    client
        .send(Response::RunbookDeletePrompt {
            id: id.to_string(),
            runbook_name: name.to_string(),
            active_jobs,
        })
        .await?;

    let mut line = Vec::new();
    let read_result = tokio::time::timeout(USER_PROMPT_TIMEOUT, client.read_reply(&mut line)).await;
    if matches!(read_result, Ok(Ok(0))) {
        return Err(anyhow::anyhow!("EOF"));
    }
    let approved = match read_result {
        Ok(Ok(_)) => reply_approval(id, &line, "runbook delete"),
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => {
            return Err(anyhow::anyhow!(
                "runbook reply line too large ({e}); refusing the prompt and ending the turn"
            ));
        }
        _ => false,
    };

    if approved {
        match crate::runbook::delete_runbook(name) {
            Ok(()) => {
                log::info!("Runbook '{}' deleted", name);
                log_event(
                    "runbook_delete",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "runbook": name }),
                );
                Ok(ToolCallOutcome::Result(format!(
                    "Runbook '{}' deleted",
                    name
                )))
            }
            Err(e) => Ok(ToolCallOutcome::Result(format!(
                "Failed to delete runbook: {}",
                e
            ))),
        }
    } else {
        Ok(ToolCallOutcome::Result(
            "Runbook delete denied by user".to_string(),
        ))
    }
}

pub fn read_runbook(name: &str) -> String {
    match crate::runbook::load_runbook(name) {
        Ok(rb) => rb.content,
        Err(e) => format!("Error reading runbook '{}': {}", name, e),
    }
}

pub async fn list_runbooks() -> anyhow::Result<ToolCallOutcome> {
    let items = crate::runbook::list_runbooks().unwrap_or_default();
    let count = items.len();
    Ok(ToolCallOutcome::Result(format!(
        "{} runbook(s) in ~/.daemoneye/runbooks/",
        count
    )))
}

// ---------------------------------------------------------------------------
// Kits
// ---------------------------------------------------------------------------

pub fn read_kit(name: &str) -> String {
    let kits_dir = crate::config::kits_dir();
    let out = match crate::config::kits::read_kit(&kits_dir, name) {
        Ok(spec) => {
            let files = crate::config::kits::list_kits(&kits_dir)
                .into_iter()
                .find(|k| k.name == name)
                .map(|k| k.files)
                .unwrap_or_default();
            let extra = if files.is_empty() {
                String::new()
            } else {
                format!("\nother files: {}", files.join(", "))
            };
            format!("{spec}{extra}")
        }
        Err(e) => format!("Error reading kit '{name}': {e}"),
    };
    crate::ai::filter::mask_sensitive(&out)
}

pub async fn list_kits() -> anyhow::Result<ToolCallOutcome> {
    let kits = crate::config::kits::list_kits(&crate::config::kits_dir());
    let mut lines = vec![format!("{} kit(s) in ~/.daemoneye/kits/", kits.len())];
    for kit in kits {
        let mut line = format!("{} — {}", kit.name, kit.kind.as_deref().unwrap_or("?"));
        if let Some(display) = &kit.display_name {
            line.push_str(&format!(": {display}"));
        }
        if let Some(description) = &kit.description {
            line.push_str(&format!(". {description}"));
        }
        lines.push(line);
    }
    let out = lines.join("\n");
    Ok(ToolCallOutcome::Result(crate::ai::filter::mask_sensitive(
        &out,
    )))
}

#[cfg(test)]
mod tests {
    use super::super::testutil::{TmpHome, with_home};
    use super::*;
    use crate::ipc::Request;

    #[test]
    fn read_script_missing_reports_error() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let out = read_script("nonexistent-script");
            assert!(
                out.starts_with("Error reading script 'nonexistent-script':"),
                "got: {out}"
            );
        });
    }

    /// An approved reply whose id is not the prompt's is a denial (S15): the
    /// script is never written.
    #[tokio::test]
    async fn write_script_refuses_a_reply_for_another_prompt() {
        let _guard = crate::test_home();
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: None,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "other".to_string(),
            approved: true,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let outcome = write_script("c1", "x.sh", "echo hi", &ctx, &mut client)
            .await
            .expect("mismatched-id reply returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result, got {outcome:?}");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");
        assert!(
            crate::scripts::read_script("x.sh").is_err(),
            "no script file is written for a mismatched-id reply"
        );
    }

    /// M49 10e F6 (#34): the runbook prompt's old side is the file's whole
    /// text, frontmatter included, so an unchanged frontmatter diffs as
    /// context, not as added lines.
    #[tokio::test]
    async fn write_runbook_prompt_diffs_against_the_whole_file() {
        let _guard = crate::test_home();
        let old = "---\ntags: [probe]\nenabled: true\n---\n# Runbook: probe\n\n## Alert Criteria\n- always\n\n## Steps\n1. one\n";
        crate::runbook::write_runbook("probe", old).expect("seed the runbook");
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: None,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let mut reader = tokio::io::BufReader::new(std::io::Cursor::new(Vec::new()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let new = old.replace("1. one\n", "1. two\n");
        let _ = write_runbook("w1", "probe", &new, &ctx, &mut client).await;

        let first = String::from_utf8_lossy(&out)
            .lines()
            .find(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str::<Response>(l).expect("a Response frame"))
            .expect("the prompt frame");
        let Response::RunbookWritePrompt {
            existing_content, ..
        } = first
        else {
            panic!("expected RunbookWritePrompt, got {first:?}");
        };
        assert_eq!(
            existing_content.as_deref(),
            Some(old),
            "the old side is the whole file, frontmatter included"
        );
    }

    #[tokio::test]
    async fn write_script_logs_script_write() {
        let (_home, _dir) = crate::test_home();
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: None,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "c1".to_string(),
            approved: true,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let outcome = write_script("c1", "ev.sh", "echo hi", &ctx, &mut client)
            .await
            .expect("approved write returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result, got {outcome:?}");
        };
        assert!(msg.contains("written successfully"), "result text: {msg}");

        let mut records: Vec<serde_json::Value> = Vec::new();
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("script_write") {
                records.push(v.clone());
            }
        });
        assert_eq!(records.len(), 1, "exactly one script_write record");
        assert_eq!(
            records[0].get("script").and_then(|s| s.as_str()),
            Some("ev.sh"),
            "the record names the script"
        );
        assert_eq!(
            records[0].get("run_with_sudo").and_then(|b| b.as_bool()),
            Some(false),
            "a plain script records run_with_sudo false"
        );
        assert_eq!(
            records[0].get("session").and_then(|s| s.as_str()),
            Some("-"),
            "no session id records '-'"
        );
    }

    #[tokio::test]
    async fn write_script_logs_run_with_sudo() {
        let (_home, _dir) = crate::test_home();
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: Some("sess-9"),
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let content = "#!/usr/bin/env bash\n\
                       # --- daemoneye ---\n\
                       # run_with_sudo: true\n\
                       # --- /daemoneye ---\n\
                       echo hi\n";
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "c1".to_string(),
            approved: true,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let outcome = write_script("c1", "sudo.sh", content, &ctx, &mut client)
            .await
            .expect("approved write returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result, got {outcome:?}");
        };
        assert!(msg.contains("written successfully"), "result text: {msg}");

        let mut records: Vec<serde_json::Value> = Vec::new();
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("script_write") {
                records.push(v.clone());
            }
        });
        assert_eq!(records.len(), 1, "exactly one script_write record");
        assert_eq!(
            records[0].get("script").and_then(|s| s.as_str()),
            Some("sudo.sh"),
            "the record names the script"
        );
        assert_eq!(
            records[0].get("run_with_sudo").and_then(|b| b.as_bool()),
            Some(true),
            "a header with run_with_sudo: true records true"
        );
        assert_eq!(
            records[0].get("session").and_then(|s| s.as_str()),
            Some("sess-9"),
            "the record carries the session id"
        );
    }

    #[tokio::test]
    async fn write_script_denied_logs_no_event() {
        let (_home, _dir) = crate::test_home();
        let store: &'static crate::daemon::session::SessionStore =
            Box::leak(Box::new(crate::daemon::session::SessionStore::new()));
        let ns: &[&str] = &["global"];
        let ctx = ArtifactCtx {
            session_id: None,
            sessions: store,
            saved_name: None,
            turn_count: 0,
            is_ghost: false,
            namespaces: ns,
        };
        let reply = serde_json::to_string(&Request::ScriptWriteResponse {
            id: "c1".to_string(),
            approved: false,
        })
        .expect("reply serialises");
        let mut reader =
            tokio::io::BufReader::new(std::io::Cursor::new(format!("{reply}\n").into_bytes()));
        let mut out = Vec::new();
        let mut client = crate::daemon::executor::client::StreamClient::new(&mut out, &mut reader);
        let outcome = write_script("c1", "denied.sh", "echo hi", &ctx, &mut client)
            .await
            .expect("denied write returns Ok");
        let ToolCallOutcome::Result(msg) = outcome else {
            panic!("expected Result, got {outcome:?}");
        };
        assert!(msg.contains("denied"), "denial text: {msg}");

        let mut found = 0;
        crate::events::for_each_event_between(None, None, &mut |v| {
            if v.get("event").and_then(|e| e.as_str()) == Some("script_write") {
                found += 1;
            }
        });
        assert_eq!(found, 0, "a denied write logs no script_write record");
    }

    #[test]
    fn write_then_read_script_round_trips() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            scripts::write_script("test-script", "#!/bin/sh\necho hello").unwrap();
            let out = read_script("test-script");
            assert!(out.contains("echo hello"), "got: {out}");
        });
    }

    fn copy_fixture_kits(kits_dir: &std::path::Path) {
        let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/sbx/v0.55.0/kits");
        for kit in ["daemoneye", "argkit"] {
            let dest = kits_dir.join(kit);
            std::fs::create_dir_all(&dest).unwrap();
            std::fs::copy(fixtures.join(kit).join("kit.yaml"), dest.join("kit.yaml")).unwrap();
        }
        // An extra file in one kit dir, to exercise the `other files` line.
        std::fs::write(kits_dir.join("daemoneye").join("b.txt"), "x").unwrap();
    }

    #[test]
    fn read_kit_tool_lists_other_files() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            copy_fixture_kits(&crate::config::kits_dir());
            let out = read_kit("daemoneye");
            assert!(out.contains("kind: mixin"), "got: {out}");
            assert!(out.contains("other files: b.txt"), "got: {out}");
        });
    }

    #[test]
    fn list_kits_tool_names_each_kit() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            copy_fixture_kits(&crate::config::kits_dir());
            let rt = tokio::runtime::Runtime::new().unwrap();
            let outcome = rt.block_on(async { list_kits().await.unwrap() });
            let ToolCallOutcome::Result(out) = outcome else {
                panic!("expected Result, got {outcome:?}");
            };
            assert!(out.contains("2 kit(s) in ~/.daemoneye/kits/"), "got: {out}");
            assert!(out.contains("daemoneye — mixin: DaemonEye"), "got: {out}");
            assert!(out.contains("argkit — mixin"), "got: {out}");
        });
    }

    #[test]
    fn sudo_copy_note_only_when_stale() {
        // Pure function over the drift value: no filesystem access, so no
        // real /usr/local/libexec is ever read.
        assert_eq!(
            sudo_copy_note("note.sh", None),
            None,
            "no installed copy means no note"
        );
        assert_eq!(
            sudo_copy_note("note.sh", Some(crate::scripts::CopyDrift::Current)),
            None,
            "a byte-identical copy means no note"
        );
        assert_eq!(
            sudo_copy_note("note.sh", Some(crate::scripts::CopyDrift::Orphaned)),
            None,
            "an orphaned copy is not stale, so no note"
        );

        let note = sudo_copy_note("note.sh", Some(crate::scripts::CopyDrift::Stale))
            .expect("a stale copy must produce a note");
        assert!(
            note.contains("note.sh"),
            "the note names the script: {note}"
        );
        assert!(
            note.contains("daemoneye install-sudoers note.sh"),
            "the note names the fix: {note}"
        );
    }

    #[test]
    fn read_runbook_missing_reports_error() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let out = read_runbook("nonexistent-runbook");
            assert!(
                out.starts_with("Error reading runbook 'nonexistent-runbook':"),
                "got: {out}"
            );
        });
    }

    #[test]
    fn list_scripts_reports_zero_for_empty_store() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt.block_on(async { list_scripts().await.unwrap() });
            match out {
                ToolCallOutcome::Result(s) => {
                    assert!(s.contains("0 script(s)"), "got: {s}")
                }
                ToolCallOutcome::UserMessage(_) => {
                    panic!("unexpected UserMessage outcome")
                }
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    #[test]
    fn list_runbooks_reports_zero_for_empty_store() {
        let tmp = TmpHome::new();
        with_home(&tmp, || {
            let rt = tokio::runtime::Runtime::new().unwrap();
            let out = rt.block_on(async { list_runbooks().await.unwrap() });
            match out {
                ToolCallOutcome::Result(s) => {
                    assert!(s.contains("0 runbook(s)"), "got: {s}")
                }
                ToolCallOutcome::UserMessage(_) => {
                    panic!("unexpected UserMessage outcome")
                }
                ToolCallOutcome::SpawnGhostSession { .. } => {
                    panic!("unexpected SpawnGhostSession outcome")
                }
            }
        });
    }

    #[test]
    fn delete_script_refuses_in_ghost_shell() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let out = rt.block_on(async {
            delete_script(
                "id1",
                "some-script",
                true,
                None,
                &mut crate::daemon::executor::client::NoClient,
            )
            .await
            .unwrap()
        });
        match out {
            ToolCallOutcome::Result(s) => {
                assert!(
                    s.contains("cannot delete scripts in a Ghost Shell"),
                    "got: {s}"
                )
            }
            ToolCallOutcome::UserMessage(_) => {
                panic!("unexpected UserMessage outcome")
            }
            ToolCallOutcome::SpawnGhostSession { .. } => {
                panic!("unexpected SpawnGhostSession outcome")
            }
        }
    }
}
