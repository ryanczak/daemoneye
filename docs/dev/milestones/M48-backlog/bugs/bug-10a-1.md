# Bug 1 on phase-10a: the counter write-back and the pause flag have no test that fails without them

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-13)
**Filed:** 2026-12-13

## What's wrong

Two store-side lines carry the phase's whole cap. No test fails when either
is deleted.

- `src/daemon/auto_turn.rs:141`, in `count_ask_turn`:
  `interactive.auto_turns = state.auto_turns;`. Without it, an auto turn
  never raises the session's counter. The cap is never reached, so every
  background notice wakes the chat, with no limit.
- `src/daemon/auto_turn.rs:184`, in `deliver_wake`:
  `interactive.auto_paused = true;`. Without it, every background notice
  that reaches a capped session pushes another pause `SystemMsg`. Required
  behaviour 4 says the pause notice is sent once.

Reviewer mutation, both lines deleted together, then
`cargo test --lib -- auto_turn notice_sinks daemon::server ipc`:

```
test result: ok. 283 passed; 0 failed; 0 ignored; 0 measured; 4058 filtered out; finished in 21.87s
```

The pure tests call `decide_turn` / `apply_turn` / `decide_wake` on a local
`AutoTurnState`, so they never see the session store. The test
`the_pause_message_is_sent_once_and_names_the_cap` (`auto_turn.rs:310`)
checks only the message text, so it does not test "once". The sink tests
cover only the Wake path. `count_ask_turn` has no test at all.

## What should happen

STANDARDS.md §3.1 requires a test for every new public function with
non-trivial behaviour. §3.3 adds: "break the production line and the test
must fail." Both seams need such a test:

- `count_ask_turn` (or whatever replaces it): against a real
  `SessionStore` with an interactive entry, auto turns raise the stored
  counter. A typed turn resets the counter and the pause flag. An auto
  turn at the cap is refused and leaves the stored state unchanged.
- The wake sink, through `register_default_sinks`, with a session already
  at the cap (stored `auto_turns == cap`) and a presence sender
  registered. Two background notices for that session produce exactly one
  `SystemMsg` pause frame and no `Wake`. The session's stored
  `auto_paused` is true afterwards.

## Root cause

The decisions were made pure, as the spec asked. The tests stopped at
the pure functions, though, and the code that copies a decision into the
`InteractiveSession` is exercised only on the Wake path.

## Definition of done

- [x] This prints nothing (it prints two `missing:` lines on the current tree):
      `for t in a_session_at_the_cap_gets_one_pause_notice_through_the_sink count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
- [x] Deleting `interactive.auto_paused = true;` from `deliver_wake` makes
      `a_session_at_the_cap_gets_one_pause_notice_through_the_sink` fail.
      Restore it and paste both `test result:` lines.
- [x] Deleting the `auto_turns` write-back from `count_ask_turn` makes
      `count_ask_turn_counts_auto_turns_and_resets_on_a_typed_turn` fail.
      Restore it and paste both `test result:` lines.
