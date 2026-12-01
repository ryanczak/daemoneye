//! HOME-derived configuration and log paths, as layer-0 helpers: they depend
//! only on `std` and `chrono`, so every module above them can resolve a path
//! without reaching into `config`. Re-exported from `config`.

use std::path::PathBuf;

/// Returns `~/.daemoneye/` (or `/tmp/.daemoneye/` if HOME is unset).
pub fn config_dir() -> PathBuf {
    let mut p = dirs_next();
    p.push(".daemoneye");
    p
}

/// `~/.daemoneye/var/log/` — application and pane interaction logs.
pub fn var_log_dir() -> PathBuf {
    config_dir().join("var/log")
}

/// Path for the structured event log: `~/.daemoneye/var/log/events.jsonl`.
pub fn events_path() -> PathBuf {
    var_log_dir().join("events.jsonl")
}

/// Directory holding dated event segments (`events-YYYYMMDD.jsonl`).
pub fn events_dir() -> PathBuf {
    var_log_dir().join("events")
}

/// The segment file that `log_event` writes to right now (today, UTC).
pub fn current_event_segment_path() -> PathBuf {
    events_dir().join(format!(
        "events-{}.jsonl",
        chrono::Utc::now().format("%Y%m%d")
    ))
}

/// Resolves the user's home directory from the `HOME` env var.
/// Falls back to `/tmp` on systems where HOME is unset (unusual but possible).
fn dirs_next() -> PathBuf {
    std::env::var("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from("/tmp"))
}
