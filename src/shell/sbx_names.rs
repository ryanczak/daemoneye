//! Daemon-sandbox naming: the `de-*` prefixes, the sanitizing mint, the
//! predicates that tell a daemon-minted name from an operator's sandbox, and
//! the sbx built-in agents a sandbox shell can run as its workload.

/// Which daemon-owned sandbox a name refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxKind {
    Ghost,
    Chat,
    CloudGhost,
    Fit,
    Shell,
    Run,
    /// A factory step's, on this host.
    Factory,
    /// A factory step's, in the cloud.
    CloudFactory,
}

const GHOST_PREFIX: &str = "de-ghost-";
const CHAT_PREFIX: &str = "de-chat-";
const CLOUD_GHOST_PREFIX: &str = "de-cloud-";
const FIT_PREFIX: &str = "de-fit-";
const SHELL_PREFIX: &str = "de-shell-";
const RUN_PREFIX: &str = "de-run-";
const FACTORY_PREFIX: &str = "de-factory-";
/// Below `de-cloud-`, so every cloud rule holds for it.
const CLOUD_FACTORY_PREFIX: &str = "de-cloud-factory-";
/// sbx rejects names longer than 63 characters.
const MAX_NAME_LEN: usize = 63;

/// The daemon-internal name for a sandbox of `kind` for a run/chat with `id`.
/// ASCII letters are lower-cased, digits and `-` are kept, every other
/// character becomes `-`, an empty id becomes `x`, and the result is capped
/// at 63 bytes (pure ASCII after sanitizing, so byte truncation is safe).
pub fn sandbox_name(kind: SandboxKind, id: &str) -> String {
    let prefix = match kind {
        SandboxKind::Ghost => GHOST_PREFIX,
        SandboxKind::Chat => CHAT_PREFIX,
        SandboxKind::CloudGhost => CLOUD_GHOST_PREFIX,
        SandboxKind::Fit => FIT_PREFIX,
        SandboxKind::Shell => SHELL_PREFIX,
        SandboxKind::Run => RUN_PREFIX,
        SandboxKind::Factory => FACTORY_PREFIX,
        SandboxKind::CloudFactory => CLOUD_FACTORY_PREFIX,
    };
    let mut sanitized = String::with_capacity(id.len());
    for c in id.chars() {
        match c {
            'a'..='z' | '0'..='9' | '-' => sanitized.push(c),
            'A'..='Z' => sanitized.push(c.to_ascii_lowercase()),
            _ => sanitized.push('-'),
        }
    }
    if sanitized.is_empty() {
        sanitized.push('x');
    }
    let mut name = String::from(prefix);
    name.push_str(&sanitized);
    name.truncate(MAX_NAME_LEN);
    name
}

/// True only for names the daemon itself minted via `sandbox_name`. A sweep
/// deletes whatever this matches, so it must never match an operator's
/// sandbox: no prefix, no substring, no case-insensitive or truncated hit.
pub fn is_daemon_sandbox(name: &str) -> bool {
    name.starts_with(GHOST_PREFIX)
        || name.starts_with(CHAT_PREFIX)
        || name.starts_with(CLOUD_GHOST_PREFIX)
        || name.starts_with(FIT_PREFIX)
        || name.starts_with(SHELL_PREFIX)
        || name.starts_with(RUN_PREFIX)
        || name.starts_with(FACTORY_PREFIX)
}

/// The kept sandbox's name for a profile: `de-shell-keep-<profile>`. The
/// profile name is sanitized the same way any shell id is, but the
/// `profile_template_problems` keep-check refuses names that would not
/// round-trip, so a passing profile maps to itself.
pub fn kept_sandbox_name(profile: &str) -> String {
    sandbox_name(SandboxKind::Shell, &format!("keep-{profile}"))
}

/// True only for `de-fit-*` names — a daemon-minted trial sandbox. False
/// for `de-fitx` (no dash), `de-ghost-r1` and any embedded `de-fit-`.
pub fn is_fit_sandbox(name: &str) -> bool {
    name.starts_with(FIT_PREFIX)
}

/// True only for `de-cloud-*` names — a daemon-minted cloud sandbox. False
/// for `de-cloudx` (no dash), `cloud-x` and any embedded `de-cloud-`.
pub fn is_cloud_sandbox(name: &str) -> bool {
    name.starts_with(CLOUD_GHOST_PREFIX)
}

/// True only for `de-shell-*` names — a daemon-minted sandbox shell. False
/// for `de-shellx` (no dash), `de-chat-x` and any embedded `de-shell-`.
pub fn is_shell_sandbox(name: &str) -> bool {
    name.starts_with(SHELL_PREFIX)
}

/// True only for `de-chat-*` names — a chat session's own sandbox. False
/// for `de-chatx` (no dash), `de-shell-x` and any embedded `de-chat-`.
pub fn is_chat_sandbox(name: &str) -> bool {
    name.starts_with(CHAT_PREFIX)
}

