//! Epoch storage — the append-only epoch file, its record types, and the
//! reader. The rollup, render and compaction logic lives in
//! `daemon::context::epochs`.

use crate::config;
use std::io::Write;
use std::path::PathBuf;

/// Cap on how many entries each list field of an EpochTally retains; the
/// paired `_count` field always carries the true total.
pub const TALLY_LIST_CAP: usize = 10;

/// Serializable per-span event tally. List fields are CAPPED at
/// `TALLY_LIST_CAP` entries; `_count` fields carry the true totals.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct EpochTally {
    pub commands_ok: u32,
    pub commands_fail: u32,
    pub failed_cmds: Vec<(String, i32)>, // capped
    pub files_edited_count: u32,
    pub files_edited: Vec<String>, // capped
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
    pub alerts_count: u32,
    pub alerts: Vec<String>, // capped
    pub ghost_starts: u32,
    pub ghost_completions: u32,
}

impl EpochTally {
    /// Element-wise merge: sum scalar fields, re-cap list fields at
    /// `TALLY_LIST_CAP`. The `_count` fields always carry the exact total.
    pub fn merge(&mut self, other: &EpochTally) {
        self.commands_ok += other.commands_ok;
        self.commands_fail += other.commands_fail;
        self.files_edited_count += other.files_edited_count;
        self.prompt_tokens += other.prompt_tokens;
        self.completion_tokens += other.completion_tokens;
        self.alerts_count += other.alerts_count;
        self.ghost_starts += other.ghost_starts;
        self.ghost_completions += other.ghost_completions;
        // Merge lists, re-capping at TALLY_LIST_CAP.
        self.failed_cmds.extend(other.failed_cmds.iter().cloned());
        self.failed_cmds.truncate(TALLY_LIST_CAP);
        self.files_edited.extend(other.files_edited.iter().cloned());
        self.files_edited.truncate(TALLY_LIST_CAP);
        self.alerts.extend(other.alerts.iter().cloned());
        self.alerts.truncate(TALLY_LIST_CAP);
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct EpochRecord {
    pub seq: u32,
    /// "epoch" now; "chapter" arrives in phase 06.
    pub kind: String,
    pub turn_start: u32, // 0 when unknown (legacy messages)
    pub turn_end: u32,
    pub ts_start: chrono::DateTime<chrono::Utc>,
    pub ts_end: chrono::DateTime<chrono::Utc>,
    pub msg_count: u32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub narrative: Option<String>,
    pub tally: EpochTally,
    /// "runbook:name" / "script:name" / "memory:key [category]" /
    /// "schedule:name (kind)" strings.
    pub artifacts: Vec<String>,
    /// Phase 06: seq range this chapter covers. None for plain epochs.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub covers: Option<(u32, u32)>,
}

/// `sessions_dir()/<id>.epochs.jsonl`.
pub fn epochs_file(id: &str) -> PathBuf {
    config::sessions_dir().join(format!("{}.epochs.jsonl", id))
}

/// Read the whole epoch chain in order; empty Vec on absent/unreadable file
/// (never errors — a missing chain is a fresh session). Skip malformed lines.
pub fn read_epochs(id: &str) -> Vec<EpochRecord> {
    let path = epochs_file(id);
    let Ok(file) = std::fs::File::open(&path) else {
        return Vec::new();
    };
    let reader = std::io::BufReader::new(file);
    use std::io::BufRead;
    let mut records = Vec::new();
    for line_result in reader.lines() {
        let Ok(line) = line_result else {
            continue;
        };
        let Ok(record): Result<EpochRecord, _> = serde_json::from_str(&line) else {
            continue;
        };
        records.push(record);
    }
    records
}

/// Append one record as a single JSON line. Append-only: open with
/// OpenOptions::new().create(true).append(true). NEVER truncate/rewrite.
/// WARN + non-fatal on failure (mirror `append_session_message`).
pub fn append_epoch(id: &str, rec: &EpochRecord) {
    use std::fs::OpenOptions;
    let path = epochs_file(id);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut masked = rec.clone();
    if let Some(n) = masked.narrative.as_mut() {
        *n = crate::ai::mask_sensitive(n);
    }
    for (cmd, _code) in masked.tally.failed_cmds.iter_mut() {
        *cmd = crate::ai::mask_sensitive(cmd);
    }
    for a in masked.artifacts.iter_mut() {
        *a = crate::ai::mask_sensitive(a);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        if let Ok(line) = serde_json::to_string(&masked) {
            if let Err(e) = writeln!(f, "{}", line) {
                log::warn!("Failed to append to epoch file {}: {}", path.display(), e);
            } else {
                // Index the epoch — compose the body the same way reconcile does.
                let mut body_parts: Vec<&str> = Vec::new();
                if let Some(ref narrative) = masked.narrative {
                    body_parts.push(narrative.as_str());
                }
                for (cmd, _) in &masked.tally.failed_cmds {
                    body_parts.push(cmd.as_str());
                }
                for art in &masked.artifacts {
                    body_parts.push(art.as_str());
                }
                let body = body_parts.join(" ");
                if let Err(e) =
                    crate::memory::index::index_epoch(id, masked.seq, &masked.kind, &body)
                {
                    log::warn!(
                        "epoch index update failed for session {} seq {}: {e:#}",
                        id,
                        masked.seq
                    );
                }
            }
        }
    } else {
        log::warn!("Failed to open epoch file {} for append", path.display());
    }
}
