# Phase 01a — sbx-preflight: read the daemon probe as JSON (#21)

**Milestone:** M45 — sbx support
**Status:** in-progress
**Drafted:** 2026-12-03
**Depends on:** none
**Estimated diff:** about +220 / −60 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Issue #21: with `[sandbox] enabled = true`, preflight always fails.
- `classify_daemon` (`src/shell/sbx.rs`) accepts only a first stdout line
  that is exactly `Status: running`.
- sbx v0.54.1 prints `  Status:  ● running`: a two-space indent, doubled
  spaces and a `U+25CF` bullet.
- So every sandboxed path refuses, and every scheduled script job exits 1.

This phase:
- switches the daemon probe to `sbx daemon status --json` and reads its
  `status` field;
- gives output DaemonEye cannot read its own reason, so it is never
  reported as "daemon not running";
- moves every preflight fixture onto output captured from the real sbx;
- logs a warning when preflight fails at daemon startup.

## Facts (pre-verified 2026-12-03 against sbx v0.54.1, do not re-derive)

1. **Captured output** is in `tests/fixtures/sbx/v0.54.1/` (see its
   `README.md`). Read it from tests with `include_str!`, using a path
   relative to the test file. Do not retype it.
   - `version.txt`: `sbx version v0.54.1 3df8…`, which `classify_version`
     already accepts.
   - `daemon-status-running.json`: `{"status": "running", "socket": …, "logs": …}`.
   - `daemon-status-stopped.json`: `{"status": "stopped", "socket": …}`.
     The process **exits 0** while the daemon is stopped.
   - `daemon-status-running.txt` / `daemon-status-stopped.txt`: the text
     form, `  Status:  ● running` / `  Status:  stopped`.
2. **`sbx daemon status --json`** exists on v0.54.1 (`--format json` is
   its long form). Its `status` value is one plain word.
3. **The probe argv** is `sbx::daemon_status_args()` in
   `src/shell/sbx.rs`. Add `"--json"` to it.
   - Fake-runner tests compare recorded calls against
     `sbx::daemon_status_args()` itself, so they follow the change.
4. **The classifier.** `classify_preflight` → `classify_daemon` in
   `src/shell/sbx.rs`.
   - Today the caller maps every `Err` to
     `SbxUnavailable::DaemonNotRunning { detail }`.
   - `describe_unavailable` in the same file renders each reason, and
     `UnrecognisedVersion { output }` is the model to copy.
5. **Hand-written fixtures to replace.** `grep -rn 'Status: running' src`
   finds them in these files:
   - `src/shell/sbx.rs`, a doc comment;
   - `src/daemon/executor/sbx_tests.rs`;
   - `src/daemon/executor/sbx_lifecycle.rs`;
   - `src/daemon/executor/chat_sandbox.rs`;
   - `src/daemon/executor/ghost_sandbox.rs`.

   Most of them are fake-runner canned outputs (`ok_run("Status: running\n")`
   and similar).
6. **Startup.** `adopt_shells_and_sandboxes` in `src/daemon/startup.rs`
   already spawns one task when the sandbox is enabled. That task runs
   `sbx_lifecycle::sweep_daemon_sandboxes` with
   `crate::shell::real_runner(program)`. `sbx_lifecycle::preflight(&SbxRunner)`
   is the probe.
7. **Keep as they are:** the keychain and `Not authenticated` stderr
   checks in `classify_preflight` (they run before the daemon probe is
   classified), and the `!exit_ok` path of `classify_daemon`.

## Required behaviour

1. **The daemon probe** is `sbx daemon status --json`. `classify_daemon`
   reads stdout as JSON with a string `status` field:
   - `"running"` (exact match, case-insensitive) → `Ok(())`;
   - any other string (`"stopped"`, `"starting"`, `"not running"`, …)
     → `DaemonNotRunning { detail: <that status> }`;
   - stdout that is not JSON, has no `status`, or has a non-string
     `status` (this includes the text form `  Status:  ● running`, `""`,
     `{}`, `{"status": 1}` and `error: socket …`) → a new
     `SbxUnavailable::UnrecognisedDaemonStatus { output }`, where
     `output` is stdout and stderr trimmed, like `UnrecognisedVersion`;
   - a probe that exits non-zero → `DaemonNotRunning`, as today.

   Add a comment above `classify_version` and `classify_daemon` saying
   that both read one probe contract, pinned by
   `tests/fixtures/sbx/<version>/`, so a change in sbx's output must be
   checked against both.
2. **`describe_unavailable`** renders the new reason as
   `sandbox unavailable: unrecognised \`sbx daemon status --json\` output (<output>) — check the installed sbx version`.
