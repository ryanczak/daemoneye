//! The step's git: where a step starts, what it leaves behind, and putting
//! the worktree back when a step is run again.
//!
//! A role can write the worktree, the repository's config, its hooks, its
//! index and its refs, so nothing here asks the repository what changed. The
//! files are compared through a git directory of the driver's own, kept in the
//! step's directory: it has its own index and config and shares only the
//! repository's object store. No filter, hook, diff program or fetch can run
//! through it, and no index flag or setting can hide a file. The repository
//! itself is reached only to read and move the run branch, through explicit
//! paths and full ref names.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::factory::git_cmd::{
    base_git, bounded, clear_shared_lock, failed, lossy, nul_names, own_excludes, read_plain,
    remove, run, same_path, trimmed,
};
use crate::factory::ignore_rules::rules_from_top;
use crate::factory::step_dir::StepDir;

/// The branch of the driver's own git directory, which never has a commit.
const OWN_HEAD: &str = "ref: refs/heads/none\n";

/// What a merge, pick, revert or rebase that is not finished keeps in a
/// worktree's git directory. A step with one is not committed.
const HALF_DONE: [&str; 6] = [
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
];

/// What else a step that was cut off can leave there, a bisect included.
const LEFT_OVER: [&str; 13] = [
    "index.lock",
    "HEAD.lock",
    "MERGE_MSG",
    "MERGE_MODE",
    "AUTO_MERGE",
    "REBASE_HEAD",
    "BISECT_LOG",
    "BISECT_NAMES",
    "BISECT_START",
    "BISECT_TERMS",
    "BISECT_EXPECTED_REV",
    "BISECT_ANCESTORS_OK",
    "BISECT_RUN",
];

/// A worktree of the person's repository, as one step's git sees it.
pub struct StepTree<'a> {
    worktree: PathBuf,
    /// The repository's shared git directory.
    common: PathBuf,
    /// The worktree's own directory under `<common>/worktrees/`.
    admin: PathBuf,
    /// The driver's git directory, inside the step's.
    own: PathBuf,
    /// The person's own ignore file, when they have one.
    excludes: Option<PathBuf>,
    dir: &'a StepDir,
}

