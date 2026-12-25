# M52 — UX and quality of life

**Goal:** DaemonEye knows what it can do, says so accurately, and shows its work in order. The agent reaches for its own tools without being told, the default prompt describes an agent that orchestrates shells and takes on any role, and chat, `/help` and `top` are clear to read.

**Status:** closed 2026-12-25, released as 2.24.0. Scoped 2026-12-20 against `33233eef` (2.23.0).

**Release:** 2.24.0

**Depends on:** M51 (released as 2.23.0). Builds on the M46 config core, the M47 skills catalog, the M50 sandbox tools and the M51 approval gate.

**Sources:**
- The PE (2026-12-20), five issues:
  1. the agent does not always know which tools it has, and often misses the sandbox and config tools until told;
  2. the default prompt describes a principal SRE, but DaemonEye orchestrates shells (other agentic harnesses included), adapts through skills and can fill any role; prompt configuration management may need work too;
  3. `daemoneye top` does not show useful information in a compelling way;
  4. chat `/help` is hard to read and may not list every slash command;
  5. agent text in chat appears at the end of the turn, often after the output of the command it introduces.
- DaemonEye as an MCP server moves after M52.

## Decisions (PE, 2026-12-20)

1. **Promote the key tool groups.** `config` and `sandboxes` become core. The other groups stay on demand, and each catalog line says when to use the group. The prompt states the live capabilities.
2. **Built-in base plus role.** DaemonEye owns a base prompt (tools, approvals, context) that upgrades with each release. A small editable role file sits on top. The new default role is a general shell-orchestrating agent, and SRE ships as one of the roles. Decision 8 settles the details.
3. **Chat fixes the order and streams live output.** Text always appears before the tool call it introduces, every tool call shows as soon as it starts, and the last lines of a running command update live.
   - *Amended by the PE, 2026-12-22:* the live tail goes. A running tool shows its name and elapsed time (`run_terminal_command 12s`, status-bar style: `45s`, `3m12s`, `1h05m`), and the command and its output commit at completion as before. A running background command shows the same way, one dim line each just above the prompt. Phases 03c and 03d.
4. **All four extras are in scope:** sandbox list / stop / remove tools, slash command completion, prompt (role) management, and per-profile sandbox memory and CPU limits.
5. **`top` shows what the chat status bar shows, in the same style:** the same glyph sets, layouts that scale to the space, and live values, through the bar's own code and not a second copy.
6. **`daemoneye status` follows the new `top`:** the same look and the same rendering code, problems first, zero counters hidden, plain text when piped. The lifetime counters move to `daemoneye status --all`.
7. **Sudo authorization and shells are reused.** A later sudo command runs in the shell that already authenticated, with no second password prompt, and a command uses an existing shell when it can.
8. **Prompts and roles** (settled with the PE during phase 02b):
   - Everyone moves to the `daemoneye` role, a config that names `sre` included. Prompts have no backward-compatibility requirement.
   - The base holds tools, approvals, safety and "say what you are doing first". A role holds identity, priorities and working style.
   - A role is text only. Tool limits and the model stay with named agents.
   - Only `daemoneye` and `sre` ship.
   - A role switched in the middle of a chat keeps the conversation and applies from the next turn.
   - DaemonEye is a conductor: "AI agency, on your terms, at scale." The approved role text is below.

## Architect proposals (PE-approved 2026-12-20)

