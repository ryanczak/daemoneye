//! Tests for the background index writer: submit returns while the index is
//! held, a full queue drops and counts, flush reports a timeout, and the
//! archive append path indexes each concurrent writer's own line.

use std::time::{Duration, Instant};

use super::writer::{IndexJob, IndexWriter, event_job as event_entry_job};
use crate::memory::index;

/// Open a second connection to the test's index database and hold an
/// `IMMEDIATE` transaction on it for about `hold` seconds, so any other
/// writer waits. Joined before the test returns; far shorter than the 5 s
/// busy timeout. The schema is created first on a separate connection so the
/// holder never blocks on `ensure_schema`.
fn hold_index(db: &std::path::Path, hold: Duration) -> std::thread::JoinHandle<()> {
    let db = db.to_path_buf();
    // Bring the schema up first on this thread's own connection; a later
    // holder then only blocks on the write lock, never on the pragmas.
    let setup = db.clone();
    std::thread::spawn(move || {
        let conn = rusqlite::Connection::open(&setup).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        index::ensure_schema(&conn).unwrap();
    })
    .join()
    .unwrap();
    std::thread::spawn(move || {
        let conn = rusqlite::Connection::open(&db).unwrap();
        conn.busy_timeout(Duration::from_secs(5)).unwrap();
        conn.pragma_update(None, "journal_mode", "wal").unwrap();
        conn.execute_batch("BEGIN IMMEDIATE").unwrap();
        std::thread::sleep(hold);
        conn.execute_batch("COMMIT").unwrap();
    })
}

fn event_job(db: &std::path::Path, seq: usize) -> IndexJob {
    IndexJob::Event {
        db: db.to_path_buf(),
        segment: "events-test".to_string(),
        offset: seq as u64,
        event: "writer_canary".to_string(),
        body: format!("writer canary event {seq}"),
    }
}

#[test]
fn log_event_returns_while_the_index_is_held() {
    let (_home, _dir) = crate::test_home();
    crate::config::Config::ensure_dirs().ok();

    let seg = crate::config::current_event_segment_path();
    std::fs::create_dir_all(seg.parent().unwrap()).unwrap();
    let db = crate::config::memory_index_path();

    let holder = hold_index(&db, Duration::from_secs(1));
    // Let the holder take its IMMEDIATE transaction first.
    std::thread::sleep(Duration::from_millis(100));

    let writer = IndexWriter::new();
    let start = Instant::now();
    crate::events::log_event_via(
        Some(&|e| writer.submit(event_entry_job(e))),
        "writer_latency_canary",
        serde_json::json!({ "marker": "latency canary" }),
    );
    let elapsed = start.elapsed();
    assert!(
        elapsed < Duration::from_millis(300),
        "log_event blocked {elapsed:?} on a held index"
    );

    // The JSONL line is in the segment already, even though the index is
    // still held.
    let body = std::fs::read_to_string(&seg).unwrap();
    assert!(
        body.contains("latency canary"),
        "segment missing the line when log_event returned"
    );

    holder.join().unwrap();
    assert!(writer.flush(Duration::from_secs(5)), "writer never drained");

    let conn = index::open_index().unwrap();
    let count: i64 = conn
        .query_row("SELECT count(*) FROM events_map", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 1, "the event row is missing after flush");
    let offset: i64 = conn
        .query_row("SELECT offset FROM events_map", [], |r| r.get(0))
        .unwrap();
    let line = index::read_line_at_offset(&seg, offset as u64);
    assert!(line.contains("latency canary"), "wrong line at offset");
}

#[test]
fn a_full_queue_drops_and_counts() {
    let (_home, _dir) = crate::test_home();
    let db = crate::config::memory_index_path();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();
    let holder = hold_index(&db, Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(100));

    let writer = IndexWriter::with_capacity(1);
    let start = Instant::now();
    writer.submit(event_job(&db, 1));
    writer.submit(event_job(&db, 2));
    writer.submit(event_job(&db, 3));
    assert!(
        start.elapsed() < Duration::from_millis(300),
        "submit blocked on a full queue"
    );
    assert!(
        writer.dropped() >= 1,
        "no drop counted: {} ",
        writer.dropped()
    );
    holder.join().unwrap();
    let _ = writer.flush(Duration::from_secs(5));
}

#[test]
fn flush_reports_a_timeout() {
    let (_home, _dir) = crate::test_home();
    let db = crate::config::memory_index_path();
    std::fs::create_dir_all(db.parent().unwrap()).unwrap();

    let holder = hold_index(&db, Duration::from_secs(1));
    std::thread::sleep(Duration::from_millis(100));

    let writer = IndexWriter::new();
    writer.submit(event_job(&db, 1));
    assert!(
        !writer.flush(Duration::from_millis(100)),
        "flush reported success while the index was held"
    );
    holder.join().unwrap();
    assert!(writer.flush(Duration::from_secs(5)));
}

#[test]
fn concurrent_archive_appends_index_their_own_lines() {
    let (_home, _dir) = crate::test_home();
    crate::config::Config::ensure_dirs().ok();

    let session_id = "archive-race-canary";
    let writers = 4usize;
    let turns = 6usize;

    let handles: Vec<_> = (0..writers)
        .map(|w| {
            std::thread::spawn(move || {
                crate::HOLDS_HOME_GUARD.with(|c| c.set(true));
                for t in 0..turns {
                    let turn = w * turns + t;
                    let msg = crate::ai::Message {
                        role: "assistant".to_string(),
                        content: format!("turn {turn} archive canary from writer {w}"),
                        tool_calls: None,
                        tool_results: None,
                        turn: Some(turn),
                    };
                    crate::daemon::session::append_archive_message(session_id, &msg);
                }
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }

    let archive = crate::daemon::session::archive_file(session_id);
    let body = std::fs::read_to_string(&archive).unwrap();

    // Every line parses as one message.
    let mut lines = 0usize;
    for line in body.lines() {
        let msg: crate::ai::types::Message = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("line {lines} does not parse: {e}: {line}"));
        lines += 1;
        let _ = msg;
    }
    assert_eq!(lines, writers * turns, "wrong line count in the archive");

    // Every turns_map row reads back its own turn's message.
    let conn = index::open_index().unwrap();
    let count: i64 = conn
        .query_row(
            "SELECT count(*) FROM turns_map WHERE session_id = ?1",
            [session_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(
        count as usize,
        writers * turns,
        "missing turns_map rows: {count}"
    );
    let mut stmt = conn
        .prepare("SELECT turn, offset FROM turns_map WHERE session_id = ?1 ORDER BY turn")
        .unwrap();
    let rows: Vec<(i64, i64)> = stmt
        .query_map([session_id], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    for (turn, offset) in rows {
        let line = index::read_line_at_offset(&archive, offset as u64);
        let msg: crate::ai::types::Message = serde_json::from_str(&line)
            .unwrap_or_else(|e| panic!("row turn {turn} points at a bad line: {e}"));
        assert_eq!(
            msg.turn,
            Some(turn as usize),
            "row turn {turn} points at turn {:?}",
            msg.turn
        );
        assert!(
            line.contains(&format!("turn {turn} ")),
            "row turn {turn} points at another turn's line"
        );
    }
}
