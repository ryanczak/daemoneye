//! Credentials and connecting: the sudo retry bookkeeping, the credential
//! prompt round trip, the cold-host connect step (`drive_connect`,
//! `ensure_connected`) and `run_sudo_command`.

use super::*;
use crate::util::UnpoisonExt;

/// Prompt round-trip bookkeeping for one sudo run: the credentials that have
/// been sent. sudo re-prompts with the same sentinel on a wrong password, so
/// their count is what turns the retry wording on and the give-up check on.
#[derive(Default)]
struct SudoAttempts {
    begun: bool,
    answers: Vec<zeroize::Zeroizing<Vec<u8>>>,
}

/// How the begin marker starts as the shell prints it. The typed line holds it
/// split in two.
const BEGUN: &str = "\u{1f}DE_BEG ";

/// Whether `offered` shows that the command runs. A command that prints a lot
/// at once pushes the marker out of what is offered, so a lot counts too.
pub(super) fn has_begun(offered: &str) -> bool {
    offered.contains(BEGUN) || offered.len() > 2048
}

/// Maximum sudo password attempts before aborting (matches sudo's own
/// default, and the wording `sudo_password_prompt(attempt, MAX)` emits).
const MAX_SUDO_RETRIES: usize = 3;

/// The prompt wording an ssh credential prompt shows the client: names what
/// is actually being asked for — a key passphrase is not a login password —
/// instead of `sudo_password_prompt`'s sudo wording.
fn ssh_credential_prompt(kind: PromptKind) -> String {
    match kind {
        PromptKind::SshPassword => "ssh login password required".to_string(),
        PromptKind::SshPassphrase => "ssh key passphrase required".to_string(),
        PromptKind::SshHostKey | PromptKind::SudoPassword | PromptKind::Fingerprint => {
            "ssh authentication required".to_string()
        }
    }
}

/// One `Response::CredentialPrompt` → `Request::CredentialResponse` round
/// trip over the caller's transport, shared by the sudo and ssh arms so the
/// two cannot diverge on the wire shape, the timeout, the zeroizing or the
/// attempt count. `id` is the prompt id the client echoes back; `prompt` is
/// the human-facing wording.
pub(in crate::daemon::executor) async fn credential_round_trip<C>(
    id: &str,
    client: &mut C,
    prompt: String,
) -> PromptReply
where
    C: super::super::client::ToolClient,
{
    let write = client
        .send(Response::CredentialPrompt {
            id: id.to_string(),
            prompt,
        })
        .await;
    if let Err(e) = write {
        return PromptReply::GiveUp(format!("credential prompt could not be sent: {e}"));
    }
    let mut cred_line = Vec::new();
    let read = tokio::time::timeout(
        super::USER_PROMPT_TIMEOUT,
        client.read_reply(&mut cred_line),
    )
    .await;
    let answer = match read {
        // 0 bytes is EOF: nobody is attached to answer — every ghost reads
        // from a `NoClient`. Name that, not a parse failure.
        Ok(Ok(0)) => PromptReply::GiveUp(
            "a password prompt appeared and nobody is attached to answer it — the prompt \
             was cancelled and the command did not run with elevated privileges. Give \
             this command passwordless access on that host, or run it from a chat session."
                .to_string(),
        ),
        // An oversized reply cannot be a credential; give up rather than
        // leave the line's tail in the stream for the next prompt to read.
        Ok(Err(e)) if e.kind() == std::io::ErrorKind::InvalidData => PromptReply::GiveUp(format!(
            "credential reply line too large ({e}) — the command did not run with \
                 elevated privileges"
        )),
        Ok(Ok(_)) => match serde_json::from_slice::<Request>(&cred_line) {
            Ok(Request::CredentialResponse {
                id: resp_id,
                credential,
            }) if resp_id == id => {
                let credential = zeroize::Zeroizing::new(credential.into_inner());
                // The newline is appended after a copy, so with the
                // capacity reserved up front nothing reallocates and
                // leaves a second unzeroed copy of the credential.
                let mut bytes = zeroize::Zeroizing::new(Vec::with_capacity(credential.len() + 1));
                bytes.extend_from_slice(credential.as_bytes());
                bytes.push(b'\n');
                PromptReply::Send(bytes)
            }
            Ok(Request::CredentialResponse {
                id: resp_id,
                credential,
            }) => {
                let _ = zeroize::Zeroizing::new(credential.into_inner());
                PromptReply::GiveUp(format!(
                    "credential reply id {resp_id:?} does not match prompt id {id:?} — \
                     the credential was not typed into the command"
                ))
            }
            _ => PromptReply::GiveUp("credentials could not be read".to_string()),
        },
        _ => PromptReply::GiveUp("credentials were not supplied in time".to_string()),
    };
    zeroize::Zeroize::zeroize(&mut cred_line);
    answer
}