impl<'a> StepTree<'a> {
    /// The linked worktree at `worktree` of the repository at `repo`. It is found
    /// from the repository's side: the worktree's `.git` file is not believed. A
    /// path that is not, or no longer leads to, a worktree of `repo` is an
    /// error.
    pub fn open(repo: &Path, worktree: &Path, dir: &'a StepDir) -> Result<StepTree<'a>, String> {
        let worktree = std::fs::canonicalize(worktree)
            .map_err(|e| format!("cannot open {}: {e}", worktree.display()))?;
        let ask = |args: &[&str]| run(base_git(repo).args(args), args).map(|out| trimmed(&out));
        let common = PathBuf::from(ask(&[
            "rev-parse",
            "--path-format=absolute",
            "--git-common-dir",
        ])?);
        let format = ask(&["rev-parse", "--show-object-format"])?;
        let admin = find_admin(&common, &worktree)?;
        let own = make_own_git(dir, &common, &format)
            .map_err(|e| format!("cannot make the step's git directory: {e}"))?;
        let excludes = own_excludes(|| base_git(repo))?;
        Ok(StepTree {
            worktree,
            common,
            admin,
            own,
            excludes,
            dir,
        })
    }

    /// The commit the step starts from. The first time, `HEAD` must be on
    /// `branch` and the tree must equal it — an untracked file counts, an
    /// ignored one does not — and the commit goes into `start.json`. When
    /// `start.json` is already there the step was cut off by a crash:
    /// [`restore`](Self::restore) puts the worktree back and the same commit is
    /// returned.
    pub fn begin(&self, branch: &str) -> Result<String, String> {
        if let Some(start) = self.dir.read_start().map_err(|e| e.to_string())? {
            self.restore(branch, &start)?;
            return Ok(start);
        }
        let head = self
            .on_branch(branch)
            .map_err(|e| format!("{e}; the worktree was left as it was"))?;
        let tree = self.snapshot(&head, "-A")?;
        // A change that is staged but undone in the file counts too, or it
        // would later pass for the step's.
        let mut dirty = self.names(&head, &tree)?;
        dirty.extend(self.index_names(&head)?);
        dirty.sort();
        dirty.dedup();
        if let Some(first) = dirty.first() {
            return Err(format!(
                "the worktree on {branch} is not clean: {}{}",
                name_up_to_three(&dirty),
                self.why_dirty(&head, first)
            ));
        }
        self.dir.write_start(&head).map_err(|e| e.to_string())?;
        Ok(head)
    }

    /// Puts the worktree back on `branch` at `start`, with no tracked change
    /// and no untracked file. Files that `start` ignores stay, since they are
    /// build caches, unless one stands where `start` has a file. Ignore files
    /// the step wrote or changed do not count.
    ///
    /// Nothing is lost: each state that differs from `start` (the files, the
    /// branch's commit, `HEAD`'s when it is elsewhere) is first written to the
    /// step's directory as a `dropped-<n>.patch` that applies on its own to a
    /// checkout of `start`. A state that cannot be written, such as a git
    /// repository inside the worktree, is an error and nothing is reset.
    pub fn restore(&self, branch: &str, start: &str) -> Result<(), String> {
        let link = self.worktree.join(".git");
        if std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_dir()) {
            return Err(format!(
                "{} is a repository of its own now; nothing was reset",
                self.worktree.display()
            ));
        }
        let mut saved = BTreeSet::new();
        let (start_tree, tree) = self
            .save_states(branch, start, &mut saved)
            .map_err(|e| format!("{e}; nothing was reset"))?;
        self.reset_files(start, &start_tree, tree, &mut saved)
            .map_err(|e| {
                let dir = self.dir.path().display();
                format!("the step's work is saved in {dir}, but {e}")
            })?;
        self.clear_unfinished(branch)
            .map_err(|e| format!("cannot clear what the step's git left: {e}"))?;
        if !self.linked() {
            // Never through a link the step put there.
            remove(&link)
                .and_then(|()| std::fs::File::create_new(&link))
                .and_then(|mut f| writeln!(f, "gitdir: {}", self.admin.display()))
                .map_err(|e| format!("cannot write {}: {e}", link.display()))?;
        }
        self.shared(&["symbolic-ref", "HEAD", &full(branch)])?;
        if self.commit_at(&full(branch))?.is_none() {
            // Git does not write over a broken ref, such as the empty file a
            // power loss leaves. Never a directory: other branches are in it.
            let _ = std::fs::remove_file(self.common.join(full(branch)));
        }
        self.shared(&["update-ref", "--no-deref", &full(branch), start])?;
        self.shared(&["read-tree", start])?;
        Ok(())
    }

    /// Writes a patch for each state that differs from `start`, and returns the
    /// trees of `start` and of the files. Resets nothing.
    fn save_states(
        &self,
        branch: &str,
        start: &str,
        saved: &mut BTreeSet<String>,
    ) -> Result<(String, String), String> {
        let start_tree = self.tree_of(start)?;
        let tree = self.all_files(start)?;
        // The files first, then each commit whose own state they no longer
        // have.
        let mut states = vec![tree.clone()];
        // A branch that points at another branch holds none of the step's own
        // commits: those are on the other one, which is left alone. When git
        // cannot tell, the commit is saved.
        if !matches!(self.symbolic(&full(branch)), Ok(Some(_)))
            && let Some(commit) = self.commit_at(&full(branch))?
        {
            states.push(self.tree_of(&commit)?);
        }
        if let Some(commit) = self.commit_at("HEAD")? {
            states.push(self.tree_of(&commit)?);
        }
        saved.insert(start_tree.clone());
        for state in states {
            if saved.insert(state.clone()) {
                self.save_patch(&start_tree, &state)?;
            }
        }
        Ok((start_tree, tree))
    }