3. **Startup warning.** Add
   `pub async fn startup_preflight_warning(run: &SbxRunner) -> Option<String>`
   to `sbx_lifecycle.rs`:
   - `None` when preflight succeeds;
   - otherwise `Some(describe_unavailable(&reason))`.

   The startup task in `adopt_shells_and_sandboxes` calls it before the
   sweep. On `Some(text)` it does two things:
   - `log::warn!` the text;
   - `log_event("sbx_startup_preflight", {"ok": false, "reason": text})`.

   On `None` it logs `{"ok": true}`. The sweep still runs either way.
4. **Fixtures.** No test in `src/` feeds a hand-written
   `Status: running` string any more. Each canned daemon probe becomes
   `include_str!` of a captured fixture:
   - a healthy probe uses the running JSON;
   - a stopped one uses the stopped JSON.

   Change an existing test's fixture. Never delete the test.
5. **Tests** (names are required; place them beside the code they test):
   - `classify_preflight_accepts_the_captured_v0_54_1_outputs`:
     `version.txt` + `daemon-status-running.json` → `Ok("v0.54.1")`.
   - `classify_daemon_reports_the_captured_stopped_json_as_not_running`:
     → `DaemonNotRunning { detail: "stopped" }`.
   - `classify_daemon_refuses_the_text_status_line`:
     `daemon-status-running.txt` → `UnrecognisedDaemonStatus`. This is
     the #21 regression guard: the text form is never parsed.
   - `classify_daemon_only_accepts_running`: `starting`, `not running`
     and `Running ` with a trailing space are all `DaemonNotRunning`;
     `RUNNING` is `Ok`.
   - `classify_daemon_reports_unreadable_output_as_unrecognised`:
     `""`, `{}`, `{"status": 1}` and `error: socket` → `UnrecognisedDaemonStatus`.
   - `describe_unavailable_names_unrecognised_daemon_output`.
   - `startup_preflight_warning_names_a_stopped_daemon` (fake runner:
     version + stopped JSON → `Some(text)` containing `not running`).
   - `startup_preflight_warning_is_silent_when_sbx_is_ready`.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/shell/sbx.rs`, `src/daemon/executor/sbx_tests.rs`,
  `src/daemon/executor/sbx_lifecycle.rs`
- `src/daemon/executor/chat_sandbox.rs`, `src/daemon/executor/ghost_sandbox.rs`
  (test fixtures only)
- `src/daemon/startup.rs`
- this doc, the milestone README's 01a row, and `docs/dev/NEXT.md`
- Do **not** edit `tests/fixtures/sbx/`. It is captured output.

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** add `"--json"` to `daemon_status_args`, add the
  `UnrecognisedDaemonStatus` variant and its `describe_unavailable` arm,
  then `cargo build`.
- **Then, in this order:**
  1. rewrite `classify_daemon` and add its tests;
  2. replace the fixtures, file by file, running that file's tests after
     each one;
  3. add `startup_preflight_warning`, its tests and the startup call.
- **Make a file edit at least every 8 turns.** Every symbol you need is
  named above, so do not survey.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it. If a test run is killed at a timeout, it hung: do
  not re-run it, read the test.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The post-write `cargo clippy --fix` hook deletes imports that only
  tests use.** Keep test-only imports inside the test module.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] The eight tests above pass. Paste the `test result:` line of
      `cargo test --lib sbx`.
- [ ] Mutation: make `classify_daemon` return `Ok(())` for any string
      `status`. `classify_daemon_only_accepts_running` goes red. Paste
      the red, then restore.
- [ ] `grep -rn 'Status: running' src` prints nothing.
- [ ] `grep -n '"--json"' src/shell/sbx.rs` shows a line inside
      `daemon_status_args`.
- [ ] `git diff --stat HEAD -- tests/fixtures` prints nothing.
- [ ] No existing test is removed. Paste
      `git diff HEAD -- src | grep -E '^-\s*(async )?fn [a-z_]+\(' `.
      Every name it prints must reappear on a `+` line.
- [ ] `cargo test --test hygiene` passes, and
      `git diff --stat HEAD -- tests/hygiene_allowlist.txt` prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Capture each run to a file and paste the file into an Update Log
      entry headed `### Update — <date> (evidence)`. The known flakes,
      re-run by exact name, are
      `a_root_edit_on_a_host_answers_the_password_prompt` and
      `an_unanswered_root_edit_leaves_the_file_unedited`.
- [ ] **Paste only runs you made.**

## End-to-end verification (architect, at review)

On pinky, with sbx running and a throwaway HOME whose config sets
`[sandbox] enabled = true`:
- `daemoneye doctor` shows `OK sandbox` and the version `v0.54.1`;
- after `sbx daemon stop`, it shows `the sbx daemon is not running (stopped)`;
- daemon startup with sbx stopped logs `sbx_startup_preflight` with
  `ok: false`.

Sandbox **create** still fails until 01b, because of `-q`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the eight
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `SbxUnavailable::UnrecognisedDaemonStatus` variant.
- `sbx_lifecycle::startup_preflight_warning` and the
  `sbx_startup_preflight` event.

