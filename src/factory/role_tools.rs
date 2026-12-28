//! The host tool runner for a factory role step: a confined `read_file`, a
//! docs-only `edit_file`, and `run_terminal_command` in the checkout with a
//! throwaway `HOME`. Everything the step's tools touch lives under `root`;
//! every refusal and failure comes back as `Error:` text, never a panic.

use std::ffi::OsStr;
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::ai::mask_sensitive;
use crate::ai::{CallKind, FileCall, PendingCall};
use crate::factory::gates::gate_env;
use crate::factory::role_loop::RoleTools;

/// The docs a docs-editing step may change: the repo config's `docs.root` and
/// `watch.protected`, both repo-relative.
pub struct DocsScope {
    pub root: String,
    pub protected: Vec<String>,
}

/// The tools a step running on the host gets. `home` is a throwaway `HOME`
/// the caller made outside `root` with [`make_step_home`], which gives the
/// step its own cargo home; the command environment is taken from
/// `base_env`, which must carry a `PATH`.
pub struct HostTools {
    root: PathBuf,
    home: PathBuf,
    docs: Option<DocsScope>,
    base_env: Vec<(String, String)>,
}

/// A local `read_file` never reads more than this many bytes: a file over the
/// cap is refused, pointed at `run_terminal_command`.
const READ_CAP_BYTES: u64 = 8 * 1024 * 1024;

/// `read_file`'s page size: 200 lines by default, at most 500.
const DEFAULT_LIMIT: u64 = 200;
const MAX_LIMIT: u64 = 500;

/// A command's wall-clock bound: 600 s by default, held to 1 through 3600.
const DEFAULT_TIMEOUT_SECS: u64 = 600;
const MAX_TIMEOUT_SECS: u64 = 3600;

/// A command that has written more than this many bytes of output is ended.
const MAX_OUTPUT_BYTES: u64 = 64 * 1024 * 1024;

/// A result over this many bytes keeps its head and tail.
const RESULT_MAX_BYTES: usize = 60_000;
const RESULT_HEAD_BYTES: usize = 15_000;
const RESULT_TAIL_BYTES: usize = 45_000;

/// What is read, and masked, past each end of a long output's kept parts, so
/// a secret that crosses a cut is whole when it is masked.
const MASK_MARGIN_BYTES: usize = 64 * 1024;
/// A secret can still cross the outer edge of what was read. This much of the
/// masked text at that edge is never shown: more than any key's length.
const MASK_EDGE_BYTES: usize = 16 * 1024;

/// How long a killed process group is waited for.
const KILL_WAIT: Duration = Duration::from_secs(1);

/// How often a running command is polled for exit, timeout and output size.
const POLL: Duration = Duration::from_millis(20);

impl HostTools {
    pub fn new(
        root: PathBuf,
        home: PathBuf,
        docs: Option<DocsScope>,
        base_env: Vec<(String, String)>,
    ) -> Self {
        HostTools {
            root,
            home,
            docs,
            base_env,
        }
    }

    fn canon_root(&self) -> Result<PathBuf, String> {
        std::fs::canonicalize(&self.root).map_err(|e| {
            format!(
                "Error: cannot resolve the checkout {}: {e}",
                self.root.display()
            )
        })
    }

    /// The path a call named: `..` refused, absolute paths must be inside the
    /// checkout (against its given and canonical form, since the checkout may
    /// itself be reached through a symlink), relative paths joined to `root`.
    fn resolve(&self, raw: &str) -> Result<Resolved, String> {
        if Path::new(raw)
            .components()
            .any(|c| c == Component::ParentDir)
        {
            return Err(format!("Error: {raw}: a path must not contain '..'."));
        }
        let given = Path::new(raw);
        let joined = if given.is_absolute() {
            PathBuf::from(raw)
        } else {
            self.root.join(given)
        };
        let canon = self.canon_root()?;
        if !joined.starts_with(&self.root) && !joined.starts_with(&canon) {
            return Err(format!("Error: {raw} is outside the checkout."));
        }
        let rel = joined
            .strip_prefix(&self.root)
            .or_else(|_| joined.strip_prefix(&canon))
            .unwrap_or(&joined);
        Ok(Resolved {
            joined: canon.join(rel),
            display: rel.to_string_lossy().into_owned(),
            canon,
        })
    }
}

