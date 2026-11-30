# AGENTS.md — DaemonEye

A short orientation for coding agents. **`CLAUDE.md` is the full reference:**
the key-files table, the tool table and the invariants. Where the two
differ, `CLAUDE.md` wins.

## Commands

```
cargo build --release                      # release binary at target/release/daemoneye
cargo clippy --all-targets -- -D warnings  # lint gate (must pass)
cargo fmt --check                          # format check
cargo test                                 # all tests
cargo test <name>                          # single test
cargo test -- --nocapture                  # tests with stdout
```

CI (`.github/workflows/ci.yml`) runs:
- `cargo build --locked`
- `cargo test --locked`
- `cargo fmt --check`
- `cargo clippy -- -D warnings -A clippy::too_many_arguments`

## Critical invariants

- **`main()` is synchronous.** `libc::fork()` runs before the tokio
  runtime starts (`src/main.rs`). Never move the fork into async code.
- **Linux only.** It uses `fork(2)`, Unix domain sockets, `flock` and
  `/proc`. It will not build on macOS or Windows.
- **One daemon per `$HOME`.** This is an exclusive `flock` on
  `var/run/daemoneye.pid` (`src/daemon/instance.rs`). Liveness probes
  are reports, never authorizations: only the lock decides ownership.
- **Poisoned locks.** Every mutex lock site uses `.unwrap_or_log()`
  (`src/util.rs`). Never change one to `.unwrap()`.
- **The IPC trust boundary is peer identity, not socket permissions.**
  `src/daemon/server/mod.rs` checks `SO_PEERCRED` before it reads a byte
  from a client. Never move or weaken that check. The socket's 0700 mode
  is defence in depth only.

## Architecture at a glance

A Rust daemon that runs an AI assistant beside your terminal.
- It forks into the background, binds `~/.daemoneye/var/run/daemoneye.sock`,
  and talks to CLI clients over newline-delimited JSON.
- Commands the AI runs execute in **daemon-owned PTY shells**.
- The daemon makes no tmux calls. A chat client running inside tmux uses it
  only as its terminal (`src/cli/tmux_client.rs`).

| Path | Role |
|---|---|
| `src/main.rs` | CLI entry, fork, subcommand routing |
| `src/ipc.rs` | `Request`/`Response` wire protocol (payloads in `ipc_types.rs`, bounded reads in `ipc_bounded.rs`) |
| `src/daemon/` | IPC server, prompt assembly, streaming, ghost shells, the supervised tasks |
| `src/daemon/executor/` | Tool dispatch, the approval gate, foreground/background execution |
| `src/shell/` | PTY shells: the detached `shell-host`, the registry, the marker protocol, screens and cast logs |
| `src/cli/` | Terminal UI and the `chat` / `ask` / `status` / `top` / `doctor` clients; the client's tmux calls |
| `src/ai/` | `AiClient` trait, tool defs, per-provider SSE backends (Anthropic / OpenAI / Gemini) |
| `src/ai/filter.rs` | Regex sensitive-data masking (initialised at daemon start) |
| `src/bus/` | The notice bus: publish, journal, the sinks' filters |
| `src/config/` | `~/.daemoneye/etc/config.toml`, paths, reload |
| `src/scheduler.rs` | Schedule store (atomic JSON); `ActionOn::Ghost` routes to a ghost run |
| `src/memory.rs`, `src/memory/` | Memory CRUD (`memory.rs`), the FTS5 index (`memory/index/`), review scoring and session tags |
| `src/session_store.rs` | Named session persistence (`meta.toml` + `messages.jsonl`) |
| `src/webhook/` | HTTP alert ingestion (axum, default port 9393), watchdog analysis, ghost trigger |
| `src/header.rs` | Artifact header parser/renderer; session-origin injection |
| `tests/integration.rs` | IPC round-trips, persistence and config parsing, with no daemon needed |

## Adding a new AI tool

Follow `CLAUDE.md` § "Adding a new AI tool (checklist)". `tests/doc_truth.rs`
enforces its doc steps. The code touch points are:

