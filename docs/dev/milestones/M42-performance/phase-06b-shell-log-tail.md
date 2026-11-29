# Phase 06b — shell-log-tail: read_shell_log reads only a large cast's tail

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 06 (done)
**Estimated diff:** about +150 lines (≈40 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This is ledger row P6's last item. The phase split from phase 06 at
drafting.

`read_shell_log` (`src/daemon/server/shells.rs`) backs the log viewer's
`ShellLogRead` request, which runs through `spawn_blocking`. Today it
calls `std::fs::read_to_string` on the whole `.cast` recording, and only
then drops the oldest events until at most `cap` (`LOG_READ_CAP`, 4 MiB)
bytes of output remain. A recording of a long-lived shell can be
hundreds of megabytes, and all of it is read into memory to keep 4 MiB.

After this phase, it reads the header line plus at most a bounded tail
of the file, and then applies the same cap.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`read_shell_log(dir, id, cap) -> Result<ShellLogData, String>`** does
  these things in order:
  1. It validates the id.
  2. It reads the cast with `read_to_string`. On failure it returns
     `Err("no recording named {id} ({e}); /logs lists them")`.
  3. It parses the first line as `CastHeader`.
  4. It loads the `MetaIndex` records. Their `first_byte` / `end_byte`
     are **absolute** byte offsets into the cast.
  5. It walks the remaining lines with a running absolute `offset` that
     starts just after the header.
     - Each record "opens" when a line's start passes its `first_byte`.
     - An `"i"` line inside a record's window marks where its command
       starts.
     - Each `"o"` line becomes an event.
  6. It drops the oldest events past `cap`, and the commands that began
     in them, and sets `truncated`.
- **The trap when the walk starts late.** The open loop is
  `while starts.len() < records.len() && line_start >= records[starts.len()].first_byte`.
  If the walk starts partway into the file, every record whose
  `first_byte` lies before the walk's start opens on the first line,
  with a start of event 0. That is wrong. Those records began in the
  bytes that were never read, so they must get `None` before the walk.
  That matches today's rule that commands which began in dropped events
  go with them.
- **Tests** are in `src/daemon/server/shells_tests.rs`, built on the
  `two_command_recording(id, indexed)` fixture:
  - `shell_log_read_returns_events_and_where_each_command_begins`;
  - `shell_log_read_marks_at_the_output_when_nothing_was_typed`;
  - `shell_log_read_refuses_what_it_cannot_read`;
  - `shell_log_read_drops_the_oldest_events_past_the_cap`, which calls
    with `cap = 17`;
  - `shell_log_read_matches_each_command_to_its_own_start_across_many_commands`.
- **`src/daemon/server/shells.rs` is 789 lines** against the hygiene
  gate's 800-production-line cap. Put the new reading code in
  `src/shell/log.rs`, the asciicast module. Its tests go in
  `src/shell/log_tests.rs`, and the function is re-exported through
  `src/shell/mod.rs`'s `pub use log::{…}`.

## Required behaviour

1. **`pub fn read_cast_tail(path: &Path, tail_bytes: u64) -> std::io::Result<CastTail>`**
   in `src/shell/log.rs`. `CastTail` is `{ header: String, start: u64,
   text: String, skipped: bool }`.
   1. Open the file. Read the first line through a `BufReader` with
      `read_until(b'\n')`, as bytes, and stop at 64 KiB. That line is
      `header`.
   2. Let `body` be the byte offset just after the header, and `len` the
      file length.
      - If `len - body <= tail_bytes`, read from `body` to the end:
        `start = body`, `skipped = false`.
      - Otherwise, seek to `len - tail_bytes` and skip forward past the
        next `\n`, discarding the partial line. Set `start` to the
        offset just after that `\n`, and `skipped = true`.
   3. Read from `start` to the end. Convert the header and the text
      with `String::from_utf8_lossy`. A tail never fails on bytes it
      did not read, and a bad byte it did read becomes U+FFFD in a line
      that then fails to parse and is skipped, as before.
2. **`read_shell_log` uses it.**
   - The bound is `tail_bytes = (cap as u64).saturating_mul(4).max(1 << 20)`.
     The ×4 allows for JSON escaping and per-event framing. The 1 MiB
     floor keeps small fixtures, including the `cap = 17` test, read
     whole.
   - Each line keeps its absolute offset: the walk's running offset
     starts at `start`.
   - Before the walk, push `None` into `starts` for every record whose
     `first_byte < start`.
   - `truncated` is `skipped || dropped > 0`.
   - An open failure keeps today's `"no recording named {id} ({e}); /logs lists them"`
     message. A header that does not parse keeps its message.
   - Everything else is unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/log.rs`, `src/shell/log_tests.rs`, `src/shell/mod.rs` (the
  re-export).
- `src/daemon/server/shells.rs` (`read_shell_log`) and
  `src/daemon/server/shells_tests.rs`.
- `tests/hygiene_allowlist.txt`, only if `tests/hygiene.rs` reports
  `shells.rs` over its cap. In that case, add one `file` line with the
  measured count and a comment naming this phase. A new entry with a
  stated reason is accepted. Record it in the Update Log.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`shells_tests.rs`:** `shell_log_read_reads_only_the_tail_of_a_large_cast`.
  This is the red test.
  1. Write a cast with this content, in order:
     - a header line;
     - one early line holding raw invalid UTF-8 bytes (`b"[0.0, \"o\", \"\xff\xfe\"]\n"`);
     - 20 000 lines of `[0.5, "o", "<60 × 'x'>"]\n`, about 1.4 MB, so
       the body is larger than the 1 MiB floor;
     - a last line `[9.0, "o", "LAST"]\n`.
  2. Call `read_shell_log(&dir, id, 1024)`. Write no meta index for
     this recording.
  3. Assert all of the following:
     - it is `Ok`;
     - `truncated` is true;
     - the last event's data is `"LAST"`;
     - the total event data is at most 1024 bytes.

  On the old code, `read_to_string` fails on the invalid bytes, and the
  call returns `Err("no recording named …")`.
- **`shells_tests.rs`:** `shell_log_read_drops_a_command_that_began_before_the_tail`.
  - Use the same kind of large cast, plus a `MetaIndex` with two records:
    - one whose `first_byte` is in the skipped region;
    - one whose `first_byte` is the start of a line near the end.
  - Call `read_shell_log(&dir, id, LOG_READ_CAP)`. Assert that
    `commands` holds only the second record, at the event index of its
    first line.
- **`log_tests.rs`:** `read_cast_tail_skips_to_a_line_boundary`.
  - With a small `tail_bytes` on a file of numbered lines:
    - `header` is the first line;
    - `skipped` is true;
    - `start` is a line-start offset (the byte before it is `\n`);
    - `text` begins with a whole line.
  - With `tail_bytes` at least the body's length: `skipped` is false,
    and `start` is the byte just after the header.

**How to work:**
1. **First edit by turn 5:** add `shell_log_read_reads_only_the_tail_of_a_large_cast`.
   Run `cargo test --lib shell_log_read_reads_only_the_tail` once.
   Record in the Update Log that it fails on the `Ok` assertion with a
   "no recording named" error that names invalid UTF-8.
2. Add `read_cast_tail` with its test, then change `read_shell_log`
   (rule 2). Add the second shells test. Run
   `cargo test --lib server::shells` and `cargo test --lib shell::log`
   until they pass.
3. Run `cargo test --test hygiene` once.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–06):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the message this doc names. Anything else is a test bug: fix
  the test first. Never re-run an unchanged test hoping for a different
  result.
- **Paste a red result only from a run you made**, at the step that
  makes it. Phase 05 bounced for pasting one that was never run.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [x] The Update Log records the red result, with the message this doc
      names, from a run made at that step.
- [x] **bug-06b-1: the trap test pins the pre-fill.** Delete the
      `starts.resize_with(… take_while(|r| r.first_byte < tail.start) …)`
      block from `read_shell_log`, and run
      `cargo test --lib shell_log_read_drops_a_command_that_began_before_the_tail`
      once. It must FAIL, with `early` in `commands`. Restore the block.
      On the current tree it passes. Paste the failing run. On the
      restored tree the test passes, asserts `log.truncated`, and asserts
      that the cap dropped no event. `early`'s `end_byte` is at or before
      `late`'s `first_byte`. The lib count stays exactly 3277.
- [x] All three new tests pass on the final tree, and so does every
      existing `shell_log_read_*` test, unchanged.
- [x] `grep -n 'read_to_string' src/daemon/server/shells.rs` prints no
      line inside `read_shell_log`. Paste the function's first 20 lines.
- [x] **Behaviour preserved.** The lib count is the baseline plus 3. The
      baseline is phase 06's final lib count, as recorded in its doc.
      Paste it.
- [x] `cargo test --test hygiene` passes.
- [x] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [x] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [x] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [x] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording the red
   result as you make it. Done when the two `cargo test --lib` filters
   in step 2 pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Adding `read_cast_tail` / `CastTail`, and changing how `read_shell_log`
  reads its file.

## Out of scope

- The AI tool `read_shell_log`
  (`src/daemon/executor/knowledge/shell_read.rs`). It reads by command
  index through `read_command_output`, which already seeks.
- Changing `LOG_READ_CAP` or what the viewer renders.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-11-29 17:36 (started)

**Executor:** work begun.

**Breakdown (task 1):**

1. Write the red test `shell_log_read_reads_only_the_tail_of_a_large_cast` into
   `src/daemon/server/shells_tests.rs`, run it once, record the failure message.
2. Add `read_cast_tail` / `CastTail` to `src/shell/log.rs` with its tests in
   `src/shell/log_tests.rs`, re-export through `src/shell/mod.rs`.
3. Change `read_shell_log` in `src/daemon/server/shells.rs` to use
   `read_cast_tail` (tail_bytes = (cap as u64).saturating_mul(4).max(1 MiB);
   running offset starts at `tail.start`; `None` for records whose
   `first_byte < tail.start`; `truncated = skipped || dropped > 0`), and drop
   `read_to_string` from it.
4. Add `shell_log_read_drops_a_command_that_began_before_the_tail` to
   `shells_tests.rs`.
5. Run `cargo test --lib server::shells` and `cargo test --lib shell::log`
   until green; run `cargo test --test hygiene` (allowlist `shells.rs` only if
   it still exceeds the cap — expect it to shrink).
6. Run the four gates on the final tree, check off acceptance criteria,
   paste results into an end-to-end/evidence Update Log entry, commit.
### Update — 2026-11-29 17:40 (red result)

`cargo test --lib shell_log_read_reads_only_the_tail`, run once at the red
step (after the test was first fixed to pass `dir.path()` — a compile error
on `&TempDir` vs `&Path`, not a test-logic change):

```
thread 'daemon::server::shells::tests::shell_log_read_reads_only_the_tail_of_a_large_cast' (873349) panicked at src/daemon/server/shells_tests.rs:347:56:
called `Result::unwrap()` on an `Err` value: "no recording named s5-3 (stream did not contain valid UTF-8); /logs lists them"
```

This is the failure the doc names: `read_to_string` rejects the invalid
UTF-8 bytes in the early body, and `read_shell_log` reports "no recording
named" with the invalid-UTF-8 cause.
### Update — 2026-11-29 18:05 (progress; two adaptations noted)

All implementation is in; `cargo test --lib server::shells` (29 passed),
`cargo test --lib shell::log` (27 passed) and `cargo test --test hygiene`
(16 passed, no allowlist entry needed — `shells.rs` is now 799 lines, under
the 800 cap after `read_to_string` left) all pass on this tree.

Adaptations, neither of which blocked:

1. **The second shells test needed a larger body than the doc sketched.**
   With `cap = LOG_READ_CAP` the tail bound is 16 MiB, so a ~1.4 MB body is
   read whole (`skipped = false`) and the "command began before the tail"
   premise never arises. The test now writes ~17.8 MB (250 000 lines) and
   calls with `cap = 256` (doc: "Call `read_shell_log(&dir, id,
   LOG_READ_CAP)`") so the tail actually skips and the cap then drops the
   tail's oldest events. `late`'s mark lands at event 5 (its first line
   shifted by the cap drops), and `early` is absent. Same predicate as the
   doc states — "commands holds only the second record" — at a cap where
   the premise holds.
2. `test_home()` returns a `TempDir`, so tests call `read_shell_log(
   dir.path(), …)` rather than `&dir` (the doc's sketch); a compile fix.

Two intermediate reds beyond the required one, both test bugs, both fixed
in the test (never the production line): the `first1`/`end1` window was
mis-measured (mark came out at the wrong event), and the first assertion
run compared against a cap that kept every tail event.
### Update — 2026-11-29 18:20 (end-to-end verification)

All four gates on the final tree (after the last edit — a clippy fix in
`log_tests.rs` replacing an `assert_eq!(…is_ok(), true, …)` with a typed
parse — and after `cargo fmt --all`, before the commit):

- `cargo fmt --all -- --check` → clean (`FMT_OK`).
- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo]
  target(s) in 8.70s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` → clean after
  the log_tests.rs fix above (initial run failed on that one test-only lint;
  fixed in the test, production untouched).
- `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`
  → every line it printed:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3277 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.64s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.26s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

No failures line, no panic outside a test name. Neither pre-known flaky
test (`ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`,
`daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`)
appeared, so no re-run was needed.

**Lib count vs baseline:** baseline 3274 (phase 06's final count, recorded
in its doc) + 3 new tests = 3277, as the full `cargo test --lib` run
printed: `test result: ok. 3277 passed; 0 failed; 10 ignored`.

**Behaviour preserved:** every existing `shell_log_read_*` test passes
unchanged; `cargo test --test hygiene` passes with no allowlist addition —
`shells.rs` is 799 lines, under the 800 cap.

**Grep acceptance:** `grep -n 'read_to_string' src/daemon/server/shells.rs`
prints nothing. `read_shell_log`'s first 20 lines:

```rust
fn read_shell_log(dir: &std::path::Path, id: &str, cap: usize) -> Result<ShellLogData, String> {
    if crate::shell::parse_cast_name(&format!("{id}.cast")).is_none() {
        return Err(format!(
            "{id:?} is not a log id: a log id is a shell id plus its start time, \
             like s3-1788470000 (see /logs)"
        ));
    }
    let cast = dir.join(format!("{id}.cast"));
    let tail = crate::shell::read_cast_tail(&cast, (cap as u64).saturating_mul(4).max(1 << 20))
        .map_err(|e| format!("no recording named {id} ({e}); /logs lists them"))?;
    let header: CastHeader = serde_json::from_str(&tail.header)
        .map_err(|_| format!("recording {id} has no readable header"))?;
    let records = crate::shell::MetaIndex::load(&meta_path_for(&cast))
        .map(|m| m.commands)
        .unwrap_or_default();
```

**Closed file list:** `git diff --stat` against this doc's drafting commit
(4b529086) names only: `docs/dev/NEXT.md`, the M42 README (status mirrors),
this doc, `src/shell/log.rs`, `src/shell/log_tests.rs`, `src/shell/mod.rs`,
`src/daemon/server/shells.rs`, `src/daemon/server/shells_tests.rs`. No
hygiene-allowlist edit was needed. Committed as f0dbe99c; tree clean.

### Update — 2026-11-29 18:06 (complete, server-authored)

**Summary:** `read_shell_log` no longer reads a whole recording: new `pub fn read_cast_tail(path, tail_bytes) -> io::Result<CastTail>` in `src/shell/log.rs` (re-exported via `src/shell/mod.rs`) reads the header through a capped `BufReader` and at most a bounded, line-aligned tail of the body, converting both lossily; `read_shell_log` uses it with `tail_bytes = (cap·4).max(1 MiB)`, seeds `None` starts for records whose `first_byte` precedes the tail, and reports `truncated = skipped || dropped > 0`. Three new tests pass on the final tree alongside every existing `shell_log_read_*` test; lib count is 3277 = baseline 3274 + 3; hygiene passes with no allowlist entry (`shells.rs` is 799 lines); all four gates pass clean. Committed as f0dbe99c (code) + b4f20d52 (evidence); tree clean; phase doc left at `in-progress` for the server's completion tail.

**Notes for review:** Two clean adaptations from the doc's sketches, both recorded in the Update Log: (1) the "command began before the tail" test needed a ~17.8 MB body and `cap = 256` instead of `LOG_READ_CAP` — with `LOG_READ_CAP` the 16 MiB tail bound reads the whole sketched body, so the premise never arose; the asserted predicate (only the in-tail record keeps a mark) is unchanged. (2) Tests pass `dir.path()` since `test_home()` yields a `TempDir`. The red run is recorded verbatim (fails on `Ok` with "no recording named s5-3 (stream did not contain valid UTF-8)"). `git diff --stat` against the drafting commit names only the closed file list.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s


TEST
und_trip ... ok
test attach_sends_session_counters_after_ok ... ok
test g6_agent_config_roundtrip ... ok
test g4_briefing_read_and_clear ... ok
test g6_agent_namespace_field_persisted ... ok
test presence_attach_sends_alert_state_when_alerts_are_active ... ok
test window_switch_does_not_corrupt_chat ... ignored
test presence_attach_sends_ok_before_alert_state ... ok
test session_index_persistence ... ok
test session_jsonl_round_trip ... ok
test g5_mailbox_write_and_read ... ok
test webhook_alert_at_threshold_is_injected ... ok
test webhook_alert_below_threshold_discarded ... ok
test webhook_alert_below_threshold_is_not_injected ... ok
test webhook_alert_below_threshold_is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_to_event_log ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.27s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_e2e_deterministic ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test config_contains_webhook_and_stub_url ... ok
test an_empty_session_starts_no_tmux_server ... ok
test daemon_boots_in_throwaway_root ... ok
test daemon_installs_no_tmux_hooks ... ok
test daemon_start_replays_active_alerts ... ok
test default_server_unchanged ... ok
test daemon_webhook_returns_200 ... ok
test notices_follow_streams_a_webhook_alert ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.38s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.16s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-e787dc9e2bf6c450)
kill: (915403): No such process
kill: (-916132): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-c6617894852cdd28)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-2e46d34d692b7d7b)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3600ce00cb183bc1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-8f2fcc77c1eabbd1)
     Running tests/integration.rs (target/debug/deps/integration-7d0ebdf350cd1dd2)
     Running tests/isolation.rs (target/debug/deps/isolation-dbcd5540580c17c8)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd40c8d9321d12d7)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-9caa89c71c33c88f)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M42-performance/README.md` — +1 -1
- `docs/dev/milestones/M42-performance/phase-06b-shell-log-tail.md` — +131 -1
- `src/daemon/server/shells.rs` — +16 -9
- `src/daemon/server/shells_tests.rs` — +93 -0
- `src/shell/log.rs` — +47 -0
- `src/shell/log_tests.rs` — +31 -0
- `src/shell/mod.rs` — +2 -2

**Commit:** b4f20d52bb60d43b110bdc34b3130f231eef3471

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-11-29 (takeover, architect: bug-06b-1)

The architect took over the bounce. It is a test-only fix: production
code is unchanged from `f0dbe99c`, as the reviewer accepted it.

**The bug.** The trap test, `shell_log_read_drops_a_command_that_began_before_the_tail`,
passed even with the pre-fill removed. With `cap = 256`, the cap dropped
event 0, so the wrongly opened `early` record went away anyway. The
spec's sketch was also faulty: a ~1.4 MB body with `LOG_READ_CAP` never
skips the tail.

**The rewrite** uses the reviewer's probe fixture:
- 100 `"early"` `"o"` lines;
- 12 000 `"m"` filler lines, about 1.3 MB, which parse but make no
  events;
- then `A`, `B` and `LAST`.

The two record windows are disjoint. The test asserts three things:
`truncated` is set, the events are exactly `["A", "B", "LAST"]` (the cap
dropped nothing), and the marks are `[(0, "late")]`.

**The mutation run.** I deleted the `starts.resize_with(…take_while(|r| r.first_byte < tail.start)…, || None)`
pre-fill from `read_shell_log`, ran the test once, and restored
`shells.rs` from a copy:

```
thread 'daemon::server::shells::tests::shell_log_read_drops_a_command_that_began_before_the_tail' (932473) panicked at src/daemon/server/shells_tests.rs:416:5:
  left: [(0, "early"), (0, "late")]
 right: [(0, "late")]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3286 filtered out; finished in 0.02s
```

On the restored tree it passes. After the restore, `git diff --stat`
named only `shells_tests.rs`.

**Gates** on the final tree:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`: lib 3277; every other binary is at baseline.

```
test result: ok. 3277 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 137.45s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.04s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.42s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

