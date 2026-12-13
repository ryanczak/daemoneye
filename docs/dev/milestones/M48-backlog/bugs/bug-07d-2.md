# Bug 2 on phase-07d: a 07c test now runs a real `sudo -n true`, and fails where sudo needs no password

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

`live_sudo_shell_ignores_an_expired_record`
(`src/shell/session_tests.rs:1457-1489`, from phase 07c) seeds a record
`now - 901` in a 900 s window. It calls `live_sudo_shell_for_owner`,
which now passes the **production** probe. Under 07d's rule a record 901
s old is at the edge (`840 <= 901 < 1800`). So the test runs a real
`sudo -n true` in a real bash (`spawn_in_process_host`). The phase's
Gotchas say "No real sudo in a test."

The reviewer put a fake `sudo` first on `PATH` that logs its arguments
and exits 1. It was called once during the `live_sudo_shell` tests:

```
1634396 -n true
```

With a fake `sudo` that exits 0, the way it behaves on a passwordless-sudo
host, the test fails. GitHub's `ubuntu-latest` runner, where CI runs
`cargo test --locked`, is such a host:

```
test shell::session::tests::live_sudo_shell_ignores_an_expired_record ... FAILED
thread 'shell::session::tests::live_sudo_shell_ignores_an_expired_record' (1634425) panicked at src/shell/session_tests.rs:1485:5:
a record outside the window is not a live sudo session: Some(ShellId("s0"))
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4317 filtered out; finished in 0.01s
```

The test passes on pinky only because pinky's sudo asks for a password
on a fresh tty.

## What should happen

No test runs a real `sudo`. The session tests' results must not depend on
the host's sudo configuration. A test of the rule drives the check
through `live_sudo_shell_with`'s parameter.

## Root cause

07d widened the rule's band from `< window` to `< 2 * window` and put the
real probe behind `live_sudo_shell_for_owner`. The 07c tests that call
`live_sudo_shell_for_owner` with a record in the new edge band now reach
the real probe. Only `live_sudo_shell_ignores_an_expired_record` holds
such a record (901 s). The other 07c tests hold records younger than
840 s.

## Definition of done

- [x] With a `sudo` on `PATH` that logs and exits 0, the session tests
      pass and the log is empty. Against the current tree this prints
      `test result: FAILED. 41 passed; 1 failed; …` and then `1`:
      `D=$(mktemp -d) && printf '#!/bin/sh\necho "$*" >> %s/calls\nexit 0\n' "$D" > "$D/sudo" && chmod +x "$D/sudo" && PATH="$D:$PATH" cargo test --lib -- shell::session::tests 2>&1 | grep '^test result'; cat "$D/calls" 2>/dev/null | wc -l; rm -rf "$D"`
      When it is fixed it prints `test result: ok. …` and then `0`.
- [x] The rule's tests still cover a record in the window's last stretch
      through the injected check (the 07d edge and refuse tests do).
