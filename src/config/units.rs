//! `ConfigDuration`: a config duration is a string with a unit — `"90s"`,
//! `"10m"`, `"1h30m"`, `"7d"` — parsed into one typed value (M46 § 3.1,
//! "Units are types"). Hand-written parser, no new dependency.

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