    /// Makes the files, now as in `tree`, those of `start`. All that is not as
    /// `start` has it, and all that stands in the way of its files, is in
    /// `tree` and so in a patch.
    fn reset_files(
        &self,
        start: &str,
        start_tree: &str,
        mut tree: String,
        saved: &mut BTreeSet<String>,
    ) -> Result<(), String> {
        // Twice: once the attributes of `start` are back, a file that looked
        // the same through the step's can differ.
        for _ in 0..2 {
            if tree == start_tree {
                return Ok(());
            }
            if saved.insert(tree.clone()) {
                self.save_patch(start_tree, &tree)?;
            }
            self.own(&["read-tree", "-m", "-u", &tree, start_tree])?;
            tree = self.all_files(start)?;
        }
        let left = self.names(start, &tree)?;
        if left.is_empty() {
            return Ok(());
        }
        let left = name_up_to_three(&left);
        Err(format!("these files could not be put back: {left}"))
    }

    /// The commit everything the step left goes into: tracked and untracked,
    /// not ignored. It is the one commit after `start`: those the step made
    /// itself are dropped, so no file that came and went stays in the branch's
    /// history. When nothing differs from `start`, that is the commit. It
    /// is an error, and nothing is committed, when `HEAD` is not on `branch`,
    /// `start` is not an ancestor of it, a merge is unfinished, or the
    /// worktree holds a git repository. The author is the person's own git
    /// identity; without one, the error is git's.
    pub fn commit(&self, branch: &str, start: &str, message: &str) -> Result<String, String> {
        let head = self
            .on_branch(branch)
            .map_err(|e| format!("{e}; nothing was committed"))?;
        let ancestor = ["merge-base", "--is-ancestor", start, &head];
        let out = bounded(self.own_git().args(ancestor))?;
        match out.status.code() {
            Some(0) => {}
            Some(1) => {
                return Err(format!(
                    "{start} is not an ancestor of {branch}; nothing was committed"
                ));
            }
            _ => return Err(failed(&ancestor, &out)),
        }
        let tree = self.snapshot(&head, "-A")?;
        let commit = if tree == self.tree_of(start)? {
            start.to_string()
        } else {
            self.shared(&["commit-tree", &tree, "-p", start, "-m", message])?
        };
        self.shared(&["update-ref", "--no-deref", &full(branch), &commit, &head])?;
        self.shared(&["read-tree", &commit])?;
        Ok(commit)
    }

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

    /// The commit of `branch`, when the worktree is on it with nothing
    /// half-done.
    fn on_branch(&self, branch: &str) -> Result<String, String> {
        if !self.linked() {
            return Err("the worktree's .git no longer leads to its repository".to_string());
        }
        // Read to its end, so a branch that is another name for one shows too.
        match self.symbolic("HEAD")? {
            Some(name) if name == full(branch) => {}
            Some(name) => {
                let name = name.strip_prefix("refs/heads/").unwrap_or(&name);
                return Err(format!("HEAD is on {name}, not {branch}"));
            }
            None => return Err(format!("HEAD is detached, not on {branch}")),
        }
        if let Some(name) = HALF_DONE.iter().find(|n| self.admin.join(n).exists()) {
            return Err(format!("a merge, pick or rebase is unfinished ({name})"));
        }
        self.commit_at(&full(branch))?
            .ok_or_else(|| format!("{branch} has no commit"))
    }

    /// Whether the worktree's `.git` is a plain file that leads to its
    /// directory in the repository.
    fn linked(&self) -> bool {
        let link = self.worktree.join(".git");
        let target = read_plain(&link).unwrap_or_default();
        let target = target.trim_end().strip_prefix("gitdir: ");
        target.is_some_and(|t| same_path(&self.worktree.join(t), &self.admin))
    }

    /// The files of the worktree as a tree object: `base`'s index, then
    /// `git add` with `scope` (`-A` everything not ignored, `-u` only what
    /// `base` has). Changes no file.
    fn snapshot(&self, base: &str, scope: &str) -> Result<String, String> {
        self.fill_index(base, scope)?;
        if scope == "-A" {
            self.refuse_nested(&["ls-files", "-s", "-z"])?;
        }
        self.own(&["write-tree"])
    }

    fn fill_index(&self, base: &str, scope: &str) -> Result<(), String> {
        // From nothing, so every file is read and no flag or time hides one.
        remove_index(&self.own.join("index"))?;
        self.own(&["read-tree", base])?;
        self.own(&["add", scope, "--", "."]).map(|_| ())
    }