/// How long a cold host's connect step may take overall, and since the last
/// answer given (a prompt answered and then silence means ssh is working — or
/// stuck). 30 s covers a slow DNS lookup plus a live user thinking; the
/// timeout is restartable so an answered prompt does not eat the budget.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How often [`drive_connect`]'s loop wakes to drain the PTY's broadcast and
/// re-check the child.
const CONNECT_POLL: Duration = Duration::from_millis(20);

/// The connect step, testable: spawn `program` with `argv` in a PTY, answer
/// its credential prompts through `tx`/`rx`, and return once `connected()`
/// holds (checked after the child exits, per the measured rule). The flag
/// closure is what makes it testable — a fake ssh sets a temp file, the
/// production closure runs `master_running`.
///
/// Failing is the child's exit, never a text match: ssh's retry line carries
/// both `Permission denied` and a fresh prompt, so "denied before prompt"
/// would abort a recoverable login.
#[allow(clippy::too_many_arguments)]
pub(super) async fn drive_connect<C, F>(
    program: &str,
    argv: &[String],
    connected: F,
    host_name: &str,
    prompt_id: &str,
    client: &mut C,
    timeout: Duration,
) -> Result<(), String>
where
    C: super::super::client::ToolClient,
    F: Fn() -> bool,
{
    let mut child = match crate::shell::PtyShell::spawn(program, argv, (24, 80)) {
        Ok(c) => c,
        Err(e) => {
            return Err(format!(
                "ssh to host {host_name} could not be spawned: {e:#}"
            ));
        }
    };
    // A chunk published before the first subscribe is dropped; ssh's prompts
    // arrive well after spawn, so subscribing here loses nothing.
    let mut stream = child.subscribe();
    let mut buf: Vec<u8> = Vec::new();
    // 08f's rule: only output after the last answer may be classified — a
    // prompt that appeared before it has already been answered.
    let mut answered_at: usize = 0;
    let mut started = Instant::now();
    let mut last_answer = started;
    loop {
        tokio::time::sleep(CONNECT_POLL).await;
        loop {
            match stream.try_recv() {
                Ok(chunk) => buf.extend_from_slice(&chunk),
                Err(tokio::sync::broadcast::error::TryRecvError::Empty) => break,
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(tokio::sync::broadcast::error::TryRecvError::Closed) => break,
            }
        }
        if !child.is_alive().map_err(|e| e.to_string())? {
            if connected() {
                return Ok(());
            }
            let last_line = String::from_utf8_lossy(&buf)
                .lines()
                .rev()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .map(mask_sensitive)
                .unwrap_or_default();
            return Err(format!(
                "ssh could not connect to host {host_name}: {last_line}"
            ));
        }
        if Instant::now().duration_since(started) > timeout
            || Instant::now().duration_since(last_answer) > timeout
        {
            let _ = child.kill();
            return Err(format!(
                "ssh to host {host_name} did not connect within {timeout:?}"
            ));
        }
        let fresh = String::from_utf8_lossy(&buf[answered_at..]).into_owned();
        let reply = match classify_ssh_prompt(&fresh) {
            Some(kind @ (PromptKind::SshPassword | PromptKind::SshPassphrase)) => {
                credential_round_trip(prompt_id, client, ssh_credential_prompt(kind)).await
            }
            Some(PromptKind::SshHostKey) => {
                let _ = child.kill();
                return Err(format!(
                    "ssh is asking whether to trust host {host_name}'s unknown host key, \
                     which cannot be answered here — accept the fingerprint once from \
                     your own terminal, or wait for the new-host approval flow"
                ));
            }
            _ => PromptReply::Wait,
        };
        match reply {
            PromptReply::Send(bytes) => {
                if let Err(e) = child.write_input(&bytes) {
                    let _ = child.kill();
                    return Err(format!(
                        "ssh to host {host_name} could not be answered: {e}"
                    ));
                }
                answered_at = buf.len();
                last_answer = Instant::now();
                started = last_answer;
            }
            PromptReply::GiveUp(reason) => {
                let _ = child.kill();
                return Err(reason);
            }
            PromptReply::Wait | PromptReply::Unwanted => {}
        }
    }
}

