//! The restart notice: what the old daemon tells the chat that reconnects to
//! its successor. Written at the handover into `var/run/restart-notice`,
//! read and removed by the next daemon's startup, and delivered once into
//! the attach reply's one `SystemMsg`.

use std::io::Write;
use std::time::Duration;

/// How long after it was written a pending notice is still delivered: a chat
/// attaching to a daemon that started hours after a restart hears nothing
/// about it.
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

/// The pending notice a daemon holds from its startup until it is delivered.
#[derive(Debug, Clone)]
pub struct PendingNotice {
    pub notice: RestartNotice,
    /// The text the attach reply carries.
    pub text: String,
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

/// Parse one serialized notice. `Err` on anything that does not carry all
/// four fields with the right types — a malformed file is removed, never
/// delivered.
fn parse(text: &str) -> Option<RestartNotice> {
    let v: serde_json::Value = serde_json::from_str(text.trim()).ok()?;
    Some(RestartNotice {
        old_pid: v.get("old_pid")?.as_u64()? as u32,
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
        }),
        (Some(notice), Some(line)) => {
            let reason = line
                .strip_prefix("last restart failed: ")
                .unwrap_or(&line)
                .to_string();
            Some(PendingNotice {
                text: failed_text(&notice, new_pid, &reason),
                notice,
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
        }),
        (None, None) => None,
    }
}

/// Whether `session_id`'s attach gets the pending notice at `now`:
///
/// - once per session is the caller's job (it takes the pending notice);
/// - a session the notice names gets it, and any session gets it when the
///   notice names none;
/// - nothing once the notice is older than [`NOTICE_MAX_AGE`].
pub fn should_deliver(notice: &RestartNotice, session_id: &str, now: u64) -> bool {
    if now.saturating_sub(notice.ts) >= NOTICE_MAX_AGE.as_secs() {
        return false;
    }
    notice.sessions.is_empty() || notice.sessions.iter().any(|s| s == session_id)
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
            should_deliver(&pending.notice, "any-session", 1_700_000_001),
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

    #[test]
    fn a_named_session_gets_it_and_an_unnamed_one_does_not() {
        let n = notice(1, &[], &["sess-a"], 100);
        assert!(should_deliver(&n, "sess-a", 101), "named: gets it");
        assert!(!should_deliver(&n, "sess-b", 101), "unnamed: gets nothing");
    }

    #[test]
    fn any_session_gets_it_when_none_are_named() {
        let n = notice(1, &[], &[], 100);
        assert!(should_deliver(&n, "sess-a", 101));
        assert!(should_deliver(&n, "sess-b", 101));
    }

    #[test]
    fn nothing_after_the_bound() {
        let n = notice(1, &[], &["sess-a"], 100);
        let bound = NOTICE_MAX_AGE.as_secs();
        assert!(
            should_deliver(&n, "sess-a", 100 + bound - 1),
            "just inside the bound: delivered"
        );
        assert!(
            !should_deliver(&n, "sess-a", 100 + bound),
            "at the bound: nothing"
        );
        assert!(
            !should_deliver(&n, "sess-a", 100 + bound + 600),
            "past the bound: nothing"
        );
    }
}
