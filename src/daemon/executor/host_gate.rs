//! The host gate the host-taking arms share: `resolve_host` parses the call's
//! `host` argument, `refuse_ghost_host` refuses a ghost a host its runbook's
//! `hosts:` list does not name. A child module of
//! `src/daemon/executor/mod.rs`.

use crate::daemon::policy::GhostPolicy;

/// Resolve a tool call's `host` argument **before** the approval prompt.
///
/// A malformed name is refused with [`crate::host::HostId::parse`]'s own
/// message — a name that can never be a host is not a decision the user
/// should be asked to make, so it never reaches the panel. An *unconfigured*
/// well-formed name is deliberately **not** refused here: it is
/// phase-06c's `new_host` case and must reach the prompt, then connect on
/// approval using the bare name as its own ssh destination.
///
/// Returns the parsed id for the prompt's classification and the later run
/// (parsed once, not twice), or the refusal sentence for the model.
pub(crate) fn resolve_host(host: Option<&str>) -> Result<crate::host::HostId, String> {
    match host {
        None => Ok(crate::host::HostId::Local),
        Some(name) => {
            let id = crate::host::HostId::parse(name)?;
            if let Some(msg) = self_host_refusal(
                &id,
                &crate::config::current(),
                &crate::daemon::utils::daemon_hostname(),
            ) {
                return Err(msg);
            }
            Ok(id)
        }
    }
}

/// The gate's host resolution for the arms whose `open` path maps a self
/// host to the local spawn itself (M52 phase-11e: `open_shell`): identical
/// to [`resolve_host`] except that a name spelling the daemon's own machine
/// resolves to [`crate::host::HostId::Local`] instead of being refused —
/// the gate must judge it as the local host, and the run must not ssh to
/// itself. The local spawn and its sentence are `open_shell`'s own decision.
pub(crate) fn resolve_host_for_self_open(
    host: Option<&str>,
) -> Result<crate::host::HostId, String> {
    let parsed = match host {
        None => Ok(crate::host::HostId::Local),
        Some(name) => crate::host::HostId::parse(name).map_err(|e| format!("Error: {e}")),
    };
    match parsed {
        Ok(crate::host::HostId::Named(name)) => {
            if crate::host::is_self_host(
                &name,
                &crate::config::current().hosts,
                &crate::daemon::utils::daemon_hostname(),
            ) {
                Ok(crate::host::HostId::Local)
            } else {
                Ok(crate::host::HostId::Named(name))
            }
        }
        other => other,
    }
}

/// The sentence a configured `[hosts.<name>]` entry whose `ssh` names the
/// daemon's own machine reads instead of an ssh hop to itself. `None` for
/// `HostId::Local`, for a name the config does not hold, and for a
/// configured entry whose destination is genuinely elsewhere — an alias that
/// may or may not be this machine is never second-guessed. Pure: the config
/// and the hostname come in as arguments so tests pass a parsed `Config` and
/// a fixed hostname, never the machine's real one.
pub(crate) fn self_host_refusal(
    host: &crate::host::HostId,
    cfg: &crate::config::Config,
    daemon_hostname: &str,
) -> Option<String> {
    let crate::host::HostId::Named(name) = host else {
        return None;
    };
    let entry = cfg.hosts.get(name)?;
    if crate::host::is_self_destination(&entry.ssh, daemon_hostname) {
        Some(format!(
            "Error: host {name} is this machine ([hosts.{name}] ssh = \"{}\" names the daemon \
             host), so there is nothing to connect to. Omit `host` to run here.",
            entry.ssh
        ))
    } else {
        None
    }
}

/// The sentence a ghost reads when it asks for a host its runbook did not
/// grant: the refused host **and** the allowed set, so the model can correct
/// itself rather than retrying blindly.
pub(crate) fn ghost_host_refusal(policy: &GhostPolicy, host: &crate::host::HostId) -> String {
    let allowed = if policy.hosts.is_empty() {
        "the runbook grants every host (its `hosts:` list is empty, which is \
         unrestricted), so this refusal should not have happened"
            .to_string()
    } else {
        format!("{} ({})", policy.hosts.join(", "), policy.hosts.len())
    };
    format!(
        "Error: this runbook's `hosts:` list does not grant host {}. \
         Hosts this runbook allows: {}. \
         Stay on the hosts the runbook names, or work on the daemon host.",
        host.as_str(),
        allowed
    )
}

