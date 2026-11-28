# Phase 07 — compaction

**Milestone:** M41 — Correctness & reliability
**Status:** in-progress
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

**Edit order:** this is a refined re-dispatch; see the Notes for
executor in the Update Log. Each of steps 1–6 is **one edit**, adding
**one test**. Do not run anything between them. Do not read anything
beyond the facts in § "Facts you need".
1. **Your first tool call is an edit** adding
   `chapter_line_prints_turns_not_epoch_ids` to `epochs.rs`'s test
   module, built on `make_test_epoch`.
2. `ledger_survives_a_reversed_turn_span` (`epochs.rs`), also on
   `make_test_epoch`.
3. `ghost_compaction_ack_names_the_tail_first_turn` (`ghost_ws.rs`),
   copying the setup of `ghost_guard_compacts_structured_only`.
4. `background_epoch_one_starts_at_session_start` (`background.rs`),
   copying `background_swap_applies_when_unchanged`.
5. `background_ack_names_the_tail_first_turn` (`background.rs`), the
   same setup.
6. `background_compaction_uses_the_session_model_window`
   (`background.rs`).
7. **The one red run:** run this once:
   `cargo test --lib -- background_epoch_one_starts_at_session_start background_compaction_uses_the_session_model_window background_ack_names_the_tail_first_turn ghost_compaction_ack_names_the_tail_first_turn chapter_line_prints_turns_not_epoch_ids ledger_survives_a_reversed_turn_span`
   - It must report **6 failed**, each on its pinned assertion (the
     reversed span on its overflow panic). Paste that run's failure
     list and its `test result:` line verbatim.
   - A compile error is not a red run: fix the test, then rerun.
   - A test that fails for another reason is not a red run either, for
     example no epoch written. Fix that test and rerun the same
     command.
8. **The production fixes,** in any order:
   - the `CompactionSnapshot` fields and `try_snapshot`;
   - `span_start` and the budget in `run_compaction`;
   - the acknowledgement turn;
   - `render_context_block`.

   Every existing test that builds a `CompactionSnapshot { … }` by hand
   gains the new fields; that is authorized. Then run the step-7
   command again: **6 passed**.

**Facts you need.** The architect verified all of these on 2026-11-27, so
you do not need to look them up.
- **`EpochRecord`** (`epochs.rs`) has these fields: `seq: u32`,
  `kind: String`, `turn_start: u32`, `turn_end: u32`, `ts_start` and
  `ts_end` (`chrono::DateTime<Utc>`), `msg_count: u32`,
  `narrative: Option<String>`, `tally: EpochTally` (it has `Default`),
  `artifacts: Vec<String>`, and `covers: Option<(u32, u32)>`.
- **`make_test_epoch(seq)`** in `epochs.rs`'s test module returns an
  `epoch` with turns `(seq-1)*5 ..= seq*5` and `covers: None`.
  - For a chapter: `let mut c = make_test_epoch(1); c.kind = "chapter".into(); c.covers = Some((1, 4)); c.turn_start = 3; c.turn_end = 40;`.
  - Then `render_context_block(&[c])` contains `Chapter 1 (turns 1–4)`
    today. The dash is U+2013 `–`.
  - For the reversed span: `let mut r = make_test_epoch(1); r.turn_start = 9; r.turn_end = 2;`
    together with `make_test_epoch(2)`. Today it panics at the ledger
    fold.
- **`SessionEntry`** has `entry.persistence.started_at`
  (`chrono::DateTime<chrono::Utc>`) and
  `entry.active_model: Option<String>`.
- **`CompactionSnapshot`** today has `session_id`, `messages`,
  `turn_count`, `msg_len` and `token_scale`.
  - `try_snapshot(&id, &sessions)` builds one from the session entry
    and sets `compaction_in_flight`.
  - The existing background tests build it by hand with
    `token_scale: 1e9`. That forces a cut, and with
    `make_turn_msgs(32)` it reaches the swap.
- **The background probe** (2026-11-27) used the same setup as
  `background_swap_applies_when_unchanged`, plus
  `entry.persistence.started_at = t0` (an hour ago):
  - `epochs::read_epochs(&id)[0].ts_start` was `t0 + 3600 s`;
  - the session's `messages[1].content` was
    `"Continuing session — the context above covers everything before turn 0."`;
  - `messages[2].turn` was `Some(14)`.
