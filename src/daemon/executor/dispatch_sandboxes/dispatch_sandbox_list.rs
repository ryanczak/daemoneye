//! `list_sandboxes` (M52 07b1): a read-only listing of the sandboxes **this
//! daemon** created — the local `sbx ls --json` entries that pass
//! [`sbx::is_daemon_sandbox`] plus, when the cloud ledger is non-empty, the
//! ledger's names found in `sbx --cloud ls --json` (a missing one listed as
//! `gone`). One line per sandbox, sorted by name. Sandboxes made outside
//! DaemonEye never appear. Never approval-gated; a Ghost Shell's call is
//! refused.

use super::{SessionCtx, ToolCallOutcome};
use crate::ai::filter::mask_sensitive;
use crate::ai::types::{CallKind, PendingCall};
use crate::shell::{SbxRunner, ShellRegistry, sbx};

/// The daemon-created kind a name prefix stands for (`sbx_names.rs` holds the
/// prefixes; `de-shell-keep-*` is the kept-shell case).
pub(super) fn kind_word(name: &str) -> &'static str {
    if name.starts_with("de-shell-keep-") {
        "kept shell"
    } else if sbx::is_shell_sandbox(name) {
        "shell"
    } else if name.starts_with("de-ghost-") {
        "ghost"
    } else if name.starts_with("de-chat-") {
        "chat"
    } else if name.starts_with("de-run-") {
        "run"
    } else if sbx::is_fit_sandbox(name) {
        "fit"
    } else if sbx::is_factory_sandbox(name) {
        "factory"
    } else if sbx::is_cloud_sandbox(name) {
        "cloud"
    } else {
        "sandbox"
    }
}

/// One rendered line: name, kind, sbx's status word, and the live shells in
/// it (registry records whose `sandbox` is that name and have not exited, by
/// id) or `no shells`.
fn sandbox_line(name: &str, status: &str, shells: &[String]) -> String {
    let shell_note = if shells.is_empty() {
        "no shells".to_string()
    } else {
        format!("shells: {}", shells.join(", "))
    };
    format!("{} ({}, {}): {shell_note}", name, kind_word(name), status)
}

/// The daemon-created sandbox set `list_sandboxes` shows: the local
/// `sbx ls --json` entries passing `is_daemon_sandbox`, plus the cloud
/// ledger's names (a missing one as `gone`). Shared with `stop_sandbox` /
/// `remove_sandbox` (M52 07b2), which may act only on this set. The second
/// element is a failed cloud listing's note, when the ledger was non-empty
/// but its listing could not be read.
pub(crate) async fn daemon_sandbox_set(
    run: &SbxRunner,
) -> Result<(Vec<(String, String)>, Option<String>), String> {
    let listed = run(crate::shell::sbx::ls_args()).await;
    if listed.code != Some(0) {
        return Err(format!(
            "sbx ls failed: {}",
            super::first_error_line(&listed)
        ));
    }
    let Some(entries) = crate::shell::sbx::parse_ls_json(&listed.stdout) else {
        return Err("sbx ls answered with output this daemon cannot read.".to_string());
    };
    let mut rows: Vec<(String, String)> = entries
        .into_iter()
        .filter(|s| crate::shell::sbx::is_daemon_sandbox(&s.name))
        .map(|s| (s.name, s.status))
        .collect();
    let mut cloud_failure: Option<String> = None;
    let ledger = crate::daemon::executor::sbx_cloud_ledger::names();
    if !ledger.is_empty() {
        let cloud_listed = run(crate::shell::sbx::cloud_ls_args()).await;
        let cloud = if cloud_listed.code == Some(0) {
            crate::shell::sbx::parse_ls_json(&cloud_listed.stdout)
                .ok_or_else(|| "output this daemon cannot read".to_string())
        } else {
            Err(super::first_error_line(&cloud_listed))
        };
        match cloud {
            Ok(cloud) => {
                for name in &ledger {
                    let status = cloud
                        .iter()
                        .find(|s| &s.name == name)
                        .map_or_else(|| "gone".to_string(), |s| s.status.clone());
                    rows.push((name.clone(), status));
                }
            }
            // A failed cloud listing says nothing about whether a ledger
            // sandbox still exists: list each as unknown and say why.
            Err(reason) => {
                for name in &ledger {
                    rows.push((name.clone(), "unknown".to_string()));
                }
                cloud_failure = Some(format!("sbx --cloud ls failed: {reason}"));
            }
        }
    }
    Ok((rows, cloud_failure))
}

