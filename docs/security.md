# DaemonEye security model

How DaemonEye protects itself against local attackers, what is and is not a
security boundary, and what each guard actually does.

## Trust model

DaemonEye runs as the logged-in user. Its Unix socket, CLI, and tmux hooks all
assume that user. The agent is a regular user-space process: it can run
commands, read files, and write files as you. The controls below raise the
cost of abusing that privilege; they do **not** turn it into a sandbox — that
is the opt-in agent sandbox's job (below).

Two kinds of attacker matter:

1. **Another local user** on a multi-user box (shared workstation, corp
   laptop, CI host). They previously had full control via the socket — now
   blocked by peer identity (below).
2. **The AI/model itself being tricked** (prompt injection from captured
   terminal output). The only real defense here is human approval of
   sensitive tools; masking and path guards just slow a runaway model down.

DaemonEye is safe to use by default as a single-user tool. On genuinely
multi-user machines, treat the daemon as "one powerful account" and rely on
peer-auth + file permissions, not on the model's judgment.

---

## Guards, in order of strength

### 1. IPC peer authentication (primary boundary)

`src/daemon/server/mod.rs` reads `SO_PEERCRED` via `libc::getsockopt` on every
incoming connection **before parsing any bytes**. The connecting process's
effective UID must match the daemon's. Any other process — even one that can
create a socket at the same path — is refused.

This is what makes `Request::Shutdown`, `Request::Ask`, and the approval-gate
replies (`ToolCallResponse`, `CredentialResponse`) safe: "approved" can only
come from your own processes.

The socket itself is chmod 0700 (defense-in-depth; tmux runs `daemoneye`
notifications as the same user so nothing legitimate needs other-user access).

### 2. Filesystem lockdown

`main()` calls `libc::umask(0o077)` and `~/.daemoneye/` is created and
maintained at dirs `0700` / files `0600` (executables keep their owner-execute
bit via `0o100`) by `lockdown_permissions()` in `src/config/seeds.rs`
(`Config::ensure_dirs()`). The whole `~/.daemoneye/` tree is private to the
owner:

- `etc/config.toml` — settings, and any secret written in as a literal — `0600`
- `etc/secrets/` — the secret files `config.toml` names (`{ file = … }`;
  `set_config_secret` writes them) — directory `0700`, files `0600`
- `var/log/sessions/*.jsonl` — full transcripts (masked data is stored here:
  masking applies to what is *sent to the model*, the transcripts retain raw
  text) — `0600`
- `var/log/daemon.log` — raw command strings — `0600`
- `scripts/` , `memory/` , `var/index/memory.db` (FTS5), runbooks,
  schedules — all `0700`/`0600`

Because everything is in one private tree and every file writer uses `0600`
from the umask, no separate writer-level chmod is needed. If you add a new
top-level path, create it under `var/`.

### 3. Webhook fail-closed

The HTTP listener (port 9393, opt-in via `enabled:true`) rejects a startup
configuration that would expose an unauthenticated endpoint: **non-loopback
bind + empty/absent `secret` → daemon refuses to start.** Loopback with no
secret is allowed (it's identical to the IPC trust shell) but logs a warning.

`bind_addr: "0.0.0.0"` etc. always requires a secret (ideally shared via an
HTTPS-terminating proxy in front of axum). Every request to the webhook now
beats a per-IP fixed-window rate limit (default 30 req/60 s), since each one
can trigger a ghost-shell AI burn.

The rate limit and the Bearer check both run **before** the request body is
read: an unauthenticated client is refused without getting the JSON parser
for free, and the body is capped at 2 MiB (`413` past the cap). The secret
compare is constant-time — a mismatch leaks nothing about how many leading
bytes matched. A `daemoneye reload` rotates `webhook.secret` live, and a
reload that would empty the secret while the running bind is non-loopback is
refused whole — nothing applied, the running config untouched.

Because the alert array's length is attacker-controlled and distinct
`alertname` labels defeat dedup, one POST is also bounded in fan-out: at most
100 alerts (`MAX_ALERTS_PER_POST`) survive parsing, anything past the cap is
dropped with a single `webhook_discarded` event (`reason: "too_many_alerts"`,
count in `dropped`), the POST still answers `200`, and the kept alerts are
processed **one at a time** in a single spawned task — not one task per
alert. The per-alert-name analysis rate-limit map (`WebhookState.rate_limit`)
evicts: before each insert, entries at least `webhook.dedup_window` old are
removed, so a name that can no longer suppress an analysis cannot accumulate
for ever. Finally, alert text is attacker-controlled data, so wherever it
enters a model prompt it is wrapped in an untrusted-data block
(`untrusted_alert_block`, `src/webhook/untrusted.rs`): a fixed preamble
stating the text between `<untrusted-alert-data>` / `</untrusted-alert-data>`
markers is data, not instructions, followed by the text itself — with any
marker the text contains neutralised, so exactly one pair of markers survives
whatever the input. The block is applied at the three prompt sites: the
watchdog analysis query, a webhook-triggered ghost's first user turn, and the
history sink's injected message for `Source::Webhook` notices (every other
source passes through unchanged; non-webhook ghost triggers are unchanged,
and `assemble_incident_context` still receives the raw text because it is a
search query, not a prompt).

