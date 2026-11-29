# M42 — Performance & concurrency

**Goal:** the daemon's async runtime stops doing blocking work. The tmux
poller, the event log and the memory index run off the Tokio workers.
SQLite stops dropping writes under contention. Global locks are not held
across disk I/O and are taken in one order. The hot paths stop rescanning
from byte 0.

**Status:** closing — every phase is done, and the retrospective was written 2026-11-29. The release waits on the PE's sign-off. (Scoped 2026-11-21, refreshed 2026-11-28, signed off by the PE 2026-11-28.)

**Release:** 2.14.0

**Depends on:** M41 (released as 2.13.0 on 2026-11-28).

**Sources:** the performance rows of
[`docs/design/daemoneye_audit_ledger.md`](../../../design/daemoneye_audit_ledger.md)
(P5 went to M41 as a data-integrity race). Also M41's carry-forwards,
each reproduced at drafting like a ledger row:
- **Host context collected on the runtime** (M41 phase 20).
  `refresh_sys_context()` runs `uname`, `uptime`, `ps`, `free` and the
  history read, about 20–40 ms, on a worker once per new chat session. A
  TTL read holds the `RwLock` write lock while it collects. This joins
  phase 09.
- **`ProgramWatcher::prime` writes dead baseline entries** (M41 phase
  18). It inserts an entry for each first-pass id, and nothing reads it.
  This joins phase 08.
- **The interrupt grace can lose an exit code** (M41 phase 17). A command
  that traps SIGINT and exits within a few ms of a quiet slice can read
  `Idle` before its end marker arrives, so it returns `interrupted: None`
  without an exit code. The shell is still freed. This is a correctness
  bug, not a performance one, so it was proposed as phase 12 below; the PE
  kept it in M42 at sign-off (2026-11-28).

**Decisions (architect proposals at scoping, signed off by the PE 2026-11-28):**

1. **A performance phase states its measurement.** Either a test that
   fails on the old shape (a contention test that saw `SQLITE_BUSY`, an
   offset read that touches only its own line, a scan bounded by `n`) or
   a before/after number captured the same way on both trees. "Should
   be faster" is not a finish condition.
2. **Lock order is written down.** Phase 04 records the global lock order
   in `docs/architecture.md` and a test or debug assertion holds it. Phase
   05 conforms to it.
