//! Shell-age formatting shared by the chat's slash commands.

/// Format an age in seconds as `45s`, `3m`, or `2h5m`.
pub fn format_age(secs: u64) -> String {
    if secs < 60 {
        format!("{}s", secs)
    } else if secs < 3600 {
        format!("{}m", secs / 60)
    } else {
        format!("{}h{}m", secs / 3600, (secs % 3600) / 60)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_age_exact_forms() {
        let cases: [(u64, &str); 8] = [
            (0, "0s"),
            (45, "45s"),
            (59, "59s"),
            (60, "1m"),
            (180, "3m"),
            (3599, "59m"),
            (3600, "1h0m"),
            (7500, "2h5m"),
        ];
        for (secs, want) in cases {
            assert_eq!(format_age(secs), want, "format_age({secs})");
        }
    }
}