/// Connect to named host `name` before any shell there is spawned: a no-op
/// when its ControlMaster already runs, otherwise `ssh -M -N -f` driven
/// through [`drive_connect`]. `batch` = a ghost (never prompt).
pub(in super::super) async fn ensure_connected<C>(
    name: &str,
    batch: bool,
    prompt_id: &str,
    client: &mut C,
) -> Result<(), String>
where
    C: super::super::client::ToolClient,
{
    let entry = host_entry_or_bare(name).map_err(|e| e.to_string())?;
    let control = crate::config::ssh_dir();
    if let Err(e) = std::fs::create_dir_all(&control) {
        return Err(format!(
            "ssh control directory {} could not be created: {e}",
            control.display()
        ));
    }
    if master_running(&entry, &control) {
        return Ok(());
    }
    let program = match which_ssh() {
        Ok(p) => p,
        Err(e) => return Err(format!("ssh could not be found for host {name}: {e}")),
    };
    let argv = connect_argv(&entry, &control, batch);
    drive_connect(
        &program,
        &argv,
        || master_running(&entry, &control),
        name,
        prompt_id,
        client,
        CONNECT_TIMEOUT,
    )
    .await
}

/// Whose shell a sudo command runs in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::daemon::executor) enum SudoShell {
    /// A background command's own shell on the daemon host.
    Background,
    /// The session's shell on the daemon host.
    Local,
    /// The shell's own process is an ssh or a sandbox client.
    Remote,
}

impl SudoShell {
    /// The session's shell, whose own process is a `local` one or not.
    pub(super) fn of(local: bool) -> Self {
        if local { Self::Local } else { Self::Remote }
    }
}

/// True when a local shell is back at its prompt: it holds its own terminal,
/// is editing a line, and has no child left that could have asked for a
/// password. All three are needed. `x=$(sudo id)` runs sudo in the shell's own
/// process group, and sudo-rs reads a password in the line editor's mode.
pub(in crate::daemon::executor) async fn back_at_prompt(socket: &Path) -> bool {
    match crate::shell::status(socket, crate::shell::PROBE_TIMEOUT).await {
        Ok(crate::shell::ShellResponse::Status {
            state: crate::shell::ShellState::Idle,
            raw_mode: Some(true),
            pid,
            ..
        }) => !has_child(pid),
        _ => false,
    }
}

/// Whether `pid` has a living child. True when that cannot be read: a
/// password is then typed, as if the program were still waiting.
fn has_child(pid: u32) -> bool {
    std::fs::read_to_string(format!("/proc/{pid}/task/{pid}/children"))
        .map_or(true, |children| !children.trim().is_empty())
}

