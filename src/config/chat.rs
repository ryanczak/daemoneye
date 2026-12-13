//! Config section: [chat].

use serde::{Deserialize, Serialize};

use super::GlyphDialect;

/// Chat-surface configuration (`[chat]` in config.toml).
///
/// The status bar's glyph dialect. When the locale (`LANG`, `LC_ALL`,
/// `LC_CTYPE`) is not UTF-8 the bar speaks `ascii` whatever `glyphs` says.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct ChatConfig {
    /// The status bar's glyph dialect: `emoji`, `symbols` or `ascii`. Any
    /// other value is a load error naming the three. Default: `emoji`. When
    /// the locale is not UTF-8 the bar speaks ASCII whatever this says.
    #[serde(default)]
    pub glyphs: GlyphDialect,
    /// How many consecutive automatic turns (woken by a background
    /// task's completion notice) run without a typed turn: `5` by
    /// default, `0` turns auto-turns off entirely. When the cap stops a
    /// wake the chat gets one pause notice; typing any message resets
    /// the count.
    #[serde(default = "default_max_auto_turns")]
    #[schemars(extend("x-reload" = "live"))]
    pub max_auto_turns: u32,
}

fn default_max_auto_turns() -> u32 {
    5
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            glyphs: GlyphDialect::default(),
            max_auto_turns: default_max_auto_turns(),
        }
    }
}

impl ChatConfig {
    /// The configured dialect.
    pub fn glyph_set(&self) -> &'static super::glyphs::GlyphSet {
        super::glyphs::glyph_set_for(self.glyphs)
    }
}