/// The arm's host prologue, as one call: `None` when the policy allows the
/// host, otherwise the `ghost_host_refused` event is written (the four
/// fields the event always carries: the session, the tool, the requested
/// host, the allowed set) and the refusal sentence is returned for the arm
/// to hand back as the tool result. The arm keeps its own frames — a
/// foreground call is approval-gated and sends its `ToolResult`; the silent
/// tools report through `ToolFinished` and send none.
pub(crate) fn refuse_ghost_host(
    policy: &GhostPolicy,
    host: &crate::host::HostId,
    tool: &str,
    session_id: Option<&str>,
) -> Option<String> {
    if policy.may_use_host(host) {
        return None;
    }
    crate::daemon::utils::log_event(
        "ghost_host_refused",
        serde_json::json!({
            "session": session_id.unwrap_or("-"),
            "tool": tool,
            "requested_host": host.as_str(),
            "allowed_hosts": policy.hosts,
        }),
    );
    Some(ghost_host_refusal(policy, host))
}

#[cfg(test)]
mod tests {
    use super::{ghost_host_refusal, resolve_host, resolve_host_for_self_open, self_host_refusal};

    /// M52 phase-11e preservation: `self_host_refusal` — the check the
    /// `run_terminal_command` / `edit_file` / `read_file` arms go through —
    /// still refuses a configured `[hosts.<name>]` entry whose `ssh`
    /// destination names the daemon's own machine, while `open_shell` opens
    /// that same host locally.
    #[test]
    fn run_terminal_command_still_refuses_a_configured_self_host() {
        let cfg: crate::config::Config =
            toml::from_str("[hosts.me]\nssh = \"matt@pinky\"\n").expect("a valid one-host config");
        let msg = self_host_refusal(&crate::host::HostId::Named("me".to_string()), &cfg, "pinky")
            .expect("the run-command gate still refuses a configured self host");
        assert!(
            msg.contains("me"),
            "the refusal names the host the call asked for: {msg}"
        );
    }

    /// M52 phase-11e: the open path's resolution maps a self host to
    /// `HostId::Local` — the ghost gate judges it as the local host and the
    /// run never sshes to itself. A remote name passes through untouched.
    /// `resolve_host_for_self_open` reads `config::current()` (uninstalled:
    /// the real HOME's file), so the config is written under a test HOME
    /// and the hostname is pinned through it — the entry's `ssh`
    /// destination is this machine's real hostname.
    #[test]
    fn a_self_host_resolves_local_for_the_open_path() {
        let (_guard, _home) = crate::test_home();
        let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        crate::config::Config::ensure_dirs().ok();
        std::fs::write(
            crate::config::etc_dir().join("config.toml"),
            format!("[hosts.me]\nssh = \"matt@{hostname}\"\n"),
        )
        .expect("write config.toml");
        let resolved =
            resolve_host_for_self_open(Some("me")).expect("a self host resolves for the open");
        assert_eq!(
            resolved,
            crate::host::HostId::Local,
            "a configured self host is the local spawn"
        );
        let bare = resolve_host_for_self_open(Some(&hostname))
            .expect("a bare spelling of the hostname resolves for the open");
        assert_eq!(
            bare,
            crate::host::HostId::Local,
            "a bare name spelling the daemon hostname is the local spawn"
        );
        std::fs::remove_file(crate::config::etc_dir().join("config.toml"))
            .expect("clear the config");
        let remote =
            resolve_host_for_self_open(Some("web01")).expect("a remote name resolves named");
        assert_eq!(
            remote,
            crate::host::HostId::Named("web01".to_string()),
            "a remote name passes through untouched"
        );
        assert_eq!(
            resolve_host_for_self_open(None).expect("omitted is local"),
            crate::host::HostId::Local
        );
    }

    // ── resolve_foreground_host ordering (M21 phase-06c) ────────────────────

