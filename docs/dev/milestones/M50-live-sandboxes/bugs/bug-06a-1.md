# Bug 1 on phase-06a: the status-line tests assert prefixes and substrings, and two key tests check part of `AttachKeys`

**Severity:** major
**Status:** fixed (9ade285b, architect takeover)
**Filed:** 2026-12-16

## What's wrong

Fact 9 says: "Assert whole values with `assert_eq!` on `AttachKeys` and on each status line." The production code is correct (every gate passes, and the behaviour matches the re-dispatch notes). The tests do not follow fact 9, so they would pass with a wrong status line.

- `src/cli/tail.rs`, the four status-line tests after `fn bottom_line` (line 1524 on). Every check is `line.starts_with(…)` or `line.contains(…)`; none is an `assert_eq!`:
  - `the_status_line_names_the_configured_key` (lines 1540–1558): `starts_with("attached s3 · 9×100 · ctrl-p pause · ctrl-c interrupt · ctrl-] detach")` and `!contains("ctrl-d detach")` on a 60-column render that truncates before the end of the line.
  - `the_status_line_on_the_alt_screen_names_only_the_detach_key` (lines 1559–1570): `starts_with(…)`.
  - `the_paused_line_names_the_configured_key` (lines 1571–1583): `contains("PAUSED · ctrl-p resume · ctrl-] detach (resumes)")`. The `attached s3 · ` prefix is not checked.
  - `ctrl_d_mode_keeps_todays_status_line` (lines 1584–1600): `starts_with(…)` and `contains(…)`.

  Measured at review, each probe run once against `src/cli/tail_view.rs` and restored with `git checkout`. Each one leaves a wrong line on screen, and the test still passes:

  - Append ` · ctrl-d ctrl-d EOF` to the `ctrl-]` normal-screen line. `the_status_line_names_the_configured_key`: `test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4615 filtered out`.
  - Append ` · ctrl-c interrupt` to the alt-screen line, which names chords the alt screen does not take. `the_status_line_on_the_alt_screen_names_only_the_detach_key`: `test result: ok. 1 passed; 0 failed; …`.
  - Change the paused line's `attached {}` to `detached {}`. `the_paused_line_names_the_configured_key`: `test result: ok. 1 passed; 0 failed; …`.
- `src/cli/attach.rs`, two of the new key tests check part of the `AttachKeys` value:
  - `on_the_normal_screen_ctrl_c_is_still_a_chord` (line 488) asserts `k.chord` alone. It does not check `send`, `detach` or `pending`, so a rule that also sent `0x03` as a byte would pass.
  - `the_detach_key_detaches_on_the_alt_screen_too` (line 498) uses `assert!(a && b && c && d)`. A failure does not show the value.

The other three new key tests (`ctrl_bracket_detaches_at_once`, `with_ctrl_bracket_ctrl_d_is_a_byte` and `on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes`) assert the whole `AttachKeys` and need no change. The config load-error test's `contains` on serde's message is acceptable and needs no change.

## What should happen

- Each status-line test pins the **whole** status line with `assert_eq!`. The rendered bottom row is the status text followed by blank padding, so compare against the trimmed row (`trim_end()`) or render at a width equal to the line's length. These are the lines from the re-dispatch notes, for `TailModel::new("s3", 9, 100, …)`:
  - `ctrl-]`, normal screen: `attached s3 · 9×100 · ctrl-p pause · ctrl-c interrupt · ctrl-] detach`
  - `ctrl-]`, alternate screen: `attached s3 · 9×100 · ctrl-] detach`
  - `ctrl-]`, paused: `attached s3 · PAUSED · ctrl-p resume · ctrl-] detach (resumes)`
  - `ctrl-d`, running: `attached s3 · 9×100 · ctrl-p pause · ctrl-c interrupt · ctrl-d detach · ctrl-d ctrl-d EOF`
  - `ctrl-d`, paused: `attached s3 · PAUSED · ctrl-p resume · ctrl-d detach (resumes)`

  Read each line against `attached_status` (`src/cli/tail_view.rs:199`) before you pin it. Do not paste test output unread.
- `on_the_normal_screen_ctrl_c_is_still_a_chord` and `the_detach_key_detaches_on_the_alt_screen_too` each `assert_eq!` the whole `AttachKeys { send, detach, pending, chord }`, as the other three new key tests do.

## Root cause

The status-line tests were written to the test list's prose ("the exact attached line …") with prefix checks, not to fact 9's calibration rule. Two of the key tests checked only the field each one was named for. This is the same pattern as bug-05b-2 and bug-05c-1.

## Definition of done

- [ ] `sed -n '/fn bottom_line/,$p' src/cli/tail.rs | grep -cE 'starts_with\(|\.contains\('` prints `0`. Today it prints `6`.
- [ ] `for t in on_the_normal_screen_ctrl_c_is_still_a_chord the_detach_key_detaches_on_the_alt_screen_too; do sed -n "/fn $t/,/^    }/p" src/cli/attach.rs | grep -q 'AttachKeys {' || echo "not whole: $t"; done` prints nothing. Today it prints both names.
- [ ] `sed -n '/fn bottom_line/,$p' src/cli/tail.rs | grep -c 'attached s3 · PAUSED · ctrl-p resume · ctrl-\] detach (resumes)"'` prints `1` or more. Today it prints `0`.
- [ ] Each of these probes is run once after the fix and restored with `git checkout -- src/cli/tail_view.rs`, and the named test FAILS. Paste each FAILED `test result:` line:
  - Append ` · ctrl-d ctrl-d EOF` to the `ctrl-]` normal-screen format string. Expect `the_status_line_names_the_configured_key` to fail.
  - Append ` · ctrl-c interrupt` to the alt-screen format string. Expect the alt-screen status test to fail.
  - Change the paused format string's `attached {}` to `detached {}`. Expect `the_paused_line_names_the_configured_key` to fail.
  - Append ` · x` to the `ctrl-d` running format string. Expect `ctrl_d_mode_keeps_todays_status_line` to fail.
- [ ] All four gates pass, `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`, and `cargo test --test hygiene` passes.
