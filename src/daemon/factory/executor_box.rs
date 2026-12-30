//! The executor in its sandbox: rexyMCP and its configuration go in with a
//! checkout, it is spoken to over `sbx exec -i`, and what it did comes out as
//! a git bundle. What comes out is only data here: it is never run, and no
//! link in it is followed.

use std::path::{Path, PathBuf};

use crate::ai::TokenBreakdown;
use crate::config::{ConfigDuration, McpServerEntry, McpServerTransport, StdioServer};
use crate::daemon::factory::sandbox::{FactorySandbox, succeeded};
use crate::factory::executor::last_usage;
use crate::factory::step_git::WORK_BRANCH;
use crate::shell::sbx::{cloud_first, command_exec_args, stage_cp_args};

#[cfg(test)]
#[path = "executor_box_tests.rs"]
mod tests;

/// Its checkout in the sandbox's home.
const DIR: &str = "work";

/// The most seconds that what comes out may take to be made.
const PACK_SECS: &str = "900";

/// The exit code of [`PACK_SCRIPT`] for work that cannot come out, and the one
/// of `timeout`.
const REFUSED: i32 = 3;
const LATE: i32 = 124;

/// The most bytes of one file that comes out.
pub(super) const FILE_BYTES: u64 = if cfg!(test) { 1 << 20 } else { 1 << 30 };

/// What `sbx` may need of the daemon's environment to find its own daemon and
/// its login, beside what every server gets.
const SBX_ENV: [&str; 6] = [
    "XDG_RUNTIME_DIR",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "DBUS_SESSION_BUS_ADDRESS",
];

/// Puts the checkout `$1` on the branch `$2`, and the program `$3` and its
/// configuration `$4` in their place. Prints the home.
const PREPARE_SCRIPT: &str = r#"set -e
mkdir -p "$HOME/executor"
mv -f "$3" "$HOME/executor/rexymcp"
mv -f "$4" "$HOME/executor/rexymcp.toml"
chmod 700 "$HOME/executor/rexymcp"
chmod 600 "$HOME/executor/rexymcp.toml"
cd "$HOME/$1"
git remote remove origin
git checkout -q -B "$2"
git config --global user.name "factory executor"
git config --global user.email executor@factory.invalid
git config --global commit.gpgsign false
printf '%s\n' "$HOME""#;

/// Serves in the checkout `$1`. All it starts has the step's tag `$2`. `bash`
/// reads the sandbox's own environment, which has the kit's tools.
const SERVE_SCRIPT: &str = r#"export FACTORY_STEP="$2"
cd "$HOME/$1" || exit 125
exec nice -n 10 "$HOME/executor/rexymcp" serve --config "$HOME/executor/rexymcp.toml""#;

/// The size of the newest session log in the checkout `$1`, and its last
/// token totals.
const LOG_SCRIPT: &str = r#"log=$(ls -t "$HOME/$1"/.rexymcp/sessions/*.jsonl 2>/dev/null | head -n 1)
[ -f "$log" ] || exit 0
stat -L -c %s "$log"
tail -c 1048576 "$log" | grep '"metrics"' | tail -n 3"#;