/// A resolved path: where it lands below the checkout's canonical form, how it
/// is named in results (relative to `root`), and that canonical form. Every
/// check compares against `canon`, whichever form the call used.
struct Resolved {
    joined: PathBuf,
    display: String,
    canon: PathBuf,
}

fn refuse_host(tool: &str, host: Option<&str>) -> Result<(), String> {
    match host {
        None | Some("local") | Some("localhost") => Ok(()),
        Some(h) => Err(format!(
            "Error: {tool} cannot run on host {h}: a factory step works only in its own checkout."
        )),
    }
}

fn is_special_dir(name: &OsStr) -> bool {
    name == OsStr::new(".git") || name == OsStr::new(".daemoneye")
}

#[async_trait]
impl RoleTools for HostTools {
    async fn run(&self, call: &PendingCall) -> String {
        let text = match &call.kind {
            CallKind::File(FileCall::ReadFile {
                path,
                offset,
                limit,
                pattern,
                host,
            }) => {
                self.read_file(path, *offset, *limit, pattern.as_deref(), host.as_deref())
                    .await
            }
            CallKind::File(file @ FileCall::EditFile { .. }) => self.edit_file(file).await,
            CallKind::Foreground {
                cmd,
                shell,
                host,
                timeout_secs,
                ..
            } => {
                self.run_command(cmd, shell.as_deref(), host.as_deref(), *timeout_secs)
                    .await
            }
            CallKind::InvalidArgs { error, .. } => format!("Error: {error}"),
            _ => format!("Error: {} is not available in this step.", call.tool_name()),
        };
        mask_sensitive(&text)
    }
}

impl HostTools {
    async fn read_file(
        &self,
        raw: &str,
        offset: Option<u64>,
        limit: Option<u64>,
        pattern: Option<&str>,
        host: Option<&str>,
    ) -> String {
        if let Err(e) = refuse_host("read_file", host) {
            return e;
        }
        let resolved = match self.resolve(raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let bytes = match read_source(&resolved) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let text = String::from_utf8_lossy(&bytes);
        let lines: Vec<&str> = text.lines().collect();
        let total = lines.len();
        let offset1 = offset.unwrap_or(1).max(1) as usize;
        let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT) as usize;
        let window: Vec<&str> = lines
            .iter()
            .skip(offset1 - 1)
            .take(limit)
            .copied()
            .collect();
        if window.is_empty() {
            return format!(
                "{}: past the end of the file (total {total} lines)",
                resolved.display
            );
        }
        let last = (offset1 + window.len() - 1).min(total);
        let filtered: Vec<&str> = match pattern {
            Some(p) => {
                let re = match regex::RegexBuilder::new(p).size_limit(1 << 20).build() {
                    Ok(re) => re,
                    Err(e) => return format!("Error: invalid pattern regex: {e}"),
                };
                window.into_iter().filter(|l| re.is_match(l)).collect()
            }
            None => window,
        };
        if pattern.is_some() && filtered.is_empty() {
            return format!(
                "{}: no lines matched (total {total} lines)",
                resolved.display
            );
        }
        let body = filtered.join("\n");
        match pattern {
            Some(_) => format!(
                "{} ({} matching lines, searched lines {offset1}-{last} of {total}):\n{body}",
                resolved.display,
                filtered.len()
            ),
            None => format!(
                "{} (lines {offset1}-{last} of {total}):\n{body}",
                resolved.display
            ),
        }
    }

    async fn edit_file(&self, call: &FileCall) -> String {
        let FileCall::EditFile {
            path: raw,
            operation,
            old_string,
            new_string,
            content,
            dest_path: dest_raw,
            host,
            sudo,
        } = call
        else {
            return "Error: edit_file received the wrong arguments.".to_string();
        };
        if let Err(e) = refuse_host("edit_file", host.as_deref()) {
            return e;
        }
        if *sudo == Some(true) {
            return "Error: edit_file cannot use sudo in this step.".to_string();
        }
        let Some(docs) = self.docs.as_ref() else {
            return "Error: this step changes no file, so edit_file is refused.".to_string();
        };
        match operation.as_str() {
            "create" => self.op_create(raw, content.as_deref(), docs),
            "delete" => self.op_delete(raw, docs),
            "copy" => self.op_copy(raw, dest_raw.as_deref(), docs),
            "edit" => self.op_edit(raw, old_string.as_deref(), new_string.as_deref(), docs),
            other => format!(
                "Error: unknown operation \"{other}\": edit_file supports create, edit, delete and copy."
            ),
        }
    }