/// Take what the user typed back out of the output. Two programs reading
/// passwords at once (`sudo a | sudo b`) can leave the terminal's echo on for
/// the second. A very short answer is left alone: it would match anywhere.
pub(in crate::daemon::executor) fn scrub_answers(
    output: &mut Vec<u8>,
    answers: &[zeroize::Zeroizing<Vec<u8>>],
) {
    for answer in answers {
        let typed = answer.trim_ascii_end();
        if typed.len() < 4 {
            continue;
        }
        let mut from = 0;
        while let Some(at) = output[from..].windows(typed.len()).position(|w| w == typed) {
            let at = from + at;
            output.splice(at..at + typed.len(), *b"<REDACTED>");
            from = at + b"<REDACTED>".len();
        }
    }
}

/// Run one sudo command under [`run_command_with_prompts`], classified by
/// [`classify_prompt`], with the retry/give-up semantics.
///
/// The prompt round-trips over the same `tx`/`rx` the tmux path uses. On the
/// third failed password the credential is never sent again; the give-up
/// write of the single `0x03` byte is what cancels the prompt without leaking
/// the credential.
///
/// `host_name` is the destination this command's shell reaches when the run is
/// on a named host, `"local"` for the daemon host: the ssh give-up wording
/// names it, so the model is told *which* host refused. An ssh prompt can
/// only appear on a named host — the daemon host's shell spawns no ssh — so
/// a `local` here never reaches the ssh arms' wording.
///
/// `shell` says two things. Only a shell whose own process runs here has a
/// terminal that says what holds it. And a background command, which nobody
/// watches, is asked about for sudo's own prompt only: a line that merely reads
/// like ssh's must not stop it, and a fingerprint reader may still be touched.
/// It also sends one `KeepAlive` when the command begins, so that whoever
/// serves its prompts knows the shell has read the line.
pub(in crate::daemon::executor) async fn run_sudo_command<'p, C>(
    socket: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
    prompts: SudoPromptArgs<'p, C>,
    host_name: &str,
    shell: SudoShell,
) -> anyhow::Result<CommandOutcome>
where
    C: super::super::client::ToolClient + 'p,
{
    let idx = PTY_SENTINEL_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let sentinel = sudo_sentinel(idx);
    let wrapped_cmd = with_pty_prompt_sentinel(cmd, &sentinel);
    let SudoPromptArgs { id, client, .. } = prompts;
    let attempts = std::sync::Arc::new(std::sync::Mutex::new(SudoAttempts::default()));
    let id = std::sync::Arc::new(id);
    let client: std::sync::Arc<tokio::sync::Mutex<&'p mut C>> =
        std::sync::Arc::new(tokio::sync::Mutex::new(client));
    let sentinel = std::sync::Arc::new(sentinel);
    let host_name = host_name.to_string();
    let socket_path = std::sync::Arc::new(socket.to_path_buf());
    let sent = std::sync::Arc::clone(&attempts);
    let printed = std::sync::Arc::clone(&sentinel);
    let mut result = run_command_with_prompts(
        socket,
        &wrapped_cmd,
        shell_name,
        timeout,
        move |output: &str| {
            let out = output.to_string();
            let id = std::sync::Arc::clone(&id);
            let client = std::sync::Arc::clone(&client);
            let state = std::sync::Arc::clone(&attempts);
            let sentinel = std::sync::Arc::clone(&sentinel);
            let host_name = host_name.clone();
            let socket_path = std::sync::Arc::clone(&socket_path);
            async move {
                let attempts_used = {
                    let s = state.lock().unwrap_or_log();
                    s.answers.len()
                };
                let prompt = if shell == SudoShell::Background {
                    if has_begun(&out)
                        && !std::mem::replace(&mut state.lock().unwrap_or_log().begun, true)
                    {
                        let _ = client.lock().await.send(Response::KeepAlive).await;
                    }
                    sudo_printed(&out, &sentinel).then_some(PromptKind::SudoPassword)
                } else {
                    classify_prompt(&out, &sentinel)
                };
                match prompt {
                    Some(PromptKind::SudoPassword) if attempts_used < MAX_SUDO_RETRIES => {
                        let answer = {
                            let mut client_guard = client.lock().await;
                            credential_round_trip(
                                id.as_ref(),
                                &mut **client_guard,
                                sudo_password_prompt(attempts_used, MAX_SUDO_RETRIES),
                            )
                            .await
                        };
                        let PromptReply::Send(typed) = &answer else {
                            return answer;
                        };
                        // A Ctrl-C from another client ends the command with
                        // no end marker to say so. The password would then be
                        // typed at the shell's own prompt.
                        if shell != SudoShell::Remote && back_at_prompt(&socket_path).await {
                            return PromptReply::Unwanted;
                        }
                        state.lock().unwrap_or_log().answers.push(typed.clone());
                        answer
                    }
                    Some(PromptKind::SudoPassword) => PromptReply::GiveUp(format!(
                        "sudo authentication failed after {MAX_SUDO_RETRIES} incorrect password \
                     attempts — the command was not executed. To avoid password prompts for \
                     repeated operations, install a NOPASSWD sudoers rule with: \
                     `daemoneye install-sudoers <script-name>`"
                    )),
                    Some(PromptKind::Fingerprint) => PromptReply::GiveUp(
                        "sudo is waiting for fingerprint authentication which cannot be satisfied \
                     here — touch the fingerprint reader in a foreground terminal, or install \
                     a NOPASSWD sudoers rule with `daemoneye install-sudoers <script-name>`"
                            .to_string(),
                    ),
                    Some(kind @ (PromptKind::SshPassword | PromptKind::SshPassphrase)) => {
                        // An ssh credential prompt asks for the remote login
                        // or a key passphrase, not for sudo, so it gets its
                        // own wording; the sudo attempt count must not turn
                        // its first answer into a give-up.
                        let mut client_guard = client.lock().await;
                        credential_round_trip(
                            id.as_ref(),
                            &mut **client_guard,
                            ssh_credential_prompt(kind),
                        )
                        .await
                    }
                    Some(PromptKind::SshHostKey) => PromptReply::GiveUp(format!(
                        "ssh is asking whether to trust host {host_name}'s unknown host key, \
                         which cannot be answered here — accept the fingerprint once from \
                         your own terminal, or wait for the new-host approval flow"
                    )),
                    _ if is_ssh_login_refused(&out, &host_name) => PromptReply::GiveUp(format!(
                        "ssh authentication was refused for host {host_name}: Permission \
                         denied — the credentials given did not authenticate and the \
                         command was not executed"
                    )),
                    _ => PromptReply::Wait,
                }
            }
        },
    )
    .await;
    // A command that was timed out has printed as much as one that ended.
    let ran = match &mut result {
        Ok(outcome) => Some(outcome),
        Err(e) => e
            .downcast_mut::<crate::shell::CommandTimedOut>()
            .and_then(|timed_out| timed_out.interrupted.as_mut()),
    };
    if let Some(ran) = ran {
        strip_sudo_prompts(&mut ran.output, &printed);
        scrub_answers(&mut ran.output, &sent.lock().unwrap_or_log().answers);
    }
    result
}

