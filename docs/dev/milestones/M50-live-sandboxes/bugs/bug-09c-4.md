# Bug 4 on phase-09c: the new wire test asserts a substring

**Severity:** nit
**Status:** fixed (97c98a67, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`a_sandbox_prompt_with_an_action_round_trips` (`src/ipc.rs:1107`) asserts `wire.contains("\"action\":\"publish port 8080 …\"")` before its whole-value round-trip check. The phase doc's calibration says no `contains` in the new tests.

## What should happen

The test compares whole values only: the round-trip `assert_eq!(back, frame)` already proves the field rides the wire; if the wire form is to be pinned, pin it whole.

## Root cause

Copied from the neighbouring 04b test's pattern (`src/ipc.rs:1072`).

## Definition of done

- [ ] `sed -n '/fn a_sandbox_prompt_with_an_action_round_trips/,/^    }$/p' src/ipc.rs | grep -c 'contains('` prints `0` (prints `1` today).