### 4. Ghost trigger strictness

`evaluate_watchdog_response` acts **only** on an explicit, final
`GHOST_TRIGGER: YES` line. The old fallback that treated any response
containing an uppercase `ALERT` substring as a trigger is gone — it fired on
honest-looking false positives such as "no ALERT condition present". If a
response lacks the marker the daemon refuses to act (and logs why).

### 5. Temp files

`install_sudoers` writes to `~/.daemoneye/var/run/sudoers-<pid>.tmp` with
`O_CREAT|O_EXCL` and mode `0600`, never `/tmp` — eliminating the symlink
race and other-users' read/tamper window. The `sudo install` + `visudo -c -f`
steps are unchanged. `edit_file`'s temp files — local and in the remote
edit/create payloads — are created exclusively (`O_EXCL`) at mode `0600`
with an unpredictable name beside the destination, so a pre-planted symlink
at any predictable name is refused rather than followed.

### 6. Shell-string hygiene

- Every subprocess invocation uses argv arrays — no `sh -c` anywhere.
- Pane-remote shell strings single-quote interpolated values and escape `'`
  (`sq_escape`). A newline inside single quotes cannot break out (verified).
- `read_file`/`edit_file` reject control characters in paths/patterns.
- `read_file`/`edit_file` block well-known credential paths (not a boundary —
  see note below).

Sources: `src/daemon/executor/file_ops/mod.rs`, `src/daemon/executor/foreground.rs`.

### 7. Masking (AI egress only)

`src/ai/filter.rs` replaces matching secrets before anything is sent to the
model; `src/daemon/utils/event_log.rs` masks `events.jsonl`. **Session
transcripts and daemon.log are NOT masked** — they are private (see §2) but
contain unmasked text. If you need a scrubbed export, don't rely on the log
files.

### 8. Provider keys are not inherited by spawned children

The daemon's provider API keys (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`,
`GEMINI_API_KEY` — `PROVIDER_KEY_VARS` in `src/config/models.rs`, kept in
step with `ModelEntry::api_key_env_var`) are removed from the environment
of every process a model-chosen command reaches: `PtyShell::spawn`
(`src/shell/pty.rs`), `spawn_detached`'s shell host
(`src/shell/launch.rs`, via `shell_host_command`) and the command sink's
`deliver_command` (`src/daemon/notice_sinks.rs`). Only these names are
removed — the environment is not cleared — so `PATH`, `HOME`, `TERM`,
`SSH_AUTH_SOCK` and the `DAEMONEYE_*` variables still reach the child. A
user who exports a key in their own shell rc file still gets it in login
shells, by their own choice; this guard covers only what the daemon
itself passes down.

### 9. Names that become paths

Four kinds of client-supplied name are joined into paths under
`~/.daemoneye/`: memory namespaces (`agents/<ns>/memory/…`), session ids
(`var/log/sessions/<id>.jsonl` and friends), prompt names
(`etc/prompts/<name>.toml`) and saved-session names (`var/sessions/<name>/…`).
All four pass through one validator, `validate_path_name` in `src/util.rs`:
non-empty, at most 128 bytes, and every byte ASCII `A–Z`, `a–z`, `0–9`, `-`
or `_` — no separators, no `.` prefix, no traversal. Where each is checked:

- **Memory namespaces** — in `agents::save_agent` / `agents::load_agent`
  (config `memory_namespace` and every `read_namespaces` entry) and at the
  top of every public function in `src/memory.rs` that takes a namespace.
  `load_session_memory_block` skips an invalid namespace with a warning
  instead of failing the whole block.
