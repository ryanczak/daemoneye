//! Schedule time arithmetic, a child module of `src/scheduler.rs`: cron
//! expressions (in UTC or an IANA zone, with the DST rule), ISO 8601
//! durations and `Every` interval steps.

use chrono::{DateTime, TimeZone, Utc};

/// Parse a cron expression, accepting both the standard 5-field format
/// (`min hour dom month dow`) and the extended 6-field format used by
/// this crate's underlying `cron` library (`sec min hour dom month dow`).
/// A 7-field format with a year field is also accepted as-is.
///
/// Standard 5-field input has `0` prepended for the seconds field so that
/// jobs fire at the top of each matching minute, which matches the conventional
/// cron behaviour users expect.
pub fn parse_cron(expr: &str) -> Result<cron::Schedule, cron::error::Error> {
    let field_count = expr.split_whitespace().count();
    if field_count == 5 {
        // Standard 5-field: prepend "0" seconds field.
        format!("0 {}", expr).parse()
    } else {
        expr.parse()
    }
}

/// The next occurrence of a cron expression after `after`, optionally
/// evaluated in an IANA zone.
///
/// With a zone, DST gaps are skipped (`cron`'s own behaviour: a local time
/// that does not exist that day is not an occurrence) and DST repeats fire
/// once, at the earlier instant — `cron` can yield both instants, so the
/// later one is skipped here. A candidate at or before `after` is skipped
/// too: asked from inside a repeated hour, `cron` resolves the wall time to
/// its earlier, already-past instant.
pub fn next_cron_after(
    expression: &str,
    tz: Option<chrono_tz::Tz>,
    after: DateTime<Utc>,
) -> Option<DateTime<Utc>> {
    let sched = parse_cron(expression).ok()?;
    let Some(tz) = tz else {
        return sched.after(&after).next();
    };
    let local_after = after.with_timezone(&tz);
    sched
        .after(&local_after)
        .find(|t| {
            // Inside a repeated hour `cron` resolves the wall time to its
            // earlier instant, which can lie before `after`: never return a
            // run that is not strictly later.
            let later = t.with_timezone(&Utc) > after;
            let repeat = matches!(
                tz.from_local_datetime(&t.naive_local()),
                chrono::LocalResult::Ambiguous(earliest, _) if *t != earliest
            );
            later && !repeat
        })
        .map(|t| t.with_timezone(&Utc))
}

// ---------------------------------------------------------------------------
// ISO 8601 duration parser
// ---------------------------------------------------------------------------

/// Parse a minimal ISO 8601 duration string into seconds.
///
/// Supports: `P[nD]T[nH][nM][nS]` — e.g. PT5M, PT1H30M, P1D, PT30S.
/// Returns `None` if the string cannot be parsed or the seconds overflow `u64`.
pub fn parse_iso_duration(s: &str) -> Option<u64> {
    if !s.starts_with('P') {
        return None;
    }
    let s = &s[1..]; // strip 'P'
    let (date_part, time_part) = if let Some(t_pos) = s.find('T') {
        (&s[..t_pos], &s[t_pos + 1..])
    } else {
        (s, "")
    };

    let mut secs = 0u64;

    // Parse date part: nD
    for (suffix, multiplier) in [('D', 86400u64)] {
        if let Some(val) = extract_component(date_part, suffix) {
            secs = secs.checked_add(val.checked_mul(multiplier)?)?;
        }
    }

    // Parse time part: nH, nM, nS
    for (suffix, multiplier) in [('H', 3600u64), ('M', 60), ('S', 1)] {
        if let Some(val) = extract_component(time_part, suffix) {
            secs = secs.checked_add(val.checked_mul(multiplier)?)?;
        }
    }

    if secs == 0 { None } else { Some(secs) }
}

/// The next run of an `Every` job: `from` plus `secs`, or `None` when the
/// seconds do not fit a `chrono::TimeDelta` or the sum does not fit a
/// `DateTime`. The one duration seam for the B14 overflow fix.
pub fn checked_next_run(from: DateTime<Utc>, secs: u64) -> Option<DateTime<Utc>> {
    let secs = i64::try_from(secs).ok()?;
    let delta = chrono::TimeDelta::try_seconds(secs)?;
    from.checked_add_signed(delta)
}

fn extract_component(s: &str, unit: char) -> Option<u64> {
    let pos = s.find(unit)?;
    // find the start of the number before `pos`
    let before = &s[..pos];
    let start = before
        .rfind(|c: char| !c.is_ascii_digit())
        .map(|p| p + 1)
        .unwrap_or(0);
    before[start..].parse::<u64>().ok()
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

pub(super) fn describe_secs(secs: u64) -> String {
    if secs.is_multiple_of(86400) {
        return format!("{}d", secs / 86400);
    }
    if secs.is_multiple_of(3600) {
        return format!("{}h", secs / 3600);
    }
    if secs.is_multiple_of(60) {
        return format!("{}m", secs / 60);
    }
    format!("{}s", secs)
}
