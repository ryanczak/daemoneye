//! The chat sandbox's config (M52 09f3): `[sandbox] chat` and
//! `chat_profile`'s defaults, the built-in `chat` profile, and the
//! profile lookup that falls back to it. A child of `config`, beside
//! `sandbox.rs`, which holds the keys themselves.

use super::{ProxyRules, SandboxConfig, SandboxNetwork, SandboxProfile};

pub(crate) fn default_chat() -> bool {
    true
}

pub(crate) fn default_chat_profile() -> String {
    BUILTIN_CHAT_PROFILE.to_string()
}

/// The profile name whose absence from `[sandbox.profile]` means the
/// built-in chat profile ([`builtin_chat_profile`]).
pub const BUILTIN_CHAT_PROFILE: &str = "chat";

/// The built-in chat profile's allow list, in order — the hosts a chat
/// sandbox reaches through the operator's proxy by default.
pub const BUILTIN_CHAT_ALLOW: &[&str] = &[
    "deb.debian.org",
    "dhi.io",
    "github.com",
    "**.github.com",
    "**.githubusercontent.com",
];

/// The built-in chat profile: the default profile with `network = "proxy"`
/// and the built-in allow list ([`BUILTIN_CHAT_ALLOW`]), so a chat sandbox
/// reaches the network the operator's global sbx policy allows (a
/// `git pull`, a package install).
pub fn builtin_chat_profile() -> SandboxProfile {
    SandboxProfile {
        network: SandboxNetwork::Proxy(ProxyRules {
            allow: BUILTIN_CHAT_ALLOW.iter().map(|s| s.to_string()).collect(),
            deny: Vec::new(),
        }),
        ..Default::default()
    }
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            limits: Default::default(),
            profile: Default::default(),
            script_profile: None,
            chat: default_chat(),
            chat_profile: default_chat_profile(),
            max_memory: Default::default(),
        }
    }
}

impl SandboxConfig {
    /// The profile `name` names: the defined one, else the built-in
    /// one for [`BUILTIN_CHAT_PROFILE`] and
    /// [`BUILTIN_FACTORY_PROFILE`](super::BUILTIN_FACTORY_PROFILE), else the default profile.
    pub fn profile_or_default(&self, name: Option<&str>) -> SandboxProfile {
        match name.and_then(|n| self.profile.get(n)) {
            Some(profile) => profile.clone(),
            None if name == Some(BUILTIN_CHAT_PROFILE) => builtin_chat_profile(),
            None if name == Some(super::BUILTIN_FACTORY_PROFILE) => {
                super::builtin_factory_profile()
            }
            None => SandboxProfile::default(),
        }
    }

    /// `chat_profile`'s warnings: a cloud profile (an error — chat
    /// sandboxes are always local) or a name no profile defines (the
    /// built-in applies). The built-in name needs no definition.
    pub(super) fn chat_profile_warnings(&self) -> Vec<String> {
        let chat = &self.chat_profile;
        match self.profile.get(chat) {
            Some(p) if p.cloud.is_some() => vec![format!(
                "[sandbox] chat_profile = {chat:?} is a cloud profile — chat sandboxes are \
                 always local"
            )],
            None if chat != BUILTIN_CHAT_PROFILE => vec![format!(
                "[sandbox] chat_profile = {chat:?} names no [sandbox.profile.{chat}] — \
                 chat sandboxes use the built-in chat profile"
            )],
            _ => Vec::new(),
        }
    }
}
