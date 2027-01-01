# DaemonEye Architecture

> Reverse-engineered from the existing codebase on 2026-06-21 as the design
> baseline for rexyMCP-driven development. This document describes the system as
> it is built today; the milestone roadmap (§5) is the forward-looking part and
> is scoped with the principal engineer before any phase is drafted.
>
> **Related docs.** This is the *concise* design baseline. For implementation
> depth (IPC variants, completion-detection internals, cost schema, hook
> formats) see [`design-reference.md`](design-reference.md); for product vision and
> requirements see [`PRODUCT_DEFINITION.md`](PRODUCT_DEFINITION.md),
> [`REQUIREMENTS.md`](REQUIREMENTS.md), and [`ROADMAP.md`](ROADMAP.md).

DaemonEye is a conductor:
**AI agency, on your terms, at scale.**
It is a Rust daemon that runs an AI agent beside your terminal. It runs in the background,
reads the terminal context around the user, and lets the user converse with an
LLM that can *see* that context and *act* on it: it runs commands in
daemon-owned PTY shells, on this host, on configured remote hosts and in
sandboxes; it drives other programs in those shells, other agentic harnesses
included; it edits files, schedules jobs, delegates to autonomous "ghost
shells", and runs a software factory that builds a milestone and stops for a
person at its gates. Skills and roles adapt it to the work in hand. The daemon reads no
tmux state and runs nothing through tmux; a chat client inside tmux uses it
only as its terminal.

Its organizing principle is a **trust spectrum**: autonomy is not binary. The
same engine operates across four levels of earned trust —
(1) **supervised** pair-work where every tool call is approved per-call;
(2) **session-scoped** trust where the user approves a class of action for the
rest of the session; (3) **scheduled / watchdog** operations that run
unattended against pre-vetted runbooks and scripts; and
(4) **autonomous ghost shells** that respond to alerts on their own under
runbook + policy control. Every action that touches the user's environment
passes through a gate appropriate to its trust level. An interactive session's
trust can be widened deliberately: per gate in `[approvals]`, or all at once
with YOLO. YOLO is an explicit, visible, interactive-only opt-in:

- a fixed floor is always asked: a self-restart, a new host, a ghost leaving
  its sandbox, credentials and any `[approvals]` change;
- a gate set to `deny` stays refused;
- ghosts never inherit it.

---

## 1. System layers

The codebase decomposes into roughly four layers. Each is a directory (or small
set of files) with a single responsibility and a narrow interface to its
neighbors.

### 1.1 Transport & process layer

The daemon lifecycle and client↔daemon wire protocol.

- **`src/main.rs`** — synchronous CLI entry point. `main()` stays synchronous so
  `libc::fork()` can run *before* the tokio runtime starts (a hard invariant —
  forking inside an async context is unsound). Routes subcommands.
- **`src/daemon/startup.rs`** — `run_daemon`, the daemon's startup and accept
  loop.
- **`src/daemon/mod.rs`** — the `DAEMON_START` static and two task runners:
  - `supervise()`, an exponential-backoff supervisor (1→2→…→30 s cap,
    reset after 60 s stable). It restarts a task whenever the task exits
    or panics, unless the daemon is shutting down. It runs the
    scheduler, session cleanup and the session counters
    (`startup_tasks.rs`), and the program-notice tick
    (`program_notices.rs`).
  - `run_once()`, for the webhook server, which is **not** restarted.
    Its listener is bound once at startup and consumed by `serve`, and a
    bind failure is fatal, not retried. When `serve` returns, fails or
    panics while the daemon is up, `run_once()` logs it at `error` and
    records one `task_exited` event (`returned` / `error` / `panic`).
- **`src/ipc.rs`** — the full wire protocol: the `Request` and `Response` enums,
  serialized as newline-delimited JSON over a Unix domain socket
  (`~/.daemoneye/var/run/daemoneye.sock`, resolved via
  `config::default_socket_path()`). IPC payloads are capped (1 MiB).
- **`src/cli/`** — the client side: terminal rendering (`render.rs` +
  `render_ratatui.rs` + the `markdown` submodule), readline input
  (`input/{tty,editor}`), streaming display (`stream`), session-level approval
  state, and the `chat` / `ask` / `status` / `top` / `doctor` commands. Slash commands
  (`/model`, `/session`) are parsed in the `commands/chat` submodule. The chat UI
  uses a **`ratatui` inline viewport** (M2): the transcript commits to native
  terminal scrollback via `Terminal::insert_before`, and only the input box +
  status bar occupy a fixed bottom region. There is no DECSTBM scroll region — the
  previous absolutely-positioned-chrome path (which corrupted on tmux window
  switches) was removed. The input box is a full multi-line editor (visible cursor,
  word-wrap, multi-line paste); a two-press ESC / Ctrl+C interrupts a streaming turn.

### 1.2 Orchestration layer (`src/daemon/`)

The brain: turns a `Request::Ask` into an AI conversation that can act.

- **`server.rs`** — IPC dispatch and the `handle_ask` orchestrator; utility
  helpers (`build_catchup_brief`, pane-id validation).
- **`stream.rs`** — `run_conversation_loop`: the AI event streaming loop, tool
  execution, and response persistence.
- **`prompt.rs`** / **`memory_prompt.rs`** — system-prompt assembly via
  `PromptCtx`; tiered memory injection (stable ambient block + dynamic
  turn-relevant block).
- **Prompts are a built-in base plus a role** (M52). The base
  (`assets/prompts/base.md`, compiled in) carries what every session needs:
  the core tools, the rules, the slash commands; a test holds it to the tools
  and commands that exist. A role is text only — who DaemonEye is for this
  user — in `etc/prompts/<name>.md`, placed before the base. `[ai] role`
  names it; the default is `daemoneye`, the conductor role, and `sre` also
  ships. A built-in role's file is reseeded when it is unmodified and stale
  and kept when the user edited it. A chat switches role with `/prompt
  <name>`, and a named agent's `prompt` is its ghosts' role. Roles are
  listed, shown, created, edited, deleted and diffed with `daemoneye
  prompts`, `/prompt` and the `roles` tool group, whose writes are asked
  through the `prompts` gate. Each turn's context carries a
  `[CAPABILITIES]` block beside `[HOSTS]` — the sandbox state and profiles
  and the connected MCP servers — so the model knows what it can reach.
- **`executor/`** — tool-call dispatch and the approval gate (`ToolCallOutcome`);
  coordinates PTY-shell execution routes; `ArtifactCtx` stamps session-origin
  onto created artifacts.
- **`ghost.rs`** / **`policy.rs`** / **`briefing.rs`** — the Ghost Shell
  subsystem (see §3).
- **`digest.rs`** / **`auto_name.rs`** — conversation compaction driven by
  prompt-token pressure (minimum `DIGEST_THRESHOLD` = 20 messages; history is
  bounded to `MAX_HISTORY` = 80), preserving tool-call/result pairs across the
  cut; session auto-naming.
- **`stats.rs`** + **`src/cost.rs`** / **`src/cli/status.rs`** — per-turn token
  accounting (input / output / cache-read / cache-write), per-model pricing, and
  cost attribution to chat vs ghost vs agent. Drives the status-bar cost
  readout, `daemoneye status`, and the `daemoneye costs` CLI.
