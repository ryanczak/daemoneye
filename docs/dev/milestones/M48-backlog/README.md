# M48 — Issue backlog

**Goal:** Close the eight open GitHub issues (#14, #19, #20, #22, #23,
#24, #25, #26; #26 added 2026-12-12 mid-milestone). Each one leaves behaviour that is honest, audited and safe by
default, and long interactive work no longer holds the chat.

**Status:** done. Scoped 2026-12-12 against `6a976990` (2.19.0); closed 2026-12-13.

**Release:** 2.20.0

**Depends on:** M47 (released as 2.19.0).

**Sources:** the PE (2026-12-12): "for the next milestone we will focus
on the daemoneye github issue backlog". Every issue was checked against
`6a976990` at scoping. See § Findings at scoping.

## Decisions (PE, 2026-12-12)

1. **#25 scheduled jobs under `[sandbox]`:** a per-job `sandbox` field
   on `ScheduledJob`: `inherit` (the default, today's behaviour),
   `host`, or a profile name. `schedule_command` takes it, and its
   approval panel says when a job runs on the host, unsandboxed. A new
   approval-gated `update_schedule` tool and `daemoneye schedule set
   <id> --sandbox …` change an existing job's sandbox and nothing else.
   A warning at start, reload and `doctor` names the jobs that will run
   in a sandbox with `network = "none"`. The fail-closed fallback for an
   unset or unknown profile stays.
2. **#22 replaced binary:** shell hosts are spawned from
   `/proc/self/exe`, which still executes the daemon's own (possibly
   deleted) inode, so a shell host always matches its daemon's wire
   version. Probed on pinky 2026-12-12: exec of `/proc/self/exe` after
   the file is unlinked succeeds. The daemon logs a WARN once, the
   first time a shell-host spawn finds its binary replaced, and `doctor`
   warns too ("restart to pick up the new one"); PE-confirmed
   2026-12-12 (a replaced binary cannot exist at daemon start).
   `RefusedBeforeWrite` is split into its three causes (busy, cap,
   spawn failure), which keep the shared "nothing was written" wording.
   A scheduled job that never started gets its own failure class
   (`not_started`, `Warning`), is kept out of the job-health accounting,
   and its notice body carries the whole error chain.
3. **#24 `create_agent`:** merge semantics. `read_namespaces`, `skills`
   and `tools` are exposed in the schema. On an existing agent, an
   omitted field keeps its value. The file is written through
   `toml_edit`, so comments and key order survive. The diff panel shows
   the real change, and the result names the changed fields.
4. **#23 `write_script`:** a `script_write` event shaped like
   `runbook_write` (`session`, `script`, plus `run_with_sudo` from the
   header). A denied write logs none. A test pins that every
   artifact-mutating tool emits its event.
5. **#20 prompt drift, conffile-style:** the seeded
   `etc/prompts/sre.toml` records the hash of the built-in prompt it was
   written from. At start, an unmodified copy upgrades itself. A
   modified copy is kept and flagged: a startup log line and a `doctor`
   WARN, which also covers an unparseable copy. `daemoneye prompts diff`
   (non-zero on divergence) and `prompts export`. `setup
   --overwrite-all` shows the diff before it discards a modified copy.
6. **#20 Discipline wording:** the issue's narration block goes in
   verbatim ("Speak before you act…", and the "do not echo command
   output" clause). Problem C's three changes go in as well: "same tool
   twice" becomes "don't repeat an identical call; re-reading after a
   change is fine"; "one lookup" becomes "after a reasonable search";
   and a retraction rule is added. The last two wordings are the
   architect's, approved at that phase's review.
7. **#14 background readers:** `watch_shell` and `read_shell_screen`
   take `background: true`. The call returns at once, and when the wait
   ends a `Background` notice is published to the origin session only.
   A shell that goes away ends the watch with a failure notice within a
   bounded time. A session that is gone gets nothing. A ghost is refused
   `background: true`: it has no idle chat to wake.
8. **#14 auto-turn:** a background watch or a `wait: false` completion
   wakes the chat that started it. The daemon pushes a wake on the
   chat's presence connection, and the chat client, if it is at an
   empty input prompt, submits the turn itself, so approvals, rendering
   and Ctrl-C work as for a typed turn. While the user is mid-typing the
   wake waits until they submit. With no chat attached, the notice only
   lands in history. `[chat] max_auto_turns` (default 5; 0 disables)
   caps consecutive auto-turns without user input. Reaching the cap
   posts a notice that auto-turns are paused until the user types.
9. **#19 chat colour:** a hardening phase, then close the issue with an
   explanation.
10. **#26 sudo-session routing** (added 2026-12-12, during the run):
    sudo caches a credential per tty, and each daemon PTY shell is its own
    tty.
    - **Record:** a shell's registry record stores when sudo last
      succeeded in it.
    - **Routing:** a sudo `run_terminal_command` with no `shell` goes to
      this session's shell on that host whose sudo session is live,
      falling back to today's choice. The pick happens before the
      approval prompt, so the panel's label names that shell.
    - **Expiry:** by clock, a configured window that defaults to 15 min.
      Near or past the end of the window, `sudo -n true` is probed in the
      shell first. There is no probe on the common path.
    - **Never chosen:** dedicated shells, other sessions' shells and busy
      shells.
    - **Visible:** `list_shells` and `[SHELLS]` show the live-sudo shell.

## Findings at scoping (2026-12-12)

- **#19 is mostly already done.** Chat turns stream through
  `ask_with_session_ratatui` → `MarkdownRenderer::feed_to_lines` →
  `commit_styled`, and have done so since before the issue was filed.
  The `commit()` calls it counted in `chat_loop.rs` are slash-command
  diagnostics and help text. What remains: no test asserts that a
  hostile escape in model text (OSC title, `\e[?1049h`) renders inert
  on the chat turn path, or that SGR colour in model text becomes cell
  colour.
- **#20's predicted loss happened.** The live
  `~/.daemoneye/etc/prompts/sre.toml` is byte-identical to the repo copy
  as of 2026-12-10 06:55, so the narration patch is gone. Only
  `sre.toml.bak-pre-narration-edbc6319` remains. The drift also runs
  the other way: a seeded copy never picks up the tool documentation
  each release adds.
- **#25:** an unknown `script_profile` name already warns
  (`sandbox_warnings_name_an_unknown_script_profile`). An unset one does
  not, and nothing names the jobs affected.
- **#14:** a `wait: false` completion today becomes a history line and a
  chat notice. It never starts a turn. Decision 8 changes that.
- **#22:** `daemon::restart::successor_exe` already strips ` (deleted)`
  for the self-restart. That path should run the *new* binary, so it
  stays as is. Decision 2 is only for shell-host spawns.

## Exit criteria

- With `[sandbox] enabled`, a job marked `sandbox = "host"` runs on the
  host. An `inherit` job runs in the sandbox as before. Start,
  reload and `doctor` name the jobs that run with no network.
  `update_schedule` changes an existing job behind its approval.
- After the binary is replaced under a running daemon, scheduled jobs
  and new shells keep working. `doctor` warns that the daemon runs a
  replaced binary. A spawn failure is recorded `not_started`, never as a
  script failure.
- `create_agent` on an existing agent keeps the fields it was not given,
  and the file's comments.
- `write_script` leaves a `script_write` event. A table test covers
  every artifact mutation.
- An unmodified seeded prompt upgrades at start. A modified one is
  kept, and `doctor` and `prompts diff` report it. The narration and
  Discipline wording is in `assets/prompts/sre.toml`.
- Live: the agent starts a long TUI task, backgrounds the watch, the
  turn ends, the user can type, and the completion wakes a new turn.
  The auto-turn cap stops a chain of wakes.
- In chat, a hostile escape in model text renders inert and SGR colour
  renders as cell colour.
- A sudo command with no `shell` lands in the session's shell on that
  host that already holds a live sudo session, and asks for no password
  again.
- All four gates pass, and `doc_truth` holds `update_schedule` and the
  new arguments. Each issue is closed with a comment naming its phase
  and the release.

## Architecture references

- `docs/architecture.md` § 2.1 (interactive request/response; the
  auto-turn changes who starts a turn), § 2.2 (event-driven flows), § 2.6
  (sbx; scheduled scripts), § 2.7 (configuration; `[chat]
  max_auto_turns`).

## Phases

| #  | Phase | Status |
|----|-------|--------|
| 01 | script-write-event ([phase-01-script-write-event.md](phase-01-script-write-event.md)) — #23 (and `create_agent`'s missing `agent_write`): `script_write` event, the artifact-mutation event table test | done |
| 02 | agent-merge ([phase-02-agent-merge.md](phase-02-agent-merge.md)) — #24: `create_agent` merge semantics, the three fields exposed, `toml_edit` write keeping comments | done |
| 03 | exe-inode-spawn ([phase-03-exe-inode-spawn.md](phase-03-exe-inode-spawn.md)) — #22: shell hosts spawned from `/proc/self/exe`; the replaced-binary start log and `doctor` WARN | done |
| 04 | spawn-failure-class ([phase-04-spawn-failure-class.md](phase-04-spawn-failure-class.md)) — #22: `RefusedBeforeWrite` split into busy / cap / spawn failure; `not_started` failure class (`Warning`), the error chain in the notice | done |
| 05 | job-sandbox-field ([phase-05-job-sandbox-field.md](phase-05-job-sandbox-field.md)) — #25: `ScheduledJob.sandbox` (`inherit` / `host` / profile), the run routing, `schedule_command` argument and panel line, old stores load as `inherit` | done |
| 06a | update-schedule-tool ([phase-06a-update-schedule-tool.md](phase-06a-update-schedule-tool.md)) — #25: the approval-gated `update_schedule` tool (a script job's `sandbox`, nothing else) | done |
| 06b | schedule-set-warning ([phase-06b-schedule-set-warning.md](phase-06b-schedule-set-warning.md)) — #25: the start / reload / `doctor` no-network job warning (workspace check); a job's profile counts as used | done |
| 06c | schedule-set-ipc ([phase-06c-schedule-set-ipc.md](phase-06c-schedule-set-ipc.md)) — #25: one sandbox-change rule shared with `update_schedule`; `Request::ScheduleSetSandbox` and its daemon handler | done |
| 06d | schedule-set-cli ([phase-06d-schedule-set-cli.md](phase-06d-schedule-set-cli.md)) — #25: `daemoneye schedule set <id> --sandbox …` (IPC to a running daemon, the file when stopped) | done |
| 07a | prompt-seed ([phase-07a-prompt-seed.md](phase-07a-prompt-seed.md)) — #20: the seed record, auto-upgrade of an unmodified copy, a modified / unrecorded copy flagged by the workspace check | done        |
| 07b | prompts-diff ([phase-07b-prompts-diff.md](phase-07b-prompts-diff.md)) — #20: `prompts diff` (non-zero on divergence), `prompts export`, `setup --overwrite-all` shows the diff first | done |
| 07c | sudo-shell-route ([phase-07c-sudo-shell-route.md](phase-07c-sudo-shell-route.md)) — #26: the sudo record on a shell, the `[shells]` window, sudo commands routed to the live-sudo shell | done |
| 07d | sudo-shell-probe ([phase-07d-sudo-shell-probe.md](phase-07d-sudo-shell-probe.md)) — #26: `sudo -n true` at the window's edge; the live-sudo shell shown in `list_shells` / `[SHELLS]` | done |
| 08 | prompt-discipline ([phase-08-prompt-discipline.md](phase-08-prompt-discipline.md)) — #20: the narration block and Problem C wording in `sre.toml` | done        |
| 09 | background-readers ([phase-09-background-readers.md](phase-09-background-readers.md)) — #14: `background: true` on `watch_shell` / `read_shell_screen`, the origin-session notice, shell-gone and session-gone handling, ghost refusal | done |
| 10a | auto-turn-daemon ([phase-10a-auto-turn-daemon.md](phase-10a-auto-turn-daemon.md)) — #14: the wake push on presence for background watches and `wait: false` completions, `[chat] max_auto_turns`, its counter and the pause notice | done |
| 10b | auto-turn-client ([phase-10b-auto-turn-client.md](phase-10b-auto-turn-client.md)) — #14: the idle chat client submits the woken turn; mid-typing defers | done |
| 11 | chat-escape-hardening ([phase-11-chat-escape-hardening.md](phase-11-chat-escape-hardening.md)) — #19: hostile-escape and SGR tests on the chat turn path, and any fix they need | done        |
| 12 | backlog-docs-live-close ([phase-12-backlog-docs-live-close.md](phase-12-backlog-docs-live-close.md)) — CLAUDE.md, README, architecture § 2.1 / 2.2; live checks on pinky (replaced binary, host job, auto-turn chain); issues closed | done |

Phases may split or merge at drafting. The table is the plan, not a
commitment to thirteen.

## Notes

- **Sandbox fitting is M49** (PE, 2026-12-12), not part of M48. The
  agent fits an sbx profile (and kit) to a scheduled job or a runbook:
  the model reads the target and drafts the profile, DaemonEye runs a
  trial in the draft and reports exit, output, blocked hosts and missing
  paths, the agent revises, and the result lands through the
  always-asked `write_kit` / `set_config` writes. Decided so far: one
  profile per target, exact hosts, secrets by reference only, a
  plain-language always-asked panel, ghosts refused; a target whose
  needs a mountless sandbox cannot meet (the daemon's own state, the
  host's `/tmp`) is answered `host` with the reason. Runbooks gain a
  `profile:` frontmatter key; scripts carry no profile (the binding
  belongs to whoever runs the script). M48 phases 05–06 stay as
  scoped: the per-job `sandbox` field is what a fitted profile binds
  to. First step of M49: what kit-spec v3 can express beyond install
  hooks, checked against `SPEC-v3.md` and sbx v0.55.
- **DaemonEye as an MCP server** (formerly next) moves to after M49.
- New tools follow CLAUDE.md § "Adding a new AI tool". `update_schedule`
  is approval-gated, so it goes in `APPROVAL_GATED_TOOLS` and is marked
  `**⚠**` in the README.
- The auto-turn is the one new capability in M48. Its turn is an
  ordinary `Request::Ask` from the client, so it is subject to every
  existing budget and approval. It adds no daemon-initiated turn path.

## Retrospective (2026-12-13)

**Exit criteria:**
- **#25 — job sandbox.** With `[sandbox] enabled`:
  - a `host` job ran on the host, and an `inherit` job ran in a sandbox
    (`host=de-ghost-…`, `harness_root=absent`);
  - `doctor` named the no-network job;
  - `schedule set` and `update_schedule` (behind its approval) both
    changed a job;
  - the live sbx contract passed (12).
- **#22 — replaced binary.**
  - With the binary replaced under the daemon, jobs kept running.
  - The daemon logged the replacement once, and `doctor` warned
    `running a replaced binary`.
  - Busy, cap and spawn failures are recorded `not_started` (04).
  - **Not met in one case:** a job refused because its sandbox is
    unavailable is still recorded as a failed run. Filed as #29.
- **#24 — `create_agent`.** It kept the omitted fields and the file's
  comment, with a one-line diff (02, 12).
- **#23 — events.** `write_script` logs `script_write` and
  `create_agent` logs `agent_write`. The table test covers every
  artifact mutation (01).
- **#20 — the prompt.**
  - A 2.19.0 copy upgraded at start.
  - An edited copy was kept, and `doctor`, `config check`, the start log
    and `prompts diff` reported it (07a, 07b, 12).
  - The narration wording is in (08).
- **#14 — auto-turns.**
  - Live, `wait: false` completions woke the idle chat. A chain paused
    at `[chat] max_auto_turns`, and a typed turn resumed it (10a, 10b,
    12).
  - **Not run live:** a `background: true` watch on a long TUI task.
    The background-watch producer (09) is covered by unit tests only;
    the wake sink it feeds is the one exercised live. The PE accepted
    the unit tests (2026-12-13).
- **#19 — escapes.** A stub model streamed hostile escapes into the
  chat. SGR rendered as colour and every other escape was inert. The PE
  confirmed in a real terminal that the title, the clipboard and the
  screen were untouched (11, 12).
- **#26 — sudo routing.** A sudo command with no `shell` named ran in
  the live-sudo shell s3, not the default s2, with no second password
  prompt (07c, 07d, 12).
- **Gates.** fmt, clippy and `cargo test` pass (lib 4347), as do
  hygiene, layering and doc_truth. doc_truth holds `update_schedule`
  (60 tools: 33 core + 27 deferred).
- **Issues.** The closing comments are drafted in
  `issue-close-comments.md` and held until 2.20.0 is pushed (PE).

**What shipped:**
- The `script_write` and `agent_write` events.
- The `create_agent` merge through `toml_edit`.
- Shell hosts spawned from `/proc/self/exe`, the replaced-binary
  warning, and `not_started`.
- The per-job `sandbox` field, `update_schedule`, `schedule set`, and
  the no-network job warning.
- The prompt seed record and its auto-upgrade, `prompts diff` /
  `export`, and the narration wording.
- Sudo routing and the edge probe.
- `background: true` on `watch_shell` / `read_shell_screen`.
- Auto-turns: the `wake` sink, `[chat] max_auto_turns` and the client
  turn.
- The chat escape hardening.
- Architecture § 2.1 / § 2.2.
- No new dependencies.

**Phases (19):**
- 01, 07a, 08 and 11 were approved first try.
- 11 phases bounced, with 17 bug reports, and the architect took over
  each bounce: 03, 04, 05, 06a, 06b, 06c, 07b, 07c, 07d, 10a and 10b.
- 3 ended in an executor stall with the work mostly written, and the
  architect finished them:
  - 02 (`NoProgressStall` at turn 315, after the code was complete);
  - 06d (hard_fail);
  - 09 (two `NoProgressStall`s, the second after a refined
    re-dispatch).
- 12 was architect work with the PE.
- The `/rexymcp:auto` loop ran 08 through 11 (4 assists) and stopped at
  12's human gate as designed.

**Lessons:**
- **Order rules need a test where the wrong order shows.** Four of the
  17 bugs were a precedence or order rule that the spec stated and no
  test could catch:
  - 07c-1: "most recent" passed on index order;
  - 07d-1: the probe was typed into a busy shell before the busy check;
  - 10a-2: the cap refusal ran after the compaction ladder;
  - 10a-3: the "ghost" test used an unknown id, so it passed either
    way.
  In each case the spec named the rule but not a case where the wrong
  order gives a different result. Four occurrences in one milestone is
  a fold (proposed below).
- **Fact sheets don't stop the stall.** 09's refined re-dispatch
  pre-injected the facts and still re-read every file for 100
  read-only turns. 02 stalled after its code was complete, on docs the
  spec never asked for. Noted, not folded: the remedy is still a
  closed file list and an early first edit, which 09 already had.
- **The file caps shape the phase.** Three times the 800-line or
  150-line cap forced a split partway through:
  - 06d: `src/main.rs` reached 800, so `SchedCommands` moved;
  - 10b: `chat_loop.rs` reached 820, so `chat_turn.rs` was split out;
  - 10a: `handle_ask` reached 155.
  Specs that add to a file near its cap should name the split up front.
- **The live close again found older bugs, not M48 bugs.** Every M48
  behaviour held live. Auto-turns made two old shell-lifecycle limits
  reachable (#27), and the harness found #28, #31 and #32.
- **Harness discipline.**
  - One `doctor` call ran without `HOME=$R`, and its `ensure_dirs`
    rewrote the generated `~/.daemoneye/etc/config.schema.json`. Now in
    the harness notes: every CLI call carries `HOME=$R`.
  - GLM drops ESC bytes from its own output, so render checks need a
    stub model. That stub is reusable.
- **A review subagent hand-edited `phase_runs.jsonl`** (10a): it
  removed a line it had just appended with a wrong failure class. The
  file still parses. Reported to the PE at the time.

**Fold (PE sign-off 2026-12-13):** WORKFLOW.md § "Acceptance
criteria", pre-dispatch check rule 9. A spec rule that states an order or a precedence
("before", "only once", "prefers", "most recent") must name a test
case in which the wrong order produces a different observable result.
The pre-dispatch check confirms that test would fail with the order
reversed.

**Follow-ups (not in M48), filed 2026-12-13:**
- #27 — background host shells hold the per-owner shell cap. For early
  M49 or a 2.20.1 patch.
- #28 — `schedule cancel` / `delete` from the CLI lose to a running
  daemon.
- #29 — a sandbox-unavailable refusal is recorded as a failed run, not
  `not_started`.
- #30 — three escape-parser text-residue gaps.
- #31 — `restart` into a binary that cannot load the config leaves no
  daemon.
- #32 — the `update_schedule` panel wording.