/// The listing, through the injected runner: the enabled check, the ghost
/// refusal, the preflight, the local listing, the cloud listing when the
/// ledger names a sandbox, then the masked lines.
pub(crate) async fn list_sandboxes_with(
    reg: &ShellRegistry,
    run: &SbxRunner,
    enabled: bool,
    is_ghost: bool,
) -> String {
    if is_ghost {
        return "Error: list_sandboxes is not available to a Ghost Shell.".to_string();
    }
    if !enabled {
        return "The sandbox is off ([sandbox] enabled = false), so there are no sandboxes \
                to list."
            .to_string();
    }
    if let Err(reason) = crate::daemon::executor::sbx_lifecycle::preflight(run).await {
        return crate::shell::sbx::describe_unavailable(&reason);
    }
    let (mut rows, cloud_failure) = match daemon_sandbox_set(run).await {
        Ok(found) => found,
        Err(reason) => return format!("Error: {reason}"),
    };
    if rows.is_empty() {
        return "No sandboxes: this daemon has created none.".to_string();
    }
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let mut lines: Vec<String> = rows
        .iter()
        .map(|(name, status)| {
            let mut shells: Vec<String> = crate::shell::with_shells(reg, |store| {
                store
                    .values()
                    .filter(|r| {
                        r.sandbox.as_deref() == Some(name.as_str()) && r.exited_unix.is_none()
                    })
                    .map(|r| r.id.as_str().to_string())
                    .collect()
            });
            shells.sort();
            sandbox_line(name, status, &shells)
        })
        .collect();
    lines.extend(cloud_failure);
    mask_sensitive(&lines.join("\n"))
}

