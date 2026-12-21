use super::super::ToolCallOutcome;
use super::super::shell_exec::RefusedBeforeWrite;
use super::file_gate;
#[cfg(test)]
use crate::ipc::Response;
use crate::shell::Owner;

/// The spawn closure a write op hands the transport: production resolves it
/// to a detached ssh host, a test to an in-process PTY. Boxed because the two
/// arms of the caller's host match produce different closure types.
pub(super) type WriteSpawn = Box<
    dyn FnOnce(
            crate::shell::ShellId,
        )
            -> std::pin::Pin<Box<dyn std::future::Future<Output = anyhow::Result<()>> + Send>>
        + Send,
>;

/// The production spawn: a detached `daemoneye shell-host` running ssh to
/// `name`, in the daemon user's own PTY.
pub(super) fn production_spawn(name: &str) -> WriteSpawn {
    let name = name.to_string();
    Box::new(move |id| {
        let (rows, cols) = crate::shell::spawn_size();
        Box::pin(async move { crate::shell::spawn_ssh_host(id, &name, rows, cols).await })
    })
}

/// The timeout one remote write is given, in seconds — the pane path's own
/// value, carried over unchanged.
const REMOTE_WRITE_TIMEOUT_SECS: u64 = 30;

/// The owner key a remote `edit_file` run claims its shell under, the same
/// tool-keyed shape `read_file` uses (`chat:read_file`): shells a write
/// claims are keyed to the tool, not the session id, so reuse on a host is
/// deterministic per call site and a chat session and a ghost cannot collide.
fn owner_key() -> String {
    "edit_file".to_string()
}

pub(super) struct RemoteWriteSpec<'a> {
    pub shells: &'a crate::shell::ShellRegistry,
    pub stat_label: String,
    pub host: &'a crate::host::HostId,
    pub cmd: String,
    pub event_name: &'static str,
    pub event_payload: serde_json::Value,
    pub ok_msg: String,
    pub unclear_msg: String,
}

pub(super) async fn execute_remote_host_write<F>(
    spec: RemoteWriteSpec<'_>,
    spawn: WriteSpawn,
    err_formatter: F,
) -> ToolCallOutcome
where
    F: FnOnce(&str) -> String,
{
    let cmd_id = crate::daemon::stats::start_command(&spec.stat_label, "foreground");
    let snap = match super::run_in_host_shell(
        spec.shells,
        Owner::Chat(owner_key()),
        spec.host.clone(),
        &spec.cmd,
        REMOTE_WRITE_TIMEOUT_SECS,
        spawn,
    )
    .await
    {
        Ok(s) => s,
        Err(e) => {
            crate::daemon::stats::finish_command(cmd_id, 1);
            return ToolCallOutcome::Result(format!("Error: {}", e));
        }
    };
    match super::remote_write_outcome(&snap) {
        Some(Ok(_)) => {
            crate::daemon::stats::finish_command(cmd_id, 0);
            crate::daemon::utils::log_event(spec.event_name, spec.event_payload);
            ToolCallOutcome::Result(spec.ok_msg)
        }
        Some(Err(line)) => {
            crate::daemon::stats::finish_command(cmd_id, 1);
            ToolCallOutcome::Result(err_formatter(&line))
        }
        None => {
            crate::daemon::stats::finish_command(cmd_id, 1);
            ToolCallOutcome::Result(spec.unclear_msg)
        }
    }
}

// ---------------------------------------------------------------------------
// operation = "edit"
// ---------------------------------------------------------------------------

pub(super) struct RunEditArgs<'a> {
    pub id: &'a str,
    pub path: &'a str,
    pub old_string: &'a str,
    pub new_string: &'a str,
    pub host: &'a crate::host::HostId,
    pub sudo: bool,
}

/// The production spawn for `host`: `Named(name)` spawns ssh to it, `Local`
/// never spawns (the local write path is direct filesystem access) and gets a
/// closure that is never called.
pub(super) fn production_spawn_for(host: &crate::host::HostId) -> WriteSpawn {
    match host {
        crate::host::HostId::Local => Box::new(|_id| Box::pin(async { Ok(()) })),
        crate::host::HostId::Named(name) => production_spawn(name),
    }
}

