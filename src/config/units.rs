//! `ConfigDuration` and `ByteSize`: a config duration or size is a string
//! with a unit — `"90s"`, `"10m"`, `"1h30m"`, `"7d"`, `"5MiB"` — parsed into
//! one typed value (M46 § 3.1, "Units are types"). Hand-written parser, no
//! new dependency.

use std::time::Duration;

/// A duration parsed from a config string such as `"10m"` or `"1h30m"`.
/// Holds a [`std::time::Duration`]; [`ConfigDuration::get`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfigDuration(Duration);

impl ConfigDuration {
    /// The `std::time::Duration` this value holds.
    pub fn get(&self) -> Duration {
        self.0
    }

    /// Build one from a number of seconds — for defaults and tests.
    pub fn from_secs(secs: u64) -> Self {
        ConfigDuration(Duration::from_secs(secs))
    }

    /// Render the duration in the `--ttl` shape sbx accepts: `<n>h<n>m<n>s`
    /// groups, zero groups left out, never a `d` — `"1d"` renders `"24h"`,
    /// `"90s"` renders `"1m30s"`.
    pub fn sbx_ttl(&self) -> String {
        let secs = self.0.as_secs();
        let hours = secs / 3600;
        let minutes = (secs % 3600) / 60;
        let seconds = secs % 60;
        let mut out = String::new();
        for (n, unit) in [(hours, "h"), (minutes, "m"), (seconds, "s")] {
            if n > 0 {
                out.push_str(&n.to_string());
                out.push_str(unit);
            }
        }
        if out.is_empty() {
            out.push_str("0s");
        }
        out
    }
}

impl Default for ConfigDuration {
    fn default() -> Self {
        ConfigDuration::from_secs(0)
    }
}

impl ConfigDuration {
    /// The canonical `Display` form: the fewest `<n><unit>` groups, largest
    /// unit first, zero groups left out, `0s` for zero.
    fn canonical(secs: u64) -> String {
        if secs == 0 {
            return "0s".to_string();
        }
        let days = secs / 86_400;
        let hours = (secs % 86_400) / 3600;
        let minutes = (secs % 3600) / 60;
        let seconds = secs % 60;
        let mut out = String::new();
        for (n, unit) in [(days, "d"), (hours, "h"), (minutes, "m"), (seconds, "s")] {
            if n > 0 {
                out.push_str(&n.to_string());
                out.push_str(unit);
            }
        }
        out
    }
}

impl std::fmt::Display for ConfigDuration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&Self::canonical(self.0.as_secs()))
    }
}

/// One parsed `<digits><unit>` group.
struct Group {
    value: u64,
    unit: char,
}

/// Parse `"1h30m"`-style text into `<digits><unit>` groups, rejecting spaces
/// and any unit outside `d`/`h`/`m`/`s`. An empty value or a group with no
/// digits is `None`.
fn groups(text: &str) -> Option<Vec<Group>> {
    if text.is_empty() {
        return None;
    }
    let mut out = Vec::new();
    let mut digits = String::new();
    for c in text.chars() {
        if c.is_ascii_digit() {
            digits.push(c);
        } else if matches!(c, 'd' | 'h' | 'm' | 's') {
            if digits.is_empty() {
                return None;
            }
            out.push(Group {
                value: digits.parse::<u64>().ok()?,
                unit: c,
            });
            digits.clear();
        } else {
            return None;
        }
    }
    if !digits.is_empty() {
        return None;
    }
    Some(out)
}

/// Seconds contributed by one group, saturated at `u64::MAX`.
fn group_secs(group: &Group) -> Option<u64> {
    let factor = match group.unit {
        'd' => 86_400,
        'h' => 3_600,
        'm' => 60,
        's' => 1,
        _ => return None,
    };
    group.value.checked_mul(factor)
}

impl std::str::FromStr for ConfigDuration {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            format!(
                "invalid duration `{text}`: expected a number and a unit, such as \
                 \"90s\", \"10m\", \"1h30m\" or \"7d\""
            )
        };
        let parsed = groups(text).ok_or_else(invalid)?;
        let mut seen = [false; 4];
        let mut total: u64 = 0;
        for group in &parsed {
            let index = match group.unit {
                'd' => 0,
                'h' => 1,
                'm' => 2,
                's' => 3,
                _ => return Err(invalid()),
            };
            // Each unit at most once, in d < h < m < s order: `30m1h` and
            // `1h1h` are refused as the same malformed shape.
            if seen[index] || seen[index..].iter().any(|later| *later) {
                return Err(invalid());
            }
            seen[index] = true;
            total = total
                .checked_add(group_secs(group).ok_or_else(invalid)?)
                .ok_or_else(invalid)?;
        }
        Ok(ConfigDuration::from_secs(total))
    }
}

