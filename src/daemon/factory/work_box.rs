//! Where the architect's and the executor's commands run with the sandbox on.
//! The step edits the run's worktree on this host, and its commands run in a
//! checkout that is made the same as the worktree before each of them. What a
//! command changes there comes back when the step writes code, as a git bundle.
//! It is only data here: it is never run, and no link in it is followed.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;

use crate::ai::filter::mask_sensitive;
use crate::daemon::factory::pool::CHECKOUT;
use crate::daemon::factory::sandbox::{FactorySandbox, succeeded};
use crate::daemon::utils::sh_single_quote;
use crate::factory::role_tools::CommandPlace;
use crate::factory::step_dir::StepDir;
use crate::factory::step_git::{Files, NOW_BRANCH, StepTree, WORK_BRANCH};
use crate::factory::stop::StopSignal;
use crate::shell::sbx::{cloud_first, command_exec_args, stage_cp_args};

#[cfg(test)]
#[path = "work_box_tests.rs"]
mod tests;

/// The most seconds that each way may take.
const SYNC_SECS: &str = "600";

/// The most bytes of one file that comes out.
const FILE_BYTES: u64 = if cfg!(test) { 1 << 20 } else { 1 << 30 };

/// The most bytes of the person's ignore rules that go in: one argument of a
/// command has a limit.
const RULES_BYTES: usize = 100_000;

/// What both ways begin with, in the checkout `$1` of a step that started at
/// `$2`. `$3` has the person's own ignore rules, and what a command left beside
/// them goes. `files` puts the files as they are into an index of its own,
/// which begins as the commit it is given. What the index knows of a file that
/// did not change stays, so only what differs is read and written. `again`
/// tries once more with the files opened to their owner: a command can leave
/// one that nothing can read or remove. Git only warns of a directory that it
/// cannot open, so the first try takes that for an error.
///
/// `share` notes the files of a commit that both sides have. From then on such
/// a file goes both ways, also when git ignores it by now: else a side would
/// take it for removed, or keep an old copy that comes back over a newer one.
/// The worktree's git does the same. Any other file that git ignores goes
/// neither way: it is the build's.
const SYNC_SCRIPT: &str = r#"set -eo pipefail
export LC_ALL=C
cd "$HOME/$1"
start=$2
rm -rf .git/info
mkdir -p .git/info
printf '%s' "$3" >.git/info/exclude
shift 3
export GIT_INDEX_FILE="$PWD/.git/factory-index"
g() { git -c core.excludesFile=/dev/null "$@"; }
files() {
    rm -f "$GIT_INDEX_FILE.lock" .git/index.lock
    g read-tree --reset "$1" || {
        rm -f "$GIT_INDEX_FILE"
        g read-tree "$1"
    } || return
    said=$(g add -A -- . 2>&1) && added=0 || added=$?
    # The shared files that are there, and that git ignores by now.
    g ls-files -z | sort -z | comm -z -13 - .git/factory-shared >.git/factory-hidden || return
    if [ -s .git/factory-hidden ]; then
        g ls-files -o -z 2>.git/factory-said | sort -z |
            comm -z -12 - .git/factory-hidden | g update-index -z --add --stdin || return
        said+=$(cat .git/factory-said)
    fi
    printf '%s\n' "$said" >&2
    case $said in
    *"could not open directory"*) [ -n "$opened" ] || return 1 ;;
    esac
    return "$added"
}
share() {
    touch .git/factory-shared
    g ls-tree -r -z --name-only "$1" |
        sort -z -u -o .git/factory-shared - .git/factory-shared
}
opened=
again() {
    "$@" 2>/dev/null || {
        chmod -R u+rwX . || true
        opened=yes
        "$@"
    }
}
"#;