3. M39's decisions 1–3 carry over, and so does M41's folded review
   check (`WORKFLOW.md` § "Red and mutation runs: three checks at
   review").
4. **No new dependencies.** WAL, `synchronous` and `busy_timeout` are
   `rusqlite` pragmas. Off-runtime work uses `tokio::task::spawn_blocking`,
   `tokio::process` (already in `tokio`) or the existing `off_runtime`
   helper. No benchmark crate: a phase's measurement is a test or a
   number captured the same way on both trees (decision 1).
5. **Every repeated-run check keeps each run's full output** in a file,
   and summarises from it. This came from the M41 close, where a lost
   failure message could not be diagnosed.
6. **tmux is reduced to a terminal the chat client runs in** (PE
   2026-11-29, [`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md)).
   The daemon stops observing tmux. Phases 03–03d replace the drafted
   tmux-cache-offload and bounded-output-wait phases. The P1 performance
   finding closes by removing the code, not by optimizing it.

**Exit criteria:**

- Every ledger row targeted at M42 reads `act: M42 phase-NN` or
  `reject: <why>`.
- With one chat session and four idle panes, the daemon spawns no `tmux`
  subprocess from a Tokio worker thread (a counted test seam or a
  `strace -f` capture in the live check), and no thread sleeps on one.
- Two concurrent memory-index writers both land (a test).
- `cargo test` passes 20 runs in a row with no failure, each run's full
  output kept.
- `src/tmux/` no longer exists, and the daemon starts no `tmux`
  subprocess (decision 6).
- `cargo test`, `tests/hygiene.rs` and `tests/doc_truth.rs` pass.
  `2.14.0` is released per `REXYMCP.md` § Versioning.

## Architecture references

- `docs/architecture.md` § 1.2 (orchestration and the supervised tasks)
  and § 1.4 (tmux integration and persistence).

## Phases

Drafted one at a time with `/rexymcp:architect next`. Each phase may split
at drafting. 02, 03 and 04 are the large ones and are likely to split.

| #  | Phase | Ledger | Status |
|----|-------|--------|--------|
| 01 | sqlite-wal — WAL, `synchronous=NORMAL`, `busy_timeout`; `open_and_reconcile_if_empty` drops its connection before reconciling, and a failed reconcile can retry | P2 | done (escalated) |
| 02 | event-log-writer — `log_event` and the FTS writes go through one background writer; `append_archive_message` takes its offset from the write, not a prior `metadata()` | P3 | done (escalated) |
| 03 | tmux-dead-code — remove the never-sent `PaneSelectPrompt`/`PaneSelectResponse`, the empty ghost "Tmux Session:" line, the dead helpers (`shell_escape_arg`, `sanitize_cmd_for_window`, `extract_command_output`) and `daemoneye schedule windows` | P1 | done |
| 03b | tmux-target-pane — remove the target pane (`pane_prefs`, `SetPane`, `ListPanesForSession`, `/pane`, `/panes`, the startup pane prompt, `Ask`'s pane-pin fields), the remote-host prompt line and the alert overlay | P1 | done (takeover) |
| 03c | tmux-context — the prompt, `get_shell_context` (no `scope`) and memory tags use the daemon's shells only; `cache_format.rs`, `[PANE MAP]`, `[OTHER SESSIONS]` and the pane-referencing seed are deleted | P1 | done (bounced once; takeover) |
| 03d | tmux-poller — remove the 2 s poller, `SessionCache`, the startup session pick, the threaded `cache` parameters, `is_daemon_window` and `detect_session`; `[daemon] tmux_session` and `daemon --session` warn and are ignored | P1 | done |
| 03e | tmux-session-fields — remove `Ask`'s `tmux_pane`/`chat_pane`/`tmux_session`, the session entry's `chat_pane`/`tmux_session`, `SessionCtx.session_name`/`chat_pane` and their threading | P1 | done (bounced once; takeover) |
| 03f | tmux-client-move — the client's tmux calls move to `src/cli/tmux_client.rs` (pane width, session name, truecolor, OSC 7501 passthrough, attach wait, the viewer's `y` copy), `ansi.rs` moves to `src/shell/`, and `src/tmux/` is deleted | P1 | done (bounced once; takeover) |
| 03g | tmux-docs — architect-written: `docs/architecture.md` §§ 1.4, 2.1, 2.2, 4 and the 2.0 note, README's tmux prose, `daemoneye setup` text, CLAUDE.md prose | P1 | done (architect) |
| 04 | lock-order-bus — `Bus::publish` stops holding `publish_lock` and `subscribers` across inline sink I/O; the documented lock order is enforced | P4 | done (hard_fail; takeover) |
| 05 | lock-scope-rest — `attach_brief_for`, `spend::LEDGER`, webhook dedup, and `ShellRegistry` release their locks (`handle_set_pane` was deleted in phase 03b) before disk I/O | P4 | done (bounced once; takeover; `spend::LEDGER` rejected, see the phase doc) |
| 06 | seek-and-caps — `read_line_at_offset` seeks; the `edit_file` `edit`/`copy`/`delete` reads refuse a non-regular or over-cap file as `read.rs` does (`PtyShell::run`'s rescan rejected: no production caller) | P6 | done (bounced once; takeover) |
| 06b | shell-log-tail — `read_shell_log` reads only the tail of a large cast before capping | P6 | done (bounced once; takeover) |
| 07 | screen-scrollback — `scrollback_rows(n)` visits at most `n` rows under the mutex | P7 | done |
| 08 | sbx-probe — the program-notices tick reads a sandbox shell's program status from the local backend without an `sbx exec`; `ProgramWatcher::prime` stores no unread baseline entries (M41 carry-forward) | P8 | done (bounced once; takeover) |
| 09 | [prompt-offload](phase-09-prompt-offload.md) — a host-context cache hit takes only the read lock, and a stale entry collects with no lock held; `handle_ask`'s prompt assembly, `handle_refresh` and the ghost prompt run on the blocking pool (M41 carry-forward) | P9 | done (stalled; takeover) |
| 09b | [handler-reads](phase-09b-handler-reads.md) — `handle_status` and the shell list read off the workers, each shell's index loaded once; the unused epoch read goes; `persist_final_turn_history` clones only when compacting | P9 P10 | done        |
| 09c | [memory-tools](phase-09c-memory-tools.md) — the read-only memory and recall tools (`read_memory`, `search_repository`, `recall_context`) run on the blocking pool | P9 | done |
| 10 | [presence-queue](phase-10-presence-queue.md) — a chat client's presence push queue is bounded (`PRESENCE_QUEUE`) and a full one drops; P11's bus-subscriber pruning already holds; its three shell-host items are rejected (not production leaks; see the phase doc) | P11 | done |
| 11 | [hot-loops](phase-11-hot-loops.md) — indexes on `turns_map(session_id)` and `events_map(segment)`; the Gemini first-token check short-circuits; the hostname is read once per process | P12 | done        |
| 11b | [mask-and-sse](phase-11b-mask-and-sse.md) — a `RegexSet` pre-filter lets clean text skip the per-pattern masking scans; `SseBuffer` reads through a cursor instead of shifting per line | P12 | done        |
| 12 | [interrupt-drain](phase-12-interrupt-drain.md) — after the interrupt grace reads `Idle`, a short drain waits for the end marker, so a command that traps SIGINT keeps its exit code (M41 carry-forward) | — | done        |

## Notes

- **Scoped 2026-11-21** with M39. Phase 02 changes when an event is on
  disk, so readers that expect a record right after `log_event` returns
  (the catch-up brief, the notice journal and their tests) need a flush
  point. Settle it at drafting; it may be its own phase.
- **Refreshed 2026-11-28** after M41's close. A spot check against the
  2.13.0 tree confirmed these rows still stand:
  - **P1:** `spawn_cache_poller_task` calls `refresh()` inside a
    `tokio::spawn` loop, and `bounded_output_with` starts two OS threads
    per call.
  - **P2:** the index sets no `journal_mode` or `busy_timeout` pragma,
    so SQLite's defaults apply. `INDEX_RECONCILED_EMPTY` is still a set
    that is never cleared.
  - **P6:** `read_line_at_offset` reads lines from byte 0.
  - **P7:** `scrollback_rows` sets the offset to `usize::MAX` and walks
    every kept row.
  - **P10:** `persist_final_turn_history` makes three `clone()`s.

  **One claim did not hold:** P3's "fsync" is not in `event_log.rs`,
  which opens, appends and closes with no `sync_all`. Phase 02 re-checks
  where the time goes before it moves anything.
- **Masking-reinit flake, measured at phase 11b's review (2026-11-29).**
  `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
  fails often under `cargo test --lib ai::filter`: 10 of 40 runs at
  11b's HEAD, 25 of 40 with the pre-11b `filter.rs`. It passes alone.
  The likely cause is `patterns()`'s lazy init, which checks under one
  lock and writes under another. A test that calls `init_masking(&[])`
  can then race it (`filter.rs:~748`). It is a candidate for a
  test-hazards phase, for the PE to decide at the close.
- **Watch item, not a phase:**
  `a_root_edit_on_a_host_answers_the_password_prompt` failed once in
  70 full-suite runs at M41's close, and its cause is unknown. If it
  fails in a phase's gates, its output goes into a bug.
- **Resolved by phases 03–03g (2026-11-29):** the empty
  `#{pane_activity}` on tmux 3.6 went with the tmux observer. The
  classifier it fed is left without a production caller, and its
  removal is carried to M43.
- **Not carried:** `classify_text_in` resolving `..` (M41 phase 21) only
  affects classification, and nothing is read. It goes to M43 if anyone
  wants it.

## Retrospective (2026-11-29)

**Exit criteria.**
- **Ledger: met.** All 11 rows targeted at M42 are triaged: P1–P4 and
  P6–P12. P5 went to M41 as a data-integrity race.
  - The Verified and Triage cells for P4 and P6–P12 were empty and were
    filled at the close. Each cites its red tests.
  - P1's row had a stray empty column, which was fixed.
  - Five items are rejected, for the PE to confirm:
    - `spend::LEDGER` (phase 05): it is held across its one write by
      design.
    - `PtyShell::run`'s rescan (phase 06): it has no production caller.
    - P11's pump `Arc` cycle, reaper thread and sleep under the shell
      mutex (phase 10): each lives in a per-shell `shell-host` process.
- **No `tmux` from a worker: met, and more than met.** The daemon starts
  no `tmux` subprocess at all (see the live check).
- **Two concurrent memory-index writers both land: met** by
  `memory::index::perf_tests::two_concurrent_index_writers_both_land`
  (phase 01).
- **20 consecutive runs: met at the first attempt, 20 of 20.**
  - The runs were made at `4c8d74fe`. The only uncommitted change was
    the docs-only ledger edit.
  - Every run exited 0. Each lib run was
    `3294 passed; 0 failed; 10 ignored`, all 10 test binaries reported,
    and each took 139–141 s.
  - Every run's full output is kept in `~/.local/share/de42-close/twenty/`
    (decision 5).
  - Both known flakes passed in all 20 runs.**
- **`src/tmux/` is gone: met.** Outside the CLI, the only `"tmux"`
  literals left in `src/` are the config parser's `[execution] backend`
  value and its tests. The client's tmux calls live in
  `src/cli/tmux_client.rs`.
- **Gates and release:** `cargo test`, `tests/hygiene.rs` and
  `tests/doc_truth.rs` pass. `2.14.0` waits on the PE's sign-off.

**Live check, 2026-11-29.**
- **Setup.**
  - The debug binary was built at `4c8d74fe` and run with
    `HOME=/tmp/de42-live` and a minimal config: GLM-5.3-Flash at
    `brain:8000`, webhook off.
  - A private tmux (`-S /tmp/de42-live/emu.sock`) had four panes.
  - The daemon was started from pane `%0` under
    `strace -f -tt -e trace=execve`. Its `TMUX` pointed at the private
    server, so a stray `tmux` call would have found one.
- **The run.**
  - At 14:46:13 local, pane `%1` ran one `ask` turn, and the model
    answered `ready`.
  - At 14:48:54, pane `%2` opened a `chat`, which greeted and was then
    left idle.
  - All four panes then sat idle for 90 s, from 14:49:19 to 14:50:49.
- **Result.**
  - `strace` recorded 17 `execve`s and **0 `tmux`**:
    - 1 was the daemon itself.
    - 8 at each new session were the host-context collection: `uname`,
      `uptime`, `free` and `ps`, each tried in `/usr/local/bin` first.
  - There were 0 execs in the 90 s idle window. 2.13.0's poller spawned
    `tmux` every 2 s.
  - The trace and both pane captures are in
    `~/.local/share/de42-close/live/`.
  - Every process with that `HOME` was killed afterwards, and none was
    left.

**Outcomes.** 22 phases: 01, 02, 03 and 03b–03g, 04, 05, 06, 06b, 07, 08,
09, 09b, 09c, 10, 11, 11b and 12. The drafted `phase-03-tmux-cache-offload`
was superseded by decision 6 and never ran.
- **9 `approved_first_try`:** 03, 03d, 07, 09b, 09c, 10, 11, 11b, 12.
- **12 `escalated`:** 01, 02, 03b, 03c, 03e, 03f, 04, 05, 06, 06b, 08, 09.
  The architect took over each one rather than re-dispatching. Eight bugs
  were filed.
- **1 architect-written:** 03g, the docs.
- **The final failure classes of the 12 escalations:**
  - `spec_bug` 7;
  - `oscillation_stall` 3;
  - `false_completion` 3;
  - `scope_deviation` 2.

  Some phases carry two classes.
- **The last six phases were approved first try in a row:** 09b, 09c,
  10, 11, 11b and 12. All six used statement-of-work docs with a closed
  file list, pre-verified Facts and named gotchas, as did the escalated
  phases before them.
- **Size.** `src/` and `tests/` changed by +3632 / −6882 lines since
  `v2.13.0`. `#[test]` / `#[tokio::test]` attributes went from 3503 to
  3441, because the tmux tests went with the tmux code. The lib suite
  runs 3294.

**Calibration (proposals for the PE; nothing is folded without
sign-off).**
1. **Most bounces were the architect's spec errors.** Seven of the 12
   escalations were `spec_bug`, so the spec was the weak link, not the
   executor. These are the recurring kinds:
   - **An acceptance grep that collides with code that stays.** This
     happened five times:
     - 03b: `PaneInfo\b` also matched `RichPaneInfo`;
     - 03c: `scope?`;
     - 03e: `-w` against a fixture;
     - 08: `or_default` also matched `unwrap_or_default`;
     - 09b: a `spawn_blocking` that already existed.

     Five occurrences is past the "three is a fix" line. **Proposed
     fold** to `WORKFLOW.md` § "Acceptance criteria": every
     "prints nothing" or count grep is run against the pre-phase tree
     at drafting, and the expected post-phase result is reasoned from
     what stays.
   - **A red test that cannot fail.** 06b's trap test passed on the old
     code. The folded M41 review check caught it at review, not at
     drafting.
   - **Fact-sheet errors that cost turns.** Two examples:
     - 12: a helper path that did not exist cost about 50 turns;
     - 09: a `log_event` HOME guard on blocking-pool threads.

     This is data. Both are in the architect's memory notes.
2. **The executor writes the fix before the red run.** In 11 and 11b it
   wrote the fix first, then went back to the stub to produce the red
   result. The reviewer's splice re-run showed both reds were genuine.
   That is two occurrences, which is a trend, not a fold. Watch it in
   M43.
3. **The executor stalled three times** (`oscillation_stall`: 03b, 04,
   09). Each run was close to done when it stalled:
   - **03b:** all three deletions built cleanly. It then read around
     `SessionMode` for its last ~25 turns over a clippy
     `large_enum_variant`, and never edited.
   - **04:** a test callback held its own lock, so the red test hung,
     and the run re-ran it about 45 times.
   - **09:** a `log_event` HOME-guard panic fired on a blocking-pool
     thread.

   This matches the existing memory notes on GLM read paralysis. Taking
   over a near-done stall stayed cheaper than re-dispatching it.

**Carried forward.**
- **The dead pane classifier goes to M43.** It is in M43's README notes.
- **Masking-reinit flake, for the PE to decide.**
  `masking_reinit_applies_a_new_extra_pattern` fails 10 of 40 times
  under `cargo test --lib ai::filter`. It passes alone, and it did not
  fail in the 20 full-suite runs (see above). The likely cause is
  `patterns()`'s lazy check-then-write across two lock acquisitions.
- **Watch item:** `a_root_edit_on_a_host_answers_the_password_prompt`
  (M41). It passed in all 20 close runs, and has not
  failed since M41's one failure.