1. **`src/ai/types/pending.rs` + `pending_wire.rs`:** the
   `CallKind::ToolName` variant and its arms (`id` and
   `thought_signature` live on the `PendingCall` struct that wraps it).
   A tool in one of the six sub-enum families goes in its family's
   sub-enum instead (`RunLogCall`, `FileCall`, `ScheduleCall`,
   `ShellCall`, `MemoryCall`, `ArtifactCall`), wrapped by the one
   `CallKind` family variant.
2. **`src/ai/types/pending_summary.rs`:** its `summary()` arm.
3. **`src/ai/tools/defs.rs`:** the `ToolDef` entry. `deferred_group` and
   `category` are both required.
4. **`src/ai/tools/dispatch.rs`:** the arm emitting
   `AiEvent::Tool(PendingCall { id, thought_signature, kind: CallKind::ToolName { … } })`.
5. **`src/daemon/executor/route.rs`** and the matching `dispatch_*.rs`
   family module.

Gemini's tool defs are generated from `TOOLS` by `render_gemini()`.

## Ghost shell essentials

- **Detection signal:** the watchdog emits `GHOST_TRIGGER: YES` or `NO` as
  its final line (`runbook.rs`).
- **Fresh channel per turn:** each turn makes a fresh `(ai_tx, ai_rx)`
  channel (`ghost/turn_helpers.rs`).
- **Turn budget:** a runbook's `max_ghost_turns`, capped at
  `[ghost] max_ghost_turns` (default 20). A runbook value of 0 means the
  ceiling.
- **Concurrency cap:** default 3. `max_concurrent_ghosts = 0` disables it.
- **Sudo:** a ghost runs sudo only for a script named in
  `auto_approve_scripts`. On the daemon host, that script must be installed
  with `daemoneye install-sudoers <script>`. On an `ssh_target`, it is the
  copy at `~/.daemoneye/scripts/<name>`.

## Config & paths

- **Config:** `~/.daemoneye/etc/config.toml` (`daemoneye reload` applies
  most sections live).
- **Socket:** `~/.daemoneye/var/run/daemoneye.sock`. Clients are
  authenticated with `SO_PEERCRED`; see `docs/security.md`.
- **Daemon log:** `~/.daemoneye/var/log/daemon.log`.
- **Events:** dated segments at `~/.daemoneye/var/log/events/events-<day>.jsonl`.
- **Shells:** each one's socket is at `var/run/shells/<id>.sock`, and its
  recordings are at `var/log/shells/<id>-<ts>.cast`.
- **Sessions:** named ones at `var/sessions/<name>/`, ephemeral ones at
  `var/log/sessions/<id>.jsonl`.
- **Scripts:** `~/.daemoneye/scripts/` (chmod 700). **Runbooks:**
  `~/.daemoneye/runbooks/`.
- **Memory:** `~/.daemoneye/memory/`, with its index at
  `var/index/memory.db`.
- **`read_file`** is blocked only from `etc/prompts/sre.toml`.
  `etc/config.toml` is readable, with its secrets masked.
- **`edit_file`** is blocked from `~/.daemoneye/`, with one exception:
  `operation="edit"` on `etc/config.toml`. That edit is parsed first and
  followed by a reload.

## Approval gates

- **Scopes:** `[approvals]` has five: `commands`, `sudo`, `scripts`,
  `runbooks` and `file_edits`. A sixth, `ghost_commands`, applies to ghost
  runs.
- **`[A]pprove for session`:** for terminal commands, it approves the
  class for the rest of the session. On a `[hosts]` shell, it approves only
  that host's commands. For scripts, runbooks and file edits,
  it approves only that one artifact. An `etc/config.toml` edit is never
  session-approved.
- **`/approvals revoke`** (or `reset`) gates everything again, whatever the
  `[approvals]` defaults say.

## Session context format

- **`[SHELLS]` / `[DEFAULT SHELL]`:** the prompt names the daemon's own
  PTY shells.
- **`[Catch-up]`:** after a client re-attaches from 30 s or more away, it
  is built from the routed notices in the notice journal.
