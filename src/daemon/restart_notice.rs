//! The restart notice: what the old daemon tells the chat that reconnects to
//! its successor. Written at the handover into `var/run/restart-notice`,
//! read and removed by the next daemon's startup, and delivered once per
//! session into the attach reply's one `SystemMsg`.

use std::io::Write;
use std::time::Duration;

/// How long after this daemon's start a pending notice is still delivered.
/// Measured from the start, not from the handover, so a daemon started by
/// hand long after a failed restart still tells the next chat why.
pub const NOTICE_MAX_AGE: Duration = Duration::from_secs(10 * 60);

/// The path of the notice file: `var/run/restart-notice`.
pub fn notice_path() -> std::path::PathBuf {
    crate::config::var_run_dir().join("restart-notice")
}

/// What the old daemon wrote at the handover.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestartNotice {
    /// The handing-over daemon's pid.
    pub old_pid: u32,
    /// The restart-only config keys waiting when it handed over.
    pub keys: Vec<String>,
    /// The session ids with a live chat at the handover; empty when no chat
    /// was attached (`daemoneye restart` with no chat), which makes the
    /// notice deliverable to any session.
    pub sessions: Vec<String>,
    /// Unix seconds when the notice was written.
    pub ts: u64,
}

/// The pending notice a daemon holds from its startup, delivered once to
/// each session the rule lets through, until [`NOTICE_MAX_AGE`] has passed.
#[derive(Debug, Clone)]
pub struct PendingNotice {
    pub notice: RestartNotice,
    /// The text the attach reply carries.
    pub text: String,
    /// Unix seconds when this daemon started: the bound counts from here.
    pub started: u64,
    /// The sessions that already got the notice.
    pub delivered: std::collections::HashSet<String>,
}

impl PendingNotice {
    /// The notice text for `session_id`'s attach at `now`, when
    /// [`should_deliver`] lets it through; the session is then recorded, so
    /// it never gets the notice twice.
    pub fn take_for(&mut self, session_id: &str, now: u64) -> Option<String> {
        if !should_deliver(self, session_id, now) {
            return None;
        }
        self.delivered.insert(session_id.to_string());
        Some(self.text.clone())
    }
}

/// Serialize the notice the way `write` puts it on disk.
fn serialize(notice: &RestartNotice) -> String {
    serde_json::json!({
        "old_pid": notice.old_pid,
        "keys": notice.keys,
        "sessions": notice.sessions,
        "ts": notice.ts,
    })
    .to_string()
}

/// Parse one serialized notice. `None` on anything that does not carry all
/// four fields with the right types — a malformed file is removed, never
/// delivered.
fn parse(text: &str) -> Option<RestartNotice> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    Some(RestartNotice {
        old_pid: u32::try_from(v.get("old_pid")?.as_u64()?).ok()?,
        keys: v
            .get("keys")?
            .as_array()?
            .iter()
            .filter_map(|k| k.as_str().map(String::from))
            .collect(),
        sessions: v
            .get("sessions")?
            .as_array()?
            .iter()
            .filter_map(|s| s.as_str().map(String::from))
            .collect(),
        ts: v.get("ts")?.as_u64()?,
    })
}

/// Write the notice file. A failure is logged and non-fatal: the restart
/// goes on, and the next chat simply hears nothing about the handover.
pub fn write(notice: &RestartNotice) {
    let path = notice_path();
    let result: std::io::Result<()> = (|| {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        let mut f = std::fs::File::create(&tmp)?;
        writeln!(f, "{}", serialize(notice))?;
        f.sync_all()?;
        std::fs::rename(&tmp, &path)?;
        Ok(())
    })();
    if let Err(e) = result {
        log::warn!(
            "could not write the restart notice {}: {e} — the reconnected chat will hear nothing about this handover",
            path.display()
        );
    }
}

/// Read and remove the notice file. Missing gives `None` with the file left
/// alone (there is nothing to remove); unreadable or malformed gives `None`
/// with the file removed and logged, never fatal.
pub fn take() -> Option<RestartNotice> {
    let path = notice_path();
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            log::warn!("could not read {}: {e} — removing it", path.display());
            remove_quietly(&path);
            return None;
        }
    };
    match parse(&text) {
        Some(notice) => {
            remove_quietly(&path);
            Some(notice)
        }
        None => {
            log::warn!("removing a malformed restart notice {}", path.display());
            remove_quietly(&path);
            None
        }
    }
}

fn remove_quietly(path: &std::path::Path) {
    if let Err(e) = std::fs::remove_file(path) {
        log::warn!("could not remove {}: {e}", path.display());
    }
}