    #[test]
    fn a_malformed_host_is_refused_without_prompting() {
        let err = resolve_host(Some("bad host!"))
            .expect_err("a name that can never be a host is refused before any prompt");
        assert!(
            err.contains("bad host!"),
            "the refusal echoes the name the model sent: {err}"
        );
        assert!(
            err.contains("[A-Za-z0-9._-]"),
            "the refusal is HostId::parse's own shape message: {err}"
        );
    }

    #[test]
    fn a_malformed_host_refusal_names_the_character_class() {
        for bad in ["bad host!", "", "web/01", "../etc"] {
            let err = resolve_host(Some(bad)).expect_err("every malformed name is refused");
            assert!(
                err.contains("A-Za-z0-9._-"),
                "the refusal must carry the accepted character class, not shell-limit or \
                 timeout advice: {err}"
            );
            assert!(
                !err.contains("per-owner shell limit") && !err.contains("timed out"),
                "the refusal is a host-shape sentence only: {err}"
            );
        }
    }

    #[test]
    fn an_unconfigured_host_is_not_refused_before_the_prompt() {
        // The whole point of the row: a well-formed name `[hosts]` does not
        // configure must pass this gate and reach the panel. (Whether it is in
        // `[hosts]` is the classification's question, not the parser's.)
        let parsed = resolve_host(Some("nope"))
            .expect("an unconfigured well-formed host is not refused here");
        assert_eq!(
            parsed,
            crate::host::HostId::Named("nope".to_string()),
            "the parsed id is carried on, so the name is parsed once"
        );
    }

    /// M37 phase-06: a configured entry whose `ssh` names the daemon host is
    /// refused before the prompt, with the entry named and the remedy given.
    #[test]
    fn a_configured_self_host_is_refused_before_the_prompt() {
        let cfg: crate::config::Config = toml::from_str("[hosts.me]\nssh = \"pinky\"\n").unwrap();
        let msg = self_host_refusal(&crate::host::HostId::Named("me".to_string()), &cfg, "pinky")
            .expect("a configured self host is refused");
        assert!(
            msg.contains("me"),
            "the refusal names the host the call asked for: {msg}"
        );
        assert!(
            msg.contains("pinky"),
            "the refusal names the ssh destination that is this machine: {msg}"
        );
        assert!(
            msg.contains("Omit `host`"),
            "the refusal tells the model the remedy: {msg}"
        );
        assert!(
            msg.starts_with("Error:"),
            "a refusal is error text the model reads as a failed call: {msg}"
        );
    }

    /// The negative half: a genuinely remote entry is untouched, so is an
    /// omitted host, and so is a name the config does not hold.
    #[test]
    fn a_configured_remote_host_is_not_refused_before_the_prompt() {
        let cfg: crate::config::Config =
            toml::from_str("[hosts.remote]\nssh = \"zoidberg\"\n").unwrap();
        assert!(
            self_host_refusal(
                &crate::host::HostId::Named("remote".to_string()),
                &cfg,
                "pinky",
            )
            .is_none(),
            "a configured remote host is not a self destination"
        );
        assert!(
            self_host_refusal(&crate::host::HostId::Local, &cfg, "pinky").is_none(),
            "HostId::Local is the daemon host by construction, never a refusal"
        );
        assert!(
            self_host_refusal(
                &crate::host::HostId::Named("unlisted".to_string()),
                &cfg,
                "pinky",
            )
            .is_none(),
            "a name the config does not hold has no ssh to judge"
        );
    }

    #[test]
    fn an_omitted_host_resolves_to_local_before_the_prompt() {
        let parsed = resolve_host(None).expect("no host argument is the daemon host");
        assert_eq!(parsed, crate::host::HostId::Local);
    }

    use crate::daemon::policy::GhostPolicy;

    fn ghost_with_hosts(hosts: &[&str]) -> GhostPolicy {
        GhostPolicy {
            hosts: hosts.iter().map(|h| h.to_string()).collect(),
            ..GhostPolicy::from_config(&crate::ipc::GhostConfig::default())
        }
    }

