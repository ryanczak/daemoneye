//! Asynchronous background compaction.
//!
//! After a turn completes, if the session crossed the compaction threshold
//! (but not the emergency threshold), a background `tokio::spawn` task builds
//! the epoch (with narrative) and swaps the compacted working set into the
//! session entry with a staleness check.

use crate::ai::Message;
use crate::config::Config;
use crate::daemon::context::epochs;
use crate::daemon::session::{SessionStore, with_sessions};
use crate::daemon::utils::log_event;
use std::sync::Arc;

/// Whether an epoch build may spend a model call on a narrative summary.
///
/// The emergency (synchronous) compaction path NEVER builds a narrative,
/// regardless of the operator's `narrative_enabled` flag — it is the
/// extreme-pressure backstop and must not block the interactive turn on a
/// model call (phase 08 acceptance criterion). The background path respects
/// the flag.
pub(crate) fn epoch_narrative_allowed(is_emergency: bool, narrative_enabled: bool) -> bool {
    !is_emergency && narrative_enabled
}

/// Snapshot of the data needed for background compaction.
/// Cloned out of the lock before the async work begins.
struct CompactionSnapshot {
    session_id: String,
    messages: Vec<Message>,
    turn_count: usize,
    msg_len: usize,
    token_scale: f64,
    started_at: chrono::DateTime<chrono::Utc>,
    active_model: Option<String>,
    /// The session's activated skill names, rendered into the compaction
    /// head's skills block before the async work begins.
    skills_block: String,
}

/// Spawn the deferred compaction for `session_id` if none is in flight.
/// Called from the end-of-turn write-back in stream.rs.
pub fn spawn_compaction(
    session_id: String,
    sessions: SessionStore,
    config_snapshot: Arc<Config>,
    spend: Arc<crate::daemon::spend::SpendLedger>,
) {
    // Check if already in flight — don't even spawn if so.
    let snapshot = match try_snapshot(&session_id, &sessions) {
        Some(s) => s,
        None => return, // already in flight or ghost
    };

    let sessions_clone = sessions.clone();
    let config_clone = Arc::clone(&config_snapshot);

    tokio::spawn(async move {
        let result = run_compaction(&snapshot, &sessions_clone, &config_clone, &spend).await;
        match result {
            Ok(_) => {}
            Err(e) => {
                log::warn!(
                    "Background compaction for session {}: {}",
                    snapshot.session_id,
                    e
                );
            }
        }
    });
}

/// Try to take a snapshot and mark the session as in-flight.
/// Returns `None` if already in flight or the entry is a ghost.
fn try_snapshot(session_id: &str, sessions: &SessionStore) -> Option<CompactionSnapshot> {
    with_sessions(sessions, |store| {
        let entry = store.get_mut(session_id)?;
        if entry.history.compaction_in_flight || entry.is_ghost() {
            return None;
        }
        entry.history.compaction_in_flight = true;

        let names: Vec<String> = entry.active_skills.iter().cloned().collect();
        let skills_block =
            crate::skills::catalog::compaction_block(&crate::config::current().skills, &names);

        Some(CompactionSnapshot {
            session_id: session_id.to_string(),
            messages: entry.history.messages.clone(),
            turn_count: entry.history.turn_count,
            msg_len: entry.history.messages.len(),
            token_scale: entry.ledger.token_scale,
            started_at: entry.persistence.started_at,
            active_model: entry.active_model.clone(),
            skills_block,
        })
    })
}

