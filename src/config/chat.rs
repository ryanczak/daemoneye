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
    /// The key that detaches from an attached shell (`/attach`, `/shell`,
    /// `/sandbox`): `ctrl-]`, `ctrl-\`, `ctrl-^`, `ctrl-_` or `ctrl-d`.
    /// Default: `ctrl-]`. With `ctrl-d` a lone press detaches and two
    /// presses send EOF; any other key detaches at once and `Ctrl-d` is
    /// an ordinary byte.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    pub attach_detach_key: DetachKey,
}

fn default_max_auto_turns() -> u32 {
    5
}

impl Default for ChatConfig {
    fn default() -> Self {
        Self {
            glyphs: GlyphDialect::default(),
            max_auto_turns: default_max_auto_turns(),
            attach_detach_key: DetachKey::default(),
        }
    }
}

/// The key that detaches from an attached shell. `ctrl-d` keeps today's
/// two-press rule (a lone press detaches, two send EOF); any other key
/// detaches at once, and `Ctrl-d` is an ordinary byte.
#[derive(
    Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq, Eq, Default,
)]
pub enum DetachKey {
    #[serde(rename = "ctrl-]")]
    #[default]
    CtrlBracket,
    #[serde(rename = "ctrl-\\")]
    CtrlBackslash,
    #[serde(rename = "ctrl-^")]
    CtrlCaret,
    #[serde(rename = "ctrl-_")]
    CtrlUnderscore,
    #[serde(rename = "ctrl-d")]
    CtrlD,
}

impl DetachKey {
    pub fn byte(self) -> u8 {
        match self {
            DetachKey::CtrlBracket => 0x1d,
            DetachKey::CtrlBackslash => 0x1c,
            DetachKey::CtrlCaret => 0x1e,
            DetachKey::CtrlUnderscore => 0x1f,
            DetachKey::CtrlD => 0x04,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            DetachKey::CtrlBracket => "ctrl-]",
            DetachKey::CtrlBackslash => "ctrl-\\",
            DetachKey::CtrlCaret => "ctrl-^",
            DetachKey::CtrlUnderscore => "ctrl-_",
            DetachKey::CtrlD => "ctrl-d",
        }
    }
}

impl ChatConfig {
    /// The configured dialect.
    pub fn glyph_set(&self) -> &'static super::glyphs::GlyphSet {
        super::glyphs::glyph_set_for(self.glyphs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_detach_key_is_ctrl_bracket() {
        assert_eq!(
            ChatConfig::default().attach_detach_key,
            DetachKey::CtrlBracket,
            "the default detach key is ctrl-]"
        );
        let cfg: ChatConfig =
            toml::from_str("attach_detach_key = \"ctrl-d\"\n").expect("ctrl-d parses");
        assert_eq!(cfg.attach_detach_key, DetachKey::CtrlD, "\"ctrl-d\" parses");
    }

    #[test]
    fn an_unknown_detach_key_is_a_load_error() {
        let err = toml::from_str::<ChatConfig>("attach_detach_key = \"ctrl-x\"\n")
            .expect_err("\"ctrl-x\" must not load");
        let message = err.to_string();
        for name in ["ctrl-]", "ctrl-\\", "ctrl-^", "ctrl-_", "ctrl-d"] {
            assert!(
                message.contains(name),
                "the error names {name}, got: {message}"
            );
        }
    }
}