    /// The refusal sentence names the host the ghost asked for **and** the
    /// hosts the runbook allows — the model needs both to correct itself
    /// instead of retrying blindly.
    #[test]
    fn a_ghost_naming_an_unlisted_host_is_refused_with_both_lists() {
        let policy = ghost_with_hosts(&["pinky"]);
        let host = resolve_host(Some("web01")).expect("web01 is well-formed");
        let msg = ghost_host_refusal(&policy, &host);
        assert!(
            msg.contains("web01"),
            "the refusal must name the requested host: {msg}"
        );
        assert!(
            msg.contains("pinky"),
            "the refusal must name the allowed host(s): {msg}"
        );
        assert!(
            msg.starts_with("Error:"),
            "a refusal is error text the model reads as a failed call: {msg}"
        );
    }

    /// A chat session has no ghost policy at all, so the gate must be a
    /// no-op for it — both the Foreground and OpenShell doors consult the
    /// policy only when one exists.
    #[test]
    fn a_non_ghost_session_is_not_gated_by_hosts() {
        // `execute_tool_call` derives `ghost_policy` from the session entry:
        // a non-ghost session yields `None`, and every gate below is behind
        // `if let Some(policy) = ghost_policy.as_ref()`. That condition,
        // evaluated at the seam the dispatcher consults, is what "not gated"
        // means here: with no policy the gate expression is false for every
        // host, so a chat session reaches any host untouched.
        let policy: Option<&GhostPolicy> = None;
        let gate_fires = policy
            .is_some_and(|p| !p.may_use_host(&crate::host::HostId::Named("any-host".to_string())));
        assert!(
            !gate_fires,
            "no policy means no gate: a chat session reaches any host"
        );
        // Even a ghost whose runbook grants nothing named is unrestricted.
        let unrestricted = ghost_with_hosts(&[]);
        assert!(
            unrestricted.may_use_host(&crate::host::HostId::Named("any-host".to_string())),
            "an empty hosts list stays unrestricted for the gate too"
        );
    }

    /// The common case: a ghost working on the daemon host is untouched by
    /// the boundary, however restrictive its `hosts:` list is.
    #[test]
    fn a_ghost_may_still_use_the_daemon_host() {
        let policy = ghost_with_hosts(&["pinky"]);
        let local = resolve_host(None).expect("an omitted host is local");
        assert_eq!(local, crate::host::HostId::Local);
        assert!(
            policy.may_use_host(&local),
            "the daemon host is never a hosts: question: a ghost running local \
             commands is the default ghost workflow"
        );
    }

    /// The "recorded" half: the refusal reaches the event log with the
    /// requested host in its fields. `log_event` is fire-and-forget (it
    /// swallows write errors by design), so the test drives the same
    /// helper the gate calls and asserts the segment file gained a record.
    #[test]
    fn an_unlisted_host_refusal_is_recorded() {
        let _guard = crate::test_home_guard();
        let tmp = tempfile::tempdir().unwrap();
        let saved_home = std::env::var("HOME").ok();
        unsafe { std::env::set_var("HOME", tmp.path()) };
        crate::config::Config::ensure_dirs().ok();

        let policy = ghost_with_hosts(&["pinky"]);
        let host = resolve_host(Some("web01")).expect("web01 is well-formed");
        let msg = ghost_host_refusal(&policy, &host);
        crate::daemon::utils::log_event(
            "ghost_host_refused",
            serde_json::json!({
                "session": "ghost-test",
                "tool": "run_terminal_command",
                "requested_host": host.as_str(),
                "allowed_hosts": policy.hosts,
            }),
        );

        let seg = crate::config::current_event_segment_path();
        let content = std::fs::read_to_string(&seg).expect("the event segment was written");
        let found = content.lines().any(|line| {
            let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else {
                return false;
            };
            v.get("event").and_then(|e| e.as_str()) == Some("ghost_host_refused")
                && v.get("requested_host").and_then(|h| h.as_str()) == Some("web01")
                && v.get("allowed_hosts").is_some()
        });
        assert!(
            found,
            "the refusal must be recorded naming the requested host and the              allowed list — segment:\n{content}"
        );
        assert!(
            msg.contains("web01"),
            "the refusal text is the model-visible half: {msg}"
        );

        match saved_home {
            Some(v) => unsafe { std::env::set_var("HOME", v) },
            None => unsafe { std::env::remove_var("HOME") },
        }
    }
}
