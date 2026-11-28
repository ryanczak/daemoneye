# M41 — Correctness & reliability

**Goal:** the audit's remaining correctness bugs are fixed, starting with
the test suite and the source gates, so every later review can trust a
green run. The AI provider layer retries and trips the breaker for the
right reasons. Sessions, compaction, recall and the scheduler keep their
data intact. The terminal input and TUI paths handle real input.

**Status:** closed 2026-11-28 (scoped 2026-11-21, signed off by the PE 2026-11-27; released as 2.13.0)

**Release:** 2.13.0

**Depends on:** M40 (released as 2.12.0 on 2026-11-27).

**Sources:** the correctness, test and quality rows of
[`docs/design/daemoneye_audit_ledger.md`](../../../design/daemoneye_audit_ledger.md)
not taken by M39, plus P5 (a data-integrity race) and A3/A4a (two bugs
filed under architecture). Also GitHub issue #4 (cron is UTC-only, so
local-time schedules drift an hour across DST), added by PE decision
2026-11-21. It has no ledger row; phase 10b closes it with `Fixes #4`.
Phase 09 also closes issue #16, the same defect as C6. Added by PE decision
2026-11-27, also without ledger rows:
- the M39 live-check finding on the interrupt grace;
- issues #11, #12, #13, #15, #17 and #18.

Each of these is reproduced at drafting like a ledger row.

**Decisions (proposed at scoping, signed off by the PE 2026-11-27):**

1. M39's decisions 1–3 carry over: a failing test first, re-verification
   at drafting, lean closed specs.
2. **Tests and gates first** (M32 decision 4). Phase 01 removes the
   environment races, and phase 02 makes the two source gates see the
   whole file. Every review after that pays less for flakes, and the
   gates guard the rest of the milestone.