/// Run the background compaction logic on a snapshot.
///
/// Structure:
/// 1. Async work (no lock): plan cut, build epoch, compact.
/// 2. Swap (lock once): staleness check → swap or discard.
/// 3. Persist (no lock): write session file.
async fn run_compaction(
    snapshot: &CompactionSnapshot,
    sessions: &SessionStore,
    config: &Config,
    spend: &crate::daemon::spend::SpendLedger,
) -> Result<(), String> {
    // Step 1: Async work — build the epoch with narrative.
    let context_window = config
        .resolve_model(snapshot.active_model.as_deref())
        .context_window();
    let budget = (context_window as u64 * config.compaction.target_pct as u64) / 100;
    let prior = epochs::read_epochs(&snapshot.session_id);

    // Plan the cut FIRST — the idempotency guard below compares against the
    // last turn of the span this build would actually drop, not the whole
    // snapshot (the dropped span never reaches the snapshot's final turn).
    let tail_start = crate::daemon::digest::planned_tail_start_by_budget(
        &snapshot.messages,
        budget,
        snapshot.token_scale,
    )
    .or_else(|| {
        crate::daemon::digest::synthesized_tail_start(
            &snapshot.messages,
            budget,
            snapshot.token_scale,
        )
    });

    let Some(tail_start) = tail_start else {
        // No viable cut — discard.
        clear_compaction_in_flight(sessions, &snapshot.session_id);
        return Ok(());
    };

    // Idempotency guard: if the most recent epoch already covers the last turn
    // of the span we would drop, a prior (possibly discarded) build already
    // recorded this epoch — skip to avoid a duplicate. Guarded on a non-zero
    // turn so histories without turn numbers don't spuriously skip everything.
    let dropped_last_turn = epochs::last_turn_of(&snapshot.messages[..tail_start]);
    if let Some(last_prior) = prior.last()
        && dropped_last_turn > 0
        && last_prior.turn_end >= dropped_last_turn
    {
        clear_compaction_in_flight(sessions, &snapshot.session_id);
        return Ok(());
    }

    // Build the epoch with narrative (this is the whole point of async).
    let span_start = prior
        .last()
        .map(|e| e.ts_end)
        .unwrap_or(snapshot.started_at);
    let span_end = chrono::Utc::now();

    // Narrative allowed here — this is the whole point of doing it in the
    // background — but still gated on the config flag so operators can disable
    // the model call entirely. The emergency (synchronous) path never sets it
    // (is_emergency = false here; see epoch_narrative_allowed).
    let narrative = if epoch_narrative_allowed(false, config.digest.narrative_enabled) {
        crate::daemon::digest::build_narrative_summary(
            &snapshot.messages[..tail_start],
            config.resolve_model(Some("digest")),
            config,
            spend,
        )
        .await
    } else {
        None
    };

    let record = epochs::EpochRecord {
        seq: prior.last().map(|e| e.seq + 1).unwrap_or(1),
        kind: "epoch".into(),
        turn_start: epochs::first_turn_of(&snapshot.messages[..tail_start]),
        turn_end: epochs::last_turn_of(&snapshot.messages[..tail_start]),
        ts_start: span_start,
        ts_end: span_end,
        msg_count: tail_start as u32,
        narrative,
        tally: epochs::tally_span(&snapshot.session_id, span_start, span_end),
        artifacts: epochs::scan_artifacts_span(span_start, span_end),
        covers: None,
    };
    epochs::append_epoch(&snapshot.session_id, &record);
    log_event(
        "epoch_created",
        serde_json::json!({
            "session": &snapshot.session_id,
            "seq": record.seq,
            "turns": [record.turn_start, record.turn_end],
            "msgs": record.msg_count,
        }),
    );

    // Opt-in memory extraction from the dropped span.
    let _ = epochs::extract_memories_from_epoch(
        &snapshot.session_id,
        &record,
        &snapshot.messages[..tail_start],
        config,
        spend,
    )
    .await;

    // Attempt chapter rollup.
    let _ = epochs::maybe_rollup(&snapshot.session_id, config, spend).await;

    // Render context block and compact.
    let chain = epochs::read_epochs(&snapshot.session_id);
    let env = config.context.environment.as_str();
    let host = crate::daemon::utils::daemon_hostname();
    let rendered = epochs::render_context_block(&chain);

    let compacted = epochs::compact_with_epochs(
        snapshot.messages.clone(),
        &rendered,
        &snapshot.skills_block,
        env,
        &host,
        record.turn_end as usize,
        tail_start,
    );

    // Repair the tail head for any orphan tool_results.
    let mut compacted = compacted;
    if 2 < compacted.len() {
        let tail = &mut compacted[2..];
        crate::daemon::digest::repair_tail_head(tail);
    }

    swap_and_persist_compacted(snapshot, sessions, compacted, record.seq);
    Ok(())
}