/// What a sudo edit that failed to run tells the model. Worded for a file
/// operation: it names the file and the host, never a shell id (the edit
/// claims its shell under an owner key, not an id the model could use), and
/// never advises a `shell` parameter `edit_file` does not have.
fn root_edit_error_text(path: &str, host: &str, e: &anyhow::Error) -> String {
    let chain = super::super::error_chain(e);
    if e.chain().any(|c| c.is::<crate::shell::PromptGivenUp>()) {
        format!(
            "Error: the sudo edit of {path} on host {host} did not run: {chain}. \
             The password prompt was cancelled, so {path} was not changed."
        )
    } else if e.chain().any(|c| c.is::<crate::shell::ShellExited>()) {
        format!(
            "Error: the sudo edit of {path} on host {host} did not run: {chain}. \
             The shell on host {host} exited before the edit ran, so {path} was \
             not changed; retrying the edit opens a new shell there."
        )
    } else if let Some(refused) = e
        .chain()
        .find_map(|c| c.downcast_ref::<RefusedBeforeWrite>())
    {
        // A busy shell's own text names `send_input` and `shell: "new"`,
        // which are no use here.
        let why = match refused {
            RefusedBeforeWrite::Busy => "the shell it was to use there became busy".to_string(),
            _ => chain,
        };
        format!(
            "Error: the sudo edit of {path} on host {host} did not run: {why}. \
             {path} was not changed, so the edit can be retried."
        )
    } else {
        format!(
            "Error: the sudo edit of {path} on host {host} did not finish: {chain}. \
             It may still complete on the host — read {path} before retrying, or a \
             retry could apply the edit twice."
        )
    }
}

/// Whose shell a sudo edit runs in, and which: one where sudo is still
/// authorized on `host`, the session's own first, then the edit tool's. With
/// neither, the edit tool's reuse rule decides, as for any other edit.
async fn sudo_edit_shell(
    shells: &crate::shell::ShellRegistry,
    session_id: Option<&str>,
    host: &crate::host::HostId,
) -> (Owner, Option<crate::shell::ShellId>) {
    let tool = Owner::Chat(owner_key());
    for owner in [super::super::chat_owner(session_id), tool.clone()] {
        let picked =
            super::super::dispatch_foreground::authorized_shell(shells, &owner, host).await;
        if picked.is_some() {
            return (owner, picked);
        }
    }
    (tool, None)
}

pub(super) async fn run_edit<C>(
    shells: &crate::shell::ShellRegistry,
    args: RunEditArgs<'_>,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let spawn = production_spawn_for(args.host);
    run_edit_with_spawn(shells, args, session_id, sessions, human, client, spawn).await
}

