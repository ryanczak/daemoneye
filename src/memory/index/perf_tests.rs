//! Tests the phase-18 perf seams: one index connection per path, and the
//! once-per-path reconcile of an indefinitely empty corpus. The close and
//! count hooks are `#[cfg(test)]` items of the index module so the opened
//! count is read without touching production code paths.

use super::*;

/// Drop the process's cached index connection (if any) so the caller can
/// observe the next one being opened. Test-only.
#[test]
fn index_connection_is_opened_once_per_path() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let path = crate::config::memory_index_path();
    super::close_index_conn(&path);
    std::fs::remove_file(&path).ok();

    let after_first;
    {
        let _conn = open_index();
        after_first = super::index_open_attempts();
    }
    let cache_hit_probe;
    {
        let _conn = open_index();
        cache_hit_probe = super::index_open_attempts();
    }
    assert_eq!(
        cache_hit_probe, after_first,
        "the second open on the same path returns the cached connection, not a new one"
    );
}

#[test]
fn index_connection_follows_a_home_change() {
    let guard = crate::test_home_guard();
    let first = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", first.path()) };
    crate::config::Config::ensure_dirs().ok();
    std::fs::create_dir_all(crate::config::events_dir()).unwrap();
    crate::daemon::log_event("canary", serde_json::json!({"msg": "one home only"}));
    // Hold the connection across the HOME change so the slot cannot be
    // re-keyed by the next open; the next open under the second HOME should
    // see only the second HOME's database.
    let _hold = open_index().unwrap();

    let second = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", second.path()) };
    crate::config::Config::ensure_dirs().ok();
    let conn = open_index().unwrap();
    let hits: i64 = conn
        .query_row(
            "SELECT count(*) FROM events WHERE events MATCH 'canary'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    println!("legacy hits counted: {hits}");
    assert_eq!(
        hits, 0,
        "a second HOME's index never shows the first's events"
    );
    drop(conn);
    drop(_hold);
    drop(guard);
}

#[test]
fn an_empty_corpus_is_reconciled_once_per_path() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let before = super::corpus_reconcile_count();
    for _ in 0..3 {
        crate::memory::index::search_epochs("never compacted", 4);
    }
    let after = super::corpus_reconcile_count();
    assert_eq!(
        after - before,
        1,
        "an empty corpus reconciles once per path, not once per search"
    );
}

#[test]
fn index_connections_run_in_wal_with_a_busy_timeout() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // The cached connection.
    let conn = open_index().unwrap();
    let mode: String = conn
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        mode.to_lowercase(),
        "wal",
        "the cached connection must run in WAL, got {mode}"
    );
    let timeout: i64 = conn
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        timeout, 5000,
        "the cached connection must set a 5 s busy timeout, got {timeout}"
    );
    let synchronous: i64 = conn
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        synchronous, 1,
        "the cached connection must run synchronous=NORMAL (1), got {synchronous}"
    );
    drop(conn);

    // A transient connection: hold the slot, then open again.
    let held = open_index().unwrap();
    let transient = open_index().unwrap();
    let mode: String = transient
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        mode.to_lowercase(),
        "wal",
        "the transient connection must run in WAL, got {mode}"
    );
    let timeout: i64 = transient
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        timeout, 5000,
        "the transient connection must set a 5 s busy timeout, got {timeout}"
    );
    let synchronous: i64 = transient
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .unwrap();
    assert_eq!(
        synchronous, 1,
        "the transient connection must run synchronous=NORMAL (1), got {synchronous}"
    );
    drop(transient);
    drop(held);
}

#[test]
fn two_concurrent_index_writers_both_land() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let session_id = "wal-race".to_string();
    let writer_session = session_id.clone();

    // Hold a write transaction on one connection for ~300 ms — well under
    // the 5 s busy timeout — while a second thread writes through the
    // public API (it gets a transient connection because the slot is held).
    //
    // The holder takes its write transaction *before* spawning the writer so
    // the writer's commit genuinely lands inside the other connection's
    // write lock. The writer waits on its busy timeout and lands once the
    // holder commits. rusqlite's `Connection::open` already sets a 5 s busy
    // timeout, so this passes with or without `open_at`'s explicit one: it
    // guards the waiting, and the read-transaction test below guards WAL.
    let (held, writer) = {
        let mut held = open_index().unwrap();
        let conn: &mut rusqlite::Connection = &mut held;
        let tx = conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .unwrap();
        tx.execute(
            "INSERT INTO turns_map (session_id, turn, offset) VALUES (?1, ?2, ?3)",
            (&session_id, 0, 0),
        )
        .unwrap();
        let rid = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO turns (rowid, body) VALUES (?1, ?2)",
            (rid, "holder writes first"),
        )
        .unwrap();

        let writer = std::thread::Builder::new()
            .name("wal-second-writer".into())
            .spawn(move || {
                index_turn(&writer_session, 1, 1, "the second writer lands").unwrap();
            })
            .unwrap();

        std::thread::sleep(std::time::Duration::from_millis(300));
        tx.commit().unwrap();
        (held, writer)
    };
    drop(held);
    writer.join().unwrap();

    // Both rows are in the table afterwards.
    let conn = open_index().unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM turns_map WHERE session_id = ?1",
            (&session_id,),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count, 2,
        "a write during another connection's write transaction must wait, not fail"
    );
}