/// Start `cmd` in a local shell like `crate::shell::spawn_command`, with the
/// password path of [`run_sudo_command`]: a prompt goes to whoever serves
/// `relay`, and once nobody does, it is cancelled.
pub(in crate::daemon::executor) fn spawn_sudo_command(
    socket: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
    prompt_id: String,
    relay: super::super::client::RelayClient,
) -> crate::shell::CommandHandle {
    let local = crate::host::HostId::Local;
    let shell = SudoShell::Background;
    spawn_sudo_command_as(
        socket,
        cmd,
        shell_name,
        timeout,
        prompt_id,
        relay,
        local.as_str(),
        shell,
    )
}

/// [`spawn_sudo_command`] for any client, host name and kind of shell: the
/// foreground hand-off (M53 01b3) asks through a watched relay, in the
/// session's own shell. The handle's `reader` ends the run's task, typing
/// nothing more into the shell.
#[allow(clippy::too_many_arguments)]
pub(in crate::daemon::executor) fn spawn_sudo_command_as<C>(
    socket: &Path,
    cmd: &str,
    shell_name: &str,
    timeout: Duration,
    prompt_id: String,
    mut relay: C,
    host: &str,
    shell: SudoShell,
) -> crate::shell::CommandHandle
where
    C: super::super::client::ToolClient + 'static,
{
    let (tx, outcome) = tokio::sync::oneshot::channel();
    let (socket, cmd, shell_name, host) = (
        socket.to_path_buf(),
        cmd.to_string(),
        shell_name.to_string(),
        host.to_string(),
    );
    let task = tokio::spawn(async move {
        let prompts = SudoPromptArgs {
            id: prompt_id,
            client: &mut relay,
        };
        let result =
            run_sudo_command(&socket, &cmd, &shell_name, timeout, prompts, &host, shell).await;
        let _ = tx.send(result);
    });
    crate::shell::CommandHandle {
        outcome,
        reader: Some(task.abort_handle()),
    }
}