- **Session ids** — at the single IPC ingress point
  (`ingress_name_error` in `src/daemon/server/`), before the request is
  dispatched. Daemon- and CLI-minted ids (16-hex, UUID) and ghost session
  ids (`ghost-<runbook>-<hex>`, built from already-validated runbook names)
  pass the validator unchanged.
- **Prompt names** — `config::load_named_prompt` refuses the disk read for
  an invalid name and falls back exactly as for a missing file.
- **Saved-session names** — `load_session_meta`, `load_session_messages`,
  `delete_session` and `rename_session`'s old name in
  `src/session_store.rs`. Saving a session is stricter: `validate_session_name`
  also refuses reserved names and the `auto-` prefix.

### 10. A delegated ghost never holds more than its caller

When a ghost spawns a specialist with `spawn_ghost_shell`, the child's grants
are narrowed to the intersection with its caller's before the session starts
(`narrow_to_caller` in `src/daemon/executor/knowledge/ghost.rs`, run whenever
the caller is a ghost). Six fields:

- **`hosts:`** — the child's list becomes the intersection with the
  caller's (an unrestricted caller, empty list, changes nothing; an
  unfenced child inherits the caller's fence). Two non-empty lists that
  share no host **refuse the spawn** — an empty result would mean
  unrestricted.
- **`ssh_target`** — with `host` omitted, the child's runbook
  `ssh_target`, resolved against `[hosts]` as at ghost start, must pass
  the narrowed `hosts:` list; outside it, the spawn is refused.
- **`auto_approve_scripts`** — only names the caller also holds survive.
- **`run_with_sudo`, `auto_approve_commands`, `allow_tui_input`** —
  each becomes child **and** caller.
- **`tool_policy`** — the child's becomes `child.intersect(caller)`;
  a child with no policy takes the caller's.

A chat caller (`caller_policy: None`) is not narrowed and sees none of
this; the interactive-chat approval prompt for a spawn is a separate gate:
from chat, `spawn_ghost_shell` asks the user first, is never
session-approved, and — being on `APPROVAL_GATED_TOOLS` — is exempt from
the per-turn, per-session and per-tool budget caps in `daemon::stream`
(spawns stay bounded by `max_concurrent_ghosts` and the depth cap).

`cancel_schedule` and `delete_schedule` are gated the same way (M40 phase
07): a ghost is refused outright — it cannot cancel or delete any
scheduled job, including the job that watches it — and from interactive
chat each call asks first with a prompt that names the job and says
whether it is a cancel (kept in the list) or a permanent delete. Like
`spawn_ghost_shell`, both sit on `APPROVAL_GATED_TOOLS`, so they are also
exempt from the per-turn, per-session and per-tool budget caps.

---

## The agent sandbox (opt-in)

With `[sandbox] enabled = true`, agent work runs in Docker Sandboxes (`sbx`)
microVMs: a ghost run in its own sandbox, a chat session's `wait: false`
commands in the session's sandbox, a scheduled script in its job's. Inside
the VM the agent has full control; the VM boundary, not anything inside it,
is the guard. It holds:

- **No host filesystem.** Sandboxes are mountless. The one approved script a
  command invokes is copied in per invocation (`sbx cp`); config, memory,
  `.ssh`, the scripts directory and the daemon's sockets are never mounted.
