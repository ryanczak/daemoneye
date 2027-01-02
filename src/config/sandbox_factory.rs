//! The factory sandbox's config (M54 05b3): the built-in `factory` profile
//! and the lookup that falls back to it. A child of `config`, beside
//! `sandbox_chat.rs`.

use super::{ByteSize, FACTORY_KIT, ProxyRules, SandboxConfig, SandboxNetwork, SandboxProfile};

/// The profile name whose absence from `[sandbox.profile]` means the
/// built-in factory profile ([`builtin_factory_profile`]).
pub const BUILTIN_FACTORY_PROFILE: &str = "factory";

/// Its memory. DaemonEye's own tests need 5.9 GiB to compile, and the
/// sandbox has no swap: with 4 GiB the compiler is killed.
const MEMORY: u64 = 8 << 30;

/// Its CPUs, for a host with `all`: half of them, since two sandboxes can be
/// at work, and from 2 to 8. Each can have a compiler running, and [`MEMORY`]
/// has to do for them all.
fn cpus(all: usize) -> f64 {
    (all / 2).clamp(2, 8) as f64
}

/// The built-in factory profile: the kit `daemoneye-factory`, which brings
/// Rust and allows the package registries, and more memory and CPUs than
/// `[sandbox.limits]` gives.
pub fn builtin_factory_profile() -> SandboxProfile {
    let all = std::thread::available_parallelism().map_or(2, |n| n.get());
    SandboxProfile {
        network: SandboxNetwork::Proxy(ProxyRules::default()),
        mixins: vec![FACTORY_KIT.to_string()],
        memory: Some(ByteSize::from_bytes(MEMORY)),
        cpus: Some(cpus(all)),
        ..Default::default()
    }
}

impl SandboxConfig {
    /// The profile `name` for a factory's sandbox: the defined one, or the
    /// built-in one. `None` when there is neither. Only a factory's: a script
    /// or a ghost that names an undefined profile gets no network.
    pub fn factory_profile(&self, name: &str) -> Option<SandboxProfile> {
        let defined = self.profile.get(name).cloned();
        defined.or_else(|| (name == BUILTIN_FACTORY_PROFILE).then(builtin_factory_profile))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_defined_factory_profile_stands_for_the_built_in_one() {
        let mut config = SandboxConfig::default();
        let built_in = config.factory_profile("factory").expect("built in");
        assert_eq!(built_in.mixins, [FACTORY_KIT]);
        assert_eq!(built_in.memory, Some(ByteSize::from_bytes(MEMORY)));
        assert!(built_in.cpus.is_some_and(|cpus| cpus >= 2.0));
        assert_eq!([1, 6, 16, 64].map(cpus), [2.0, 3.0, 8.0, 8.0]);
        assert!(config.factory_profile("other").is_none());

        let own = SandboxProfile::default();
        config.profile.insert("factory".into(), own);
        let own = config.factory_profile("factory").expect("defined");
        assert!(own.mixins.is_empty() && own.memory.is_none());
    }
}
