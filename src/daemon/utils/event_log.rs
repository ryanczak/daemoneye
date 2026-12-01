pub use crate::events::*;

/// Delete dated event segments whose filename date is older than
/// `retention_days` days before today (UTC). The legacy `var/events.jsonl`
/// is never deleted. When `retention_days == 0`, this is a no-op.
pub fn sweep_event_segments(retention_days: u32) {
    if retention_days == 0 {
        return;
    }

    let events_dir = crate::config::events_dir();
    let Ok(entries) = std::fs::read_dir(&events_dir) else {
        return;
    };

    let today = chrono::Utc::now().date_naive();
    let cutoff = today - chrono::Duration::days(retention_days as i64);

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
