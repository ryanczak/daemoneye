//! Config sections: [skills].

use serde::{Deserialize, Serialize};

/// Agent-skills settings (`[skills]`).
/// Whether the model can load installed skills with `activate_skill`. Turning
/// it off leaves the installed skills on disk untouched.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SkillsConfig {
    /// Whether `activate_skill` may load an installed skill into a chat.
    /// Default: true.
    #[serde(default = "default_skills_enabled")]
    pub enabled: bool,
}

fn default_skills_enabled() -> bool {
    true
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            enabled: default_skills_enabled(),
        }
    }
}
