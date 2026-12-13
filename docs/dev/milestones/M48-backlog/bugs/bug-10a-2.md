# Bug 2 on phase-10a: a refused auto turn runs the compaction ladder first, which can make a model call

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-13)
**Filed:** 2026-12-13

## What's wrong

`handle_ask` refuses an over-cap auto turn at `src/daemon/server/ask.rs:146`
(`if auto_refused`). By then, two steps have already run:

- `upsert_ask_session_and_load_state` (`ask.rs:123`);
- `apply_turn_compaction_ladder` (`ask.rs:126`).

When the session is at the emergency threshold, the ladder runs
`run_emergency_compaction` (`src/daemon/server/ask_helpers.rs:100`), which
does three things:

- appends an epoch record to disk (`ask_helpers.rs:171`);
- calls `maybe_rollup` (`ask_helpers.rs:181`), which past
  `[compaction] rollup_after` makes a model call through
  `digest::summarize_once` (`src/daemon/context/epochs.rs:129`);
- clears the session's `active_skills` (`ask_helpers.rs:206`).

The refusal then returns and drops the compacted `messages`. The epoch,
the spend and the cleared skills remain, so the next typed turn compacts
again over the same history.

## What should happen

Required behaviour 3 says an auto turn at or over the cap "is refused
with `Response::Error` ... The counter is unchanged and no model call is
made." The `/skill` refusal at the top of `handle_ask` sets the precedent:
"every refusal must leave the session unchanged". The auto-turn refusal
must come before any step that can change session state or call a model.
At minimum, that means before `apply_turn_compaction_ladder`.

The refusal still sends `Response::Error`, with the auto-turn counter and
`turn_count` unchanged. An auto turn that runs still adds 1 to
`auto_turns`.

The phase doc said to place the counter "in the same `with_sessions` that
bumps `turn_count`". That bump comes after the compaction ladder, so this
defect comes from the spec, not the executor. The rule that holds is the
"no model call" requirement.

## Root cause

The auto-turn decision is made inside `ask_turn_counters`
(`ask.rs:63`). That call sits at the old `turn_count` bump site, after the
upsert and the compaction ladder.

## Definition of done

- [x] This prints `decision first` (it prints `compaction first` on the current tree):
      `awk '/async fn handle_ask/{f=1} f && /ask_turn_counters\(|count_ask_turn\(|decide_turn\(/{print "decision first"; exit} f && /apply_turn_compaction_ladder\(/{print "compaction first"; exit}' src/daemon/server/ask.rs`
- [x] A refused auto turn still leaves `turn_count` and the auto-turn
      counter unchanged. The bug-10a-1 test covers the counter.
- [x] `cargo test --lib` passes.