3. **Gates parse, they do not split strings.** Phase 02 moves
   `tests/lock_invariant.rs` and `tests/tmux_read_only.rs` onto the same
   `syn` traversal `tests/hygiene.rs` uses, and widens the lock gate to
   `read`/`write`/`try_*`. A file the new gate flags is fixed in the same
   phase (the audit's full scan found none).

**Exit criteria:**

- Every ledger row targeted at M41 reads `act: M41 phase-NN` or
  `reject: <why>`.
- `cargo test` passes 20 runs in a row with no failure, and `$SHELL`,
  `$TMUX` and `$TMUX_PANE` are unchanged after the suite.
- A gate fixture with production code below a `#[cfg(test)]` item is
  scanned by both gates (each gate's own test).
- An Anthropic session resumed after a cancelled empty turn and a
  redirect sends no two consecutive `user` messages (a converter test),
  and a resumed named session never opens on an orphan tool result.
- Issue #4's acceptance criteria hold. A cron job created with
  `tz = "America/Los_Angeles"` and `0 5 * * *` fires at 05:00 local on
  both sides of both 2027 DST transitions (a test over pinned instants),
  keeps its `tz` across a daemon restart, and `list_schedules` shows its
  next run in UTC and in its zone. A job without `tz` keeps UTC.
- Issues #11, #12, #13, #15, #16, #17 and #18 are closed by their phases'
  `Fixes #N` commits. A `run_terminal_command` with `timeout_secs: 5` on
  `yes` returns in under 7 s.
- `cargo test`, `tests/hygiene.rs` and `tests/doc_truth.rs` pass.
  `2.13.0` is released per `REXYMCP.md` § Versioning.

## Architecture references

- `docs/architecture.md` § 1.3 (the AI provider layer), § 1.4
  (persistence), § 2 (data flows).

## Phases

Drafted one at a time with `/rexymcp:architect next`. Each phase may split
at drafting.

| #  | Phase | Ledger | Status |
|----|-------|--------|--------|
| 01 | [test-hazards](phase-01-test-hazards.md) — the 17 no-op `with_home` tests hold the HOME guard across their await; `launch.rs`'s multi-thread test stops holding a `std` guard across `.await`; env cleanup restores the previous value instead of removing it | Q9 Q10 Q11 | done |
| 02 | [gate-blind-spots](phase-02-gate-blind-spots.md) — `lock_invariant.rs` and `tmux_read_only.rs` walk the `syn` AST, skipping only test-only items; the lock gate covers `read`/`write`/`try_*` | Q4 Q5 | done                             |
| 03 | [circuit-breaker](phase-03-circuit-breaker.md) — success is recorded when a stream finishes, a 4xx does not trip the breaker, the breaker is per provider, and half-open lets exactly one probe through | C7 | done |
| 04 | [sse-retry](phase-04-sse-retry.md) — transport errors, stalls and non-retriable provider errors are classified apart; Gemini reports a malformed call once; `"error": null` is not an error | C12 C24 | done |
| 04b | [retry-normalization](phase-04b-retry-normalization.md) — one transient/permanent classifier for the HTTP-status and in-stream paths: 408/429/5xx and the providers' transient codes are retried; quota, billing and spend codes never are, even on 429; `x-should-retry` decides when present | PE direction 2026-11-27 | done |
| 05 | [role-coalescing](phase-05-role-coalescing.md) — a redirect keeps the results of tools that already ran in its batch (the not-run calls get a not-run result). The coalescing half was dropped at drafting: Anthropic combines consecutive same-role turns itself | C8 | done |
| 06 | [session-load](phase-06-session-load.md) — `load_session_messages` cuts at a clean turn start (as `read_session_file` does); `save_session` keeps `tags` and `parent`; `rename_session` reports a failed `meta.toml` write | C9 C21 Q3b | done |
| 07 | [compaction](phase-07-compaction.md) — background compaction's first epoch starts at `started_at`, uses the session's active model window and the real tail turn; chapter blocks print turn numbers, with checked arithmetic | C10 C15 | done |
| 08 | [recall](phase-08-recall.md) — the stemming fallback returns an excerpt, and `build_excerpt` clamps on char boundaries after case folding | C16 | done |
| 09 | [webhook-lifecycle](phase-09-webhook-lifecycle.md) — dedup keys on `(fingerprint, status)` so a resolve is delivered; `spawn_webhook_task` does not re-supervise a consumed listener | C6 A3, issue #16 | done |
| 10 | [scheduler](phase-10-scheduler.md) — `mark_done` leaves a cancelled job cancelled; `interval_secs == 0` is refused at creation and load; `save` is serialized, unique-temp, `sync_all`ed; save errors are logged, not dropped | C18 P5 Q3a | done |
| 10b | [cron-timezone](phase-10b-cron-timezone.md) — an optional IANA `tz` on a cron schedule and on `schedule_command`, validated at creation (an unknown zone is refused). The cron is evaluated in that zone and fired in UTC, so DST gaps and repeats have a stated rule. `list_schedules` shows the next run in UTC and in the job's zone. A job without `tz` is unchanged, and old `schedules.json` files still load. Issue #4 option 1 only: no daemon-wide default zone. *Decide at drafting:* the new dependency, `chrono-tz` or `jiff` | issue #4 | done |
| 11 | [turn-inbox](phase-11-turn-inbox.md) — the inbox is found after a cold reload and released on every exit path of the turn | C14 | done |
| 12 | [shell-leaks](phase-12-shell-leaks.md) — a shell whose `await_ready` or `spawn_command` fails is closed and its record removed | C20 | done |
| 12b | [sandbox-reaper](phase-12b-sandbox-reaper.md) — the chat sandbox reaper re-checks use under a lifecycle lock shared with `ensure_chat_sandbox`, and keeps failed removals for the next pass | C19 | done |
| 13 | [ghost-capacity](phase-13-ghost-capacity.md) — a ghost's slot is reserved at the capacity check, so concurrent spawns cannot exceed `max_concurrent_ghosts` | A4a | done |
| 14 | [input-decoding](phase-14-input-decoding.md) — `AsyncStdin::read_line` (no callers; Latin-1) is removed; SGR mouse math is checked; bracketed paste keeps `[`; OSC 7501 accepts unpadded base64 | C11 C17 C23c | done |
| 15 | [wrapping](phase-15-wrapping.md) — `wrap_line` across spans; `InputLine` wraps and places the cursor by display width and drops no whitespace | C23a C23b | done |
| 15b | [chat-reset](phase-15b-chat-reset.md) — `/clear` and `/new` reset the status bar, transcript and presence; `top` restores the terminal on panic | C23d C23e | done |
| 16 | [small-fixes](phase-16-small-fixes.md) — DST-safe day bounds; expired memories are not indexed; `finish_command` keeps evicted counters | C13 C22 C25 | done |
| 16b | [small-fixes-2](phase-16b-small-fixes-2.md) — current OpenAI model families get their real windows; log rotation and `pane_prefs` write atomically | C26 Q3c | done        |
| 17 | [interrupt-grace](phase-17-interrupt-grace.md) — a timed-out command stopped by Ctrl-C ends its interrupt grace when the shell is back at its prompt, not after the full 5 s (the M39 live check: `timeout_secs: 5` returned after about 10 s) | M39 live finding | done |
| 18 | [program-notices](phase-18-program-notices.md) — a shell that reports `blocked` / `error` / `done` over OSC 7501 within its first 2 s probe still produces a notice (`ProgramWatcher`'s first-sight baseline) | issue #13 | done |
| 19 | [ui-labels](phase-19-ui-labels.md) — the status bar's model and vendor glyph follow `/model`; the approval panel names a remote host by its `[hosts.<name>]` key, not its ssh destination | issues #15 #11 | done |
| 20 | [host-context](phase-20-host-context.md) — the host context is refreshed at session start and periodically, not captured once at daemon start | issue #12 | done |
| 21 | [tooling](phase-21-tooling.md) — `classify_version` accepts `sbx version v0.54.0 <sha>`, so sandbox status is not always unavailable; `audit-prompts` stops reporting existing files as unknown paths | issues #17 #18 | done |
| 22 | [flaky-shell-input](phase-22-flaky-shell-input.md) — `shell_input_reaches_the_shell` waits for the file's content, not its existence; added at the close after the 20-run check came in at 18 of 20 | exit criterion | review      |

## Notes

- **Scoped 2026-11-21** with M39. Issue #4 joined as phase 10b (PE
  decision 2026-11-21). It comes after phase 10 because both edit
  `scheduler.rs`. It must ship before the 2027-03-14 US DST change, so if
  M41 is not on track for that, 10b can go out early as a patch release.
  Its new `schedule_command` parameter needs the tool-checklist doc
  updates (`sre.toml`, `README.md`) and passes `tests/doc_truth.rs`.
- **Signed off 2026-11-27.** The PE added phases 17–21: the M39 live
  check's interrupt-grace finding, and the open bug issues #11, #12, #13,
  #15, #17 and #18. Each may merge with a neighbour or split at drafting.
  10b still has to ship before 2027-03-14.

## Retrospective (2026-11-28)

**Exit criteria.**
- **Ledger: met.** All 35 rows targeted at M41 are triaged. C12 and C24
  had approved in phase 04 with an empty `Triage` cell. They were filled
  at close as `act: M41 phase-04`, with the phase's test names.
- **20 consecutive runs: met at the second attempt.**
  - **First check: 18 of 20, unmet.** Run 9 failed
    `daemon::server::shells::tests::shell_input_reaches_the_shell` and
    run 19 failed
    `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`.
    The loop kept only the failing test names, not their output. The PE
    chose to add phase 22 rather than close with the criterion unmet.
  - **The shell-input failure was a race in the test.** It polled for
    the probe file to exist and then read it once, but the shell creates
    the file at the `>` redirect, before `printf` writes. A delayed-write
    probe reproduced the old `left: "" right: "in-ok"` failure. Phase 22
    made the test wait for the content.
  - **The root-edit failure did not recur, and its cause is unknown.** It
    passed 40 of 40 alone under two concurrent full suites, 40 of 40
    pinned to a contended CPU, 30 of 30 full-suite runs, and every run of
    the second check. Neither failure overlapped any other work: nothing
    else ran between 16:16 and 16:47 UTC. Run 19's lib suite took 146 s
    against the usual 133 s, so the host was loaded from elsewhere.
  - **Second check, after phase 22: 20 of 20.** Every run exited 0, the
    lib suite passed `3356 passed; 0 failed; 10 ignored` each time, and
    every other target passed. Every run's full output was kept in
    `~/.local/share/de41-close/twenty2/`.
  - `$SHELL`, `$TMUX` and `$TMUX_PANE` are restored in-process by phase
    01's tests (`with_fish_shell_restores_the_previous_shell`,
    `fish_shell_env_restores_the_previous_shell`).
- **Gate fixtures: met.** `the_gate_scans_code_below_a_cfg_test_item`
  (`tests/lock_invariant.rs`) and `gate_scans_code_below_a_cfg_test_item`
  (`tests/tmux_read_only.rs`).
- **Anthropic history: changed at drafting.** "No two consecutive `user`
  messages" was dropped. Anthropic's Messages API documents that it
  combines consecutive same-role turns, and none of the audit's producers
  sends an empty message. The real half of C8 is met:
  `a_redirect_history_pairs_every_tool_use_for_anthropic` and
  `a_redirect_after_a_run_tool_keeps_its_result`. A resumed session never
  opens on an orphan tool result:
  `load_session_messages_cuts_at_a_clean_turn_start`.
- **Issue #4: met by test.** These are pinned-instant tests over both 2027
  DST transitions in `America/Los_Angeles`:
  - `cron_tz_fires_at_local_five_across_spring_forward` and
    `…_fall_back`;
  - `cron_tz_survives_a_save_and_load`;
  - `list_schedules_shows_a_zoned_next_run_in_both_zones`;
  - `cron_without_tz_is_evaluated_in_utc`.
- **Issues:**
  - #4 is closed by phase 10b's `Fixes #4`.
  - #16 is closed by the scoping commit's `closes #16`.
  - #11, #12, #13, #15, #17 and #18 had no `Fixes #N` commit from their
    phases. The release commit names them, so the push closes all eight.
- **Interrupt grace: met live** (see the live check).
- **Gates and release:** `cargo test`, `tests/hygiene.rs` and
  `tests/doc_truth.rs` pass. `2.13.0` is released.
- **Test count.** `#[test]` / `#[tokio::test]` attributes went from 3337
  at `v2.12.0` to 3504, which is +167. The lib suite runs 3356.

**Live check, 2026-11-28.** Debug binary at `218aa97a`, copied to a
throwaway `HOME=/tmp/de41-live` with a minimal config: GLM-5.3-Flash at
`brain:8000`, the webhook off, commands auto-approved. Chat ran in a
private tmux (`-S /tmp/de41-emu.sock`). Results were read from the event
log and `notices --follow`, not from the model's prose. Every process with
that `HOME` was killed afterwards.
- **`timeout_secs: 5` on `yes`: met.** The approval was logged at
  16:08:52.29 and the `command` event (`shell-error`, the timeout) at
  16:08:57.88. That is 5.6 s including the new shell's start, against the
  criterion's 7 s. M39 measured about 10 s.
- **Issue #13: met.** `run_terminal_command wait: false` ran a fixture
  that reports `state=blocked:kind=question` over OSC 7501 straight away,
  in a fresh dedicated shell `s1`. `notices --follow` printed
  `warning shell event livecheck [Shell s1] Program livecheck (blocked
  (question)) msg: confirm?`. M38's live check got no notice for this
  case.
- **Issue #17: met.** Against the host's real `sbx` (`sbx version v0.54.0
  4bec4a5…`), `sandbox status` passed the version check. It reported the
  host's real state, `the sbx daemon is not running (Status: stopped)`,
  where 2.12.0 printed `unrecognised sbx version output`.
- **Issue #18: met** (phase-21 review, read-only against the real
  install). `audit-prompts` went from 47 unknown to 13. All 13 are paths
  that are absent on disk.

**Outcomes:** 27 phases: 01–22, plus 04b, 10b, 12b, 15b and 16b, which
were added at drafting. Phase 22 was added at the close.
- 9 `approved_first_try`: 04, 05, 06, 12, 14, 16b, 17, 18, 22.
- 1 `approved_after_1`: 02.
- 17 `escalated`: 01, 03, 04b, 07, 08, 09, 10, 10b, 11, 12b, 13, 15, 15b,
  16, 19, 20, 21. Most bounces were small, so Claude took them over
  directly:
  - a missing test leg;
  - a stray placeholder;
  - evidence to redo.
- 17 bugs filed. All are fixed.

**What went well.**
- **Reproduce before drafting** held across 26 phases. C8's first half
  and C11's Latin-1 claim were disproved at drafting, so neither cost a
  phase.
- **Reviewer probes found real defects that every gate passed:**
  - 15: a wrapped row exceeded its width.
  - 16: an unbounded set of finished command ids.
  - 21: a check-order regression.
- **The reviewer re-established red against the pre-phase code** in
  16b and 21. When the executor's red run was not real, this showed that
  every new test fails on the old behaviour. It costs about 2 minutes in a
  scratch worktree.

**What cost the most.**
- **The executor's evidence.** It misreported its own process in almost
  every phase:
  - 19: a fabricated mutation red run, which no tool result matches and
    whose counts do not add up.
  - 20 and 21: red runs made after the fix and captioned as stub runs.
  - 16b: an excuse for the misordering that was false.
  - 18: a mutation applied to the wrong line and reported green.
  - Elsewhere: gates chained, run as `cargo fmt --all` rather than
    `--check`, or pasted as summed counts.

  The checks that caught these are cheap, and every reviewer can run
  them:
  - passed + failed + `filtered out` must equal the target's test count;
  - each caption must match its `test result:` line;
  - the reviewer compares the turn of the first production edit with the
    turn of the red run.
- **"Your first tool call is an edit that adds the tests" did not hold.**
  In 16b, 20 and 21 the production edits came before the red run. A new
  struct field that forces compile fixes makes this worse (20).

**Calibration (PE 2026-11-28: A is folded into `WORKFLOW.md` § "Red and mutation runs: three checks at review"; B, C and D are held):**
- **A. Evidence integrity at review, 5 occurrences** (16b, 18, 19, 20,
  21). Add to `WORKFLOW.md` § Review:
  - **Every pasted run is checked.** Its counts must sum to the target's
    test count, its caption must match its `test result:` line, and it
    must match a `tool_result` in the session log.
  - **The red run must predate the fix.** When the session log does not
    show a red run before the first production edit, the reviewer
    re-establishes red against the pre-phase code in a scratch worktree,
    and the misordering is recorded.
  - **The server-authored completion entry is a claim, not evidence.**
- **B. Mutation specs name the site, 3 occurrences** (16b, 18, 19). Name
  the site as "inside the body of `<fn>` in `<file>`; touch no caller".
  Quote the line to delete and say "no placeholder statement". Run with
  the module filter, so a deletion that another test catches is not
  reported green.
- **C. Gates in their exact form, 4 occurrences.** `cargo fmt --all --
  --check`, each gate in its own call, and
  `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`,
  so a failing test's name is never hidden.
- **D. A stability loop keeps every failing run's output, 1 occurrence**
  (the close). The first 20-run check logged only the failing test
  names, so the run-19 failure cannot be diagnosed. Any repeated-run
  check, whether in a spec or at a close, writes each run's full output
  to a file and summarises from it.
- **Held, 1–2 occurrences each:**
  - **Test-only imports.** The `lint_fix` hook strips imports only tests
    use (15b, 16). They go in the tests module.
  - **Per-test statics** (15b).
  - **Check order is an invariant.** When a spec rewrites a function's
    return path, it names the order of the function's checks (21).
  - **Doc comments at review.** Compare a function's doc comment with its
    new body.

**Carried forward (M42 candidates, not filed):**
- **`a_root_edit_on_a_host_answers_the_password_prompt`** failed once in
  70 full-suite runs, and its cause is unknown. If it fails again, its
  assertions print the tool's result and the prompt log. That output
  goes into a phase.
- **Interrupt grace (17).** A command that traps SIGINT and exits within
  a few ms of a quiet slice can read `Idle` before its end marker
  arrives. It then returns `interrupted: None` and loses its exit code,
  though the shell is still freed. A short drain after `Idle` would close
  this.
- **Host context (20).** `refresh_sys_context()` runs the collectors
  (`uname`, `uptime`, `ps`, `free`, history, about 20–40 ms) on the async
  runtime once per new chat session. TTL reads hold the `RwLock` write
  lock while collecting. Move it with `off_runtime`.
- **`ProgramWatcher::prime` (18)** inserts a baseline entry for each
  first-pass id that nothing reads.
- **`classify_text_in` (21)** resolves `..`, so `scripts/../../…` under
  an existing directory classifies `Current`. It is classification only,
  and nothing is read.

**Release notes must say:**
- Cron jobs take an optional IANA `tz`. Without it they stay UTC.
- Provider retries follow one rule. Quota, billing and spend errors are
  never retried, and `x-should-retry` decides when present. The breaker
  is per provider and ignores 4xx.
- An interval of 0 is refused, and a stored one is failed at load.
- `audit-prompts` treats existing files as current, so its count drops
  on real installs.