/// Record one completed command in the shell's `.meta.json` index, so
/// `read_shell` / `find_in_shells` return what the user would have seen.
/// Everything here is best-effort: the index is derived data, exactly like the
/// memory FTS index, and a failure must never change what the command returns
/// to the model.
pub(in super::super) async fn index_command_output(
    reg: &ShellRegistry,
    cmd: &str,
    id: &ShellId,
    outcome: &CommandOutcome,
    before: Option<u64>,
) {
    let (started_unix, owner, host) = with_shells(reg, |store| {
        store
            .get(id.as_str())
            .map(|record| {
                (
                    record.started_unix,
                    Some(record.owner.key()),
                    Some(record.host.as_str().to_string()),
                )
            })
            .unwrap_or((0, None, None))
    });
    let cast = crate::shell::resolve_cast(id.as_str(), started_unix);
    let Some(before) = before else {
        log::warn!(
            "meta index: no cast file before the command in shell {}; not indexed: {cmd}",
            id.as_str()
        );
        return;
    };
    let range = settle_markers(&cast, before, &outcome.nonce).await;
    let Some((first_byte, end_byte)) = range else {
        log::warn!(
            "meta index: markers for shell {} command `{cmd}` never landed in {} \
             within {CAST_SETTLE_TIMEOUT:?}; not indexed",
            id.as_str(),
            cast.display()
        );
        return;
    };
    let record = CommandRecord {
        index: 0,
        command: cmd.to_owned(),
        started: before as f64,
        ended: after_cast_len(&cast, before) as f64,
        exit_code: outcome.exit_code,
        first_byte,
        end_byte,
    };
    let meta_path = meta_path_for(&cast);
    if let Err(e) = MetaIndex::append(
        &meta_path,
        &cast,
        id.as_str(),
        started_unix,
        owner.as_deref(),
        host.as_deref(),
        record,
    ) {
        log::warn!(
            "meta index: appending to {} failed, command output is unaffected: {e}",
            meta_path.display()
        );
    }
}

async fn settle_markers(
    cast: &Path,
    before: u64,
    nonce: &crate::shell::Nonce,
) -> Option<(u64, u64)> {
    let deadline = tokio::time::Instant::now() + CAST_SETTLE_TIMEOUT;
    loop {
        let after = match std::fs::metadata(cast) {
            Ok(m) => m.len(),
            Err(e) => {
                log::warn!("meta index: cast {} vanished mid-read: {e}", cast.display());
                return None;
            }
        };
        if after > before
            && let Ok(slice) = read_cast_slice(cast, before, after)
            && let Some((first, end)) = marked_inner_range(&slice, nonce)
        {
            return Some((before + first, before + end));
        }
        if tokio::time::Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(CAST_SETTLE_POLL).await;
    }
}

fn after_cast_len(cast: &Path, before: u64) -> u64 {
    std::fs::metadata(cast)
        .map(|m| m.len())
        .unwrap_or(before)
        .max(before)
}

fn read_cast_slice(cast: &Path, before: u64, after: u64) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(cast)?;
    file.seek(SeekFrom::Start(before))?;
    let mut buf = vec![0u8; (after - before) as usize];
    file.read_exact(&mut buf)?;
    Ok(buf)
}
