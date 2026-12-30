//! What a person is shown beside the question of a parked run (M54 10d2): the
//! change it is about, the review that bounced it or the gates that failed.
//! Read from the run's record and its branch; nothing is written.

use std::path::Path;

use crate::ai::mask_sensitive;
use crate::factory::git_cmd::{base_git, lossy, run};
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
        text: cut(&mask_sensitive(&text)),
    };
    let changed = |title: &str, from: &str, to: &str, how: &str| {
        let text = diff(repo, from, to, how);
        piece(
            title,
            text.unwrap_or_else(|e| format!("cannot be shown: {e}")),
        )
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

/// What changed between two commits. No program or filter that a repository
/// names is run.
fn diff(repo: &Path, from: &str, to: &str, how: &str) -> Result<String, String> {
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
    let out = run(base_git(repo).args(args), &args)?;
    match out.is_empty() {
        true => Ok("no file changed".to_string()),
        false => Ok(lossy(&out)),
    }
}

/// The text's beginning, with what was left out said at its end.
fn cut(text: &str) -> String {
    let mut kept = String::new();
    let mut lines = text.lines().enumerate();
    for (taken, line) in lines.by_ref() {
        if taken == MOST_LINES || kept.len() + line.len() >= MOST_BYTES {
            let more = 1 + lines.count();
            kept.push_str(&format!("… {more} more lines"));
            return kept;
        }
        kept.push_str(line);
        kept.push('\n');
    }
    kept.trim_end().to_string()
}
