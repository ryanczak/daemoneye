# Bug 3 on phase-10a: the sink's "ghost" test uses an unknown id and cannot fail; "exactly one Wake" is not asserted

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-13)
**Filed:** 2026-12-13

## What's wrong

- `a_ghost_session_is_not_woken_by_the_sink`
  (`src/daemon/notice_sinks.rs:1185`) has two problems. It publishes a
  notice addressed to `"ghost-1"` (`:1211`), an id that is not in the
  store. It then asserts that session `a`'s receiver is empty (`:1216`,
  "an unknown session id wakes nothing"). `presence_push_to_session` only
  ever reaches the addressed session, so `a` could never receive that
  frame. No presence is registered for `"ghost-1"` either, so the test
  passes even if `deliver_wake` woke a ghost entry. It tests neither a
  ghost nor anything else. The code is correct by reading:
  `deliver_wake` reaches state only through `as_interactive_mut()`
  (`src/daemon/auto_turn.rs:152`ff), and that returns `None` for a ghost
  entry. No test pins it, though.
- `background_notice_wakes_only_its_session`
  (`notice_sinks.rs:1124`) reads one frame from `a` with `next_frame`,
  which takes the receiver by value (`:1118`). It never checks that no
  second frame follows. Acceptance criterion 1 asks that session `a`
  receive *exactly one* `Wake`.

## What should happen

- A sink test, through `register_default_sinks`, inserts a real ghost
  entry (`SessionEntry::new_ghost(..)`) and registers a presence sender
  under that ghost's id. It then publishes a `Source::Background` notice
  addressed to the ghost and asserts that the ghost's sender receives
  nothing. The misleading `a_ghost_session_is_not_woken_by_the_sink` is
  removed, or replaced by this test.
- `background_notice_wakes_only_its_session` also asserts that `a`'s
  receiver holds nothing after the one `Wake`.

## Root cause

The test reused an unknown id as a stand-in for a ghost, and asserted on
a receiver the code under test never writes to.

## Definition of done

- [x] This prints nothing (on the current tree it prints `missing:` and
      then the old test's line):
      `grep -rqE "fn a_ghost_session_entry_is_not_woken_through_the_sink\b" src || echo missing; grep -rn "fn a_ghost_session_is_not_woken_by_the_sink" src`
- [x] `a_ghost_session_entry_is_not_woken_through_the_sink` builds its
      entry with `SessionEntry::new_ghost` and registers presence under
      the ghost's id.
- [x] `background_notice_wakes_only_its_session` asserts that no second
      frame reaches `a`.
