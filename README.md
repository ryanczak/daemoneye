# DaemonEye: AI agency, on your terms, at scale

DaemonEye is a conductor: **AI agency, on your terms, at scale.** It is a Linux daemon that puts an AI agent beside your terminal: it runs shells, drives other agentic harnesses such as Claude Code and Codex inside them, and takes on the role the work needs through roles and skills. Ask it something from any terminal and it investigates the way you would: it runs commands on this host, or on your configured remote hosts over SSH, in shells the daemon owns. Every byte of those shells is recorded, and every action waits at an approval gate you control. When an alert fires at 3 a.m. it can work the problem on its own. **Ghost Shells** run unattended remediation under a policy you wrote. **Named Agents** give them persistent specialist identities, each with its own model, memory and tool policy. A **coordinator agent** fans the work out to specialists in parallel. **Docker Sandboxes** microVMs keep agent work off your host. Webhooks wire it into Prometheus, Grafana, and any service that can POST JSON.

I wrote DaemonEye after discovering OpenClaw and being completely blown away by its agency and power — and then turning it off because I was afraid of it running amok. DaemonEye is the result of wanting that power with boundaries I trust. It limits command execution to what is explicitly allowed, provides mechanisms to make complex tasks autonomous (even those requiring root access), and tracks exactly what it spends on your behalf.