    /// The write-side gate: the path must be under `docs.root` by whole
    /// components, outside `protected`, never through `.git` or `.daemoneye`,
    /// and no component of it below `root` (the last one included) may be a
    /// symlink. Checked before anything is touched.
    fn check_write(&self, docs: &DocsScope, path: &Resolved) -> Result<(), String> {
        let Resolved {
            joined,
            display,
            canon,
        } = path;
        let below = joined.strip_prefix(canon).unwrap_or(joined);
        if below.components().any(|c| is_special_dir(c.as_os_str())) {
            return Err(format!(
                "Error: {display} goes through .git or .daemoneye; those are never edited."
            ));
        }
        if !joined.starts_with(canon.join(&docs.root)) {
            return Err(format!(
                "Error: {display} is outside the docs root ({}); this step edits only files under it.",
                docs.root
            ));
        }
        if docs
            .protected
            .iter()
            .any(|p| joined.starts_with(canon.join(p)))
        {
            return Err(format!(
                "Error: {display} is protected: a person must approve that change. \
                 Submit a `blocked` result naming it."
            ));
        }
        let mut cur = PathBuf::new();
        for comp in below.components() {
            cur.push(comp);
            if let Ok(meta) = std::fs::symlink_metadata(canon.join(&cur))
                && meta.file_type().is_symlink()
            {
                return Err(format!(
                    "Error: {display} goes through the symlink {}: refusing to write.",
                    cur.display()
                ));
            }
        }
        Ok(())
    }

