//! The sandbox-shell prompt's plain-language lines (M50 phase 03a): what
//! opening a shell in a profile's sandbox would let the shell reach — the
//! workload, mixins, network, mounts and secret names — one line each, then
//! the fixed teardown line. Pure: no file system, and never a secret value
//! or a secret's `source`.

use super::fit_grants::{mount_lines, network_lines};
use super::sandbox::SandboxProfile;

/// The panel's lines for opening a shell in `profile_name`'s sandbox, in
/// order: `profile:`, the workload, one `mixin:` each, the network, one
/// `mount:` each, one `secret <name>` each (no colon: the masker
/// redacts `secret: <word>`), then the fixed teardown line. With
/// `agent`, the workload is that sbx built-in agent; otherwise the
/// profile's kit. Never reads a secret's `source`, so a source can never
/// appear.
pub fn sandbox_shell_lines(
    profile_name: &str,
    profile: &SandboxProfile,
    agent: Option<&str>,
) -> Vec<String> {
    let mut lines = vec![format!("profile: {profile_name}")];
    match agent {
        Some(agent) => lines.push(format!("workload: {agent} (an sbx built-in agent)")),
        None => lines.push(format!("workload: {}", profile.kit)),
    }
    for mixin in &profile.mixins {
        lines.push(format!("mixin: {mixin}"));
    }
    network_lines(&profile.network, &mut lines);
    mount_lines(&profile.mounts, &mut lines);
    for secret in &profile.secrets {
        if let Some(service) = &secret.service {
            lines.push(format!("secret {service} (an sbx service secret)"));
        } else if let Some(env) = &secret.env {
            lines.push(format!("secret {env} (a custom sbx secret)"));
        }
    }
    match profile.keep {
        true => lines.push(
            "the sandbox is kept: it is stopped when the shell closes and reused \
             by the next shell of this profile"
                .to_string(),
        ),
        false => lines.push("the sandbox is removed when the shell closes".to_string()),
    }
    lines
}

/// The panel's lines for running one command in `profile_name`'s sandbox
/// (M50 phase 04b): the same grants, with the fixed teardown line swapped
/// for the run's — the sandbox does not outlive the command.
pub fn sandbox_run_lines(profile_name: &str, profile: &SandboxProfile) -> Vec<String> {
    let mut lines = sandbox_shell_lines(profile_name, profile, None);
    let last = lines.len() - 1;
    lines[last] = "the sandbox is removed when the command ends".to_string();
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::sandbox::SandboxNetwork;
    use crate::config::sandbox::{SandboxSecret, SecretSource};
    use crate::config::sandbox_mount::SandboxMount;

    fn mount(host: &str, path: &str, writable: bool) -> SandboxMount {
        SandboxMount {
            host: host.to_string(),
            path: path.to_string(),
            writable,
        }
    }

    #[test]
    fn sandbox_shell_lines_name_every_grant_in_order() {
        let profile = SandboxProfile {
            kit: "k".to_string(),
            mixins: vec!["m".to_string()],
            network: SandboxNetwork::Proxy(crate::config::sandbox::ProxyRules {
                allow: Vec::new(),
                deny: vec!["internal.corp".to_string()],
            }),
            secrets: vec![
                SandboxSecret {
                    service: Some("github".to_string()),
                    host: Vec::new(),
                    env: None,
                    header: Vec::new(),
                    source: SecretSource::FromEnv("GH_TOKEN".to_string()),
                },
                SandboxSecret {
                    service: None,
                    host: Vec::new(),
                    env: Some("API_TOKEN".to_string()),
                    header: Vec::new(),
                    source: SecretSource::FromEnv("SHOULD_NOT_SHOW".to_string()),
                },
            ],
            mounts: vec![mount("/srv/data", "/data", false)],
            ..Default::default()
        };
        let lines = sandbox_shell_lines("p", &profile, None);
        assert_eq!(
            lines,
            vec![
                "profile: p".to_string(),
                "workload: k".to_string(),
                "mixin: m".to_string(),
                "network: through the sbx proxy".to_string(),
                "host denied: internal.corp".to_string(),
                "mount: /srv/data at /data, read-only".to_string(),
                "secret github (an sbx service secret)".to_string(),
                "secret API_TOKEN (a custom sbx secret)".to_string(),
                "the sandbox is removed when the shell closes".to_string(),
            ]
        );

        let with_agent = sandbox_shell_lines("p", &profile, Some("claude"));
        let mut expected = lines.clone();
        expected[1] = "workload: claude (an sbx built-in agent)".to_string();
        assert_eq!(with_agent, expected);
        assert!(
            !lines
                .iter()
                .chain(with_agent.iter())
                .any(|l| l.contains("SHOULD_NOT_SHOW")),
            "a secret's source never appears: {lines:?}"
        );
    }

    /// The panel's lines go out through `mask_sensitive`; a secret line must
    /// reach the user naming the secret, not `<REDACTED>` (`secret: <word>`
    /// is a masked assignment form).
    #[test]
    fn a_sandbox_secret_line_survives_masking() {
        crate::ai::filter::init_masking(&[]);
        for line in [
            "secret github (an sbx service secret)",
            "secret API_TOKEN (a custom sbx secret)",
        ] {
            assert_eq!(
                crate::ai::filter::mask_sensitive(line),
                line,
                "the panel names the secret, not <REDACTED>"
            );
        }
    }

    #[test]
    fn sandbox_shell_lines_say_none_for_a_mountless_offline_profile() {
        let profile = SandboxProfile::default();
        assert_eq!(
            sandbox_shell_lines("default", &profile, None),
            vec![
                "profile: default".to_string(),
                "workload: shell".to_string(),
                "network: none (no host is reachable)".to_string(),
                "the sandbox is removed when the shell closes".to_string(),
            ]
        );
    }

    /// A kept profile's panel says the sandbox is stopped and reused, not
    /// removed (M50 13c F2).
    #[test]
    fn sandbox_run_lines_end_with_the_command_line() {
        let profile = SandboxProfile::default();
        assert_eq!(
            sandbox_run_lines("default", &profile),
            vec![
                "profile: default".to_string(),
                "workload: shell".to_string(),
                "network: none (no host is reachable)".to_string(),
                "the sandbox is removed when the command ends".to_string(),
            ]
        );
    }

    #[test]
    fn a_kept_profile_says_the_sandbox_is_kept() {
        let profile = SandboxProfile {
            keep: true,
            ..Default::default()
        };
        let lines = sandbox_shell_lines("kept", &profile, None);
        assert_eq!(
            lines.last().map(String::as_str),
            Some(
                "the sandbox is kept: it is stopped when the shell closes and \
                 reused by the next shell of this profile"
            ),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|l| l.contains("removed")), "{lines:?}");
    }

    /// `run_sandbox` never keeps its `de-run-*` sandbox, even for a `keep`
    /// profile (M50 13c F2).
    #[test]
    fn a_kept_profiles_run_lines_still_say_removed() {
        let profile = SandboxProfile {
            keep: true,
            ..Default::default()
        };
        let lines = sandbox_run_lines("de-run-x", &profile);
        assert_eq!(
            lines.last().map(String::as_str),
            Some("the sandbox is removed when the command ends"),
            "{lines:?}"
        );
    }
}