/// Ends what is left of the step `$3`, and packs the files of the checkout
/// `$1` as one commit on `$2` into `$4.bundle`, and rexyMCP's log into
/// `$4.log`. The repository there is the executor's, so only its files count,
/// not its index, its branch or its commits. An end of [`REFUSED`] is about
/// the work: it would not come out at another try either.
const PACK_SCRIPT: &str = r#"trap '[ $? = 0 ] || exit 3' EXIT
for _ in 1 2 3; do
    for file in $(grep -lzxF "FACTORY_STEP=$3" /proc/[0-9]*/environ 2>/dev/null); do
        pid=${file#/proc/}
        kill -KILL "${pid%/environ}" 2>/dev/null
    done
done
set -e
rm -rf "$HOME/executor"
cd "$HOME/$1"
cat .rexymcp/sessions/*.jsonl 2>/dev/null | tail -c 67108864 >"$4.log"
rm -rf .rexymcp
export GIT_INDEX_FILE="$4.index"
git read-tree "$2"
git add -A -- .
tree=$(git write-tree)
git update-ref "$5" "$(git commit-tree "$tree" -p "$2" -m work)"
git bundle create -q "$4.bundle" "$2..$5"
[ "$(stat -c %s "$4.bundle")" -le "$6" ] || {
    echo "the work is too large to bring back" >&2
    exit 1
}"#;

/// What the executor's step brings into its sandbox.
pub struct Bring<'a> {
    pub repo: &'a Path,
    pub branch: &'a str,
    /// The commit it starts from.
    pub start: &'a str,
    /// The `rexymcp` of this host, and its configuration.
    pub program: &'a Path,
    pub config: &'a Path,
    /// A directory on this host for the way in and out.
    pub work: &'a Path,
}

/// rexyMCP in a sandbox, ready to be started.
pub struct Serving {
    pub server: McpServerEntry,
    /// The checkout, as the sandbox sees it.
    pub root: PathBuf,
    /// What its processes are found by.
    pub tag: String,
}

/// What came out of the sandbox, as files on this host.
pub struct Packed {
    /// For [`StepTree::take`](crate::factory::step_git::StepTree::take).
    pub bundle: PathBuf,
    pub log: PathBuf,
}

/// Why the work did not come out.
#[derive(Debug)]
pub enum NotPacked {
    /// The sandbox is gone or does not answer.
    Lost(String),
    /// It is the work itself, so another try ends the same way.
    Refused(String),
}

impl FactorySandbox {
    /// Puts a fresh checkout and rexyMCP into the sandbox.
    pub async fn bring_executor(&self, bring: &Bring<'_>) -> Result<Serving, String> {
        let (repo, branch) = (bring.repo, bring.branch);
        self.put_commit(repo, branch, bring.start, DIR, bring.work)
            .await?;
        let tag = uuid::Uuid::new_v4().simple().to_string();
        let (program, config) = (format!("/tmp/{tag}.bin"), format!("/tmp/{tag}.toml"));
        for (from, to) in [(bring.program, &program), (bring.config, &config)] {
            let copy = stage_cp_args(&from.to_string_lossy(), self.name(), to);
            succeeded(&self.sbx(copy).await)?;
        }
        let script = [
            "bash",
            "-c",
            PREPARE_SCRIPT,
            "bash",
            DIR,
            branch,
            &program,
            &config,
        ];
        let ran = self
            .sbx(command_exec_args(self.name(), &script, self.opts()))
            .await;
        succeeded(&ran)?;
        let home = PathBuf::from(ran.stdout.lines().last().unwrap_or_default());
        if !home.is_absolute() {
            return Err(format!("the sandbox {} names no home", self.name()));
        }
        let serve = ["bash", "-c", SERVE_SCRIPT, "bash", DIR, &tag];
        let mut serve = command_exec_args(self.name(), &serve, self.opts());
        // It is spoken to over its stdin. `exec` is the first word: the
        // sandbox is a local one.
        serve.insert(1, "-i".to_string());
        let root = home.join(DIR);
        Ok(Serving {
            server: McpServerEntry {
                transport: McpServerTransport::Stdio(StdioServer {
                    command: crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string()),
                    args: serve,
                    env_passthrough: SBX_ENV.map(String::from).to_vec(),
                    ..StdioServer::default()
                }),
                roots: vec![root.clone()],
                timeout: ConfigDuration::from_secs(60),
                ..McpServerEntry::default()
            },
            root,
            tag,
        })
    }

    /// The size of the executor's log and its token totals so far. `None` when
    /// there is no log yet, or no word from the sandbox.
    pub async fn executor_log(&self) -> Option<(u64, Option<TokenBreakdown>)> {
        let script = ["timeout", "20", "bash", "-c", LOG_SCRIPT, "bash", DIR];
        let ran = self
            .sbx(command_exec_args(self.name(), &script, self.opts()))
            .await;
        let (size, records) = ran.stdout.split_once('\n')?;
        Some((size.trim().parse().ok()?, last_usage(records)))
    }

    /// Ends the executor and brings its work out, into files under `work`.
    pub async fn pack_executor(
        &self,
        start: &str,
        tag: &str,
        work: &Path,
    ) -> Result<Packed, NotPacked> {
        let inside = format!("/tmp/{tag}");
        let most = FILE_BYTES.to_string();
        let script = [
            "timeout",
            PACK_SECS,
            "bash",
            "-c",
            PACK_SCRIPT,
            "bash",
            DIR,
            start,
            tag,
            &inside,
            WORK_BRANCH,
            &most,
        ];
        let ran = self
            .sbx(command_exec_args(self.name(), &script, self.opts()))
            .await;
        succeeded(&ran).map_err(|said| match ran.code {
            Some(REFUSED) => NotPacked::Refused(said),
            Some(LATE) => NotPacked::Refused(format!("git took more than {PACK_SECS} s for it")),
            _ => NotPacked::Lost(said),
        })?;
        let packed = Packed {
            bundle: work.join("executor.bundle"),
            log: work.join("executor.log"),
        };
        for (from, to) in [("bundle", &packed.bundle), ("log", &packed.log)] {
            self.bring_out(&format!("{inside}.{from}"), to, from)
                .await?;
        }
        // The next phase works in the same sandbox.
        let left = ["bundle", "log", "index"].map(|end| format!("{inside}.{end}"));
        let remove = ["rm", "-f", &left[0], &left[1], &left[2]];
        self.sbx(command_exec_args(self.name(), &remove, self.opts()))
            .await;
        Ok(packed)
    }

    /// Copies the sandbox's file `inside` to `to`. Only a plain file of a size
    /// that is allowed comes out. `what` is its name in an error.
    pub(super) async fn bring_out(
        &self,
        inside: &str,
        to: &Path,
        what: &str,
    ) -> Result<(), NotPacked> {
        let mut copy = cloud_first(self.name());
        let from = format!("{}:{inside}", self.name());
        copy.extend(["cp".to_string(), from, to.to_string_lossy().into_owned()]);
        // One of an earlier try, which a copy could go into.
        let _ = std::fs::remove_file(to);
        succeeded(&self.sbx(copy).await).map_err(NotPacked::Lost)?;
        let meta =
            std::fs::symlink_metadata(to).map_err(|e| NotPacked::Lost(format!("{what}: {e}")))?;
        if !meta.is_file() || meta.len() > FILE_BYTES {
            let _ = std::fs::remove_file(to);
            return Err(NotPacked::Refused(format!(
                "what came out as the {what} is not a plain file, or too large"
            )));
        }
        Ok(())
    }
}