    /// The files of the worktree as a tree object, with everything a restore
    /// to `start` would remove or replace: what `start` has, each file its
    /// ignore rules do not cover, and each file that stands in the way of one
    /// of its own.
    fn all_files(&self, start: &str) -> Result<String, String> {
        // The step may have removed what `start` has beside a repository.
        self.refuse_nested(&["ls-tree", "-r", "-z", start])?;
        self.fill_index(start, "-u")?;
        let rules = self.own.join("start-ignore");
        std::fs::write(&rules, self.ignore_rules(start)?).map_err(|e| e.to_string())?;
        // The last file wins, as in git's own order.
        let mut ignore = Vec::new();
        let own_exclude = self.own.join("info/exclude");
        for file in self.excludes.iter().chain([&own_exclude, &rules]) {
            if file.is_file() {
                let mut arg = OsString::from("--exclude-from=");
                arg.push(file);
                ignore.push(arg);
            }
        }
        let mut found = self.untracked(&ignore)?;
        let tree = self.own(&["write-tree"])?;
        for gone in self.names_of("D", start, &tree)? {
            found.extend(self.in_the_way(&gone)?);
        }
        if let Some(nested) = found.iter().find(|name| name.ends_with(b"/")) {
            return Err(nested_error(&nested[..nested.len() - 1]));
        }
        let list = self.own.join("found");
        std::fs::write(&list, found.join(&0)).map_err(|e| e.to_string())?;
        let input = std::fs::File::open(&list).map_err(|e| e.to_string())?;
        let args = ["update-index", "-z", "--add", "--replace", "--stdin"];
        run(self.own_git().args(args).stdin(input), &args)?;
        self.refuse_nested(&["ls-files", "-s", "-z"])?;
        self.own(&["write-tree"])
    }

    /// The untracked files that `git ls-files` finds with `args`. A git
    /// repository is one name that ends in a slash.
    fn untracked(&self, args: &[OsString]) -> Result<Vec<Vec<u8>>, String> {
        let list = ["ls-files", "-o", "-z"];
        run(self.own_git().args(list).args(args), &list).map(|out| nul_names(&out))
    }

    /// The untracked files where `gone`, a file of `start`, belongs: a
    /// directory of its name, or a file with the name of a directory above it.
    fn in_the_way(&self, gone: &[u8]) -> Result<Vec<Vec<u8>>, String> {
        let gone = Path::new(OsStr::from_bytes(gone));
        let mut above: Vec<&Path> = gone.ancestors().collect();
        above.reverse();
        // The first of them is empty: the worktree itself.
        for path in above.into_iter().skip(1) {
            match std::fs::symlink_metadata(self.worktree.join(path)) {
                Ok(meta) if !meta.is_dir() => {
                    return Ok(vec![path.as_os_str().as_bytes().to_vec()]);
                }
                Ok(_) if path == gone => return self.untracked(&["--".into(), path.into()]),
                Ok(_) => {}
                Err(_) => break,
            }
        }
        Ok(Vec::new())
    }

    /// The rules of every `.gitignore` in `commit` as one ignore file for the
    /// top of the worktree.
    fn ignore_rules(&self, commit: &str) -> Result<Vec<u8>, String> {
        let args = ["ls-tree", "-r", "-z", commit];
        let out = run(self.own_git().args(args), &args)?;
        let mut files = Vec::new();
        for entry in nul_names(&out) {
            let Some(tab) = entry.iter().position(|b| *b == b'\t') else {
                continue;
            };
            let (about, name) = (String::from_utf8_lossy(&entry[..tab]), &entry[tab + 1..]);
            let dir = name.strip_suffix(b".gitignore");
            // Git follows no link here, so neither does this.
            if let Some(dir) = dir.filter(|d| d.is_empty() || d.ends_with(b"/"))
                && about.starts_with("100")
                && let Some(id) = about.split(' ').nth(2)
            {
                files.push((dir.to_vec(), id.to_string()));
            }
        }
        // A deeper file comes after the ones above it, and so wins.
        files.sort_by_key(|(dir, _)| dir.iter().filter(|b| **b == b'/').count());
        let mut rules = Vec::new();
        for (dir, id) in files {
            let args = ["cat-file", "blob", &id];
            rules.extend(rules_from_top(
                &dir,
                &run(self.own_git().args(args), &args)?,
            ));
        }
        Ok(rules)
    }