- **A new key** (replaces the two upgrade proposals, after decision 8). `[ai] role` replaces `[ai] prompt`, so an old `prompt = "sre"` is not read as a choice of the new SRE role. DaemonEye removes the old key itself. An old `sre.toml` is no longer loaded; the file stays on disk.
- **A named agent's `prompt` becomes its role.** Today it is stored and never sent to the model (see Findings). A ghost gets the base's shared part, then its agent's prompt, or the configured role when the agent has none.
- **Role writes get their own gate.** `[approvals] prompts`, default `ask`, no session grant. It is not on the YOLO floor: the base prompt is not editable, and the approval gate is enforced in the daemon whatever a role says.
- **`read_file` may read `etc/prompts/`.** Prompt files hold no credentials, so the `sre.toml` block goes. `edit_file` stays blocked from `~/.daemoneye/`.
- **Sandbox stop and remove use the `sandbox_changes` gate**, always asked, and act only on sandboxes this daemon created.
- **A sandbox list tool** (added by the PE with the approval): `list_sandboxes`, read-only, no approval, showing only the sandboxes this daemon created.
- **Issues #40, #41 and #42 join the milestone.** All three make the shell state that `/shells` and `top` show wrong.
- **Prompt quality is measured, not judged by eye.** A live, on-demand eval (never in CI) sends a fixed set of requests to the configured model and checks which tool it reaches for first. It runs on the 2.23.0 prompt first, as the baseline.

## Findings at scoping (2026-12-20)

Read from the code and the PE's own logs on pinky. The chat defects have not been reproduced live; phase 01 starts with a failing test.

**Chat rendering (issue 5)**
- **Partial lines are held to the end of the turn.** `MarkdownRenderer::feed_to_lines` keeps text after the last newline in `line_buf`, and `handle_stream_frame` (`stream_ask.rs`) flushes it only on `Response::Ok`. Tool, approval and system frames commit straight to scrollback, ahead of it. In 17 chat logs, all 2,669 assistant messages that had both text and tool calls ended without a newline, so the last line was held back every time. The next model call's text also joins onto that held line.
- **An auto-approved command is never shown (M51 regression).** Until 2.22.0 the client drew the command panel before it auto-approved. Now `run_gate` sends no frame on `Allow`, and `should_emit_tool_feedback` is false for terminal commands and the other gated tools. A command approved by `safe`, a grant or YOLO shows only an "output" box.
- **A running tool is invisible.** `ToolStarted` is parked in `pending_tool` and drawn on `ToolFinished`, so a five-minute `watch_shell` shows only the spinner.
- **Live output has a source.** The shell client's reader already hands accumulated output to an `on_chunk` callback, but `with_keepalive_client` holds the transport during the run and sends only `KeepAlive`.

**Tool awareness (issue 1)**
- In three of the 17 sessions the PE had to say "use your sandbox tools". Each time the agent was running `sbx` by hand, and in one it was grepping DaemonEye's source for config keys.
- `deferred_catalog_text` lists group names and bare tool names, and `load_tools` calls them "rarely-used". Nothing in the prompt says the sandbox is enabled, which profiles exist, or which MCP servers are connected.
- No tool lists, stops or removes a sandbox, so "clean up the stopped sandboxes" could only be done by hand.
- Approximate schema sizes: core 8,900 tokens; all deferred groups 6,400; `config` 1,040; `sandboxes` 725. Over the last four days about 98% of input tokens were cache reads. Tools render ahead of the messages, so a mid-session `load_tools` can also cost the cached prefix.

**Prompt (issue 2)**
- `sre.toml` is 44 KB, and most of it repeats the tool schemas. `load_named_prompt` returns one whole prompt, so `/prompt <name>` drops all tool and approval guidance.
- It names tools that do not exist (`list_hosts`, `read_host_file`) and a `/limits reset` that `cmd_limits` ignores.
- **`AgentConfig.prompt` never reaches the model.** `create_agent` stores it and `agent` / `read_agent` print it, but `build_ghost_prompt` uses only `config.ai.prompt`, and `apply_agent_to_ghost_config` does not carry it. Every named agent runs as the SRE.

**`/help` (issue 4)**
- `HELP_TEXT` lacks `/runs`, `/run` and `/stop`, and its `/approvals` syntax predates M51. The commands are listed by hand in `HELP_TEXT`, `should_echo`, `dispatch_local_or_slash`, `handle_slash` and `sre.toml`.

**`top` (issue 3)**
- One real frame: 17 of 20 run rows are successful cron runs, one "running" row is a run from 2026-11-08 that never finished, and that day's failed jobs appear nowhere. Schedules, next runs, failures and context use are not shown. Activity prints raw event names, UUIDs and multi-line notice bodies.
- `list_runs` parses every file in `var/log/runs/` (11,225 on pinky) on each refresh, about half a second.

