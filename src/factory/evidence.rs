//! What a person is shown beside the question of a parked run (M54 10d2): the
//! change it is about, the review that bounced it or the gates that failed.
//! Read from the run's record and its branch; nothing is written.

use std::path::Path;

use crate::ai::mask_sensitive;
use crate::factory::git_cmd::{base_git, lossy, run_head};
use crate::factory::ledger::{OutcomeResult, ReviewVerdict};
use crate::factory::state::RunState;
use crate::ipc::FactoryEvidence;

#[cfg(test)]
#[path = "evidence_tests.rs"]
mod tests;

/// The most lines and bytes of one piece. A person who needs more has the
/// branch.
const MOST_LINES: usize = 400;
const MOST_BYTES: usize = 64 * 1024;

/// The most that is read of a change, whatever is on the branch.
const MOST_READ: usize = 256 * 1024;

/// Of a change that is not read whole, the last part is not shown: a secret
/// that begins in it may go on where nothing was read, and is not known for
/// one.
const UNSURE: usize = 64 * 1024;

const NOT_COUNTED: &str = "… and more, too long to be read here";

/// The evidence for the open park, masked and cut. `executor` is what the
/// executor said of a run that failed. Empty without a park, or when the
/// question says it all.
pub fn evidence(state: &RunState, executor: Option<String>) -> Vec<FactoryEvidence> {
    let (Some(_), Some(facts), Some((_, result))) =
        (&state.open_park, &state.facts, &state.last_result)
    else {
        return Vec::new();
    };
    let repo = Path::new(&facts.repo);
    let tip = format!("refs/heads/{}", facts.branch);
    let piece = |title: &str, text: String| FactoryEvidence {
        title: title.to_string(),
        text: cut(&mask_sensitive(&text), true),
    };
    let changed = |title: &str, from: &str, to: &str, how: &str| {
        let text = diff(repo, from, to, how).map(|(text, whole)| match whole {
            true => cut(&mask_sensitive(&text), true),
            false => cut(&masked_head(&text), false),
        });
        FactoryEvidence {
            title: title.to_string(),
            text: text.unwrap_or_else(|e| format!("cannot be shown: {}", mask_sensitive(&e))),
        }
    };
    match result {
        OutcomeResult::Proposed { start, .. } => {
            vec![changed("The change", start, &tip, "-p")]
        }
        OutcomeResult::MilestoneComplete => {
            vec![changed(
                "What the run changed",
                &facts.base_sha,
                &tip,
                "--stat=100",
            )]
        }
        OutcomeResult::Gates {
            passed: false,
            summary,
        } => vec![piece("The gates", summary.clone())],
        OutcomeResult::Reviewed {
            verdict: ReviewVerdict::Bounced,
            commit: Some(commit),
        } => vec![changed("The review", &format!("{commit}^"), commit, "-p")],
        OutcomeResult::Dispatched { .. } => executor
            .map(|said| piece("What the executor said", said))
            .into_iter()
            .collect(),
        _ => Vec::new(),
    }
}

/// What changed between two commits, and whether that is all of it. No program
/// or filter that a repository names is run.
fn diff(repo: &Path, from: &str, to: &str, how: &str) -> Result<(String, bool), String> {
    // The ledger's words, which must not read as options of git.
    if [from, to]
        .iter()
        .any(|rev| rev.is_empty() || rev.starts_with('-'))
    {
        return Err("the run's record names no commit".to_string());
    }
    let args = [
        "diff-tree",
        "-r",
        how,
        "--no-renames",
        "--no-ext-diff",
        "--no-textconv",
        from,
        to,
        "--",
    ];
    let (out, whole) = run_head(base_git(repo).args(args), &args, MOST_READ)?;
    match out.is_empty() {
        true => Ok(("no file changed".to_string(), true)),
        false => Ok((lossy(&out), whole)),
    }
}

/// The beginning of a text that goes on where it was not read, masked. It ends
/// where the mask of the text and that of its sure part begin to differ: there
/// the sure part ends, or a secret that goes on after it begins.
fn masked_head(text: &str) -> String {
    let mut sure = text.len().saturating_sub(UNSURE);
    while !text.is_char_boundary(sure) {
        sure -= 1;
    }
    let (all, part) = (mask_sensitive(text), mask_sensitive(&text[..sure]));
    let same = all.bytes().zip(part.bytes()).take_while(|(a, b)| a == b);
    let same = same.count();
    let lines = all.as_bytes()[..same].iter().rposition(|b| *b == b'\n');
    all[..lines.unwrap_or(0)].to_string()
}

/// The text's beginning, with what was left out said at its end. A text that
/// is not `whole` goes on where nobody counted.
fn cut(text: &str, whole: bool) -> String {
    let mut kept = String::new();
    let mut lines = text.lines().enumerate();
    for (taken, line) in lines.by_ref() {
        if taken == MOST_LINES || kept.len() + line.len() >= MOST_BYTES {
            let more = 1 + lines.count();
            kept.push_str(&match whole {
                true => format!("… {more} more lines"),
                false => NOT_COUNTED.to_string(),
            });
            return kept;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    if !whole {
        kept.push_str(NOT_COUNTED);
    }
    kept.trim_end().to_string()
}
