# Phase 07 — compaction

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-27
**Depends on:** 06
**Estimated diff:** ~250 lines
**Tags:** language=rust, kind=bugfix, size=m

## Goal

Close audit rows **C10** and **C15**.

The architect reproduced every defect below on 2026-11-27 with a scratch
test (since reverted). That test drove `run_compaction` on
`make_turn_msgs(32)` with `token_scale: 1e9`, and a session started an
hour earlier:
- epoch 1's `ts_start` was **3600 s** after the session start;
- the acknowledgement read `"…everything before turn 0."` although
  `messages[2].turn` was `Some(14)`;
- a chapter with `covers: Some((1, 4))` and turns 3–40 rendered
  `Chapter 1 (turns 1–4)`;
- a reversed span panicked at `epochs.rs` ("attempt to subtract with
  overflow").

### C10: background compaction

Background compaction is `run_compaction` in
`src/daemon/context/background.rs`. It differs from the synchronous path
(`src/daemon/server/ask_helpers.rs`) in three ways:

1. **Epoch 1 starts at "now".** With no prior epoch, `span_start` falls
   back to `chrono::Utc::now()`. The first epoch's window
   `[now, now)` is empty, so its tally (commands, files, tokens, alerts)
   is always zero. The synchronous path falls back to the session's
   start time; `ghost_ws.rs` falls back to its `started_at`. The session
   start is `SessionEntry.persistence.started_at`.
2. **It ignores the session's model.** It sizes its budget with
   `config.resolve_model(None).context_window()`, which is the default
   model. A session switched with `/model` to a smaller-window model is
   compacted to the wrong budget. The session's model is
   `SessionEntry.active_model`. The synchronous path uses
   `config.resolve_model(session_active_model)`.
3. **The acknowledgement says "before turn 0".** It passes
   `tail_first_turn = 0` to `epochs::compact_with_epochs`, so the
   compacted history's second message reads "Continuing session — the
   context above covers everything before turn 0."
   `src/daemon/context/ghost_ws.rs` passes `0` too. The synchronous path
   passes the turn of `messages[tail_start]`.

### C15: the chapter block in `render_context_block` (`src/daemon/context/epochs.rs`)

1. **A chapter line prints epoch ids as turns.**
   `Chapter {seq} (turns {lo}–{hi})` takes `lo`/`hi` from `covers`. That
   is the range of **epoch sequence ids** the chapter rolled up, not
   turns. A chapter record already carries its real `turn_start` and
   `turn_end`, which `maybe_rollup` sets from the first and last epoch.
2. **The ledger subtracts unchecked.** It folds `e.turn_end - e.turn_start`
   on `u32`. A record with `turn_end < turn_start` (an old or hand-edited
   `epochs.jsonl`) panics in a debug build and wraps in release.

## Required behaviour

1. **Epoch 1 starts at the session start.** A background-built epoch
   with no prior epoch has `ts_start` = the session's
   `persistence.started_at`. Its tally window is `[started_at, now)`.
   With a prior epoch it is still the prior `ts_end`, as today.
2. **The session's model sets the budget.** The background budget comes
   from `config.resolve_model(<the session's active_model>)`. With no
   active model, that is the default model, as today.
3. **The acknowledgement names the real turn.** Every
   `compact_with_epochs` caller (background, ghost, synchronous) ends up
   with "…everything before turn N", where N is:
   - the turn of the first message at or after `tail_start` that has
     one;
   - if no tail message has a turn, `turn_end + 1`.

   Either derive it inside `compact_with_epochs` (dropping the
   parameter) or pass it correctly from each caller; the choice is
   yours. If the signature changes, update the existing
   `compact_with_epochs` test call in `epochs.rs`, keeping its name.
4. **A chapter line prints turns.** The line is
   `Chapter {seq} (turns {turn_start}–{turn_end}): …`, taken from the
   chapter record's own turn fields. It still renders only chapters with
   `covers` set, as today.
5. **The ledger arithmetic is checked.** A reversed span counts 0
   turns (`saturating_sub`), and nothing panics. A normal span counts
   `turn_end - turn_start`, as today.

## Statement of work

**Closed file list:**
- `src/daemon/context/background.rs`: the snapshot carries
  `started_at` and the active model; `run_compaction` uses them.
- `src/daemon/context/epochs.rs`: `render_context_block`, and
  `compact_with_epochs` if you derive the turn there.
- `src/daemon/context/ghost_ws.rs`: its `compact_with_epochs` call.
- `src/daemon/server/ask_helpers.rs`: only if the signature of
  `compact_with_epochs` changes.
- this doc.

**Gotchas:**
- **Reuse the harness in `background.rs`'s test module:**
  - `TestHome`, which takes `test_home_guard` once; never take it
    again;
  - `make_turn_msgs(n)`, whose turns are `i / 2`, so they start at 0;
  - `hermetic_config()`, which makes no model call;
  - `make_test_entry()`.
  - `background_swap_applies_when_unchanged` is the analogue that
    drives `run_compaction` to a swap.
- **Model windows:** `ModelEntry` has a `context_window_tokens:
  Option<u32>` override. Insert a second entry, for example `"small"`,
  into `config.models` with a small override, and set the session's
  `active_model` to it. Build the snapshot through `try_snapshot`.
- **Pin the session start:** set `persistence.started_at` to a fixed
  time an hour before the test runs, and compare epoch 1's `ts_start`
  to it exactly. Read the epochs back with `epochs::read_epochs`.
- **A cut that reaches the swap:** `make_turn_msgs(32)` with
  `token_scale: 1e9` cuts. It is what `background_swap_applies_when_unchanged`
  uses, and the architect's probe with it reached the swap with
  `messages[2].turn == Some(14)`.
- **The model-window test:** use the session ledger's real token scale
  (1.0), not 1e9, so the default window keeps everything and the small
  window cuts.

**Edit order:** steps 2 and 3 each end with `cargo test --lib --no-run`
green.
1. **All six tests first, then one red run.**
   - Your first tool call is an edit adding a test from the table below.
   - Add all six before any production edit. They compile against
     today's code: none of them names a new symbol. A test that would
     need a new snapshot field sets it after `try_snapshot`, or builds
     the snapshot the way the existing tests do.
   - Then run them **once, together**, with
     `cargo test --lib -- background_epoch_one_starts_at_session_start background_compaction_uses_the_session_model_window background_ack_names_the_tail_first_turn ghost_compaction_ack_names_the_tail_first_turn chapter_line_prints_turns_not_epoch_ids ledger_survives_a_reversed_turn_span`.
     It must report **6 failed**, each on its pinned assertion (the
     reversed span on its overflow panic).
   - Paste that one run's failure list and `test result:` line
     verbatim. That single run is the red evidence for all six tests:
     there is no per-test red run to remember later.
   - If a test fails for another reason (no epoch written, a compile
     error), fix the *test* and repeat the run.
2. **The production fixes,** in any order:
   - the snapshot fields;
   - `span_start` and the budget;
   - the acknowledgement turn;
   - `render_context_block`.

   Adding fields to `CompactionSnapshot` means each existing test that
   builds one by hand gains them. That is authorized; keep every test's
   name.
3. **The same command again:** **6 passed**.

**Read limit:** before your first edit, read at most:
- `src/daemon/context/background.rs`;
- `render_context_block` and `compact_with_epochs` in `epochs.rs`.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test (file) | Asserts | Today |
|---|---|---|
| `background_epoch_one_starts_at_session_start` (`background.rs`) | **Setup:** a session whose `persistence.started_at` is T0, an hour ago, with no prior epochs; `run_compaction` on a snapshot that cuts. **After:** epoch 1's `ts_start == T0` | red: `ts_start` ≈ now |
| `background_compaction_uses_the_session_model_window` (`background.rs`) | the same messages are compacted in two sessions: one with `active_model = "small"` (a small `context_window_tokens`), one with no active model. The small-window session's epoch drops **more** messages (`msg_count`; no epoch counts as 0) | red: equal |
| `background_ack_names_the_tail_first_turn` (`background.rs`) | after a background swap, the session's `messages[1].content` contains `before turn N`, where N is the `turn` of `messages[2]`, and does not contain `before turn 0` (pick a cut with N > 0) | red: `before turn 0` |
| `ghost_compaction_ack_names_the_tail_first_turn` (`ghost_ws.rs`) | the same check after `enforce_ghost_working_set` compacts; the existing `compact-session` test there shows the setup | red: `before turn 0` |
| `chapter_line_prints_turns_not_epoch_ids` (`epochs.rs`) | `render_context_block` on a chapter record with `covers: Some((1, 4))`, `turn_start: 3`, `turn_end: 40`: the output contains `(turns 3–40)` and not `(turns 1–4)` | red |
| `ledger_survives_a_reversed_turn_span` (`epochs.rs`) | `render_context_block` on two uncovered epochs, one of them with `turn_start: 9`, `turn_end: 2`: it returns without a panic, and the ledger line counts only the other epoch's turns | red: overflow panic |

## Acceptance criteria

- [ ] **All six tests pass, and the one red run is pasted.** The run
      from edit-order step 1 is pasted **as output** copied from its
      tool result. It reports `6 failed`, and it comes before the
      first production edit. The reviewer finds it in the session log
      by its `test result: FAILED. 0 passed; 6 failed` line, and checks
      its turn against the first edit to a non-test line. **Paste only
      runs you made:** a run described but not in the log is treated
      as fabricated.
- [ ] **One mutation run, pasted as output.** In `run_compaction`, make
      the no-prior-epoch fallback `chrono::Utc::now()` again, using an
      edit. Run
      `cargo test --lib background_epoch_one_starts_at_session_start`
      once. It must fail. Undo the mutation with an edit, then run
      `git diff --stat`. (The test calls `run_compaction` directly, so
      the mutation is on its path.)
- [ ] **No literal-zero acknowledgement turn.** This prints **0** (it
      prints 1 today):
      `grep -c '0, // tail_first_turn' src/daemon/context/background.rs`
- [ ] **No `resolve_model(None)` budget.** This prints **0** (it prints
      1 today):
      `grep -c 'resolve_model(None).context_window()' src/daemon/context/background.rs`
- [ ] **No test removed.** This prints nothing:
      `for f in src/daemon/context/background.rs src/daemon/context/epochs.rs src/daemon/context/ghost_ws.rs src/daemon/server/ask_helpers.rs; do LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-07-compaction.md):$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3254 passed**
      (3248 + 6).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-07-compaction.md)`
      names only files from the closed list, plus the milestone README
      and `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once and separately.

## Spec

1. **Break down.** Write the six tests and run them red together, as in edit-order step 1. Then write
   a numbered task list into an Update Log entry, one line per task,
   each naming the acceptance item it closes. Done when that entry is
   written.
2. **Implement.** Follow the edit order. Done when
   `cargo test --lib --no-run` is green.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**. Done when every item is checked with its evidence
   named.
4. **Capture the evidence.** Run the four gates, once each. Paste into
   a new Update Log entry:
   - each `test result:` line, including the lib suite's;
   - the one red run (`6 failed`) and the mutation run, **as output
     copied from tool results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- Edits to the closed files.
- Changing `compact_with_epochs`'s signature and its callers, keeping
  every existing test's name.

## Out of scope

- **Counting turns inclusively** in the ledger (`turn_end - turn_start + 1`).
  Turns start at 0 in some histories, so "no turns" and "turn 0" are
  ambiguous; this is left as it is.
- **The ledger's "across N epochs",** which counts chapters too.
- **Narrative generation, rollup thresholds, memory extraction.**

## Update Log

<!-- entries below this line -->