impl serde::Serialize for ConfigDuration {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for ConfigDuration {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        const REFUSAL: &str = "a duration is a string with a unit, such as \"10m\"";
        impl serde::de::Visitor<'_> for Visitor {
            type Value = ConfigDuration;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(REFUSAL)
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
                text.parse::<ConfigDuration>().map_err(E::custom)
            }
            fn visit_i64<E: serde::de::Error>(self, _v: i64) -> Result<Self::Value, E> {
                Err(E::custom(REFUSAL))
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

/// A byte size parsed from a config string such as `"5MiB"` or `"1GiB"`.
/// Holds a `u64` byte count; [`ByteSize::get`] reads it. The units are
/// `B`, `KiB`, `MiB`, `GiB` and `TiB` (powers of 1024), case-sensitive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSize(u64);

impl ByteSize {
    /// The byte count this value holds.
    pub fn get(&self) -> u64 {
        self.0
    }

    /// Build one from a number of bytes — for defaults and tests.
    pub fn from_bytes(bytes: u64) -> Self {
        ByteSize(bytes)
    }

    /// The largest unit that divides the value exactly, in sbx-style
    /// `<digits><unit>` form: `5MiB`, `1536KiB`, `0B`.
    fn display_form(bytes: u64) -> String {
        if bytes == 0 {
            return "0B".to_string();
        }
        const UNITS: [(u64, &str); 4] = [
            (1024 * 1024 * 1024 * 1024, "TiB"),
            (1024 * 1024 * 1024, "GiB"),
            (1024 * 1024, "MiB"),
            (1024, "KiB"),
        ];
        for (factor, unit) in UNITS {
            if bytes.is_multiple_of(factor) {
                return format!("{}{unit}", bytes / factor);
            }
        }
        format!("{bytes}B")
    }
}

impl std::fmt::Display for ByteSize {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&Self::display_form(self.0))
    }
}

impl ByteSize {
    /// Render the size in sbx's `--memory` syntax: whole GiB → `"<n>g"`,
    /// otherwise whole MiB → `"<n>m"`. A size that is not a whole number of
    /// MiB, or is zero, is a config error (`SandboxConfig::warnings`) and
    /// never reaches sbx; this falls back to whole MiB.
    pub fn sbx_form(&self) -> String {
        let mib = self.0 / (1024 * 1024);
        if self.0.is_multiple_of(1024 * 1024 * 1024) {
            format!("{}g", self.0 / (1024 * 1024 * 1024))
        } else {
            format!("{mib}m")
        }
    }
}

impl std::str::FromStr for ByteSize {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        const REFUSAL: &str = "expected a number and a unit, such as \"512MiB\" or \"1GiB\"";
        let invalid = || format!("invalid size `{text}`: {REFUSAL}");
        let digits_end = text
            .find(|c: char| !c.is_ascii_digit())
            .unwrap_or(text.len());
        if digits_end == 0 || digits_end == text.len() {
            return Err(invalid());
        }
        let (digits, unit) = text.split_at(digits_end);
        let factor = match unit {
            "B" => 1,
            "KiB" => 1024,
            "MiB" => 1024 * 1024,
            "GiB" => 1024 * 1024 * 1024,
            "TiB" => 1024 * 1024 * 1024 * 1024,
            _ => return Err(invalid()),
        };
        let value = digits.parse::<u64>().map_err(|_| invalid())?;
        let bytes = value.checked_mul(factor).ok_or_else(invalid)?;
        Ok(ByteSize(bytes))
    }
}