/// `run_edit` with the spawn seam explicit — tests inject an in-process PTY
/// host here instead of the production ssh spawn.
pub(super) async fn run_edit_with_spawn<C>(
    shells: &crate::shell::ShellRegistry,
    args: RunEditArgs<'_>,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    match args.host {
        crate::host::HostId::Local => {
            run_local_edit(args, session_id, sessions, human, client).await
        }
        crate::host::HostId::Named(name) => {
            run_remote_edit(
                shells, &args, name, session_id, sessions, human, client, spawn,
            )
            .await
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_remote_edit<C>(
    shells: &crate::shell::ShellRegistry,
    args: &RunEditArgs<'_>,
    name: &str,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let &RunEditArgs {
        id,
        path,
        old_string,
        new_string,
        host,
        sudo,
    } = args;
    let panel = super::file_gate::file_op_panel(
        "Edit file",
        path,
        None,
        sudo,
        super::file_gate::edit_diff(path, old_string, new_string),
    );
    if let Err(outcome) =
        super::file_gate::ask_file_gate(id, session_id, host, sudo, panel, sessions, human, client)
            .await?
    {
        return Ok(outcome);
    }

    if sudo {
        let cmd_id =
            crate::daemon::stats::start_command(&format!("edit_file {}", path), "foreground");
        let cmd = super::write::build_remote_sudo_edit_cmd(path, old_string, new_string);
        let max_per_owner = crate::config::current().shells.max_per_owner;
        let (owner, shell) = sudo_edit_shell(shells, session_id, host).await;
        let run = super::super::shell_exec::run_in_shell_with_prompts(
            shells,
            owner,
            &cmd,
            max_per_owner,
            shell.as_ref().map(|id| id.as_str()),
            Some(REMOTE_WRITE_TIMEOUT_SECS),
            id,
            client,
            host.clone(),
            spawn,
        )
        .await;
        let text = match run {
            Ok((_, result)) => result.text,
            Err(e) => {
                crate::daemon::stats::finish_command(cmd_id, 1);
                return Ok(ToolCallOutcome::Result(root_edit_error_text(
                    path, name, &e,
                )));
            }
        };
        match super::remote_write_outcome(&text) {
            Some(Ok(_)) => {
                crate::daemon::stats::finish_command(cmd_id, 0);
                crate::daemon::utils::log_event(
                    "file_edit",
                    serde_json::json!({ "session": session_id.unwrap_or("-"), "path": path, "remote_host": name, "sudo": true }),
                );
                return Ok(ToolCallOutcome::Result(format!(
                    "Edited {path} on host {name}."
                )));
            }
            Some(Err(line)) => {
                crate::daemon::stats::finish_command(cmd_id, 1);
                return Ok(ToolCallOutcome::Result(format!(
                    "Error editing {path}: {line}"
                )));
            }
            None => {}
        }
        crate::daemon::stats::finish_command(cmd_id, 1);
        let tail = text.lines().rev().find(|l| !l.trim().is_empty());
        return Ok(ToolCallOutcome::Result(format!(
            "Error: the sudo edit of {path} on host {name} did not run — the password \
             was not accepted or sudo refused it. Output: {}",
            tail.unwrap_or("(no output)")
        )));
    }

    Ok(execute_remote_host_write(
        RemoteWriteSpec {
            shells,
            stat_label: format!("edit_file {}", path),
            host,
            cmd: super::write::build_remote_edit_cmd(path, old_string, new_string),
            event_name: "file_edit",
            event_payload: serde_json::json!({
                "session": session_id.unwrap_or("-"),
                "path": path,
                "remote_host": name,
            }),
            ok_msg: format!("Edited {path} on host {name}."),
            unclear_msg: format!(
                "Edit command completed but result was unclear. Check {} manually.",
                path
            ),
        },
        spawn,
        |line| format!("Error editing {path}: {line}"),
    )
    .await)
}

async fn run_local_edit<C>(
    args: RunEditArgs<'_>,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let RunEditArgs {
        id,
        path,
        old_string,
        new_string,
        host,
        sudo,
        ..
    } = args;
    let std_path = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error: cannot resolve path {}: {}",
                path, e
            )));
        }
    };
    let original = match super::read::read_text_capped(&std_path) {
        Ok(s) => s,
        Err(e) => {
            return Ok(ToolCallOutcome::Result(format!(
                "Error reading {}: {}",
                path, e
            )));
        }
    };

    let count = original.matches(old_string).count();
    if count == 0 {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: old_string not found in {}.",
            path
        )));
    }
    if count > 1 {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: old_string appears {} times in {}. \
             Add more surrounding context to make it unique.",
            count, path
        )));
    }

    let updated = original.replacen(old_string, new_string, 1);

    let panel = super::file_gate::file_op_panel(
        "Edit file",
        path,
        None,
        sudo,
        super::file_gate::edit_diff(path, old_string, new_string),
    );
    if let Err(outcome) =
        super::file_gate::ask_file_gate(id, session_id, host, sudo, panel, sessions, human, client)
            .await?
    {
        return Ok(outcome);
    }

    let cmd_id = crate::daemon::stats::start_command(&format!("edit_file {}", path), "foreground");
    if let Err(err_msg) = commit_local_edit_atomic(&std_path, path, &updated) {
        crate::daemon::stats::finish_command(cmd_id, 1);
        return Ok(ToolCallOutcome::Result(err_msg));
    }

    crate::daemon::stats::finish_command(cmd_id, 0);
    crate::daemon::utils::log_event(
        "file_edit",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "path": path }),
    );

    let old_lines = old_string.lines().count();
    let new_lines = new_string.lines().count();
    Ok(ToolCallOutcome::Result(format!(
        "Edited {}: replaced {} line(s) with {} line(s).",
        path, old_lines, new_lines
    )))
}

