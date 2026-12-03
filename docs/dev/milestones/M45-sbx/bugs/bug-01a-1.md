# Bug 1 on phase-01a: canned daemon probes are still hand-written JSON, not the captured fixtures

**Severity:** major
**Status:** fixed (re-dispatch, `9c14e72b`, 2026-12-03)
**Filed:** 2026-12-03

## What's wrong

Required behaviour 4 says every canned daemon probe in `src/` becomes
`include_str!` of a captured fixture (running JSON for a healthy probe,
stopped JSON for a stopped one). The phase replaced the old
`Status: running` text with **new hand-written JSON** instead. Only the
new tests read the fixtures; every existing canned probe is hand-built:

- two helpers that build the probe from a format string:
  - `src/daemon/executor/ghost_sandbox.rs:284-285` (`test_support::ok_json`),
  - `src/daemon/executor/sbx_lifecycle.rs:303-304` (`tests::ok_json`):
  ```rust
  run(Some(0), &format!(r#"{{"status": "{status}"}}"#), "")
  ```
  They feed 8 probes in `ghost_sandbox.rs`, 2 in `chat_sandbox.rs`
  (lines 250, 574) and 4 in `sbx_lifecycle.rs` (lines 409, 427, 842, 906).
- 11 inline literals `r#"{"status": "running"}"#` / `r#"{"status": "stopped"}"#`:
  - `src/daemon/executor/sbx_tests.rs` lines 493, 503, 512, 530, 547, 556,
    597, 606, 625,
  - `src/daemon/executor/sbx_lifecycle.rs` lines 501, 880.

`grep -rn 'Status: running' src` prints nothing, so the phase's own grep
passed, but the requirement behind it did not.

## What should happen

Milestone decision 2 (README § Decisions) and
`tests/fixtures/sbx/v0.54.1/README.md`: tests that feed sbx output use the
captured files, never hand-written strings. Hand-written fixtures are how
#17 and #21 shipped: the real `daemon status --json` carries `socket` and
`logs` fields that `{"status": "running"}` does not.

Exempt, because the spec names synthetic inputs for them:
- `classify_daemon_only_accepts_running` (status words sbx was not captured
  printing: `starting`, `not running`, `Running `, `RUNNING`);
- `classify_daemon_reports_unreadable_output_as_unrecognised` (`""`, `{}`,
  `{"status": 1}`, `error: socket`).

Probes that pair a healthy stdout with a keychain or auth **stderr** marker
still take their stdout from the captured running JSON. Only the stderr is
hand-written.

## Root cause

The executor read "replace the `Status: running` fixtures" as "make the
`Status: running` grep empty" and swapped one hand-written string for
another. The phase's acceptance criteria only grepped for the old text,
so nothing checked that the new strings came from `tests/fixtures/`.

## Definition of done

- [x] `grep -rn '"status": "{status}"' src` prints exactly one line, in
      `src/daemon/executor/sbx_tests.rs`
      (`classify_daemon_only_accepts_running`). Today it prints 3.
- [x] `grep -rnE 'r#"\{"status": "(running|stopped)"\}"#' src` prints
      nothing. Today it prints 11 lines.
- [x] `grep -rnE 'json!\(\{ *"status"' src` prints nothing.
- [x] No existing test is removed; every test that fed a hand-built probe
      still runs, now on the captured fixture.
- [x] `classify_preflight_maps_each_failure` still pins
      `DaemonNotRunning { detail: "stopped" }` for the stopped probe.
- [x] All four gates pass.
