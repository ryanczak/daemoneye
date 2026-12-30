//! What goes into a step's sandbox, and bringing in what was done there.

use std::path::Path;

use super::{StepTree, nested_error};
use crate::factory::git_cmd::{nul_names, run, trimmed};

/// The branch of a bundle that has a step's work.
pub const WORK_BRANCH: &str = "refs/heads/factory-out";

/// Where the driver's own git directory keeps the two commits.
const START: &str = "refs/factory/start";
const WORK: &str = "refs/factory/work";

/// The branch of a bundle that has the worktree's files as they are.
pub const NOW_BRANCH: &str = "refs/factory/now";

/// A state of the worktree's files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    pub tree: String,
    pub commit: String,
}

impl StepTree<'_> {
    /// The tree of the worktree's files now: tracked and untracked, not
    /// ignored. `start` is the commit the step began at.
    pub fn files_now(&self, start: &str) -> Result<String, String> {
        self.snapshot(start, "-A")
    }

    /// A commit of `tree` for a sandbox that has `start`, and whether it had to
    /// be written to the git bundle `file`. No branch of the repository has it.
    pub fn give(&self, tree: &str, start: &str, file: &Path) -> Result<(Files, bool), String> {
        let files = |commit: &str| Files {
            tree: tree.to_string(),
            commit: commit.to_string(),
        };
        if tree == self.tree_of(start)? {
            return Ok((files(start), false));
        }
        let args = ["commit-tree", tree, "-p", start, "-m", "now"];
        let mut make = self.own_git();
        for who in ["AUTHOR", "COMMITTER"] {
            make.env(format!("GIT_{who}_NAME"), "factory")
                .env(format!("GIT_{who}_EMAIL"), "factory@factory.invalid");
        }
        let commit = trimmed(&run(make.args(args), &args)?);
        self.own(&["update-ref", NOW_BRANCH, &commit])?;
        let what = format!("{start}..{NOW_BRANCH}");
        let args = ["bundle", "create", "-q"];
        run(self.own_git().args(args).arg(file).arg(&what), &args)?;
        Ok((files(&commit), true))
    }

    /// The person's own ignore rules, which no file of the repository has: those
    /// of their ignore file, then those of `.git/info/exclude`, which win.
    pub fn own_rules(&self) -> String {
        let exclude = self.own.join("info/exclude");
        let files = self.excludes.iter().chain([&exclude]);
        let read = files.filter_map(|file| std::fs::read(file).ok());
        read.map(|text| String::from_utf8_lossy(&text).replace('\0', "") + "\n")
            .collect()
    }

    /// The files that the last [`take`](Self::take) brought in.
    pub fn taken(&self) -> Result<Files, String> {
        Ok(Files {
            tree: self.tree_of(WORK)?,
            commit: self.own(&["rev-parse", "--verify", WORK])?,
        })
    }

    /// Makes the worktree's files, which are those of the commit `start`, the ones of
    /// the work in `bundle`. Nothing is committed: what follows is the same
    /// as for a step that worked here.
    ///
    /// The bundle comes from code nobody has looked at. Git checks each object
    /// of it, and writes no file outside the worktree or into a `.git`.
    pub fn take(&self, bundle: &Path, start: &str) -> Result<(), String> {
        // Git wants what the bundle builds on to be on a ref.
        self.own(&["update-ref", START, start])?;
        let refs = format!("+{WORK_BRANCH}:{WORK}");
        let args = [
            "-c",
            "fetch.fsckObjects=true",
            "fetch",
            "--quiet",
            "--no-tags",
            "--no-auto-maintenance",
            "--no-write-fetch-head",
        ];
        run(self.own_git().args(args).arg(bundle).arg(refs), &args[2..])?;
        let raw = [
            "diff-tree",
            "-r",
            "-z",
            "--raw",
            "--no-renames",
            START,
            WORK,
        ];
        let changes = nul_names(&run(self.own_git().args(raw), &raw)?);
        for change in changes.chunks_exact(2) {
            // `:<old mode> <new mode> …`, then the name.
            if change[0].split(|b| *b == b' ').nth(1) == Some(b"160000") {
                return Err(nested_error(&change[1]));
            }
        }
        self.fill_index(START, "-u")?;
        self.own(&["read-tree", "--reset", "-u", WORK]).map(|_| ())
    }
}