- **Lock order** (M42 phase 04). The daemon's `std::sync` locks are taken in
  this order, never the reverse:
  - **The bus.** `Bus::publish` takes `publish_lock`, then the `subscribers`
    lock, for the journal append and the queued `try_send`s only. It releases
    both before any inline sink runs. A ticket keeps inline delivery in
    journal order.
  - **`SessionStore` before `PresenceRegistry`.** `cleanup_pass` checks
    presence inside its `with_sessions` closure. `PresenceRegistry` is a leaf:
    none of its critical sections takes another lock.
  - **The alert map before `PresenceRegistry`, never both.** The
    `alert_registry` sink releases the alert map before it broadcasts.
  - **Never publish while holding the `SessionStore`.** The `history` sink
    takes that lock, so `Bus::publish` panics when the calling thread holds it
    (`sessions_lock_held`).
  - **`with_sessions` and `with_shells` are the only ways** to lock those two
    maps. A nested `with_sessions` panics.
  - **No `std::sync` guard is held across an `.await`.**

### 1.3 AI provider layer (`src/ai/`)

A provider-agnostic abstraction over three LLM backends.

- **`mod.rs`** — the `AiClient` trait, `dispatch_tool_event()`, and the
  `CircuitBreaker` (threshold 5 failures, 60 s cooldown) wrapping `send_with_retry`.
- **`types.rs`** — `PendingCall` (one variant per tool), `AiEvent`, `Message`,
  `AiUsage`. The single source of truth for what tools exist.
- **`tools.rs`** — the `TOOLS` slice: one `ToolDef` per tool, shared by all three
  backends (Gemini definitions auto-generated via `render_gemini(TOOLS)`).
- **`backends/`** — per-provider SSE streaming (Anthropic / OpenAI / Gemini); the
  Anthropic backend marks the system prompt and the conversation cacheable on
  requests with tools. The OpenAI backend uses the Responses API
  (`/v1/responses`) on `api.openai.com` and Chat Completions elsewhere.
- **`filter.rs`** — regex-based sensitive-data masking, initialized at daemon
  start and applied to all captured terminal output and artifact content.

**Core vs. deferred tools (on-demand loading).** Each `ToolDef` carries a
`deferred_group: Option<&'static str>`. `None` marks a **core** tool, rendered into
every request's tool schema. `Some(group)` marks a **deferred** tool — rarely used,
omitted from the default render to keep per-request context small, and grouped under
`group`. The per-request tool set a backend sends is therefore
`core ∪ {deferred tools the session has loaded}`, computed in
`get_*_tool_definition(loaded)` (the pure `render_*` helpers render whatever
selection they are handed). The model pulls a group in by calling the core
`load_tools` tool, whose own description carries a catalog generated from the
deferred set; the daemon records the loaded names in `SessionEntry.loaded_tools`, and
their schemas appear on subsequent turns. The split is self-declaring (adding a tool
sets one field; the compiler forces it) and the loaded set is a `HashSet<String>`
(an `unload_tools` mirror is a future, additive extension). This is distinct from
`ToolPolicy`/`GhostPolicy`, which gate tools at **execution** time, not render time.

Models are configured as `[models.<name>]` TOML tables; `Config::resolve_model()`
resolves by key (falling back to `"default"`), and sessions can switch models at
runtime via `/model`.

### 1.4 Persistence layer and the tmux client

- **`src/cli/tmux_client.rs`** — the chat client's only tmux calls, made when
  the client runs inside tmux: its pane width, the session name for the
  attach wait, truecolor detection, the OSC 7501 passthrough pane option, and
  the transcript viewer's `y` copy (`load-buffer`). The daemon makes none:
  M42 (2.14.0) removed its 2 s pane poller and the pane context
  (`docs/design/tmux-reevaluation.md`). `tests/tmux_read_only.rs` rejects any
  tmux write verb in the source.
- **Persistence** — `scheduler.rs` (`ScheduleStore`, atomic JSON),
  `scripts.rs` (script CRUD, chmod 700, sudoers install), `runbook.rs` (TOML
  runbooks), `session_store.rs` (named-session persistence), `memory/` (CRUD + a SQLite
  FTS5 index at `var/index/memory.db`), `config/` (`~/.daemoneye/etc/config.toml`;
  § 2.7), `header.rs` (artifact frontmatter / comment-header injection).
- **`agents/`** — named agents: config CRUD, `ToolPolicy` (allow/deny tool
  lists), and the mailbox for agent-to-agent delegation.
- **`daemon/webhook/`** (`server.rs`, `process.rs`; `crate::webhook` is an
  alias since M43) — axum 0.8 HTTP alert ingestion
  (Alertmanager / Grafana / generic), dedup, masking, and AI-watchdog routing
  into ghost shells.

---

## 2. Major data flows

### 2.1 Interactive request/response

1. The CLI client connects to the socket and sends `Request::Ask` (the query,
   the session id, the chat width).
2. The daemon applies the masking filter, assembles the system prompt + a
   context snapshot of its own PTY shells (`[SHELLS]` / `[DEFAULT SHELL]`), and
   streams tokens from the resolved model.
3. On a tool call the daemon sends `Response::ToolCallPrompt`; the client shows
   the command and the shell it will run in (`user@host:sN`) and prompts `[Y]es / [A]pprove session / [N]o /
   or type a message to redirect`.
4. Approved commands run in a PTY shell: the session's own by default, a
   dedicated one for `wait: false` (the session's sbx sandbox when
   `[sandbox] enabled`), or one on a configured `[hosts.*]` host. Real exit
   codes come from the PTY marker protocol. In an interactive chat a
   foreground command still running at the hand-off point is handed off
   (see **Hand-off** below).
5. The daemon returns `Response::ToolResult`; the loop continues until the model
   produces a final answer.

A typed message at the approval prompt aborts the pending tool chain and
re-enters the loop with the text as a plain user turn (course-correction without
a synthetic tool error).