/// Makes the files those of the commit `$1`, which the bundle `$2` has when it
/// is named, on its branch `$3`. `$4` is the last commit that both sides had.
/// `HEAD` is the step's start, so git there says
/// what it says in the worktree. Files that git ignores stay: they are the
/// build's.
const BRING_SCRIPT: &str = r#"[ -z "$2" ] || {
    trap 'rm -f "$2"' EXIT
    git fetch -q --no-tags --no-auto-maintenance "$2" "+$3:$3"
}
share "$start"
share "$4"
share "$1"
bring() {
    # A git repository that a command left there may be refused. The next line
    # has what is then not up to date, and the clean has the rest.
    files "$start" || [ -n "$opened" ] || return
    g read-tree --reset -u "$1" && g clean -q -f -f -d
}
again bring "$1"
unset GIT_INDEX_FILE
git reset -q "$start""#;

/// Packs what differs from the commit `$1` as one commit on `$3` into the
/// bundle `$2`, of `$4` bytes at most. Prints `same` when nothing does.
/// The commit is not shared yet: the worktree may not get it.
const PACK_SCRIPT: &str = r#"share "$1"
again files "$1"
tree=$(git write-tree)
if [ "$tree" = "$(git rev-parse "$1^{tree}")" ]; then
    echo same
    exit 0
fi
work=$(git -c user.name=factory -c user.email=factory@factory.invalid \
    commit-tree "$tree" -p "$1" -m work)
