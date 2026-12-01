//! The structured event log (`log_event` and friends) as its own L1 module,
//! re-exported from the daemon's `utils`. The index step goes through a one-slot
//! sink that `main` installs (`cli::index_event_sink`).

/// Write a structured JSONL event record to a dated segment file under
/// `~/.daemoneye/var/log/events/events-YYYYMMDD.jsonl`.
///
/// Each call appends one JSON object per line.  The top-level fields
/// `ts` (ISO-8601 UTC), `event` (event type name), and `pid` (the emitting
/// process) are always present.  Additional fields are provided by the caller
/// as a `serde_json::Value` object and merged in.
///
/// Errors are silently discarded — logging must never crash the daemon.
pub fn log_event(event: &str, fields: serde_json::Value) {
    let installed = INDEX_SINK
        .get()
        .map(|sink| sink as &dyn Fn(EventIndexEntry));
    log_event_via(installed.or_else(default_sink), event, fields);
}

/// `log_event` through an explicit sink: `Some` hands the index entry to that
/// sink, `None` runs no index step. The daemon's writer is process-wide and
/// installed at startup, so production calls `log_event`; the seam exists so
/// a test can drive a sink it owns.
pub(crate) fn log_event_via(
    sink: Option<&dyn Fn(EventIndexEntry)>,
    event: &str,
    mut fields: serde_json::Value,
) {
    #[cfg(test)]
    assert!(
        crate::HOLDS_HOME_GUARD.with(|c| c.get()),
        "log_event({event:?}) from a test that does not hold the HOME lock: take \
         crate::test_home() first, or the event lands in another test's HOME (M32 #11)"
    );
    #[cfg(test)]
    assert!(
        crate::REAL_HOME
            .get()
            .is_none_or(|real| std::env::var("HOME").ok() != *real),
        "log_event({event:?}) from a test whose HOME is not redirected: \
         test_home_guard() only takes the lock; use crate::test_home(), or the \
         event lands in the real ~/.daemoneye event log (issue #10)"
    );

    crate::ai::mask_json_value(&mut fields);

    let path = crate::paths::current_event_segment_path();
    let ts = chrono::Utc::now().to_rfc3339();

    if let Some(obj) = fields.as_object_mut() {
        // Prepend ts + event + pid so they appear first in the line.
        let mut record = serde_json::Map::new();
        record.insert("ts".to_string(), serde_json::Value::String(ts));
        record.insert(
            "event".to_string(),
            serde_json::Value::String(event.to_string()),
        );
        record.insert(
            "pid".to_string(),
            serde_json::Value::from(std::process::id()),
        );

        // Take ownership of the fields from the caller's object
        let drained = std::mem::take(obj);
        for (k, v) in drained {
            record.insert(k, v);
        }

        let mut line = serde_json::to_string(&record).unwrap_or_default();
        line.push('\n');

        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }

        // Determine segment label: "legacy" for the old single-file path,
        // otherwise the file stem (e.g. "events-20260803").
        let segment_label = if path == crate::paths::events_path() {
            "legacy".to_string()
        } else {
            path.file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("unknown")
                .to_string()
        };

        // The offset must come from the file handle the line was appended
        // with: position after the write, minus the line's length. Reading
        // `metadata().len()` before the append lets two concurrent writers
        // record the same offset, sending one `events_map` row to the wrong
        // line (B17).
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
        {
            use std::io::{Seek, Write};
            let mut wrote = true;
            if f.write_all(line.as_bytes()).is_err() {
                wrote = false;
            }
            let after = f.stream_position().ok().unwrap_or(0);
            if wrote && after >= line.len() as u64 {
                // Best-effort index the event: hand the entry to the sink,
                // which submits it to the daemon's background writer or, with
                // none installed (CLI, tests), indexes it on this thread.
                let body = crate::util::json_to_readable(line.trim_end());
                let offset = after - line.len() as u64;
                let entry = EventIndexEntry {
                    segment: segment_label,
                    offset,
                    event: event.to_string(),
                    body,
                };
                if let Some(sink) = sink {
                    sink(entry);
                }
            }
        }
    }
}

/// The parts of an `IndexJob::Event` a sink needs; `memory::index::event_job`
/// fills in the database path at call time.
pub struct EventIndexEntry {
    pub segment: String,
    pub offset: u64,
    pub event: String,
    pub body: String,
}

static INDEX_SINK: std::sync::OnceLock<fn(EventIndexEntry)> = std::sync::OnceLock::new();

/// Install the process-wide index sink, once. A second call is ignored.
pub fn install_index_sink(sink: fn(EventIndexEntry)) {
    let _ = INDEX_SINK.set(sink);
}

