//! Where the architect's commands run with the sandbox on. The step edits the
//! run's worktree on this host, and its commands run in a checkout that is
//! made the same as the worktree before each of them. What a command changes
//! there comes back in a takeover alone, as a git bundle: only data here, as
//! the executor's work is.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::ai::filter::mask_sensitive;
use crate::daemon::factory::executor_box::{FILE_BYTES, NotPacked};
use crate::daemon::factory::pool::CHECKOUT;
use crate::daemon::factory::sandbox::{FactorySandbox, succeeded};
use crate::daemon::utils::sh_single_quote;
use crate::factory::role_tools::CommandPlace;
use crate::factory::step_dir::StepDir;
use crate::factory::step_git::{Files, NOW_BRANCH, StepTree, WORK_BRANCH};
use crate::shell::sbx::{command_exec_args, stage_cp_args};

#[cfg(test)]
#[path = "work_box_tests.rs"]
mod tests;

/// The most seconds that each way may take.
const SYNC_SECS: &str = "600";

/// Makes the files of the checkout `$1` those of the commit `$3`, which the
/// bundle `$2` has when it is named, on its branch `$5`. `HEAD` is the step's
/// start `$4`, so git there says what it says in the worktree. An index of its
/// own knows the files as they are, so only what differs is written and a build
/// stays warm. Files that git ignores stay: they are the build's.
const BRING_SCRIPT: &str = r#"set -e
[ -z "$2" ] || trap 'rm -f "$2"' EXIT
cd "$HOME/$1"
[ -z "$2" ] || git fetch -q --no-tags "$2" "+$5:$5"
export GIT_INDEX_FILE="$PWD/.git/factory-index"
rm -f "$GIT_INDEX_FILE.lock" .git/index.lock
[ -f "$GIT_INDEX_FILE" ] || git read-tree "$4"
git add -u -- .
# A git repository that a command left there may be refused. The clean has it.
git add -A -- . 2>/dev/null || true
git read-tree --reset -u "$3"
git clean -q -f -f -d
unset GIT_INDEX_FILE
git reset -q "$4""#;

/// Packs what differs in the checkout `$1` from the commit `$2` as one commit
/// on `$4` into the bundle `$3`, of `$5` bytes at most. Prints `same` when
/// nothing does.
const PACK_SCRIPT: &str = r#"set -e
cd "$HOME/$1"
export GIT_INDEX_FILE="$PWD/.git/factory-index"
rm -f "$GIT_INDEX_FILE.lock"
git add -A -- .
tree=$(git write-tree)
if [ "$tree" = "$(git rev-parse "$2^{tree}")" ]; then
    echo same
    exit 0
fi
work=$(git -c user.name=factory -c user.email=factory@factory.invalid \
    commit-tree "$tree" -p "$2" -m work)
git update-ref "$4" "$work"
git bundle create -q "$3" "$2..$4"
[ "$(stat -c %s "$3")" -le "$5" ] || {
    rm -f "$3"
    echo "the changes are too large to bring back" >&2
    exit 1
}
echo changed"#;

/// The worktree that a step edits.
#[derive(Clone)]
pub struct Worktree {
    pub repo: PathBuf,
    pub path: PathBuf,
    /// The commit the step started from, which the sandbox has.
    pub start: String,
    pub run_dir: PathBuf,
    pub step: String,
    /// A directory on this host for the way in and out.
    pub work: PathBuf,
}

/// What is known of the sandbox's checkout.
#[derive(Default)]
struct Known {
    /// Files that it has as a commit.
    has: Option<Files>,
    /// Whether its files are those, and nothing ran since.
    is_at: bool,
}

/// An architect's commands, in a checkout that follows the worktree.
pub struct FollowsWorktree {
    sandbox: Arc<FactorySandbox>,
    worktree: Worktree,
    /// Whether what a command changes comes back.
    comes_back: bool,
    known: tokio::sync::Mutex<Known>,
}

impl FollowsWorktree {
    pub fn new(sandbox: Arc<FactorySandbox>, worktree: Worktree, comes_back: bool) -> Self {
        FollowsWorktree {
            sandbox,
            worktree,
            comes_back,
            known: tokio::sync::Mutex::default(),
        }
    }

