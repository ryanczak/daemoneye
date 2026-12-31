//! What a step's git tells about a worktree without changing it.

use std::collections::BTreeSet;
use std::path::Path;

use super::{StepTree, full};
use crate::factory::diffcheck::names_no_dependency;
use crate::factory::facts::PhaseSize;
use crate::factory::git_cmd::{lossy, run};

impl StepTree<'_> {
    /// What changed between two commits, for a reader. No attribute that a role
    /// wrote can make a text file count as a binary one.
    pub fn diff(&self, from: &str, to: &str) -> Result<String, String> {
        std::fs::write(self.own.join("info/attributes"), "* !diff\n")
            .map_err(|e| format!("cannot write the step's git attributes: {e}"))?;
        let args = [
            "diff-tree",
            "-r",
            "-p",
            "--no-renames",
            "--ignore-submodules=none",
            "--no-ext-diff",
            "--no-textconv",
            from,
            to,
        ];
        run(self.own_git().args(args), &args).map(|out| lossy(&out))
    }

    /// How much changed between two commits, without the file `except`. A binary
    /// file has no lines.
    pub fn size(&self, from: &str, to: &str, except: &Path) -> Result<PhaseSize, String> {
        let args = [
            "diff-tree",
            "-r",
            "-z",
            "--numstat",
            "--no-renames",
            "--no-ext-diff",
            "--no-textconv",
            from,
            to,
        ];
        let out = run(self.own_git().args(args), &args)?;
        let mut size = PhaseSize::default();
        for line in lossy(&out).split('\0') {
            let mut fields = line.splitn(3, '\t');
            let (Some(added), Some(removed), Some(name)) =
                (fields.next(), fields.next(), fields.next())
            else {
                continue;
            };
            if Path::new(name) == except {
                continue;
            }
            size.files += 1;
            size.added += added.parse::<usize>().unwrap_or(0);
            size.removed += removed.parse::<usize>().unwrap_or(0);
        }
        Ok(size)
    }

    /// The tracked files that differ from `start`: in `HEAD`, in the index or in
    /// the tree. Untracked files are left out: a reviewer's build may leave
    /// some. A rename counts as both names, and a name is the one on disk.
    pub fn changed_files(&self, start: &str) -> Result<Vec<String>, String> {
        let head = self
            .commit_at("HEAD")?
            .ok_or_else(|| "HEAD names no commit".to_string())?;
        let tree = self.snapshot(start, "-u")?;
        let mut files = BTreeSet::new();
        files.extend(self.names(start, &head)?);
        files.extend(self.names(start, &tree)?);
        files.extend(self.index_names(start)?);
        Ok(files.into_iter().collect())
    }

    /// Whether `commit` has a file or directory `name` at its top.
    pub fn holds(&self, commit: &str, name: &str) -> Result<bool, String> {
        self.shared(&["ls-tree", "--name-only", commit, "--", name])
            .map(|found| !found.is_empty())
    }

    /// Whether `path` is a manifest that `start` does not have and that surely
    /// names no dependency, read from the commit at `HEAD`. When it cannot be
    /// told, it is not.
    pub fn is_first_without_dependency(&self, start: &str, path: &str) -> bool {
        let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) else {
            return false;
        };
        if !matches!(self.holds(start, path), Ok(false)) {
            return false;
        }
        // Of a link, git has only where it leads: cargo reads what is there.
        let Ok(entry) = self.shared(&["ls-tree", "HEAD", "--", path]) else {
            return false;
        };
        let about = entry.split_once('\t').map_or("", |(about, _)| about);
        let [mode, "blob", id] = about.split(' ').collect::<Vec<_>>()[..] else {
            return false;
        };
        mode.starts_with("100")
            && self
                .shared(&["cat-file", "blob", id])
                .is_ok_and(|text| names_no_dependency(name, &text))
    }

    /// Whether the worktree still stands at `commit`: `HEAD` on `branch`, or on
    /// no branch when there is none, that very commit, and no tracked file
    /// changed. A new commit with the same files counts as a move.
    pub fn stands_at(&self, branch: Option<&str>, commit: &str) -> Result<bool, String> {
        Ok(self.symbolic("HEAD")? == branch.map(full)
            && self.commit_at("HEAD")?.as_deref() == Some(commit)
            && self.changed_files(commit)?.is_empty())
    }
}
