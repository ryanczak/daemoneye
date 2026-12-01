//! Background index writer: one dedicated OS thread drains index jobs from a
//! bounded FIFO queue so producers (`log_event`, `append_archive_message`)
//! never block a Tokio worker on SQLite. Submitting never blocks — a full
//! queue drops the job (the index is derived, so a dropped row costs search
//! recall only) and counts it in `dropped`.

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

static WRITER: OnceLock<Arc<IndexWriter>> = OnceLock::new();

const QUEUE_CAPACITY: usize = 4096;

/// One unit of index work. Every job carries the database path resolved when
/// it was submitted, so the writer never re-reads `HOME`.
pub enum IndexJob {
    Event {
        db: PathBuf,
        segment: String,
        offset: u64,
        event: String,
        body: String,
    },
    Turn {
        db: PathBuf,
        session_id: String,
        turn: usize,
        offset: u64,
        body: String,
    },
    Archive {
        db: PathBuf,
        session_id: String,
        path: PathBuf,
    },
}

impl IndexJob {
    pub(crate) fn run(self) {
        let result = match self {
            IndexJob::Event {
                db,
                segment,
                offset,
                event,
                body,
            } => super::index_event_at(&db, &segment, offset, &event, &body),
            IndexJob::Turn {
                db,
                session_id,
                turn,
                offset,
                body,
            } => super::index_turn_at(&db, &session_id, turn, offset, &body),
            IndexJob::Archive {
                db,
                session_id,
                path,
            } => super::open_index_at(&db)
                .and_then(|conn| super::index_archive_file(&conn, &session_id, &path)),
        };
        if let Err(e) = result {
            log::warn!("index write failed: {e:#}");
        }
    }
}

pub struct IndexWriter {
    sender: Option<SyncSender<Job>>,
    dropped: AtomicUsize,
    handle: Option<std::thread::JoinHandle<()>>,
}

pub(crate) enum Job {
    Index(IndexJob),
    Flush(std::sync::mpsc::Sender<()>),
}

impl IndexWriter {
    pub fn new() -> Self {
        Self::with_capacity(QUEUE_CAPACITY)
    }

    /// Starts the `index-writer` thread. `Drop` on the returned writer waits
    /// for the thread to finish, so a test's writer is stopped before the
    /// test returns.
    pub fn with_capacity(capacity: usize) -> Self {
        let (sender, receiver) = sync_channel::<Job>(capacity);
        let handle = std::thread::Builder::new()
            .name("index-writer".to_string())
            .spawn(move || drain(receiver));
        match handle {
            Ok(handle) => Self {
                sender: Some(sender),
                dropped: AtomicUsize::new(0),
                handle: Some(handle),
            },
            // Without the thread every submit counts as dropped: the queue
            // closes when the closure (and its receiver) is dropped. The
            // index is derived, so the daemon keeps running without it.
            Err(e) => {
                log::error!("failed to start index-writer thread: {e}");
                Self {
                    sender: Some(sender),
                    dropped: AtomicUsize::new(0),
                    handle: None,
                }
            }
        }
    }

    /// Never blocks: a full queue drops the job, logs a warning, and counts
    /// it. The index is derived, so a dropped row costs search recall only.
    pub fn submit(&self, job: IndexJob) {
        self.submit_inner(Job::Index(job));
    }

    fn submit_inner(&self, job: Job) {
        let Some(sender) = self.sender.as_ref() else {
            self.dropped.fetch_add(1, Ordering::Relaxed);
            return;
        };
        match sender.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(job)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                log::warn!("index queue full; dropping an index job");
                drop(job);
            }
            Err(TrySendError::Disconnected(job)) => {
                self.dropped.fetch_add(1, Ordering::Relaxed);
                drop(job);
            }
        }
    }

    /// How many jobs were dropped because the queue was full (or the writer
    /// thread failed to start). Exposed for tests and diagnostics.
    #[cfg(test)]
    pub fn dropped(&self) -> usize {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Sends a marker through the queue and waits for the writer to reach it,
    /// up to `timeout`. Returns whether the marker was reached (and so
    /// whether every job submitted before it has been run).
    pub fn flush(&self, timeout: Duration) -> bool {
        let Some(sender) = self.sender.as_ref() else {
            return false;
        };
        let (done, wait) = std::sync::mpsc::channel::<()>();
        if sender.try_send(Job::Flush(done)).is_err() {
            return false;
        }
        // `done` is an unbounded channel, so the writer's send never blocks
        // on it; the recv times out against `timeout`.
        wait.recv_timeout(timeout).is_ok()
    }
}

impl Default for IndexWriter {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for IndexWriter {
    fn drop(&mut self) {
        // Dropping the sender closes the queue, so the drain loop finishes
        // what is queued and returns on Disconnected. The sender must go
        // BEFORE the join: fields drop only after `drop()` returns, so the
        // channel would never disconnect and `drain` would never exit.
        self.sender.take();
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

fn drain(receiver: Receiver<Job>) {
    // The queue closing (all senders dropped) ends the loop; jobs submitted
    // before the drop are drained first, because `recv` returns Disconnected
    // only once the channel is empty.
    while let Ok(job) = receiver.recv() {
        match job {
            Job::Index(index) => index.run(),
            Job::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}
/// Hand `job` to the installed writer, or run it on this thread when none is
/// installed (a CLI process, a unit test), as every index write ran before
/// the writer existed.
pub fn submit_or_run(job: IndexJob) {
    match installed_index_writer() {
        Some(writer) => writer.submit(job),
        None => job.run(),
    }
}

/// Build the `IndexJob::Event` for an event-log entry, filling in the
/// database path from `HOME` at call time, as `log_event` did.
pub(crate) fn event_job(entry: crate::events::EventIndexEntry) -> IndexJob {
    IndexJob::Event {
        db: crate::config::memory_index_path(),
        segment: entry.segment,
        offset: entry.offset,
        event: entry.event,
        body: entry.body,
    }
}

/// Index one event-log entry: submit to the installed writer, or run inline
/// when none is installed. This is the sink `main` installs.
pub fn index_event(entry: crate::events::EventIndexEntry) {
    submit_or_run(event_job(entry));
}

/// Install the process-wide writer. Called once, by `run_daemon`.
pub fn install_index_writer() {
    let _ = WRITER.set(Arc::new(IndexWriter::new()));
}

/// The installed writer, if any. When `None` (a CLI process, a test), index
/// jobs run inline on the caller's thread.
pub fn installed_index_writer() -> Option<&'static IndexWriter> {
    WRITER.get().map(Arc::as_ref)
}
