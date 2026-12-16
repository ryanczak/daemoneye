# Bug 1 on phase-05c: the sandboxes tests assert parts of the bar, and the singular word is unguarded

**Severity:** minor
**Status:** fixed (bc021b2e, architect takeover)
**Filed:** 2026-12-16

## What's wrong

Fact 8 says: "Assert whole values with `assert_eq!`, and drive the production function. Build every bar under test at a fixed width with a fixed model." The test list says of `a_zero_sandbox_count_is_absent`: "Pin the exact string." The new tests check substrings instead, and one comparison is a tautology.

- `src/cli/status_bar_tests.rs`, `the_bar_shows_sandboxes_wide_and_compact`, lines 1942, 1948, 1956, 1963 and 1965: every check is `text.contains(…)`. Line 1956 is `assert!(text.contains("📦 1 sandbox"), …)`, and `"📦 1 sandboxes"` contains that too. **The singular form is not guarded.** Measured at review: in `counters_slot` (`src/cli/status_bar_fit.rs`), pass `word::SANDBOXES` in place of `word::SANDBOX`. The bar then renders `📦 1 sandboxes`, and the test still passes:

  ```
  test cli::status_bar::tests::the_bar_shows_sandboxes_wide_and_compact ... ok
  test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4604 filtered out; finished in 0.03s
  ```

  The comment at line 1944 (`// Compact: glyph, count, no word.`) sits above a check of the **wide** symbols form (`▣ 2 sandboxes`), so it is wrong.
- `a_zero_sandbox_count_is_absent`, lines 1985–1995: the `assert_eq!` compares `line_at(&m, now, 400)` with `line_at(&before, now, 400)`. `before` is built exactly as `m` is: `full_model()` already has `sandboxes: 0`. The two strings are equal by construction, so this half cannot fail. No exact string is pinned. Only the `!text.contains("📦")` check at line 1981 tests anything.
- `sandboxes_drop_right_after_shells`, lines 2011, 2019 and 2020: `full.contains`, `!text.contains("📦")` and `text.contains("🐚")`.
- `src/daemon/counters.rs`, `counters_count_the_users_sandbox_shells`, lines 305–312: it asserts `c.sandboxes` and `c.shells` one field at a time. `background` and `ghosts` are never checked.

The production code is correct. This bug concerns the tests only.

## What should happen

Each of these tests pins the whole value it checks, with one `assert_eq!`:

- **Bar tests:** the whole bar line at the test's fixed width. Read each expected string against the render code before you pin it. Do not paste test output unread. At review, `full_model()` with `turn_started_at = None`, `state = Idle` and `alerts` cleared rendered these substrings, and a correct pinned line contains them:
  - wide at width 400 with `sandboxes: 2`: `🐚 3 shells 📦 2 sandboxes · ⟡`
  - wide at width 400 with `sandboxes: 1`: `🐚 3 shells 📦 1 sandbox · ⟡`
  - compact (`compact_line`) with `sandboxes: 2`: `🐚3 📦2 · ⟡`
  - wide at width 400 with `sandboxes: 0`: `🐚 3 shells · ⟡`, and no `📦` anywhere

  A narrower fixed width is fine if it avoids the trailing padding, as long as the pinned line is the whole line at that width.
- **Zero test:** `a_zero_sandbox_count_is_absent` pins the `sandboxes: 0` bar as a string literal. It does not compare against a second render of the same model.
- **Drop test:** `sandboxes_drop_right_after_shells` pins the whole line at the first width where `📦` is gone. That line still shows `🐚`.
- **Counters test:** `counters_count_the_users_sandbox_shells` asserts the whole `SessionCounters` value.

## Root cause

The tests were written to the prose of the test list ("renders `📦 2 sandboxes`", "`sandboxes` is gone and `shells` is not") rather than to fact 8's calibration rule. The zero test built its "before" model the same way as its "after" model. This is the same pattern as bug-05b-2.

## Definition of done

- [ ] `sed -n '/Sandboxes counter (M50 05c)/,$p' src/cli/status_bar_tests.rs | grep -cE '(text|full)\.contains\('` prints `0`. Today it prints `9`.
- [ ] `sed -n '/fn a_zero_sandbox_count_is_absent/,/^}/p' src/cli/status_bar_tests.rs | grep -c '·'` prints `1` or more, because a pinned bar literal holds a `·` separator. Today it prints `0`.
- [ ] `sed -n '/fn counters_count_the_users_sandbox_shells/,/^    }/p' src/daemon/counters.rs | grep -cE 'c\.(sandboxes|shells)'` prints `0`. Today it prints `2`.
- [ ] Mutation, run once after the fix: in `counters_slot` (`src/cli/status_bar_fit.rs`), pass `word::SANDBOXES` in place of `word::SANDBOX`. `the_bar_shows_sandboxes_wide_and_compact` FAILS. Paste its FAILED `test result:` line. Restore with `git checkout -- src/cli/status_bar_fit.rs`.
- [ ] Mutation, run once after the fix: set `RANK_SANDBOXES` to 13. `sandboxes_drop_right_after_shells` FAILS. Paste its FAILED `test result:` line. Restore with `git checkout -- src/cli/status_bar_fit.rs`.
- [ ] `tests/hygiene_allowlist.txt`'s `test src/cli/status_bar_tests.rs` count equals the file's new test-line count. `cargo test --test hygiene` passes. If the file drops to 2000 or below, delete the line.
- [ ] All four gates pass, and `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