**Linux only.** DaemonEye uses `fork(2)`, PTYs and Unix domain sockets. It will not build or run on macOS or Windows. It needs no tmux: it works from any terminal (see [Requirements](#requirements)).

---

## What's new in 2.0

DaemonEye 1.x drove your tmux panes. 2.0 runs its own shells, reaches remote hosts directly, and can isolate agents in microVMs. Design of record: [`docs/design/daemoneye-2.0.md`](docs/design/daemoneye-2.0.md).

- **Any terminal, no tmux.** `daemoneye chat` runs in any terminal, and nothing the daemon runs goes through tmux. Inside tmux the chat client uses tmux only as its terminal; the daemon reads no tmux state. See [Inside tmux (optional)](#-inside-tmux-optional).
- **Daemon-owned PTY shells.** Commands run in PTY shells hosted by detached `shell-host` processes, so they survive a daemon restart. A marker protocol reports each command's real exit code. Every shell is recorded byte for byte as an asciicast v2 log that you or the agent can replay later. See [PTY Shells & Remote Hosts](#-pty-shells--remote-hosts).
- **Remote hosts as first-class targets.** Declare a host once in `[hosts.<name>]`. The AI can then open a shell there and run commands, read files and edit files on it with `host: "<name>"`. Connections reuse one SSH ControlMaster per host. Password, passphrase and remote `sudo` prompts are asked in the chat and never reach a log.
- **Multi-agent orchestration.** A coordinator ghost can spawn specialist agents in parallel, on this host or on a remote one, and collect their results with `await_agent_result`. The daemon enforces each agent's model, memory namespace and tool policy, and caps delegation at two levels. See [Named Agents](#-named-agents--multi-agent-orchestration).
- **Docker Sandboxes isolation.** With `[sandbox] enabled = true`, agent work runs in `sbx` microVMs — a ghost run in its own sandbox, a chat's commands in the session's sandbox, a scheduled script in its job's, each from a configurable profile of kits, network policy and secrets, locally or in Docker's cloud. Sandboxes fail closed, and their egress is audited. See [Sandboxed Agents](#-sandboxed-agents--docker-sandboxes-opt-in).
- **One run model.** A chat turn, a ghost, a scheduled job and a delegated agent are all *runs*. Each run has its own turn log, a structured result and a briefing. Cancel any run with `daemoneye stop <run-id>` or `/stop`. Resume a finished ghost with new instructions using `daemoneye run resume`.
- **Watch and join your agents.** `/shells` and `/tail` follow any shell live. `/agents` attaches to a running ghost so you can pause it, resume it, interrupt it, or type into it. `/logs` and `/log` replay finished recordings. `/hosts` lists the configured hosts, and `/shell` opens a shell of your own.
- **Shell tools for the AI.** New tools: `list_shells`, `read_shell`, `find_in_shells`, `open_shell`, `close_shell`, `watch_shell` and `send_input`. There is also a deferred `history` group, `list_shell_logs` and `read_shell_log`, for reading past shell recordings.
- **Alerts reach every chat, live.** Webhook alerts route by default at `warning` and above, and ghost lifecycle events and background completions are pushed to every connected chat and written to each session's history. The daemon also tracks which alerts are currently firing and tells an attaching chat about them. A chat reconnects by itself after a daemon restart. `chat --resume` opens with a `[Catch-up]` brief of everything that happened while you were away.
- **Tool calls that correct themselves.** When the model sends a mistyped argument to a real tool, the error names the bad parameter and the model retries. Before, the call was silently dropped.
- **`daemoneye doctor`.** Prints one line per readiness check: config, API key, shell, daemon, sandbox, hosts, MCP servers, tmux, and the sudo scripts `install-sudoers` installed, which it warns about when a copy no longer matches its source.

**Upgrading from 1.x.**
- `[execution]` was removed in 2.18.0. Commands always run in the daemon's PTY shells; delete the table.
- 2.18.0 made the config strict. An unknown key is an error, durations and sizes are strings with a unit (`first_token_timeout = "10m"`), and a key that depends on another is nested inside it. A config that uses an old key is refused, and the error names the new spelling. Nothing is migrated automatically: run `daemoneye config check` and fix what it reports.
- A scheduled job with the retired `Command` action is refused with a logged reason. Recreate it as a script job.

---

## Quickstart

```sh
# 1. Build
git clone <repo> && cd daemoneye
cargo build --release

# 2. Install — creates ~/.daemoneye/, copies the binary and writes a
#    systemd user service
./target/release/daemoneye setup

# 3. Add your API key: it goes in its own 0600 file, and config.toml names
#    the file (or use { env = "ANTHROPIC_API_KEY" } instead)
mkdir -p -m 700 ~/.daemoneye/etc/secrets
(umask 077; cat > ~/.daemoneye/etc/secrets/models.default.api_key)   # paste the key, then Ctrl-D
daemoneye config set models.default.api_key '{ file = "~/.daemoneye/etc/secrets/models.default.api_key" }'

# 4. Start the daemon, and check the host is ready
daemoneye daemon
daemoneye doctor

# 5. Ask it something
daemoneye ask "why is nginx returning 502?"

# …or open an interactive chat, in any terminal
daemoneye chat
```

To have the daemon start on login instead of step 4:

```sh
systemctl --user daemon-reload
systemctl --user enable --now daemoneye
```

---

## Requirements

| Dependency | Notes |
|---|---|
| Linux | `fork(2)`, PTYs, Unix domain sockets |
| Rust 1.79+ | Required by Rust edition 2024 |
| OpenSSH client | Optional. Needed only for `[hosts.<name>]` remote hosts |
| Docker Sandboxes (`sbx`) v0.57.0+ | Optional. Needed only with `[sandbox] enabled = true`; signed in (`sbx login`), and local sandboxes need its daemon (`sbx daemon start --detach`). `daemoneye sandbox status` checks it |
| tmux 2.6+ | Optional. Inside tmux the chat client sizes itself to its pane, detects truecolor, passes OSC 7501 program status through, and the viewer's `y` copies to a tmux buffer. Without it everything works the same. The daemon never runs tmux |

To install the binary into `~/.cargo/bin` instead of building in place: `cargo install --path .`

---

## How it works

DaemonEye runs as a background daemon holding a Unix domain socket. The chat client connects to it, and the daemon does the work:

```
you type ──→ chat client ──→ daemon
                               │  gathers context, masks secrets,
                               │  assembles context, streams from the model
                               ▼
                          model wants to run something
                               │
                               ▼
                    approval prompt in your chat
                    [Y]es  [A]pprove for session  [N]o  ·  or type a redirect
                               │
                     approved  ▼
                    command runs in a daemon-owned PTY shell —
                    in this session's shell, a dedicated one for
                    `wait: false`, or a sandbox when enabled
                               │
                               ▼
                    output captured → back to the model → loop
```

Three properties are load-bearing:

- **Nothing runs without a gate.** Every tool that can change something passes one approval gate, which you set per gate in `[approvals]` (`ask`, `allow`, `deny`, or `safe` for commands). A small floor is always asked, even in YOLO. Typing a message instead of `Y`/`A`/`N` redirects the agent mid-stream.
- **Context is masked before it leaves the machine.** A regex filter scrubs credentials, keys, tokens, and connection strings before any provider sees them. See [Security](#security).
- **Privilege escalation needs two keys.** A `sudo` command in an autonomous session requires *both* an `auto_approve_scripts` entry in the runbook *and* a matching NOPASSWD sudoers rule. Either alone is insufficient.

---

## ✨ Key Features

### 👻 Autonomous Ghost Shells

When a webhook alert the `analyze` route matches (by default, `warning` or above) has a runbook with `enabled: true`, and the runbook analysis calls for it, DaemonEye spawns a Ghost Shell — an unattended AI agent that works the problem on the daemon host without a human present, in a PTY shell it owns. Watch it with `/tail`, or join it with `/agents` to pause, interrupt or type into it. When you next attach, a catch-up brief tells you what happened.

- **Unattended Remediation** — Runs pre-approved remediation scripts, monitors output, and escalates when something unexpected happens.
- **Policy Gating** — Non-sudo commands run freely within your OS permissions; `sudo` is gated to scripts explicitly listed in `auto_approve_scripts` that also have a NOPASSWD sudoers rule installed via `daemoneye install-sudoers`, which grants a root-owned copy of the script under `/usr/local/libexec/daemoneye/<uid>/`, never your writable original. Two keys are required for every privilege escalation. The gate reads the command as a whole: a sudo invocation must be exactly one approved script call with a plain tail — no chains, substitutions or redirections after the script word — so a whitelisted script cannot be used as a vehicle for a second command. What counts as elevation is decided the way a shell reads the line: `sudo`, `sudoedit`, `su`, `doas`, `pkexec` and `run0` count however they are spelled (quoted or backslash-split, behind a path, after a leading redirection, or behind a wrapper such as `env`, `nohup`, `timeout`, `strace` or `flock`), and the check fails closed — a command word it cannot resolve (`$CMD id`, `/usr/bin/sud? id`, `s{u,}do id`, or an unquoted `$` behind a wrapper, or a `$` or glob inside the code handed to `sh -c` / `bash -lc` / `eval`) counts as elevation. A `$` or glob in an ordinary argument (`grep 'a.*b' f`, `cd "$dir"`, `ls *.txt`) changes nothing. Ghost runs release their concurrency slot on every exit path, so a crashed ghost never wedges the cap.
- **Turn Budget** — A configurable hard ceiling on AI turns (default 20) ensures the agent cannot loop indefinitely. Individual runbooks may set a lower limit, but never a higher one.
- **Catch-up Brief** — On re-attach, a `[Catch-up]` message before the first AI token lists every notice the routes sent to that chat's history or chat notice while you were away: alerts, ghost and background completions, scheduler results and watchdog analyses, read from the event log. AI spend during the detach window is included: `Cost during detach: $0.34 (architect $0.20 · ghost-anonymous $0.14)`.

Full walkthrough: [Ghost Shells & Autonomous Remediation](#ghost-shells--autonomous-remediation).

---

### 🎭 Roles: one base prompt, any role

Every system prompt is a built-in **base** — the tools, the rules and the slash commands, compiled into the binary and checked by a test against the tools and commands that exist — with a **role** in front of it. A role is plain text that says who DaemonEye is for you, kept in `~/.daemoneye/etc/prompts/<name>.md`. The default role is `daemoneye`, the conductor; `sre` also ships, and you can write your own. `[ai] role` picks the default, `/prompt <name>` switches a chat, and a named agent's `prompt` is its ghosts' role.

Manage roles with `daemoneye prompts` (`list`, `show`, `create`, `edit`, `delete`, `diff`, `export`), with `/prompt` in chat, or by asking the agent (the `roles` tools; a write is asked first, with a diff). A shipped role you have not edited is upgraded with DaemonEye; one you edited is kept, and `diff` shows how it differs from the shipped text.

---

### 🤖 Named Agents & Multi-Agent Orchestration

Named Agents give ghost shells a persistent executor identity. Where a runbook defines *what* to do, an agent defines *who does it* — the role, the model, the memory namespace, and the tool policy that carry across every separate invocation.

**Define once, reuse everywhere.** An agent is a `~/.daemoneye/agents/<name>/config.toml` file. Any runbook references it with a single `agent:` frontmatter field. Update the agent once and every runbook that uses it benefits immediately.

```toml
# ~/.daemoneye/agents/security-auditor/config.toml
name        = "security-auditor"
description = "Reads IAM policies and audit logs; never writes to production"
prompt      = "You are a cautious security auditor. Analyse before acting. Never modify production systems."
model       = "opus"
sandbox     = "web-research"   # a [sandbox.profile.<name>] in config.toml; omitted = the default profile (no network)
auto_approve_read_only = true

[tools]
allow = ["read_file", "read_memory", "list_memories", "search_repository", "run_terminal_command"]
```

Manage them from the CLI with `daemoneye agent list|show|create|delete|briefing`, or from chat with the `create_agent` / `read_agent` / `list_agents` / `delete_agent` tools.

**Two example agents ship.** `architect` (design reviews, planning and high-level technical decisions) and `reviewer` (an independent check of finished work against its spec and the project's gates) are written to `~/.daemoneye/agents/` once and kept as you edit them. Both name the `opus` model and run on the default model until a `[models.opus]` entry exists.

**An agent's prompt is its role.** It takes the place of the configured `[ai] role` ahead of the built-in base prompt, so its ghosts keep every tool and rule the base carries.

**Persistent briefing state.** After each clean ghost exit, the daemon asks the model to summarise what it found, what it did, and what to watch for next time. This briefing is written to `~/.daemoneye/agents/<name>/briefing.md` (masked before write) and injected as context on the next invocation. A `postgres-dba` agent accumulates six months of port mappings, slow-query patterns, and incident history — and brings all of it to every new alert automatically.

**Memory namespacing.** Each agent writes to and reads from its own scoped memory pool. Security findings don't bleed into the database agent's namespace. Global memories remain accessible to all agents; agent-scoped memories stay private. The main interactive session always reads from global only.

**Daemon-enforced tool policy.** Specify an allowlist or denylist of AI tools — the daemon rejects out-of-scope tool calls at the IPC layer, before they execute. A read-only analyst genuinely cannot call `run_terminal_command` or `edit_file`, regardless of what the model is instructed to do.

**Coordinator pattern.** A coordinator agent can spawn specialist sub-agents in parallel with `spawn_ghost_shell`, each on the daemon host or on a configured remote host (`host?`). Each specialist writes its result to a mailbox file (agent and job-id names are validated, so a crafted name cannot escape the mailbox directory). The coordinator collects the results with `await_agent_result`, then writes a consolidated report. Total elapsed time is the longest specialist, not their sum. Spawn depth is capped at 2 (coordinator + specialists) — the daemon enforces this; the model cannot override it.

```
security-coordinator  (depth 0)
  ├── access-auditor  (depth 1)  — checks IAM policies
  └── log-analyst     (depth 1)  — searches for anomalous patterns
```

**Composability rules** when a runbook specifies an agent:
1. The agent's prompt is the ghost's role, before the built-in base; the runbook task is injected as the first user turn.
2. Runbook-level `model:` beats agent default.
3. Tool policy is the intersection — deny wins; an agent cannot expand `GhostPolicy`.
4. Memory queries search agent namespace → global namespace in that order.

---

### 🏭 Software Factory

Give DaemonEye a goal, and it builds the software while you do something else. A **factory run** has an *architect* plan the milestone and design each phase, an *executor* write the code, the daemon run your checks, and a *reviewer* judge the result. You are asked at the gates that matter. What you get is a branch of reviewed commits, `factory/<run>`, for you to merge: the factory never merges or pushes.

**From a chat:** *"make a new Rust project in ~/src/shop and build a page that says hello"*. The agent shows the plan, and you approve it. **From a shell:**

```sh
daemoneye factory new ~/src/shop --goal "a page that says hello"  # or: factory add <repo>
daemoneye factory status                     # every project, those that need you first
daemoneye factory show shop                  # what it asks, the evidence, what each answer does
daemoneye factory answer shop approve        # or: reject --note "…", stop
```

**What a run does.** For each phase the architect writes a phase doc, the executor implements it, the daemon runs the gates (setup, format, build, lint, test), and the reviewer judges the commit against the doc. A phase whose gates fail goes straight back to the executor the first time. After that, and after a failed review or a failed executor run, the architect decides: it refines the doc, takes the code over itself, or asks you. The run goes on in the daemon when you close the chat, and resumes after a daemon restart without repeating a finished step.

**When it asks you.** A run *parks* and waits, holding no shell or sandbox:

| It asks because | Approve means |
|---|---|
| the milestone's scope is planned, or the milestone is done (`boundary`) | the work starts, or the run ends with its branch ready to merge |
| a step changed a protected document (`contract-doc`) or a dependency manifest (`dependency`; a new `Cargo.toml` or `Cargo.lock` asks only when it names a dependency or a path outside its directory) | the change stays and the run goes on |
| a role cannot go on without a person (`blocker`) | the run tries again |
| the phase used up its fix rounds, or the run its cost cap (`budget`) | the phase gets as many again, or the cap is raised by the same amount |
| a step of the architect or the reviewer ran out of turns (`budget`) | the step runs again, with a fresh turn budget |

`reject` sends your note to the architect and undoes the change in question, keeping it as a patch in the run's record; `stop` ends the run and leaves its work on the branch. Each of these reaches every chat, [`daemoneye top`](#command-reference) under NEEDS YOU, and the status bar.

What can pass without you parks too, and resumes by itself after a minute, then two, and so on up to an hour: a provider's rate limit or the daily spend cap (`quota`), a broken connection or a sandbox that does not start (`infra`).

**The answer is meant to be yours:** the agent can explain the question, but has no tool to answer it. `daemoneye factory answer` is still a shell command, so with YOLO on or `commands = "allow"` an agent could run it without asking you ([security model](docs/security.md#the-software-factory)).

**What you need.**

- A [`[models.<name>]`](#modelsname-sections) entry with a key for each of the three agents: `factory-architect` (on `[models.opus]`), `factory-reviewer` (on `[models.openai]`) and `factory-executor`, which writes the code (on `[models.executor]`). Each is an ordinary [named agent](#-named-agents--multi-agent-orchestration), so its model is one line in `agents/<name>/config.toml`.
- A place for the executor's commands: the [sandbox](#-sandboxed-agents--docker-sandboxes-opt-in), or your leave to run them on this host (`[factory.executor] allow_host = true`). Without either no run starts.
- `daemoneye factory check` tries all three with one small call. Every start does the same, and refuses to begin when one fails.

**What a project needs** is made for you by `factory new` and `factory add`: `.daemoneye/factory.toml` and the workflow docs, in one commit. `add` overwrites nothing. A preset fills in the gates for `rust`, `go`, `python` or `typescript`; `custom` names its own:

```toml
# <repo>/.daemoneye/factory.toml
preset = "rust"

[gates]                                  # each one optional: the preset has it
test = "cargo test --workspace"
filter = "{}"                            # where the name of one test goes in it

[watch]                                  # a change to one of these asks you
protected = ["docs/architecture.md", "docs/dev/STANDARDS.md", "docs/dev/WORKFLOW.md"]
manifests = ["Cargo.toml", "Cargo.lock"]
```

Three more keys of `[gates]` help the executor while it works. Each preset has them, and an empty one is off:

| Key | What it is for | In `rust` |
|---|---|---|
| `fix` | Runs after each reply that changed a file, before `check`: it puts the files in the form that `format` wants. | `cargo fmt --all` |
| `check` | Runs after each such reply: a quick look for what does not build. | `cargo check --all-targets` |
| `filter` | What is added to `test` to run one test. `{}` is the test's name, which is quoted for you: write no quotes around it. | `{}` |

A preset's `fix` goes with its `format`, `check` with its `build`, and `filter` with its `test`. When you name another command for one of these gates, name its helper too, or there is none.

**Where the work runs.** Every run has a git worktree of its own under `~/src/daemoneye-factory`, never your checkout. The run's page names it: to change a file yourself while the run is parked, do it there and commit it. If you then reject the change that the run asks about, your commit is undone with it and kept as a patch in the run's record.

- **With the [sandbox](#-sandboxed-agents--docker-sandboxes-opt-in) on**, the gates and the three agents' commands run in Docker Sandboxes: no command of a run is on this host. The agents' file edits are, and they stay inside the run's worktree. A commit goes in as a git bundle, so an ignored `.env` or a login in `.git/config` stays outside. All of them can use cloud sandboxes too. When none is free, or `[sandbox] max_memory` has no room for one more, the step waits and `top` says which.
- **With it off**, a run starts only when you set `[factory.executor] allow_host = true`, and says so when it starts. Its commands then run on this host, as you, with nobody asked, with a throwaway `HOME` and a cleared environment. That keeps a build from reading your settings by accident. It is not a barrier: turn the sandbox on for code you would not run yourself.

**What it costs.** Every model call of a run is in `daemoneye costs`. The run's total is on its page, and `[factory] cost_cap_usd` caps it ($5 by default, then it asks). A model whose entry has no prices counts as $0. See [`[factory]`](#factory-section) for all settings.

### 📡 Webhook Alert Ingestion

Expose an optional HTTP endpoint (default port 9393) to receive alerts from Prometheus Alertmanager, Grafana, or any tool that can POST JSON.

- **Deduplication** — Alerts are fingerprinted; duplicates within a configurable window are suppressed automatically.
- **Sensitive-data masking** — Alert payloads pass through the same redaction filter as terminal context before entering the AI conversation.
- **Watchdog Analysis** — Each incoming alert is automatically analysed against its matching runbook to determine whether autonomous remediation is warranted. Ghost shells are spawned only when the watchdog model emits `GHOST_TRIGGER: YES`.

---

### 🛠️ Collaborative Execution & Safety

The AI doesn't just suggest — it acts. Every tool that can change something passes **one approval gate**, decided in the daemon, with one panel in the chat.

**The panel.** It is titled with the gate and where the call runs (`user@host:s3` for a command). It shows what the call will do, then `[Y]es / [A]pprove for <scope> / [N]o`:

- **`[Y]es`** — run this one call.
- **`[A]pprove for <scope>`** — offered where a session grant makes sense, and named by what it covers: a script or runbook by name, a schedule by operation, a ghost spawn by runbook, an MCP tool as `server/tool`, a remote command by host, and the sandbox escape for this session (each later escape in the session runs without asking; `/approvals revoke sandbox_escape` removes it). Gates whose calls are each different never offer it: `user_shell`, `sudo_file_edits`, `sandbox_runs`, `sandbox_changes`, `fit`, `skills`, `kits`, `config`, `prompts`, and the floor gates `new_hosts` and `restart`.
- **`[N]o`** — refuse. Type a message instead to redirect the AI mid-stream.

A call that edits shows its diff in the panel: green `+`, red `-`, cyan `@@` hunk headers, and a `+A -R` summary. A long diff is clipped at 80 rows, and `ctrl+o` opens all of it in the transcript viewer. A floor gate's panel says it is always asked. A command the safe classifier would not pass says why.

**Approval inputs read keys, not bytes.** The panel and the sudo password field read terminal keys: `y`/`n`/`a` commit on Enter, and a bracketed paste arrives as one value instead of one key per character. So a paste into either prompt can never act as a burst of separate answers.

**Sudo is classified before the prompt.** The command is scanned as a whole before approval. `sudo` is recognised:

- behind wrapper commands (`env`, `nohup`, `timeout`, `xargs`, `watch`, …);
- behind shell keywords (`if`, `while`, `{`, …);
- behind variable assignments (`FOO=1 sudo …`);
- behind paths (`/usr/bin/sudo`);
- inside quoted text: `sh -c '…; sudo …'` is a sudo command.

A command that hides `sudo` from a naive word scan therefore gets the `sudo` gate, not `commands`.

**The gates.** There are 26, one per kind of action. Each one is a key in `[approvals]`:

| Gate | What it covers |
|---|---|
| `commands` / `sudo` | Commands on the daemon host, without and with sudo |
| `remote_commands` / `remote_sudo` | The same on a configured `[hosts.<name>]` host |
| `user_shell` | A command or `send_input` into your own `/shell` shell |
| `new_hosts` | A command to a destination `[hosts]` does not configure (floor) |
| `sandbox_escape` | A command leaving its sandbox: a ghost reaching outside it, or a chat command aimed at a host shell while the chat sandbox is on (floor) |
| `file_edits` / `sudo_file_edits` | `edit_file`, without and with `sudo` |
| `scripts`, `runbooks`, `agents`, `deletes` | The script, runbook and agent writers, and their deletes |
| `schedules` | `schedule_command`, `update_schedule`, `cancel_schedule`, `delete_schedule` |
| `ghost_spawn` | `spawn_ghost_shell` from chat |
| `mcp` | MCP tool calls |
| `sandbox_shells`, `sandbox_runs`, `sandbox_changes`, `fit` | Sandbox shells, `run_sandbox`, ports, templates and `stop_sandbox` / `remove_sandbox`, and sandbox fitting |
| `skills`, `kits`, `config` | The skill, kit and config writers |
| `restart` | `restart_daemon` (floor) |
| `prompts` | The role prompts: `write_role` and `delete_role` |
| `factory` | `factory_setup` and `factory_start`; asked every time, with no session grant |

Each gate takes one mode:

- `"ask"`, the default: every call is asked.
- `"allow"`: never asked.
- `"deny"`: refused without asking.
- `"safe"`, for `commands` and `remote_commands` only: auto-approve what the read-only classifier passes, and ask the rest.

`commands` defaults to `"safe"`. Tune the classifier with `[approvals.safe_commands] add = [...]` and `remove = [...]`; an entry in `remove` is never safe.

```toml
[approvals]
commands  = "safe"    # the default: read-only commands run, the rest ask
scripts   = "allow"   # never ask for a script write
deletes   = "deny"    # the AI may never delete a script, runbook or agent
yolo      = false     # see YOLO below

[approvals.safe_commands]
add    = ["kubectl"]
remove = ["find"]
```

The legacy boolean form (`scripts = true`) still loads, with a warning naming the string to write. `allow` on a floor gate refuses the config.

**How a call is decided.** The first rule that applies wins:

1. a gate set to `deny` is refused;
2. a floor call is asked;
3. a session override or grant decides it;
4. a gate set to `allow` runs it;
5. a `safe` gate runs what the classifier passes;
6. YOLO runs it;
7. otherwise it is asked.

Every decision that does not ask writes an `approval` event to the event log, naming the gate, the tool, the outcome (`allow`, `deny` or `refused`) and why. A call nobody can answer — `ask --raw` with no terminal — is refused, never approved by default. Ghost Shells are not on this gate: a ghost's commands are judged by its runbook's `GhostPolicy` and its agent's tool policy, as before.

**The floor.** `new_hosts`, `sandbox_escape` and `restart`, and any `config` edit that touches `[approvals]`, are always asked — no config `allow`, override or YOLO covers them, and only `deny` refuses them. One exception: a person's `[A]` on a `sandbox_escape` prompt grants it for the session, and later escapes in that session run without asking (see *The panel* above). Credential prompts (a sudo password, `set_config_secret`'s value) are always asked too.

**YOLO.** YOLO auto-approves every call that would otherwise be asked, except the floor, credential prompts and any gate set to `deny`. It is off by default, and it is visible whenever it is on:

- **Turning it on.** Use `daemoneye chat --yolo`, `/approvals yolo on`, or `[approvals] yolo = true` for every chat.
- **While it is on.** The status bar shows a red `YOLO` badge, and the chat prints the warning when it turns on.
- **Doctor.** `daemoneye doctor` warns while the config sets it.
- **Budgets.** An auto-approved call counts against the `[limits]` tool-call budgets. Once a budget is spent, only a person can approve another call.

**`/approvals`** lists every gate with its mode, where the mode came from (`config`, `session`, `yolo` or `floor`), and what the session has granted, then the YOLO line. It also changes the session:

- `/approvals <gate> on` allows the gate for this session; `<gate> ask` or `off` asks it again. A floor gate refuses both, and a gate the config denies cannot be turned on.
- `/approvals revoke <gate>` forgets that gate's grants and override.
- `/approvals revoke all` (also `all off` and `reset`) forgets every grant and override, and YOLO.
- `/approvals yolo on|off` turns YOLO on or off for this session.

The status bar's grants segment draws the daemon's view of the same state, so you always know what the AI can do without opening `/approvals`. The lead glyph is coloured by the riskiest grant (red for sudo, deletes or a whole-gate grant). Each gate shows its glyph and word when there is room (`🔑 sudo`, `📜 scripts 2`, `🌐 2 hosts`).

**Script headers:** Scripts carry an inline comment header immediately after the shebang (`# --- daemoneye ---` … `# --- /daemoneye ---`) that holds `tags`, `summary`, and `relates_to` fields. The field names are identical to memory YAML frontmatter, so the same mental model applies to all three artifact types. Tags are indexed by `list_scripts` and `search_repository` without any sidecar files.

**Where a command lands:** The approval panel names the shell and host before you commit. Commands run in this session's PTY shell by default, in a dedicated shell for `wait: false`, or on a configured host with `host`.

**Remote script streaming** — A **Ghost Shell** that runs a daemon-host script (one in `~/.daemoneye/scripts/`) on its remote `ssh_target` host streams the script instead of copying it: the script is hex-encoded and piped into the remote interpreter's stdin (`python3`/`perl` decode → `bash /dev/stdin <args>`), so it runs on the remote with no remote disk write and no remote-side setup. Under `sudo` the script is written to its `~/.daemoneye/scripts/<name>` path on the remote instead, because a NOPASSWD sudoers rule must name a fixed path. See the `ssh_target` row of the runbook fields table.

**Remote hosts — first connection** — The first connection to a configured `[hosts]` entry is made **before any shell opens there**: if no ControlMaster is running for the host, the daemon runs `ssh -M -N -f` itself and handles what comes back. A password or key-passphrase prompt is asked **in the chat** (never typed into a shell, so a shell's first command can never be eaten by ssh's own prompt); an unknown host key is refused — accept the fingerprint once from your own terminal, and later connections reuse it. Shells opened after that reuse the master for 10 minutes (`ControlPersist=10m`) without asking again. A Ghost Shell never asks: its connections run with `BatchMode=yes`, so a host that wants a credential fails for it at once with a clear error instead of hanging.

**Tool call history** — While a tool runs, the line above the input box names it, what it is acting on and how long it has been running. Each call then leaves one panel in the chat, above its output: what it acted on, and how long it took or why it ran without asking (`auto-approved: safe`, `session`, `config` or `yolo`). A command you approved yourself is not drawn a second time.

---

### 🔒 Sandboxed Agents — Docker Sandboxes (opt-in)

> With `[sandbox] enabled = true`, agent work runs inside **Docker
> Sandboxes** (`sbx`) microVMs instead of on your host. The sandbox stays
> **off by default**, so `sbx` (v0.57.0 or later, signed in with
> `sbx login`; local sandboxes also need its daemon,
> `sbx daemon start --detach`) is not needed to build, test or run
> DaemonEye. Check it with `daemoneye sandbox status`.

Every approval prompt above is a *behavioural* control: it depends on the
operator reading the command correctly. None of it stops a
degenerate-but-approved command, a script that writes outside its lane, or a
prompt injection that yields a plausible-looking command. Without the
sandbox a compromised agent has exactly the daemon's privileges.

With it:

- **Profiles.** A sandbox is shaped by a `[sandbox.profile.<name>]`
  section: the kit it runs (`kit`), extra mixin kits (`mixins`) with
  `kit_args`, its egress policy (`network`, with the proxy lists nested as
  `network = { proxy = { allow, deny } }`),
  its secrets, and — for cloud profiles — a `cloud = { ttl, size }`
  table (`size` is sbx's `--type`, `included` through `xl`; `platform`
  and `volumes` are optional).
  A profile can also set:
  - the sandbox's environment (`env`, `env_file`);
  - the working directory and user its commands run with (`workdir`,
    `user`);
  - a base image (`template`, `pull`);
  - ports to publish to `127.0.0.1` (`publish`);
  - its own memory and CPU count (`memory`, `cpus`), falling back to
    `[sandbox.limits]` for either it leaves unset — applied at the next
    sandbox create, no restart. A ghost's sandbox uses the profile its agent names with
  `sandbox = "<profile>"` (none = the default profile; a profile that
  is not configured refuses the run); a
  scheduled script uses `[sandbox] script_profile`; chat uses
  `[sandbox] chat_profile` (below). `host` is not a profile: a runbook's `profile: host` (or an
  agent's `sandbox = "host"`) runs the ghost on the daemon host,
  unsandboxed. Check what is live with `daemoneye sandbox status`.
- **The chat sandbox.** With `[sandbox] chat` on (the default once the
  sandbox is enabled), a chat's commands — foreground and `wait: false`
  alike — share one sandbox per session, built from `[sandbox]
  chat_profile` (default `chat`). Without a `[sandbox.profile.chat]` of
  your own, the built-in one uses the proxy network and allows exactly
  `deb.debian.org`, `dhi.io`, `github.com`, `**.github.com` and
  `**.githubusercontent.com`. A command aimed at a host shell leaves the
  sandbox only through the `sandbox_escape` gate, which is always asked —
  though a person's `[A]` grants it for the session (see
  *Collaborative Execution & Safety*).
  Shells are labelled where they run: `<user>@sbx-<profile>:sN` in a
  sandbox, `user@host:sN` on a host — in the approval panel, the chat
  history and `top`. A sandbox no shell has used for 600 s is removed.
- **Memory budget.** `[sandbox] max_memory` (`"auto"`, half your RAM, or
  a size such as `"16GiB"`) caps what the daemon's running local
  sandboxes hold. A sandbox that would pass it is refused before it is
  created, and the refusal names the running sandboxes and their sizes. The
  agent lists the daemon's own sandboxes with `list_sandboxes` (no
  approval) and stops or removes one with `stop_sandbox` /
  `remove_sandbox` (asked every time); it never touches a sandbox
  DaemonEye did not create.
- **Sandbox shells.** Ask the agent to run `claude`, `codex` or a script
  in a sandbox, and it opens a shell inside a fresh sandbox built from a
  profile (`open_shell` with `sandbox`, and optionally `agent`).
  - **Asking.** You are asked first; the panel says in plain words what
    the sandbox can reach.
  - **Driving.** The agent reads the screen and types into the program.
    You can `/attach` and drive it yourself, or open your own with
    `/sandbox <profile> [agent]`.
  - **Teardown.** The sandbox is removed once its last shell closes.
  - **Kept sandboxes.** With `keep = true` the profile keeps one sandbox
    instead. It is stopped when unused and reused with its files by the
    next shell. `clone = "<repo>"` gives its agent a private clone of a
    host Git repository, whose commits you fetch from the `sandbox-<n>`
    remote.
  - **The `sandboxes` tool group** inspects a shell's sandbox,
    publishes or unpublishes a port to `127.0.0.1`, and saves the
    sandbox as an sbx template a profile can build from (`template`).
    You are asked for each change.
- **One command.** `run_sandbox` runs one command in a fresh sandbox
  built from a profile and reports the exit code, the blocked hosts, the
  missing commands and paths, and the output. Then the sandbox is
  removed. You are asked every time.
- **Kits.** A profile's `kit` names an sbx kit — a kit-spec v3 directory
  under `~/.daemoneye/kits/` (or a path, git URL or OCI reference). The
  daemon's own `daemoneye` mixin is always included first. The AI can
  write kits with the `write_kit` tool: sbx validates the kit before you
  are asked, and every write is asked.
- **Secrets.** A profile declares the secrets its sandboxes need, as
  `[[sandbox.profile.<name>.secrets]]` entries (`service` or
  `host`/`env`/`header`, with a required `source = { … }` naming where
  the value comes from: `from_env`, `command` or `ref`). A value is
  never stored in `config.toml` and never put on a command line: a
  `from_env` value goes to sbx on stdin, and sbx resolves a `command`
  or `ref` itself. sbx's proxy
  injects it into HTTPS requests to the secret's host; the sandbox
  never holds it. Each sandbox gets only its own profile's secrets. Secrets you set globally in sbx
  itself reach *every* sandbox, so `daemoneye doctor` warns about them. A
  secret you stored for a fitted kit, whose service the kit's sbx credential
  binding names (`~/.config/sbx/credentials.yaml`), is expected: doctor reads
  that binding and reports the secret as fitted instead of warning.
  **Known limit (sbx v0.55.0 to v0.57.0):** a *local* sandbox's custom secret is
  not injected: the service receives the placeholder, not the value
  (sbx marks custom secrets experimental).
  Cloud sandboxes inject it. A fitted kit's credential (below) is injected
  locally too, once its sbx credential binding exists.
- **Mounts.** A profile can bind host directories into its sandboxes with
  `[[sandbox.profile.<name>.mounts]]` (`host`, `path`, `writable`).
  A mount is read-only unless it says `writable = true`. `/`, your home
  directory itself, `~/.daemoneye` and sbx's own state can never be
  mounted, and a profile that tries is refused with the reason.
- **Fitting.** Ask the agent to fit a sandbox to a scheduled script job
  or a runbook. It drafts a kit that grants exactly the hosts, directories
  and secrets the work needs, and runs a trial of the work in a throwaway
  sandbox built from the draft (you are asked before a target's first
  trial). It reads the report, revises the draft, and trials again until
  the work runs. When the trial was clean except that sbx had no
  credential binding yet, the report says `fit: works once bound
  (<service>)` — only the credential is unproven — and the fit can be
  applied; the first run after the apply proves the credential. Then one
  always-asked panel names every write and grant:
  the kit, a profile that names it, the job's `sandbox` or the runbook's
  `profile:`, and the sbx credential binding that lets the kit's secrets
  be sent to their hosts. They are written together or not at all. Secret
  values never pass through the agent: you store each one with
  `sbx secret set <service>`. Work that needs your whole home directory
  or the daemon's own files is not fitted; it stays on the host, and the
  agent says why.
- **Cloud.** A ghost or scheduled profile may set a `cloud = { … }` table.
  Its sandbox then runs in Docker's cloud with no local sbx daemon
  needed (and it bills to your account). Every cloud sandbox carries a
  mandatory `ttl`, so a crashed daemon cannot leave one behind, and the
  daemon keeps a ledger of the cloud sandboxes it created: its cleanup
  touches only those, never another machine's. Chat sandboxes stay
  local.
  **Known limit (sbx v0.57.0,
  [#38](https://github.com/ryanczak/daemoneye/issues/38)):** if your
  Docker account's cloud network policy is governed and set to `deny-all`,
  a cloud profile's `proxy_allow` hosts stay unreachable. sbx ignores the
  per-sandbox allow it is given at create. Hosts that your account policy
  allows (for example through `sbx --cloud policy init balanced`) are
  reachable.
- **No network by default.** A profile's `network = "none"` denies all
  egress. `network = "proxy"` uses your global `sbx` network policy;
  the table form, `network = { proxy = { allow = [...], deny = [...] } }`,
  adds hosts to it and blocks others.
- **Every request is audited.** Before a sandbox is removed, its `sbx`
  policy log (the hosts it reached and the hosts that were blocked) is
  written to the run's log and to `events.jsonl`.
- **Only the script you approved goes in.** An approved script is copied
  into the sandbox each time it runs; the script library, your config,
  memory and `.ssh` are never mounted.
- **Fails closed.** If `sbx` is missing, you are not signed in, or its
  daemon is not running, a sandboxed command is refused with the reason
  — it never falls back to your host.
- **Pause means pause.** `Ctrl+P` on an attached ghost stops the job
  inside the VM, not just the client.
- **No MCP servers loaded into a sandbox.** A local daemon sandbox is
  created with `--static-mcp none`, so no server registered with
  `sbx mcp add` can be loaded into it later.
- **Doctor.** `daemoneye doctor` reports on the sandbox runtime
  (`sandbox`), a deeper `sbx diagnose` check, every kit a profile names
  (`kits`), and your declared secrets (`secrets`).

With `[sandbox] chat = false`, a chat's commands run on the host, in your
session's PTY shell, as they did before 2.24.0.
Commands on a configured `[hosts.<name>]` host run there, not in a sandbox.
MCP servers are not sandboxed either: a `stdio` server runs on the daemon host as you, and an `http` server runs wherever its URL points.

The docker-era configuration keys (`runtime`, `image`, `proxy_image`,
`workdir`, `run_as`, `docker_host`, `limits.pids`, `limits.scratch`,
`[sandbox.ghost_defaults]`) were removed in 2.17.0; a config that still
holds one refuses to load and names it.

Design of record: [`docs/architecture.md`](docs/architecture.md) § 2.6.

---

### 🐚 PTY Shells & Remote Hosts

Every command the agent runs, in chat, in a ghost, or in a scheduled job, goes to a PTY shell the daemon owns.

- **Shells outlive the daemon.** Each shell is hosted by a detached `daemoneye shell-host` process, so a daemon restart adopts its running shells instead of killing them. A shell's owner (which chat session or ghost run holds it) and its host survive the restart through an owner sidecar beside the lock file, so the maintenance sweeps keep working across restarts.
- **Real exit codes.** A marker protocol wraps each command, so the agent gets the command's actual exit status, never a guess. The wrapper runs the command in a brace group, so a heredoc terminator (`python3 - <<'EOF' … EOF`) or a trailing comment can no longer swallow the marker and hang the shell with every later command typed into it.
- **Everything is recorded.** Each shell is logged byte for byte as asciicast v2 under `~/.daemoneye/var/log/shells/`, with a per-command index. The agent reads it with `read_shell`, `find_in_shells` and the `history` tools. You replay it with `/logs` and `/log <id>`. All output is masked before the model sees it.
- **Idle shells are reaped.** The maintenance tick closes a chat session's shells after `[shells] detach_close` (1 m) with no re-attach, and closes a shell idle at its prompt past `[shells] idle_reap` (1 h) — a silent long-running command is never killed, and `/shell` shells, dedicated shells and other sessions' shells are never touched. Exited shells leave the registry after their own retention below.
- **The reader is honest about lag.** A shell reader scans and offers only output that is new since the last read; a subscriber that falls behind is reported as lagged rather than silently dropped, and the reader's meta index is saved atomically so a corrupt read can never reset it.
- **Follow and join.** `/shells` lists the live shells, and `/tail <id>` follows one. `/agents` attaches to a running ghost: pause it (`Ctrl+P` stops the job itself, inside a sandbox too), resume it, interrupt it, or type into it. `/shell [host]` opens a shell of your own.
- **Remote hosts.** Declare `[hosts.<name>]` once, and `open_shell`, `run_terminal_command`, `read_file` and `edit_file` accept `host: "<name>"`. The connection runs in a local PTY shell using your own keys and agent, through one SSH ControlMaster per host. Nothing is installed on the remote host, and a command there never starts a tmux server. `/hosts` lists the configured hosts.
- **The agent sees its shells.** Each turn carries `[HOSTS]` and `[SHELLS]` blocks: the configured hosts, and this session's shells with their state. `get_shell_context` gives a fresh snapshot on demand.

---

### 🪟 Inside tmux (optional)

tmux is never required, and the daemon never runs it. When you run `daemoneye chat` inside tmux, the chat client uses tmux as the terminal it runs in. Its tmux calls all live in `src/cli/tmux_client.rs`, and a test gate in `tests/tmux_read_only.rs` rejects any tmux write verb in the source.

- **A client that fits its pane.** The chat sizes itself to its pane (and waits out the resize when a split opens it), and upgrades to truecolor when tmux reports the client supports it.
- **Program status passes through.** While the chat runs it sets `allow-passthrough` on its own pane so its OSC 7501 status reaches the outer terminal, and restores the option on exit.
- **Copy.** In the transcript viewer, `y` loads the focused block into a tmux buffer.
- **No pane context since 2.14.** Before 2.14 the daemon polled your tmux session every 2 s and showed the model your panes (`/pane`, the pane map). The model now sees the daemon's own shells, inside tmux or not.
- **A chat key binding.** `daemoneye setup` prints one you can add to `~/.tmux.conf`:

  ```sh
  bind-key T split-window -v '~/.daemoneye/bin/daemoneye chat'
  ```

  It uses the full path, so it works even when `~/.cargo/bin` is not on the `PATH` tmux inherits.

---

### 🖥️ Terminal-Native Chat Interface

The chat client is built on a `ratatui` inline viewport that treats your terminal the way a good CLI tool should.

- **Real scrollback** — The conversation transcript is committed to your terminal's native scrollback. Scroll up in your terminal (or tmux copy-mode) and the whole history is there, clean and selectable; only the input box and status bar occupy a small fixed region at the bottom.
- **Survives resizes and window switches** — Resizing the terminal, or switching tmux windows away from the chat and back, leaves the transcript and chrome intact. The renderer keeps a history of every committed line. When the grid shifts in ways the client can't observe (screen scrolls, height reflows), it clears the stale region and repaints the transcript tail from that history instead of trusting row arithmetic. No orphaned borders, no eaten lines. The same holds for a PTY shell resized while it runs: the screen is resized in place instead of rebuilt blank — shrinking pushes rows into scrollback and growing pulls them back, so `/tail` and `read_shell_screen` still show the earlier output after a resize (lines are not reflowed on a width change).
- **Multi-line input editor** — Visible cursor, word-wrap, multi-line editing, and multi-line paste. A pasted block lands whole instead of submitting at its first newline. The input box leaves blank side columns, so a multi-line copy never picks up a border character.
- **Two-press interrupt that actually stops the work** — While the agent is streaming, press ESC or Ctrl+C once to warn, twice to abort. The second press sends a cancel to the daemon over a fresh connection, so the daemon aborts the in-flight provider stream instead of billing it to completion; the partial response is kept in history with a `⊘ cancelled` marker.
- **No infinite spinner** — The daemon signals liveness at least every 15 s for the whole turn, including during long tool runs. The client holds it to that: 90 s of silence before any output, or 120 s mid-response, ends the wait with an error that says which happened and what to check, rather than spinning forever against a wedged daemon.
- **The running tool, timed** — While a tool runs, its row reads `run_terminal_command (3m12s) · ctrl+b background`: the name in red, the elapsed time in the status bar's style, and for a command the hand-off key, dim, when the row has room. The command and its output commit as one panel when it ends.
- **Background commands in view** — While `wait: false` or handed-off commands run, dim lines under the spinner row name each one by where it runs: `⛭ matt@pinky:s5 cargo build 3m12s` (a configured host reads `⛭ matt@bender:s9 …`, a sandbox `⛭ agent@sbx-chat:s3 …`; the ascii glyph set writes `bg:` for `⛭`). The command is cut to keep each line on one row; the label and the elapsed time always show. At most three lines, the third reading `⛭ … 2 more running` past that. They follow the daemon during a turn too, so a command started or finished mid-turn shows at once.
- **Long commands hand off instead of holding the chat** — A foreground command still running after 15 s (`[shells] handoff_secs`) is not killed: the agent's call returns at once with `still running in sN`, the command keeps running in the same shell as a `⛭` background line, and its result reaches the agent as a `[Background Task Completed]` message, which starts an auto-turn when the chat is idle. A program that switches to the full screen (codex, vim, top) is handed off as soon as its screen settles. Press **Ctrl+B** while a command runs to hand it off at once (inside tmux, where Ctrl+B is the default prefix, press it twice: tmux passes the second one through, and the row reads `ctrl+b ctrl+b background`), and `/stop <run id>` to stop it afterwards. Ghost runs and `daemoneye ask` keep the plain wait, then Ctrl-C.
- **Program status for your terminal (OSC 7501)** — On by default, the chat client reports its own state to the terminal that runs it, so a 7501-aware terminal (Ghostty, Rex, a DaemonEye shell) can show at a glance that DaemonEye is working or waiting on you. The states are `working` (a turn is streaming), `blocked` while an approval, credential or pane-choice prompt waits, and `idle` between turns; on exit the report is cleared. A report is written only when the state changes, carries nothing from the conversation, and is written only to a terminal — piped `ask` output gets no escape sequences. Inside tmux each report rides the passthrough envelope, and the client sets `allow-passthrough on` for its own pane for its lifetime, unsetting it again on exit so your window and global settings are untouched.
- **A vanished client never loses the turn** — If the chat client disappears mid-turn (network drop, closed window), the turn still completes on the daemon: every tool call is persisted with its result, a warning is logged, and the run log records why the turn ended. `chat --resume` then sends a valid history instead of resuming into a hole.
- **Silent conditions are surfaced** — Response truncation at `max_tokens`, a provider refusal or content filter, a dropped unknown-tool call, malformed provider frames, and an entirely empty reply each produce a visible `⚠` notice. Previously these only reached `daemon.log` while the chat showed a short or blank answer. The provider stream itself is robust against the same class of failure: SSE lines are decoded whole, so a UTF-8 character split across network chunks survives, and a malformed tool-argument frame becomes a tool result the model can correct rather than a silently dropped call.
- **Full transcript on demand** — Command output is capped at 10 lines inline (`… N more lines · ctrl+o`). Press `ctrl+o` at any time — including mid-turn while the agent is streaming — to open the whole conversation, every byte included, in an alternate-screen viewer. See [Full-Transcript Viewer](#-full-transcript-viewer-ctrlo).
- **A status bar that carries the session** — One glyph-led gray line under the live region. Every item speaks a word as well as a glyph — `💤 idle`, `🧠 thinking 12s`, `⚠ warn`, `🌒 ctx 20%`, `💰 ?0.42`, `💸 $0.9/h`, `🔄 turn 7`, `🐇 123 tok/s`, `⏳ 2 bg`, `🔧 3 tools`, `👻 2 ghosts`, `🐚 2 shells`, `🦙 model deepseek-v4`. Segments, left to right: the chat state (working / waiting on you / daemon down / reconnecting); firing daemon alerts — the worst severity's glyph and word (`crit` / `warn` / `info`), the count at two or more of that severity, the newest alert's name and age when there's room, and a ten-second "resolved" flash when an alert clears; the context budget (a five-step fill glyph, the percentage — yellow from 75 %, red from 90 % — and the growth since the previous turn when there's room); spend (the session cost with its currency sign — `?` before the value when any call had unknown pricing — and the burn rate, with the same sign, when there's room); the turn number (the resumed count after `--resume`); the counters — background runs, silent tool calls, ghost runs and open shells, one slot of non-zero counts; the factory's unfinished runs and, in yellow, how many wait for your answer (`🏭 2 factories ✋ 1 needs you`); the model; the session's saved name with a dirty mark; and the grants segment flush right — hidden while every grant is at its default, otherwise the lead glyph coloured by the riskiest grant (red: sudo, deletes or a whole-class grant; amber: per-name grants or hosts; green: commands gated), the word `grants` and the count of active kinds, then one kind glyph with its word (`🔑 sudo`, `📜 scripts 2`, `📄 files all`, `🌐 2 hosts`) when there's room. Choose the glyph dialect with `[chat] glyphs` — `emoji` (default), `symbols` or `ascii`; a non-UTF-8 locale forces `ascii`; the words are the same in all three. When the line doesn't fit the pane, items drop in a fixed order — the grants detail, the velocities (growth, burn, throughput), the alert name and age, then every word at once — and with the words gone, everything dropped to make room for them comes back — then the session, the model, and the counters one rank at a time, and finally the factory's count, the grants core, turn, cost, context, the runs that wait for you and alerts — never a mixed bar and never clipped mid-segment. The state word and the alert glyph never drop. The line redraws once a second only while something on it is time-based.
- **Auto-turns: long work doesn't hold the chat** — The agent can run a long task in the background (`wait: false`, or a `background: true` watch of a TUI) and end its turn, so you can type meanwhile. When the result arrives, an idle chat takes its turn by itself (`⚙ auto-turn — …`), and the agent carries on from the result. If you are in the middle of typing, nothing is submitted; a one-line note says your next message will see the result. `[chat] max_auto_turns` (default 5; `0` turns auto-turns off) caps how many run in a row without you: at the cap the chat shows one pause notice, and typing any message resets the count. Each auto-turn is an ordinary turn, with every budget and approval.
- **Typing ahead is kept** — A line typed while a turn streams — the greeting turn included — is kept: with Enter pressed it is sent as the next message, otherwise it pre-fills the input line.
- **Wrapping that respects the terminal** — Markdown output, approval panels and the transcript viewer wrap by display width rather than clipping, so wide glyphs and long tokens never lose characters.
- **The terminal comes back sane** — `ask`, `chat` and the panic path restore the terminal through one guard, so a crash mid-turn cannot leave the shell in raw mode.
- **Color-coded panels** — Committed command-output panels use a blood-red border and deep-yellow title so executed actions stand out in the scrollback.

---

### 📜 Full-Transcript Viewer (`ctrl+o`)

Inline panels stay short so the scrollback stays readable — a `run_terminal_command` that printed 4 000 lines shows 9 of them plus `… 3991 more lines · ctrl+o`. The rest is not lost. Press **`ctrl+o`** from the chat prompt, or mid-turn while the agent is still streaming, and the client opens an alternate-screen pager over the full conversation.

- **Every byte is there** — the viewer renders the exact `Response::ToolResult` payload the daemon sent, not a re-read of the event log (which caps output at 200 chars) or the session JSONL (truncated at `limits.tool_result_chars`). Masking is applied on the way in, so nothing redacted in the inline panel appears unmasked in the viewer, and it never reads `var/log/panes/`.
- **Modal and additive** — the inline `insert_before` streaming surface is untouched, so native terminal scrollback, copy-mode and drag selection keep working exactly as before. `esc` restores the inline chat byte-identically: input box, status bar and prior scrollback intact, including after a pane resize while the viewer was open.
- **Block-structured** — user turns, assistant replies, tool panels, command output and system notices are separate blocks you can focus, collapse and expand individually, or all at once.
- **Search** — `/` opens an incremental search across the whole transcript, including inside expanded output bodies; `n` / `N` walk the matches and the status line shows `k/N`.
- **Copy** (inside tmux) — `y` loads the focused block into a tmux buffer (`tmux load-buffer -w`, so it also reaches the system clipboard where the terminal supports OSC 52). Paste it with your tmux paste key. The copied text is the block's real content, decoration-free and independent of whether it is collapsed.
- **Mouse** — wheel scroll and click-to-toggle work inside the viewer. Mouse tracking is enabled *only* while the viewer is up, so it never steals drag-select from the terminal on the main screen.
- **Rehydration** — `/session load <name>` refills the transcript from the saved session, so a fresh client on a resumed conversation shows the prior turns under `ctrl+o` too.
- **Bounded** — the client keeps at most 500 blocks or 8 MiB, whichever binds first, evicting oldest-first. When anything has been evicted the status line says so (`N older blocks evicted`).

Keys are listed in [Transcript viewer keys](#transcript-viewer-keys).

---

### 🧰 On-Demand Tool Loading

DaemonEye's AI tools are split into a **core** set (sent with every request) and **deferred** groups that are omitted by default to keep each request's context small. When the model needs a deferred capability it pulls the group in with a single `load_tools` call, and those tool schemas appear on subsequent turns; the `load_tools` description lists the groups and when to load each. The `config` and sandbox tools are core and always available, and each turn's context carries a `[CAPABILITIES]` block — whether the sandbox is on, its profiles, and the connected MCP servers — so the model knows what it can reach without being told. This is a context-budget optimization and is independent of the `ToolPolicy` / `GhostPolicy` gates, which restrict tools at execution time.

See [AI tools](#ai-tools) for the full inventory.

**MCP server tools** join the same scheme. Each connected `[mcp.servers.<name>]` server's tools are a deferred group, `mcp:<name>`, named `mcp__<name>__<tool>`; an entry with `always_load = true` sends them on every request instead. A chat call to an MCP tool asks for approval, unless the entry's `auto_approve` names the tool (or `"*"`). A Ghost Shell sees and calls an MCP tool only when its agent's tool policy lists it by its `mcp__…` name in an explicit `allow` list.

---

### 🧠 Context Management

Long sessions don't get truncated at an arbitrary message count — DaemonEye manages the context window by **token pressure**, and nothing is ever lost: every message is archived before it can be dropped, and the AI can retrieve any of it on demand.

**Token-pressure ladder.** After each turn the daemon estimates the working set's token usage as a percentage of the active model's context window, calibrating the estimate against the provider's reported usage with an exponential moving average (so a model whose tokenizer runs denser than the estimator is corrected within a couple of turns). Three thresholds, all configurable in `[compaction]`:

| At | What happens |
|---|---|
| `elide_at_pct` (50 %) | Oversized *old* tool results are replaced with `[elided: tool X produced N chars at turn K; archived]` placeholders. Recent turns are untouched. |
| `compact_at_pct` (60 %) | A background task summarises the older turns into an **epoch record** and cuts the working set back to `target_pct` (40 %). |
| `emergency_pct` (85 %) | Synchronous compaction on the interactive path — structured tally only, never a model call, so the turn is never blocked. |

**Compaction runs off the interactive path.** The normal (non-emergency) pass is a `tokio::spawn` that builds the epoch, calls the cheap `[models.digest]` model for a narrative summary, and swaps the compacted history in with a staleness check. Your turn returns at full speed; the context shrinks between turns. Three failure modes are handled without losing anything: events that arrive mid-turn are kept in the write-back (a turn's history is never rewritten underneath an in-flight turn), `handle_ask` opens the mid-turn inbox before writing so a message sent during compaction is answered, and a compaction whose history entry was evicted falls back to the turn's own messages rather than writing an empty session file.

**Epochs, ledger, and chapters.** Each compaction appends an epoch record to `~/.daemoneye/var/log/sessions/<id>.epochs.jsonl` — a turn range, a narrative summary, and a structured tally (commands ok/failed, files edited, alerts, ghosts spawned, tokens). The compacted head is regenerated from the whole chain, so the AI always sees a running `Session ledger:` line plus the most recent epochs. Once uncovered epochs exceed `rollup_after` (10), the oldest five fold into a single **chapter** record, keeping the head from growing linearly with session length.

**Append-only archive + `recall_context`.** Every message is written to `<id>.archive.jsonl` *before* it can be elided or compacted away. The `recall_context` tool retrieves originals by substring query, by turn range, or both — so when the model hits an `[elided: …]` placeholder or an epoch summary that's too coarse, it pulls the real text back rather than guessing. Retrieved excerpts are masked and truncated like any other tool result.

**Sessions survive daemon restarts.** Per-session continuity state (turn counters, token calibration, epoch boundaries) is persisted to `<id>.meta.json`, so a restart mid-conversation resumes with the same compaction ladder rather than starting blind.

**Ghost shells get a synchronous guard.** Autonomous sessions can't wait on a background task, so they run a model-call-free variant: aggressive elision, a structured-only epoch (no narrative), and a working-set cut — all synchronous, no network.

**Optional memory extraction.** Set `extract_memories = true` in `[compaction]` and each epoch build additionally asks the digest model to propose up to three durable facts, written to persistent memory as `knowledge` entries stamped `source: compaction`. Off by default — it costs a small model call per epoch and writes to shared memory.

**Retention.** Session archives are kept forever unless you set `[sessions] archive_retention`. Per-session chat logs are kept forever unless you set `[sessions] log_retention`. The event log rotates into dated segments (`var/log/events/events-YYYYMMDD.jsonl`) with a 90-day default retention.

---

### 📖 Runbooks, Memory & Search

- **Procedure Runbooks** — Store troubleshooting steps in `~/.daemoneye/runbooks/` as Markdown with YAML frontmatter. When an alert fires, DaemonEye finds the matching runbook and uses it to guide the investigation.
- **Durable Memory** — Three-tier persistence for session context (`session`), knowledge facts (`knowledge`), and incident records (`incidents`). Session memories are injected into every AI turn automatically; knowledge and incident memories are available on demand. Entries carry structured frontmatter — `tags` (with synonyms for broader matching), `summary` (one-liner surfaced in listings), `relates_to` (links to related memories, runbooks, or scripts), and `expires` (TTL for time-bounded facts). Use `update_memory` to change individual fields in place without a full rewrite.
- **Full-text memory search** — Memory is indexed in a SQLite **FTS5** database at `~/.daemoneye/var/index/memory.db`, maintained best-effort on every add, update, and delete. Recall merges three candidate sources: tag overlap, one-hop `relates_to` expansion, and **BM25-ranked** full-text hits against your turn. The index is namespaced, so agent-scoped memories stay separate from global ones. It rebuilds automatically whenever it is found empty — and when it is populated but stale, `daemoneye reindex` forces a rebuild (single transaction, safe to run while the daemon is up).
- **Built-in Guides** — Seven knowledge memory files are seeded on first run — `agent-runtime-layout`, `ghost-shell-guide`, `runbook-format`, `runbook-ghost-template`, `scheduling-guide`, `scripts-and-sudoers`, and `webhook-setup` — so the AI can reference them without any manual setup.
- **Named Sessions** — Save and resume conversation history with `/session save <name>`. Artifacts (runbooks, scripts, memories) created during a named session are tagged with `session_origin` so you can trace which session produced them.

---

### 🧩 Agent Skills

DaemonEye uses the **Agent Skills** format that Claude Code, Hermes, OpenClaw and other agent harnesses share: a skill is a directory holding a `SKILL.md` (YAML frontmatter with `name` and `description`, then instructions), plus any scripts and reference files it brings. Installed skills live in `~/.daemoneye/skills/<name>/`.

- **Install from anywhere a skill is published.** `daemoneye skill install <source>` (or ask the AI, which uses `install_skill`) takes a local directory, a `.zip` / `.skill` / `.tar.gz` / `.tgz` file, an https archive or `SKILL.md` URL, the GitHub shorthand `owner/repo[/path…][@ref]`, or any git URL. A source holding several skills needs `--name`.
- **Checked before it lands.** Every install is fetched into a quarantine (`var/skills-quarantine/`), validated, and statically audited. A `dangerous` finding (for example an archive bundled inside the skill) refuses the install, with no override. Otherwise you see the plan (source, file list, audit warnings, readiness on this host) and confirm. The AI's skill writers are always asked and never session-approved.
- **Tracked and updatable.** `skills/.lock.json` records each skill's source and content hash, so `daemoneye skill list` shows each skill as `tracked`, `modified` or `untracked`. `daemoneye skill update <name>` brings a skill up to date with its source. It refuses a locally modified skill unless you pass `--force`.
- **Used by the model, or by you.** The first-turn prompt lists the installed skills in an `## Available Skills` block, kept within `[skills] catalog_bytes`. The model loads a skill's instructions with `activate_skill`. In a chat, `/skills` lists the skills and `/skill <name> [args]` runs one for this turn. Inline `` !`cmd` `` lines in a skill are never run for you: the model sees them as not run and decides whether to run the command, which you approve like any other.
- **Readiness, not refusal.** When a skill declares an OS, binaries or environment variables, the activation says what this host is missing. It never refuses for that reason.
- **Authored for you.** `write_skill` writes a skill one file at a time. The panel shows the diff and asks you every time. It only changes skills it wrote itself, never ones you installed.
- **Ghost Shells use named skills only.** A ghost may activate only the skills listed in its runbook's `skills:` frontmatter or its agent's `skills` list, and none by default. In a sandboxed ghost, the skill's files are copied into the sandbox at `/de/skills/<name>/`.
- **Searchable and checked.** `search_repository` with `kind: "skills"` (or `"all"`) finds a skill by its name, description or body. `daemoneye doctor` warns about any installed skill that is invalid, locally modified, not ready on this host, or has an audit finding.

---

### 🐕 Command Scheduler & Watchdog

- **Flexible Scheduling** — Run commands or Ghost Shell tasks once at a specific time, on a repeating interval, or on a full cron expression.
- **Watchdog Monitors** — Active monitors use AI-powered analysis to evaluate system state on a schedule and trigger remediation when something looks wrong.
- **Failure Isolation** — Each job runs in its own scheduler-owned PTY shell with a real exit code recorded in the shell's log; the shell is swept when the job is done.
- **Restart Recovery** — If the daemon restarts while a recurring job is running, the job skips to its next slot instead of staying stuck; a `once` job interrupted this way is marked failed.
- **Failures Don't End Recurring Jobs** — A failed run of an interval or cron job is logged and the job is rescheduled to its next slot; only a permanent refusal (or a failed `once` job) ends a job.
- **While You Were Away** — A scheduled script or alert that fires while no chat is attached leaves no live message behind. Instead of queueing each message, the *first* chat to attach after the gap gets one away digest in its attach message: how many times each script job ran (ok / failed) and how many alerts fired, per name. Nothing is shown when nothing happened, and a window is never reported twice.

---

### 💰 Cost Accounting

DaemonEye tracks the dollar cost of every AI call — interactive sessions, ghost shells, named agents, scheduled jobs — and surfaces it where you need it.

- **Per-turn cost records** — every completed turn writes an `ai_cost` record (agent, provider, model, token buckets, cost) to the dated event segment, which is what `daemoneye status`, `daemoneye costs` and the catch-up brief read. The status bar shows the model and the context budget; read spend from the commands below rather than the bar.
- **`daemoneye status`** and **`daemoneye top`**: today's spend in the header and a SPEND section (by-hour sparkline, by kind); `status --all` adds the cost breakdown by provider and by agent.
- **`daemoneye costs`**: reads `events.jsonl` directly (no daemon required, works when the daemon is down). Supports `--since`, `--until`, `--by day|agent|provider|model|session`, `--agent <name>`, `--json` for integration with external tooling.
- **Catch-up brief**: AI spend during a detach window is included alongside event summaries. If only local providers ran: `$0.00 (local providers only)`. If no AI calls occurred, the cost line is omitted entirely.
- **Local models free unless you set rates** — `ollama` and `lmstudio` providers cost $0 by default; set `*_cost_per_mtok` on a `[models.<name>]` block to price a self-hosted model (`PricingSource::UserConfig`), and costs are never guessed for unknown models (flagged with `+` instead).

Built-in rates cover Anthropic (Sonnet, Opus, Haiku), OpenAI (GPT-4o, o1, o3-mini), and Gemini (2.5 Pro, 2.5 Flash). Override or extend with per-model cost fields in `[models.<name>]` config blocks.

**`daemoneye scorecard`** aggregates every finished run's `event: "run"` record in the same segments — no daemon required, it works when the daemon is down. One row per model bucketed by `--by kind` (default), `agent` or `tag`, with columns `MODEL`, the `--by` key, `RUNS`, `PASS` (status `complete` over runs), `TOOL-OK` and `PARSE-FAIL` (mean rates; runs with no tool call are excluded from the mean, not zeroed), `TURNS`, `WALL`, `COST` (means), and `ATTR-FAIL` (model-attributable failures over runs). Runs whose record carries no `model` — the scheduled job wrappers, which make no costed model call — are skipped and counted in a footer line, alongside any rows dropped by `--min-runs N`. `--since`/`--until` take `YYYY-MM-DD` dates and are inclusive; with no `--since` the scorecard reads every retained segment rather than just the last seven days, and with no `--until` it reads to now. `--json` emits the rows and the skip/drop counts for external tooling. Columns are sized to their widest cell, so a long model name keeps the table aligned.

**`daemoneye profile <model>`** shows one model from the same segments: its scorecard rows (the strengths table, the scorecard's columns without `MODEL`) and its failure classes ranked by count, each marked `(not the model)` when the class is one the model could not have avoided — an outage (`backend_error`) or a stop is not a weakness. Takes the same `--since`/`--until`/`--by`/`--json`; with no runs for the model it names the other models that do have runs and exits 0.

**`daemoneye top`** answers four questions on one screen: is anything wrong, what is running now, what ran and what runs next, and what it costs. It draws in the chat status bar's style and glyph set (`[chat] glyphs`), through the bar's own code. A header row names the daemon (its state glyph, uptime, model, today's cost, chats and ghosts), then seven sections follow, each a bold heading over indented rows:

- **NEEDS YOU** — firing alerts (worst first), factory projects whose run waits for your answer, shells whose program reports itself `blocked` or in `error`, then today's failures: hard fails, budget refusals and dead runs (a running run whose process is gone and whose log has gone quiet).
- **CHATS** — one row per chat session with its status-bar facts (state, context, cost, turn, model), shrinking and dropping parts as the bar does.
- **FACTORY** — every other factory project: those at work with their step and its time, those that wait and what for (a free slot, a sandbox, the next try), then the idle ones, dimmed.
- **WORKING** — busy shells with their running command, each led by where it runs (`user@host:sN` or `<user>@sbx-<profile>:sN`), then the shells idle at their prompt, dimmed.
- **JOBS** — each scheduled job with its next run, or `overdue`, and its last eight runs as marks, so routine successes fold into one row.
- **SPEND** — today's cost as a by-hour sparkline and by kind.
- **RECENT** — the day's newest events, with repeats collapsed.

Critical alerts, failures and dead runs read red; warnings, stale runs, blocked programs and late or failing jobs read yellow. The live view fits the screen: every section first gets its heading and one row, then the sections grow in order while rows remain, and a section that cannot show everything ends with `… N more`. `↑↓` (or `k`/`j`) select a row, `Home`/`End` jump, and `Enter` opens it: a run's detail (its `run` record and the turn log's tail), an alert's, a job's (its next run, last error, history spelled out and the day's runs) or a chat's (with the `daemoneye chat --resume` line), a factory project's page (what its run asks, with the change, the review or the failed gates behind the question and what each answer does; then its phases, history and cost; `a`, `r` and `s` there approve, reject or stop, after a box that says what the answer does and takes a note), or a `… N more` row's whole section, unfolded. `Enter` or `a` on a shell opens it read-only in its own terminal, with the tail keys. `Esc` goes back, `/` filters the RECENT rows, and `q` or `Ctrl-C` quits. The screen redraws every 500 ms, re-reads the disk when runs or events change (at least every 5 s) and asks the daemon for its shells every 2 s; a finished run log is read once. A factory project's page takes an answer to its run; the rest of the screen is read-only, and stopping a run stays with `/stop` and `daemoneye stop`. `top --once` prints one frame as plain text (width 100 into a pipe), `--filter <name>` keeps the RECENT rows whose event name contains the name, and `--run <id>` opens one run's detail (`run <id> not found` and exit 1 when it has no turn log).

**`daemoneye status`** shares `top`'s look, data and code: the same header, then **NEEDS YOU** (`top`'s problems plus its own — a protocol mismatch, an MCP server restarting or invalid, a sandbox runtime that is not ready), **DAEMON** (version and protocol, pid, socket, webhook), **NOW** (sessions, attached chats, active ghosts, MCP servers, schedules, runbooks, scripts, running sandboxes — zero counts left out), **FACTORY** and **SPEND**. `status --all` adds the lifetime counters, the redaction counts, the limits, the defined agents and the cost breakdown. Into a pipe it prints plain text at width 100.

---

## Command reference

### CLI subcommands

| Command | Description |
|---|---|
| `daemoneye daemon` | Start the background daemon |
| `daemoneye daemon --console` | Log to the console instead of a file (troubleshooting; required for `Type=simple` systemd) |
| `daemoneye daemon --log-file FILE` | Write the daemon log to `FILE` instead of `~/.daemoneye/var/log/daemon.log` |
| `daemoneye daemon --session NAME` | Ignored (deprecated): the daemon no longer observes tmux |
| `daemoneye stop` | Stop the daemon gracefully; returns once it has exited |
| `daemoneye sandbox status` | Show the sandbox runtime (the `sbx` version, or why it is unusable), the daemon's own sandboxes, and secret names and scopes (never values) |
| `daemoneye mcp list` | List every configured `[mcp.servers.<name>]` entry with its state (`connected`, `connecting`, `restarting`, `disabled`, `invalid`), its transport and — when connected — its tools; asks the running daemon, and exits non-zero with `daemon not running` when it is down |
| `daemoneye skill list` | List every installed skill: name, lock status (`tracked`, `modified`, `untracked`), validity, readiness on this host and a short description |
| `daemoneye skill info <name>` | Show one skill's frontmatter readout, its diagnostics and its lock entry |
| `daemoneye skill check` | Print every diagnostic of every skill and of the lock file; exit 1 when any is an error |
| `daemoneye skill install <source> [--name N] [--yes]` | Install a skill from a local directory, an archive, an https URL, `owner/repo[/path…][@ref]` or a git URL: fetch into a quarantine, validate, audit, show the plan, then ask |
| `daemoneye skill update <name> [--ref R] [--force] [--yes]` | Bring an installed skill up to date with the source it was installed from; `--force` replaces local modifications |
| `daemoneye skill remove <name> [--yes]` | Remove an installed skill: its directory and its lock entry |
| `daemoneye ping` | Check whether the daemon is running |
| `daemoneye status` | The daemon's page in `top`'s style: NEEDS YOU first, then DAEMON, NOW (zero counts hidden), FACTORY and SPEND; plain text into a pipe |
| `daemoneye status --all` | The same, plus the lifetime counters, redactions, limits, agents and the cost breakdown |
| `daemoneye logs` | Tail `daemon.log` |
| `daemoneye chat` | Start an interactive multi-turn chat session |
| `daemoneye ask <query>` | Send a single question to the AI |
| `daemoneye setup` | Initialise `~/.daemoneye/`, install the binary, write the systemd service, print an optional tmux key binding |
| `daemoneye setup --overwrite-bin` | Re-copy the current binary to `~/.daemoneye/bin/daemoneye` |
| `daemoneye setup --overwrite-memory` | Refresh the built-in knowledge memory files from the current binary |
| `daemoneye setup --overwrite-all` | Refresh binary, memories, and the built-in role files `daemoneye.md` and `sre.md` (your `config.toml` is never touched) |
| `daemoneye prompts` | List the roles in `~/.daemoneye/etc/prompts/`: one line per role, built-in or custom, `shipped`/`modified` for a built-in, the configured role marked |
| `daemoneye prompts show <role>` | Print the role's text — its file, or the built-in when there is no file; an unknown name exits 2 |
| `daemoneye prompts create <name> [--from <file>]` | Create a new role. `--from` takes the text from a file (`-` = stdin); without it your `$VISUAL`/`$EDITOR` opens on an empty file. An existing role (or a built-in name) is refused |
| `daemoneye prompts edit <name>` | Edit the role in your `$VISUAL`/`$EDITOR` (a built-in with no file starts from the shipped text); the result is written only when it changed and passes the checks |
| `daemoneye prompts delete <name> [--yes]` | Remove a custom role's file, or restore a modified built-in to its shipped text. Asks y/N on a terminal unless `--yes`; the configured `[ai] role` is refused |
| `daemoneye prompts diff [role]` | Compare your `etc/prompts/<role>.md` with the built-in role (`daemoneye` by default); prints a unified diff and the seed state, exits 1 when they differ |
| `daemoneye prompts export [role]` | Print the built-in role's text to stdout, byte for byte (`daemoneye` by default; `sre` also ships) |
| `daemoneye scripts` | List scripts in `~/.daemoneye/scripts/` |
| `daemoneye agent list` | List all named agents |
| `daemoneye agent show <name>` | Show the full config for a named agent |
| `daemoneye agent create <name>` | Create an agent (opens `$EDITOR` with a starter config) |
| `daemoneye agent delete <name>` | Delete a named agent |
| `daemoneye agent briefing <name>` | Show or clear an agent's rolling briefing |
| `daemoneye schedule list` | List scheduled jobs and their status |
| `daemoneye schedule cancel <id>` | Cancel a scheduled job by UUID |
| `daemoneye schedule set <id> --sandbox <value>` | Change a script job's sandbox: `inherit`, `host` or a profile name |
| `daemoneye schedule delete <id>` | Permanently delete a scheduled job by UUID |
| `daemoneye session import <id> --name <name>` | Import an orphaned ephemeral session log into the named session store (no daemon required) |
| `daemoneye costs` | Show AI spend from the event log (no daemon required) |
| `daemoneye costs --since DATE --until DATE --by agent` | Filter and group the cost report; `--agent NAME`, `--json` also available |
| `daemoneye notices` | Print past notices from the event journal, the last `--limit` (default 50) in oldest-first order, filtered by `--min-severity SEV`, repeatable `--source SRC` and `--name NAME` (no daemon required). With `--follow`, print the backlog then stream live notices until Ctrl-C (needs the daemon) |
| `daemoneye scorecard` | Aggregate finished-run records (`event: "run"`) by model and one secondary dimension: runs, pass rate, tool success, parse failures, turns, wall clock, cost, attributable failures (no daemon required) |
| `daemoneye scorecard --since DATE --until DATE --by tag --min-runs 3` | Filter and bucket the scorecard; `--by kind|agent|tag`, `--json` also available |
| `daemoneye profile <model>` | One model's scorecard rows and its failure classes ranked, `(not the model)` marked on classes the model could not have avoided (no daemon required) |
| `daemoneye profile <model> --since DATE --until DATE --by tag --json` | Filter the profile's window and bucketing; `--by kind|agent|tag`, `--json` also available |
| `daemoneye top` | The live screen: a header, then NEEDS YOU, CHATS, FACTORY, WORKING, JOBS, SPEND and RECENT, fitted to the terminal; `↑↓` select, `Enter` opens a run, alert, job, chat, factory project or whole section, `Enter`/`a` on a shell opens it read-only, `Esc` back, `/` filters RECENT, `q` quits |
| `daemoneye factory new <dir>` / `factory add <repo>` | Make a new [factory](#-software-factory) project, or an existing repository one: shows the plan, asks, then writes and commits it. `--preset`, `--name`, `--goal "…"` to start a run at once, `--yes` to skip the question |
| `daemoneye factory start <project> <milestone>` / `--goal "…"` | Start a run for a milestone of the repository, or from a goal |
| `daemoneye factory check` | Try each role's model with one small call, as a start does |
| `daemoneye factory status [project]` | Every project by what it needs, or one project's runs |
| `daemoneye factory show <project>` | A factory project's page, as `Enter` on it in `daemoneye top` shows it: what its run asks and what each answer does, its phases, history and cost |
| `daemoneye factory log <project> [step]` | What the model of a step said and did, and, while it works, what it does now; `--full` for long texts and arguments. Without a step, the newest |
| `daemoneye factory results [project]` | How each executor model did: first tries approved, why phases failed, time, cost and size; `--model TEXT` for some of them |
| `daemoneye factory answer <project> approve\|reject\|stop` | Answer what its run asks, with `--note "…"` for the architect; the reviewer reads the note of an approval too, the executor none |
| `daemoneye factory stop <project>` | Stop its run; the work stays on the branch |
| `daemoneye top --once` | One frame of the same page as plain text (width 100 into a pipe) |
| `daemoneye top --once --filter ai_cost` | Keep only the RECENT rows whose event name contains the filter |
| `daemoneye top --once --run <id>` | One run's detail — the `run` record's fields (status, failure class, model, turns, tool calls and rate, tokens, cost, wall clock) or the running state, how it ended (briefing or cancel), and the turn log's tail; `run <id> not found` and exit 1 when the id has no turn log |
| `daemoneye top --run <id>` | The live view opened on that run's detail; `Esc` returns to the page |
| `daemoneye install-sudoers <script>` | Copy `~/.daemoneye/scripts/<script>` to a root-owned `/usr/local/libexec/daemoneye/<uid>/<script>` and write a NOPASSWD sudoers drop-in for that copy. Re-run it after every edit to the script |
| `daemoneye reindex` | Rebuild the search index from the files on disk (memories, runbooks, scripts and skills); reports rows before and after |
| `daemoneye reload` | Ask the running daemon to re-read `config.toml`; prints the keys that changed and the keys that wait for a restart, and exits non-zero when the file is refused |
| `daemoneye restart` | Restart the daemon to apply the keys that wait for a restart. The new daemon takes over, so shells, sandboxes, schedules and sessions survive, and a connected chat reconnects. Refused, with the daemon left running, while `config.toml` has an error or a ghost run is in flight; `--cancel-running` cancels the ghost runs first |
| `daemoneye config check [--file F]` | Check a config file and print every problem with its key, line and column, plus the workspace check (agents, runbooks, the prompt); exit 1 on any error (no daemon required) |
| `daemoneye config show [KEY] [--defaults]` | The effective values, each marked `file` or `default`; secrets are masked |
| `daemoneye config explain KEY` | One key's documentation: type, default, whether a change applies on reload or waits for a restart, and the keys it depends on |
| `daemoneye config get KEY` | One effective value; a secret prints its source, never its value |
| `daemoneye config set KEY VALUE` / `config unset KEY` | Change `config.toml`, keeping its comments and order. The new file is checked first, and an error leaves it unchanged; then a running daemon reloads and its report is printed. `KEY[n]` sets one element of an array (`n` equal to the length appends one; for a `[[table]]` array the value is an inline table `{ key = value }`). A secret is set as `{ env = "NAME" }` or `{ file = "PATH" }`, never as a literal |
| `daemoneye config set-secret KEY [--move-literal]` | Store a secret for KEY in `etc/secrets/<key>` (mode 0600) and point KEY at that file. On a terminal the value is read with echo off; otherwise from stdin. `--move-literal` moves the literal KEY already holds in config.toml, so nothing is typed. A running daemon reloads; the value is never printed |
| `daemoneye config schema` | Print the JSON Schema every key is checked against |
| `daemoneye audit-prompts` | Audit installed prompt and knowledge memory files for stale path references; exits non-zero on findings, never writes |
| `daemoneye doctor` | One line per readiness check (config, api key, shell, daemon, sandbox, hosts, mcp, skills, tmux, sudo scripts, factory); exit 1 only on a FAIL; tmux is optional and never fails it; the mcp row warns on invalid entries, an enabled stdio command not on PATH or an http `bearer_token = { env = "NAME" }` whose variable is unset in the shell; the sudo-scripts row WARNs on an installed copy that is stale, orphaned or unreadable; the skills row WARNs on an installed skill that is invalid, locally modified, not ready on this host, or has an audit finding, and is never a FAIL |

Both `reindex` and `audit-prompts` run without a daemon. `reindex` is safe to run while one is up: the rebuild is a single transaction, so a concurrent search sees the old index or the new one, never a half-empty one.

### In-chat slash commands

| Command | Description |
|---|---|
| `/help [command]` | Show the in-app command list, or one command's usage and forms (aliases: `help`, `?`, `/?`) |
| `/exit` | Quit the chat session (aliases: `/quit`, `exit`, `quit`) |
| `/clear` | Reset the session (alias: `/new`) |
| `/refresh` | Resync host context |
| `/model` | List or switch the active model (alias: `/models`) |
| `/prompt` | List the roles (the active one marked `●`), or switch: `<name>` switches, `default` returns to the configured role, `show <name>` shows a role's text, `create <name>` / `edit <name>` open it in your `$VISUAL`/`$EDITOR`, `delete <name> [--yes]` removes it (without `--yes` only the plan is shown), `diff [name]` compares the on-disk copy with the built-in |
| `/approvals` | List every approval gate with its mode, where the mode came from, and the session's grants, then YOLO; `<gate> on\|ask\|off` overrides one gate for the session, `revoke <gate>` / `revoke all` (also `reset`) forgets grants and overrides, `yolo on\|off` turns YOLO on or off (alias: `/approval`) |
| `/limits` | Show active limits and live session counters |
| `/session` | `save`/`load`/`list`/`delete`/`rename` (alias: `/sessions`) |
| `/shells` | The live PTY shells the daemon runs: id, host, owner (`this session`, `user`, `ghost:…`), age and last command |
| `/hosts` | `local`, then each configured `[hosts.<name>]` with its ssh destination, ControlMaster state (`master:up`/`down`) and live-shell count |
| `/tail <id>` | A live, read-only view of one shell in the alternate screen, with follow mode, scrollback and search (alias: `/watch`) |
| `/logs` | Past shell recordings, newest first: `/logs [host] [--owner chat\|ghost\|adopted] [--since 2h]` |
| `/skills` | The installed skills: name, argument hint, description and tags (`user only`, `model only`, `not ready: …`, `invalid`); client-side, no daemon request |
| `/skill <name> [args]` | Run one skill for this turn: the user-invocation path, so `disable-model-invocation: true` skills work; the daemon refuses an unknown, invalid, not-user-invocable or disabled skill with no side effect |
| `/log <id>` | Open one recording by the log id `/logs` prints: `n`/`p` step through its commands, `space` replays it at its recorded speed |
| `/attach <id>` | Type into a live shell, full screen: every key goes to the shell except the chords in [Attached mode keys](#attached-mode-keys). A bare `/attach` opens the picker |
| `/agents` | Pick a live shell to attach to from a list in the chat viewport, ghost-owned shells first: `↑`/`↓` select, `Enter` attaches, `Esc` closes |
| `/shell [host]` | Open a shell you own, on the daemon host or a configured host, and attach to it, for example to type a password once before an agent needs the host. Agents see it in their shell list but can drive it only through an approval that is always asked |
| `/sandbox [profile] [agent]` | Open a shell you own inside a fresh sbx sandbox built from a `[sandbox.profile.<name>]`, optionally running an sbx built-in agent as the workload, and attach to it. A bare `/sandbox` lists the live sandbox shells and the configured profile names. No approval panel — you typed the command |
| `/runs` | Recent runs (chat turns and ghost runs) with their state |
| `/run <id>` | The last records of one run's turn log |
| `/stop <id>` | Ask a running run to stop (it ends at its next turn boundary) |
| `/factory [action] [args]` | Every factory project by what it needs, or one project's runs (`/factory [project]`); answer what a project waits for (`/factory answer <project> <word> [note]`, word `approve`/`reject`/`stop`); stop its run (`/factory stop <project>`); start one (`/factory start <project> <milestone>`); try each role's model with a small call, as a start does (`/factory check`). A run's id works for a project's name, and a path to a repository for `start` |

At a tool-approval prompt, typing a message instead of `Y`/`A`/`N` redirects the agent. Up/Down navigate the input; at the top or bottom edge they recall history.

### Chat keys

| Key | Effect |
|---|---|
| `Tab` | Complete the slash command under the cursor, or its argument: command names, models, prompts, skills, saved sessions, hosts, sandbox profiles, approval gates and live shell ids. Candidates that share a longer prefix grow the word to it; otherwise they are listed, dim, above the prompt in at most three lines |
| `ctrl+o` | Open the full-transcript viewer — works at the prompt and mid-turn while the agent is streaming |
| `Esc` / `Ctrl+C` | Once warns, twice aborts the in-flight turn (the daemon cancels the provider stream) |
| `Ctrl+C` at the prompt | Clear the input line; press twice within a second to quit |
| `Ctrl+D` on an empty line | Quit the chat session |
| `Ctrl+A` / `Ctrl+E` | Move to start / end of the current line |
| `Ctrl+U` / `Ctrl+K` | Kill to start / end of the current line |
| `Up` / `Down` | Move within the input; at the top or bottom edge, recall history |

### Transcript viewer keys

Active only while the alternate-screen viewer is open (`ctrl+o`).

| Key | Effect |
|---|---|
| `↑` / `↓` | Scroll one line |
| `PgUp` / `PgDn` | Scroll one page |
| `Home` / `End` | Jump to the top / bottom |
| `[` / `]` | Focus the previous / next block |
| `Enter` | Collapse or expand the focused block |
| `c` | Collapse every output block |
| `a` | Expand everything |
| `/` | Open incremental search |
| `n` / `N` | Next / previous match |
| `y` | Inside tmux: copy the focused block to a tmux buffer (and the system clipboard where supported) |
| Wheel | Scroll |
| Click | Focus and toggle the block under the cursor |
| `Esc` / `q` / `ctrl+o` | Close the viewer and restore the inline chat |

While the search prompt is open, typing edits the query, `Enter` commits it and `Esc` cancels it.

### Shell viewer keys

Active in `/tail` and `/log`, which share the alternate-screen shell viewer.

| Key | Effect |
|---|---|
| `↑` / `↓`, `PgUp` / `PgDn`, `Home` / `End` | Scroll; scrolling up in `/tail` pauses follow |
| `f` | `/tail`: follow the newest output again |
| `/`, then `n` / `N` | `/tail`: search, then the older / newer match |
| `n` / `p` | `/log`: put the next / previous recorded command at the top, with its exit code in the status line |
| `space` | `/log`: replay the recording at its recorded speed (pauses longer than 2 s replay as 2 s); `space` again pauses and resumes, any other key skips to the end |
| `Esc` / `q` / `Ctrl+C` / `ctrl+o` | Close the viewer |

### Attached mode keys

Active while attached (`/attach`, `/agents`, `/shell`). Every other key goes
to the shell.

| Key | Effect |
|---|---|
| `Ctrl+P` | Pause the running command — the shell and its foreground job stop together, so the rest of a loop or command line cannot run on; press again to resume. A ghost run that owns the shell waits at its next turn and is told how long it was paused. On the alternate screen (a full-screen program like `vim` or `claude`) it is sent to the program as a byte instead |
| `Ctrl+C` | Interrupt the foreground job, and cancel the run that owns the shell (it ends at its next turn boundary). On the alternate screen (a full-screen program) it is sent to the program as a byte instead |
| `Ctrl+]` (default; `[chat] attach_detach_key`) | Detach back to chat. Detaching while paused resumes the job first |
| `Ctrl+D` (only when `attach_detach_key = "ctrl-d"`) | Detach back to chat. Detaching while paused resumes the job first |
| `Ctrl+D` `Ctrl+D` (only when `attach_detach_key = "ctrl-d"`) | Send one `Ctrl+D` (EOF) to the shell |

`[chat] attach_detach_key` chooses the detach key: `ctrl-]` (default),
`ctrl-\`, `ctrl-^`, `ctrl-_` or `ctrl-d`. With `ctrl-d` a lone press detaches
and two presses send EOF (as in the table); with any other key one press
detaches at once, and `Ctrl+D` is an ordinary byte the shell receives.

What you type while attached is recorded in the shell's own log (scrubbed
at password prompts), and as a byte count, never the bytes, in
`events.jsonl`. The agent that owns the shell is told at its next turn that
you typed into it.

---

## AI tools

The model has **76 tools**. The 47 **core** tools are sent with every request; the 29 **deferred** tools are omitted by default and pulled in on demand with a single `load_tools` call — a context-budget optimisation independent of the policy gates that restrict tools at execution time. The `config` and sandbox tools are core (always available); the `load_tools` catalog says when to load each remaining group.

Tools marked **⚠** require explicit user approval before they execute.

### Core

| Tool | What it does |
|---|---|
| `run_terminal_command` **⚠** | Run a command in a PTY shell. `wait?` picks the mode: omitted or `true` waits and returns the captured output with the real exit code; `wait: false` returns immediately with the shell id, which you then follow with `watch_shell` or `read_shell` (the outcome arrives as a `[Background Task Completed]` message; a timeout at the one-hour background cap is interrupted with Ctrl-C and the completion message names the exit code — it never says a dead command may still be running). A background sudo must come first in the command: its password is asked for only right after the start, and one that needs it later gets none, which the completion message says. `shell?` targets a PTY shell (`"s3"` from `list_shells`, or `"new"` for one fresh shell; omitted, the command reuses this session's lowest-numbered open shell and another session's shell is refused). Directory, variables and sudo authorization carry over between commands; `set -e`, `-u`, `-x` and `pipefail` do not, and a command that could end the shell (`exit`, `exec`, `set -e`, `set -u`) runs in a subshell; `host?` runs it on a configured `[hosts.<name>]` host (omitted or `"local"` = the daemon host; a shell id on a different host is refused, never relocated; a configured host that is the daemon's own machine is refused); `timeout_secs?` bounds the wait (default 45 s, capped 3600) — in an interactive chat a command still running at the hand-off point (`[shells] handoff_secs`, 15 s, or `timeout_secs` when given) is handed off instead: the call returns `still running in sN` with a run id, the command keeps running, and its outcome arrives as a `[Background Task Completed]` message, while a program that switches to the full screen is handed off at once with its screen; without a chat (ghost runs, `ask`) a timed-out command is interrupted with Ctrl-C and recorded with its exit code; `interactive: true` launches a program that never exits — a TUI like `vim`, `top` or `claude`, or a REPL — by typing it in and returning the settled screen, with nothing waiting for the program (drive it with `send_input`, read it with `read_shell_screen`; `ssh`/`mosh` launch this way automatically) |
| `edit_file` **⚠** | Create, edit, delete, or copy a file; shows a coloured unified diff before approval. `host?` writes on a configured `[hosts.<name>]` host — omitted or `"local"` = the daemon host; the operation runs in a shell there after the same approval prompt; `sudo: true` edits a root-owned file on that host (`edit` only), with the password asked in the chat and no session approval. All of `~/.daemoneye/` is blocked — the daemon's own `etc/config.toml` changes go through `set_config` / `unset_config` (always available), not `edit_file` |
| `write_script` **⚠** | Create or update a script in `~/.daemoneye/scripts/` (written `chmod 700`) |
| `delete_script` **⚠** | Delete a script |
| `write_runbook` **⚠** | Create or update a runbook in `~/.daemoneye/runbooks/` |
| `delete_runbook` **⚠** | Delete a runbook |
| `write_kit` **⚠** | Create or replace an sbx kit in `~/.daemoneye/kits/`; sbx validates it before you are asked, and every write is asked |
| `delete_kit` **⚠** | Delete an sbx kit; always asked |
| `read_file` | Paginated file read with optional grep filter; masks sensitive data. Only regular files are read — a device, FIFO, socket or directory is refused, and a symlink is resolved to its target first so the check holds. Reads stream off the runtime under an 8 MiB byte cap, so a huge file costs memory bounded by the window, not the file; `offset` / `limit` still paginate inside the cap and the result says when the cap cut the count. The daemon's own `~/.daemoneye/etc/config.toml` is readable with its secrets masked; everything under the daemon's own `etc/prompts/` (the role prompts the `roles` group writes) is readable; other credential paths are refused outright: well-known private keys, `.env`, and `~/.ssh` — the guard compares canonical paths, so a symlink into a blocked file doesn't slip past it. `host?` reads on a configured `[hosts.<name>]` host through a shell there — omitted or `"local"` = the daemon host |
| `search_repository` | Search runbooks, scripts, skills, memory, or the event log |
| `get_shell_context` | The open PTY shells and which one commands land in by default, on demand |
| `list_shells` | List the PTY shells the daemon is running — id (`s3`), owner, age, flags (`dedicated` / `exited`), program status when a program in the shell reported one over OSC 7501 (shown before the screen-scraped foreground, masked), and what held the shell when last observed (`running <cmd>`, `running <cmd> (TUI)`, `paused <cmd>`); `scope` selects this session's shells (default) or all; exited shells are omitted |
| `read_shell` | Read a PTY shell's recorded output — the per-command log behind its asciicast recording, not the live screen. `since_command` starts at a command index, `filter` regex-selects lines, `lines` clamps the tail (default 200, max 2000); output is masked |
| `read_shell_screen` | Read a PTY shell's live screen as of the call — what a person at that terminal sees now, masked. The header names what holds the terminal (a shell prompt, a running command, a full-screen TUI), and a menu's selected row shows as `[SEL: …]`. `lines` tails the visible rows, `scrollback` adds rows that scrolled off the top, `pattern` regex-filters rows. The wait parameters make it block first: `wait_for` until the rendered screen shows a regex, `settle_ms` until the screen stops changing (the "Claude Code finished its turn" primitive; a screen that never settles — `top -d 0.2`, a clock, a spinner, anything redrawing faster than the settle window, while plain `top` redraws every 3 s and can settle between redraws — is a result, not an error), `timeout_secs` bounding either (default 30, cap 300). `background: true` (with `wait_for` or `settle_ms`) returns at once and runs the wait in the background; the result arrives later as a `[Background Watch Completed]` message and wakes an idle chat (see auto-turns). The screen is lossy; `read_shell` is the record |
| `find_in_shells` | One regex search across every in-scope shell's recorded output — answers "which shell has the error?" in a single call. Reports shell id, 1-indexed line number and the ±1 context; capped at 50 matches across all shells, last 2000 lines per shell; unreadable shells are skipped and named. `scope` selects this session's shells (default) or all |
| `open_shell` | Start a new PTY shell and return its id — on the daemon host by default, or on a configured host with `host`. `rows` / `cols` size its terminal for the program you are about to run (defaults from `[shells]`, clamped to rows 10–200 and cols 40–500); the result names the size it actually opened at. With `sandbox` it opens in a fresh sandbox built from the named profile after asking the user, optionally running an sbx built-in `agent` as its workload. Commands keep running in this session's lowest-numbered open shell by default — pass `shell` to `run_terminal_command` to target the new one, or `shell: "new"` for one command's fresh shell. Readable via `read_shell` / `find_in_shells`, ended via `close_shell` |
| `close_shell` | End this session's PTY shell by id — the id from `list_shells`. Hangs the shell up (ending any command running in it) and reports whether the shell's host actually went away; another session's or a ghost job's shell is refused, but an adopted shell (no owner after a restart) may be closed by any chat session |
| `watch_shell` | Block on a live PTY shell's new output — the `.cast` recording, read as it is written. With `pattern` (regex) it waits until a line of output written *after the call* matches and returns that line with context; without one it waits until the shell's running command finishes, and reports nothing-running, paused, exited, gone or timeout distinctly. It also returns as soon as a program in the shell reports `blocked` / `done` / `error` over OSC 7501 (a state it already held when the watch started does not end it). `timeout_secs` optional (default 300, capped 3600). `background: true` returns at once and runs the watch in the background; the result arrives later as a `[Background Watch Completed]` message and wakes an idle chat (see auto-turns). Ghost shells cannot use it. For what a shell already recorded, use `read_shell` / `find_in_shells` |
| `send_input` **⚠** | Type text, press named keys (`keys: ["Escape"]`, `["C-c"]`, `["BTab"]`), or send a multi-line text as one bracketed paste into a live PTY shell by id — answer a program's stdin prompt or drive an interactive process. The approval panel names what the shell is doing, including the honest hazard that a shell at its prompt will run the text as a command. There is no exit code, no wait and no output: read the effect with `read_shell` / `read_shell_screen` / `watch_shell`. Every byte lands in the shell's cast log as an `"i"` event, which no read tool surfaces. A ghost shell may not use it unless its agent `ToolPolicy` explicitly allows it |
| `run_sandbox` **⚠** | Run one command now in a fresh sandbox built from a named profile (`profile` — a `[sandbox.profile.<name>]` key, or `"default"`), and return the run's report: the exit code, the hosts sbx blocked, missing commands and paths, and the command's output. The user is asked every time — never covered by a session grant, and a grant for the profile's shell does not cover it. Nothing persists: the sandbox is removed when the command ends. `timeout_secs?` bounds the run (default 120, capped 3600). Refused to Ghost Shells |
| `add_memory` | Store a persistent memory entry |
| `read_memory` | Read a memory entry by key and category |
| `update_memory` | Update individual fields of a memory entry in place |
| `list_memories` | List memory keys, optionally filtered by category |
| `recall_context` | Retrieve archived turns from this session by query, turn range, or both |
| `schedule_command` **⚠** | Schedule a one-shot, interval, or cron job — command, script, or ghost shell |
| `list_schedules` | List scheduled jobs with status and next fire time |
| `cancel_schedule` **⚠** | Cancel a scheduled job |
| `update_schedule` **⚠** | Change an existing scheduled script job's sandbox (`inherit` / `host` / a profile name) and nothing else — the schedule, action and history stay |
| `delete_schedule` **⚠** | Permanently delete a scheduled job |
| `spawn_ghost_shell` **⚠** | Delegate a task to an autonomous background Ghost Shell; approval-gated from chat; `host?` runs the specialist on a configured host or "local", fenced by both the runbook's and your own `hosts:` lists |
| `await_agent_result` | Wait for a spawned agent ghost shell and return its result |
| `load_tools` | Pull a deferred tool group into the active tool set |
| `activate_skill` | Load an installed Agent Skill's instructions into the conversation: the substituted body ($ARGUMENTS, $N, named arguments; inline and fenced `` !`cmd` `` commands are never run — they return as `[not run: …]`), the skill's directory, its readiness on this host (never a refusal), the daemon-host note, and a `<skill_resources>` list of the skill's other files. Skills live in `~/.daemoneye/skills/<name>/`. Activating the same skill twice in one session returns a short already-active note. Refusals (no side effect): skills disabled (`[skills] enabled = false`), a ghost, an unknown name (with the installed ones listed), an invalid skill, and `disable-model-invocation: true`. Masked |
| `find_config_keys` | Find config keys by what they do: the query's words matched against every key's dotted path and description (the generated reference's rows), up to 20, best first, as `path — type — summary` |
| `explain_config_key` | One key's type, default, reload class, dependencies and documentation (`config explain`), then the value the daemon runs with secrets masked, or `not set`; while a restart is pending, config.toml's value too |
| `set_config` **⚠** | Set one key in `config.toml` through the M46 edit core (comments and order kept): a candidate with an `Error`, an unknown key or a literal secret is refused with no prompt; otherwise the file-edit panel with the masked diff and `always_asked`, the atomic write, then the reload, whose report the result carries. Refused to ghosts |
| `set_config_secret` **⚠** | Set a secret key (`secret_paths()`: a model's `api_key`, `webhook.secret`, an MCP server's `bearer_token` / header) without the value reaching the model: a non-secret key or a ghost is refused; the `{ file = "~/.daemoneye/etc/secrets/<key>" }` reference is planned through the edit core (its not-yet-written file allowed), the file-edit panel is always asked unless the key already names that file (a rotation), then the value is asked with `CredentialPrompt` (empty = cancelled) — or, with `move_literal: true`, taken from the literal the key already holds, with no value prompt (a key holding no literal is refused before any prompt) — written `0600` (directory `0700`), the config re-planned strictly and written, and reloaded. The value is never in a result, frame, log or event |
| `unset_config` **⚠** | Remove one key, table or array element from `config.toml` the same way as `set_config`. Refused to ghosts |
| `restart_daemon` **⚠** | Restart the daemon to apply the keys `set_config` reported as waiting for a restart. The user is always asked (yes/no, never session-approved); the panel names the waiting keys and any ghost runs `cancel_running: true` would cancel. On approval the intent is recorded and the restart begins after this answer — the chat reconnects by itself. A config error or a ghost run in flight (without `cancel_running`) is refused before the prompt. Refused to ghosts |
| `inspect_sandbox` | Report what a sandbox shell's live sandbox looks like from sbx's side: state, uptime, agent, size (cpus / memory), kits, effective working directory, sessions, and the ports published out of it (host ip:port -> sandbox port/protocol, from `sbx port ls`). `shell` is a sandbox shell id ("s3") this session owns — one opened with `open_shell`'s `sandbox` argument; another session's shell, a host shell, an exited or unknown id, and a Ghost Shell's call are refused. Read-only, no approval; output is masked |
| `list_sandboxes` | List the sandboxes this daemon created, sorted by name: one line each with its kind read from the name prefix (`ghost`, `chat`, `shell`, `kept shell` for `de-shell-keep-*`, `run`, `fit`, `cloud`), sbx's status word, and the live shells in it by id (`shells: s3, s5`) or `no shells`. A local `sbx ls --json` entry is listed only when it passes `is_daemon_sandbox` — a sandbox made outside DaemonEye never appears; a cloud name in this daemon's ledger is listed with its status from `sbx --cloud ls --json`, or as `gone` when the listing no longer shows it. With the sandbox off, a failed preflight (`sandbox unavailable: <reason>`) or nothing to list, a plain sentence answers. Refused to ghosts. Read-only, no approval; output is masked |
| `stop_sandbox` **⚠** | Stop one of the sandboxes this daemon created (see `list_sandboxes`): every live shell in it ends — the panel names them — and the sandbox and its tracking stay, so sbx starts it again on its next exec. The user is asked every time — never covered by a session grant. Refused to Ghost Shells and to a sandbox this daemon did not create; a sandbox belonging to a run in flight is refused (the run removes it when it ends) |
| `remove_sandbox` **⚠** | Remove one of the sandboxes this daemon created (see `list_sandboxes`) and delete its files for good: every live shell in it ends — the panel names them — the created set forgets the name, a removed cloud name is forgotten from the ledger, and a removed sandbox cannot be started again. The user is asked every time — never covered by a session grant. Refused to Ghost Shells and to a sandbox this daemon did not create; a sandbox belonging to a run in flight is refused |
| `publish_port` **⚠** | Publish a port out of a sandbox shell's live sandbox so the user can reach it from this machine (127.0.0.1 only). `spec` is `[[127.0.0.1:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL]` in sbx's syntax; with no host port sbx allocates one. The user is asked every time — never covered by a session grant. The result re-lists the sandbox's ports. Refused to ghosts and to a shell that is not a sandbox shell this session owns. IPC: `SandboxShellPrompt` (with `action`) / `SandboxShellResponse` |
| `unpublish_port` **⚠** | Take a published port away again from a sandbox shell's live sandbox. `spec` names the port as it was published. The user is asked every time — never covered by a session grant. The result re-lists the sandbox's ports. Refused to ghosts and to a shell that is not a sandbox shell this session owns. IPC: `SandboxShellPrompt` (with `action`) / `SandboxShellResponse` |
| `save_template` **⚠** | Save a sandbox shell's live sandbox as an sbx template so a profile can build from it with `template = "<tag>"`. The sandbox is stopped first — every shell running in it ends, which the panel names — then `sbx template save` snapshots its image; the result names the saved image and its size. `tag` is an image tag, such as my-env:v1; saving the same tag again overwrites it. The user is asked every time — never covered by a session grant. Refused to ghosts and to a shell that is not a sandbox shell this session owns. IPC: `SandboxShellPrompt` (with `action`) / `SandboxShellResponse` |

### Deferred

| Group | Tools |
|---|---|
| `agents` | `create_agent` **⚠**, `read_agent`, `list_agents`, `delete_agent` **⚠** |
| `runbooks` | `read_runbook`, `list_runbooks` |
| `kits` | `read_kit`, `list_kits` |
| `scripts` | `read_script`, `list_scripts` |
| `memory` | `delete_memory` |
| `runs` | `run_log_tail`, `run_log_search`, `get_turn` |
| `history` | `list_shell_logs`, `read_shell_log` |
| `skills` | `list_skills`, `install_skill` **⚠**, `update_skill` **⚠**, `remove_skill` **⚠**, `write_skill` **⚠** |
| `fit` | `trial_sandbox` **⚠**, `apply_sandbox_fit` **⚠** |
| `roles` | `list_roles`, `write_role` **⚠**, `delete_role` **⚠** |
| `factory` | `factory_status`, `factory_setup` **⚠**, `factory_start` **⚠** |

* `run_log_tail` reads the last N records of one run's turn log (`~/.daemoneye/var/log/runs/<run_id>.jsonl`); limit clamped inside the reader at 200, default 50 — the header says when a request was clamped.
* `run_log_search` searches one run's turn log for records containing a substring, case-insensitively, under the same clamp.
* `get_turn` reads every record one turn logged — the one uncapped escape hatch, since the caller has already narrowed to a single turn.
* `list_shell_logs` lists the PTY shell recordings in `~/.daemoneye/var/log/shells/`, newest first — live and finished sessions alike. Each row carries the **log id** (`s3-1788470000`, shell id plus start timestamp), its age, its command count and the first command as a hint. Recordings without a readable command index are listed with `commands: unknown`, never 0. `since` (unix timestamp) keeps the recordings at or after it; `limit` defaults to 50, capped at 500, and the result says when a request was clamped.
* `read_shell_log` reads one recording by its **log id** — the id `list_shell_logs` prints. A bare shell id (`"s3"`) is refused, because ids are reused across daemon restarts and picking the newest match would read the wrong session. `command_index` reads one command (its exit code is in the header; an index past the highest recorded is an error naming the highest), `filter` is a regex (invalid = error) and `lines` clamps the tail (default 200, max 2000). Output is masked.

---

## Installation details

### `daemoneye setup`

Run it once after building. It initialises the full `~/.daemoneye/` tree, copies the binary to a stable location, writes a systemd user service file, and prints an optional tmux key binding for summoning a chat (see [Inside tmux](#-inside-tmux-optional)).

| Flag | Effect |
|---|---|
| `--overwrite-bin` | Copy the current binary to `~/.daemoneye/bin/daemoneye`, replacing the installed copy. |
| `--overwrite-memory` | Overwrite the built-in knowledge memory files in `~/.daemoneye/memory/knowledge/` with the versions bundled in the new binary. User-created memories are not affected. |
| `--overwrite-all` | Combines both, and also refreshes the built-in role files `~/.daemoneye/etc/prompts/{daemoneye,sre}.md`. Your `config.toml` is never overwritten. |

On first run all seeded files (binary, memories, prompt) are written automatically regardless of flags. Directories and files that already exist are never overwritten, so re-running `setup` after an upgrade is safe.

### Directory layout

`~/.daemoneye/` is the shared root for both the daemon process and the AI agent. Everything — configuration, scripts, runbooks, memory, agent profiles, logs — lives in one place. `setup` creates the core tree; paths marked *(on first use)* appear the first time something needs them:

```
~/.daemoneye/
  bin/
    daemoneye             ← copy of the running binary; the service file and bind-key point here
  etc/
    config.toml           ← main configuration (created once; your edits are preserved)
    prompts/
      daemoneye.md        ← built-in conductor role (recreated only if missing)
      sre.md              ← built-in SRE role (recreated only if missing)
  lib/                    ← shared SDK modules or Python helpers (on first use)
  agents/                 ← named agent profiles; architect/, reviewer/, factory-architect/, factory-reviewer/ and factory-executor/ are seeded once
    <name>/
      config.toml         ← AgentConfig: prompt, model, tool policy, memory namespace
      briefing.md         ← rolling summary of last invocation (generated by daemon, masked)
      mailbox/            ← agent-to-agent delegation results (<job_id>.json)
  memory/
    knowledge/            ← seven built-in guides, seeded once:
      agent-runtime-layout.md      ← agent runtime directory layout
      ghost-shell-guide.md         ← guide to ghost shell usage
      runbook-format.md            ← runbook markdown format reference
      runbook-ghost-template.md    ← ghost-enabled runbook template
      scheduling-guide.md          ← scheduler usage guide
      scripts-and-sudoers.md       ← scripts and sudoers setup guide
      webhook-setup.md             ← webhook integration guide
    session/              ← session-context memories (injected into every turn)
    incidents/            ← incident records (on first use)
  runbooks/               ← your procedure runbooks (Markdown + frontmatter)
  scripts/                ← your automation scripts (set chmod 700 on write)
  skills/                 ← installed Agent Skills (on first use)
    <name>/
      SKILL.md            ← frontmatter + instructions; scripts and references beside it
    .lock.json            ← each skill's source and content hash
  var/
    log/
      daemon.log          ← daemon process log (tailed by `daemoneye logs`)
      events.jsonl        ← legacy structured event log (read for history; never rotated or deleted)
      events/             ← (on first use)
        events-YYYYMMDD.jsonl  ← dated event segments (command history, AI turns, costs, lifecycle)
      sessions/
        <id>.jsonl        ← live working-set history for an ephemeral session
        <id>.archive.jsonl ← append-only archive of every message (source for recall_context)
        <id>.epochs.jsonl ← epoch + chapter records (compaction summaries and tallies)
        <id>.meta.json    ← session continuity state (turn counters, token calibration)
      panes/              ← legacy; swept at startup (nothing writes here now)
    run/
      daemoneye.sock      ← Unix domain socket (created when the daemon starts)
      schedules.json      ← scheduled job store
    sessions/             ← named session store, <name>/meta.toml + messages.jsonl (on first use)
    skills-quarantine/    ← where a skill install is fetched and checked before it lands (on first use)
    factory/              ← the factory (on first use)
      projects.json       ← the registered projects
      <run>/              ← one run: ledger.jsonl, and what each step was given and did
    index/
      memory.db           ← FTS5 full-text search index, namespaced (built on first index write)
```

### systemd user service

`daemoneye setup` writes `~/.config/systemd/user/daemoneye.service` — a user-scoped service that runs `~/.daemoneye/bin/daemoneye daemon --console` automatically on login. The `--console` flag is required for `Type=simple` systemd services: without it the daemon forks, the parent exits, and systemd loses track of the process.

The service needs no terminal and no tmux. Every command, whether from chat, a ghost, a scheduled job or webhook automation, runs in daemon-owned PTY shells. Alerts reach chat clients over IPC whenever one connects.

```sh
systemctl --user daemon-reload
systemctl --user enable --now daemoneye     # enable and start on login
systemctl --user status daemoneye           # check status
systemctl --user restart daemoneye          # restart after a config change
systemctl --user stop daemoneye
systemctl --user disable daemoneye          # disable autostart
```

View logs with `daemoneye logs` (tails `~/.daemoneye/var/log/daemon.log`) or through journald: `journalctl --user -u daemoneye -f`.

---

## Configuration

DaemonEye stores its configuration in `~/.daemoneye/etc/config.toml`, but you do not have to edit it.

- **Ask in chat.** "Use opus for ghosts", "add web01 as a host", "stop alerting me on info notices". DaemonEye finds the keys, explains the change and whether it applies now, and shows you the diff before it writes anything. Every config change is asked, and a session approval never covers one. When a setting needs a secret, such as an API key, DaemonEye asks for the value with echo off. The value goes to the daemon, never to the model, and is stored in `~/.daemoneye/etc/secrets/` (mode `0600`).
- **Or use `daemoneye config`** — `set`, `unset`, `get`, `show`, `explain` and `check` (see [CLI subcommands](#cli-subcommands)). The CLI and the AI share one edit path, so both check the new file before writing it and keep its comments and order.
- **How a change lands.** Most keys apply at once: the daemon reloads after every change, and `daemoneye reload` picks up a hand edit. A few wait for a restart: the webhook listener (`webhook.*` except `webhook.secret`, which a reload rotates) and the sandbox's `enabled` and `limits`. DaemonEye applies those with a self-restart you approve (`daemoneye restart`, or the AI's `restart_daemon`). The chat reconnects and says which keys were applied.
- **Every problem at once.** `daemoneye config check` lists every error and warning with its key, line and column. An error refuses daemon start and refuses a reload, which keeps the running config. A warning is logged and shown.
- **Secrets** (`models.<name>.api_key`, `webhook.secret`, an MCP server's `http.headers` and `http.bearer_token`) take `{ env = "NAME" }` (the daemon's environment), `{ file = "~/.daemoneye/etc/secrets/<name>" }` (read at load) or a literal, which is a warning when the file is readable by others. No command or log prints a secret's value.
- **The full reference.** Every key, its type, default and reload class is in [`assets/memory/knowledge/config-reference.md`](assets/memory/knowledge/config-reference.md), generated from the config types (the AI reads it too), and `daemoneye config explain KEY` prints one entry. The starter config's first line points at `~/.daemoneye/etc/config.schema.json`, so an editor with a TOML schema extension (Taplo: VS Code's Even Better TOML, Helix, Neovim) completes and checks keys as you type.

The sections below describe each table.

### Full example

```toml
# The default model — used unless the session has a /model override.
[models.default]
provider = "anthropic"
api_key  = "sk-ant-..."
model    = "claude-sonnet-4-6"

# Optional additional models selectable via /model <name> in chat,
# or referenced by name in runbook frontmatter (model: opus).
# [models.opus]
# provider = "anthropic"
# model    = "claude-opus-4-6"

# [models.local]
# provider = { ollama = { base_url = "http://gpu-box:11434/v1" } }
# model    = "llama3.2"
# context_window_tokens = 8192

# [models.gpt]
# provider = "openai"
# model    = "gpt-4o"

# [ai]
# role                = "daemoneye"  # a role in etc/prompts/ (without .md); built-ins: daemoneye (default), sre
# first_token_timeout = "10m"        # max wait for the first token (retried, bounded)
# stream_idle_timeout = "4m"         # max gap between chunks mid-stream (never retried)
# connect_timeout     = "30s"        # TCP/TLS connect budget; there is no total request timeout

# [context]
# environment = "personal"   # "personal" | "development" | "staging" | "production"

# [masking]
# extra_patterns = ["MYCO-[A-Z0-9]{32}", "sk_live_[A-Za-z0-9]{32}"]

# [approvals]
# commands       = "safe"  # read-only commands run unasked, the rest ask
# sudo           = "ask"   # every gate: "ask" | "allow" | "deny"
# scripts        = "ask"
# file_edits     = "ask"
# deletes        = "ask"
# yolo           = false   # true starts every chat in YOLO (the floor still asks)
# ghost_commands = false

# [ghost]
# max_ghost_turns = 20   # hard ceiling; individual runbooks may set lower
# max_concurrent_ghosts = 3  # 0 = unlimited

# [limits]
# per_tool_batch            = 100    # max consecutive calls of one non-approval tool per turn (0 = unlimited)
# total_tool_calls_per_turn = 0      # max total non-approval tool calls per turn (0 = unlimited)
# tool_result_chars         = 16000  # max chars fed back to the AI per tool result (0 = unlimited)
# max_turns                 = 0      # max AI turns per chat session (0 = unlimited; ghosts use max_ghost_turns)
# max_tool_calls_per_session = 0     # cumulative non-approval tool calls per session (0 = unlimited)
# turn_timeout              = "0s"   # wall-clock ceiling on one chat turn incl. tools (0s = no deadline)

# [limits.per_tool]
# read_file         = 200   # override per_tool_batch for this tool only (0 = unlimited for this tool)
# search_repository = 50

# [compaction]
# elide_at_pct     = 50     # elide oversized old tool results at this % of the context window
# compact_at_pct   = 60     # build an epoch and cut the working set at this %
# target_pct       = 40     # post-compaction working-set target
# emergency_pct    = 85     # synchronous, model-call-free backstop
# rollup_after     = 10     # fold the oldest 5 epochs into a chapter past this many uncovered
# extract_memories = false  # opt-in: extract durable facts to memory on each epoch build

# [digest]
# narrative_enabled = true  # spend a [models.digest] call on a natural-language epoch summary

# [events]
# retention = "90d"         # delete dated event segments older than this ("0s" = keep forever)

# [logging]
# log_max_size   = "5MiB"   # rotate daemon.log past this size (default 5 MiB)
# log_keep_count = 5        # rotated copies to keep

# [retention]
# pane_log_retention = "7d"     # delete var/log/panes/*.log older than this ("0s" = keep forever)
# mailbox_retention  = "7d"     # delete agents/*/mailbox/*.json older than this ("0s" = keep forever)

# [daemon]
# (no keys — daemon behaviour is configured in the other sections)

# [webhook]
# enabled = false
# port = 9393
# bind_addr = "127.0.0.1"   # set to "0.0.0.0" to expose on all interfaces
# secret = ""               # Bearer token; empty = no auth
# auto_analyze = true
# dedup_window = "5m"
```

### `[models.<name>]` sections

Each named model is a separate TOML table. `[models.default]` is required and used when no session-level override is active. Additional entries are selectable via the `/model <name>` slash command in chat, or by setting `model: <name>` in a runbook's frontmatter for ghost shell sessions.

| Key | Type | Default | Description |
|---|---|---|---|
| `provider` | string or table | `"anthropic"` | AI backend to use. A bare word (`"openai"`) or, for the OpenAI-compatible providers, a table carrying their options: `provider = { openai = { base_url = "https://proxy/v1" } }` (also `ollama` and `lmstudio`). See valid values below. |
| `api_key` | string | `""` | API key for the chosen provider. If empty, falls back to the provider's environment variable. Not required for `ollama` or `lmstudio`. |
| `model` | string | `"claude-sonnet-4-6"` | Model name passed to the provider API. |
| `context_window_tokens` | integer | *(model lookup)* | Override the context-window size in tokens. Set this for local models where the automatic lookup is inaccurate. |
| `max_tokens` | integer | `8192` | Maximum tokens the model may generate per response. Raise it for long-form answers or models whose reasoning tokens count against the output budget. |
| `reasoning_effort` | string | *(provider default)* | How much the model reasons before it answers: `"none"`, `"minimal"`, `"low"`, `"medium"`, `"high"`, `"xhigh"` or `"max"`. OpenAI-compatible providers take all seven; Anthropic has no `minimal`; Gemini has no `none` or `max` — a level the provider has no word for is refused when the config loads. |
| `input_cost_per_mtok` | float | *(built-in default)* | Override input cost in USD per million tokens. |
| `output_cost_per_mtok` | float | *(built-in default)* | Override output cost in USD per million tokens. |
| `cache_read_cost_per_mtok` | float | *(built-in default)* | Override cache-read cost in USD per million tokens. |
| `cache_write_cost_per_mtok` | float | *(built-in default)* | Override cache-write cost in USD per million tokens. |

#### Valid `provider` values

| Value | Provider | Default API endpoint | API key required |
|---|---|---|---|
| `"anthropic"` | Anthropic (Claude) | `https://api.anthropic.com/v1/messages` | Yes |
| `"openai"` | OpenAI (or any OpenAI-compatible API) | `https://api.openai.com/v1` | Yes |
| `"gemini"` | Google Gemini | `https://generativelanguage.googleapis.com/v1beta/` | Yes |
| `"ollama"` | Ollama (local, OpenAI-compatible) | `http://localhost:11434/v1` | No |
| `"lmstudio"` | LM Studio (local, OpenAI-compatible) | `http://localhost:1234/v1` | No |

For `ollama`, start the server with `ollama serve` and pull a model (`ollama pull llama3.2`).
For `lmstudio`, start the local server from the LM Studio app and load a model.

### `[ai]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `role` | string | `"daemoneye"` | Name of a role in `etc/prompts/` (without `.md`) or a built-in (`daemoneye`, `sre`); the role's text, then the built-in base, make the system prompt. A role with no text falls back to `daemoneye`. |
| `first_token_timeout` | duration | `"10m"` | Max wait for the **first** token of a response. Covers slow prefill on long prompts and cold local models. A stall here is retried a bounded number of times, because no output has reached you yet. |
| `stream_idle_timeout` | duration | `"4m"` | Max gap between chunks **once the stream has produced a token**. A stall here is never retried — tokens already reached you, and a re-issue would duplicate output. |
| `connect_timeout` | duration | `"30s"` | TCP/TLS connect budget. This is the **only** timeout on the shared HTTP client: there is deliberately no total request timeout, so a long generation is never killed for taking a long time. |

These are two-phase stream bounds, and the split matters: a generation may run
for as long as it likes provided tokens keep arriving. Only a genuine stall —
no first token within `first_token_timeout`, or no data for
`stream_idle_timeout` mid-stream — ends it, and the error names which of
the two happened.

### `[context]` section

Declares the operating environment so the AI calibrates caution, blast-radius assessment, and security posture. The value is injected into the system prompt.

| Key | Type | Default | Description |
|---|---|---|---|
| `environment` | string | `"personal"` | One of `"personal"`, `"development"`, `"staging"`, `"production"`. |

### `[masking]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `extra_patterns` | list of strings | `[]` | Additional regex patterns to redact before context is sent to the AI. Each match is replaced with `<REDACTED>`. Built-in patterns always run; these extend the set. |

```toml
[masking]
extra_patterns = [
  "MYCO-[A-Z0-9]{32}",       # internal API token format
  "sk_live_[A-Za-z0-9]{32}", # Stripe live secret key
]
```

### `[notifications]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `default_routes` | bool | `true` | Whether the built-in default routes stay on. Set to `false` to keep only the `[[notifications.route]]` tables you configure. |

> **Removed in 2.10.0:** `[notifications] on_alert` and `[webhook] severity_threshold`.
> A config file that still sets either fails to load with an error showing
> the equivalent routes. Webhook alerts route by default at `warning` and
> above. The old alert command becomes two `command` routes:
>
> ```toml
> [[notifications.route]]
> sink = "command"
> command = "notify-send '$DAEMONEYE_JOB' '$DAEMONEYE_MSG'"
> sources = ["scheduler", "watchdog"]
>
> [[notifications.route]]
> sink = "command"
> command = "notify-send '$DAEMONEYE_JOB' '$DAEMONEYE_MSG'"
> sources = ["webhook"]
> min_severity = "warning"
> ```

```toml
[notifications]
default_routes = true
```

#### `[[notifications.route]]`

Each `[[notifications.route]]` table routes notices to one sink behind a filter. Every route table carries:

| Key | Type | Default | Description |
|---|---|---|---|
| `sink` | string | *(required)* | Where matched notices go: `"history"` (append to every session's chat history), `"chat_notice"` (one-line overlay to every attached chat), `"command"` (run `command`) or `"analyze"` (feed the webhook alert to the runbook analysis that may start a ghost shell — webhook alerts only). |
| `command` | string | *(required for `sink = "command"`)* | The shell command to run, with the four `$DAEMONEYE_*` variables: `$DAEMONEYE_JOB` (notice name), `$DAEMONEYE_MSG` (message text), `$DAEMONEYE_SEVERITY` (severity) and `$DAEMONEYE_SOURCE` (source). Refused on a `history`, `chat_notice` or `analyze` route. |
| `min_severity` | string | *(any)* | Minimum severity, inclusive: `"debug"`, `"info"`, `"warning"`, `"error"`, `"critical"`. |
| `sources` | list | `[]` (any) | Any-of list of sources: `"webhook"`, `"scheduler"`, `"watchdog"`, `"ghost"`, `"background"`, `"shell"`, `"daemon"`, `"factory"`. |
| `names` | list | `[]` (any) | Any-of list of exact notice names (e.g. `"HighCPU"`). |
| `statuses` | list | `[]` (any) | Any-of list: `"firing"`, `"resolved"`, `"event"`. |

An empty list means "any". Configured routes **add to** the built-in defaults; `[notifications] default_routes = false` turns the defaults off and keeps only what you route. Routes are read per delivery, so `daemoneye reload` applies them.

```toml
[[notifications.route]]
sink = "command"
command = "notify-send 'DaemonEye' '$DAEMONEYE_MSG'"
sources = ["scheduler", "watchdog"]

[[notifications.route]]
sink = "history"
names = ["WatchdogHighLoad"]

# Analyse info alerts for one name the defaults ignore.
[[notifications.route]]
sink = "analyze"
min_severity = "info"
names = ["WatchdogHighLoad"]
```

#### Default routes

Every subsystem publishes notices: `webhook`, `scheduler`, `watchdog`, `ghost`, `background`, `shell`, `daemon` and `factory`. Severities, from lowest to highest, are `debug`, `info`, `warning`, `error` and `critical`. An external severity the daemon does not recognise becomes `debug`, which is below every default route.

| Sink | Default routes (a notice matching any one is routed) |
|---|---|
| `history` | webhook at `warning` or above; any ghost notice; any background notice; a factory run that parks |
| `chat_notice` | webhook at `warning` or above; any ghost, scheduler or watchdog notice; a factory run that parks |
| `analyze` | webhook alerts, firing or resolved, at `warning` or above |
| `command` | none: command routes exist only when you configure them |

The default analyze route runs the runbook analysis for webhook alerts at `warning` or above. `[notifications] default_routes = false` turns it off too, so ghost triggering stops unless you configure an `analyze` route of your own. A `shell` notice (a program in a terminal reporting `blocked`, `error` or `done`) matches no default route and reaches only the event log.

**The alert registry is not a route.** It records every webhook alert, firing or resolved, at every severity, whatever the routes say. On daemon start it is rebuilt from the last 6 hours of the event log.

**Every notice is logged first.** Each notice is written to the event log as an `event: "notice"` record before it is delivered. The catch-up brief and the away digest read these records, so they show what the routes delivered even when no chat was attached.

### `[approvals]` section

One key per approval gate, 26 in all. § **Collaborative Execution & Safety** lists every gate, its default, the floor and the order in which a call is decided; `daemoneye config explain approvals.<gate>` explains one. A change applies on `daemoneye reload`, with no restart. Session grants, `/approvals` overrides and YOLO live in the daemon for the session and are never written here.

| Key | Type | Default | Description |
|---|---|---|---|
| `commands` | mode | `"safe"` | `run_terminal_command` on the daemon host, not sudo. `"safe"` runs what the read-only classifier passes and asks the rest. In 2.22.0 every such command ran unasked. |
| `remote_commands` | mode | `"ask"` | The same on a configured `[hosts.*]` host; also takes `"safe"`. |
| every other gate (`sudo`, `file_edits`, `scripts`, `runbooks`, `agents`, `deletes`, `schedules`, …) | mode | `"ask"` | `"ask"`, `"allow"` or `"deny"`. A floor gate (`new_hosts`, `sandbox_escape`, `restart`) takes only `"ask"` or `"deny"`: `"allow"` refuses the config. |
| `yolo` | bool | `false` | Start every chat in YOLO. `doctor` warns while it is set. |
| `safe_commands.add` / `safe_commands.remove` | list | `[]` | Commands added to or removed from the classifier's built-in list; an entry in `remove` is never safe. |
| `ghost_commands` | bool | `false` | Let ghost shells run non-sudo commands without the script being listed in the runbook's `auto_approve_scripts`. OR-ed with the per-runbook `auto_approve_commands` frontmatter field. Ghosts are not on the gate. |

A legacy boolean still loads, with a warning naming the string to write: `true` reads as `"allow"` and `false` as `"ask"`.

### `[webhook]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `enabled` | bool | `false` | Start the HTTP webhook server on daemon startup. |
| `port` | integer | `9393` | TCP port to listen on. |
| `bind_addr` | string | `"127.0.0.1"` | IP address to bind the webhook listener. Set to `"0.0.0.0"` to expose on all interfaces — **only with `secret` set**: a non-loopback bind with an empty secret is refused and the daemon fails to start, because every webhook post can launch a ghost shell that runs arbitrary commands. |
| `secret` | string | `""` | Bearer token for authentication. Empty = no auth. |
| `auto_analyze` | bool | `true` | Run the runbook-based AI analysis for the alerts the `analyze` routes match (by default, webhook alerts at `warning` or above), when a matching runbook exists. `false` turns the analysis off whatever the routes say. |
| `dedup_window` | duration | `"5m"` | Suppress duplicate alerts with the same fingerprint within this window. |

> **Removed in 2.10.0:** `[webhook] severity_threshold`. A config file that
> still sets it fails to load with an error showing the equivalent
> `[[notifications.route]]` table. The webhook routes by default at
> `warning` and above.

The listener also enforces a per-IP rate limit of 30 requests per 60-second window (a compile-time constant, not configurable). A bind failure at startup is fatal — it is treated as a duplicate-instance signal, not a transient error.

Every alert the webhook accepts is recorded in the daemon's active-alert registry (keyed by fingerprint, entries expiring after 6 hours without a re-fire) at every severity — the registry is not gated by the routing defaults, which route webhook alerts at `warning` and above. A chat client receives the registry as an `AlertState` frame when it attaches, and `daemoneye top` and `daemoneye status` list it under NEEDS YOU. On daemon start the registry is rebuilt from the last 6 hours of the event log, so a restart does not forget an alert that is still firing.

#### Prometheus Alertmanager integration

```yaml
receivers:
  - name: daemoneye
    webhook_configs:
      - url: http://localhost:9393/webhook
        # If webhook.secret is set:
        # http_config:
        #   authorization:
        #     credentials: <your-secret>

route:
  receiver: daemoneye
```

### `[ghost]` section

Daemon-wide hard limits for autonomous Ghost Shells. These are ceilings — individual runbooks can set lower values but cannot exceed them.

| Key | Type | Default | Description |
|---|---|---|---|
| `max_ghost_turns` | integer | `20` | Hard upper limit on AI turns per ghost shell. A runbook's `max_ghost_turns` is clamped to this value. |
| `max_concurrent_ghosts` | integer | `3` | Maximum ghost shells running simultaneously. Set to `0` to disable the cap. A ghost releases its slot on every exit path — failure, cancel, turn-budget exhaustion — so a crashed ghost never wedges the cap. |

### `[limits]` section

Controls how many tool calls the AI can make per turn and per session, and how much output is fed back. All values default to the legacy hardcoded constants so existing configs are unaffected. Set any value to `0` to remove that limit entirely.

| Key | Type | Default | Description |
|---|---|---|---|
| `per_tool_batch` | integer | `100` | Maximum consecutive calls of a single non-approval tool within one AI turn. Approval-gated tools are always exempt. |
| `total_tool_calls_per_turn` | integer | `0` | Hard cap on all non-approval tool calls within one turn. `0` = unlimited. |
| `tool_result_chars` | integer | `16000` | Maximum characters of output fed back to the AI per tool result. Longer results are truncated. `0` = unlimited. |
| `max_turns` | integer | `0` | Maximum AI turns per interactive chat session. Ghost shells use `ghost.max_ghost_turns` instead. `0` = unlimited. |
| `max_tool_calls_per_session` | integer | `0` | Cumulative cap on non-approval tool calls across the entire session. `0` = unlimited. |
| `turn_timeout` | duration | `"0s"` | Wall-clock ceiling on a single chat turn, including tool execution. On expiry the turn aborts with a visible error naming the limit. `0s` = no deadline. Ghost shells use their own 300 s per-turn bound instead. |

Per-tool overrides via `[limits.per_tool]` let you raise or lower `per_tool_batch` for specific tools:

```toml
[limits.per_tool]
read_file         = 200   # allow more read_file calls than the global batch cap
search_repository = 25    # tighten search calls
```

Use `/limits` in the chat to inspect the active values and live session counters.
There is deliberately **no message-count cap** on session history. History length is governed entirely by token pressure — see `[compaction]` below.

### `[compaction]` section

Controls token-pressure-driven context management. All values are percentages of the active model's context window. See [Context Management](#-context-management) for how the ladder works.

| Key | Type | Default | Description |
|---|---|---|---|
| `elide_at_pct` | integer | `50` | Replace oversized *old* tool results with `[elided: …]` placeholders at this pressure. The full text stays in the session archive. |
| `compact_at_pct` | integer | `60` | Build an epoch record and cut the working set. Runs in the background, off the interactive path. |
| `target_pct` | integer | `40` | Post-compaction working-set target. Must be below `compact_at_pct` or hysteresis is lost — the daemon logs a `[compaction]` warning and falls back to a safe default if it isn't. |
| `emergency_pct` | integer | `85` | Synchronous compaction threshold. This path never makes a model call, so an interactive turn is never blocked on one. |
| `rollup_after` | integer | `10` | When uncovered epochs exceed this count, the oldest five are folded into one chapter record. |
| `extract_memories` | bool | `false` | Opt-in: ask the digest model to propose 0–3 durable facts per epoch and write them to persistent memory (category `knowledge`, `source: compaction`). |

### `[digest]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `narrative_enabled` | bool | `true` | Spend a `[models.digest]` call (falling back to `[models.default]`) on a natural-language summary of the compacted turns. Set `false` to keep only the structured tally. The emergency path ignores this and never calls a model. |

Define a cheap model for this work with a `[models.digest]` block — it is also used for session auto-naming:

```toml
[models.digest]
provider = "anthropic"
model    = "claude-haiku-4-5-20251001"
```

### `[events]` section

| Key | Type | Default | Description |
|---|---|---|---|
| `retention` | duration | `"90d"` | Delete dated event segments (`var/log/events/events-YYYYMMDD.jsonl`) older than this duration. `"0s"` = keep forever. The legacy `var/log/events.jsonl` is never deleted. |

### `[logging]` section

Rotation for `~/.daemoneye/var/log/daemon.log`. The live log was observed reaching 25.8 MB in about twelve weeks; the defaults bound total on-disk log usage to roughly 25 MB while keeping enough history to debug from.

| Key | Type | Default | Description |
|---|---|---|---|
| `log_max_size` | size | `"5MiB"` | Rotate `daemon.log` once it exceeds this size. Rotated files are `daemon.log.1` … `daemon.log.N`. |
| `log_keep_count` | integer | `5` | Number of rotated files to keep. |

### `[retention]` section

Periodic sweeps for the two artifact directories that otherwise grow without bound. Both are swept by the daemon; `0` disables the sweep for that class.

| Key | Type | Default | Description |
|---|---|---|---|
| `pane_log_retention` | duration | `"7d"` | Delete captured pane logs (`var/log/panes/*.log`, legacy logs from 1.x background jobs; 2.0 writes none) older than this duration. `"0s"` = keep forever. |
| `mailbox_retention` | duration | `"7d"` | Delete agent mailbox results (`agents/<name>/mailbox/*.json`) older than this duration. `"0s"` = keep forever. |

### `[shells]` section

Settings for the PTY-backed shell engine. All
values are checked at daemon startup; see the lifecycle table in
`src/config/lifecycle.rs` for the artifact rows these sweeps cover.

| Key | Type | Default | Description |
|---|---|---|---|
| `max_per_owner` | integer | `5` | Maximum concurrent shells one owner (a chat session, a ghost) may hold. `0` = unlimited. |
| `exited_retention` | duration | `"5m"` | How long an exited shell's registry record stays listed before it is reaped. `0s` = reap a dead shell on the pass after its host is first seen dead. The `.cast` log has a separate retention below. |
| `detach_close` | duration | `"1m"` | How long a chat session's shells survive after its last connection detaches; when the window passes with no re-attach, its non-dedicated shells are closed (a `dedicated` shell, a `/shell` shell and other sessions' shells are never touched). `0s` = never close on detach. |
| `idle_reap` | duration | `"1h"` | How long a shell's recording may sit silent (no bytes added to its `.cast`) before the maintenance tick's hourly pass closes it — when it is not a `/shell` shell, has no command in flight, its chat session (if any) is absent and a foreground probe still reads it at a prompt (so a silent long-running command is never killed). `0s` = never reap. |
| `log_retention` | duration | `"7d"` | How long to keep `var/log/shells/*.cast` (and their `.meta.json` sidecars). `0s` = keep forever. A shell still in the registry is never swept, however old its log. |
| `scrollback_lines` | integer | `5000` | Rows of scrollback the screen model retains per shell. |
| `rows` | integer | `40` | Rows of the PTY every shell spawns with. Clamped to `10..=200`, so `0` cannot open an unusable terminal. |
| `cols` | integer | `120` | Columns of the PTY every shell spawns with. Clamped to `40..=500`. |
| `handoff_secs` | integer | `15` | How long an interactive chat's foreground command runs before it is handed off — the call returns and the command keeps running, its result arriving as a `[Background Task Completed]` message. A call's own `timeout_secs` replaces it. `0` = never hand off (wait, then Ctrl-C). Live on reload. |

```toml
[shells]
max_per_owner        = 5
exited_retention = "5m"
detach_close     = "1m"
idle_reap        = "1h"
log_retention    = "7d"
scrollback_lines     = 5000
rows                 = 40
cols                 = 120
handoff_secs         = 15
```

### `[hosts.<name>]` sections

Named remote hosts the AI may run on. Each entry makes `host: "<name>"` valid on `run_terminal_command`, `read_file`, `edit_file`, `open_shell` and `spawn_ghost_shell`. The daemon host is implicit and never configured here; `local` is a reserved name. Names match `[A-Za-z0-9._-]`, 1–64 characters.

```toml
[hosts.pinky]
ssh = "pinky"          # any ssh(1) destination; ~/.ssh/config is honoured
```

| Key | Type | Default | Description |
|---|---|---|---|
| `ssh` | string | *(required)* | The `ssh` destination. An entry without it is a config error. |
| `tags` | list of strings | `[]` | Free-form labels for grouping; not interpreted by the daemon. |
| `sudo_scripts` | list of strings | `[]` | Scripts a Ghost Shell may run under sudo on this host (the remote-sudoers model), enforced when a runbook's `ssh_target` resolves here. An empty list restricts nothing. |
| `sandbox_profile` | string | *(none)* | Container profile for this host's commands. Parsed, **not yet enforced**. |

**How a remote host is reached.** A remote shell is a PTY on the daemon host running your own `ssh`, with your keys and agent; nothing is installed on the remote. The first connection opens a ControlMaster under `~/.daemoneye/var/run/ssh/` (kept for 10 minutes), and later shells to the same host reuse it without authenticating again. A password, key passphrase or remote `sudo` password is asked **in the chat** and never reaches a shell log: the answer is recorded as `[redacted]`. An unknown host key is refused; accept it once from your own terminal. Ghost Shells connect with `BatchMode=yes` and may only use hosts their runbook's `hosts:` list names. An entry whose `ssh` names the daemon's own machine (`pinky` on `pinky`, a loopback name) is warned about at daemon startup and its `host:` is refused by every tool before any prompt — omit `host` to run on the daemon host.

A host name that is **not** configured is still usable from chat (it is passed to `ssh` as-is), but its approval panel is classified as a **new host** and is never covered by a session approval.

### `[mcp.servers.<name>]` sections

MCP tool servers the daemon uses as a client: local ones started as a child process over `stdio`, and remote ones over Streamable HTTP. Each enabled server starts with the daemon and is supervised. A server that exits or drops its connection reconnects with backoff (1 s doubling to 30 s), and `daemoneye mcp list` shows each one's state and tools. `daemoneye reload` starts added servers, stops removed ones and restarts changed ones. When the daemon stops, it ends every server it started.

The name becomes part of every tool name, `mcp__<name>__<tool>`. Names are 1–32 characters of ASCII letters, digits, `-` and `_`, with no `__`. A server's tools are the deferred group `mcp:<name>`, pulled in with `load_tools` (see [On-Demand Tool Loading](#-on-demand-tool-loading)).

```toml
# A local server over stdio
[mcp.servers.files]
stdio        = { command = "npx",
                 args = ["-y", "@modelcontextprotocol/server-filesystem", "/home/me/work/myrepo"] }
roots        = ["/home/me/work/myrepo"]
auto_approve = ["read_text_file", "list_directory"]
timeout      = "5m"

# A remote server over Streamable HTTP
[mcp.servers.remote]
http            = { url = "https://mcp.example.com/mcp",
                    bearer_token = { env = "MCP_REMOTE_TOKEN" } }
```

| Key | Type | Default | Description |
|---|---|---|---|
| `stdio` | table | *(none — exactly one of `stdio` / `http`)* | A local server run as a child process: `command` (required; a bare name is looked up on `PATH`), `args` (`[]`), `env` (`{}`), `env_passthrough` (`[]`), `cwd` (absolute; default the daemon's). A stdio server starts with a cleared environment: `PATH`, `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL` and `TMPDIR`, then `env_passthrough`, then `env`. The daemon's API keys never reach a server unless you pass them. |
| `http` | table | *(none — exactly one of `stdio` / `http`)* | A remote server over Streamable HTTP: `url` (required, `http(s)://`), `headers` (`{}`; static, non-secret — `Authorization` and the protocol's own headers are refused by name), `bearer_token` (none; a secret — `{ env = "NAME" }`, `{ file = "PATH" }` or a literal, sent as `Authorization: Bearer …`). A header value is a secret too, in the same three forms. |
| `roots` | list of absolute paths | `[]` | The directories the server is told it may work in, answered through `roots/list`. |
| `enabled` | bool | `true` | `false` keeps the entry configured but never started. |
| `always_load` | bool | `false` | `true` sends the server's tools on every request instead of waiting for `load_tools`. |
| `auto_approve` | list of strings | `[]` | The server's own tool names (not the `mcp__…` names) that a chat calls without a prompt; `"*"` approves every tool. |
| `timeout` | duration, 1s–1h | `"2m"` | The per-call timeout. A call past it is cancelled on the server (`notifications/cancelled`), and the model is told it timed out. |

**Approval.** In a chat, every MCP call not in `auto_approve` shows a panel with the server, the tool, any hints the server declares about the tool (shown, never trusted) and the masked arguments. You can answer **Y**, **A** (approve this tool for the rest of the session), **N**, or type a message to redirect the model. `daemoneye ask --raw` denies the panel. A Ghost Shell never prompts: it sees and calls only the MCP tools its agent's tool policy names in an explicit `allow` list. A deny-only policy gives it none.

**Results.** A call's text is masked like every other tool's, cut to 256 KiB, and kept in the session history. Each call writes one `mcp_call` event with the server, the tool, the outcome and the elapsed time, never the arguments or the result. Cancelling a turn (`daemoneye stop`, or a ghost's cancel) cancels an MCP call in flight.

### `[factory]` section

The [software factory](#-software-factory). All of it is optional.

| Key | Type | Default | Description |
|---|---|---|---|
| `workspace_root` | string | `"~/src/daemoneye-factory"` | Where the runs' worktrees go: `<workspace_root>/<repo>/<run>`. |
| `max_concurrent_runs` | integer | `1` | How many runs work at once. Others wait. |
| `cost_cap_usd` | number | `5.0` | A run that has cost this much parks. Each approval raises its cap by the same amount. `0` means no cap. It counts only models whose `[models]` entry has a price. |
| `max_assists` | integer | `3` | How many times a phase may go back before the run parks. |
| `max_step_turns` | integer | `200` | Model turns one step of the architect or the reviewer may take. |
| `roles.architect` | string | `"factory-architect"` | The agent that plans, designs and takes over. |
| `roles.reviewer` | string | `"factory-reviewer"` | The agent that reviews. |
| `roles.executor` | string | `"factory-executor"` | The agent that writes the code. Its model is the one line in its `config.toml`. |
| `executor.max_turns` | integer | `1200` | Model turns the executor may take for a phase before the architect looks at it. |
| `executor.stall_replies` | integer | `100` | Replies in a row that change no file but the phase doc, until the executor is stopped and the architect looks at the phase. It is told at half of them. Replies that only run the checks do not count: 45 of those stop it too. `0` turns both off. |
| `executor.allow_host` | bool | `false` | With `[sandbox]` off, let the executor, and an architect who takes a phase over, run commands on this host as you. Nobody is asked before a command. Without it no run starts then. |
| `sandboxes.local_profile` | string | `"factory"` | The sandbox profile of local sandboxes. `factory` is built in: Rust, the package registries, 8 GiB, half of the host's CPUs (2 to 8). |
| `sandboxes.local` | integer | `2` | How many local sandboxes the runs may hold. `[sandbox] max_memory` can allow fewer: each `factory` one takes 8 GiB of it. |
| `sandboxes.cloud_profile` | string | *(none)* | The profile of cloud sandboxes, one with a `cloud` table. Required when `cloud` is above 0. |
| `sandboxes.cloud` | integer | `0` | How many cloud sandboxes the runs may hold. |
| `sandboxes.cache_max` | size | `"40GiB"` | The most disk space of each of a repository's three build caches (the checks', the executor's and the architect's). `"0B"` means none. |

```toml
[factory]
cost_cap_usd = 25.0

[factory.executor]
max_turns = 600
```

### `[skills]` section

How the model sees and uses the installed Agent Skills. The `daemoneye skill` commands work whatever `enabled` says.

| Key | Type | Default | Meaning |
|---|---|---|---|
| `enabled` | bool | `true` | Whether the model may use skills. When `false`, `activate_skill` and the `skills` group's tools refuse, and doctor's skills row reads `disabled`. |
| `catalog_bytes` | size | `"4KiB"` | The byte budget for the `## Available Skills` block in the chat prompt. Descriptions are shortened first, then skills are dropped with a `(+N more — list_skills)` line. |
| `max_download_bytes` | size | `"10MiB"` | The largest download `skill install` takes from an archive or `SKILL.md` URL. The streamed body is refused as soon as it passes this, whatever a `Content-Length` header claims. |

### `[daemon]` section

Daemon startup. It has no keys; daemon behaviour is configured in the other
sections. Use DaemonEye as a systemd user service so ghost shells, scheduled jobs, and webhook-triggered automation work without any `daemoneye chat` client connected.

`daemoneye chat` runs in place and never attaches to a tmux window.

### `[sessions]` section

Controls named session persistence — saving and resuming conversation history across daemon restarts.

| Key | Type | Default | Description |
|---|---|---|---|
| `auto_name_enabled` | bool | `true` | After `auto_name_turn_threshold` turns, prompt the user with an AI-suggested session name in the chat. |
| `auto_name_turn_threshold` | integer | `10` | Number of user turns before an auto-name suggestion is offered. |
| `load_recent_turns` | integer | `10` | Number of most-recent turns loaded when resuming a saved session with `/session load`. `0` loads the complete history (may exceed the context window). |
| `archive_retention` | duration | `"0s"` | Delete session archive files (`<id>.archive.jsonl`) whose mtime is older than this duration. `"0s"` = keep forever. Archives belonging to active sessions are never swept. |
| `log_retention` | duration | `"0s"` | Delete an inactive session's chat log (`<id>.jsonl`) and its resume state (`<id>.meta.json`) once the log is older than this duration. `"0s"` = keep forever. Archives and epoch files are never touched. |

**In-chat session commands:**

| Command | Description |
|---|---|
| `/session save <name> [description] [--force]` | Save the current conversation under `name` |
| `/session load <name> [--force]` | Resume a previously saved session (replaces current history) |
| `/session list` | List all saved sessions with turn counts and descriptions |
| `/session rename <old> <new>` | Rename a saved session |
| `/session delete <name>` | Delete a saved session |

Artifacts (runbooks, scripts, memories) created during a named session are tagged with `session_origin: "<name>"` in their frontmatter, so you can trace which session produced them. On first save, any artifacts created before the session was named are retroactively tagged.

### Environment variables

| Variable | Effect |
|---|---|
| `ANTHROPIC_API_KEY` | API key for the `anthropic` provider (used if `api_key` is not set in config). |
| `OPENAI_API_KEY` | API key for the `openai` provider (used if `api_key` is not set in config). |
| `GEMINI_API_KEY` | API key for the `gemini` provider (used if `api_key` is not set in config). |
| `OPENAI_API_BASE` | Override the base URL for the `openai` provider (fallback; prefer `provider = { openai = { base_url = "…" } }` in config). |

Any secret key can also name a variable of your own, as `{ env = "NAME" }`. The daemon reads its own environment, not the chat client's, and a self-restart keeps it.

---

## Ghost Shells & Autonomous Remediation

Ghost Shells are unattended AI agents that DaemonEye can spawn automatically in response to incoming webhook alerts. When triggered, a ghost shell investigates the alert and executes pre-approved remediation steps — all without a human present. The ghost itself runs headless inside the daemon. Its commands run in a PTY shell the ghost owns — in its sbx sandbox when one is enabled, otherwise on the daemon host or on a configured `[hosts]` entry its runbook's `ssh_target` names — reused for its later commands and closed when the ghost exits; the recording stays, for `/logs` and `/log`. An `ssh_target` that names no configured host is refused before the ghost starts, in every mode. Start, completion, and failure events appear in the next catch-up brief when you re-attach.

### How it works end-to-end

```
Alertmanager / Grafana / curl
        │
        ▼
POST /webhook  ──→  DaemonEye dedup + mask
        │
        ▼
Runbook lookup (alertname → kebab-case filename)
        │
        ▼
Watchdog AI analysis (reads runbook, emits GHOST_TRIGGER: YES|NO)
        │  YES + runbook has  enabled: true
        ▼
GhostManager::start_session()
  • Loads ghost_config from runbook frontmatter
  • Applies named agent profile if runbook specifies agent: <name>
  • Injects prior briefing state as [Previous Session Summary] context
  • Injects [Ghost Shell Started] into all active chat sessions
        │
        ▼
Ghost AI turn loop (up to max_ghost_turns)
  • Reads runbook + alert context as system prompt
  • Issues run_terminal_command (wait=false only)
  • Policy gate: non-sudo commands always allowed (OS permissions are the boundary);
    sudo commands must be in auto_approve_scripts + have a NOPASSWD sudoers rule;
    named agent tool policy enforced independently at IPC layer
  • Script dispatch: without ssh_target, bare/relative names resolve to
    ~/.daemoneye/scripts/<name> (+ sudo prefix if run_with_sudo: true);
    with ssh_target, scripts are hex-streamed to the remote interpreter's
    stdin by default (no remote disk write) — sudo cases only materialize
    the script to the sudoers-authorized path on the remote host
  • wait=false leaves a dedicated PTY shell — the run is followed with watch_shell
        │
        ▼
On clean exit: generate_and_save_briefing() writes masked summary to
  ~/.daemoneye/agents/<name>/briefing.md (if agent-scoped)
        │
        ▼
[Ghost Shell Completed — session log: ~/.daemoneye/var/log/sessions/ghost-<name>-<uuid>.jsonl]
or [Ghost Shell Failed — session log: ...]
published as a ghost notice → by default, every session's history + chat notice
  → appears in the catch-up brief
Use read_file(<path>) to review the full ghost conversation
```

### Step 1 — Write a remediation script

Place scripts in `~/.daemoneye/scripts/`. DaemonEye sets them `chmod 700`.

```bash
# Use the AI tool or write directly:
daemoneye ask "write a script called restart-nginx.sh that restarts nginx and \
  checks its status, then tails the last 20 lines of /var/log/nginx/error.log"
```

Or write it manually:

```bash
cat > ~/.daemoneye/scripts/restart-nginx.sh << 'EOF'
#!/usr/bin/env bash
set -euo pipefail

echo "=== Restarting nginx ==="
systemctl restart nginx
sleep 2
systemctl is-active --quiet nginx && echo "nginx: OK" || { echo "nginx: FAILED"; exit 1; }

echo "=== Recent error log ==="
tail -20 /var/log/nginx/error.log
EOF
chmod 700 ~/.daemoneye/scripts/restart-nginx.sh
```

### Step 2 — Configure sudo NOPASSWD (optional)

If the script needs elevated privileges (e.g., `systemctl restart nginx`), create a sudoers drop-in so it can run without a password prompt. Ghost sessions run unattended — interactive `sudo` password prompts will cause the command to fail.

```bash
daemoneye install-sudoers restart-nginx.sh
```

This copies the script to `/usr/local/libexec/daemoneye/<uid>/restart-nginx.sh`, owned `root:root` with mode `0755`, and writes `/etc/sudoers.d/daemoneye-restart-nginx_dsh`. The drop-in's name spells `.` as `_d` and `_` as `__`, because sudo's `@includedir` skips any file whose name contains a dot:

```sudoers
your-username ALL=(ALL) NOPASSWD: /usr/local/libexec/daemoneye/1000/restart-nginx.sh
```

A ghost's `sudo restart-nginx.sh` resolves to that root-owned copy, and the policy approves sudo only at that exact path.

> **Important:** The rule never names `~/.daemoneye/scripts/<name>`. You own that file, so a ghost able to write it could otherwise run anything as root. Editing the script changes nothing that runs as root until you **re-run `daemoneye install-sudoers <name>`**. Do not hand-write a rule for the `~/.daemoneye/scripts/` path: the ghost policy refuses sudo there. Drift is reported, never repaired: `daemoneye doctor` warns about a copy that no longer matches its script, `write_script` says so when it edits one, and a ghost's sudo call that runs a stale copy publishes a `Warning` notice. The stale copy still runs.

Verify the entry works before testing ghost shells:

```bash
sudo ~/.daemoneye/scripts/restart-nginx.sh
```

### Step 3 — Create a ghost-enabled runbook

Runbook filenames must match the Prometheus alertname converted to kebab-case:
`NginxDown` → `nginx-down`, `HighDiskUsage` → `high-disk-usage`.

```bash
daemoneye ask "write a runbook for the NginxDown alert"
# or write it directly with write_runbook
```

Full runbook example:

````markdown
---
tags: [nginx, web, production]
memories: [nginx-config-notes]
enabled: true
auto_approve_scripts: [restart-nginx.sh]
run_with_sudo: true
max_ghost_turns: 10
---
# Runbook: nginx-down

## Purpose
Automated first-responder for the NginxDown alert. Restarts nginx and
captures the error log for post-incident review.

## Alert Criteria
- Prometheus rule: `up{job="nginx"} == 0` for > 2 minutes
- Severity: critical

## Remediation Steps
1. **Investigate**: Check nginx process status and recent error log.
2. **Restart**: Run `restart-nginx.sh` to restart nginx and verify recovery.
3. **Escalation**: If restart fails, page the on-call engineer. Do not retry
   more than once — leave the window open for manual inspection.

## Notes
- If nginx fails to start, check for config syntax errors: `nginx -t`
- Common cause: stale PID file at `/var/run/nginx.pid`
````

#### Frontmatter fields reference

| Field | Type | Default | Description |
|---|---|---|---|
| `enabled` | bool | `false` | Allow DaemonEye to spawn an autonomous Ghost Shell for this alert. |
| `agent` | string | *(none)* | Named agent profile to use. The agent's prompt, model, tool policy, and memory namespace are applied at spawn time. |
| `auto_approve_scripts` | list | `[]` | Script names in `~/.daemoneye/scripts/` pre-approved for **sudo** execution. Non-sudo commands run freely without listing them. Bare names, relative paths (`./name.sh`), and commands with arguments are all resolved to the absolute path. |
| `run_with_sudo` | bool | `false` | Auto-prepend `sudo` when executing scripts listed in `auto_approve_scripts`. The ghost AI can then write `script.sh` instead of `sudo script.sh`. Does **not** grant permission to run arbitrary sudo commands — the `auto_approve_scripts` whitelist is always enforced. Each approved script still requires a NOPASSWD sudoers rule via `daemoneye install-sudoers`. |
| `max_ghost_turns` | integer | `0` | Per-runbook turn cap. Clamped to the daemon ceiling (`ghost.max_ghost_turns` in `config.toml`). `0` means use the daemon ceiling. |
| `model` | string | *(agent or default)* | Model key for this ghost shell. Beats the agent-level model if both are set. |
| `ssh_target` | string | *(none)* | SSH destination (e.g. `user@host` or `host`) for remote execution. When the value resolves to a configured `[hosts]` entry (see below), the ghost's commands run in a PTY shell **on that host** — the same substrate chat uses — opened with `-o BatchMode=yes` (key auth only: a host that asks for a password or presents an unknown key fails at once, with the prompt cancelled and named), reused for the ghost's later commands on that host, capped at 300 s per command, and closed when the ghost ends. A value that resolves to no configured host is refused — the ghost's commands do not run. Daemon-host scripts are **streamed** to the remote via hex-decode → interpreter stdin by default (no remote disk write); when `sudo` is required the script is materialized to its `~/.daemoneye/scripts/<name>` path on the remote (a NOPASSWD sudoers rule must cover that path). At ghost start the value is resolved against `[hosts]` in `config.toml`: a value naming a `[hosts.<name>]` key, or matching exactly one entry's `ssh` destination, resolves to that host (recorded as `ghost_ssh_target_resolved`), and that host's `sudo_scripts` — when non-empty — limits which scripts may run under sudo there; a value matching two or more destinations resolves to none. A non-empty `hosts:` list must grant the resolved host, or every command is refused. The AI is instructed not to SSH manually — omit this field for local-only execution. |
| `auto_approve_commands` | bool | `false` | Explicitly tell the ghost shell it may run non-sudo investigation commands freely. Non-sudo commands are always permitted by OS permissions regardless of this flag; setting it to `true` makes that explicit in the system prompt so the model does not withhold useful investigation commands. Can also be enabled daemon-wide via `[approvals] ghost_commands = true` in `config.toml`; the two sources are OR-ed together. |
| `allow_tui_input` | bool | `false` | Let the ghost type with `send_input` into a shell whose foreground is a running program (line mode or TUI) — answering an installer's questions, working through a TUI. Without it a ghost may type only into a shell at its prompt. It widens **where** a permitted ghost may type, never **whether**: the agent `ToolPolicy` must still explicitly allow `send_input` first. A paused, exited or unknown shell stays refused either way. |

### Step 4 — Enable the webhook and configure Alertmanager

Ask DaemonEye in chat to enable the webhook ("enable the webhook on 127.0.0.1:9393 with auto-analysis, and set its secret"), or set the keys yourself. Either way, `config.toml` ends up with:

```toml
[webhook]
enabled = true
port = 9393
bind_addr = "127.0.0.1"
secret = { file = "~/.daemoneye/etc/secrets/webhook.secret" }   # the Bearer token; absent = no auth on a loopback bind
auto_analyze = true
dedup_window = "5m"
```

In your Alertmanager config:

```yaml
receivers:
  - name: daemoneye
    webhook_configs:
      - url: http://localhost:9393/webhook
        http_config:
          authorization:
            credentials: change-me   # matches webhook.secret

route:
  receiver: daemoneye
  group_by: [alertname]
  group_wait: 10s
  group_interval: 5m
  repeat_interval: 1h
```

The listener keys wait for a restart. In chat, DaemonEye offers the restart and asks before it does it. From a shell:

```bash
daemoneye restart
```

### Step 5 — Test end-to-end

Simulate an alert with curl to verify the full pipeline before a real incident:

```bash
curl -s -X POST http://localhost:9393/webhook \
  -H "Authorization: Bearer change-me" \
  -H "Content-Type: application/json" \
  -d '{
    "version": "4",
    "status": "firing",
    "alerts": [{
      "status": "firing",
      "labels": {
        "alertname": "NginxDown",
        "severity": "critical",
        "instance": "localhost:9113"
      },
      "annotations": {
        "summary": "nginx is down on localhost"
      },
      "fingerprint": "test-001"
    }]
  }'
```

Watch the ghost shell in real time from `daemoneye chat`: `/agents` lists the
live agent shells (ghosts first); `Enter` attaches, `Ctrl+P` pauses and
resumes, `Ctrl+D` detaches. `/tail <id>` follows a shell read-only.

```bash
# Or just watch daemon.log
daemoneye logs
```

Check the event log for the full audit trail:

```bash
grep "ghost\|webhook_analysis\|command_approval\|ai_cost" ~/.daemoneye/var/log/events.jsonl | tail -30
```

### Monitoring active ghost shells

`daemoneye top` shows each running ghost in WORKING (its shell, led by where it runs) and a failed one in NEEDS YOU; the header counts the active ghosts. `daemoneye status` counts them under NOW, and `daemoneye status --all` adds the lifetime ghost counters (launched, completed, failed) and today's cost by agent.

List the ghost shells currently open with `/shells` in `daemoneye chat`
(owner `ghost:…`).

### Security considerations

- **Non-sudo commands run as you.** The ghost runs as the same OS user as the daemon. Any command that doesn't require `sudo` runs within your existing file permissions — no additional policy needed.
- **Sudo requires two explicit approvals.** To allow a sudo command: (1) list the script in `auto_approve_scripts`, and (2) run `daemoneye install-sudoers <script>` to install its root-owned copy and the NOPASSWD rule for that copy. Both must be present, and the install must be re-run after each edit to the script. Any other sudo command is automatically denied, and so is any command whose command word cannot be resolved (`$CMD id`, `sh -c "$X"`) — the elevation check fails closed.
- **Named agent tool policy is a second gate.** If a runbook specifies an agent, both `GhostPolicy` (sudo gating) and `ToolPolicy` (tool allowlist/denylist) must pass independently. An agent cannot expand the tool set beyond `GhostPolicy` allows.
- **Scope sudoers entries tightly.** `daemoneye install-sudoers` pins the exact absolute path of a root-owned copy (`/usr/local/libexec/daemoneye/<uid>/<name>`) in `/etc/sudoers.d/`. Never manually add `ALL` as the command, allow path wildcards, or grant a path you can write.
- **Only list scripts you control.** `auto_approve_scripts` matches filenames in `~/.daemoneye/scripts/`. Scripts outside that directory are never auto-approved regardless of path.
- **`enabled: true` is opt-in per runbook.** Alerts without a matching runbook, or runbooks without `enabled: true`, never trigger a ghost shell.
- **Turn budget limits blast radius.** The daemon enforces a hard ceiling via `ghost.max_ghost_turns` in `config.toml` (default 20). Individual runbooks may set a *lower* limit with `max_ghost_turns` in their frontmatter, but can never exceed the daemon ceiling.
- **Coordinator depth capped at 2.** A coordinator ghost can spawn specialist sub-agents; specialists cannot spawn further agents. The daemon enforces this at the IPC layer.
- **All actions are logged.** Every command approval, execution, result, and AI cost is recorded in `events.jsonl` for post-incident audit.

---

## Security

### Trust model & full hardening details

[`docs/security.md`](docs/security.md) is the canonical reference for the
threat model and every guard: SO_PEERCRED IPC authentication (only your own
processes can drive the daemon), the `~/.daemoneye/` filesystem lockdown
(`0700` dirs / `0600` files, covering API keys, transcripts, and logs),
webhook fail-closed startup, per-IP webhook rate limiting, strict
`GHOST_TRIGGER: YES` parsing, temp-file hardening, and shell-string hygiene.
It also spells out which protections are *not* boundaries — the approval gate,
path guards, and masking all assume your own account is trusted.

### Sensitive-data redaction

Before sending terminal context to an AI provider, DaemonEye applies a regex-based filter that masks:

- AWS access key IDs (`AKIA…`) and AWS secret access keys in env or `.aws/credentials` form
- PEM private key blocks (RSA, EC, OpenSSH, etc.)
- GCP service-account JSON `"private_key"` fields
- JWT bearer tokens (three base64url segments)
- GitHub personal access tokens — classic (`ghp_`, `gho_`, `ghu_`, `ghs_`, `ghr_`) and fine-grained (`github_pat_`)
- Model-provider API keys standing alone — OpenAI (`sk-…`, `sk-proj-…`), Anthropic (`sk-ant-…`), Google (`AIza…`)
- Database / broker connection URLs with embedded credentials (`postgresql://`, `mysql://`, `mongodb+srv://`, `redis://`, `amqp://`, etc.)
- SSH public keys in `authorized_keys`, `*.pub` and `known_hosts` form (`ssh-ed25519 AAAA…`), and `HostName` / `IdentityFile` directives in SSH config
- Password, token, secret, and API key assignments (`password=…`, `api_key: …`, etc.)
- URL query-param secrets (`?token=…`, `&password=…`)
- Credit card numbers (16-digit grouped format)
- US Social Security Numbers

Masked values are replaced with placeholder tokens (`<REDACTED>`, `<JWT>`, `<DB_URL>`, `<GITHUB_TOKEN>`, etc.). Review the context shown in the chat before submitting if you handle highly sensitive data.

Add organisation-specific patterns to `extra_patterns` in `[masking]`. Built-in patterns always run — user patterns extend the set, never replace it. Redaction counts by type are tracked across the daemon's lifetime and displayed under **Redactions** in `daemoneye status`, giving a continuous audit view of what categories have been filtered. All built-in types are always shown (including those with a zero count), and hits from user-configured `extra_patterns` are tallied separately as `"User Defined"`.

The same filter runs on webhook alert payloads before they enter the conversation, and on ghost briefings before `briefing.md` is written to disk — so a model cannot launder a secret through a briefing file. Secrets also stay out of the transport layer: request URLs, provider error text and log lines are scrubbed before they are stored or displayed, and a scrubbed transport error keeps its cause so the failure is still diagnosable.

### Sudo passwords

When a command (foreground or background) requires `sudo`, the daemon first checks whether credentials are already cached (`sudo -n true`). If cached, the command runs without any interruption. If not cached, the chat interface prompts for your password with terminal echo disabled — you always type it in the chat, never into a shell, eliminating the risk of keystrokes landing in the wrong window. The prompt reads keys rather than raw bytes, so a pasted password is submitted as one value and the entered text is returned whole — an earlier version could read a paste as a burst of keystrokes and return an empty password.

Up to 3 attempts are permitted. A wrong password is detected from the shell output ("Sorry, try again.") and you are re-prompted automatically. If all attempts fail or you cancel, the AI receives a structured error describing what happened and suggesting `daemoneye install-sudoers` where appropriate.

The password is never written to disk, stored in a log file, or transmitted to the AI. The in-memory credential is held in a `zeroize::Zeroizing<String>` that overwrites the allocation on drop.

### `sudoers.d` integration

`daemoneye install-sudoers <script>` copies the approved script to a root-owned `/usr/local/libexec/daemoneye/<uid>/<name>` (`root:root`, `0755`) and writes a NOPASSWD drop-in to `/etc/sudoers.d/daemoneye-<name>` (`.` spelled `_d`, `_` spelled `__`, since `@includedir` skips dotted names) that pins that copy's exact path — no wildcards, no `ALL`, and never the user-writable original. The ghost policy approves sudo only at that exact path. Re-run the command after editing the script; until then root keeps running the copy taken at install time. Privilege escalation requires both an `auto_approve_scripts` entry in the runbook and a matching sudoers rule; either alone is insufficient.

### Agent config protection

Agent configs cannot be written by AI tools without user approval (the same gate as `edit_file`). An agent cannot modify its own config or another agent's config.

---

## Command audit log

Every command the AI proposes — whether approved, denied, or timed out — is recorded as a JSON object in a dated segment under `~/.daemoneye/var/log/events/` (`events-YYYYMMDD.jsonl`, UTC). AI cost records are written to the same segment after each completed turn:

```
{"cmd":"ps aux --sort=-%mem","event":"command","exit":0,"mode":"shell","out":"USER PID ...","pane":"s0","session":"abc123","shell":"s0","status":"approved","ts":"2026-05-16T10:22:58Z","wait":true,"pid":41237}
{"cmd":"sudo rm -rf /tmp/old","event":"command","mode":"foreground","out":"","pane":"","session":"abc123","shell":null,"status":"denied","ts":"2026-05-16T10:22:59Z","wait":true,"pid":41237}
{"event":"ai_cost","ts":"2026-05-16T10:23:01Z","agent_name":"chat","provider":"anthropic","cost":{"total_cost_usd":0.0847},...}
```

`wait` is `true` for a waited command and `false` for a `wait: false` one. `shell` is the PTY shell id for a run and `null` for an approval decision, which ran nothing. `exit` is the command's real exit code, present only on a run. `mode` and `pane` are kept for existing readers; new readers should use `wait` and `shell`. `status` is `approved` / `denied` / `timeout` / `refused`, or a path-specific failure. `out` is the first 200 characters of output.

Segments older than `[events] retention` (default "90d") are swept automatically by the daemon. A pre-rotation `var/log/events.jsonl` is still read by every consumer (`daemoneye costs`, `daemoneye status`, `search_repository`, epoch tallies) and is never rotated or deleted — date-ranged reads span the legacy file and the segments transparently.

---

## Architecture & contributing

The design documentation lives alongside the code and is kept current by tests:

| Document | Contents |
|---|---|
| [`docs/architecture.md`](docs/architecture.md) | System layers, major data flows, non-goals, milestone roadmap |
| [`CLAUDE.md`](CLAUDE.md) | Module-by-module map, key invariants, the add-a-tool checklist |
| [`docs/dev/STANDARDS.md`](docs/dev/STANDARDS.md) | Engineering Definition of Done |
| [`docs/dev/WORKFLOW.md`](docs/dev/WORKFLOW.md) | Phase lifecycle and review process |

A `tests/doc_truth.rs` tripwire guards these documents (and this README) against reintroducing claims that have stopped being true, and against silently dropping ones that must stay.

```sh
cargo build
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo fmt --all --check
```

---

## License

MIT License

Copyright (c) 2026 Matt Ryanczak