    /// Makes the sandbox's files those of the worktree. Gives them.
    async fn bring(&self, known: &mut Known) -> Result<Files, String> {
        let bundle = self.worktree.work.join("now.bundle");
        let (has, file) = (known.has.clone(), bundle.clone());
        let (files, packed) = self
            .on_tree(move |tree, start| {
                let now = tree.files_now(start)?;
                match has {
                    Some(files) if files.tree == now => Ok((files, false)),
                    _ => tree.give(&now, start, &file),
                }
            })
            .await?;
        if known.is_at && known.has.as_ref() == Some(&files) {
            return Ok(files);
        }
        known.is_at = false;
        let mut inside = String::new();
        if packed {
            inside = format!("/tmp/{}.bundle", uuid::Uuid::new_v4());
            let from = bundle.to_string_lossy();
            let copied = self
                .sandbox
                .sbx(stage_cp_args(&from, self.sandbox.name(), &inside));
            let copied = succeeded(&copied.await);
            remove(&bundle);
            copied?;
        }
        let start = &self.worktree.start;
        let args = [CHECKOUT, &inside, &files.commit, start, NOW_BRANCH];
        self.script(BRING_SCRIPT, &args).await?;
        *known = Known {
            has: Some(files.clone()),
            is_at: true,
        };
        Ok(files)
    }

    /// Brings what a command changed since `base` into the worktree.
    async fn take_back(&self, known: &mut Known, base: &Files) -> Result<(), String> {
        let inside = format!("/tmp/{}.bundle", uuid::Uuid::new_v4());
        let most = FILE_BYTES.to_string();
        let args = [CHECKOUT, &base.commit, &inside, WORK_BRANCH, &most];
        let said = self.script(PACK_SCRIPT, &args).await?;
        if said.trim() == "same" {
            known.is_at = true;
            return Ok(());
        }
        let bundle = self.worktree.work.join("work.bundle");
        let out = self.sandbox.bring_out(&inside, &bundle, "changes").await;
        let name = self.sandbox.name();
        let rm = command_exec_args(name, &["rm", "-f", &inside], self.sandbox.opts());
        self.sandbox.sbx(rm).await;
        out.map_err(|e| match e {
            NotPacked::Lost(e) | NotPacked::Refused(e) => e,
        })?;
        let (file, from) = (bundle.clone(), base.commit.clone());
        let taken = self
            .on_tree(move |tree, _| tree.take(&file, &from).and_then(|()| tree.taken()))
            .await;
        remove(&bundle);
        *known = Known {
            has: Some(taken?),
            is_at: true,
        };
        Ok(())
    }

    async fn script(&self, script: &str, args: &[&str]) -> Result<String, String> {
        let argv = [&["timeout", SYNC_SECS, "bash", "-c", script, "bash"], args].concat();
        let argv = command_exec_args(self.sandbox.name(), &argv, self.sandbox.opts());
        let ran = self.sandbox.sbx(argv).await;
        succeeded(&ran).map(|()| ran.stdout)
    }

    /// Runs `work` on the worktree's git, off the runtime.
    async fn on_tree<T: Send + 'static>(
        &self,
        work: impl FnOnce(&StepTree<'_>, &str) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let of = self.worktree.clone();
        let done = tokio::task::spawn_blocking(move || {
            let dir = StepDir::open(&of.run_dir, &of.step).map_err(|e| e.to_string())?;
            let tree = StepTree::open(&of.repo, &of.path, &dir)?;
            work(&tree, &of.start)
        });
        done.await.map_err(|e| e.to_string())?
    }
}

fn remove(file: &Path) {
    if let Err(e) = std::fs::remove_file(file) {
        log::warn!("cannot remove {}: {e}", file.display());
    }
}

#[async_trait]
impl CommandPlace for FollowsWorktree {
    async fn run(&self, command: &str, limit: Duration) -> Result<(Option<i32>, String), String> {
        let mut known = self.known.lock().await;
        let base = self.bring(&mut known).await.map_err(|e| {
            let said = mask_sensitive(&e);
            format!("the command did not run: the sandbox did not get the worktree's files: {said}")
        })?;
        known.is_at = false;
        let command = format!("exec bash -c {}", sh_single_quote(command));
        let ran = self.sandbox.exec(CHECKOUT, &command, limit).await?;
        let mut output = ran.output;
        if self.comes_back
            && let Err(e) = self.take_back(&mut known, &base).await
        {
            let said = mask_sensitive(&e);
            output.push_str(&format!(
                "\n[factory: what this command changed did not come back into the worktree, and \
                 is dropped before the next one: {said}]\n"
            ));
        }
        Ok((ran.code, output))
    }
}
