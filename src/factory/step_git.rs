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
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::factory::step_dir::StepDir;

const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// What the driver's git gets of the daemon's environment: enough to find git
/// and the person's identity and ignore file, and no secret.
const GIT_ENV: [&str; 8] = [
    "PATH",
    "HOME",
    "XDG_CONFIG_HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
];

/// What an unfinished merge, rebase, cherry-pick, revert or bisect leaves in a
/// worktree's git directory.
const UNFINISHED: [&str; 10] = [
    "MERGE_HEAD",
    "MERGE_MSG",
    "MERGE_MODE",
    "AUTO_MERGE",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "REBASE_HEAD",
    "rebase-merge",
    "rebase-apply",
    "sequencer",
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
    /// The person's own ignore file, when their config names one.
    excludes: Option<OsString>,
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
        // Unset is exit 1, and git's own default place is used then.
        let excludes = bounded(base_git(repo).args([
            "config",
            "--global",
            "--type=path",
            "--get",
            "core.excludesFile",
        ]))?;
        let excludes = excludes
            .status
            .success()
            .then(|| OsStr::from_bytes(excludes.stdout.trim_ascii_end()).to_os_string());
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
        let dirty = self.names(&head, &tree)?;
        if let Some(first) = dirty.first() {
            return Err(format!(
                "the worktree on {branch} is not clean: {}{}",
                name_up_to_three(&dirty),
                self.filter_hint(first)
            ));
        }
        self.dir.write_start(&head).map_err(|e| e.to_string())?;
        Ok(head)
    }

    /// Puts the worktree back on `branch` at `start`, with no tracked change
    /// and no untracked file. Files that `start` ignores stay, since they are
    /// build caches.
    ///
    /// Nothing is lost: each state that differs from `start` (the branch's
    /// commit, `HEAD`'s when it is elsewhere, the files) is first written to
    /// the step's directory as a `dropped-<n>.patch` that applies on its own to
    /// a checkout of `start`. A state that cannot be written, such as a git
    /// repository inside the worktree, is an error and nothing is reset.
    pub fn restore(&self, branch: &str, start: &str) -> Result<(), String> {
        let link = self.worktree.join(".git");
        if std::fs::symlink_metadata(&link).is_ok_and(|m| m.is_dir()) {
            return Err(format!(
                "{} is a repository of its own now; nothing was reset",
                self.worktree.display()
            ));
        }
        let start_tree = self.tree_of(start)?;
        let mut tree = self.snapshot(start, "-A")?;
        // The files first, then each commit whose own state they no longer
        // have.
        let mut states = vec![tree.clone()];
        // A branch that points at another branch holds none of the step's own
        // commits: those are on the other one, which is left alone.
        if self.symbolic(&full(branch))?.is_none()
            && let Some(commit) = self.commit_at(&full(branch))?
        {
            states.push(self.tree_of(&commit)?);
        }
        if let Some(commit) = self.commit_at("HEAD")? {
            states.push(self.tree_of(&commit)?);
        }
        let mut saved = BTreeSet::from([start_tree.clone()]);
        for state in states {
            if saved.insert(state.clone()) {
                self.save_patch(&start_tree, &state)?;
            }
        }
        // The second round takes what only the step's ignore rules hid.
        let mut rounds = 0;
        while tree != start_tree {
            if rounds == 2 {
                return Err("the worktree changes while it is being restored".to_string());
            }
            rounds += 1;
            if saved.insert(tree.clone()) {
                self.save_patch(&start_tree, &tree)?;
            }
            // Refuses, before it writes, to replace a file that is not as
            // the patch has it.
            self.own(&["read-tree", "-m", "-u", &tree, &start_tree])?;
            tree = self.snapshot(start, "-A")?;
        }
        self.clear_unfinished(branch)
            .map_err(|e| format!("cannot clear what the step's git left: {e}"))?;
        std::fs::write(&link, format!("gitdir: {}\n", self.admin.display()))
            .map_err(|e| format!("cannot write {}: {e}", link.display()))?;
        self.shared(&["symbolic-ref", "HEAD", &full(branch)])?;
        self.shared(&["update-ref", "--no-deref", &full(branch), start])?;
        self.shared(&["read-tree", start])?;
        Ok(())
    }

    /// The commit everything the step left goes into: tracked and untracked,
    /// not ignored. With nothing to commit it returns the current `HEAD`. It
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
        if tree == self.tree_of(&head)? {
            return Ok(head);
        }
        let commit = self.shared(&["commit-tree", &tree, "-p", &head, "-m", message])?;
        self.shared(&["update-ref", "--no-deref", &full(branch), &commit, &head])?;
        self.shared(&["read-tree", &commit])?;
        Ok(commit)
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
        let args = [
            "diff-index",
            "--cached",
            "-z",
            "--name-only",
            "--no-renames",
            "--ignore-submodules=none",
            start,
        ];
        files.extend(nul_list(&run(self.shared_git().args(args), &args)?));
        Ok(files.into_iter().collect())
    }

    /// The commit of `branch`, when the worktree is on it with nothing
    /// half-done.
    fn on_branch(&self, branch: &str) -> Result<String, String> {
        let link = std::fs::read_to_string(self.worktree.join(".git")).unwrap_or_default();
        let target = link.trim_end().strip_prefix("gitdir: ").unwrap_or_default();
        if !same_path(&self.worktree.join(target), &self.admin) {
            return Err("the worktree's .git no longer leads to its repository".to_string());
        }
        match self.symbolic("HEAD")? {
            Some(name) if name == full(branch) => {}
            Some(name) => {
                let name = name.strip_prefix("refs/heads/").unwrap_or(&name);
                return Err(format!("HEAD is on {name}, not {branch}"));
            }
            None => return Err(format!("HEAD is detached, not on {branch}")),
        }
        if let Some(other) = self.symbolic(&full(branch))? {
            return Err(format!("{branch} is only another name for {other}"));
        }
        if let Some(name) = UNFINISHED
            .iter()
            .find(|n| n.ends_with("_HEAD") && self.admin.join(n).exists())
        {
            return Err(format!("a merge or pick is unfinished ({name})"));
        }
        self.commit_at(&full(branch))?
            .ok_or_else(|| format!("{branch} has no commit"))
    }

    /// The files of the worktree as a tree object: `base`'s index, then
    /// `git add` with `scope` (`-A` everything not ignored, `-u` only what
    /// `base` has). Changes no file.
    fn snapshot(&self, base: &str, scope: &str) -> Result<String, String> {
        // From nothing, so every file is read and no flag or time hides one.
        for name in ["index", "index.lock"] {
            remove(&self.own.join(name)).map_err(|e| e.to_string())?;
        }
        self.own(&["read-tree", base])?;
        self.own(&["add", scope, "--", "."])?;
        if scope == "-A" {
            self.refuse_nested()?;
        }
        self.own(&["write-tree"])
    }

    /// A git repository inside the worktree is in a tree only as a commit id,
    /// so its files would be lost. A submodule nobody filled is no obstacle.
    fn refuse_nested(&self) -> Result<(), String> {
        let args = ["ls-files", "-s", "-z"];
        let out = run(self.own_git().args(args), &args)?;
        for entry in out.split(|b| *b == 0).filter(|e| e.starts_with(b"160000 ")) {
            let Some(tab) = entry.iter().position(|b| *b == b'\t') else {
                continue;
            };
            let name = Path::new(OsStr::from_bytes(&entry[tab + 1..]));
            let filled = std::fs::read_dir(self.worktree.join(name))
                .is_ok_and(|mut entries| entries.next().is_some());
            if filled {
                return Err(format!(
                    "{} is a git repository inside the worktree, and its files cannot be kept \
                     with the run's; move it out or remove it",
                    name.display()
                ));
            }
        }
        Ok(())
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
            format!("cannot write {}: {e}; nothing was reset", path.display())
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
            "--no-ext-diff",
            "--no-textconv",
        ];
        run(
            self.own_git().args(args).arg(output).args([start, tree]),
            &args,
        )?;
        let index = self.own.join("check-index");
        let check = |args: &[&str], file: Option<&Path>| {
            let mut cmd = self.own_git();
            cmd.env("GIT_INDEX_FILE", &index).args(args).args(file);
            run(&mut cmd, args).map(|out| trimmed(&out))
        };
        remove(&index).map_err(|e| e.to_string())?;
        check(&["read-tree", start], None)?;
        check(&["apply", "--cached", "--whitespace=nowarn"], Some(tmp))?;
        if check(&["write-tree"], None)? != tree {
            return Err("the patch does not give the step's files back".to_string());
        }
        Ok(())
    }

    /// Removes the locks and the half-done merge or rebase of a step that was
    /// cut off.
    fn clear_unfinished(&self, branch: &str) -> std::io::Result<()> {
        remove(&self.common.join(format!("{}.lock", full(branch))))?;
        for name in ["index.lock", "HEAD.lock"].iter().chain(&UNFINISHED) {
            remove(&self.admin.join(name))?;
        }
        Ok(())
    }

    /// The files that differ between two commits or trees.
    fn names(&self, from: &str, to: &str) -> Result<Vec<String>, String> {
        let args = [
            "diff-tree",
            "-r",
            "-z",
            "--name-only",
            "--no-renames",
            from,
            to,
        ];
        run(self.own_git().args(args), &args).map(|out| nul_list(&out))
    }

    /// Why a file nobody touched can differ: its content on disk is a
    /// filter's, and no filter runs here.
    fn filter_hint(&self, name: &str) -> &'static str {
        let args = ["check-attr", "-z", "filter", "--", name];
        let value = run(self.own_git().args(args), &args)
            .ok()
            .and_then(|out| nul_list(&out).into_iter().nth(2));
        match value.as_deref() {
            None | Some("unspecified" | "unset") => "",
            Some(_) => {
                " (stored through a git filter such as Git LFS, which a factory run does not support)"
            }
        }
    }

    fn tree_of(&self, commit: &str) -> Result<String, String> {
        self.own(&["rev-parse", "--verify", &format!("{commit}^{{tree}}")])
    }

    /// The commit a ref of the repository names, or `None` when it names none.
    fn commit_at(&self, name: &str) -> Result<Option<String>, String> {
        let spec = format!("{name}^{{commit}}");
        let out = bounded(
            self.shared_git()
                .args(["rev-parse", "--verify", "--quiet", &spec]),
        )?;
        Ok(out.status.success().then(|| trimmed(&out.stdout)))
    }

    /// The ref that `name` points at, or `None` when it holds a commit itself.
    fn symbolic(&self, name: &str) -> Result<Option<String>, String> {
        let out = bounded(self.shared_git().args(["symbolic-ref", "--quiet", name]))?;
        Ok(out.status.success().then(|| trimmed(&out.stdout)))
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
        if let Some(excludes) = &self.excludes {
            let mut setting = OsString::from("core.excludesFile=");
            setting.push(excludes);
            cmd.arg("-c").arg(setting);
        }
        cmd.env("GIT_DIR", &self.own)
            .env("GIT_WORK_TREE", &self.worktree)
            .env("GIT_OBJECT_DIRECTORY", self.common.join("objects"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1");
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
        let Ok(link) = std::fs::read_to_string(admin.join("gitdir")) else {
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
    if own.join("HEAD").exists() {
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
    std::fs::write(own.join("HEAD"), "ref: refs/heads/none\n")?;
    Ok(own)
}

fn base_git(cwd: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(cwd)
        .env_clear()
        .envs(
            GIT_ENV
                .iter()
                .filter_map(|k| Some((k, std::env::var_os(k)?))),
        )
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .args(["-c", "core.hooksPath=/dev/null"])
        .args(["-c", "core.fsmonitor=false"])
        .args(["-c", "commit.gpgsign=false"]);
    cmd
}

fn bounded(cmd: &mut Command) -> Result<Output, String> {
    crate::process::bounded_output_with(cmd, GIT_TIMEOUT).map_err(|e| format!("git failed: {e}"))
}

fn run(cmd: &mut Command, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = bounded(cmd)?;
    if !out.status.success() {
        return Err(failed(args, &out));
    }
    Ok(out.stdout)
}

fn failed(args: &[&str], out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cut = text.len().min(2048);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let name = args.first().copied().unwrap_or_default();
    format!("git {name} failed: {}", text[..cut].trim_end())
}

fn full(branch: &str) -> String {
    format!("refs/heads/{branch}")
}

fn trimmed(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim_end().to_string()
}

fn nul_list(out: &[u8]) -> Vec<String> {
    out.split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(|name| String::from_utf8_lossy(name).into_owned())
        .collect()
}

fn same_path(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Removes a file or a directory; one that is not there is no error.
fn remove(path: &Path) -> std::io::Result<()> {
    let removed = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match removed {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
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
