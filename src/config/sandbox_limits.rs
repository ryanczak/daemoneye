//! The `[sandbox.profile.<name>]` limit keys — `memory` and `cpus` —
//! checked lexically before any `sbx` call, the way `sandbox_template`
//! checks the lifecycle keys. Each problem is one message plus its
//! severity; the caller decides what to do with it. Pure.

use crate::config::ByteSize;
use crate::config::diagnostic::Severity;
use serde::{Deserialize, Serialize};

/// The sandbox memory budget (`[sandbox] max_memory`, M52 09f4): the total
/// memory the daemon's running local sandboxes may hold. `"auto"` — the
/// default — is half the host's RAM (`/proc/meminfo`'s `MemTotal`); a size
/// such as `"8GiB"` pins it. Anything else is a load error naming both
/// forms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaxMemory {
    /// Half the host's RAM, read at each create.
    #[default]
    Auto,
    /// A fixed budget, in bytes.
    Sized(u64),
}

impl<'de> Deserialize<'de> for MaxMemory {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const EXPECTING: &str = "expected \"auto\" or a size such as \"8GiB\"";
        struct Visitor;
        impl<'de> serde::de::Visitor<'_> for Visitor {
            type Value = MaxMemory;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(EXPECTING)
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
                if text == "auto" {
                    return Ok(MaxMemory::Auto);
                }
                text.parse::<ByteSize>()
                    .map(|size| MaxMemory::Sized(size.get()))
                    .map_err(|_| E::custom(format!("`{text}`: {EXPECTING}")))
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

impl Serialize for MaxMemory {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            MaxMemory::Auto => serializer.serialize_str("auto"),
            MaxMemory::Sized(bytes) => {
                serializer.serialize_str(&ByteSize::from_bytes(*bytes).to_string())
            }
        }
    }
}

impl schemars::JsonSchema for MaxMemory {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "MaxMemory".into()
    }
    fn json_schema(_generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "The total memory the daemon's running local sandboxes \
                            may hold: \"auto\" (half the host's RAM) or a size \
                            such as \"8GiB\"",
            "type": "string",
            "pattern": "^(auto|[0-9]+(B|KiB|MiB|GiB|TiB))$"
        })
    }
}

/// Sandbox resource ceilings (`[sandbox.limits]`), read by `sbx create`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SandboxLimits {
    /// Memory ceiling, a size such as `"1GiB"` or `"512MiB"` (a whole number
    /// of MiB); rendered into sbx's `--memory` form (`1g`, `512m`) at create.
    /// Default: "1GiB".
    #[serde(default = "default_sandbox_limits_memory")]
    pub memory: ByteSize,
    /// CPU quota (`--cpus`). Default: 2.0.
    #[serde(default = "default_sandbox_limits_cpus")]
    pub cpus: f64,
}

fn default_sandbox_limits_memory() -> ByteSize {
    ByteSize::from_bytes(1024 * 1024 * 1024)
}

fn default_sandbox_limits_cpus() -> f64 {
    2.0
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            memory: default_sandbox_limits_memory(),
            cpus: default_sandbox_limits_cpus(),
        }
    }
}

/// One profile's limit problems, as `(key, message, severity)` triples in
/// `memory`, `cpus` order. Both are Errors: a bad value would fail the
/// create, and a cloud sandbox takes its size from `cloud.size` (`--type`),
/// not from these. Pure.
pub fn profile_limit_problems(
    name: &str,
    profile: &crate::config::SandboxProfile,
) -> Vec<(String, String, Severity)> {
    let mut out = Vec::new();
    let cloud = profile.cloud.is_some();
    if let Some(memory) = &profile.memory {
        if cloud {
            out.push((
                "memory".to_string(),
                format!(
                    "[sandbox] profile.{name} memory: a cloud sandbox's size comes from \
                     cloud.size (--type), not from memory"
                ),
                Severity::Error,
            ));
        } else if memory.get() == 0 || !memory.get().is_multiple_of(1024 * 1024) {
            out.push((
                "memory".to_string(),
                format!(
                    "[sandbox] profile.{name} memory must be a whole number of MiB, \
                     at least 1MiB — got {memory}"
                ),
                Severity::Error,
            ));
        }
    }
    if let Some(cpus) = &profile.cpus {
        if cloud {
            out.push((
                "cpus".to_string(),
                format!(
                    "[sandbox] profile.{name} cpus: a cloud sandbox's size comes from \
                     cloud.size (--type), not from cpus"
                ),
                Severity::Error,
            ));
        } else if !cpus.is_finite() || *cpus <= 0.0 {
            out.push((
                "cpus".to_string(),
                format!("[sandbox] profile.{name} cpus must be a number above 0 — got {cpus}"),
                Severity::Error,
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SandboxProfile;

    fn triples(problems: Vec<(&str, String, Severity)>) -> Vec<(String, String, Severity)> {
        problems
            .into_iter()
            .map(|(k, m, s)| (k.to_string(), m, s))
            .collect()
    }

    #[test]
    fn profile_limits_are_checked() {
        let bad_memory = SandboxProfile {
            memory: Some("1000B".parse().expect("1000B parses")),
            ..Default::default()
        };
        assert_eq!(
            profile_limit_problems("build", &bad_memory),
            triples(vec![(
                "memory",
                "[sandbox] profile.build memory must be a whole number of MiB, \
                 at least 1MiB — got 1000B"
                    .to_string(),
                Severity::Error,
            )]),
            "memory that is not a whole number of MiB is an Error"
        );

        for (cpus, shown) in [(0.0, "0"), (-1.0, "-1")] {
            let bad_cpus = SandboxProfile {
                cpus: Some(cpus),
                ..Default::default()
            };
            assert_eq!(
                profile_limit_problems("build", &bad_cpus),
                triples(vec![(
                    "cpus",
                    format!("[sandbox] profile.build cpus must be a number above 0 — got {shown}")
                        .to_string(),
                    Severity::Error,
                )]),
                "cpus {cpus} is an Error"
            );
        }

        let cloud = SandboxProfile {
            cloud: Some(Default::default()),
            memory: Some("4GiB".parse().expect("4GiB parses")),
            ..Default::default()
        };
        assert_eq!(
            profile_limit_problems("build", &cloud),
            triples(vec![(
                "memory",
                "[sandbox] profile.build memory: a cloud sandbox's size comes from \
                 cloud.size (--type), not from memory"
                    .to_string(),
                Severity::Error,
            )]),
            "memory on a cloud profile is an Error naming cloud.size"
        );
        let cloud_cpus = SandboxProfile {
            cloud: Some(Default::default()),
            cpus: Some(4.0),
            ..Default::default()
        };
        assert_eq!(
            profile_limit_problems("build", &cloud_cpus),
            triples(vec![(
                "cpus",
                "[sandbox] profile.build cpus: a cloud sandbox's size comes from \
                 cloud.size (--type), not from cpus"
                    .to_string(),
                Severity::Error,
            )]),
            "cpus on a cloud profile is an Error naming cloud.size"
        );

        let valid = SandboxProfile {
            memory: Some("512MiB".parse().expect("512MiB parses")),
            cpus: Some(1.5),
            ..Default::default()
        };
        assert_eq!(
            profile_limit_problems("build", &valid),
            vec![],
            "a whole-MiB memory and a positive cpus pass"
        );
        assert_eq!(
            profile_limit_problems("build", &SandboxProfile::default()),
            vec![],
            "a profile with neither key passes"
        );
    }
}