**Hand-off** (M53, `executor/handoff.rs`). In an interactive chat a
foreground `run_terminal_command` is not interrupted for running long.
At `[shells] handoff_secs` (15 s; a call's `timeout_secs` replaces it),
at once when its shell switches to the alternate screen, or when the
user presses Ctrl-B (`Request::HandOffNow`, out of band like `Cancel`),
the call returns `still running in sN` with a run id. The command
keeps running in the same shell, shown as a background line
(`InFlight.handed_off`), and the `wait: false` completion watcher
(`bg_shell::await_and_notify`) publishes its `[Background Task
Completed]` notice, which wakes an idle chat. `/stop` reaches it through
the run's stop sentinel (`bg_stop.rs`). A sudo command hands off only
after its password exchange. Ghost runs and `daemoneye ask` keep the
wait-then-Ctrl-C.

**Auto-turns.** A chat turn can also start without the user typing. A
background result addressed to a session lands in its history as an
ordinary notice: a `wait: false` completion, or a `background: true`
`watch_shell` / `read_shell_screen`. The daemon then pushes
`Response::Wake { query }` on that chat's presence connection.
- **An idle chat** submits `query` as an ordinary `Request::Ask` with
  `auto: true`. The daemon never starts a turn itself: an auto-turn
  passes through every budget, limit and approval a typed turn does.
- **A chat whose user is mid-typing** submits nothing. The user's next
  turn already has the notice in its history.
- **The cap.** `[chat] max_auto_turns` (default 5; `0` is off) limits
  consecutive auto-turns. At the cap the chat gets one pause notice, and
  `handle_ask` refuses a further auto-turn before it touches any session
  state. A typed turn resets the count.
- **Ghost sessions** are never woken.

### 2.2 Event-driven / asynchronous flows

- **Catch-up brief**: after a chat client's presence connection has been gone
  ≥ 30 s and notices accumulate, the next attach emits a `Response::SystemMsg`
  summarizing what happened (built by `build_catchup_brief()` from the notice
  journal).
- **Wake**: the notice bus's inline `wake` sink runs after `history`. It
  takes `Source::Background` notices that the history sink routes to a
  live interactive session, and sends that session's presence
  connection a `Response::Wake`, or the one pause notice at the cap
  (§ 2.1, Auto-turns). It pushes only after releasing the session lock,
  and only to the notice's own session.
- **Webhook → watchdog → ghost**: an inbound alert is parsed, masked, and run
  past an AI watchdog (`use_tools=false`) whose final-line `GHOST_TRIGGER: YES`
  routes it into an autonomous ghost shell.
- **Scheduler**: `ScheduleStore` fires `Once` / `Every` / `Cron` jobs whose
  `ActionOn` is `Alert`, `Script`, or `Ghost { runbook }`.

### 2.3 Knowledge flow

Memory, runbooks, and scripts created inside a *named* session are stamped with
`session_origin` frontmatter and tracked on the session; unnamed sessions get a
retroactive backfill on first save. Ghost sessions are excluded. Memory is
indexed in a SQLite FTS5 database at `var/index/memory.db`, maintained
best-effort on every add/update/delete and rebuilt by `reconcile_index()`
whenever the index is found empty. To force a rebuild when the index is
populated but stale, run `daemoneye reindex`; it rebuilds from the memory files
on disk, reports the row count before and after, and is safe to run while the
daemon is up because the rebuild is a single transaction. Recall merges three
candidate sources — tag overlap, one-hop `relates_to` expansion, and
BM25-ranked FTS5 hits against the user's turn. The grep scan in `src/search.rs`
serves the `search_repository` tool and is **not** a fallback for recall.

### 2.4 Remote-host execution model

DaemonEye gives its agents the full agency of a human operator on remote hosts —
**without** storing anything on them. The governing principle: the **daemon host
is the only place DaemonEye keeps its managed artifacts** (scripts, runbooks,
memory, config). A remote host is an *execution target*, never a *storage
target* — because the daemon may lack write privileges there, the remote
filesystem may be read-only, or its only writable storage may be volatile.

Tools fall into three classes by how they treat a remote:

- **Managed-artifact tools** — `write_script` / `read_script` / `list_scripts` /
  `delete_script`, `write_runbook` / … / `delete_runbook`, `add_memory` / …
  These curate DaemonEye's own knowledge base and are **daemon-host only**; they
  take no `host` and never write to a remote.
- **Operator-filesystem tools** — `read_file`, `edit_file`. These act on the daemon
  host, or on a configured `[hosts.*]` host named with `host`: editing a remote
  `/etc/...` that way is legitimate operator parity, not artifact storage.
- **Execution tools** — `run_terminal_command`, remote *script execution*, and
  ghost `ssh_target` / runbook loops. These route *execution* to the remote. A
  daemon-host **script** is instantiated on the remote *transiently* and run; a
  daemon-host **runbook** is followed by the agent loop with its issued commands
  routed to the remote. The runbook file itself never leaves the daemon host.

Remote script execution has two mechanisms:

- **Default — stream, no remote disk.** The hex-decoded script content is piped
  to a remote interpreter's stdin (`… | bash -s -- <args>`), so nothing touches
  the remote filesystem. This is what makes read-only / volatile remotes work.
- **Sudo exception — persistent materialize.** A NOPASSWD `sudoers` rule can only
  authorize a *fixed path*; neither streamed stdin nor a random `mktemp` path can
  be pre-authorized. So a remote script that must run under `sudo` is materialized
  to the sudoers-authorized `~/.daemoneye/scripts/<name>` path before execution.
  This is the one case that requires a writable, persistent remote location plus a
  matching remote sudoers rule; where that is unavailable, remote-sudo-script
  execution fails loud rather than silently degrading.

---

### 2.5 MCP servers as tools

DaemonEye is an MCP **client**: it uses tools that MCP servers provide,
next to its own. Serving MCP to other agents is a later milestone, with
its own trust design for unattended callers.

- **Transports.** A `[mcp.servers.<name>]` entry runs a local server as a
  child process over stdio, or reaches a remote one over Streamable HTTP.
  The protocol is `rmcp`, client features only; DaemonEye never writes
  JSON-RPC itself.
  - A stdio child starts with a cleared environment, plus a fixed base
    and what the entry passes.
  - HTTP auth is headers plus a bearer token. Each is a config
    `Secret` (§ 2.7): a daemon environment variable or a file under
    `etc/secrets/`, never in a log or an error. A literal is accepted,
    and warned about when `config.toml` is readable by others.
- **Supervision.** The `mcp` module (layer L4) holds an `McpSupervisor`
  in `DaemonState`, with one task per enabled server.
  - A task connects, lists the server's tools, and reconnects with
    capped backoff (1–30 s) when the server exits or the transport ends.
  - `daemoneye reload` reconciles the set: it starts added servers,
    stops removed ones and restarts changed ones.
  - Daemon shutdown ends every server, with no orphan.
- **Tools as data.** The provider renderers live in `ai` (L1) and cannot
  name `mcp`, so the supervisor's catalog hands them plain
  `DynamicTool`s.
  - Each server is the deferred group `mcp:<name>`, which `load_tools`
    pulls in, unless the entry sets `always_load`.
  - Each tool is `mcp__<name>__<tool>`, sanitized to the providers'
    common name grammar. A name that would collide after sanitizing,
    or run past 64 characters, is refused and logged, never merged.
  - The catalog maps a name back to its server and tool through its own
    table, never by splitting the string.
- **The gate.** An MCP call is a tool call like any other: the same
  per-turn budgets (bucket `mcp_call`), masking and session history.
  - **In chat it prompts**, with the server, the tool, the masked
    arguments and the server's hints, which are shown and never
    trusted. The answers are Y, A (this tool for the session), N, or a
    typed redirect. The entry's `auto_approve` skips the prompt.
  - **A ghost never prompts.** It sees and calls only the MCP tools its
    agent's `ToolPolicy` explicitly allows by name.
  - The agent tool policy judges an MCP call by its `mcp__…` name.
- **Bounds.** Each call has the entry's `timeout`. A call past it,
  or one whose run is cancelled, is cancelled on the server
  (`notifications/cancelled`).
  - A result is masked and cut to 256 KiB.
  - Each call writes one `mcp_call` event with the server, the tool, the
    outcome and the time taken, never the arguments or the result.
- **Not sandboxed.** A stdio server runs on the daemon host as the user,
  like a `[hosts.*]` command. It does not run in sbx.

### 2.6 Agent sandboxes (sbx)

With `[sandbox] enabled = true`, agent work runs in Docker Sandboxes
microVMs through the `sbx` CLI. A ghost run gets its own sandbox; with
`[sandbox] chat` on (the default), a chat session's foreground and
`wait: false` commands share the session's sandbox, built from
`[sandbox] chat_profile`; a scheduled script runs in its job's. A sandbox
shell is a live PTY shell inside a sandbox, driven by the agent and the user
together, and `run_sandbox` runs one command in a fresh sandbox.
`[hosts.*]` commands and MCP servers are not sandboxed, nor are a chat's
commands with `[sandbox] chat` off. A runbook's `profile: host`,
or an agent's `sandbox = "host"`, runs that ghost on the daemon host,
unsandboxed, by the operator's choice; sbx on a remote host is a future
improvement.

- **One module knows the CLI.** `shell::sbx` builds every argv and
  parses every answer, and is pure. The executor's lifecycle code runs
  those argvs through an injected runner. The parsers are pinned to
  output captured from a named sbx version
  (`tests/fixtures/sbx/<version>/`). An opt-in live contract, local
  and cloud, re-measures them at every sbx upgrade.
- **Fails closed.** A preflight gates every sandboxed command. A
  sandbox that cannot be made refuses the command with the reason; it
  never runs on the host.
- **Profiles are kits.** A sandbox profile names sbx kits (spec v3).
  Each sandbox gets the workload kit and its mixins, with the
  daemon's own `daemoneye` mixin first. Kits live in
  `~/.daemoneye/kits/`. The AI may write them: sbx validates a kit
  before the operator is asked, and every write is asked.
- **Secrets never reach the model.** There are two paths, and on both
  sbx's proxy injects the value on the wire, so it never enters the VM.
  - *Profile secrets* are per sandbox. A profile declares them; each is
    set on the proxy, scoped to the one sandbox, before that sandbox is
    created. A value comes from the daemon's environment on stdin, never
    from `config.toml` and never in an argv or a log, and it is removed
    at teardown. sbx injects these only in a cloud sandbox today (its
    custom secrets are experimental locally).
  - *Fitted secrets* are global. A fitted kit names a service through
    `credential@1`; the operator stores its value once with sbx
    (`sbx secret set <service>`); and sbx's credential binding file
    (`~/.config/sbx/credentials.yaml`) authorizes that service for its
    domains. This path is injected locally and in the cloud. DaemonEye
    writes the binding (services and domains, never a value) and only
    ever reads sbx's secret store by name.

  A global secret reaches every sandbox, so doctor warns about one that
  no fitted kit's binding names.
- **Mounts are workspaces.** A profile's mounts become sbx workspaces on
  the local create, read-only unless one is marked writable; sbx's
  `--mount` is never used. A profile with mounts gets an empty,
  daemon-owned primary workspace first, removed at teardown. `/` and
  `$HOME` are refused as mount sources, and so is any path inside or
  above `~/.daemoneye` or sbx's own state.
- **Network.** A profile denies all egress, or inherits the operator's
  sbx policy with its own additions (`proxy_allow`) and denials
  (`proxy_deny`). Each sandbox's egress log is read before teardown.
  Daemon sandboxes take no dynamically loaded MCP servers.
- **Cloud.** A ghost or scheduled profile may set `location =
  "cloud"`. Its sandbox runs in Docker's cloud with no local sbx
  daemon, under a mandatory ttl that deletes it if the daemon dies.
  Cloud names are account-wide, so each daemon keeps a ledger of the
  cloud sandboxes it created. Its startup sweep and its status touch
  only those, and clean up the secrets cloud removal leaves behind.
  Chat sandboxes are always local. A cloud profile sets its `size`
  (sbx's `--type`), and may set a `platform` and persistent `volumes`.
- **Sandbox shells (M50).** `open_shell(sandbox: <profile>)` (or the
  user's `/sandbox`) creates a `de-shell-*` sandbox from the profile,
  with the profile's kit or an sbx built-in agent (`claude`, `codex`, …)
  as its workload, and opens a PTY shell whose child is `sbx exec` into
  it.
  - **The shell is ordinary.** The agent reads its screen, types into it
    and runs commands and TUIs in it. The user lists, tails and attaches
    to it.
  - **Asking.** The agent's open is asked first, through a panel that
    says in plain words what the sandbox can reach. The user's
    `/sandbox` is not asked.
  - **Teardown.** When no shell uses the sandbox any more, it is removed.
  - **Kept sandboxes.** A profile with `keep = true` keeps one
    `de-shell-keep-<profile>` sandbox instead. When no shell uses it,
    and on every teardown or sweep, it is stopped, never removed. The
    next shell of the profile reuses it, files and all. With `clone`,
    a kept sandbox's agent works on a private clone of a host Git
    repository.
  - **The `sandboxes` tool group** inspects a shell's sandbox, publishes
    and unpublishes its ports (loopback only), and saves it as an sbx
    template that a profile builds from (`template`). Each change is
    asked every time.
  - **Limits.** Sandbox shells are local only, and ghosts are refused
    them.
- **One command (M50).** `run_sandbox` runs one command in a fresh
  `de-run-*` sandbox built from a profile. It returns a masked report
  (the exit code, blocked hosts, missing commands and paths, and the
  output), then removes the sandbox. It is asked on every call.
- **Profile options.** Besides kits, network, secrets and mounts, a
  profile can set:
  - the sandbox's environment (`env`, `env_file`);
  - the working directory and user commands run with (`workdir`,
    `user`);
  - its base image (`template`, `pull`);
  - ports published at create (`publish`);
  - its own memory and CPU count (`memory`, `cpus`), falling back to
    `[sandbox.limits]`, applied at the next create with no restart.

  Each option maps to one sbx flag. One that the sandbox's location does
  not take is a config error.
- **Fitting (M49).** The agent fits a sandbox to one scheduled script or
  one runbook; DaemonEye drafts, trials and binds, and sbx enforces every
  grant. A draft is a kit (exact hosts through `network-policy@2`,
  secrets through `credential@1`) and a profile (its mounts), kept under
  `var/fit-drafts/`. A trial runs the target once in a throwaway
  `de-fit-*` sandbox, torn down on every path: a script runs whole; a
  runbook's ghost runs a bounded number of turns, and every call it would
  make outside the sandbox is refused and reported as a need. The report
  (exit, blocked hosts, missing commands and paths, needs) is masked, and
  says `fit: works` only when all are clean. A trial cannot prove a
  credential, because only the apply writes the binding that authorizes
  it. When sbx reports a credential unbound and all else is clean, the
  report says `fit: works once bound (<service>)`. Only a draft that
  passed a trial (with either verdict) in the session, unchanged since,
  can be applied. After a works-once-bound trial, the apply's panel says
  the credential is unproven, and the target's first run proves it. The
  apply is one always-asked panel naming every write and grant, and it
  writes the kit, the profile, the job's `sandbox` or the runbook's
  `profile:`, and the credential binding all together or not at all,
  then reloads. Ghosts are refused both tools.
- **The chat sandbox (M52).** With `[sandbox] chat` on, a chat's commands
  run in one `de-chat-<session>` sandbox built from `[sandbox]
  chat_profile` (default `chat`). With no such profile configured, a
  built-in one uses the proxy network allowing exactly `deb.debian.org`,
  `dhi.io`, `github.com`, `**.github.com` and
  `**.githubusercontent.com`. A command aimed at a host shell leaves the
  sandbox only through the `sandbox_escape` floor gate. A person's `[A]`
  on that prompt grants it for the session. Shells are labelled
  where they run, `<user>@sbx-<profile>:sN` for a sandbox and
  `user@host:sN` for a host, in the approval panel, the chat history and
  `top`.
- **Memory budget (M52).** `[sandbox] max_memory` (`"auto"`, half the
  host's RAM, or a size) bounds what the daemon's running local sandboxes
  hold. A create that would pass it is refused before any sbx call, naming
  the running sandboxes and their sizes; a stopped or removed sandbox frees
  its share. The agent lists DaemonEye's own sandboxes with
  `list_sandboxes` (no approval) and stops or removes one with
  `stop_sandbox` / `remove_sandbox` (asked every time), never a sandbox
  it did not create.
- **Lifecycle.** Sandboxes are created on first use and torn down on
  every exit path. A chat sandbox idle for 600 s is reaped. At
  startup the daemon adopts sandbox shells that are still alive and
  sweeps the `de-*` sandboxes, the secret scopes and the workspaces
  that no live record owns (a kept sandbox is stopped, not removed). No sandbox, secret scope, workspace or
  trial is made until that sweep has run, so the sweep never removes
  something made after it looked: a creator waits, bounded, and then
  refuses rather than racing it. The gate opens however the sweep ends.

### 2.7 Configuration

`~/.daemoneye/etc/config.toml` is where the settings are stored, not
how the user changes them. A setting changes when the user asks
DaemonEye in chat, or with `daemoneye config`. Both go through one
validated edit path (`docs/design/m46-config.md`, M46).

- **Strict types.** Every config struct denies unknown keys, so an
  unknown key is an error with a did-you-mean hint.
  - A choice is an enum, and a duration or size is a typed string
    (`"10m"`, `"16MiB"`).
  - A key that only means something under another one is nested inside
    it: an MCP server's `stdio` or `http`, a model's `provider`, a
    sandbox profile's `cloud`.
  - A key a release removed or renamed is refused at its old path,
    naming its replacement. Nothing migrates automatically.
- **One check, one report.** `check_config_text` returns every problem,
  not the first, as `Diagnostic`s with a key path, a line and column,
  and a severity.
  - An `Error` refuses daemon start and refuses a reload whole, which
    keeps the running config.
  - A `Warning` is logged at start and carried in the reload reply.
  - Daemon start, `reload`, `doctor`, `config check` and every edit read
    the same report.
  - The workspace check adds the files that name config entities:
    agents (their model and sandbox profile), runbook frontmatter (its
    agent and hosts) and the role `[ai] role` names. It only
    reports, and never refuses start or reload. `Error` marks a
    reference the run time will refuse, and `Warning` one it falls back
    from.
- **Secrets.** A model's `api_key`, `webhook.secret` and an MCP server's
  headers and bearer token are each a `Secret`:
  - `{ env = "NAME" }`, read from the daemon's environment;
  - `{ file = "~/.daemoneye/etc/secrets/<name>" }`, read at load;
  - or a literal, warned about when the file is readable by others.

  No rendering prints the value. A reload compares a digest of it.
  sbx sandbox secrets are separate: sbx resolves them (§ 2.6).
- **The schema.** `schemars` derives a JSON Schema from the config types.
  Each key carries `x-reload` (`live` or `restart`) and `x-secret`.
  Generated from it:
  - the reload classes `ConfigHandle::reload` reads, so no section list
    is hard-coded;
  - `config explain`, and the AI's key search;
  - the configuration reference
    (`assets/memory/knowledge/config-reference.md`), which a test
    regenerates and compares;
  - `etc/config.schema.json`, which the starter config names on its
    first line, so a Taplo editor completes and checks keys.
- **One edit core.** `src/config/edit.rs` builds the candidate file with
  `toml_edit`, keeping comments and order, then checks it. An `Error`
  refuses, and the file is left unchanged. It renders the diff with
  secrets masked, writes atomically, and returns the reload report.
  `daemoneye config set` / `unset` and the AI's tools are thin wrappers,
  so the two cannot drift.
- **The agent configures itself.** The deferred `config` tool group
  finds keys by what they do, explains them, and sets or unsets them.
  - A change is checked before anyone is asked. Then it is always
    asked, with the masked diff and its reload class: a session
    approval never covers it.
  - A ghost is refused.
  - `set_config_secret` asks for the value with `CredentialPrompt`
    (echo off; the reply goes to the daemon, never the model). It
    writes the value to `etc/secrets/<key>` (`0600`) and sets the key
    to that file.
  - `edit_file` refuses all of `~/.daemoneye/`. `read_file` reads
    config.toml masked, and never reads `etc/secrets/`.
- **Self-restart.** The few `restart` keys (the webhook listener, and
  sandbox enablement and limits) are applied by an approval-gated
  restart, so the user never leaves the chat. `daemoneye restart` and
  the `restart_daemon` tool share its checks.
  - **It fails closed.** It refuses, and the daemon keeps running,
    while the config on disk has an `Error`, or while a ghost run is in
    flight. An explicit `cancel_running` cancels the runs first.
  - **It runs after the turn.** A restart the AI asks for begins only
    after the asking turn has sent its final answer.
  - **The handover.** The daemon spawns `daemoneye daemon --successor`,
    detached, from the installed binary, so a restart also picks up an
    upgrade. The successor waits, bounded, for the instance `flock`,
    which stays the only authority over who is the daemon. The old
    daemon then shuts down through its normal SIGTERM path.
  - **What survives.** The PTY shell hosts, the sandboxes a live shell
    owns, schedules and sessions survive the restart. MCP servers
    reconnect.
  - **Afterwards.** The chat reconnects by itself. Each session the old
    daemon named is told, once, that the daemon restarted (old pid →
    new pid) and which keys it applied. A successor that fails to start
    records why, and `daemoneye status` and the next daemon's first
    chats show the reason.

### 2.8 Agent Skills

DaemonEye reads the Agent Skills format that Claude Code, Hermes and
OpenClaw share: a directory holding a `SKILL.md` (frontmatter `name`
and `description`) and the skill's other files, installed at
`skills/<name>/`. The directory name is the skill's identity. The
`skills` module is part of the knowledge unit, with `memory`, `runbook`
and `scripts`.

- **Lenient at load, strict at install.** A loaded skill carries its
  diagnostics. An installed skill must pass validation without an
  `Error`.
- **Install is quarantined.** A source (a local directory, an archive,
  an https URL, `owner/repo`, or a git URL) is fetched into
  `var/skills-quarantine/`, validated strictly and statically audited.
  - A `dangerous` finding refuses the install, with no override. A
    `warning` is shown.
  - Otherwise the plan is shown and the user is asked. The model's
    writers (`install_skill`, `update_skill`, `remove_skill`,
    `write_skill`) are always asked, never session-approved, and
    refused to ghosts.
  - `skills/.lock.json` records each skill's source and content hash,
    so a local edit reads as `modified`. An update refuses a modified
    skill without `force`.
  - `write_skill` authors one file at a time, and only in a skill it
    authored.
- **Activation is text, not execution.** `activate_skill` and `/skill`
  share one builder.
  - It fills in the placeholders, and never runs an inline
    `` !`cmd` ``.
  - It reports readiness (OS, binaries, environment variables), and
    never refuses for it.
  - The `## Available Skills` catalog fits `[skills] catalog_bytes`.
- **Ghosts use named skills only.** A ghost may use only the skills its
  runbook's `skills:` or its agent's `skills` list names, none by
  default.
  - A sandboxed ghost's skill is copied into its sandbox at
    `/de/skills/<name>/`, and `${CLAUDE_SKILL_DIR}` names that path.
- **Derived state.** Skills are indexed as `kind = "skill"` for
  `search_repository`, from the configured skills directory only.
  Doctor's `skills` row warns, and never fails.

### 2.9 The software factory

A factory run builds a milestone of a repository: an architect plans it and designs each phase, an executor writes the code, the daemon runs the gates, and a reviewer judges the commit. The result is a branch, `factory/<run>`, that a person merges. The factory never merges or pushes.

- **The loop is code, not a coordinating model.** `next_action` (`src/factory/state.rs`) is a pure function of the run's record: scope, draft, dispatch, gates, review, and escalate or takeover for a phase that came back.
- **One append-only record per run,** `var/factory/<run>/ledger.jsonl`. The driver writes an intent before each step and an outcome after it. The state is a fold of the records, so a daemon restart folds again and goes on. A step may run twice, and finds what it already did in its own directory.
- **Roles share nothing in memory.** The architect and the reviewer are named agents. Each step starts from a brief that the driver builds and ends through a result tool. The architect's earlier steps are read back from their transcripts. The reviewer always starts fresh, and is not given the executor's transcript. The executor is a named agent too. It goes on in its own conversation after a restart, and a later try at the phase starts from a new brief with what the earlier one left.
- **The driver checks, and takes no model's word.** It runs the gates itself. It compares files through a git directory of its own, which nothing in the repository can influence. An architect's step that leaves the docs, a changed contract document and a changed dependency manifest each park the run. A new `Cargo.toml` or `Cargo.lock` does so only when it names a dependency or a path outside its directory.
- **A park is a record, not a waiting task.** A parked run holds no task, shell or sandbox. Only a person answers it: from the command line, the chat's `/factory`, or `top`. No tool made for a model can. `daemoneye factory answer` is still a shell command, so where the chat agent's commands run unasked (YOLO, `commands = "allow"`, a session's approval), it could run that one. A provider's limit and a broken connection are the exception; they resume by themselves.
- **Where steps run.** The model calls of the roles are made on the host. With `[sandbox] enabled`, commands run in `de-factory-*` sandboxes under limits of the factory's own (`[factory.sandboxes]`). A commit goes in and comes out as a git bundle; the repository is never mounted. The gates and the reviewer share one sandbox for each commit, local or cloud. An architect's step has one of the same kind, whose checkout is made the same as the worktree before each command; what a command changes comes back in a takeover alone. The executor's commands have another, local or cloud, which the run keeps between its phases; its file edits are made on the host, in the run's worktree. With the sandbox off, a run starts only when `[factory.executor] allow_host` is set. Commands then run on the host, with a throwaway `HOME` and a cleared environment, which is no isolation.
- **Escalation.** For a phase that came back, the architect refines it, takes the code over, or asks the person. A takeover passes the same gates and the same reviewer.
- **Models are proven first.** Each role's model answers one small call before a run starts. No role falls back to another model.

The pure part is `src/factory/`; the tasks, sandboxes and model calls are `src/daemon/factory/`.

## 3. The Ghost Shell subsystem

Ghost shells are autonomous, runbook-driven AI loops that act *without a human at
the prompt* — the system's answer to "respond to this alert at 3 a.m." They are
the highest-risk subsystem and carry the most guardrails:

- **Runbook-bound**: each ghost follows a named TOML runbook (frontmatter sets
  `model`, `max_ghost_turns`, tool policy, agent).
- **Two independent policy gates**: `GhostPolicy` (per-runbook approval rules)
  and `ToolPolicy` (agent-level allow/deny) must *both* pass; a ghost with no
  policy refuses to proceed.
- **Concurrency cap**: `max_concurrent_ghosts` (default 3).
- **Delegation depth cap**: coordinator (depth 0) → specialist (depth 1) only;
  depth 2+ is rejected.
- **Lifecycle events** (`[Ghost Shell Started/Completed/Failed/Skipped]`) are
  injected into all sessions for catch-up visibility, and a mailbox carries the
  final result back to a delegating coordinator.
- **Legacy window filter**: `de-*` windows left behind by an older daemon are
  filtered out of context.

---

## 4. Non-goals

What DaemonEye explicitly does **not** do:

- **No terminal multiplexer of its own.** DaemonEye manages no panes or
  windows: the chat client and `daemoneye top` run in whatever terminal the user
  has, tmux included.
- **No MCP server (yet).** DaemonEye consumes MCP tools; it does not
  expose its own tools over MCP. That waits for a trust design for
  unattended callers.
- **No web UI.** DaemonEye is terminal-native by deliberate choice; the audit
  log is plain JSONL that existing tools (`grep`, `jq`, Grafana) consume.
- **No unattended action without a gate, and no silent approval-bypass.**
  Interactive tool calls pass one daemon-side gate, set per gate to `ask`,
  `allow`, `deny` or `safe`. Autonomous ghost actions require a runbook and a
  dual policy. YOLO is the one switch that approves what would otherwise be
  asked, and it is bounded:
  - it is opted into per session or in the config;
  - the status bar shows it while it is on;
  - it never reaches a ghost;
  - it stops at a fixed floor that no setting can lower.
- **No merge and no push by the factory.** A run ends with a branch. What reaches the main branch is a person's decision.
- **No long-running agents that own infrastructure.** Named agents are reusable
  *configuration identities* (prompt, model, tool policy, memory namespace),
  not persistent processes. They are instantiated per ghost, session
  or factory step, and exit when the work does.
- **No provider lock-in.** The three backends sit behind one trait; no provider's
  wire format leaks above `src/ai/backends/`.
- **No secret exfiltration surface.** The masking filter runs on all captured
  output and artifact content; `read_file` reads `etc/config.toml` only with its
  secrets masked and is blocked from `etc/secrets/`, and `edit_file` from
  `~/.daemoneye/`.
- **No DaemonEye agent on the far side, and no remote artifact storage.** A
  single daemon serves the chat clients on its host; it acts on remote hosts by
  routing *execution* there (a configured `[hosts.*]` host, or a ghost
  `ssh_target`), never by running a second DaemonEye on the remote and never by
  storing its managed artifacts (scripts, runbooks, memory) on the remote. Remote
  hosts are execution targets, not storage targets (see § 2.4). Operator parity —
  an agent doing on a remote whatever a human at that pane could do — is a goal;
  a far-side daemon or remote-resident DaemonEye state is not.
- **No durable conversation store beyond named sessions.** Ephemeral per-session
  JSONL logs are for crash recovery, not a queryable history product.

---

## 5. Milestone roadmap

DaemonEye is an established codebase; the work below the line is **shipped** and
forms the baseline. Forward milestones are intentionally left unscoped here —
they are defined with the principal engineer (via `/rexymcp:architect`) before
any phase doc is drafted, so the roadmap reflects real intent rather than
speculation.

### Shipped baseline (pre-rexyMCP)

- **Pane/session context** — topology inventory, CWD/title/env, scroll & copy
  mode, dead-pane status, activity timestamps, client viewport, cross-session
  context.
- **Foreground/background execution** — hook-based completion, PID-based local
  completion, respawn-pane retry, persistent background windows
  (replaced by PTY shells in 2.0).
- **Knowledge system** — runbooks, persistent memory (with a BM25-ranked FTS5
  index and per-agent namespacing), repository search, named agents with tool
  policies and persistent briefings.
- **Scheduled operations** — `Once` / `Every` / `Cron` jobs with `Alert` /
  `Script` / `Ghost` actions; the unattended (Level 3) tier of the trust
  spectrum, with `daemoneye install-sudoers` for pre-vetted privileged scripts.
- **Ghost Shell architecture** — watchdog detection, scheduled ghost jobs,
  concurrency/depth caps, delegation mailbox, briefings.
- **Multi-model support** — per-session model switching, per-runbook model
  override, circuit breaker, `daemoneye status`.
- **Cost accounting** — per-turn token + cost tracking attributed to chat /
  ghost / agent, status-bar readout, and the `daemoneye costs` CLI.
- **Session persistence** — named sessions, auto-naming, session-origin
  stamping, `session import`.
- **Webhook ingestion** — Alertmanager/Grafana/generic parsers, rate limiting,
  AI auto-analysis.

### Shipped under rexyMCP (M1–M3)

Three milestones have been delivered through the architect/executor workflow.
Each has a retrospective in its `docs/dev/milestones/M<n>-<slug>/README.md`.

- **M1 — Agent Tooling Improvements** (11 phases, complete 2026-06-23). Full
  operator parity on local + SSH-connected remote hosts under the §2.4 model:
  remote `read_file`/`edit_file`, streamed (no-remote-disk) remote script
  execution with a sudo-only materialize exception, and the interactive-pane
  analogue. Security hardening interleaved per subsystem (SSH escaping, sudoers
  quoting, script-name allowlist, symlink/canonicalization guards, namespace
  ACL). Foreground completion correctness (the `DE_EXIT` latch + non-zero exit
  surfacing). **On-demand tool loading** — the core/deferred `TOOLS` split and the
  `load_tools` tool described in §1.3.
- **M2 — TUI Renderer Overhaul** (16 phases, complete 2026-06-27). Replaced the
  DECSTBM scroll-region chat renderer with the `ratatui` inline-viewport model
  described in §1.1 (committed scrollback + fixed bottom region), fixing
  window-switch transcript corruption; added the multi-line input editor and the
  two-press streaming interrupt. Also split the ten remaining >1000-line files
  into cohesive submodule directories (code-issue C5).
- **M3 — Polish & Maintenance** (10 phases, complete 2026-06-28). Correctness and
  hermeticity fixes (`TEST_HOME_LOCK` discipline), UX papercuts (one approval-prompt
  format, no `{:?}` error leak, ellipsis truncation markers, completed `/help`),
  and codebase health (the `daemon/utils.rs` + webhook-module splits, the 7
  `TODO(M2)` signature consolidations, and first-ever unit coverage for the
  `executor/knowledge/` handlers). No behavior regressions.

### Shipped — M4 Context Management Overhaul

Scoped 2026-07-07 (PE sign-off). Design doc:
[`docs/design/context-management.md`](design/context-management.md); milestone
README: `docs/dev/milestones/M4-context-management/README.md` (ten phases).
Goal: survive hundreds-of-days daemon uptimes and thousands-of-turns sessions —
event-log rotation, token-budgeted compaction with hysteresis, an append-only
per-session archive, an epoch/chapter summary chain (O(log turns) in-context
representation), a `recall_context` tool over the archive, asynchronous
compaction, session-meta persistence across restarts, and ghost-session
coverage. The pre-rexyMCP [`ROADMAP.md`](ROADMAP.md) remains a reference
baseline, not a commitment.

### Shipped — M5 UX & Stability

Closed 2026-07-30. Milestone README:
`docs/dev/milestones/M5-ux-stability/README.md` (46 phases, 36 approved first try).
Closed two axes rather than the three UX papercuts it was scoped for. **Stalls:** all
three mechanisms from [`docs/design/daemon-stalls.md`](design/daemon-stalls.md) are
shut *and self-reporting* — a re-entrant `SessionStore` acquisition panics on an
always-on assertion instead of deadlocking; every tmux subprocess is timeout-bounded
(44 via `bounded_output`, 26 via `off_runtime`, 9 direct); and a silent AI provider
fails at a 120 s idle read with a diagnosable message. **Instance ownership**, added
mid-milestone after a live two-daemon incident
([`docs/design/daemon-instance.md`](design/daemon-instance.md)): one daemon per
`$HOME` enforced by an exclusive `flock` acquired before any startup side effect,
liveness reporting that distinguishes wedged from dead, a PID on every event record,
and a fork readiness handshake so `daemoneye daemon` stops reporting success before
the child has bound its socket.

### Shipped — M6 Verification & Hygiene

Scoped 2026-07-30 (PE sign-off); closed 2026-07-31. Milestone README:
`docs/dev/milestones/M6-verification-and-hygiene/README.md` (thirteen phase docs —
phase 06 split into 06a/06b — all delivered). The milestone delivered: an isolated
test harness with a throwaway `HOME` and private tmux server; a path-audit gate that
fails on any wrong or superseded path literal in prompt and knowledge-memory assets;
corrections to six pre-`var/` stale paths across seven knowledge memories; an
operator-facing `daemoneye audit-prompts` command (report-only, never rewriting); a
severity gate that logs and emits events on every discard; an end-to-end
webhook→ghost-shell pipeline scenario against a canned-AI stub; a unified artifact
lifecycle policy table with a test that fails on any uncovered class; `daemon.log`
rotation under that policy; operator-tunable retention for `panes/` and agent
mailboxes; a pane-preference redesign using fingerprint validation and pruning;
runtime-tree hygiene (orphan removal, `lib/` stopped on install, doc-comment
corrections); and this phase's own roadmap correction. Phase 12 is the last in-scope
phase; the milestone retrospective and close belong to the human gate.

### Shipped — M11 Unified Knowledge Index

Scoped 2026-08-03 (PE sign-off); design doc `docs/design/knowledge-index.md`;
milestone README `docs/dev/milestones/M11-knowledge-index/README.md`. Extends
the M7 FTS5 index into a unified knowledge index: five corpora (memories,
runbooks/scripts, epoch narratives, archived turns, events) in one
`var/index/memory.db`, with contentless tables + byte-offset sidecar maps for
the two high-volume append-only corpora. Read surfaces upgraded in-milestone:
`recall_context` query mode (BM25, cross-session `scope`), `search_repository`
(index routing, new kinds), and per-turn prompt assembly (real BM25 scores, no
directory walks). Prerequisite phase closes the two mask-on-write gaps
(`append_epoch`, `log_event`) before their corpora are indexed. Seven phases,
all done.

**M10 — Residual Hygiene closed 2026-08-02**, three phases, all
`approved_first_try`, zero bugs. It cleared the four items carried out of M7 and
M8: the tty tests now fail in five seconds where a starved `read_key` used to
hang the suite indefinitely; the memory category→directory mapping is derived
from `MemoryCategory::ALL` in all three callers instead of being hardcoded; the
last real-clock sleep in the test suite is gone; and `daemoneye reindex` is
documented in both `CLAUDE.md` and this file, with a `doc_truth` tripwire that
reads only the durable part of the file so a mention surviving in the
milestone-roadmap section cannot satisfy it.

**M9 — Operator Tooling closed 2026-08-02**, one phase. `daemoneye reindex`
rebuilds the memory index from the files on disk and reports the row count before
and after. It needs no daemon, tolerates a bare `$HOME`, and is idempotent; the
rebuild is a single transaction, so it is safe to run while the daemon is serving
searches. Before it, `reconcile_index()` had one caller that fired only when the
index was empty, leaving a *stale* index unreachable and unfixable short of
deleting `var/index/memory.db` by hand.

**M8 — Test Suite Reliability closed 2026-08-02**, two phases. The isolation
suite went from a measured **5 failures / 100 runs** to **0 / 300**: the test
harness's port allocator released each probe listener before its consumer bound
the port. It now holds the listener until hand-off.

**M7 — Memory Search & Maintenance closed 2026-08-02**, ten phases. It made
memory search real (BM25-ranked FTS5 over `var/index/memory.db`, maintained on
every write, with `reconcile_index()` covering the fresh-install case), landed
four drift gates, and fixed three latent defects found along the way.

### DaemonEye 2.0 — M20 Shell Engine (scoped 2026-09-03)

`v1.0.0` (2026-09-03) is the last tmux-based release; M18/M19 (container
sandbox) are merged. DaemonEye 2.0 — plan of record
[`docs/design/daemoneye-2.0.md`](design/daemoneye-2.0.md) — replaces the
1.x tmux substrate. M20 delivers the **shell engine**: it shipped and is
described below. The rest of 2.0 (the host model, the tool surface, client
decoupling, the run manager, sbx isolation and the tmux observer: M21–M24
and M26–M27, since M25 never ran) shipped as `2.0.0` on 2026-10-12. M27 removed tmux execution and M42 the tmux observer; §§ 1–4 above describe
the PTY substrate.

**Agent sandbox (M26).** The M18/M19 docker container sandbox is replaced by
Docker Sandboxes (`sbx`): with `[sandbox] enabled`, a ghost run gets its own
microVM and a chat session's `wait: false` commands run in the session's
sandbox, each reached through a shell host whose child is `sbx exec`. The
decisions are in `docs/design/daemoneye-2.0.md` § 2.9 and
`docs/dev/milestones/M26-sbx-isolation/README.md`.

#### The shell engine as built (`src/shell/`, shipped)

Commands route to **daemon-owned PTY shells** (`[execution] backend = "pty"`,
the only substrate since 2.0):

- **Shell hosts.** Each shell is owned by a small detached process,
  `daemoneye shell-host --id sN`, launched from `launch.rs` with its own
  process group so it survives a daemon restart. The host holds the PTY
  (`portable-pty`), serves a peer-uid-checked Unix socket at
  `var/run/shells/<id>.sock` (newline-delimited JSON frames — `Subscribe` /
  `Input` / `Resize` / `Signal` / `Status` in `proto.rs`, replied with
  `Chunk` / `Status` / `Error`) and guards a per-id `flock`
  (`var/run/shells/<id>.lock`) that doubles as the liveness oracle.
- **Marker protocol & real exit codes.** A command is wrapped in `\x1f`
  markers (`DE_BEG`/`DE_END <nonce> $?`). The engine accumulates PTY output
  until the end marker for this nonce arrives, returns the bytes strictly
  between the markers — masked of secrets and ANSI-annotated for the model —
  and records the command's **real** exit status, read from the PTY's
  `$?`/`$status` rather than inferred. No PID polling, no output-stability
  polling.
- **Screen and log.** Every shell carries both views: a `vt100` grid
  (`screen.rs`, scrolled to `[shells] scrollback_lines`) that `ansi.rs`
  annotation reads, and an append-only
  **asciicast v2** recording at `var/log/shells/<id>-<unix_ts>.cast` with a
  `.meta.json` sidecar index (per-command byte ranges + exit codes), so
  "output of command N" is an O(1) slice and `asciinema play` works.
- **Registry.** `ShellRegistry` (`registry.rs`) maps canonical `sN` ids to
  `ShellRecord { owner, started_unix, interactive, exited_unix }`. `spawn_for`
  reserves an id under the lock and spawns the host outside it; per-owner caps
  come from `[shells] max_per_owner`. At daemon startup the daemon *adopts*
  surviving hosts (`adopt_at_startup` — live flock records with
  `Owner::Adopted`, `started_unix` recovered from the cast filename) and
  removes dead hosts' leftover socket+lock files (`sweep_stale`).
- **Interactive commands.** An interactive command (ssh, mosh, …) is never
  written to a reused shell: the owner is told it needs a fresh one and the
  captured shell is marked `interactive = true` so it is never handed to
  another command while its host lives.
- **Signal lifecycles.** Pause/resume/cancel send `STOP`/`CONT`/`INT`/`TERM`
  through the host's socket, remembering the stopped foreground pgid so
  `CONT` reaches the job it stopped; `status` reads `ShellState` from
  `/proc`.
- **GC.** On its 60th cleanup tick the daemon runs `reap_exited` — dead hosts'
  records are stamped when first seen dead and reaped after
  `[shells] exited_retention` (`"0s"` = on the first pass after stamping; a
  host that later reads alive is unstamped) — then `sweep_shell_logs`, which
  deletes `.cast` + `.meta.json` files older than
  `[shells] log_retention` (`"0s"` = never) **except** those whose shell is
  still registered. A chat session's own non-dedicated shells are also closed
  `[shells] detach_close` after its last presence detach, unless the
  session re-attaches within that window (`"0s"` = never close on detach). The
  same hourly pass closes a shell whose recording has been silent
  `[shells] idle_reap` (`"0s"` = never reap) while it sits at its prompt —
  never a `/shell` shell, never one with a command in flight, never a shell
  whose chat session is still present, and never one a foreground probe
  reads as running a program; these are independent lifecycles on different
  clocks.

Still **not** delivered by the shell engine (flagged for later milestones):
client key bindings. (Background execution, ghost sessions, SSH/remote targets
on PTY shells, and an attach view — `/attach` in chat and `top`'s attach —
have since shipped.)

### Since 2.0

Each milestone close bumps the minor version (`REXYMCP.md` § Versioning).
`CHANGELOG.md` has the detail, and each milestone README has the
retrospective.

| Release | Date | Milestone |
|---|---|---|
| 2.1.0 | 2026-10-18 | M28 Interactive shells |
| 2.2.0 | 2026-10-20 | M29 Post-2.0 fixes |
| 2.3.0 | 2026-10-25 | M30 Telemetry & dashboard |
| 2.4.0 | 2026-10-28 | M31 Code hygiene |
| 2.5.0 | 2026-10-30 | M32 Findings fixes |
| 2.6.0 | 2026-10-31 | M33 Dependency refresh |
| 2.7.0 | 2026-11-01 | M35 Findings closeout |
| 2.8.0 | 2026-11-12 | M36 Chat UX and audit fixes |
| 2.9.0 | 2026-11-16 | M37 Alerts out of history, onto the status bar and `top` |
| 2.10.0 | 2026-11-18 | M38 The notice bus |
| 2.11.0 | 2026-11-25 | M39 Critical fixes |
| 2.12.0 | 2026-11-27 | M40 Security hardening |
| 2.13.0 | 2026-11-28 | M41 Correctness & reliability |
| 2.14.0 | 2026-11-29 | M42 Performance & concurrency |
| 2.15.0 | 2026-12-01 | M43 Architecture & debt |
| 2.16.0 | 2026-12-02 | M44 MCP client |
| 2.17.0 | 2026-12-04 | M45 sbx support |
| 2.18.0 | 2026-12-07 | M46 Configuration management |
| 2.19.0 | 2026-12-10 | M47 Knowledge: Agent Skills |
| 2.20.0 | 2026-12-13 | M48 Issue backlog |
| 2.21.0 | 2026-12-15 | M49 Sandbox fitting |
| 2.22.0 | 2026-12-17 | M50 Live sandboxes |
| 2.23.0 | 2026-12-19 | M51 One approval gate |
| 2.24.0 | 2026-12-25 | M52 UX and quality of life |
| 2.25.0 | 2026-12-26 | M53 Hand-off |
| 2.26.0 | 2026-12-30 | M54 Factory foundations |

M34 (function caps) was withdrawn by the PE on 2026-10-31.

**Next:**
- **DaemonEye as an MCP server.**
