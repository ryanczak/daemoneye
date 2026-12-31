//! Running git for the driver: a clean environment, a time limit, and the
//! small readers of what it prints.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const GIT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);

/// What the driver's git gets of the daemon's environment: enough to find git
/// and the person's identity and ignore file, and no secret.
pub(super) const GIT_ENV: [&str; 8] = [
    "PATH",
    "HOME",
    "XDG_CONFIG_HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "TMPDIR",
];

/// How old a lock in the repository's shared directory must be before it is
/// taken for one that a killed git left. Git holds it for milliseconds.
const STALE_LOCK: Duration = Duration::from_secs(10);

pub(super) fn base_git(cwd: &Path) -> Command {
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

pub(super) fn bounded(cmd: &mut Command) -> Result<Output, String> {
    crate::process::bounded_output_with(cmd, GIT_TIMEOUT).map_err(|e| format!("git failed: {e}"))
}

pub(super) fn run(cmd: &mut Command, args: &[&str]) -> Result<Vec<u8>, String> {
    let out = bounded(cmd)?;
    if !out.status.success() {
        return Err(failed(args, &out));
    }
    Ok(out.stdout)
}

/// [`run`], with no more than the first `most` bytes of what git prints, and
/// whether that is all of it.
pub(super) fn run_head(
    cmd: &mut Command,
    args: &[&str],
    most: usize,
) -> Result<(Vec<u8>, bool), String> {
    let limit = u64::try_from(most).unwrap_or(u64::MAX);
    let out = crate::process::bounded_output_head(cmd, GIT_TIMEOUT, limit)
        .map_err(|e| format!("git failed: {e}"))?;
    let whole = out.stdout.len() < most;
    // Git is ended when the rest of its words is not read.
    if whole && !out.status.success() {
        return Err(failed(args, &out));
    }
    Ok((out.stdout, whole))
}

pub(super) fn failed(args: &[&str], out: &Output) -> String {
    let text = String::from_utf8_lossy(&out.stderr);
    let mut cut = text.len().min(2048);
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    let name = args.first().copied().unwrap_or_default();
    format!("git {name} failed: {}", text[..cut].trim_end())
}

pub(super) fn trimmed(out: &[u8]) -> String {
    String::from_utf8_lossy(out).trim_end().to_string()
}

pub(super) fn nul_names(out: &[u8]) -> Vec<Vec<u8>> {
    out.split(|b| *b == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect()
}

pub(super) fn lossy(name: &[u8]) -> String {
    String::from_utf8_lossy(name).into_owned()
}

/// The text of a plain file; a link, a pipe or anything else is an error.
pub(super) fn read_plain(path: &Path) -> std::io::Result<String> {
    if !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::other("not a plain file"));
    }
    std::fs::read_to_string(path)
}

/// The ignore file that is the person's own: the one their config names, else
/// the one git reads by default. `git` gives a git command in the repository.
/// Git reads every config file with its includes, and what the repository's
/// own config says is dropped, since a role can write it.
pub(super) fn own_excludes(git: impl Fn() -> Command) -> Result<Option<PathBuf>, String> {
    let args = [
        "config",
        "-z",
        "--show-scope",
        "--get-all",
        "core.excludesFile",
    ];
    let out = bounded(git().args(args))?;
    // 1 is git's word for a key nobody set.
    if !matches!(out.status.code(), Some(0 | 1)) {
        return Err(failed(&args, &out));
    }
    let fields: Vec<&[u8]> = out.stdout.split(|b| *b == 0).collect();
    let named = fields
        .as_chunks::<2>()
        .0
        .iter()
        .rfind(|pair| pair[0] == b"global" || pair[0] == b"system")
        .map(|pair| pair[1]);
    let Some(named) = named else {
        let config = std::env::var_os("XDG_CONFIG_HOME")
            .filter(|dir| !dir.is_empty())
            .map(PathBuf::from)
            .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".config")));
        return Ok(config.map(|dir| dir.join("git/ignore")));
    };
    // Git itself reads the `~`, and no config file has a say in it.
    let args = ["config", "--file", "/dev/null", "--type=path", "--default"];
    let mut expand = git();
    expand.args(args).arg(OsStr::from_bytes(named));
    let path = run(expand.args(["--get", "factory.none"]), &args)?;
    let path = PathBuf::from(OsStr::from_bytes(path.strip_suffix(b"\n").unwrap_or(&path)));
    // An empty setting means no file. A relative one would name a file of the
    // worktree, which a role can write.
    Ok(path.is_absolute().then_some(path))
}

/// Removes a lock that a killed git left in the shared directory. The person
/// may be using git at the same moment, so a fresh lock gets time to go away.
pub(super) fn clear_shared_lock(lock: &Path) -> std::io::Result<()> {
    let until = Instant::now() + 2 * STALE_LOCK;
    while let Ok(meta) = std::fs::symlink_metadata(lock) {
        if meta.modified()?.elapsed().unwrap_or_default() >= STALE_LOCK {
            return remove(lock);
        }
        if Instant::now() >= until {
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}

pub(super) fn same_path(a: &Path, b: &Path) -> bool {
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(a), Ok(b)) if a == b)
}

/// Removes a file or a directory; one that is not there is no error, nor is a
/// path below a plain file.
pub(super) fn remove(path: &Path) -> std::io::Result<()> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let removed = match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir_all(path),
        Ok(_) => std::fs::remove_file(path),
        Err(e) => Err(e),
    };
    match removed {
        Err(e) if !matches!(e.kind(), NotFound | NotADirectory) => Err(e),
        _ => Ok(()),
    }
}
