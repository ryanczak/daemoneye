//! The factory's counts for the chats' status bar: how many runs there are,
//! and how many wait for the person. Looked at every second while a chat is
//! attached, so a ledger is read again only when its file changed.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::SystemTime;

use super::FactoryRuns;
use crate::factory::state::{auto_resume_delay, fold};
use crate::factory::{RunId, ledger_path, read_ledger};
use crate::ipc::{FactoryCounts, Response};
use crate::util::UnpoisonExt;

type Stamp = (Option<SystemTime>, u64);

/// How a run stands by its ledger alone.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Standing {
    /// Finished, or not to be read.
    Over,
    Open,
    /// Parked, and nothing but an answer ends the park.
    Asks,
}

#[derive(Default)]
pub(super) struct Seen {
    ledgers: Mutex<BTreeMap<String, (Stamp, Standing)>>,
    pushed: Mutex<FactoryCounts>,
}

impl FactoryRuns {
    /// The counts as of now. Reads files.
    pub fn counts(&self) -> FactoryCounts {
        let mut ledgers = self.seen.ledgers.lock().unwrap_or_log();
        let mut found = BTreeMap::new();
        for entry in std::fs::read_dir(&self.root)
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = entry.file_name().to_string_lossy().into_owned();
            let Ok(run) = RunId::parse(&name) else {
                continue;
            };
            let ledger = ledger_path(&self.root, &run);
            let Ok(meta) = std::fs::metadata(&ledger) else {
                continue;
            };
            let stamp = (meta.modified().ok(), meta.len());
            let standing = match ledgers.get(&name) {
                Some((seen, standing)) if *seen == stamp => *standing,
                _ => standing(&ledger),
            };
            found.insert(name, (stamp, standing));
        }
        *ledgers = found;
        let mut counts = FactoryCounts::default();
        for (run, (_, standing)) in ledgers.iter() {
            if *standing != Standing::Over {
                counts.runs += 1;
            }
            // A live run has its answer, whatever its ledger says yet.
            if *standing == Standing::Asks && !self.is_live(run) {
                counts.needs_you += 1;
            }
        }
        counts
    }

    /// Hands `push` the counts when they are not the last ones it had.
    pub fn push_counts(&self, counts: FactoryCounts, push: impl FnOnce(&Response)) {
        let mut pushed = self.seen.pushed.lock().unwrap_or_log();
        if *pushed != counts {
            *pushed = counts;
            push(&Response::FactoryCounts(counts));
        }
    }

    /// Hands a chat that attaches the last counts. The lock keeps a newer
    /// push from arriving before them.
    pub fn greet_with_counts(&self, push: impl FnOnce(&Response)) {
        let pushed = self.seen.pushed.lock().unwrap_or_log();
        push(&Response::FactoryCounts(*pushed));
    }
}

fn standing(ledger: &std::path::Path) -> Standing {
    let folded = read_ledger(ledger)
        .map_err(|e| e.to_string())
        .and_then(|records| fold(&records));
    match folded {
        Ok(state) if state.finished || state.facts.is_none() => Standing::Over,
        Ok(state) if state.open_park.is_some() && auto_resume_delay(&state).is_none() => {
            Standing::Asks
        }
        Ok(_) => Standing::Open,
        Err(e) => {
            log::warn!("factory ledger {} not counted: {e}", ledger.display());
            Standing::Over
        }
    }
}
