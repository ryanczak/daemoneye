use super::*;

// --- SessionCache tests ---

fn test_pane(session: &str) -> PaneState {
    PaneState {
        buffer: String::new(),
        summary: String::new(),
        current_cmd: String::new(),
        current_path: String::new(),
        pane_title: String::new(),
        last_updated: std::time::Instant::now(),
        scroll_position: 0,
        history_size: 0,
        in_copy_mode: false,
        synchronized: false,
        window_name: String::new(),
        session_name: session.to_string(),
        dead: false,
        dead_status: None,
        last_activity: 0,
        start_cmd: String::new(),
        pane_index: 0,
        shell_pid: 0,
        status: crate::shell::status::PaneStatus::Idle(0),
    }
}

#[test]
fn is_home_pane_rejects_foreign_session_pane() {
    let c = SessionCache::new("home");
    {
        let mut panes = c.panes.write().unwrap_or_log();
        panes.insert("%1".to_string(), test_pane("home"));
        panes.insert("%9".to_string(), test_pane("other"));
    }
    assert!(c.is_home_pane("%1"), "home pane should be accepted");
    assert!(!c.is_home_pane("%9"), "foreign pane should be rejected");
    assert!(!c.is_home_pane("%99"), "unknown pane should be rejected");
}

#[test]
fn evict_missing_removes_closed_panes() {
    let c = SessionCache::new("home");
    {
        let mut panes = c.panes.write().unwrap_or_log();
        panes.insert("%1".to_string(), test_pane("home"));
        panes.insert("%2".to_string(), test_pane("home"));
    }
    let mut live = std::collections::HashSet::new();
    live.insert("%1".to_string());
    c.evict_missing(&live);
    let panes = c.panes.read().unwrap_or_log();
    assert!(panes.contains_key("%1"), "%1 should remain");
    assert!(!panes.contains_key("%2"), "%2 should be evicted");
}

#[test]
fn evict_missing_ignores_empty_snapshot() {
    let c = SessionCache::new("home");
    {
        let mut panes = c.panes.write().unwrap_or_log();
        panes.insert("%1".to_string(), test_pane("home"));
        panes.insert("%2".to_string(), test_pane("home"));
    }
    let empty: std::collections::HashSet<String> = std::collections::HashSet::new();
    c.evict_missing(&empty);
    let panes = c.panes.read().unwrap_or_log();
    assert!(
        panes.contains_key("%1"),
        "%1 should remain after empty snapshot"
    );
    assert!(
        panes.contains_key("%2"),
        "%2 should remain after empty snapshot"
    );
}
