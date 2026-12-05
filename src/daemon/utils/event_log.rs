pub use crate::events::*;

/// Delete dated event segments whose filename date is older than the date
/// of `now − retention` (UTC). A sub-day retention keeps at most today's and
/// yesterday's segments; it never deletes today's and never keeps
/// everything. The legacy `var/events.jsonl` is never deleted. A zero
/// retention is a no-op.
pub fn sweep_event_segments(retention: std::time::Duration) {
    if retention.is_zero() {
        return;
    }

    let events_dir = crate::config::events_dir();
    let Ok(entries) = std::fs::read_dir(&events_dir) else {
        return;
    };

    let now = chrono::Utc::now();
    let Ok(ago) = chrono::Duration::from_std(retention) else {
        return;
    };
    let cutoff = (now - ago).date_naive();

    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        if let Some(date) = crate::events::segment_date_from_path(&path)
            && date < cutoff
        {
            log::info!("events: deleting expired segment {}", path.display());
            if let Err(e) = std::fs::remove_file(&path) {
                log::warn!("events: failed to delete {}: {}", path.display(), e);
            } else {
                let segment = path.file_stem().map(|s| s.to_string_lossy().to_string());
                if let Some(seg) = segment
                    && let Err(e) = crate::memory::index::remove_event_segment(&seg)
                {
                    log::warn!(
                        "events: failed to remove index rows for segment {}: {}",
                        seg,
                        e
                    );
                }
            }
        }
    }
}

#[cfg(test)]
#[path = "event_log_tests.rs"]
mod tests;
