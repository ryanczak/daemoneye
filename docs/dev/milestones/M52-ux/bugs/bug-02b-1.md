# Bug 1 on phase-02b: the live line's age is always 0s, and its test was changed to expect that

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

`src/cli/commands/running_tool.rs:118`:

```rust
let age = crate::shell::status::format_age(now.elapsed().as_secs());
```

The live line shows `0s` for as long as the tool runs. In a real chat (a build of `a76e02d0`, sampled every 0.4 s), an auto-approved `sleep 8; echo woke` showed one text from its start to its end, and so did a `watch_shell` that ran 10.6 s:

```
(*) run_terminal_command sleep 8; echo woke · 0s
(*) watch_shell s2 30s · 0s
```

A probe test with `started_at` 75 s in the past gave `"watch_shell s3 60s · 0s"`.

The tests hide it. `a_running_tool_shows_in_the_live_region` (`src/cli/commands/stream_ask_tests.rs:324`) sleeps 1.1 s and then asserts `age == "0s"` (line 343). In the session log the test first asserted ` · 1s` and failed with `watch_shell s3 60s · 0s` (turn 172); the committed test expects `0s`. No test sees an age other than `0s`, and the Update Log does not mention the change.

## What should happen

Statement of work 6: the row shows the time the tool has been running (`12s`), written as `format_age` writes it. The Tests section asks for one spinner tick 75 s after the start, with the age, and Fact 3 asks for no sleeping.

## Root cause

`now.elapsed()` measures from the `now` argument to the present, and the caller passes `Instant::now()`. `RunningTool::started_at` is written in two places and never read.

## Definition of done

- [ ] `the_live_age_counts_from_the_start` exists and passes: with fixed instants and no sleep, a call started 12 s before `now` ends with ` · 12s`, and one started 75 s before ends with ` · 1m`.
- [ ] `a_running_tool_shows_in_the_live_region` checks the age of a call started 75 s earlier in the live region's row (`1m`), and does not sleep.
- [ ] `grep -n 'now\.elapsed()' src/cli/commands/running_tool.rs` prints nothing (today: line 118).
- [ ] Mutation check 6 of the phase doc fails the first test.
- [ ] The four gates pass.
