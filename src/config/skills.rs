//! Config sections: [skills].

use serde::{Deserialize, Serialize};

use super::ByteSize;

/// Agent-skills settings (`[skills]`).
/// How the model sees and loads the installed agent skills: the
/// `## Available Skills` block in the chat prompt and `activate_skill`.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SkillsConfig {
    /// Whether `activate_skill` may load an installed skill into a chat.
    /// Default: true.
    #[serde(default = "default_skills_enabled")]
    pub enabled: bool,
    /// The byte budget the `## Available Skills` block in the chat prompt
    /// must fit: descriptions are shortened first, then skills are dropped
    /// with a `(+N more — list_skills)` line. Default: `"4KiB"`.
    #[serde(default = "default_catalog_bytes")]
    pub catalog_bytes: ByteSize,
    /// The largest download `skill install` from an archive or `SKILL.md`
    /// URL takes: the streamed body is refused as soon as it passes this,
    /// whatever a `Content-Length` header claims. Default: `"10MiB"`.
    #[serde(default = "default_max_download_bytes")]
    pub max_download_bytes: ByteSize,
}

fn default_skills_enabled() -> bool {
    true
}

fn default_catalog_bytes() -> ByteSize {
    ByteSize::from_bytes(4 * 1024)
}

fn default_max_download_bytes() -> ByteSize {
    ByteSize::from_bytes(10 * 1024 * 1024)
}

impl Default for SkillsConfig {
    fn default() -> Self {
        Self {
            enabled: default_skills_enabled(),
            catalog_bytes: default_catalog_bytes(),
            max_download_bytes: default_max_download_bytes(),
        }
    }
}