/// In a unit test, events index inline exactly as they did before the sink
/// existed; outside tests there is no fallback, so only `main`'s install
/// turns the index step on.
#[cfg(test)]
fn default_sink() -> Option<&'static dyn Fn(EventIndexEntry)> {
    Some(&|entry: EventIndexEntry| crate::memory::index::index_event_entry(entry))
}

#[cfg(not(test))]
fn default_sink() -> Option<&'static dyn Fn(EventIndexEntry)> {
    None
}

/// A `command` event for a shell-substrate run. Same shape as `log_command`
/// plus the real exit code, which the tmux path cannot supply, and the 2.0
/// `wait`/`shell` keys: `wait` is false for a `wait: false` run, `shell` is
/// the PTY shell id.
pub fn log_shell_command(
    session_id: Option<&str>,
    shell_id: &str,
    wait: bool,
    command: &str,
    status: &str,
    exit_code: Option<i32>,
    output_excerpt: &str,
) {
    let cmd: String = command
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let out: String = output_excerpt
        .chars()
        .take(200)
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    log_event(
        "command",
        serde_json::json!({
            "session": session_id.unwrap_or("-"),
            "mode":    "shell",
            "wait":    wait,
            "shell":   shell_id,
            "pane":    shell_id,
            "cmd":     cmd,
            "status":  status,
            "exit":    exit_code,
            "out":     out,
        }),
    );
}

/// Aggregated cost summary for a time window.
///
/// Produced by `sum_cost_between` and consumed by the catch-up brief
/// renderer to produce a one-line cost summary.
pub struct CostSummary {
    /// Total cost across all agents in the window.
    pub total_cost_usd: f64,
    /// Per-agent cost breakdown: `(agent_name, cost_usd)`.
    pub by_agent: Vec<(String, f64)>,
    /// True when at least one AI call had Unknown pricing.
    pub has_untracked: bool,
    /// Number of AI calls in the window.
    pub call_count: u32,
}

/// Parse the date from a segment filename like `events-20240115.jsonl`.
/// Returns `None` if the filename doesn't match the pattern.
pub(crate) fn segment_date_from_path(path: &std::path::Path) -> Option<chrono::NaiveDate> {
    let stem = path.file_stem()?.to_str()?;
    if !stem.starts_with("events-") {
        return None;
    }
    let date_str = &stem[7..];
    if date_str.len() != 8 {
        return None;
    }
    chrono::NaiveDate::parse_from_str(date_str, "%Y%m%d").ok()
}

/// All event files overlapping `[from, to]`, oldest first.
///
/// The legacy `var/log/events.jsonl` (if present) is always first — it is
/// treated as the oldest segment and is never date-filtered (we cannot
/// know its content range from the filename).
/// `None` bounds mean unbounded on that side.
pub fn event_segment_paths_between(
    from: Option<chrono::DateTime<chrono::Utc>>,
    to: Option<chrono::DateTime<chrono::Utc>>,
) -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();

    // Legacy file is always first (oldest, no date filter).
    let legacy = crate::paths::events_path();
    if legacy.exists() {
        paths.push(legacy);
    }

    let events_dir = crate::paths::events_dir();
    let Ok(entries) = std::fs::read_dir(&events_dir) else {
        return paths;
    };

    let mut dated: Vec<(chrono::NaiveDate, std::path::PathBuf)> = Vec::new();
    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if let Some(date) = segment_date_from_path(&path) {
            dated.push((date, path));
        }
    }
    dated.sort_by_key(|a| a.0);

    for (date, path) in dated {
        let seg_start = date.and_hms_opt(0, 0, 0).unwrap().and_utc();
        let seg_end = seg_start + chrono::Duration::days(1);

        let in_range = match (from, to) {
            (Some(f), Some(t)) => seg_start < t && seg_end > f,
            (Some(f), None) => seg_end > f,
            (None, Some(t)) => seg_start < t,
            (None, None) => true,
        };

        if in_range {
            paths.push(path);
        }
    }

    paths
}