- **Model windows.** `ModelEntry` has no `Default`. Clone an existing
  entry instead:
  `let mut small = config.resolve_model(None).clone(); small.context_window_tokens = Some(50); config.models.insert("small".to_string(), small);`
  - `config.models` is a `HashMap<String, ModelEntry>`.
  - For the window test, set `entry.active_model = Some("small".into())`
    on one session and leave the other at `None`. Both get the same
    `make_turn_msgs(32)` and `token_scale` 1.0.
  - With every message fitting the default window, the planner still
    cuts at index 2, so the default session's epoch has
    `msg_count == 2`. The small window cuts down to the `MIN_TAIL` floor,
    which drops far more. Today both sessions use the default window
    and report the same `msg_count`.
- **Ghost.** `enforce_ghost_working_set(id, messages, 1.0, started_at, 1000, &config)`
  returns `(Vec<Message>, bool)`.
  - `ghost_guard_compacts_structured_only` builds the input with
    `make_history(30)`, `compact_at_pct = 10` and `target_pct = 5`.
  - `make_history` gives every message `turn: None`. So set
    `m.turn = Some(i + 1)` on each message first. The acknowledgement
    is `result[1].content`. Assert it does not contain `before turn 0`,
    and that it contains `before turn {N}`, where N is `result[2].turn`.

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

### Notes for executor — 2026-11-27 (refined re-dispatch)

The first run (`698a2f9e`) hard-failed with `NoProgressStall` after 60
read-only turns and no test written. It was reading `tally_span`,
`for_each_event_between`, the config defaults and `ask_helpers.rs` to
design all six tests before its first edit.

**Those facts are now in § "Facts you need". Do not read those files.**

The edit order now starts with the smallest test, which is pure and
needs no harness, and adds one test per edit. The single red run of all
six still happens before any production edit.

The status flip and README row from the first run are already in
place; leave them.

### Update — 2026-11-28 (started)

Work begun: flipping status to in-progress, then writing the six red tests before any production edit.

### Update — 2026-11-27 (escalation)

**Chosen lever:** refined re-dispatch
**Rationale:** The first run stalled while gathering facts for a
six-test first step: a spec-shape gap. Pre-injected facts and a pure
first edit address it. It was not a repeated failure, so a takeover is
not yet warranted.


### Update — 2026-11-28 (task breakdown)

Numbered task list, each line naming the acceptance item it closes:

1. Write `chapter_line_prints_turns_not_epoch_ids` (epochs.rs) — closes "A
   chapter line prints turns".
2. Write `ledger_survives_a_reversed_turn_span` (epochs.rs) — closes "The
   ledger arithmetic is checked".
3. Write `ghost_compaction_ack_names_the_tail_first_turn` (ghost_ws.rs) —
   closes "The acknowledgement names the real turn" (ghost caller).
4. Write `background_epoch_one_starts_at_session_start` (background.rs) —
   closes "Epoch 1 starts at the session start".
5. Write `background_ack_names_the_tail_first_turn` (background.rs) —
   closes "The acknowledgement names the real turn" (background caller).
6. Write `background_compaction_uses_the_session_model_window`
   (background.rs) — closes "The session's model sets the budget".
7. One red run of all six — closes "the one red run is pasted".
8. Production edits (snapshot fields, span_start, budget, ack turn,
   render_context_block) — closes all six Required-behaviour items; verified
   by re-running the step-7 command to 6 passed.
9. Mutation run on the no-prior-epoch fallback — closes "One mutation run,
   pasted as output".
10. Grep gates (tail_first_turn literal, resolve_model(None), no test
    removed, closed file list) — closes their four acceptance items.
11. Four gates + lib-suite count (3254) — closes "Counts" and "All four
    gates pass".

### Update — 2026-11-28 (end-to-end verification)

**Red run (edit-order step 7, before any production edit)** — `cargo test
--lib -- background_epoch_one_starts_at_session_start
background_compaction_uses_the_session_model_window
background_ack_names_the_tail_first_turn
ghost_compaction_ack_names_the_tail_first_turn
chapter_line_prints_turns_not_epoch_ids
ledger_survives_a_reversed_turn_span`:

```
---- daemon::context::epochs::tests::ledger_survives_a_reversed_turn_span stdout ----

thread 'daemon::context::epochs::tests::ledger_survives_a_reversed_turn_span' (1599489) panicked at src/daemon/context/epochs.rs:388:21:
attempt to subtract with overflow
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace

---- daemon::context::ghost_ws::tests::ghost_compaction_ack_names_the_tail_first_turn stdout ----

thread 'daemon::context::ghost_ws::tests::ghost_compaction_ack_names_the_tail_first_turn' (1599490) panicked at src/daemon/context/ghost_ws.rs:337:9:
acknowledgement must not name turn 0: Continuing session — the context above covers everything before turn 0.

---- daemon::context::background::tests::background_ack_names_the_tail_first_turn stdout ----

thread 'daemon::context::background::tests::background_ack_names_the_tail_first_turn' (1599485) panicked at src/daemon/context/background.rs:772:13:
acknowledgement must not name turn 0: Continuing session — the context above covers everything before turn 0.

---- daemon::context::background::tests::background_compaction_uses_the_session_model_window stdout ----

thread 'daemon::context::background::tests::background_compaction_uses_the_session_model_window' (1599486) panicked at src/daemon/context/background.rs:730:9:
the small-window session must drop more messages: small 2 vs default 2

---- daemon::context::background::tests::background_epoch_one_starts_at_session_start stdout ----

thread 'daemon::context::background::tests::background_epoch_one_starts_at_session_start' (1599487) panicked at src/daemon/context/background.rs:685:9:
assertion `left == right` failed: epoch 1 must start at the session start, not at now
  left: 2026-11-28T00:31:01.795529244Z
 right: 2026-11-27T23:31:01.795461815Z
 (x2)
failures:
    daemon::context::background::tests::background_ack_names_the_tail_first_turn
    daemon::context::background::tests::background_compaction_uses_the_session_model_window
    daemon::context::background::tests::background_epoch_one_starts_at_session_start
    daemon::context::epochs::tests::chapter_line_prints_turns_not_epoch_ids
    daemon::context::epochs::tests::ledger_survives_a_reversed_turn_span
    daemon::context::ghost_ws::tests::ghost_compaction_ack_names_the_tail_first_turn

test result: FAILED. 0 passed; 6 failed; 0 ignored; 0 measured; 3258 filtered out; finished in 0.05s
```

**Mutation run** — reverted the no-prior-epoch fallback in `run_compaction`
to `chrono::Utc::now()` via an edit, then `cargo test --lib
background_epoch_one_starts_at_session_start`:

```
assertion `left == right` failed: epoch 1 must start at the session start, not at now
  left: 2026-11-28T00:36:45.010369492Z
 right: 2026-11-27T23:36:45.009904674Z
note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace
 (x2)
failures:
    daemon::context::background::tests::background_epoch_one_starts_at_session_start

test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3263 filtered out; finished in 0.03s
```

The mutation was then undone with an edit; `git diff --stat` afterwards
names only closed-list files plus the phase doc and milestone README.

**Green re-run of the six** (same command as the red run):

```
test daemon::context::background::tests::background_ack_names_the_tail_first_turn ... ok
test daemon::context::background::tests::background_compaction_uses_the_session_model_window ... ok
test daemon::context::background::tests::background_epoch_one_starts_at_session_start ... ok

test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 3258 filtered out; finished in 0.05s
```

**Grep gates:**
- `grep -c '0, // tail_first_turn' src/daemon/context/background.rs` → `0`
- `grep -c 'resolve_model(None).context_window()' src/daemon/context/background.rs` → `0`
- no-test-removed comm loop over the four closed files → empty output
  (nothing printed), exit 0.
- `git diff --stat <phase-file-add-commit>` → milestone README, phase doc,
  and the three context files only (`background.rs`, `epochs.rs`,
  `ghost_ws.rs`).

**Four gates (each run once, separately):**
- `cargo fmt --all` → clean.
- `cargo build` → `Finished \`dev\` profile [unoptimized + debuginfo]
  target(s) in 7.49s`, zero new warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` → `Finished
  \`dev\` profile ... in 31.10s`, no diagnostics.
- `cargo test` → lib suite `test result: ok. 3254 passed; 0 failed; 10
  ignored` (3248 + 6 as pinned); remaining suites 2/6/19/16/45/13/8/8
  passed, 0 failed.

**Tree:** committed as `63573e63` (fix: background compaction uses session
start, model window, and real tail turn); `git status --short` clean.