    /// Refuses a git repository among the files that `list`, a git command,
    /// prints with their modes. Its files would be lost: a tree has only its
    /// commit id, or, where it was made in a directory with tracked files, no
    /// word of it. A submodule nobody filled is no obstacle.
    fn refuse_nested(&self, list: &[&str]) -> Result<(), String> {
        let out = run(self.own_git().args(list), list)?;
        let mut seen = BTreeSet::new();
        for entry in nul_names(&out) {
            let Some(tab) = entry.iter().position(|b| *b == b'\t') else {
                continue;
            };
            let name = Path::new(OsStr::from_bytes(&entry[tab + 1..]));
            let filled = entry.starts_with(b"160000 ")
                && !self.behind_link(name)
                && std::fs::read_dir(self.worktree.join(name))
                    .is_ok_and(|mut entries| entries.next().is_some());
            if filled {
                return Err(nested_error(&entry[tab + 1..]));
            }
            for dir in name.ancestors().skip(1) {
                // The last is empty: the worktree itself.
                if dir.as_os_str().is_empty() || !seen.insert(dir.to_path_buf()) {
                    break;
                }
                let git = self.worktree.join(dir).join(".git");
                if std::fs::symlink_metadata(git).is_ok() && !self.behind_link(dir) {
                    return Err(nested_error(dir.as_os_str().as_bytes()));
                }
            }
        }
        Ok(())
    }

    /// Whether `name` is a link or below one, and so not in the worktree. To
    /// git a link is one file, wherever it leads.
    fn behind_link(&self, name: &Path) -> bool {
        // The last is empty: the worktree itself.
        name.ancestors()
            .filter(|path| !path.as_os_str().is_empty())
            .any(|path| self.worktree.join(path).is_symlink())
    }

