//! `top`'s shared text helpers (M52 09d1): what the old panel texts left
//! behind — `short_owner`, used by the screen's `Working` section, and
//! `format_age`, used by the run detail. The panel texts themselves left
//! with the panels in 09d1; the page's sections live in `top_screen.rs`.

use super::*;

/// A shell owner key worth printing: `chat:<16 hex>` to `chat:<8>`,
/// `ghost:<runbook>-<32 hex>` to `ghost:<runbook>`, anything else unchanged.
/// Reuses [`short_session`] for the id part. Pure.
pub fn short_owner(owner: &str) -> String {
    if let Some(id) = owner.strip_prefix("chat:") {
        return format!("chat:{}", short_session(id));
    }
    if let Some(id) = owner.strip_prefix("ghost:") {
        // The owner key already says `ghost:`, so the session id's own
        // `ghost-` marker is redundant and is dropped with its hex tail.
        let short = short_session(id);
        let inner = short.strip_prefix("ghost-").unwrap_or(&short);
        return format!("ghost:{inner}");
    }
    owner.to_string()
}

/// One run's age as a compact string: seconds under a minute, `Mm` under an
/// hour, `HhMM` under a day, `DdHHh` beyond.
pub(crate) fn format_age(secs: i64) -> String {
    if secs < 0 {
        return "0s".to_string();
    }
    if secs < 60 {
        return format!("{secs}s");
    }
    let mins = secs / 60;
    if mins < 60 {
        return format!("{mins}m");
    }
    let hours = mins / 60;
    if hours < 24 {
        return format!("{}h{:02}m", hours, mins % 60);
    }
    format!("{}d{}h", hours / 24, hours % 24)
}
