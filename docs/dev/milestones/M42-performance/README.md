# M42 — Performance & concurrency

**Goal:** the daemon's async runtime stops doing blocking work. The tmux
poller, the event log and the memory index run off the Tokio workers.
SQLite stops dropping writes under contention. Global locks are not held
across disk I/O and are taken in one order. The hot paths stop rescanning
from byte 0.

**Status:** active (scoped 2026-11-21, refreshed 2026-11-28, signed off by the PE 2026-11-28)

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
| 12 | [interrupt-drain](phase-12-interrupt-drain.md) — after the interrupt grace reads `Idle`, a short drain waits for the end marker, so a command that traps SIGINT keeps its exit code (M41 carry-forward) | — | todo (drafted) |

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
- **Found at phase 03 drafting (2026-11-28), not scheduled:** on tmux 3.6
  `#{pane_activity}` prints nothing, so `RichPaneInfo.last_activity` is
  always `0` and `classify` reports every idle pane as `Idle(0)`. The
  window's activity would fix it but changes idle reporting; PE to
  decide.
- **Not carried:** `classify_text_in` resolving `..` (M41 phase 21) only
  affects classification, and nothing is read. It goes to M43 if anyone
  wants it.
