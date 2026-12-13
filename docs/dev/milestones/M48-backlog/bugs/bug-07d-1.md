# Bug 1 on phase-07d: a busy shell at the window's edge gets `sudo -n true` typed into it, and its record is cleared

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

`live_sudo_shell_with` (`src/shell/session.rs:694-705`) runs the sudo
check **before** it asks whether the shell is idle at a prompt:

```rust
    for (id, t) in live {
        if now.saturating_sub(t) >= window_secs - edge {
            if !sudo_ok(&id).await {
                set_sudo_ok(reg, &id, None);
                continue;
            }
            set_sudo_ok(reg, &id, Some(now));
        }
        if probe_foreground(reg, &id, PROBE_TIMEOUT).await == crate::shell::Foreground::Prompt {
            return Some(id);
        }
    }
```

`reuse_candidates` (`session.rs:123-155`) does not drop busy shells, so a
shell that is running a program (a long command, or a TUI such as `vim`,
`top` or `claude` started with `interactive: true`) reaches the check. In
production the check is `sudo_ok_probe` (`session.rs:624-640`), which runs
`run_command(socket, "sudo -n true", …)`. That **types `sudo -n true` and
its marker wrapper into the running program's input**. The program does
not return the end marker within 5 s, so the probe returns false and the
shell's sudo record is cleared. When the program later exits, the queued
bytes may run at the shell prompt.

Reproduced by the reviewer with a throwaway test (reverted). A shell
running `sleep 30` (`busy_until_running`) holds a record 860 s old in a
900 s window, and the counting check answers false:

```
test shell::session::tests::review_busy_edge_shell_is_not_probed ... FAILED
thread 'shell::session::tests::review_busy_edge_shell_is_not_probed' (1634744) panicked at src/shell/session_tests.rs:1775:5:
assertion `left == right` failed: a busy shell at the edge must not be probed
  left: 1
 right: 0
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4318 filtered out; finished in 0.06s
```

None of the four new session tests has a busy shell, so none catches this.

## What should happen

Phase 07d, Required behaviour 1: a candidate at the edge is probed only
"once it is idle at a prompt". A busy shell at the edge is skipped, as
07c skips one. It is not probed, and its record is not changed.

## Root cause

The edge branch comes before the `probe_foreground(…) == Prompt` test,
so the idle check guards only the choice of shell. It does not guard the
probe or the record clear.

## Definition of done

- [x] A new test `live_sudo_shell_does_not_probe_a_busy_shell_at_the_edge`
      in `src/shell/session_tests.rs`. A shell is made busy with
      `busy_until_running`. Its record is `now - 860` and the window is
      900. A counting check is used. The test asserts that the shell is
      not chosen, that the check was called 0 times, and that the record
      is still `Some(now - 860)`. End the `sleep` with `cancel_busy`.
      Against the current tree this loop prints `missing: …`:
      `for t in live_sudo_shell_does_not_probe_a_busy_shell_at_the_edge; do grep -rqE "fn $t\b" src || echo "missing: $t"; done`
- [x] Moving the check back before the prompt test makes that test fail.
      Paste both `test result:` lines as your tool output printed them.
- [x] The four existing 07d session tests still pass.
