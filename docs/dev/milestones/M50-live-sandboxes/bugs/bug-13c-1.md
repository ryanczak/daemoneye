# Bug 1 on phase-13c: the other-sandbox check in `save_template_stamps_the_shells_it_ended` is vacuous, and an unrelated run-lines test was deleted

**Severity:** major
**Status:** fixed (3ad6cbed, architect takeover)
**Filed:** 2026-12-17

## What's wrong

**1. (major) The "a shell of another sandbox stays unstamped" assertion cannot fail.** In `src/daemon/executor/dispatch_sandboxes.rs`, `save_template_stamps_the_shells_it_ended` registers `s5` in sandbox `other-sbx`. It then holds `s5`'s per-id lock:

```
1326:        let _keep = hold_shell_lock("s5");
```

`stamp_shells_ended_by_stop` stamps only hosts it observes dead. So `s5` reads alive and stays unstamped even when the sandbox filter is gone. The test's `s5.is_none()` assertion is held up by the lock, not by the filter the phase names ("the same filter as `shell_list` — the same sandbox, not yet exited").

The review measured it. It removed `r.sandbox.as_deref() == Some(name) && ` from the filter in `stamp_shells_ended_by_stop` and ran the test once:

```
$ cargo test --lib -- save_template_stamps_the_shells_it_ended
test daemon::executor::dispatch_sandboxes::tests::save_template_stamps_the_shells_it_ended ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4753 filtered out; finished in 1.60s
```

The Update Log's positive control says the test "observes both a stamp and a non-stamp". That is true, but the non-stamp comes from the held lock. No test fails when the stamping reaches a shell of another sandbox.

**2. (minor) `sandbox_run_lines_end_with_the_command_line` was deleted.** It was in `src/config/sandbox_shell_lines.rs` at 439d55bc (line 160). It pinned `sandbox_run_lines("default", &SandboxProfile::default())` as the whole four-line vector. Commit 03dc0890 replaced it with the two new F2 tests. The phase does not authorize removing it. F2 only adds tests and says `sandbox_run_lines` is unchanged. The new `a_kept_profiles_run_lines_still_say_removed` checks only the last line.

```
$ grep -c "fn sandbox_run_lines_end_with_the_command_line" src/config/sandbox_shell_lines.rs
0
```

**Accepted, not part of this bug:** `a_profile_named_only_by_a_runbook_is_not_unused` (`workspace_check.rs`) was also deleted. Its positive control asserted the "named by no agent" warning that F4 removes, so the test had nothing left to check. `a_profile_named_by_nothing_is_not_reported` covers what remains.

## What should happen

- `save_template_stamps_the_shells_it_ended` fails when the stamping ignores the sandbox. The shell of the other sandbox must read dead, with no held lock. Then only the sandbox filter keeps it unstamped. The live-host case stays covered by `a_live_host_is_not_stamped`, which is fine as it is.
- `sandbox_run_lines_end_with_the_command_line` is back, with its 439d55bc body, beside the two new F2 tests.

## Root cause

1. The test borrowed `a_live_host_is_not_stamped`'s lock for the other sandbox's shell. That gives `s5` a second, independent reason to stay unstamped, and it masks the filter.
2. The F2 tests were written over the existing run-lines test instead of beside it.

## Definition of done

- [ ] `bash -c 'sed -n "/fn save_template_stamps_the_shells_it_ended/,/^    }/p" src/daemon/executor/dispatch_sandboxes.rs | grep -c hold_shell_lock'` prints `0`. Today it prints `1`.
- [ ] Mutation: remove `r.sandbox.as_deref() == Some(name) && ` from the filter in `stamp_shells_ended_by_stop`, then run `cargo test --lib -- save_template_stamps_the_shells_it_ended` once. It FAILS on the `s5` assertion; paste that red output. Today it passes. Restore the condition **by editing it back**, not with `git checkout` or a backup copy (the test is in the same file). Then `grep -c "r.sandbox.as_deref() == Some(name) && r.exited_unix.is_none()" src/daemon/executor/dispatch_sandboxes.rs` prints `1`.
- [ ] `grep -c "fn sandbox_run_lines_end_with_the_command_line" src/config/sandbox_shell_lines.rs` prints `1`. Today it prints `0`. Its body is the 439d55bc one: `git show 439d55bc:src/config/sandbox_shell_lines.rs`, lines 157–171.
- [ ] The phase's original acceptance criteria still pass.
- [ ] The full `cargo test` gives 16 `test result:` lines, all `ok`.