git update-ref "$3" "$work"
git bundle create -q "$2" "$1..$3"
[ "$(stat -c %s "$2")" -le "$4" ] || {
    rm -f "$2"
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

impl Worktree {
    /// Runs `work` on the worktree's git, off the runtime.
    pub async fn on_tree<T: Send + 'static>(
        &self,
        work: impl FnOnce(&StepTree<'_>, &str) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        let of = self.clone();
        let done = tokio::task::spawn_blocking(move || {
            let dir = StepDir::open(&of.run_dir, &of.step).map_err(|e| e.to_string())?;
            let tree = StepTree::open(&of.repo, &of.path, &dir)?;
            work(&tree, &of.start)
        });
        done.await.map_err(|e| e.to_string())?
    }
}

/// What is known of the sandbox's checkout.
#[derive(Default)]
struct Known {
    /// Files that it has as a commit.
    has: Option<Files>,
    /// Whether its files are those, and nothing ran since.
    is_at: bool,
}

/// A step's commands, in a checkout that follows the worktree.
pub struct FollowsWorktree {
    sandbox: Arc<FactorySandbox>,
    worktree: Worktree,
    /// Whether what a command changes comes back.
    comes_back: bool,
    known: tokio::sync::Mutex<Known>,
    rules: tokio::sync::OnceCell<String>,
    stop: StopSignal,
}

impl FollowsWorktree {
    pub fn new(sandbox: Arc<FactorySandbox>, worktree: Worktree, comes_back: bool) -> Self {
        FollowsWorktree {
            sandbox,
            worktree,
            comes_back,
            known: tokio::sync::Mutex::default(),
            rules: tokio::sync::OnceCell::new(),
            stop: StopSignal::default(),
        }
    }

    /// The same, whose commands end when `stop` is set. The way of the files
    /// does not: half of it would be neither state.
    pub fn that_stops_at(mut self, stop: StopSignal) -> Self {
        self.stop = stop;
        self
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
        let last = known
            .has
            .as_ref()
            .map_or(&self.worktree.start, |f| &f.commit);
        let args = [&files.commit, &inside, NOW_BRANCH, last];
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
        let args = [&base.commit, &inside, WORK_BRANCH, &most];
        let said = self.script(PACK_SCRIPT, &args).await?;
        if said.trim() == "same" {
            known.is_at = true;
            return Ok(());
        }
        let bundle = self.worktree.work.join("work.bundle");
        let out = self.bring_out(&inside, &bundle).await;
        let name = self.sandbox.name();
        let rm = command_exec_args(name, &["rm", "-f", &inside], self.sandbox.opts());
        self.sandbox.sbx(rm).await;
        out?;
        let (file, from) = (bundle.clone(), base.commit.clone());
        let taken = self
            .on_tree(move |tree, _| tree.take_back(&file, &from))
            .await;
        remove(&bundle);
        *known = Known {
            has: Some(taken?),
            is_at: true,
        };
        Ok(())
    }

    /// Copies the sandbox's file `inside` to `to`. Only a plain file of a size
    /// that is allowed comes out.
    async fn bring_out(&self, inside: &str, to: &Path) -> Result<(), String> {
        let name = self.sandbox.name();
        let mut copy = cloud_first(name);
        let from = format!("{name}:{inside}");
        copy.extend(["cp".to_string(), from, to.to_string_lossy().into_owned()]);
        // One of an earlier try, which a copy could go into.
        let _ = std::fs::remove_file(to);
        succeeded(&self.sandbox.sbx(copy).await)?;
        let meta = std::fs::symlink_metadata(to).map_err(|e| format!("the changes: {e}"))?;
        if !meta.is_file() || meta.len() > FILE_BYTES {
            let _ = std::fs::remove_file(to);
            return Err("what came out is not a plain file, or too large".to_string());
        }
        Ok(())
    }

    async fn script(&self, script: &str, args: &[&str]) -> Result<String, String> {
        let rules = self.rules().await?;
        let script = format!("{SYNC_SCRIPT}{script}");
        let start = &self.worktree.start;
        let call = ["timeout", SYNC_SECS, "bash", "-c", &script, "bash"];
        let argv = [&call, &[CHECKOUT, start, rules][..], args].concat();
        let argv = command_exec_args(self.sandbox.name(), &argv, self.sandbox.opts());
        let ran = self.sandbox.sbx(argv).await;
        succeeded(&ran).map(|()| ran.stdout)
    }

    /// The person's own ignore rules, read once for the step.
    async fn rules(&self) -> Result<&str, String> {
        let read = || async {
            let mut rules = self.on_tree(|tree, _| Ok(tree.own_rules())).await?;
            if rules.len() > RULES_BYTES {
                log::warn!("the sandbox gets none of the person's ignore rules: too many");
                rules.clear();
            }
            Ok(rules)
        };
        self.rules.get_or_try_init(read).await.map(String::as_str)
    }

    async fn on_tree<T: Send + 'static>(
        &self,
        work: impl FnOnce(&StepTree<'_>, &str) -> Result<T, String> + Send + 'static,
    ) -> Result<T, String> {
        self.worktree.on_tree(work).await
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
        if let Some(why) = self.sandbox.lost() {
            return Err(format!("the command did not run: {why}"));
        }
        let ran = self.run_here(command, limit).await;
        if let Err(e) = &ran
            && !self.stop.is_set()
        {
            self.sandbox.look_after(e).await;
        }
        ran
    }

    fn lost(&self) -> Option<String> {
        self.sandbox.lost()
    }
}

impl FollowsWorktree {
    async fn run_here(
        &self,
        command: &str,
        limit: Duration,
    ) -> Result<(Option<i32>, String), String> {
        let mut known = self.known.lock().await;
        let base = self.bring(&mut known).await.map_err(|e| {
            let said = mask_sensitive(&e);
            format!("the command did not run: the sandbox did not get the worktree's files: {said}")
        })?;
        known.is_at = false;
        let command = format!("exec bash -c {}", sh_single_quote(command));
        let ran = self
            .sandbox
            .exec_until(&self.stop, CHECKOUT, &command, limit);
        let ran = ran.await;
        let ran = ran.map_err(|e| match self.comes_back {
            true => format!("{e}\nWhat it changed did not come back into the worktree."),
            false => e,
        })?;
        let mut output = ran.output;
        if self.comes_back
            && let Err(e) = self.take_back(&mut known, &base).await
        {
            let said = mask_sensitive(&e);
            self.sandbox.look_after(&said).await;
            output.push_str(&format!(
                "\n[factory: what this command changed did not all come back into the worktree: \
                 {said}. The next command starts from the worktree as it is.]\n"
            ));
        }
        Ok((ran.code, output))
    }
}
