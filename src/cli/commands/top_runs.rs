//! `top`'s run cache (M52 09b2): one entry per run log under
//! `var/log/runs/`, keyed by file name, so a refresh re-reads only what
//! changed. A finished log never changes, so it is read exactly once for
//! the whole live session; a running log is re-read only when its mtime or
//! length moved. The row list this replaces read every log, and read each
//! one twice, on every refresh — about half a second across 11,225 logs.
//!
//! The cache is `top`'s: `daemoneye run list` and `/runs` keep calling
//! [`crate::daemon::run::list_runs`] directly.

use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

use chrono::{DateTime, Utc};

use crate::daemon::run::{RunId, RunKind, RunState};

/// One cached run: what the file looked like when it was read, and what the
/// read produced.
struct CachedRun {
    id: RunId,
    mtime: Option<SystemTime>,
    len: u64,
    kind: RunKind,
    state: RunState,
    turns: u32,
    /// The instant the log's `RunStarted` carries.
    started: Option<DateTime<Utc>>,
}

/// One cached run as `refresh` returns it: the summary plus the start
/// instant and the file's mtime, the two facts the Runs row needs beside
/// the summary.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedRunRow {
    /// The run, parsed from the file stem.
    pub id: RunId,
    /// The kind the log's `RunStarted` recorded.
    pub kind: RunKind,
    /// The state the run's last `RunFinished` recorded, or `Running`.
    pub state: RunState,
    /// The highest `TurnStarted` turn the log carries.
    pub turns: u32,
    /// The instant the log's `RunStarted` carries, when it parsed.
    pub started: Option<DateTime<Utc>>,
    /// The file's mtime, when it could be read.
    pub modified: Option<DateTime<Utc>>,
}

/// The run cache for one `top` session.
#[derive(Default)]
pub struct RunCache {
    entries: HashMap<String, CachedRun>,
    /// Logs read once and found to carry no `RunStarted`, by the mtime and
    /// length they had then: read again only when either moves.
    undescribed: HashMap<String, (Option<SystemTime>, u64)>,
    /// How many files `refresh` has read, across its whole life. A test
    /// asserts a second refresh with nothing changed reads none.
    pub files_read: u64,
}