    /// Writes the difference from `start` to `tree` as the next
    /// `dropped-<n>.patch`, after a check that it gives exactly `tree` back.
    fn save_patch(&self, start: &str, tree: &str) -> Result<(), String> {
        let path = self.dir.drop_patch_path(self.dir.next_drop_number());
        let tmp = path.with_extension("tmp");
        let written = self.write_checked(&tmp, start, tree).and_then(|()| {
            std::fs::File::open(&tmp)
                .and_then(|f| f.sync_all())
                .and_then(|()| std::fs::rename(&tmp, &path))
                .map_err(|e| e.to_string())
        });
        written.map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("cannot write {}: {e}", path.display())
        })
    }

    fn write_checked(&self, tmp: &Path, start: &str, tree: &str) -> Result<(), String> {
        let mut output = OsString::from("--output=");
        output.push(tmp);
        let args = [
            "diff-tree",
            "-r",
            "-p",
            "--binary",
            "--full-index",
            "--no-renames",
            // Else a `.gitmodules` in the worktree can hide one.
            "--ignore-submodules=none",
            "--no-ext-diff",
            "--no-textconv",
        ];
        run(
            self.own_git().args(args).arg(output).args([start, tree]),
            &args,
        )?;
        self.check_patch(tmp, start, tree)
    }

    /// Whether `patch` turns `start` into exactly `tree`.
    fn check_patch(&self, patch: &Path, start: &str, tree: &str) -> Result<(), String> {
        let index = self.own.join("check-index");
        let check = |args: &[&str], file: Option<&Path>| {
            let mut cmd = self.own_git();
            cmd.env("GIT_INDEX_FILE", &index).args(args).args(file);
            run(&mut cmd, args).map(|out| trimmed(&out))
        };
        remove_index(&index)?;
        check(&["read-tree", start], None)?;
        check(&["apply", "--cached", "--whitespace=nowarn"], Some(patch))?;
        if check(&["write-tree"], None)? != tree {
            return Err("the patch does not give the step's files back".to_string());
        }
        Ok(())
    }

    /// Removes the locks and the half-done merge or rebase of a step that was
    /// cut off.
    fn clear_unfinished(&self, branch: &str) -> std::io::Result<()> {
        remove(&self.common.join(format!("{}.lock", full(branch))))?;
        for name in HALF_DONE.iter().chain(&LEFT_OVER) {
            remove(&self.admin.join(name))?;
        }
        // The same in the reftable format, where the shared one is also taken
        // for the person's own refs.
        let lock = Path::new("reftable/tables.list.lock");
        remove(&self.admin.join(lock))?;
        clear_shared_lock(&self.common.join(lock))
    }

    /// The files that differ between two commits or trees.
    fn names(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let names = self.names_of("ACDMRTUXB", from, to)?;
        Ok(names.iter().map(|n| lossy(n)).collect())
    }

    /// Those of them that differ in one of the ways of `filter`, as git's
    /// `--diff-filter` has them.
    fn names_of(&self, filter: &str, from: &str, to: &str) -> Result<Vec<Vec<u8>>, String> {
        let filter = format!("--diff-filter={filter}");
        let args = [
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=none",
            &filter,
            from,
            to,
        ];
        run(self.own_git().args(args), &args).map(|out| nul_names(&out))
    }

    /// The files that differ between `base` and the worktree's own index.
    fn index_names(&self, base: &str) -> Result<Vec<String>, String> {
        let args = [
            "diff-index",
            "--cached",
            "-z",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=none",
            base,
        ];
        let out = run(self.shared_git().args(args), &args)?;
        Ok(nul_names(&out).iter().map(|n| lossy(n)).collect())
    }

    /// Why a file nobody touched can differ: a filter or a line-ending
    /// setting wrote it, and neither is used here.
    fn why_dirty(&self, head: &str, name: &str) -> &'static str {
        let args = ["check-attr", "-z", "filter", "--", name];
        let filter = run(self.own_git().args(args), &args)
            .ok()
            .and_then(|out| nul_names(&out).into_iter().nth(2));
        if filter.is_some_and(|f| f != b"unspecified" && f != b"unset") {
            return " (stored through a git filter such as Git LFS, which a factory run does not \
                    support)";
        }
        let blob = format!("{head}:{name}");
        let args = ["cat-file", "blob", &blob];
        let stored = run(self.own_git().args(args), &args);
        let path = self.worktree.join(name);
        let plain = std::fs::symlink_metadata(&path).is_ok_and(|m| m.is_file());
        if let (true, Ok(stored)) = (plain, stored)
            && let Ok(now) = std::fs::read(path)
            && now != stored
            && without_cr(&now) == without_cr(&stored)
        {
            return " (only its line endings differ, as core.autocrlf or a git attributes file \
                    outside the repository makes them; a factory run uses neither)";
        }
        ""
    }

    fn tree_of(&self, commit: &str) -> Result<String, String> {
        self.own(&["rev-parse", "--verify", &format!("{commit}^{{tree}}")])
    }

    /// The commit a ref of the repository names, or `None` when it names none.
    /// One that cannot be read is an error.
    fn commit_at(&self, name: &str) -> Result<Option<String>, String> {
        let Some(id) = self.answer(&["rev-parse", "--verify", "--quiet", name])? else {
            return Ok(None);
        };
        let kind = self
            .shared(&["cat-file", "-t", &id])
            .map_err(|e| format!("cannot read what {name} names: {e}"))?;
        if kind == "tree" || kind == "blob" {
            return Ok(None);
        }
        self.shared(&["rev-parse", "--verify", &format!("{id}^{{commit}}")])
            .map(Some)
    }

    /// The ref that `name` points at, or `None` when it holds a commit itself.
    fn symbolic(&self, name: &str) -> Result<Option<String>, String> {
        self.answer(&["symbolic-ref", "--quiet", name])
    }

    /// What a quiet git command on the repository prints, or `None` when it
    /// says no, which is exit code 1. Any other end is a failure.
    fn answer(&self, args: &[&str]) -> Result<Option<String>, String> {
        let out = bounded(self.shared_git().args(args))?;
        match out.status.code() {
            Some(0) => Ok(Some(trimmed(&out.stdout))),
            Some(1) => Ok(None),
            _ => Err(failed(args, &out)),
        }
    }

    fn own(&self, args: &[&str]) -> Result<String, String> {
        run(self.own_git().args(args), args).map(|out| trimmed(&out))
    }

    fn shared(&self, args: &[&str]) -> Result<String, String> {
        run(self.shared_git().args(args), args).map(|out| trimmed(&out))
    }

    /// Git through the driver's own directory: no config but its own.
    fn own_git(&self) -> Command {
        let mut cmd = base_git(&self.worktree);
        cmd.args(["-c", "core.attributesFile=/dev/null"]);
        // Always set, or git reads the one in its default place.
        let mut excludes = OsString::from("core.excludesFile=");
        excludes.push(self.excludes.as_deref().unwrap_or(Path::new("/dev/null")));
        cmd.arg("-c").arg(excludes);
        cmd.env("GIT_DIR", &self.own)
            .env("GIT_WORK_TREE", &self.worktree)
            .env("GIT_OBJECT_DIRECTORY", self.common.join("objects"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_LITERAL_PATHSPECS", "1");
        cmd
    }

    /// Git on the repository, for its refs, the worktree's index and the
    /// person's identity. It is never asked to read or write a file of the
    /// worktree.
    fn shared_git(&self) -> Command {
        let mut cmd = base_git(&self.worktree);
        cmd.env("GIT_DIR", &self.admin)
            .env("GIT_COMMON_DIR", &self.common)
            .env("GIT_WORK_TREE", &self.worktree);
        cmd
    }
}

/// The directory of `worktree` under `<common>/worktrees/`.
fn find_admin(common: &Path, worktree: &Path) -> Result<PathBuf, String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(common.join("worktrees"))
        .into_iter()
        .flatten()
        .flatten()
    {
        let admin = entry.path();
        let Ok(link) = read_plain(&admin.join("gitdir")) else {
            continue;
        };
        let checkout = admin.join(link.trim_end());
        if checkout.parent().is_some_and(|p| same_path(p, worktree)) {
            found.push(admin);
        }
    }
    match found.as_slice() {
        [admin] => Ok(admin.clone()),
        _ => Err(format!(
            "{} is not one worktree of {}",
            worktree.display(),
            common.display()
        )),
    }
}