#[test]
fn a_write_lands_while_another_connection_holds_a_read_transaction() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    let session_id = "wal-reader".to_string();
    let writer_session = session_id.clone();

    // The holder opens a read transaction and keeps it open until the
    // writer reports back, bounded at 2 s (well under the 5 s busy timeout).
    // Under WAL the writer commits beside the open read. Under the old
    // `DELETE` journal it cannot commit until the reader's lock clears, so
    // the bounded wait times out first.
    let mut held = open_index().unwrap();
    let conn: &mut rusqlite::Connection = &mut held;
    let tx = conn.transaction().unwrap();
    let before: i64 = tx
        .query_row("SELECT count(*) FROM turns_map", [], |r| r.get(0))
        .unwrap();

    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let writer = std::thread::Builder::new()
        .name("wal-reader-writer".into())
        .spawn(move || {
            let r = index_turn(&writer_session, 1, 1, "lands beside a reader")
                .map_err(|e| format!("{e:#}"));
            let _ = done_tx.send(r);
        })
        .unwrap();

    let outcome = done_rx.recv_timeout(std::time::Duration::from_secs(2));
    tx.commit().unwrap();
    drop(held);
    writer.join().unwrap();

    assert!(
        matches!(outcome, Ok(Ok(()))),
        "the write must land while another connection holds a read transaction: {outcome:?}"
    );
    let conn = open_index().unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM turns_map WHERE session_id = ?1",
            (&session_id,),
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(before, 0, "the fresh index starts empty");
    assert_eq!(count, 1, "the writer's row is in the table afterwards");
}

#[test]
fn reconciling_an_empty_corpus_opens_no_new_connection() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // Warm the slot for this HOME, so the search below exercises the cached
    // connection path rather than the first-open path.
    {
        let _conn = open_index().unwrap();
    }
    let before = super::index_open_attempts();

    // The epochs corpus is empty, so the search reconciles it.
    let _hits = crate::memory::index::search_epochs("never compacted", 4);

    let after = super::index_open_attempts();
    assert_eq!(
        after, before,
        "a search that reconciles an empty corpus must not open a new database"
    );
}

#[test]
fn a_failed_reconcile_is_retried_on_the_next_search() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // Deterministic fault: drop the epochs table on the cached connection so
    // the rebuild's first statement (DELETE FROM epochs) errors. The slot is
    // not reopened during the reconcile, so the schema check does not
    // recreate the table, and no busy-timeout wait is involved.
    let conn = open_index().unwrap();
    conn.execute("DROP TABLE epochs", []).unwrap();
    drop(conn);

    let before = super::corpus_reconcile_count();
    let _hits = crate::memory::index::search_epochs("never compacted", 4);
    let after_first = super::corpus_reconcile_count();
    assert_eq!(
        after_first - before,
        1,
        "the first search attempts the reconcile"
    );

    let _hits = crate::memory::index::search_epochs("never compacted", 4);
    let after_second = super::corpus_reconcile_count();
    assert_eq!(
        after_second - after_first,
        1,
        "a failed reconcile must be retried on the next search, not recorded as done"
    );
}

#[test]
fn concurrent_first_opens_of_a_fresh_index_all_succeed() {
    let _guard = crate::test_home_guard();
    let tmp = tempfile::tempdir().unwrap();
    unsafe { std::env::set_var("HOME", tmp.path()) };
    crate::config::Config::ensure_dirs().ok();

    // A fresh database starts in the `DELETE` journal. Every connection that
    // opens it races to switch it to WAL, and the switch needs an exclusive
    // lock that SQLite does not wait on: the losers got `database is locked`
    // from the pragma, failed the open, and dropped their index write.
    // Ten fresh files per run, so one run sees the race nearly every time.
    let dir = crate::config::var_index_dir();
    std::fs::create_dir_all(&dir).unwrap();
    let openers = 8;
    let mut failures: Vec<String> = Vec::new();
    for round in 0..10 {
        let path = dir.join(format!("fresh-{round}.db"));
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(openers));
        let handles: Vec<_> = (0..openers)
            .map(|_| {
                let path = path.clone();
                let barrier = std::sync::Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    open_at(&path).map(drop).map_err(|e| format!("{e:#}"))
                })
            })
            .collect();
        failures.extend(handles.into_iter().filter_map(|h| h.join().unwrap().err()));
    }
    assert!(
        failures.is_empty(),
        "concurrent first opens of a fresh index must all succeed: {failures:?}"
    );
}