impl serde::Serialize for ByteSize {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for ByteSize {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        const REFUSAL: &str = "a size is a string with a unit, such as \"5MiB\"";
        impl serde::de::Visitor<'_> for Visitor {
            type Value = ByteSize;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(REFUSAL)
            }
            fn visit_str<E: serde::de::Error>(self, text: &str) -> Result<Self::Value, E> {
                text.parse::<ByteSize>().map_err(E::custom)
            }
            fn visit_i64<E: serde::de::Error>(self, _v: i64) -> Result<Self::Value, E> {
                Err(E::custom(REFUSAL))
            }
        }
        deserializer.deserialize_str(Visitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;

    #[test]
    fn duration_parses_every_unit_and_combination() {
        for (text, secs) in [
            ("90s", 90),
            ("10m", 600),
            ("2h", 7200),
            ("7d", 604_800),
            ("1h30m", 5400),
            ("1d2h3m4s", 93_784),
            ("0s", 0),
        ] {
            let parsed: ConfigDuration = text.parse().unwrap_or_else(|e| {
                panic!("{text} parses: {e}");
            });
            assert_eq!(
                parsed.get(),
                Duration::from_secs(secs),
                "{text} is {secs} s"
            );
        }
    }

    #[test]
    fn duration_refuses_malformed_values() {
        for text in [
            "600",
            "",
            "10ms",
            "10M",
            "30m1h",
            "1h1h",
            "1 h",
            "-5s",
            "999999999999999999999d",
        ] {
            let err = text
                .parse::<ConfigDuration>()
                .expect_err(&format!("{text:?} is refused"));
            assert!(
                err.contains("invalid duration"),
                "the refusal of {text:?} says `invalid duration`: {err}"
            );
        }
    }

    #[test]
    fn duration_displays_canonically() {
        for (secs, text) in [
            (0, "0s"),
            (90, "1m30s"),
            (600, "10m"),
            (5400, "1h30m"),
            (2_592_000, "30d"),
        ] {
            let shown = ConfigDuration::from_secs(secs).to_string();
            assert_eq!(shown, text, "{secs} s displays as {text}");
            let round: ConfigDuration = shown.parse().expect("the display re-parses");
            assert_eq!(round.get(), Duration::from_secs(secs), "round trip");
        }
    }

    #[test]
    fn duration_in_toml_is_a_string_with_a_unit() {
        let text = "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n\
                    [shells]\nidle_reap = 600\n";
        let out = crate::config::check_config_text(std::path::Path::new("config.toml"), text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "exactly one Error: {:?}", out.diagnostics);
        assert_eq!(errors[0].path.to_string(), "shells.idle_reap");
        assert!(
            errors[0].message.contains("a duration is a string"),
            "the refusal says a duration is a string, got: {}",
            errors[0].message
        );

        let cfg: Config = toml::from_str("[shells]\nidle_reap = \"10m\"\n").expect("parses");
        assert_eq!(
            cfg.shells.idle_reap.get(),
            Duration::from_secs(600),
            "\"10m\" loads as 600 s"
        );
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn size_parses_every_unit() {
        for (text, bytes) in [
            ("0B", 0u64),
            ("512B", 512),
            ("4KiB", 4 * 1024),
            ("5MiB", 5 * 1024 * 1024),
            ("1GiB", 1024 * 1024 * 1024),
            ("2TiB", 2 * 1024u64 * 1024 * 1024 * 1024),
        ] {
            let parsed: ByteSize = text
                .parse()
                .unwrap_or_else(|e| panic!("{text:?} must parse: {e}"));
            assert_eq!(parsed.get(), bytes, "{text:?} is {bytes} bytes");
        }
    }

    #[test]
    fn size_refuses_malformed_values() {
        for text in [
            "5",
            "",
            "5MB",
            "5mib",
            "1g",
            "1.5GiB",
            "5 MiB",
            "-1B",
            "18446744073709551616B",
            "17179869184GiB",
        ] {
            let err = text
                .parse::<ByteSize>()
                .expect_err(&format!("{text:?} is refused"));
            assert!(
                err.contains("invalid size"),
                "the refusal of {text:?} says `invalid size`: {err}"
            );
        }
    }

    #[test]
    fn size_displays_with_the_largest_exact_unit() {
        for (bytes, text) in [
            (0u64, "0B"),
            (5 * 1024 * 1024, "5MiB"),
            (1536 * 1024, "1536KiB"),
            (1024 * 1024 * 1024, "1GiB"),
        ] {
            let shown = ByteSize::from_bytes(bytes).to_string();
            assert_eq!(shown, text, "{bytes} bytes display as {text}");
            let round: ByteSize = shown.parse().expect("the display re-parses");
            assert_eq!(round.get(), bytes, "round trip");
        }
    }
}