fn clear_compaction_in_flight(sessions: &SessionStore, session_id: &str) {
    with_sessions(sessions, |store| {
        if let Some(entry) = store.get_mut(session_id) {
            entry.history.compaction_in_flight = false;
        }
    });
}

fn swap_and_persist_compacted(
    snapshot: &CompactionSnapshot,
    sessions: &SessionStore,
    compacted: Vec<Message>,
    epoch_seq: u32,
) {
    // Step 2: Swap (lock once, synchronous). `with_sessions` takes a synchronous
    // closure, so no `.await` can occur while the guard is alive.
    let Some((before_len, after_len)) = with_sessions(sessions, |store| {
        // Staleness check: if the entry is gone, or turn_count/msg_len changed,
        // discard the compacted vec.
        let entry = store.get_mut(&snapshot.session_id)?;
        let h = &mut entry.history;
        if h.turn_count != snapshot.turn_count || h.messages.len() != snapshot.msg_len {
            // A turn ran while we worked — discard. Clear the flag so the next
            // turn's end can re-spawn with fresh data.
            h.compaction_in_flight = false;
            return None;
        }

        // Match — swap.
        let before_len = h.messages.len();
        let after_len = compacted.len();
        h.messages = compacted.clone();
        h.compaction_in_flight = false;
        h.pending_compaction_notice = Some(format!(
            "↩ Session history compacted in the background ({} → {} messages) — epoch {} recorded",
            before_len, after_len, epoch_seq,
        ));
        // The compacted head names the activated skills, so the model can
        // activate them again; clear only on an applied swap, never on a
        // discarded one (a discarded swap leaves the live instructions in
        // place, so the already-active note must keep working).
        entry.active_skills.clear();
        entry.persistence.dirty = true;
        Some((before_len, after_len))
    }) else {
        // Either the entry was evicted, or a turn ran while we worked. Both are
        // clean discards: the epoch record already appended describes real
        // history, and the next load simply has one epoch whose messages are
        // still in the working file.
        return;
    };

    // Step 3: Persist (no lock held).
    // File write outside the lock is safe: the per-turn append path only runs
    // during a turn, and a turn arriving now would have failed the staleness
    // check above — so no concurrent write can interleave.
    crate::daemon::session::write_session_file(&snapshot.session_id, &compacted);
    log_event(
        "compaction",
        serde_json::json!({
            "session": &snapshot.session_id,
            "msgs_before": before_len,
            "msgs_after": after_len,
            "mode": "background",
        }),
    );
    crate::daemon::stats::record_compaction(before_len, after_len);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai::Message;
    use crate::config::Config;
    use std::sync::LazyLock;

    static TEST_LEDGER: LazyLock<Arc<crate::daemon::spend::SpendLedger>> =
        LazyLock::new(|| Arc::new(crate::daemon::spend::SpendLedger::default()));

    fn test_ledger() -> &'static Arc<crate::daemon::spend::SpendLedger> {
        &TEST_LEDGER
    }
    use crate::daemon::session::SessionEntry;

    /// RAII test-home guard: holds `TEST_HOME_LOCK`, points `HOME` at a fresh
    /// tempdir, and restores it on drop — required for any test that drives
    /// `run_compaction` to completion (it writes epoch/session files under
    /// `~/.daemoneye`). Held across `.await` — fine on the current-thread test
    /// runtime (`#[tokio::test]` is single-threaded, so the !Send guard is ok).
    struct TestHome {
        _tmp: tempfile::TempDir,
        _lock: crate::TestHomeGuard,
        saved: Option<String>,
    }

    impl TestHome {
        fn new() -> Self {
            let lock = crate::test_home_guard();
            let saved = std::env::var("HOME").ok();
            let tmp = tempfile::tempdir().unwrap();
            unsafe {
                std::env::set_var("HOME", tmp.path());
            }
            Self {
                _tmp: tmp,
                _lock: lock,
                saved,
            }
        }
    }

    impl Drop for TestHome {
        fn drop(&mut self) {
            unsafe {
                match &self.saved {
                    Some(h) => std::env::set_var("HOME", h),
                    None => std::env::remove_var("HOME"),
                }
            }
        }
    }

    /// Build `n` alternating user/assistant messages with sequential turn
    /// numbers, so `first_turn_of`/`last_turn_of` and `next_clean_turn_start`
    /// find real boundaries.
    fn make_turn_msgs(n: usize) -> Vec<Message> {
        (0..n)
            .map(|i| Message {
                role: if i % 2 == 0 { "user" } else { "assistant" }.to_string(),
                content: format!("msg-{}", i),
                tool_calls: None,
                tool_results: None,
                turn: Some(i / 2),
            })
            .collect()
    }

    /// Config whose background compaction makes no model call (hermetic).
    fn hermetic_config() -> Config {
        let mut config = Config::default();
        config.digest.narrative_enabled = false;
        config
    }

    fn make_test_entry() -> SessionEntry {
        SessionEntry::new_interactive()
    }

    #[tokio::test(start_paused = true)]
    async fn background_swap_discards_on_new_turn() {
        let sessions: SessionStore = SessionStore::new();
        let session_id = "test-discard".to_string();
        let entry = make_test_entry();
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        // Simulate a snapshot with turn_count = 1, then bump to 2.
        with_sessions(&sessions, |store| {
            let entry = store.get_mut(&session_id).unwrap();
            entry.history.turn_count = 1;
            entry.history.messages.push(Message {
                role: "user".to_string(),
                content: "hello".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: None,
            });
        });

        // Take a snapshot (marks in-flight).
        let snapshot = try_snapshot(&session_id, &sessions).unwrap();
        assert_eq!(snapshot.turn_count, 1);

        // Simulate a new turn arriving — bump turn_count and msg_len.
        with_sessions(&sessions, |store| {
            let entry = store.get_mut(&session_id).unwrap();
            entry.history.turn_count = 2;
            entry.history.messages.push(Message {
                role: "assistant".to_string(),
                content: "world".to_string(),
                tool_calls: None,
                tool_results: None,
                turn: None,
            });
        });

        // Run compaction — should discard because turn_count changed.
        let config = Arc::new(Config::default());
        let result = run_compaction(&snapshot, &sessions, &config, test_ledger()).await;
        assert!(result.is_ok());

        // Verify: compaction_in_flight is cleared, messages untouched.
        with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).unwrap();
            assert!(!entry.history.compaction_in_flight);
            assert_eq!(entry.history.messages.len(), 2); // original 2 messages
            assert!(entry.history.pending_compaction_notice.is_none());
        });
    }

    #[tokio::test(start_paused = true)]
    async fn spawn_is_noop_when_in_flight() {
        let sessions: SessionStore = SessionStore::new();
        let session_id = "test-in-flight".to_string();
        let entry = make_test_entry();
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        // Mark as in-flight.
        with_sessions(&sessions, |store| {
            let entry = store.get_mut(&session_id).unwrap();
            entry.history.compaction_in_flight = true;
        });

        // spawn_compaction should be a no-op (doesn't spawn a task).
        // We verify by checking that the in-flight flag is unchanged.
        let config = Arc::new(Config::default());
        spawn_compaction(
            session_id.clone(),
            sessions.clone(),
            config,
            Arc::clone(test_ledger()),
        );

        // Yield so a task would get to run if one HAD been spawned.
        tokio::task::yield_now().await;

        // Flag should still be true — no task touched it.
        with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).unwrap();
            assert!(entry.history.compaction_in_flight);
        });
    }

    #[test]
    fn notice_delivered_next_turn() {
        // Pure state test: entry with a queued notice; the drain site returns it
        // and clears the field.
        let sessions: SessionStore = SessionStore::new();
        let session_id = "test-notice".to_string();
        let mut entry = make_test_entry();
        entry.history.pending_compaction_notice = Some("test notice".to_string());
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        // Drain the notice.
        let notice = with_sessions(&sessions, |store| {
            let entry = store.get_mut(&session_id).unwrap();
            entry.history.pending_compaction_notice.take()
        });

        assert_eq!(notice.as_deref(), Some("test notice"));

        // Verify the field is cleared.
        with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).unwrap();
            assert!(entry.history.pending_compaction_notice.is_none());
        });
    }

    #[tokio::test(start_paused = true)]
    async fn background_swap_applies_when_unchanged() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "swap-applies".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        entry.active_skills.insert("pdf".to_string());
        // `try_snapshot` sets this in production. The hand-built snapshot below
        // bypasses it, so set it here or the flag assertion is tautological.
        entry.history.compaction_in_flight = true;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            // Huge scale forces a budget cut regardless of the default context
            // window, so the MIN_TAIL floor lands the cut at len-4.
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: "## Available Skills\nActivate one with activate_skill when a task fits it.\n- pdf — Read PDFs.\n".to_string(),
        };

        let result = run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger()).await;
        assert!(result.is_ok());

        with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).unwrap();
            assert!(
                !entry.history.compaction_in_flight,
                "in-flight flag cleared"
            );
            assert!(
                entry.history.messages.len() < 32,
                "history compacted, got {}",
                entry.history.messages.len()
            );
            assert!(
                entry.history.pending_compaction_notice.is_some(),
                "notice queued for next turn"
            );
            assert!(
                entry.history.messages[0]
                    .content
                    .contains("- pdf — Read PDFs."),
                "slot 0 carries the skills block with the active skill's name: {}",
                entry.history.messages[0].content
            );
            assert!(
                entry.active_skills.is_empty(),
                "an applied swap clears the active-skills set"
            );
        });
        let recorded = epochs::read_epochs(&session_id);
        assert_eq!(recorded.len(), 1, "exactly one epoch recorded");
        assert!(
            recorded[0].narrative.is_none(),
            "narrative_enabled = false → no narrative"
        );
    }

    /// After an applied background swap, slot 0 names the session's active
    /// skill and the entry's `active_skills` set is empty — so a second
    /// `activate_skill` returns the full body again.
    #[tokio::test(start_paused = true)]
    async fn background_compaction_names_and_clears_the_active_skills() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "swap-skills".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        entry.active_skills.insert("pdf".to_string());
        entry.history.compaction_in_flight = true;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        // The snapshot as `try_snapshot` would take it: the skills block is
        // rendered before the async work, from the entry's set.
        let skills_block = crate::skills::catalog::compaction_block(
            &hermetic_config().skills,
            &["pdf".to_string()],
        );
        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block,
        };

        let result = run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger()).await;
        assert!(result.is_ok());

        with_sessions(&sessions, |store| {
            let entry = store.get(&session_id).unwrap();
            assert!(
                entry.history.messages[0].content.contains(
                    "Skills activated earlier in this session \
                         (their instructions may have been compacted away — \
                         call activate_skill again to reload one): pdf"
                ),
                "slot 0 names the active skill: {}",
                entry.history.messages[0].content
            );
            assert!(
                entry.active_skills.is_empty(),
                "the applied swap cleared the set, got {:?}",
                entry.active_skills
            );
        });
    }

    #[tokio::test(start_paused = true)]
    async fn swap_discards_when_turn_ran_during_build() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "swap-stale".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        entry.history.compaction_in_flight = true;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            // Huge scale forces a budget cut, so the build reaches the swap.
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: String::new(),
        };

        // A turn lands while the build is in flight — the snapshot is now stale.
        with_sessions(&sessions, |store| {
            store.get_mut(&session_id).unwrap().history.turn_count = 6;
        });

        let result = run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger()).await;
        assert!(result.is_ok());

        with_sessions(&sessions, |store| {
            let e = store.get(&session_id).unwrap();
            assert!(
                !e.history.compaction_in_flight,
                "the stale-branch discard must clear the in-flight flag"
            );
            assert_eq!(
                e.history.messages.len(),
                32,
                "a stale discard must leave the history untouched"
            );
        });
    }

    #[tokio::test(start_paused = true)]
    async fn epoch_build_idempotent_after_discard() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "idempotent".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: String::new(),
        };
        let config = hermetic_config();

        // First build: appends epoch #1 and swaps.
        run_compaction(&snapshot, &sessions, &config, test_ledger())
            .await
            .unwrap();
        assert_eq!(epochs::read_epochs(&session_id).len(), 1);

        // Restore the entry so the staleness check would PASS — isolating the
        // idempotency guard as the sole reason a second epoch is not created.
        with_sessions(&sessions, |store| {
            let e = store.get_mut(&session_id).unwrap();
            e.history.messages = msgs.clone();
            e.history.turn_count = 5;
            // In-flight, as `try_snapshot` would have left it before the build.
            e.history.compaction_in_flight = true;
        });

        // Second build over the same snapshot: the guard must skip it.
        run_compaction(&snapshot, &sessions, &config, test_ledger())
            .await
            .unwrap();
        assert_eq!(
            epochs::read_epochs(&session_id).len(),
            1,
            "no duplicate epoch after a re-run over the same snapshot"
        );

        with_sessions(&sessions, |store| {
            let e = store.get(&session_id).unwrap();
            assert!(
                !e.history.compaction_in_flight,
                "the idempotency-guard discard must clear the in-flight flag"
            );
        });
    }

    #[tokio::test(start_paused = true)]
    async fn swap_discards_on_evicted_entry() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "evicted".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: String::new(),
        };

        // Evict the entry before the swap. run_compaction builds the epoch on
        // the owned snapshot, then finds the entry gone at swap time.
        with_sessions(&sessions, |store| {
            store.remove(&session_id);
        });

        let result = run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger()).await;
        assert!(result.is_ok(), "clean discard, no panic");
        assert!(
            with_sessions(&sessions, |store| store.get(&session_id).is_none()),
            "evicted entry stays gone"
        );
    }

    #[test]
    fn emergency_path_skips_narrative_with_flag_on() {
        // The extreme-pressure (synchronous) path never builds a narrative,
        // even when the operator enabled it — the phase-08 negative case.
        assert!(!epoch_narrative_allowed(true, true));
        assert!(!epoch_narrative_allowed(true, false));
        // The background path respects the flag.
        assert!(epoch_narrative_allowed(false, true));
        assert!(!epoch_narrative_allowed(false, false));
    }

    #[tokio::test(start_paused = true)]
    async fn background_epoch_one_starts_at_session_start() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "epoch-one-start".to_string();
        let t0 = chrono::Utc::now() - chrono::Duration::hours(1);

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        entry.persistence.started_at = t0;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = try_snapshot(&session_id, &sessions).unwrap();
        run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger())
            .await
            .unwrap();

        let recorded = epochs::read_epochs(&session_id);
        assert_eq!(recorded.len(), 1, "one epoch recorded");
        assert_eq!(
            recorded[0].ts_start, t0,
            "epoch 1 must start at the session start, not at now"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn background_compaction_uses_the_session_model_window() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();

        let mut config = hermetic_config();
        let mut small = config.resolve_model(None).clone();
        small.context_window_tokens = Some(50);
        config.models.insert("small".to_string(), small);

        let msgs = make_turn_msgs(32);
        for (id, active) in [("small-window", Some("small")), ("default-window", None)] {
            let mut entry = make_test_entry();
            entry.history.messages = msgs.clone();
            entry.history.turn_count = 5;
            entry.active_model = active.map(String::from);
            with_sessions(&sessions, |store| {
                store.insert(id.to_string(), entry);
            });
        }

        let small_snap = try_snapshot("small-window", &sessions).unwrap();
        let default_snap = try_snapshot("default-window", &sessions).unwrap();

        run_compaction(&small_snap, &sessions, &config, test_ledger())
            .await
            .unwrap();
        run_compaction(&default_snap, &sessions, &config, test_ledger())
            .await
            .unwrap();

        let dropped = |id: &str| {
            epochs::read_epochs(id)
                .first()
                .map(|e| e.msg_count)
                .unwrap_or(0)
        };
        let small_count = dropped("small-window");
        let default_count = dropped("default-window");
        assert!(
            small_count > default_count,
            "the small-window session must drop more messages: small {} vs default {}",
            small_count,
            default_count
        );
    }

    #[tokio::test(start_paused = true)]
    async fn background_ack_names_the_tail_first_turn() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "ack-turn".to_string();

        let msgs = make_turn_msgs(32);
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: String::new(),
        };

        run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger())
            .await
            .unwrap();

        with_sessions(&sessions, |store| {
            let e = store.get(&session_id).unwrap();
            assert!(
                e.history.messages.len() < 32,
                "history compacted, got {}",
                e.history.messages.len()
            );
            let ack = e.history.messages[1].content.clone();
            assert!(
                !ack.contains("before turn 0"),
                "acknowledgement must not name turn 0: {ack}"
            );
            let n = e.history.messages[2]
                .turn
                .expect("tail message carries a turn");
            assert!(
                ack.contains(&format!("before turn {n}")),
                "acknowledgement must name turn {n}: {ack}"
            );
        });
    }

    /// A tail whose head has no turn (a history-sink notice is a turnless
    /// `user` message, and `next_clean_turn_start` accepts it as a cut) still
    /// names the first tail turn that exists (bug-07-1).
    #[tokio::test(start_paused = true)]
    async fn background_ack_skips_a_turnless_tail_head() {
        let _home = TestHome::new();
        let sessions: SessionStore = SessionStore::new();
        let session_id = "ack-turnless".to_string();

        // Users carry no turn; assistant i carries turn i * 10, so the
        // dropped span's `turn_end + 1` differs from the tail's first turn.
        let mut msgs = make_turn_msgs(32);
        for (i, m) in msgs.iter_mut().enumerate() {
            m.turn = if i % 2 == 0 { None } else { Some(i * 10) };
        }
        let mut entry = make_test_entry();
        entry.history.messages = msgs.clone();
        entry.history.turn_count = 5;
        entry.history.compaction_in_flight = true;
        with_sessions(&sessions, |store| {
            store.insert(session_id.clone(), entry);
        });

        let snapshot = CompactionSnapshot {
            session_id: session_id.clone(),
            messages: msgs.clone(),
            turn_count: 5,
            msg_len: msgs.len(),
            token_scale: 1e9,
            started_at: chrono::Utc::now(),
            active_model: None,
            skills_block: String::new(),
        };

        run_compaction(&snapshot, &sessions, &hermetic_config(), test_ledger())
            .await
            .unwrap();

        with_sessions(&sessions, |store| {
            let e = store.get(&session_id).unwrap();
            assert!(e.history.messages.len() < 32, "history compacted");
            assert!(
                e.history.messages[2].turn.is_none(),
                "tail head is turnless"
            );
            let n = e.history.messages[3]
                .turn
                .expect("the tail's second message carries a turn");
            let ack = &e.history.messages[1].content;
            assert!(
                ack.contains(&format!("before turn {n}.")),
                "acknowledgement must name the first tail turn {n}: {ack}"
            );
        });
    }
}