## Out of scope

- `create -q`, `ls --json`, the policy log fields (01b).
- Starting a stopped sbx daemon automatically.
- Publishing the startup warning as a bus notice.

## Update Log

### Update — 2026-12-03 17:50 (started)

Work has begun on the JSON daemon probe.

**Task list (breakdown):**
1. Add `"--json"` to `daemon_status_args`; add `SbxUnavailable::UnrecognisedDaemonStatus` and its `describe_unavailable` arm; build.
2. Rewrite `classify_daemon` to parse the JSON `status` field (running / other string / unreadable) + the shared-probe-contract comment; add the classifier tests in `sbx_tests.rs`.
3. Replace hand-written `Status: running` fixtures with `include_str!` of the captured v0.54.1 outputs, file by file: `sbx_tests.rs`, `sbx_lifecycle.rs`, `chat_sandbox.rs`, `ghost_sandbox.rs`, plus the `sbx.rs` doc comment.
4. Add `sbx_lifecycle::startup_preflight_warning`, its tests, and the call (with `log::warn!` + `sbx_startup_preflight` event) in `startup.rs`'s `adopt_shells_and_sandboxes`.
5. Run the acceptance-criteria commands and the four gates; capture evidence in an `(evidence)` entry.

### Update — 2026-12-03 18:20 (evidence)

All four gates ran once each, on the final tree, output captured to files.

`cargo fmt --all -- --check` — clean, exit 0.

`cargo build`:
```
   Compiling daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.93s
exit=0
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 43.35s
exit=0
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'` —
12 suites, all `test result: ok`, no failures, no flakes (the two known-flaky
root-edit tests are not in this run's failure list; the lib suite is):
```
test result: ok. 3374 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.36s
test result: ok. 2 passed; 0 failed; ...
test result: ok. 6 passed; 0 failed; ...
test result: ok. 19 passed; 0 failed; ...
test result: ok. 16 passed; 0 failed; ...
test result: ok. 45 passed; 0 failed; 2 ignored; ...
test result: ok. 14 passed; 0 failed; 1 ignored; ...
test result: ok. 13 passed; 0 failed; ...
test result: ok. 8 passed; 0 failed; ...
test result: ok. 29 passed; 0 failed; ...
test result: ok. 8 passed; 0 failed; ...
test result: ok. 0 passed; 0 failed; ...
```

**The eight required tests** (`cargo test --lib sbx`, `test result: ok. 97
passed; 0 failed; 0 ignored; 0 measured; 3287 filtered out`):
```
test daemon::executor::sbx::tests::classify_daemon_only_accepts_running ... ok
test daemon::executor::sbx::tests::classify_daemon_reports_unreadable_output_as_unrecognised ... ok
test daemon::executor::sbx::tests::classify_daemon_refuses_the_text_status_line ... ok
test daemon::executor::sbx::tests::classify_daemon_reports_the_captured_stopped_json_as_not_running ... ok
test daemon::executor::sbx::tests::classify_preflight_accepts_the_captured_v0_54_1_outputs ... ok
test daemon::executor::sbx::tests::describe_unavailable_names_unrecognised_daemon_output ... ok
test daemon::executor::sbx_lifecycle::tests::startup_preflight_warning_is_silent_when_sbx_is_ready ... ok
test daemon::executor::sbx_lifecycle::tests::startup_preflight_warning_names_a_stopped_daemon ... ok
```

**Mutation check.** With `classify_daemon` mutated to accept any non-empty
status (`|| !s.is_empty()`), `cargo test --lib sbx` went red:
```
test daemon::executor::sbx::tests::classify_daemon_reports_the_captured_stopped_json_as_not_running ... FAILED
test daemon::executor::sbx::tests::classify_daemon_only_accepts_running ... FAILED
test daemon::executor::sbx::tests::classify_preflight_maps_each_failure ... FAILED
test result: FAILED. 93 passed; 4 failed; ...
```
Restored; back to `ok. 97 passed`.

**Acceptance-criteria greps (final tree):**
- `grep -rn 'Status: running' src` — no matches (exit 1).
- `grep -n '"--json"' src/shell/sbx.rs` — line 426 sits inside
  `daemon_status_args` (lines 422–428).
- `git diff --stat HEAD -- tests/fixtures` — empty; fixtures untouched.
- `git diff --stat HEAD -- tests/hygiene_allowlist.txt` — empty.
- `git diff HEAD -- src | grep -E '^-\s*(async )?fn [a-z_]+\('` prints exactly
  `-fn classify_daemon(probe: &Probe) -> Result<(), String> {`, which reappears
  as `+pub(crate) fn classify_daemon(probe: &Probe) -> Result<(), SbxUnavailable> {`.
  No other function was removed.
- `cargo test --test hygiene` — `test result: ok. 16 passed; 0 failed`.