/// True only for `de-run-*` names — a daemon-minted sandbox run. False for
/// `de-runx` (no dash), `de-shell-x` and any embedded `de-run-`.
pub fn is_run_sandbox(name: &str) -> bool {
    name.starts_with(RUN_PREFIX)
}

/// True only for a factory step's sandbox, local (`de-factory-*`) or cloud
/// (`de-cloud-factory-*`).
pub fn is_factory_sandbox(name: &str) -> bool {
    name.starts_with(FACTORY_PREFIX) || name.starts_with(CLOUD_FACTORY_PREFIX)
}

/// True only for `de-shell-keep-*` names — the long-lived sandbox of a
/// profile with `keep = true`. False for `de-shell-keepx` (no dash after
/// keep), `de-shell-0123456789ab` and any embedded `de-shell-keep-`.
pub fn is_kept_sandbox(name: &str) -> bool {
    name.starts_with(&format!("{SHELL_PREFIX}keep-"))
}

/// The agents sbx itself knows how to launch, as sbx v0.56.0's
/// `sbx create --help` lists them. Any of these can be a sandbox shell's
/// workload; anything else is refused before a sandbox is created.
pub const BUILTIN_AGENTS: &[&str] = &[
    "claude",
    "codex",
    "copilot",
    "cursor",
    "devin",
    "docker-agent",
    "droid",
    "kiro",
    "opencode",
    "shell",
];

/// True only for an exact sbx built-in agent name. No trimming, no
/// case-folding: `Claude` and `claude ` are not agents.
pub fn is_builtin_agent(name: &str) -> bool {
    BUILTIN_AGENTS.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shell_sandbox_names_are_daemon_names() {
        let name = sandbox_name(SandboxKind::Shell, "abc");
        assert_eq!(name, "de-shell-abc", "Shell maps to the de-shell- prefix");
        assert!(is_daemon_sandbox(&name), "de-shell-* is a daemon name");
        assert!(is_shell_sandbox(&name), "de-shell-* is a shell sandbox");
        assert!(
            !is_shell_sandbox("de-shellx"),
            "de-shellx has no dash after shell"
        );
        assert!(
            !is_shell_sandbox("de-chat-x"),
            "de-chat-x is a chat sandbox"
        );
        assert!(
            !is_shell_sandbox("x-de-shell-y"),
            "de-shell- only matches as a prefix"
        );
    }

    #[test]
    fn run_sandbox_names_are_de_run_and_twelve_hex() {
        let name = sandbox_name(SandboxKind::Run, "0123456789ab");
        assert_eq!(name, "de-run-0123456789ab", "Run maps to de-run-");
        assert!(is_daemon_sandbox(&name), "de-run-* is a daemon name");
        assert!(is_run_sandbox(&name), "de-run-* is a run sandbox");
        assert!(
            !is_run_sandbox("de-shell-0123456789ab"),
            "de-shell-* is not a run sandbox"
        );
    }

    #[test]
    fn factory_names_are_daemon_names() {
        let local = sandbox_name(SandboxKind::Factory, "r1");
        let cloud = sandbox_name(SandboxKind::CloudFactory, "r1");
        assert_eq!(local, "de-factory-r1");
        assert_eq!(cloud, "de-cloud-factory-r1");
        for name in [&local, &cloud] {
            assert!(
                is_daemon_sandbox(name) && is_factory_sandbox(name),
                "{name}"
            );
        }
        assert!(is_cloud_sandbox(&cloud) && !is_cloud_sandbox(&local));
        for other in ["de-factoryx", "de-cloud-x", "x-de-factory-y"] {
            assert!(!is_factory_sandbox(other), "{other}");
        }
    }

    #[test]
    fn kept_names_are_shell_sandboxes() {
        assert_eq!(kept_sandbox_name("web"), "de-shell-keep-web");
        let name = kept_sandbox_name("web");
        assert!(is_kept_sandbox(&name), "de-shell-keep-web is kept");
        assert!(is_shell_sandbox(&name), "a kept name is a shell sandbox");
        assert!(is_daemon_sandbox(&name), "a kept name is a daemon name");
        assert!(
            !is_kept_sandbox("de-shell-0123456789ab"),
            "a random shell name is 12 hex characters, never keep-"
        );
        assert!(
            !is_kept_sandbox("de-shell-keepx"),
            "keepx has no dash after keep"
        );
    }

    #[test]
    fn builtin_agents_match_exactly() {
        assert!(is_builtin_agent("claude"), "claude is built in");
        assert!(is_builtin_agent("docker-agent"), "docker-agent is built in");
        assert!(
            !is_builtin_agent("Claude"),
            "agent names are case-sensitive"
        );
        assert!(!is_builtin_agent("claude "), "agent names are not trimmed");
        assert!(!is_builtin_agent("docker"), "docker is not docker-agent");
        assert!(!is_builtin_agent(""), "the empty name is not an agent");
    }
}