/// The notice text for a successful restart: it names the handover, both
/// pids, and the keys the restart applied — or says that no keys were
/// waiting.
fn success_text(notice: &RestartNotice, new_pid: u32) -> String {
    let keys = if notice.keys.is_empty() {
        "no config keys were waiting for the restart".to_string()
    } else {
        format!("applied config keys: {}", notice.keys.join(", "))
    };
    format!(
        "[Restart] the daemon restarted (pid {} → pid {new_pid}); {keys}",
        notice.old_pid
    )
}

/// The notice text when the restart's own successor failed and this daemon
/// was started afterwards: both pids and the recorded reason.
fn failed_text(notice: &RestartNotice, new_pid: u32, reason: &str) -> String {
    format!(
        "[Restart] the daemon restarted (pid {} → pid {new_pid}), but the restart's \
         successor failed to start: {reason} — this daemon was started afterwards",
        notice.old_pid
    )
}

/// At most one notice text for this daemon's start, from the notice the old
/// daemon wrote (if any) and the restart-failure record (if any):
///
/// - notice, no failure record: the success text;
/// - notice and a failure record: the failed-restart text;
/// - failure record only: `failure_record_line()`'s text, deliverable to any
///   session;
/// - neither: no notice.
pub fn build_pending(
    notice: Option<RestartNotice>,
    failure_line: Option<String>,
    new_pid: u32,
    now: u64,
) -> Option<PendingNotice> {
    match (notice, failure_line) {
        (Some(notice), None) => Some(PendingNotice {
            text: success_text(&notice, new_pid),
            notice,
            started: now,
            delivered: Default::default(),
        }),
        (Some(notice), Some(line)) => {
            let reason = line
                .strip_prefix("last restart failed: ")
                .unwrap_or(&line)
                .to_string();
            Some(PendingNotice {
                text: failed_text(&notice, new_pid, &reason),
                notice,
                started: now,
                delivered: Default::default(),
            })
        }
        (None, Some(line)) => Some(PendingNotice {
            notice: RestartNotice {
                old_pid: new_pid,
                keys: Vec::new(),
                sessions: Vec::new(),
                ts: now,
            },
            text: line,
            started: now,
            delivered: Default::default(),
        }),
        (None, None) => None,
    }
}