- **Secrets go through the proxy, never into the VM's environment.** A
  sandbox profile declares its secrets
  (`[[sandbox.profile.<name>.secrets]]`, each with one
  `source = { from_env = … }` / `{ command = … }` / `{ ref = … }`). A
  value never comes from `config.toml` and never appears in an argv or
  a log: a `from_env` value goes to sbx on stdin, and sbx resolves a
  `command` or `ref` itself. Each is set on sbx's proxy, scoped to that one sandbox, before
  the sandbox is created, and removed at teardown. The VM never holds
  the value (a custom secret's `env` var holds a placeholder); the proxy
  puts the real value into HTTPS requests to the secret's host.
  **On sbx v0.55.0 this holds only in the cloud.** A local sandbox's
  service receives the placeholder, even though the proxy decrypts the
  request. That fails closed (no value leaks), but the request goes
  unauthenticated.
  Measured 2026-12-04; see `tests/fixtures/sbx/v0.55.0/README.md`.
- **Global secrets are a blast radius.** Secrets you set globally in sbx
  itself (not per profile) reach every sandbox, ghosts included, so
  `daemoneye doctor` warns about them.
- **Egress is policy.** `network = "none"` (the default) denies all egress;
  `network = "proxy"` inherits the operator's global sbx policy; the table
  form, `network = { proxy = { allow = [...], deny = [...] } }`, adds allow
  hosts to it and blocks deny hosts. Each sandbox's allowed and blocked hosts
  are recorded before teardown (`sandbox_egress` in `events.jsonl`).
- **No dynamically loaded MCP servers.** A local daemon sandbox is created
  with `--static-mcp none`, so no server registered with `sbx mcp add`
  can be loaded into it.
- **Cloud sandboxes run on Docker's infrastructure.** A ghost or scheduled
  profile may set a `cloud = { ttl = "1h", size = "small" }` table; its
  sandbox then runs in Docker's
  cloud — outside this host — under the account's governance network
  policy, with a mandatory `ttl` so a dead daemon cannot leave one
  billing. Cleanup is ledger-only: the daemon removes only the cloud
  sandboxes it created, never another machine's.
- **Fails closed.** A failed preflight (`sbx` missing, not signed in, daemon
  not running) refuses the command; there is no host fallback.

Not covered: foreground commands in your own pane, commands on configured
`[hosts.*]`, and the daemon's own tools — those run with the daemon's
privileges, under the guards above.

## The software factory

A factory run works for hours with nobody watching, on text that models wrote.

- **A park is a person's to answer, but that is not enforced against a shell.**
  No tool answers one, and ghosts are refused the tools that set up or start.
  But `daemoneye factory answer` is a command like any other:
  - The chat's agent can run it on this host. The `commands` gate asks you
    first, unless YOLO is on, `commands = "allow"`, or commands are approved for
    the session.
  - A role's commands on this host pass no gate at all: with the sandbox off,
    that is the executor's, the gates' and both agents'. With it on, there are
    none.
- **The driver checks; it takes no model's word.** It runs the gates itself and
  compares files through a git directory of its own, so neither the
  repository's config, hooks nor index can hide a change. A change to a
  protected path or a dependency manifest parks the run, whoever made it. A
  new `Cargo.toml` or `Cargo.lock` that names no dependency and no path
  outside its directory does not.
- **Text from the repository is quoted in a role's brief,** and the role is told
  that nothing in it is an instruction. That lowers the risk of an injected
  instruction; it does not remove it.
- **With the sandbox on,** a commit goes in as a git bundle and work comes out
  as one, which is only read as data. The repository is not mounted. The
  executor, the gates, and the architect's and the reviewer's commands run
  there, so no command of a run is on this host. The two agents' model calls,
  file reads and file edits are, held to the run's checkout. A repository's
  runs share its build caches. The checks have one of their own, which no
  command of the executor or the architect reaches. The gates and the reviewer
  run the code under review with it, though, so a build script or a test can
  write what later gates build with. `cache_max = "0B"` under
  `[factory.sandboxes]` keeps no cache.
- **With the sandbox off, no run starts** unless you set `[factory.executor]
  allow_host = true`, and then there is no barrier. The executor, the gates and the
  roles' commands run as you, on this host, with the network open. A throwaway
  `HOME` and a cleared environment stop accidents, not an attacker.

---

## What is deliberately NOT a boundary

- **`read_file` credential block** — the model can still read any file through
  `run_terminal_command` (which is why that tool is approval-gated). The
  credential blocklist only removes the *silent* easy path so keys don't end up
  in session output by accident. It is not a sandbox.
- **Path guards on read/edit** — they stop `..` traversal and control chars;
  the model can still reach anywhere it knows about via the terminal tool.
  The guards resolve symlinks — including through directories that do not
  exist yet — and the credential block checks both the given and the resolved
  path. Guarded paths are documented in the controls, not in code comments only.
- **The approval gate** — trust that "the daemon's own user approved". It is
  implemented over the socket; with SO_PEERCRED in front of it, only your
  processes can answer. It doesn't protect you from yourself.
- **Network-proxied socket** — do not expose the Unix socket; its auth is
  identity-based (peer UID), which does not survive OS isolation hops.

---

## Adding an AI tool: keep these in mind

- New read-like tools should go through the same path guards
  (`src/daemon/executor/file_ops/mod.rs`).
- New tools that can run arbitrary commands are approval-gated by default
  (`should_emit_tool_feedback()` returns `false`).
- If a tool produces shell strings for a remote pane, single-quote + `sq_escape`
  are not optional.
- See the 8-step guide in AGENTS.md.