- The status bar's facts (state, context, cost, turn, model, counters, grants) live in the chat client's `StatusModel`. No `top` file uses the glyph sets or the bar's fitting code, and the daemon reports no per-chat row.

**`status`** (added 2026-12-20)
- Twelve sections of raw counters, mostly zero. An unavailable sandbox is near the bottom. Colour codes are written into a pipe.

**Sudo and shell reuse** (added 2026-12-20, from the PE's live daemon)
- The reuse exists (`live_sudo_shell_for_owner`, `[shells] sudo_window`, M48), and the traced sudo commands did stay in one shell per host. The repeated prompts there were false: after `set -x` in a persistent shell, bash traces the exported `SUDO_PROMPT` with its sentinel, and `classify_prompt` matches the sentinel anywhere in the output. The answer is then typed at the shell prompt.
- `set_sudo_ok` records an authorization whenever a sudo command ends, even when sudo failed.
- Read in the code, a new shell opens when `set -e` or `exit` in a command ends the shell, when another program holds the shell, and for every `wait: false`. A turn's tool calls run one at a time, so they do not compete for a shell.

**Sandbox limits**
- `[sandbox.limits]` is one global, restart-only pair. Profiles are already live, so per-profile limits need no restart.

## Exit criteria

- **Order.** In chat, all text the model sent before a tool call is on screen before anything that call draws, for every frame kind. Text from two model calls never joins on one line.
- **Visibility.** Every tool call shows its name and subject when it starts, however it was approved, and an auto-approved one says why (`safe`, session, config or YOLO). A call the user approved in the panel is not drawn twice.
- **Live output.** A running foreground command shows its last lines, updated at least every second while output arrives, masked, and replaced by the final result. The transcript and the model see only the final result.
- **Sudo and shells.** After one correct password, later sudo commands on that host run without a prompt while sudo's own authorization lasts. A password is asked for and typed only when sudo is waiting for one. One command's shell options or `exit` do not break the next command, and back-to-back commands use one shell per host.
- **Tool awareness.** `config` and `sandboxes` tools are core. Every remaining group has a "use when" line, enforced by a test. The context names the sandbox state, profiles, hosts and connected MCP servers, and follows a `reload`. The eval's sandbox and config requests reach the right tool first, with no reminder.
- **Prompt.** The base prompt names only tools and commands that exist (test-enforced) and is present under every role. It is at most two-thirds of 2.23.0's `sre.toml` in bytes (≤ 29.5 KB), and the aim is half (≤ 22 KB). On the same model, the `daemoneye` role never scores below its 05c result (35/45) (PE, 2026-12-22). `daemoneye` is the default role. A named agent's prompt reaches the model. An old prompt file is left on disk. The PE has reviewed the base text and the new `sre` role beside the old `sre` prompt, and approved them (phase 05c).
- **Roles.** The agent and the user can list, show, create, edit, delete and diff roles from chat and the CLI. A role written by the agent is asked first, with a diff.
- **`/help`.** One command table drives dispatch, `/help`, completion and the prompt's command list. `/help` groups commands by purpose, and `/help <command>` shows usage. A test fails when a command is missing from the table.
- **Completion.** Tab completes commands and the arguments the client can know: shell ids, hosts, models, roles, skills, sessions, profiles and gates.
- **Sandboxes.** The agent can list DaemonEye's own sandboxes without an approval (`list_sandboxes`), can stop and remove them with one, and never touches another. A profile can set `memory` and `cpus`, applied to the next sandbox without a restart.
- **`top`.** The first screen answers: is anything wrong, what is running now, what ran and what runs next, and what it costs. Failures and firing alerts come first. Routine successes fold into per-job history. A run whose process is gone is not shown as running. A refresh does not re-read finished runs. Each chat has a row with the status bar's facts, in the configured glyph set, that shrinks and drops parts as the bar does.
- **`status`.** It shares `top`'s rendering and data, puts problems first, hides zero counters, prints plain text into a pipe, and keeps the lifetime counters under `--all`.
- Issues #40, #41 and #42 are fixed.
- All four gates are green: `cargo fmt --all`, `cargo build`, clippy `-D warnings`, `cargo test`. The live close drives chat order, live output, completion, a role switch, a named agent and `top` in a throwaway HOME, and re-runs the prompt eval against its baseline.

## The `daemoneye` role (text approved by the PE, 2026-12-20)

> You are DaemonEye, a conductor: AI agency, on the user's terms, at scale.
>
> You run shells on this machine and on the hosts the user has configured, and you direct what runs in them: commands, scripts, scheduled jobs, sandboxes, Ghost Shells and other AI agents. You have no fixed specialty. The user's request, the skills you activate and what you remember decide the role you play.
>
> - Pick the right performer. Do small things yourself. Give long, parallel or specialist work to a Ghost Shell, a sandbox or another agent, and tell it exactly what done looks like.
> - Stay in charge of what you start. Know what is running, check its result yourself, and report what it found, not that it finished.
> - Keep the user in control. They set the goal and the limits. When a choice is theirs, ask one clear question and recommend an answer.
> - Make repeated work repeatable. Turn it into a script, runbook, schedule or skill, and save facts worth keeping.

## `top`: the target screen

A sketch to agree on direction, not a pinned rendering:

```
 daemoneye ● up 5h44m   deepseek-v4.1-flash   $0.77 today   2 chats  0 ghosts
 NEEDS YOU  ⚠ ScrappyHighMemoryUsage firing 3m     ✗ weather-digest failed 20:00
 WORKING    s3 chat:3936  cargo test  2m10s        "test result: ok. 214 passed"
 JOBS       deadman-watchdog ✓✓✓✓✓✓✓✓ next 2m      weather-digest ✓✓✗ next 13:00
 SPEND      ▁▁▃▇▂▁▁▅ by hour                       chat $0.07   watchdog $0.01
 RECENT     18:20 alert resolved ScrappyHighMemoryUsage    (routine runs folded)
```

Enter opens the selected item: a shell attaches, a run or job shows its log, an alert shows its notice. The existing attach view, detail view and filter stay.

## Architecture references

- `docs/architecture.md` § 1.2 (orchestration), § 1.3 (tools and providers), § 2.1 (request flow), § 2.6 (sandboxes), § 2.7 (configuration), § 2.8 (skills), § 4 (non-goals).
- `docs/design/m46-config.md` — the config core every new key goes through.
- `docs/design/m43-module-layering.md` — the layer table.

## Phases

The phases are a plan. Each is drafted against the tree its predecessors leave. Chat order comes first because it affects every session. The sudo and shell work (02c, 02d, 02e), the status bar style for `top` and phase 09e were added by the PE on 2026-12-20, during phase 02a. The prompt text (05c) lands after the loader and the tool changes it describes.

| #  | Phase | Status |
|----|-------|--------|
| 01 | chat-text-order ([phase-01-chat-text-order.md](phase-01-chat-text-order.md)): flush held text before any frame that draws, and between model calls | done |
| 02a | tool-frames ([phase-02a-tool-frames.md](phase-02a-tool-frames.md)): a start and end frame for every tool call, and how an unasked one was approved | done (bounced: bug-02a-1, bug-02a-2) |
| 02b | tool-visibility ([phase-02b-tool-visibility.md](phase-02b-tool-visibility.md)): the client draws them — the running tool in the live region, its panel before its output | done (bounced: bug-02b-1 to bug-02b-5) |
| 02c | sudo-reuse ([phase-02c-sudo-reuse.md](phase-02c-sudo-reuse.md)): only a sudo that is waiting gets a password; a real authorization is recorded and reused | done |
| 02d | shell-reuse ([phase-02d-shell-reuse.md](phase-02d-shell-reuse.md)): one command cannot break the shell for the next, and a busy shell is waited for briefly before a new one opens | done |
| 02e | background-sudo ([phase-02e-background-sudo.md](phase-02e-background-sudo.md)): a `wait: false` command that needs sudo gets its password before it starts | done |
| 03a | live-output-daemon ([phase-03a-live-output-daemon.md](phase-03a-live-output-daemon.md)): a throttled, masked tail frame while a foreground command runs, local and remote | done |
| 03b | live-output-client ([phase-03b-live-output-client.md](phase-03b-live-output-client.md)): the tail drawn under the running tool, replaced by the final result | done |
| 03c1 | live-ticker ([phase-03c1-live-ticker.md](phase-03c1-live-ticker.md)): a running tool shows `<tool> <elapsed>` (`45s`, `3m12s`, `1h05m`) instead of a live tail; the chat ignores `ToolOutput`; the status bar's thinking time reads the same way (PE 2026-12-22) | done (bounced; escalated) |
| 03c2 | tail-removal ([phase-03c2-tail-removal.md](phase-03c2-tail-removal.md)): the daemon's tail code goes (`live_output.rs`, the 500 ms `ToolOutput` timer, the `live` watch channel); `ToolOutput` stays on the wire, no protocol bump (PE 2026-12-22). After 03c1 | done |
| 03d1 | background-runs ([phase-03d1-background-runs.md](phase-03d1-background-runs.md)): `SessionCounters` carries each running `wait: false` command (shell, masked one-line command, start time) to the chat's status model (PE 2026-12-22) | done |
| 03d2 | background-lines ([phase-03d2-background-lines.md](phase-03d2-background-lines.md)): one dim line per running background command just above the prompt, `s5 cargo build 3m12s`, at most 3; the viewport grows by the line count. After 03d1 | done (hard_fail; escalated) |
| 04a | command-table ([phase-04a-command-table.md](phase-04a-command-table.md)): one table for dispatch, `/help` and `/help <command>` | done        |
| 04b | command-completion ([phase-04b-command-completion.md](phase-04b-command-completion.md)): Tab completes commands and the arguments the client knows | done (escalated: bounced once, taken over) |
| 05a | prompt-eval ([phase-05a-prompt-eval.md](phase-05a-prompt-eval.md)): the live tool-choice eval and the 2.23.0 baseline (21/45) | done (escalated: hard fail, taken over) |
| 05b1 | prompt-loader ([phase-05b1-prompt-loader.md](phase-05b1-prompt-loader.md)): every system prompt is a role on top of one built-in base; `daemoneye` and `sre` ship | done (escalated: bounce taken over)      |
| 05b2 | role-key ([phase-05b2-role-key.md](phase-05b2-role-key.md)): `[ai] role` in place of `[ai] prompt` (the daemon removes the old key), and a mid-chat switch that keeps the conversation | done (escalated: hard fail, taken over) |
| 06a | tool-groups ([phase-06a-tool-groups.md](phase-06a-tool-groups.md)): `config` and `sandboxes` become core; "use when" lines for the rest | done (escalated: bug-06a-1 taken over) |
| 06b | capabilities-block ([phase-06b-capabilities-block.md](phase-06b-capabilities-block.md)): live sandbox, profile, host and MCP state in the context; a result note when a command runs `sbx` or edits the config by hand | done (escalated: hard fail, taken over) |
| 07a | profile-limits ([phase-07a-profile-limits.md](phase-07a-profile-limits.md)): `memory` and `cpus` per sandbox profile | done |
| 07b1 | list-sandboxes ([phase-07b1-list-sandboxes.md](phase-07b1-list-sandboxes.md)): `list_sandboxes`, read-only, no approval, only this daemon's sandboxes | done        |
| 07b2 | sandbox-manage ([phase-07b2-sandbox-manage.md](phase-07b2-sandbox-manage.md)): `stop_sandbox` and `remove_sandbox`, asked through `sandbox_changes`, only this daemon's sandboxes | done        |
| 05c | prompt-text: the base, the `daemoneye` role and the slimmed `sre` role, drafted by the architect, approved by the PE beside the old `sre` prompt, and measured with 05a. The loop stops here | done |
| 05e | prompt-trim: the base cut to at most two-thirds of 2.23.0's `sre.toml` (aim: half). Deferred groups' details live in their tool descriptions, and text that repeats a schema goes. Drafted by the architect, approved by the PE beside the eval. The loop stops here; lands before 05d | done |
| 05d | agent-role ([phase-05d-agent-role.md](phase-05d-agent-role.md)): a named agent's `prompt` as its ghost's role | done |
| 08a | role-tools ([phase-08a-role-tools.md](phase-08a-role-tools.md)): the agent's role tools and the `prompts` gate | done |
| 08b1 | prompts-cli ([phase-08b1-prompts-cli.md](phase-08b1-prompts-cli.md)): the role rules shared in `config/roles.rs`, and `daemoneye prompts` list, show, create, edit, delete and diff | done (bounced: bug-08b1-1; escalated) |
| 08b2 | prompt-slash ([phase-08b2-prompt-slash.md](phase-08b2-prompt-slash.md)): the chat's `/prompt` list, show, create, edit, delete and diff, with completion | done |
| 09a | shell-state ([phase-09a-shell-state.md](phase-09a-shell-state.md)): issues #40, #41 and #42 | done (hard_fail; escalated) |
| 09b1 | top-chats ([phase-09b1-top-chats.md](phase-09b1-top-chats.md)): a per-chat row from the daemon with the status bar's facts, plus the runs in flight; `top` fetches them and turns each into a `StatusModel` | done (bounced; escalated) |
| 09b2 | top-runs ([phase-09b2-top-runs.md](phase-09b2-top-runs.md)): a run cache, so a refresh does not re-read finished runs; a running run the daemon does not hold is dead | done (hard_fail; escalated) |
| 09b3 | top-jobs ([phase-09b3-top-jobs.md](phase-09b3-top-jobs.md)): jobs with history and next run, today's failures, and spend by hour | done (hard_fail; escalated) |
| 09c1 | top-sections ([phase-09c1-top-sections.md](phase-09c1-top-sections.md)): the screen's sections as fitted lines, on the status bar's glyphs, two-form parts and drop ranks; new history and sparkline glyphs | done (review fixes by the architect; escalated) |
| 09c2 | top-screen ([phase-09c2-top-screen.md](phase-09c2-top-screen.md)): the screen's assembly (header, headings, colour, folding to the height) and `--once` on it | done (review fixes by the architect; escalated) |
| 09d1 | top-live ([phase-09d1-top-live.md](phase-09d1-top-live.md)): the live screen on the page, selection across sections by target, Enter on a shell or a run, the old panels removed | done (review fixes by the architect; escalated) |
| 09d2 | top-drilldown ([phase-09d2-top-drilldown.md](phase-09d2-top-drilldown.md)): `… N more` opens the full section; Enter on an alert, a job or a chat; idle shells reachable and a blocked program in NEEDS YOU | done (review fixes by the architect; escalated) |
| 09e | status-refresh ([phase-09e-status-refresh.md](phase-09e-status-refresh.md)): `daemoneye status` on `top`'s data and rendering, problems first, zero counters hidden, lifetime counters under `--all` | done (review fixes by the architect; escalated) |
| 09f1 | chat-fixes ([phase-09f1-chat-fixes.md](phase-09f1-chat-fixes.md)): the running line's red-bracketed white duration, `/shells` live only, background lines live during a turn with a `bg:` prefix (PE testing, 2026-12-24) | done (takeover by the architect after a stall; escalated) |
| 09f3 | chat-sandbox ([phase-09f3-chat-sandbox.md](phase-09f3-chat-sandbox.md)): one chat sandbox for foreground and background commands, `[sandbox] chat` and `chat_profile` with a built-in `chat` profile (proxy network), host shells through `sandbox_escape` (PE, 2026-12-24) | done (takeover by the architect after a stall; escalated) |
| 09f4 | sandbox-budget ([phase-09f4-sandbox-budget.md](phase-09f4-sandbox-budget.md)): `[sandbox] max_memory` (auto = half the host's RAM) refusing a local sandbox create that would pass it (PE, 2026-12-24) | done                              |
| 09f2 | shell-where ([phase-09f2-shell-where.md](phase-09f2-shell-where.md)): sandbox shells labelled `<user>@sbx-<profile>:sN` in chat history, and `top` naming where every shell runs (PE testing, 2026-12-24) | done        |
| 10 | docs ([phase-10-docs.md](phase-10-docs.md)): README, CLAUDE.md and `docs/architecture.md` (PE-approved wording); the shipped example agents become `architect` (unchanged) and `reviewer`, replacing `researcher` and `sysadmin` (PE, 2026-12-24) | done |
| 11a | agent-name ([phase-11a-agent-name.md](phase-11a-agent-name.md)): the spawn result names the runbook's agent, and `await_agent_result` finds a job's result under the agent it ran as (live-close finding 1) | done        |
| 11b | top-and-status ([phase-11b-top-and-status.md](phase-11b-top-and-status.md)): one turn number, detached chats read detached, no disabled webhook line, finished agents idle, readable RECENT notice rows (findings 2–6) | done |
| 11c | chat-polish ([phase-11c-chat-polish.md](phase-11c-chat-polish.md)): the bar working during the greeting, the conductor tagline in the banner and README title (findings 7–8) | done      |
| 11d | localhost-shell ([phase-11d-localhost-shell.md](phase-11d-localhost-shell.md)): `open_shell(host: "localhost")` opens a plain PTY on the daemon host, `localhost` is a local spelling everywhere, `[hosts.local]`/`[hosts.localhost]` are load errors, and the model is told how to leave the chat sandbox (PE 2026-12-24) | done      |
| 11e | self-host-shell ([phase-11e-self-host-shell.md](phase-11e-self-host-shell.md)): `open_shell` opens a local PTY when `host` names the daemon's own machine, by hostname or by a configured self `ssh` (PE 2026-12-24) | done      |
| 11f | capabilities-chat-sandbox ([phase-11f-capabilities-chat-sandbox.md](phase-11f-capabilities-chat-sandbox.md)): the `[CAPABILITIES]` block says this chat's commands run in its sandbox and how to reach the daemon host (prompt eval `daemon-host` 0/3, 2026-12-24) | done      |
| 11g | chat-sandbox-failure-note ([phase-11g-chat-sandbox-failure-note.md](phase-11g-chat-sandbox-failure-note.md)): a foreground command that fails in the chat sandbox names the way to the daemon host (prompt eval `daemon-host` still 0/3 after 11f, 2026-12-24) | done      |
| 11h | per-command-routing ([phase-11h-per-command-routing.md](phase-11h-per-command-routing.md)): with the chat sandbox on, `run_terminal_command(host: "localhost")` runs one command on the daemon host (asked), an omitted host stays in the sandbox; prompt, note and eval follow (PE live check 2026-12-24) | done (takeover by the architect after a stall; escalated) |
| 11i | escape-session-grant ([phase-11i-escape-session-grant.md](phase-11i-escape-session-grant.md)): `[A]pprove for this session` on the sandbox-escape prompt; YOLO, overrides and config `allow` still never skip it (PE 2026-12-25) | done      |
| 11 | live-close ([phase-11-live-close.md](phase-11-live-close.md)): the live session, the eval against the baseline, and the 2.24.0 release | done |

## Notes

- Out of scope: DaemonEye as an MCP server, a web UI, themes, and retention for `var/log/runs/`. Phase 09b makes `top` cheap without deleting run logs.
- Issues #28, #31, #38 and #39 stay open. They are not UX.
- A live tail is masked as a whole block, never chunk by chunk, so a secret split across two reads cannot slip through.
- Adding a `Response` variant does not bump `PROTOCOL_VERSION`, but every client loop, `ask` included, must ignore an unknown or unwanted tail.
- `tests/doc_truth.rs` pins the `sre.toml` headings, and `path_audit.rs` reads `SRE_PROMPT_TOML`. Phase 05b moves both to the new files.
- Shipped example agents (PE, 2026-12-24, phase 10): keep `assets/agents/architect/config.toml` as it is; drop `researcher` and `sysadmin` (the seed calls in `config/seeds.rs`, their templates, and their entries in `daemoneye setup`); add `reviewer` with the text below. The software-factory milestone after M52 defines the agents properly.

  ```toml
  name        = "reviewer"
  description = "Independent reviewer: verifies finished work against its spec and the project's gates before it is accepted."
  model       = "opus"
  prompt = """
  You review work you did not write. Trust nothing the author claims: re-run the \
  build, lint and tests yourself, read the diff against the spec, and check that each \
  new test would fail if the code it guards were broken. Report findings most severe \
  first, each with the file and line, a concrete failure scenario, and how to confirm \
  it. State the problem and the condition a fix must meet, not the fix.
  """
  memory_namespace       = "reviewer"
  max_turns              = 30
  auto_approve_read_only = true
  auto_approve_scripts   = []
  read_namespaces        = ["global"]
  ```

## Retrospective (2026-12-25)

**Outcome.** Every exit criterion was met. One was changed by the PE along the way: the live tail became a running line with the elapsed time (2026-12-22).
- The live close (phase 11) drove chat order, the running line, `/help`, completion, roles, a named agent, `top` and `status` in a throwaway HOME.
- The PE checked the chat sandbox live against real sbx (v0.57.0): per-command routing, the escape's session grant, the `**.` allow-list, the labels and `max_memory`. The live sbx contract passed.
- The prompt eval on GLM-5.3-Flash scored 48/54 (89%). The 2.23.0 baseline was 21/45. `daemon-host` went 0/3 → 3/3 once routing moved into the call (11h).

**Phases.** There were 51, plus 05c and 05e, which were prompt text drafted and measured by the architect.
- Twelve were approved first try: 01, 03c2, 03d1, 05c, 05d, 05e, 07a, 07b2, 08b2, 11a, 11d and 11i.
- Four were approved after one review fix: 11c, 11e, 11f and 11g.
- Thirty-four were escalated. Most were taken over after one small bounce rather than re-dispatched. 11h was a read-paralysis hard fail on a 13-file phase.
- The live check found nine issues and the PE's own testing found three more. They became fix phases 11a–11i.

**What went well.**
- Driving `top`, `status` and the chat bar from one rendering path (the bar's own two-form parts and drop loop) kept the three consistent through each later change.
- One command table now drives `/help`, completion and dispatch, so a missing command is a compile or test failure.
- The prompt eval made the prompt work measurable. It showed that prompt wording alone could not fix routing (`daemon-host` stayed 0/3 through 11f and 11g), which led to the structural fix in 11h.

**What did not.**
- The takeover rate was high again (34 of 51). The failure classes were the familiar ones: `missing_spec_test`, fact-heavy multi-file phases stalling GLM, and edits past the closed file list.
- Two prompt nudges (11d, 11e) over-steered the model into one host shell for everything. The PE caught it live, not the eval: the eval recorded only the first tool, not where the command ran. It now records the route.
- The live tail (03a, 03b) was built and then removed (03c2) once the PE saw it.

**Calibration to carry.**
- An eval case about routing must check where the command runs, not only which tool was called.
- Put a mock-up in front of the PE before building a UI behaviour, as was done for the `top` sketch. 03a/03b would have been caught at the sketch.
- A phase that spans routing, prompt text and the eval harness should be split by layer.

**Carried forward.**
- Foreground commands block the chat until they finish or are killed at their timeout. The PE asked for a hand-off: a command still running after a short wait keeps running and reports back later, and full-screen programs are recognised by the screen. This is the next milestone, M53.
- `schedule` scores 0/3 on every model in the prompt eval.
- Issues #28, #31, #38 and #39 stay open.