fn commit_local_edit_atomic(
    std_path: &std::path::Path,
    display_path: &str,
    updated: &str,
) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt as _;
    use std::os::unix::fs::PermissionsExt as _;
    let original_mode = std::fs::metadata(std_path)
        .map(|md| md.permissions().mode())
        .map_err(|e| format!("Error reading {}: {}", display_path, e))?;
    let original_owner = std::fs::metadata(std_path)
        .map(|md| (md.uid(), md.gid()))
        .unwrap_or((u32::MAX, u32::MAX));
    let (tmp_path, mut tmp_file) = copy::exclusive_temp_file(std_path)
        .map_err(|e| format!("Error writing temp file: {}", e))?;
    let cleanup = |tmp: &std::path::Path| {
        let _ = std::fs::remove_file(tmp);
    };
    let fail = |msg: String, tmp: &std::path::Path| -> Result<(), String> {
        cleanup(tmp);
        Err(msg)
    };
    use std::io::Write as _;
    if let Err(e) = tmp_file.write_all(updated.as_bytes()) {
        return fail(format!("Error writing temp file: {}", e), &tmp_path);
    }
    if let Err(e) =
        std::fs::set_permissions(&tmp_path, std::fs::Permissions::from_mode(original_mode))
    {
        return fail(
            format!("Error preserving the file's permissions: {}", e),
            &tmp_path,
        );
    }
    let _ = std::os::unix::fs::chown(&tmp_path, Some(original_owner.0), Some(original_owner.1));
    if let Err(e) = std::fs::rename(&tmp_path, std_path) {
        return fail(format!("Error committing edit: {}", e), &tmp_path);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// operation = "create"
// ---------------------------------------------------------------------------

fn build_remote_create_cmd(path: &str, content: &str) -> String {
    let path_hex = super::to_hex(path);
    let content_hex = super::to_hex(content);

    let py = format!(
        "import os,sys,tempfile\n\
         p=bytes.fromhex('{path_hex}').decode()\n\
         c=bytes.fromhex('{content_hex}').decode()\n\
         if os.path.exists(p): print('DE_ERROR: file already exists: '+p); sys.exit(1)\n\
         t=None\n\
         try:\n\
         \x20 os.makedirs(os.path.dirname(p) or '.', exist_ok=True)\n\
         \x20 m=os.umask(0); os.umask(m)\n\
         \x20 fd,t=tempfile.mkstemp(suffix='.de_tmp',prefix='.',dir=os.path.dirname(p) or '.')\n\
         \x20 f=os.fdopen(fd,'w')\n\
         \x20 f.write(c)\n\
         \x20 f.flush()\n\
         \x20 os.fchmod(fd,0o666&~m)\n\
         \x20 f.close()\n\
         \x20 os.rename(t,p)\n\
         except BaseException as e:\n\
         \x20 if t:\n\
         \x20  try: os.unlink(t)\n\
         \x20  except OSError: pass\n\
         \x20 print('DE_ERROR: create failed: '+(str(e) or type(e).__name__)); sys.exit(1)\n\
         print('DE_OK: Created '+p)\n"
    );
    let py_hex = super::to_hex(&py);

    let pl = format!(
        "use File::Path qw(make_path);\n\
         use File::Basename qw(dirname);\n\
         use File::Temp qw(tempfile);\n\
         my $p=pack('H*','{path_hex}');\n\
         my $c=pack('H*','{content_hex}');\n\
         if(-e $p){{print \"DE_ERROR: file already exists\\n\";exit 1}}\n\
         make_path(dirname($p));\n\
         my $m=umask;\n\
         my ($f,$t);\n\
         my $ok=eval{{\n\
         \x20 ($f,$t)=tempfile('.deXXXXXXXX',DIR=>dirname($p),SUFFIX=>'.de_tmp',UNLINK=>0) or die \"tempfile: $!\";\n\
         \x20 print $f $c or die \"write: $!\";\n\
         \x20 $f->flush or die \"flush: $!\";\n\
         \x20 chmod(0666&~$m,$f) or die \"chmod: $!\";\n\
         \x20 close($f) or die \"close: $!\";\n\
         \x20 rename($t,$p) or die \"rename: $!\";\n\
         \x20 1}};\n\
         if(!$ok){{my $e=$@;$e=~s/\\s+at .* line \\d+\\.?\\s*//;$e=~s/\\s+$//;close($f) if $f;unlink($t) if $t;print \"DE_ERROR: create failed: \".($e ne ''?$e:'unknown error').\"\\n\";exit 1}}\n\
         print \"DE_OK: Created $p\\n\";\n"
    );
    let pl_hex = super::to_hex(&pl);

    format!(
        "if command -v python3 >/dev/null 2>&1; then \
            python3 -c \"exec(bytes.fromhex('{py_hex}').decode())\" 2>&1; \
         else \
            perl -e 'eval(pack(\"H*\",\"{pl_hex}\"))' 2>&1; \
         fi; echo '__DE_DONE__'"
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) async fn run_create<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    path: &str,
    content: Option<&str>,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let spawn = production_spawn_for(host);
    run_create_with_spawn(
        shells, id, path, content, host, session_id, sessions, human, client, spawn,
    )
    .await
}

/// `run_create` with the spawn seam explicit — tests inject an in-process
/// PTY host here instead of the production ssh spawn.
#[allow(clippy::too_many_arguments)]
pub(super) async fn run_create_with_spawn<C>(
    shells: &crate::shell::ShellRegistry,
    id: &str,
    path: &str,
    content: Option<&str>,
    host: &crate::host::HostId,
    session_id: Option<&str>,
    sessions: &crate::daemon::session::SessionStore,
    human: bool,
    client: &mut C,
    spawn: WriteSpawn,
) -> anyhow::Result<ToolCallOutcome>
where
    C: super::super::client::ToolClient,
{
    let content = match content {
        Some(c) => c,
        None => {
            return Ok(ToolCallOutcome::Result(
                "Error: content is required for operation=\"create\".".to_string(),
            ));
        }
    };

    // ── Host resolution: `Local` is the daemon host, `Named` a remote ──────
    match host {
        crate::host::HostId::Local => {}
        crate::host::HostId::Named(name) => {
            let panel = super::file_gate::file_op_panel(
                "Create file",
                path,
                None,
                false,
                super::file_gate::create_diff(path, content),
            );
            if let Err(outcome) = super::file_gate::ask_file_gate(
                id, session_id, host, false, panel, sessions, human, client,
            )
            .await?
            {
                return Ok(outcome);
            }
            return Ok(execute_remote_host_write(
                RemoteWriteSpec {
                    shells,
                    stat_label: format!("create_file {}", path),
                    host,
                    cmd: build_remote_create_cmd(path, content),
                    event_name: "file_create",
                    event_payload: serde_json::json!({
                        "session": session_id.unwrap_or("-"),
                        "path": path,
                        "remote_host": name,
                    }),
                    ok_msg: format!("Created {path} on host {name}."),
                    unclear_msg: format!(
                        "Create command completed but result was unclear. Check {} manually.",
                        path
                    ),
                },
                spawn,
                |line| format!("Error creating {path}: {line}"),
            )
            .await);
        }
    }

    // ── Local path ────────────────────────────────────────────────────────
    // For create, path need not exist yet — use parent to check directory.
    let std_path = std::path::Path::new(path);
    if std_path.exists() {
        return Ok(ToolCallOutcome::Result(format!(
            "Error: file already exists: {}. Use operation=\"edit\" to modify it.",
            path
        )));
    }

    let panel = super::file_gate::file_op_panel(
        "Create file",
        path,
        None,
        false,
        super::file_gate::create_diff(path, content),
    );
    if let Err(outcome) =
        super::file_gate::ask_file_gate(id, session_id, host, false, panel, sessions, human, client)
            .await?
    {
        return Ok(outcome);
    }

    let cmd_id =
        crate::daemon::stats::start_command(&format!("create_file {}", path), "foreground");

    // Ensure parent directory exists.
    if let Some(parent) = std_path.parent()
        && !parent.as_os_str().is_empty()
        && let Err(e) = std::fs::create_dir_all(parent)
    {
        crate::daemon::stats::finish_command(cmd_id, 1);
        return Ok(ToolCallOutcome::Result(format!(
            "Error creating parent directory: {}",
            e
        )));
    }

    if let Err(msg) = commit_local_create(std_path, content) {
        crate::daemon::stats::finish_command(cmd_id, 1);
        return Ok(ToolCallOutcome::Result(msg));
    }

    crate::daemon::stats::finish_command(cmd_id, 0);
    crate::daemon::utils::log_event(
        "file_create",
        serde_json::json!({ "session": session_id.unwrap_or("-"), "path": path }),
    );
    let line_count = content.lines().count();
    Ok(ToolCallOutcome::Result(format!(
        "Created {}: {} line(s).",
        path, line_count
    )))
}

/// Write `content` to `std_path` through an exclusive temp and rename it into
/// place, mirroring [`commit_local_edit_atomic`]: the temp is `O_EXCL` at a
/// random name, and any failure after the open removes it.
fn commit_local_create(std_path: &std::path::Path, content: &str) -> Result<(), String> {
    copy::write_via_exclusive_temp(std_path, content)
}

#[path = "ops_copy.rs"]
mod copy;
#[path = "ops_delete.rs"]
mod delete;
#[cfg(test)]
use copy::copy_tmp_path;
#[cfg(test)]
use copy::exclusive_temp_file;
pub(super) use copy::run_copy;
#[cfg(test)]
use copy::run_copy_with_spawn;
pub(super) use delete::run_delete;
#[cfg(test)]
use delete::run_delete_with_spawn;

#[cfg(test)]
#[path = "ops_config_tests.rs"]
mod config_tests;
#[cfg(test)]
#[path = "ops_site_tests.rs"]
mod site_tests;
#[cfg(test)]
#[path = "ops_tests.rs"]
mod tests;
