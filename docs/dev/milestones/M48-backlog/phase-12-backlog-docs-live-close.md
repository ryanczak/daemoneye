# Phase 12 — backlog-docs-live-close: the docs, the live checks on pinky, the issues closed

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-13
**Depends on:** phases 01–11 (done)
**Estimated diff:** docs only, about +150 / −20 lines
**Tags:** language=markdown, kind=docs+live, size=s
**Run by:** the architect, with the PE at the keyboard for the live checks.
It is not an executor phase.

## Status history

- 2026-12-13 — drafted (todo). The PE added the CHANGELOG entry to the phase.
- 2026-12-13 — docs pass started on the PE's go-ahead (in-progress).

## Goal

Close M48:
1. Bring the prose docs level with what phases 01–11 shipped.
2. Prove the milestone's exit criteria live on pinky.
3. Close the eight issues (#14, #19, #20, #22, #23, #24, #25, #26), each
   with a comment naming its phase and the release.

4. Write the M48 entry in `CHANGELOG.md` (PE, 2026-12-13).

The release itself (2.20.0) follows the retrospective and the PE's
sign-off. It is not part of this phase. At release, the entry's heading
`## [Unreleased]` becomes `## [2.20.0] — <date> — M48 Issue backlog`, and
nothing else in it changes.

## Gates that need the PE

- **architecture.md** § 2.1, § 2.2 and § 2.7 are a contract doc. The
  edit below is applied only on the PE's approval of its wording.
- **Closing each issue** is outward-facing. The comment text is shown
  to the PE first.
- **Nothing is pushed** without the PE's explicit go-ahead.

## 1. Docs

**`assets/prompts/sre.toml`**, the tool sections:
- **The new parameter.** `watch_shell` and `read_shell_screen` take
  `background: true`. The call returns at once, and the result arrives
  later as a `[Background Watch Completed]` message. `read_shell_screen`
  needs `wait_for` or `settle_ms` with it. Ghosts are refused.
- **When to use it.** Use it for a long TUI task, so the turn can end
  and the user can type.
- **What a turn starting `[Auto-turn]` means.** The chat submitted it
  when a background result arrived, and no human typed it. Continue the
  task from the result above. Do not greet, and do not restate the
  result.

The seeded copy upgrades through phase 07a's conffile logic. Check the
real `~/.daemoneye/etc/prompts/sre.toml` after the live daemon starts:
it is unmodified, so it should upgrade, and a `.bak` is not expected.

**`CLAUDE.md`:**
- the `watch_shell` and `read_shell_screen` rows name `background`;
- **Key files** rows for:
  - `src/daemon/auto_turn.rs`;
  - `src/daemon/executor/bg_reader.rs`;
  - `src/cli/commands/chat_turn.rs`;
  - `src/config/chat.rs`;
- the Request/Response lifecycle gains a step: a background completion
  wakes the idle chat that started it, through `Response::Wake`.
  `[chat] max_auto_turns` caps that chain.

**`README.md`:**
- the same two tool rows, under AI tools;
- a short "Auto-turns" paragraph near the chat section: what wakes a
  chat, the cap, the pause notice, and that typing resets the count.

**`docs/architecture.md`** (PE approval first):
- **§ 2.1:** a chat turn can now be started by the client on a wake. It
  is still an ordinary `Request::Ask`, so every budget and approval
  applies. There is no daemon-initiated turn path.
- **§ 2.2:** the `wake` inline sink after `history`, for
  `Source::Background` notices addressed to a live interactive session.
- **§ 2.7:** `[chat] max_auto_turns`.

**`CHANGELOG.md`** (PE, 2026-12-13): write the M48 entry under
`## [Unreleased]`, in the shape of the 2.19.0 entry.
- **Opening paragraph:** what M48 delivers, drawn from the milestone
  README's goal. It names `docs/dev/milestones/M48-backlog/README.md`
  for the retrospective.
- **`### Added`:**
  - the auto-turn: a background completion wakes the idle chat that
    started it, `[chat] max_auto_turns` caps the chain, and there is a
    pause notice (#14);
  - `background: true` on `watch_shell` / `read_shell_screen` (#14);
  - the per-job `sandbox` field, `update_schedule` and `daemoneye
    schedule set --sandbox` (#25);
  - `daemoneye prompts diff` / `export` (#20);
  - the `script_write` event (#23);
  - sudo-session routing to the shell with a live sudo session, shown
    in `list_shells` / `[SHELLS]` (#26).
- **`### Changed`:**
  - `create_agent` merges into an existing agent and keeps its comments
    (#24);
  - the seeded `sre.toml` upgrades itself when unmodified, and a
    modified copy is kept and flagged (#20);
  - the prompt's Discipline and narration wording (#20).
- **`### Fixed`:**
  - shell hosts spawn from the daemon's own binary after it is
    replaced, a spawn failure is recorded `not_started`, and `doctor`
    warns (#22);
  - hostile escapes in model text render inert, and SGR colour renders
    as cell colour in chat (#19).
- Each bullet names its issue. Read the shipped behaviour from each
  phase doc's Required behaviour, not from this list.

Gate: `cargo test --test doc_truth` and the four gates.

## 2. Live checks on pinky

Each check uses a throwaway HOME and a private tmux socket (memory:
live-close harness). Record what each one showed in the Update Log, taken
from the session JSONL or the event log, not from model prose.

1. **#25 host job.** With `[sandbox] enabled`:
   - a `sandbox = "host"` script job runs on the host;
   - an `inherit` job runs in the sandbox;
   - `doctor` names a job with no network;
   - `update_schedule` changes a job's sandbox behind its approval.
2. **#22 replaced binary.** Replace the binary under a running daemon.
   A new shell and a scheduled job both still work, and `doctor` warns.
   A forced spawn failure is recorded `not_started`.
3. **#24 / #23.** `create_agent` on an existing agent keeps its other
   fields and the file's comments. `write_script` leaves a
   `script_write` event.
4. **#20.** An unmodified seeded prompt upgrades at start. A modified
   one is kept, and `doctor` and `prompts diff` report it.
5. **#26.** A sudo command with no `shell` lands in the shell that
   holds a live sudo session, and asks for no password a second time.
6. **#14.** The agent starts a long TUI task and backgrounds the watch.
   The turn ends and the user can type. The completion wakes a new turn
   (`⚙ auto-turn — …`). A chain of wakes stops at the cap with one pause
   notice, and typing resets it.
7. **#19.** In a real terminal, model text holding an OSC title and
   `\e[?1049h` changes neither the title nor the screen, and
   `\e[31m…\e[0m` shows red.

## 3. Carried follow-ups

Decide each one with the PE: fix now, or file as an issue.
- A sandbox shell-open failure is still recorded as a script failure,
  not `not_started`.
- The `schedule cancel` / `delete` CLI races a running daemon's store.
- Phase 11's review found three minor gaps in the escape parser
  (`src/cli/render_ratatui.rs`). None of them affects the terminal, only
  the text on screen:
  - an ESC inside an unfinished CSI is taken as its final byte, so
    `\x1b[1\x1b[31mred` shows `[31mred` uncoloured;
  - ESC ESC drops both characters, so `\x1b\x1b[31m` shows `[31m`;
  - the 8-bit CSI `\u{9b}…m` is not parsed, so its parameters (`5m`)
    show.

## 4. Issues

Close #14, #19, #20, #22, #23, #24, #25 and #26, after the PE confirms
the comment text. Each comment names the phase(s) and `2.20.0`.

## Spec

1. **Break down** — record the task list in the Update Log.
2. **Implement** — the docs in § 1, the `CHANGELOG.md` entry included,
   then the live checks in § 2.
3. **Definition of done** — the four gates pass, and every § 2 check has
   its result in the Update Log.
4. **Evidence** — the PE's approvals (the architecture wording, the
   issue comments) recorded, and the issues closed.

## Update Log

### Update — 2026-12-13 (docs pass)

- **`assets/prompts/sre.toml`:**
  - context annotations for `[Background Watch Completed]` and for a
    turn that starts `[Auto-turn]`;
  - `background?` on the `read_shell_screen` and `watch_shell`
    signatures and in their prose.
- **`CLAUDE.md`:**
  - the `read_shell_screen` and `watch_shell` rows name `background`;
  - lifecycle step 6 covers auto-turns;
  - Key files rows for `daemon/auto_turn.rs`, `executor/bg_reader.rs`
    and `cli/commands/chat_turn.rs`;
  - `config/chat.rs` is named in the `src/config/` row.
- **`README.md`:** the two tool rows, and an "Auto-turns" bullet in the
  chat section.
- **`CHANGELOG.md`:** the M48 entry under `## [Unreleased]`, with
  Added, Changed and Fixed sections, each bullet naming its issue.
- **A fix found on the way.** Phase 09's takeover wrote the
  `read_shell_screen` `background` schema text and a `ShellCall` doc
  comment as `[Background Read Completed]`. Both tools send
  `[Background Watch Completed]` (`bg_reader::BACKGROUND_READ_TITLE`).
  The text in `src/ai/tools/defs.rs` and `src/ai/types/pending.rs` now
  matches.
- **`docs/architecture.md`** is drafted, not applied, until the PE
  approves the wording:
  - an Auto-turns paragraph in § 2.1;
  - a Wake bullet in § 2.2;
  - no change to § 2.7, which describes the mechanism and lists no keys.

Gates:
- `cargo fmt --all -- --check` is clean.
- `cargo build` and `cargo clippy --all-targets --all-features -- -D
  warnings` finish with no warnings.
- `cargo test`: lib `4347 passed; 0 failed; 10 ignored`, and doc_truth
  14, hygiene 16 and layering 13 pass.
- The leak check prints nothing, and the real `sre.toml` is still 35251
  bytes.

### Update — 2026-12-13 (architecture.md, PE-approved)

The PE approved the drafted wording as written, and it is applied:
- § 2.1 gains the Auto-turns paragraph;
- § 2.2 gains the Wake bullet;
- § 2.7 is unchanged.

### Update — 2026-12-13 (live checks, unattended)

**Harness:**
- throwaway `HOME=/tmp/de48-live`, with the daemon run from
  `/tmp/de48-live/bin/daemoneye` (the 2.20 release build);
- private tmux on `/tmp/de48-emu.sock`;
- GLM-5.3-Flash at brain:8000, `[sandbox] enabled`.

Results come from the event log and the session JSONL.

- **#20 — pass.**
  - **Unmodified copy upgrades.** A 2.19.0 `sre.toml`, with a matching
    `.sre.toml.seed`, upgraded at daemon start. Its hash and the record
    both became the built-in's (`5d9069cb…`).
  - **Modified copy is kept and flagged.**
    - It survived a restart.
    - `prompts diff` exited 1 and showed the edit, with "Modified: your
      edited copy is kept".
    - `doctor`, `config check` and `daemon.log` each give the
      `ai.prompt … differs from the built-in prompt` warning and hint.
- **#25 — pass, with one part waiting on sbx.**
  - **Host job runs on the host.** A seeded `sandbox = "host"` script
    job ran there with the sandbox enabled:
    `WHEREAMI host=pinky harness_root=visible`.
  - **`doctor` names the no-network job.** Its hint was
    `run daemoneye schedule set 01339d2c --sandbox host`.
  - **`schedule set` works through the running daemon.** It printed
    `sandbox inherit → host`, and the job's next run was on the host.
  - **An `inherit` job never touches the host.** It took the sandbox
    path and was refused fail-closed: `sandbox unavailable: the sbx
    daemon is not running`. The harness HOME cannot see sbx, and the
    real sbx reports `not signed in to Docker`. A positive in-sandbox
    run waits on the PE's `sbx login` (attended).
  - **`update_schedule`** (the AI tool) has not been run yet (attended).
- **#22 — pass.**
  - Replacing `$R/bin/daemoneye` with the 2.19.0 binary (`cp` + `mv`)
    left the daemon's `/proc/<pid>/exe` as `… (deleted)`.
  - Both jobs kept succeeding afterwards (19:48:05, 19:48:10), each
    spawning a new shell host.
  - `daemon.log` logged the warning once: `the daemon binary at
    /tmp/de48-live/bin/daemoneye has been replaced on disk; new shell
    hosts still run the old one — restart to pick up the new one`.
  - `doctor` showed `WARN daemon: running a replaced binary`, fix
    `daemoneye restart`.
  - A forced shell-spawn failure (`not_started`) was not provoked live;
    the unit tests cover it.
- **Carried follow-up, reproduced live.** The `inherit` job's
  sandbox-unavailable refusal was recorded as
  `scheduled_job_finished … outcome: failed`, not `not_started`. This is
  the sandbox shell-open follow-up in § 3.
- **#24 — pass.** `create_agent` on the existing `m48probe`, with
  `description` only:
  - the panel diff was `+1 -1`;
  - the file kept its leading comment and `read_namespaces`;
  - the result was `Agent 'm48probe' updated: description`;
  - `agent_write` (`op: update`) was logged.
- **#23 — pass.** `write_script` for `m48-probe.sh` logged
  `script_write` (`session`, `script`, `run_with_sudo: false`).
- **The real HOME.** One harness `doctor` call ran without `HOME=$R`,
  and its `ensure_dirs` rewrote the generated
  `~/.daemoneye/etc/config.schema.json` with the 2.20 schema. Nothing
  else changed: `config.toml`, and `sre.toml` (35251 bytes, mtime
  2026-12-10), are untouched, and there is no seed file.

**Attended, still to run:** #26 sudo routing, #14 the auto-turn chain,
#19 escapes in a real terminal, #25 `update_schedule` and the positive
in-sandbox run.

### Update — 2026-12-13 (live checks, attended)

Same harness. The PE was attached to the chat in a real terminal.

- **#26 — pass.**
  - The model opened s2 and s3 and ran `sudo id -u` with `shell: "s3"`.
    The PE approved and typed the password once, and the result was `0`.
  - `sudo id -un` was then sent with no `shell`. It routed to s3, not s2
    (the default), and returned `root` with no second password prompt.
  - The events show `command … shell: s3` for both. The
    `command_approval` and `command` records of the second call carry
    the same timestamp (20:28:13).
- **#14 — pass.** The harness ran with `[chat] max_auto_turns = 2`.
  - **The chain.** A `wait: false` `sleep 15; echo chain-step` ended the
    turn. Each completion woke the idle chat (`⚙ auto-turn —
    [Auto-turn] [Background Task Completed] arrived …`), and the model
    started the next step. After two auto turns, the third completion
    gave exactly one `Auto-turns are paused after 2 in a row; type a
    message to resume.`, and no third turn.
  - **The typed reset.** A typed turn restarted the chain (s7). It ran
    two more auto turns (s8, s9), then printed the second pause line.
  - **The first attempts failed for harness reasons:**
    - the background command's approval timed out unanswered;
    - `[sandbox] enabled` would have refused the chat sandbox (sbx not
      signed in), so the sandbox was turned off for the rest of the
      run;
    - the cap of 5 shells per owner (see the findings below).
- **#19 — pass.** GLM drops ESC bytes from its own output. It received
  them in a `read_file` result but answered with the visible residue
  only, which exercises nothing.
  - **The stub model.** A stub OpenAI-compatible model on 127.0.0.1
    (`[models.esc]`, chosen with `/model esc`) streamed a reply holding:
    an SGR red, OSC 0 title, OSC 52 clipboard, `CSI 2J`, `CSI 1;1H`,
    SGR bold+underline, `ESC c`, and a 24-bit SGR.
  - **What rendered** (`capture-pane -e`):
    - red, bold+underline and truecolor became cell attributes;
    - every other escape left only blank space, with no `[31m`-style
      residue;
    - the pane title stayed `pinky`.
  - **The PE confirmed in a real terminal:** no title change, the
    clipboard was not written, and the screen did not clear.
- **#25 — still open:** the `update_schedule` tool, and a positive run
  inside a sandbox (that needs `sbx login`).

**Findings (§ 3 candidates; none is an M48 regression):**
- **F1 — `schedule cancel` from the CLI loses to a running daemon.**
  Reproduced live: both probe jobs printed `Cancelled job …` and were
  back to `pending` at the next run. This is the carried follow-up.
- **F2 — a background run's host shell is never closed.** A `wait:
  false` run on the host keeps its dedicated shell after the completion
  notice; only sandboxed runs close it (`dispatch_background.rs`, the
  `if sandboxed` branch). An auto-turn chain therefore fills the cap of
  5 shells per owner after three steps. The behaviour predates M48;
  auto-turns made it reachable.
- **F3 — `close_shell` frees no slot for minutes.** The cap
  (`registry.rs`, the owner-key count) counts exited records until
  `reap_exited` runs on the maintenance tick, after `exited_retention`
  (300 s). Closing s4–s6 still left the next launch refused more than
  5 minutes later. Raising `shells.max_per_owner` live let the check
  continue.
- **F4 — a restart into an incompatible binary leaves no daemon.**
  After the #22 swap, `$R/bin/daemoneye` was the 2.19.0 binary.
  `daemoneye restart` passed its preflight under the running 2.20 config
  check. The 2.19.0 successor then failed to load the 2.20 config (it
  fell back to `anthropic`, which has no API key), so the old daemon had
  exited and no daemon was left. The failure was recorded in
  `var/run/restart-failed`, and the reconnected chat reported it once a
  daemon was started again. An edge case; the old daemon cannot wait
  for its successor, because the successor needs the flock.

- **#25 `update_schedule` — pass.**
  - Asked to set `m48-host-job` to `inherit`, the model called
    `list_schedules` and then `update_schedule`.
  - The approval panel read `⚙ AI wants to schedule: m48-host-job (every
    1m)` / `Action: script: whereami.sh; sandbox: host → inherit`.
  - On `y`, the store holds `m48-host-job inherit`.
  - The event `schedule_updated` (`old: host`, `new: inherit`,
    `session`) was logged. The CLI change earlier logged `via: cli`.
  - The result was `Updated job 'm48-host-job': sandbox host → inherit`.
  - Cosmetic nit: the heading says "schedule" for an update, and an
    empty `⚙` label line sits above `Approve?`.

- **#25, in-sandbox run — pass.** The PE ran `sbx login`.
  - **The sbx contract:** `DAEMONEYE_SBX_LIVE=1 cargo test --test
    sbx_live -- --ignored` passed (`1 passed … 28.27s`), with no
    sandboxes left over.
  - **The harness.** The daemon was restarted with `[sandbox] enabled`
    and an `sbx` PATH wrapper using the real HOME. The real daemon has
    no `[sandbox]` and `sbx ls` was empty, so the startup sweep had
    nothing else to touch.
  - **The `inherit` job** (`m48-host-job`, after `update_schedule`) ran
    in the sandbox: `WHEREAMI
    host=de-ghost-d8073caa-d33a-4f75-a3d0-1c75db718833
    harness_root=absent`.
  - **The `host` job** (`m48-inherit-job`, after `schedule set`) ran on
    the host in the same minute: `host=pinky harness_root=visible`.
  - **Teardown.** The sandbox was gone afterwards (`sbx ls`: no
    sandboxes).

### Update — 2026-12-13 (harness torn down; issue comments held)

- **Harness torn down.**
  - Stopped: the harness daemon, its five shell hosts (s2, s3, s7–s9),
    the private tmux and the stub model.
  - Removed: `/tmp/de48-live`. No `HOME=/tmp/de48-live` process is
    left, and `sbx ls` is empty.
  - The real HOME: only `etc/config.schema.json` changed (see above),
    and `sre.toml` is 35251 bytes with no seed record.
- **Issue comments are held until 2.20.0 is pushed** (PE). The drafted
  closing comments for #14, #19, #20 and #22–#26 are in
  `issue-close-comments.md`. They are posted, and the issues closed,
  only after the release push.

### Update — 2026-12-13 (follow-ups filed)

The PE agreed the dispositions, and the follow-ups were filed from
`follow-up-issues.md`:
- **#27** — background host shells hold the per-owner cap (F2 + F3).
  For an early M49 phase or a 2.20.1 patch.
- **#28** — the `schedule cancel` / `delete` CLI loses to a running
  daemon (F1).
- **#29** — a sandbox-unavailable refusal is recorded as a failed run,
  not `not_started`.
- **#30** — the three escape-parser text-residue gaps.
- **#31** — `restart` into a binary that cannot load the config leaves
  no daemon (F4).
- **#32** — the `update_schedule` panel wording and its empty `⚙`
  line.

### Review verdict — 2026-12-13

- **Verdict:** escalated
- **Bounces:** none
- **Executor:** Claude Code (direct), with the PE at the keyboard for
  the attended live checks
- **Scope deviations:** none. The #14 background-TUI-watch live check
  was not run; the PE accepted its unit tests.
- **Calibration:** the order-rule fold (WORKFLOW.md pre-dispatch check,
  rule 9), signed off by the PE.