/// Fetches the owner, the runner, the registry and the enabled flag, then
/// hands the call to the seam.
pub(crate) async fn dispatch_list(
    call: &PendingCall,
    ctx: SessionCtx<'_>,
    is_ghost: bool,
) -> anyhow::Result<ToolCallOutcome> {
    let CallKind::ListSandboxes { .. } = &call.kind else {
        return Ok(ToolCallOutcome::Result(
            "Error: list_sandboxes dispatch reached with a non-list call.".to_string(),
        ));
    };
    let run = ctx.sandboxes.sbx_runner();
    let reg = ctx.shells;
    let enabled = crate::config::current().sandbox.enabled;
    Ok(ToolCallOutcome::Result(
        list_sandboxes_with(reg, &run, enabled, is_ghost).await,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::executor::ghost_sandbox::test_support::run;
    use crate::daemon::executor::ghost_sandbox::test_support::{fake, ok_run};
    use crate::shell::{ShellId, ShellRecord, with_shells};

    const LS_DAEMON: &str = "[\n  {\"name\": \"de-chat-a\", \"status\": \"running\"},\n  \
         {\"name\": \"de-shell-keep-dev\", \"status\": \"stopped\"},\n  \
         {\"name\": \"someone-else\", \"status\": \"running\"}\n]\n";

    fn record(index: u32, sandbox: Option<String>, exited: bool) -> ShellRecord {
        ShellRecord {
            id: ShellId::from_index(index),
            owner: crate::shell::Owner::Chat("sess-a".to_string()),
            host: crate::host::HostId::Local,
            sandbox,
            profile: None,
            started_unix: 1,
            dedicated: false,
            exited_unix: if exited { Some(2) } else { None },
            last_foreground: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
        }
    }

    fn registry_with(records: Vec<ShellRecord>) -> ShellRegistry {
        let reg = ShellRegistry::default();
        with_shells(&reg, |store| {
            for r in records {
                store.insert(r.id.as_str().to_string(), r);
            }
        });
        reg
    }

    /// The three healthy preflight answers from the captured sbx fixtures:
    /// the version probe, the daemon probe and the local list probe.
    fn push_ready(canned: &crate::daemon::executor::ghost_sandbox::test_support::CannedRuns) {
        let mut queue = canned.lock().unwrap();
        queue.push(ok_run(include_str!(
            "../../../../tests/fixtures/sbx/v0.54.1/version.txt"
        )));
        queue.push(ok_run(include_str!(
            "../../../../tests/fixtures/sbx/v0.54.1/daemon-status-running.json"
        )));
        queue.push(ok_run("[]"));
    }

    #[test]
    fn list_sandboxes_shows_only_the_daemons_sandboxes() {
        let (_home, _dir) = crate::test_home();
        let reg = registry_with(vec![record(3, Some("de-chat-a".to_string()), false)]);
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), LS_DAEMON, ""));
        let result = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(
            result,
            "de-chat-a (chat, running): shells: s3\n\
             de-shell-keep-dev (kept shell, stopped): no shells"
        );
        assert!(
            !result.contains("someone-else"),
            "a foreign sandbox never appears: {result:?}"
        );
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                crate::shell::sbx::version_args(),
                crate::shell::sbx::daemon_status_args(),
                crate::shell::sbx::ls_args(),
                crate::shell::sbx::ls_args(),
            ]
        );
    }

    #[test]
    fn list_sandboxes_says_when_the_sandbox_is_off_or_unavailable() {
        let (_home, _dir) = crate::test_home();
        let reg = registry_with(Vec::new());
        let (runner, calls, _canned) = fake();
        let off = tokio_block(list_sandboxes_with(&reg, &runner, false, false));
        assert!(
            off.contains("enabled = false") || off.contains("off"),
            "the off sentence: {off:?}"
        );
        assert!(
            calls.lock().unwrap().is_empty(),
            "no sbx call while the sandbox is off"
        );

        let (runner, _calls, canned) = fake();
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "sbx: daemon not running\n"));
        let failed = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert!(
            failed.starts_with("sandbox unavailable:"),
            "a failed preflight: {failed:?}"
        );
        assert_eq!(
            failed.matches("sandbox unavailable:").count(),
            1,
            "the prefix appears once: {failed:?}"
        );
    }

    #[test]
    fn a_factory_sandbox_has_its_own_kind() {
        for name in ["de-factory-r1", "de-cloud-factory-r1"] {
            assert_eq!(kind_word(name), "factory", "{name}");
        }
        assert_eq!(kind_word("de-cloud-r1"), "cloud");
    }

    #[test]
    fn list_sandboxes_is_core_and_not_gated() {
        let selected = crate::ai::tools::schema::select_tools(&[]);
        assert!(
            selected.iter().any(|t| t.name == "list_sandboxes"),
            "list_sandboxes is core"
        );
        assert!(
            !crate::ai::tools::APPROVAL_GATED_TOOLS.contains(&"list_sandboxes"),
            "list_sandboxes is not approval-gated"
        );
    }

    #[test]
    fn a_cloud_ledger_name_gone_from_sbx_is_listed_gone() {
        let (_home, _dir) = crate::test_home();
        let cloud = crate::shell::sbx::sandbox_name(
            crate::shell::sbx::SandboxKind::CloudGhost,
            "ledger-gone",
        );
        assert!(
            crate::daemon::executor::sbx_cloud_ledger::record(&cloud),
            "the ledger record writes"
        );
        let reg = registry_with(Vec::new());
        let (runner, calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), "[]", ""));
        canned.lock().unwrap().push(run(
            Some(0),
            include_str!("../../../../tests/fixtures/sbx/v0.54.1/cloud-ls-empty.json"),
            "",
        ));
        let result = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(result, format!("{cloud} (cloud, gone): no shells"));
        assert_eq!(
            calls.lock().unwrap().clone(),
            vec![
                crate::shell::sbx::version_args(),
                crate::shell::sbx::daemon_status_args(),
                crate::shell::sbx::ls_args(),
                crate::shell::sbx::ls_args(),
                crate::shell::sbx::cloud_ls_args(),
            ]
        );
    }

    #[test]
    fn a_ghosts_call_is_refused() {
        let reg = registry_with(Vec::new());
        let (runner, calls, _canned) = fake();
        let result = tokio_block(list_sandboxes_with(&reg, &runner, true, true));
        assert_eq!(
            result,
            "Error: list_sandboxes is not available to a Ghost Shell.".to_string()
        );
        assert!(calls.lock().unwrap().is_empty());
    }

    #[test]
    fn nothing_to_list_says_so() {
        let (_home, _dir) = crate::test_home();
        let reg = registry_with(Vec::new());
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(
            Some(0),
            include_str!("../../../../tests/fixtures/sbx/v0.54.1/ls-empty.json"),
            "",
        ));
        let result = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(result, "No sandboxes: this daemon has created none.");
    }

    #[test]
    fn list_sandboxes_reports_a_failed_listing() {
        let (_home, _dir) = crate::test_home();
        let reg = registry_with(Vec::new());

        // The local listing fails after a healthy preflight.
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "sbx: listing broke\n"));
        let failed = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(failed, "Error: sbx ls failed: sbx: listing broke");

        // The local listing answers something unreadable.
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), "not json", ""));
        let unreadable = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert!(
            unreadable.starts_with("Error: sbx ls answered with output"),
            "an unreadable listing: {unreadable:?}"
        );

        // The cloud listing fails: the ledger name is unknown, not gone.
        let cloud = crate::shell::sbx::sandbox_name(
            crate::shell::sbx::SandboxKind::CloudGhost,
            "ledger-unknown",
        );
        assert!(
            crate::daemon::executor::sbx_cloud_ledger::record(&cloud),
            "the ledger record writes"
        );
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), "[]", ""));
        canned
            .lock()
            .unwrap()
            .push(run(Some(1), "", "sbx: not signed in\n"));
        let cloud_failed = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(
            cloud_failed,
            format!(
                "{cloud} (cloud, unknown): no shells\n\
                 sbx --cloud ls failed: sbx: not signed in"
            )
        );
    }

    #[test]
    fn list_sandboxes_leaves_out_exited_shells() {
        let (_home, _dir) = crate::test_home();
        let reg = registry_with(vec![
            record(3, Some("de-chat-a".to_string()), false),
            record(4, Some("de-chat-a".to_string()), true),
            record(5, Some("de-shell-keep-dev".to_string()), true),
        ]);
        let (runner, _calls, canned) = fake();
        push_ready(&canned);
        canned.lock().unwrap().push(run(Some(0), LS_DAEMON, ""));
        let result = tokio_block(list_sandboxes_with(&reg, &runner, true, false));
        assert_eq!(
            result,
            "de-chat-a (chat, running): shells: s3\n\
             de-shell-keep-dev (kept shell, stopped): no shells"
        );
    }

    fn tokio_block<F: std::future::Future>(fut: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap()
            .block_on(fut)
    }
}