/// Stream every event line in `[from, to]` (parsed JSON) through `f`,
/// oldest segment first. Lines that fail to parse are skipped.
/// Per-line `ts` filtering still applies (segment granularity is a day;
/// the window is finer).
pub fn for_each_event_between(
    from: Option<chrono::DateTime<chrono::Utc>>,
    to: Option<chrono::DateTime<chrono::Utc>>,
    f: &mut dyn FnMut(&serde_json::Value),
) {
    let paths = event_segment_paths_between(from, to);
    for path in &paths {
        let Ok(file) = std::fs::File::open(path) else {
            continue;
        };
        let reader = std::io::BufReader::new(file);
        use std::io::BufRead;
        for line_result in reader.lines() {
            let Ok(line) = line_result else { continue };
            let Ok(value): Result<serde_json::Value, _> = serde_json::from_str(&line) else {
                continue;
            };

            // Per-line ts filtering
            if from.is_some() || to.is_some() {
                let Some(ts_str) = value.get("ts").and_then(|v| v.as_str()) else {
                    continue;
                };
                let Ok(ts) = chrono::DateTime::parse_from_rfc3339(ts_str) else {
                    continue;
                };
                let ts_utc = ts.with_timezone(&chrono::Utc);
                if let Some(f) = from
                    && ts_utc < f
                {
                    continue;
                }
                if let Some(t) = to
                    && ts_utc >= t
                {
                    continue;
                }
            }

            f(&value);
        }
    }
}

/// Sum `ai_cost` events from dated segments between two UTC timestamps.
///
/// Streams segments line-by-line (never loads the whole file). Only events
/// with `event == "ai_cost"` and a `ts` field within `[from, to)` are included.
/// Returns a `CostSummary` with per-agent breakdown and an untracked flag.
pub fn sum_cost_between(
    from: chrono::DateTime<chrono::Utc>,
    to: chrono::DateTime<chrono::Utc>,
) -> CostSummary {
    let mut total: f64 = 0.0;
    let mut by_agent: std::collections::HashMap<String, f64> = std::collections::HashMap::new();
    let mut has_untracked = false;
    let mut call_count: u32 = 0;

    for_each_event_between(Some(from), Some(to), &mut |value| {
        if value.get("event").and_then(|v| v.as_str()) != Some("ai_cost") {
            return;
        }
        let cost = value
            .get("cost")
            .and_then(|c| c.get("total_cost_usd"))
            .and_then(|c| c.as_f64())
            .unwrap_or(0.0);
        total += cost;
        call_count += 1;
        if let Some(agent) = value.get("agent_name").and_then(|v| v.as_str()) {
            *by_agent.entry(agent.to_string()).or_insert(0.0) += cost;
        }
        if let Some(src) = value.get("pricing_source").and_then(|v| v.as_str())
            && src == "Unknown"
        {
            has_untracked = true;
        }
    });

    let mut by_agent_vec: Vec<(String, f64)> = by_agent.into_iter().collect();
    by_agent_vec.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    CostSummary {
        total_cost_usd: total,
        by_agent: by_agent_vec,
        has_untracked,
        call_count,
    }
}

/// A `command` event for a run recorded through the legacy log sites
/// (denials, timeouts, ghost refusals). The shell substrate runs every
/// command, so `mode` is always `"shell"`; `wait` is still derived from the
/// `mode` the caller passes, because that is the call's shape, not the
/// substrate's.
pub fn log_command(
    session_id: Option<&str>,
    mode: &str,
    pane: &str,
    command: &str,
    status: &str,
    output_excerpt: &str,
) {
    let cmd: String = command
        .chars()
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let out: String = output_excerpt
        .chars()
        .take(200)
        .map(|c| if c == '\n' { ' ' } else { c })
        .collect();
    let wait = match mode {
        "foreground" => Some(true),
        "background" => Some(false),
        _ => None,
    };
    log_event(
        "command",
        serde_json::json!({
            "session": session_id.unwrap_or("-"),
            "mode":    "shell",
            "wait":    wait,
            "shell":   serde_json::Value::Null,
            "pane":    pane,
            "cmd":     cmd,
            "status":  status,
            "out":     out,
        }),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_event_via_hands_the_index_entry_to_its_sink() {
        let (_home, _dir) = crate::test_home();

        let seg = crate::paths::current_event_segment_path();
        std::fs::create_dir_all(seg.parent().unwrap()).unwrap();

        let entries: std::sync::Mutex<Vec<EventIndexEntry>> = std::sync::Mutex::new(Vec::new());
        log_event_via(
            Some(&|e: EventIndexEntry| entries.lock().unwrap().push(e)),
            "sink_canary",
            serde_json::json!({ "marker": "sink canary value" }),
        );

        let got = entries.into_inner().unwrap();
        assert_eq!(got.len(), 1, "the sink got exactly one entry");
        assert_eq!(got[0].event, "sink_canary", "the event name is passed on");
        assert_eq!(
            got[0].segment,
            seg.file_stem().unwrap().to_string_lossy(),
            "the segment is the segment file's stem"
        );
        assert!(
            got[0].body.contains("sink canary value"),
            "the body contains a field value that was passed: {}",
            got[0].body
        );
        let line = crate::memory::index::read_line_at_offset(&seg, got[0].offset);
        assert!(
            line.contains("sink canary value"),
            "reading the segment at offset gives back the written line: {line}"
        );
    }
}
