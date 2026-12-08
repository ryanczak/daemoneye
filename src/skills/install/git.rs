//! The git fetch: clone into a quarantine-owned directory through the
//! `git` CLI only — shallow fetch of the ref, hooks off, no submodules,
//! the file protocol off. Every call runs under `bounded_output_with`
//! with `GIT_TERMINAL_PROMPT=0`, so a credential prompt fails instead of
//! hanging. After the checkout the subpath (or the clone root) is copied
//! into the discovery tree with 04a's `fetch_local`, so `.git` is
//! skipped, links are recorded, modes are masked and the caps apply.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::fetch::fetch_local;
use super::source::Source;
use super::{Outcome, Refusal};

/// One `git` call's bound.
const GIT_TIMEOUT: Duration = Duration::from_secs(120);

/// Which value the `-c protocol.file.allow` option takes. Production is
/// `never`, always; the only `always` lives under `#[cfg(test)]` so the
/// tests can clone fixture repositories from a temp dir over the file
/// protocol. This is the transport seam.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileTransport {
    #[cfg(test)]
    Allow,
    Never,
}

impl FileTransport {
    fn value(self) -> &'static str {
        match self {
            #[cfg(test)]
            FileTransport::Allow => "always",
            FileTransport::Never => "never",
        }
    }
}

/// What a git fetch produced: the copied tree in the discovery
/// quarantine, plus the commit it was checked out at.
pub(crate) struct GitFetched {
    pub outcome: super::FetchOutcome,
    pub commit: String,
}

/// Fetch the git source into the clone directory, then copy the subpath
/// (or the clone root) into the discovery quarantine. The `Prepared`
/// pipeline runs discovery over `discovery_dir`.
pub(crate) fn fetch_git(
    source: &Source,
    clone_dir: &Path,
    discovery_dir: &Path,
    transport: FileTransport,
) -> Outcome<GitFetched> {
    let Source::Git {
        url,
        subpath,
        r#ref,
        ..
    } = source
    else {
        return Err(Refusal("the source is not a git repository".to_string()));
    };

    git(clone_dir, transport, &["init"])?;
    let fetch_ref = r#ref.clone().unwrap_or_else(|| "HEAD".to_string());
    git(
        clone_dir,
        transport,
        &[
            "fetch",
            "--depth",
            "1",
            "--no-tags",
            "--no-recurse-submodules",
            // The URL and the ref are positional: neither may be read as
            // an option, whatever the parse let through.
            "--",
            url,
            &fetch_ref,
        ],
    )?;
    git(
        clone_dir,
        transport,
        &["checkout", "--detach", "FETCH_HEAD"],
    )?;
    let out = git(clone_dir, transport, &["rev-parse", "HEAD"])?;
    let commit = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if !is_commit(&commit) {
        return Err(Refusal(format!(
            "git rev-parse HEAD did not print a commit: {:?}",
            cut(&commit)
        )));
    }

    let from = match subpath {
        Some(sub) => subpath_in_clone(clone_dir, sub)?,
        None => clone_dir.to_path_buf(),
    };
    let from_canonical = from
        .canonicalize()
        .map_err(|e| Refusal(format!("the subpath could not be resolved: {e}")))?;
    let clone_canonical = clone_dir
        .canonicalize()
        .map_err(|e| Refusal(format!("the clone directory could not be resolved: {e}")))?;
    if !from_canonical.starts_with(&clone_canonical) {
        return Err(Refusal(format!(
            "the subpath {:?} is not inside the clone",
            subpath.clone().unwrap_or_default()
        )));
    }
    let outcome = fetch_local(&from_canonical, discovery_dir)
        .map_err(|r| Refusal(format!("the checkout could not be copied: {r}")))?;
    Ok(GitFetched { outcome, commit })
}

/// The subpath must name a directory inside the clone. A symlinked path
/// segment escaping the clone is refused (the canonical-path check).
fn subpath_in_clone(clone_dir: &Path, subpath: &str) -> Outcome<PathBuf> {
    if subpath.is_empty() {
        return Err(Refusal("the subpath is empty".to_string()));
    }
    let relative = Path::new(subpath);
    if relative.is_absolute()
        || relative
            .components()
            .any(|c| c == std::path::Component::ParentDir)
    {
        return Err(Refusal(format!(
            "the subpath {subpath:?} must be a relative path inside the clone"
        )));
    }
    let dir = clone_dir.join(relative);
    if !dir.is_dir() {
        return Err(Refusal(format!(
            "the subpath {subpath:?} is not a directory in the clone"
        )));
    }
    Ok(dir)
}

/// 40 lowercase hex characters.
fn is_commit(s: &str) -> bool {
    s.len() == 40
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// At most 200 characters (never split inside one).
fn cut(s: &str) -> String {
    s.chars().take(200).collect()
}

/// One `git` invocation in `dir`: options first, positional arguments
/// after; stdin null; `GIT_TERMINAL_PROMPT=0`; hooks off; the file
/// protocol per the transport. A failure carries the masked last line of
/// git's stderr.
fn git(dir: &Path, transport: FileTransport, args: &[&str]) -> Outcome<std::process::Output> {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(dir)
        .arg("-c")
        .arg("core.hooksPath=/dev/null")
        .arg("-c")
        .arg(format!("protocol.file.allow={}", transport.value()))
        .args(args)
        .stdin(std::process::Stdio::null())
        .env("GIT_TERMINAL_PROMPT", "0");
    let out = crate::process::bounded_output_with(&mut cmd, GIT_TIMEOUT).map_err(|e| {
        Refusal(match e.kind() {
            std::io::ErrorKind::TimedOut => format!(
                "git {} timed out after 120 s",
                args.first().copied().unwrap_or("?")
            ),
            _ => format!("git could not be run: {e}"),
        })
    })?;
    if !out.status.success() {
        return Err(Refusal(format!(
            "git {} failed: {}",
            args.first().copied().unwrap_or("?"),
            last_stderr_line(&out.stderr)
        )));
    }
    Ok(out)
}

/// The last non-empty stderr line, masked, cut to 200 characters.
fn last_stderr_line(stderr: &[u8]) -> String {
    let text = crate::ai::filter::mask_sensitive(&String::from_utf8_lossy(stderr));
    let line = text.lines().rev().find(|l| !l.trim().is_empty());
    cut(line.unwrap_or("").trim())
}

/// A fixture `git` call for the tests: the user's global and system git
/// config are not read, so a signing or hooks setting cannot change a
/// fixture, and a failed call panics with git's stderr.
#[cfg(test)]
pub(crate) fn git_for_tests(dir: &Path, args: &[&str]) -> std::process::Output {
    let mut cmd = std::process::Command::new("git");
    cmd.current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .stdin(std::process::Stdio::null())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    let out = crate::process::bounded_output_with(&mut cmd, GIT_TIMEOUT).expect("git runs");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    out
}

#[cfg(test)]
#[path = "git_tests.rs"]
mod tests;