impl RunCache {
    /// List the run directory (metadata only), read every log whose mtime
    /// or length moved or that is not yet cached and not finished, drop the
    /// entries whose file is gone, and return every cached run newest
    /// first. A finished log is never re-read: it cannot change.
    pub fn refresh(&mut self) -> Vec<CachedRunRow> {
        let dir: PathBuf = crate::config::runs_dir();
        let Ok(entries) = std::fs::read_dir(&dir) else {
            self.entries.clear();
            return Vec::new();
        };
        let mut seen: HashMap<String, (Option<SystemTime>, u64)> = HashMap::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("jsonl") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
                continue;
            };
            let Ok(id) = RunId::parse(stem) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            seen.insert(stem.to_string(), (meta.modified().ok(), meta.len()));
            let finished = self
                .entries
                .get(stem)
                .is_some_and(|c| c.state.is_terminal());
            if finished {
                continue;
            }
            let stamp = (meta.modified().ok(), meta.len());
            let unchanged = self
                .entries
                .get(stem)
                .is_some_and(|c| (c.mtime, c.len) == stamp)
                || self.undescribed.get(stem) == Some(&stamp);
            if unchanged {
                continue;
            }
            let records = crate::daemon::run::read_turn_log(&id);
            self.files_read += 1;
            let Some(kind) = records.iter().find_map(|r| match &r.event {
                crate::daemon::run::TurnLogEvent::RunStarted { kind } => Some(kind.clone()),
                _ => None,
            }) else {
                // Not a run log we can describe: the same rule `list_runs`
                // applies. Remember its stamp so it is read again only when
                // it changes (a `RunStarted` may still land).
                self.entries.remove(stem);
                self.undescribed.insert(stem.to_string(), stamp);
                continue;
            };
            let state = records
                .iter()
                .rev()
                .find_map(|r| match &r.event {
                    crate::daemon::run::TurnLogEvent::RunFinished { state } => Some(state.clone()),
                    _ => None,
                })
                .unwrap_or(RunState::Running);
            let turns = records
                .iter()
                .filter_map(|r| match &r.event {
                    crate::daemon::run::TurnLogEvent::TurnStarted { turn } => Some(*turn),
                    _ => None,
                })
                .max()
                .unwrap_or(0);
            let started = records
                .iter()
                .find_map(|r| match &r.event {
                    crate::daemon::run::TurnLogEvent::RunStarted { .. } => {
                        Some(r.timestamp.clone())
                    }
                    _ => None,
                })
                .and_then(|ts| DateTime::parse_from_rfc3339(&ts).ok())
                .map(|dt| dt.with_timezone(&Utc));
            self.undescribed.remove(stem);
            self.entries.insert(
                stem.to_string(),
                CachedRun {
                    id,
                    mtime: meta.modified().ok(),
                    len: meta.len(),
                    kind,
                    state,
                    turns,
                    started,
                },
            );
        }
        let gone: Vec<String> = self
            .entries
            .keys()
            .filter(|k| !seen.contains_key(k.as_str()))
            .cloned()
            .collect();
        for k in gone {
            self.entries.remove(&k);
        }
        self.undescribed
            .retain(|k, _| seen.contains_key(k.as_str()));
        let mut rows: Vec<CachedRunRow> = self
            .entries
            .values()
            .map(|c| CachedRunRow {
                id: c.id.clone(),
                kind: c.kind.clone(),
                state: c.state.clone(),
                turns: c.turns,
                started: c.started,
                modified: c.mtime.map(DateTime::<Utc>::from),
            })
            .collect();
        rows.sort_by(|a, b| match (a.modified, b.modified) {
            (Some(a), Some(b)) => b.cmp(&a),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.id.as_str().cmp(b.id.as_str()),
        });
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::daemon::run::cancel::test_support::{HomeGuard, fresh_run_id};
    use crate::daemon::run::{TurnLogEvent, TurnLogRecord, append_turn_event};

    fn record(id: &RunId, event: TurnLogEvent) -> TurnLogRecord {
        TurnLogRecord {
            timestamp: "2026-11-08T12:00:00Z".to_string(),
            run_id: id.clone(),
            event,
        }
    }

    fn write_started(id: &RunId, kind: &RunKind) {
        append_turn_event(&record(id, TurnLogEvent::RunStarted { kind: kind.clone() }));
    }

    fn write_finished(id: &RunId) {
        append_turn_event(&record(
            id,
            TurnLogEvent::RunFinished {
                state: RunState::Complete,
            },
        ));
    }

    fn write_turn(id: &RunId, n: u32) {
        append_turn_event(&record(id, TurnLogEvent::TurnStarted { turn: n }));
    }

    fn chat_kind() -> RunKind {
        RunKind::Chat {
            session: "s1".into(),
        }
    }

    fn ids(runs: &[CachedRunRow]) -> Vec<&str> {
        runs.iter().map(|r| r.id.as_str()).collect()
    }

    #[test]
    fn the_run_cache_reads_a_finished_run_once() {
        let _guard = HomeGuard::new();
        let finished = fresh_run_id();
        let running = fresh_run_id();
        write_started(&finished, &chat_kind());
        write_turn(&finished, 1);
        write_finished(&finished);
        write_started(&running, &chat_kind());
        write_turn(&running, 1);

        let mut cache = RunCache::default();
        let first = cache.refresh();
        assert_eq!(ids(&first).len(), 2, "both logs listed: {first:?}");
        assert_eq!(cache.files_read, 2, "the first refresh reads both logs");

        let second = cache.refresh();
        assert_eq!(ids(&second).len(), 2, "nothing changed: both still listed");
        assert_eq!(
            cache.files_read, 2,
            "a second refresh with nothing changed reads no file"
        );

        write_turn(&running, 2);
        let third = cache.refresh();
        assert_eq!(cache.files_read, 3, "only the running log's file is read");
        let row = third
            .iter()
            .find(|r| r.id == running)
            .expect("the running run is still listed");
        assert_eq!(row.turns, 2, "the re-read summary shows the new turn");
        let finished_row = third
            .iter()
            .find(|r| r.id == finished)
            .expect("the finished run is still listed");
        assert_eq!(finished_row.state, RunState::Complete);

        // A finished log is never read again, even when its mtime moves.
        let path = crate::daemon::run::turn_log_file(&finished);
        std::fs::File::options()
            .append(true)
            .open(&path)
            .expect("open the finished log")
            .set_modified(SystemTime::now() + std::time::Duration::from_secs(60))
            .expect("move the finished log's mtime");
        cache.refresh();
        assert_eq!(
            cache.files_read, 3,
            "a finished log whose mtime moved is not read again"
        );
    }

    #[test]
    fn the_run_cache_reads_a_log_without_a_start_once() {
        let _guard = HomeGuard::new();
        let id = fresh_run_id();
        write_turn(&id, 1);
        let mut cache = RunCache::default();
        assert!(cache.refresh().is_empty(), "no RunStarted: not listed");
        assert!(cache.refresh().is_empty());
        assert_eq!(cache.files_read, 1, "an unchanged log is not read again");
        write_started(&id, &chat_kind());
        assert_eq!(ids(&cache.refresh()).len(), 1, "listed once it starts");
        assert_eq!(cache.files_read, 2);
    }

    #[test]
    fn the_run_cache_drops_a_deleted_log() {
        let _guard = HomeGuard::new();
        let kept = fresh_run_id();
        let deleted = fresh_run_id();
        write_started(&kept, &chat_kind());
        write_finished(&kept);
        write_started(&deleted, &chat_kind());
        write_finished(&deleted);

        let mut cache = RunCache::default();
        let first = cache.refresh();
        assert_eq!(ids(&first).len(), 2, "both logs listed: {first:?}");

        let path = crate::daemon::run::turn_log_file(&deleted);
        std::fs::remove_file(&path).expect("the log the first refresh listed");

        let second = cache.refresh();
        assert_eq!(
            ids(&second),
            vec![kept.as_str()],
            "an entry whose file is gone is dropped"
        );
    }
}