/// Makes the driver's git directory, once for a step: the exclude file stays
/// as it was when the step began, so a step cannot hide files with it.
fn make_own_git(dir: &StepDir, common: &Path, format: &str) -> std::io::Result<PathBuf> {
    let own = dir.path().join("git");
    // An empty one is what a power loss can leave.
    if read_plain(&own.join("HEAD")).is_ok_and(|head| head == OWN_HEAD) {
        return Ok(own);
    }
    for name in ["info", "refs", "objects"] {
        std::fs::create_dir_all(own.join(name))?;
    }
    for name in ["info/exclude", "shallow"] {
        if common.join(name).is_file() {
            std::fs::write(own.join(name), std::fs::read(common.join(name))?)?;
        }
    }
    let extension = match format {
        "sha1" => String::new(),
        other => format!("[extensions]\n\tobjectFormat = {other}\n"),
    };
    let version = u8::from(!extension.is_empty());
    let config = format!(
        "[core]\n\trepositoryFormatVersion = {version}\n\tfileMode = true\n\tsymlinks = true\n{extension}"
    );
    std::fs::write(own.join("config"), config)?;
    // Last, so a directory that was cut off is made again.
    std::fs::write(own.join("HEAD"), OWN_HEAD)?;
    Ok(own)
}

fn full(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

fn without_cr(text: &[u8]) -> Vec<u8> {
    text.iter().copied().filter(|b| *b != b'\r').collect()
}

fn nested_error(name: &[u8]) -> String {
    format!(
        "{} is a git repository inside the worktree, and its files cannot be kept with the \
         run's; move it out or remove it",
        lossy(name)
    )
}

/// An index of the driver's own and the lock of a git that was killed.
fn remove_index(index: &Path) -> Result<(), String> {
    remove(index)
        .and_then(|()| remove(&index.with_extension("lock")))
        .map_err(|e| format!("cannot remove {}: {e}", index.display()))
}

fn name_up_to_three(items: &[String]) -> String {
    let shown = items.iter().take(3).cloned().collect::<Vec<_>>().join(", ");
    if items.len() > 3 {
        format!("{shown} and {} more", items.len() - 3)
    } else {
        shown
    }
}

#[cfg(test)]
#[path = "step_git_tests.rs"]
mod tests;