    fn op_edit(
        &self,
        raw: &str,
        old_string: Option<&str>,
        new_string: Option<&str>,
        docs: &DocsScope,
    ) -> String {
        let resolved = match self.resolve(raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Err(e) = self.check_write(docs, &resolved) {
            return e;
        }
        let Some(old) = old_string.filter(|s| !s.is_empty()) else {
            return "Error: edit needs a non-empty old_string.".to_string();
        };
        let Some(new) = new_string else {
            return "Error: edit needs new_string (an empty one deletes the match).".to_string();
        };
        let bytes = match read_source(&resolved) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let Ok(original) = String::from_utf8(bytes) else {
            return format!(
                "Error: {} is not UTF-8 text, so edit leaves it alone.",
                resolved.display
            );
        };
        let count = original.matches(old).count();
        if count == 0 {
            return format!("Error: old_string not found in {}.", resolved.display);
        }
        if count > 1 {
            return format!(
                "Error: old_string appears {count} times in {}; add surrounding context to make it unique.",
                resolved.display
            );
        }
        let updated = original.replacen(old, new, 1);
        match replace_file(&resolved.joined, updated.as_bytes()) {
            Ok(()) => format!("Edited {} (replaced 1 occurrence).", resolved.display),
            Err(e) => format!("Error: cannot write {}: {e}", resolved.display),
        }
    }

    fn op_create(&self, raw: &str, content: Option<&str>, docs: &DocsScope) -> String {
        let Some(content) = content else {
            return "Error: create needs content.".to_string();
        };
        let resolved = match self.resolve(raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Err(e) = self.check_write(docs, &resolved) {
            return e;
        }
        if resolved.joined.exists() {
            return format!(
                "Error: {} already exists; use edit to change it.",
                resolved.display
            );
        }
        if let Some(parent) = resolved.joined.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return format!(
                "Error: cannot create the parent directory of {}: {e}",
                resolved.display
            );
        }
        match write_new(&resolved.joined, content.as_bytes()) {
            Ok(()) => format!("Created {}.", resolved.display),
            Err(e) => format!("Error: cannot write {}: {e}", resolved.display),
        }
    }

    fn op_delete(&self, raw: &str, docs: &DocsScope) -> String {
        let resolved = match self.resolve(raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Err(e) = self.check_write(docs, &resolved) {
            return e;
        }
        match std::fs::symlink_metadata(&resolved.joined) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => {
                return format!(
                    "Error: {} is not a regular file; delete removes only regular files.",
                    resolved.display
                );
            }
            Err(e) => return format!("Error: cannot delete {}: {e}", resolved.display),
        }
        match std::fs::remove_file(&resolved.joined) {
            Ok(()) => format!("Deleted {}.", resolved.display),
            Err(e) => format!("Error: cannot delete {}: {e}", resolved.display),
        }
    }

    fn op_copy(&self, raw: &str, dest_raw: Option<&str>, docs: &DocsScope) -> String {
        let Some(dest_raw) = dest_raw else {
            return "Error: copy needs dest_path.".to_string();
        };
        let source = match self.resolve(raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        let bytes = match read_source(&source) {
            Ok(b) => b,
            Err(e) => return e,
        };
        let dest = match self.resolve(dest_raw) {
            Ok(r) => r,
            Err(e) => return e,
        };
        if let Err(e) = self.check_write(docs, &dest) {
            return e;
        }
        if dest.joined.exists() {
            return format!("Error: {} already exists.", dest.display);
        }
        if let Some(parent) = dest.joined.parent()
            && let Err(e) = std::fs::create_dir_all(parent)
        {
            return format!(
                "Error: cannot create the parent directory of {}: {e}",
                dest.display
            );
        }
        match write_new(&dest.joined, &bytes) {
            Ok(()) => format!("Copied {} to {}.", source.display, dest.display),
            Err(e) => format!("Error: cannot write {}: {e}", dest.display),
        }
    }

    async fn run_command(
        &self,
        cmd: &str,
        shell: Option<&str>,
        host: Option<&str>,
        timeout_secs: Option<u64>,
    ) -> String {
        if let Err(e) = refuse_host("run_terminal_command", host) {
            return e;
        }
        if shell.is_some() {
            return "Error: run_terminal_command does not take shell in this step; \
                    commands run as `nice -n 10 bash -c` in the checkout."
                .to_string();
        }
        let timeout = timeout_secs
            .unwrap_or(DEFAULT_TIMEOUT_SECS)
            .clamp(1, MAX_TIMEOUT_SECS);
        let out_path = self.home.join(format!(
            "cmd-{}-{}.out",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let file = match std::fs::File::create(&out_path) {
            Ok(f) => f,
            Err(e) => return format!("Error: cannot open the command output file: {e}"),
        };
        let _out_file = RemoveFile(&out_path);
        // Opened by path before the spawn, a separate descriptor from the two
        // writers: the size and the bytes are measured through it, so a
        // command that deletes the file by path cannot dodge the limit, and
        // its last bytes are still readable.
        let mut reader = match std::fs::File::open(&out_path) {
            Ok(f) => f,
            Err(e) => {
                return format!("Error: cannot open the command output file: {e}");
            }
        };
        let err_file = match file.try_clone() {
            Ok(f) => f,
            Err(e) => {
                return format!("Error: cannot open the command output file: {e}");
            }
        };
        let mut command = tokio::process::Command::new("nice");
        command.args(["-n", "10", "bash", "-c", cmd]);
        command.current_dir(&self.root);
        command.stdin(Stdio::null());
        command.stdout(Stdio::from(file));
        command.stderr(Stdio::from(err_file));
        command.env_clear();
        command.envs(gate_env(
            &self.base_env,
            &self.home,
            &self.root,
            &[
                ("GIT_TERMINAL_PROMPT".to_string(), "0".to_string()),
                ("GIT_SSH_COMMAND".to_string(), "false".to_string()),
            ],
        ));
        command.process_group(0);
        let child = match command.spawn() {
            Ok(c) => c,
            Err(e) => {
                return format!("Error: cannot run the command: {e}");
            }
        };
        let Some(pgid) = child.id() else {
            return "Error: the command has no process id.".to_string();
        };
        let mut running = Running {
            pgid,
            child,
            ended: false,
        };
        let deadline = Instant::now() + Duration::from_secs(timeout);
        let end = loop {
            match running.child.try_wait() {
                Ok(Some(status)) => break End::Exited(status),
                Ok(None) => {}
                Err(e) => {
                    kill_group(pgid);
                    let _ = running.child.wait().await;
                    return format!("Error: cannot wait for the command: {e}");
                }
            }
            let written = reader.metadata().map(|m| m.len()).unwrap_or(0);
            if written > MAX_OUTPUT_BYTES {
                kill_group(pgid);
                let _ = running.child.wait().await;
                break End::OverLimit;
            }
            if Instant::now() >= deadline {
                kill_group(pgid);
                let _ = running.child.wait().await;
                break End::TimedOut;
            }
            tokio::time::sleep(POLL).await;
        };
        // A command that exited may have left writers behind, and may have
        // passed the limit since the last look.
        running.kill_and_wait();
        let written = reader.metadata().map(|m| m.len()).unwrap_or(0);
        let end = match end {
            End::Exited(_) if written > MAX_OUTPUT_BYTES => End::OverLimit,
            end => end,
        };
        let output = read_output_file(&mut reader)
            .unwrap_or_else(|e| format!("[the command output could not be read: {e}]"));
        let first = match end {
            End::Exited(status) => match status.code() {
                Some(code) => format!("exit {code}"),
                None => {
                    use std::os::unix::process::ExitStatusExt as _;
                    format!("exit {}", 128 + status.signal().unwrap_or(0))
                }
            },
            End::TimedOut => format!("timed out after {timeout} s"),
            End::OverLimit => "stopped: over 64 MiB of output".to_string(),
        };
        format!("{first}\n{output}")
    }
}

/// How a command ended.
enum End {
    Exited(std::process::ExitStatus),
    TimedOut,
    OverLimit,
}

/// Kill the command's whole process group, so a forked child that outlives
/// the command does not outlive the call. False when no process was left.
fn kill_group(pgid: u32) -> bool {
    signal_group(pgid, "KILL")
}

fn signal_group(pgid: u32, signal: &str) -> bool {
    std::process::Command::new("kill")
        .args(["-s", signal, "--", &format!("-{pgid}")])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// The command's process group and its `bash`, killed and reaped on every way
/// out of the call. The guard owns the child so its `Drop` can reap `bash`
/// with `try_wait` — without it, a dropped call leaves `bash` a zombie in its
/// own group and the wait for the group blocks for `KILL_WAIT`.
struct Running {
    pgid: u32,
    child: tokio::process::Child,
    /// The group was killed and waited for. Its id may belong to another
    /// process by now, so it is never signalled again.
    ended: bool,
}

impl Running {
    /// Kills what is left of the group and waits for it to be gone, so
    /// nothing writes any more. Only the first call does anything.
    fn kill_and_wait(&mut self) {
        if std::mem::replace(&mut self.ended, true) {
            return;
        }
        if !kill_group(self.pgid) {
            return;
        }
        let deadline = Instant::now() + KILL_WAIT;
        loop {
            // Reaps `bash` without blocking: a zombie keeps its group alive.
            let _ = self.child.try_wait();
            if !signal_group(self.pgid, "0") || Instant::now() >= deadline {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.kill_and_wait();
    }
}

/// Removes the command's output file on every way out of the call.
struct RemoveFile<'a>(&'a Path);

impl Drop for RemoveFile<'_> {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(self.0);
    }
}

/// The bytes of a file a call reads from: inside the checkout once its
/// symlinks are followed, a regular file (checked before it is opened, so a
/// FIFO cannot block), and within the read cap.
fn read_source(path: &Resolved) -> Result<Vec<u8>, String> {
    let name = &path.display;
    let cannot = |e: std::io::Error| format!("Error: cannot read {name}: {e}");
    let real = std::fs::canonicalize(&path.joined).map_err(cannot)?;
    if !real.starts_with(&path.canon) {
        return Err(format!("Error: {name} resolves outside the checkout."));
    }
    let meta = std::fs::metadata(&real).map_err(cannot)?;
    if !meta.is_file() {
        return Err(format!("Error: {name} is not a regular file."));
    }
    if meta.len() > READ_CAP_BYTES {
        return Err(format!(
            "Error: {name} is over the 8 MiB read cap; use run_terminal_command to inspect it."
        ));
    }
    std::fs::read(&real).map_err(cannot)
}

/// The text of a file of the checkout that a role could have changed, under
/// the rules of the role's own `read_file`.
pub fn read_checkout_file(root: &Path, path: &Path) -> Result<String, String> {
    let canon = std::fs::canonicalize(root)
        .map_err(|e| format!("cannot open the checkout {}: {e}", root.display()))?;
    let bytes = read_source(&Resolved {
        joined: canon.join(path),
        canon,
        display: path.display().to_string(),
    })
    .map_err(|e| e.trim_start_matches("Error: ").to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// Writes a file that must not exist yet. Nothing at `path`, a symlink
/// included, is opened.
fn write_new(path: &Path, content: &[u8]) -> std::io::Result<()> {
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?
        .write_all(content)
}

/// Replaces a file through a new temp file beside it, keeping its mode. Not
/// `config::atomic_write`: its temp name can be guessed, and a symlink of
/// that name in the checkout would be written through.
fn replace_file(path: &Path, content: &[u8]) -> std::io::Result<()> {
    let mode = std::fs::metadata(path)?.permissions();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let tmp = path.with_file_name(format!(".{name}.{}.de_tmp", uuid::Uuid::new_v4()));
    let done = write_new(&tmp, content)
        .and_then(|()| std::fs::set_permissions(&tmp, mode))
        .and_then(|()| std::fs::rename(&tmp, path));
    if done.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    done
}

/// A command's output, masked, then cut to its head and tail when it is long.
/// At most the two kept parts and their margins are read, whatever the size.
/// Read through the pre-opened handle, so a command that deletes its output
/// file by path still has its bytes and its size measured.
fn read_output_file(file: &mut std::fs::File) -> std::io::Result<String> {
    let len = file.metadata()?.len();
    let head_read = (RESULT_HEAD_BYTES + MASK_MARGIN_BYTES) as u64;
    let tail_read = (RESULT_TAIL_BYTES + MASK_MARGIN_BYTES) as u64;
    if len <= head_read + tail_read {
        return Ok(keep_head_and_tail(&read_masked(file, 0, len)?));
    }
    let head = read_masked(file, 0, head_read)?;
    let tail = read_masked(file, len - tail_read, tail_read)?;
    let head_end = RESULT_HEAD_BYTES.min(head.len().saturating_sub(MASK_EDGE_BYTES));
    let tail_start = tail
        .len()
        .saturating_sub(RESULT_TAIL_BYTES)
        .max(MASK_EDGE_BYTES.min(tail.len()));
    let head = &head[..cut_back(&head, head_end)];
    let tail = &tail[cut_forward(&tail, tail_start)..];
    let hidden = len.saturating_sub((head.len() + tail.len()) as u64);
    Ok(join_cut(head, hidden, tail))
}

fn read_masked(file: &mut std::fs::File, from: u64, len: u64) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(from))?;
    file.take(len).read_to_end(&mut bytes)?;
    Ok(mask_sensitive(&String::from_utf8_lossy(&bytes)))
}

/// A result over [`RESULT_MAX_BYTES`] keeps its first 15,000 and last 45,000
/// bytes, cut on char boundaries, with a note between.
fn keep_head_and_tail(output: &str) -> String {
    if output.len() <= RESULT_MAX_BYTES {
        return output.to_string();
    }
    let head_end = cut_back(output, RESULT_HEAD_BYTES);
    let tail_start = cut_forward(output, output.len() - RESULT_TAIL_BYTES);
    join_cut(
        &output[..head_end],
        (tail_start - head_end) as u64,
        &output[tail_start..],
    )
}

fn join_cut(head: &str, hidden: u64, tail: &str) -> String {
    format!("{head}[… {hidden} bytes not shown …]{tail}")
}

fn cut_back(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

fn cut_forward(s: &str, mut i: usize) -> usize {
    while i < s.len() && !s.is_char_boundary(i) {
        i += 1;
    }
    i
}

#[cfg(test)]
#[path = "role_tools_tests.rs"]
mod tests;