/// Whether `session_id`'s attach gets the pending notice at `now`:
///
/// - never twice for one session;
/// - a session the notice names gets it, and any session gets it when the
///   notice names none;
/// - nothing once [`NOTICE_MAX_AGE`] has passed since this daemon started.
pub fn should_deliver(pending: &PendingNotice, session_id: &str, now: u64) -> bool {
    if now.saturating_sub(pending.started) >= NOTICE_MAX_AGE.as_secs()
        || pending.delivered.contains(session_id)
    {
        return false;
    }
    let named = &pending.notice.sessions;
    named.is_empty() || named.iter().any(|s| s == session_id)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notice(old_pid: u32, keys: &[&str], sessions: &[&str], ts: u64) -> RestartNotice {
        RestartNotice {
            old_pid,
            keys: keys.iter().map(|k| k.to_string()).collect(),
            sessions: sessions.iter().map(|s| s.to_string()).collect(),
            ts,
        }
    }

    #[test]
    fn success_text_names_both_pids_and_each_key() {
        let text = success_text(
            &notice(111, &["sandbox.enabled", "webhook.port"], &[], 5),
            222,
        );
        assert!(text.contains("111"), "the old pid is named: {text}");
        assert!(text.contains("222"), "the new pid is named: {text}");
        assert!(
            text.contains("sandbox.enabled"),
            "each key is named: {text}"
        );
        assert!(text.contains("webhook.port"), "each key is named: {text}");
    }

    #[test]
    fn success_text_says_so_when_no_keys_were_waiting() {
        let text = success_text(&notice(111, &[], &[], 5), 222);
        assert!(
            text.contains("no config keys were waiting"),
            "the no-keys case is said: {text}"
        );
    }

    #[test]
    fn failed_text_names_both_pids_and_the_reason() {
        let text = failed_text(&notice(111, &[], &[], 5), 222, "lock held");
        assert!(text.contains("111"), "the old pid is named: {text}");
        assert!(text.contains("222"), "the new pid is named: {text}");
        assert!(text.contains("lock held"), "the reason is named: {text}");
    }

    #[test]
    fn write_then_take_round_trips_and_removes_the_file() {
        let _home = crate::test_home();
        let n = notice(
            1234,
            &["sandbox.enabled"],
            &["sess-a", "sess-b"],
            1_700_000_000,
        );
        write(&n);
        assert!(notice_path().exists(), "the notice file exists");

        let taken = take().expect("the notice is read back");
        assert_eq!(taken, n, "the round trip carries every field");
        assert!(!notice_path().exists(), "take removes the file");
        assert!(take().is_none(), "a second take reads nothing");
    }

    #[test]
    fn take_with_no_file_gives_no_notice() {
        let _home = crate::test_home();
        assert!(take().is_none());
    }

    #[test]
    fn a_malformed_notice_file_is_removed_and_gives_no_notice() {
        let _home = crate::test_home();
        std::fs::create_dir_all(crate::config::var_run_dir()).ok();
        std::fs::write(notice_path(), "not json at all\n").expect("write garbage");
        assert!(take().is_none(), "malformed gives no notice");
        assert!(!notice_path().exists(), "the malformed file is removed");
    }

    #[test]
    fn a_failure_record_alone_gives_failure_record_line_s_text_for_any_session() {
        let _home = crate::test_home();
        std::fs::create_dir_all(crate::config::var_run_dir()).ok();
        std::fs::write(
            crate::daemon::restart::failure_record_path(),
            "1796500000 lock held\n",
        )
        .expect("write the failure record");
        let line = crate::daemon::restart::failure_record_line().expect("the line");
        let pending = build_pending(None, Some(line), 222, 1_700_000_000).expect("pending");
        assert_eq!(
            pending.text, "last restart failed: lock held",
            "failure-only is the failure record's text"
        );
        assert!(
            should_deliver(&pending, "any-session", 1_700_000_001),
            "a failure-only notice names no session, so any session gets it"
        );
    }

    #[test]
    fn notice_and_failure_record_builds_the_failed_text() {
        let pending = build_pending(
            Some(notice(111, &[], &[], 5)),
            Some("last restart failed: lock held".to_string()),
            222,
            10,
        )
        .expect("pending");
        assert!(pending.text.contains("111"), "{pending:?}");
        assert!(pending.text.contains("222"), "{pending:?}");
        assert!(pending.text.contains("lock held"), "{pending:?}");
    }

    #[test]
    fn neither_notice_nor_failure_record_gives_nothing() {
        assert!(build_pending(None, None, 222, 10).is_none());
    }

    /// A pending notice built the way startup builds it, this daemon having
    /// started at `started`.
    fn pending(sessions: &[&str], handover_ts: u64, started: u64) -> PendingNotice {
        build_pending(
            Some(notice(1, &[], sessions, handover_ts)),
            None,
            2,
            started,
        )
        .expect("pending")
    }

    #[test]
    fn a_named_session_gets_it_and_an_unnamed_one_does_not() {
        let mut p = pending(&["sess-a"], 100, 100);
        assert_eq!(p.take_for("sess-b", 101), None, "unnamed: gets nothing");
        assert!(p.take_for("sess-a", 101).is_some(), "named: gets it");
    }

    #[test]
    fn any_session_gets_it_when_none_are_named() {
        let mut p = pending(&[], 100, 100);
        assert!(p.take_for("sess-a", 101).is_some());
        assert!(p.take_for("sess-b", 101).is_some());
    }

    #[test]
    fn each_named_session_gets_it_once() {
        let mut p = pending(&["sess-a", "sess-b"], 100, 100);
        assert!(p.take_for("sess-a", 101).is_some(), "the first session");
        assert_eq!(p.take_for("sess-a", 102), None, "never twice");
        assert!(
            p.take_for("sess-b", 103).is_some(),
            "the second named session still gets it"
        );
        assert_eq!(p.take_for("sess-b", 104), None);
    }

    #[test]
    fn nothing_after_the_bound() {
        let bound = NOTICE_MAX_AGE.as_secs();
        let p = pending(&["sess-a"], 100, 100);
        assert!(
            should_deliver(&p, "sess-a", 100 + bound - 1),
            "just inside the bound: delivered"
        );
        assert!(
            !should_deliver(&p, "sess-a", 100 + bound),
            "at the bound: nothing"
        );
        assert!(
            !should_deliver(&p, "sess-a", 100 + bound + 600),
            "past the bound: nothing"
        );
    }

    #[test]
    fn the_bound_counts_from_this_daemons_start_not_the_handover() {
        let bound = NOTICE_MAX_AGE.as_secs();
        // The handover was an hour before this daemon started by hand.
        let started = 10_000;
        let p = pending(&["sess-a"], started - 3600, started);
        assert!(
            should_deliver(&p, "sess-a", started + 1),
            "a late start still tells the next chat"
        );
        assert!(!should_deliver(&p, "sess-a", started + bound));
    }

    #[test]
    fn an_old_pid_past_u32_is_malformed() {
        let text = format!(
            r#"{{"old_pid":{},"keys":[],"sessions":[],"ts":1}}"#,
            u64::from(u32::MAX) + 1
        );
        assert_eq!(parse(&text), None);
    }
}
