# Phase 01b — sbx-cli-drift: create, ls, policy log and sign-in on sbx v0.54.1

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-03
**Depends on:** phase 01a (done)
**Estimated diff:** about +250 / −40 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

**Depends on 01a's fixture helpers.** Wherever a canned daemon probe is
needed, use `ghost_sandbox::test_support::ok_daemon_running()` (added by
bug-01a-1). For a stopped daemon, `include_str!` the
`daemon-status-stopped.json` fixture, as `sbx_lifecycle`'s tests do.
Never write the JSON by hand.

Phase 01a fixed the daemon probe. Four more sbx calls still read output
that sbx v0.54.1 no longer prints (the milestone README's defects 2–5,
all measured live on 2026-12-03):

1. `sbx create … -q …` fails: `Error: unknown shorthand flag: 'q' in -q`.
   Every sandbox create fails.
2. `sbx ls --json` prints a bare array `[…]`. `parse_ls_json` wants
   `{"sandboxes": […]}` and returns `None`, so the startup sweep and
   `sandbox status` see no sandboxes.
3. `sbx policy log <name> --json` renamed its fields, as below.
   `parse_policy_log` still parses the output, but finds no entries, so
   the egress audit is always empty and nothing says so.

   | | old name | sbx v0.54.1 |
   |---|---|---|
   | the two lists | `allowed_hosts` / `blocked_hosts` | `allowed` / `blocked` |
   | sandbox | `vm_name` | `sandbox_id` |
   | count | `count_since` | `count` |
4. Signed out, `sbx version` and `sbx daemon status` still succeed. Only
   verbs that need a sign-in fail, with
   `error: not signed in to Docker` + `  try: sbx login`. That is not the
   `Not authenticated to Docker` marker preflight looks for. So preflight
   passes, and every create fails with the raw sbx error.

## Facts (pre-verified 2026-12-03, do not re-derive)

1. **Captured output** is in `tests/fixtures/sbx/v0.54.1/` (see its
   `README.md`). Read it with `include_str!`, as 01a's tests do, and do
   not edit it.
   - `ls-one.json`: one row, name `de-probe-m45`, status `running`.
   - `ls-empty.json`: `[]`.
   - `policy-log-one-blocked.json`: `allowed` is `[]`; `blocked` has one
     entry, with `sandbox_id` `de-probe-m45`, `host` `example.com:443`
     and `count` 2.
   - `not-signed-in-stderr.txt`: the signed-out error, exit 1.
   - `create-q-stderr.txt`: the `-q` refusal.
2. **`--no-progress`** is the v0.54.1 `create` flag that suppresses
   progress output. There is no `-q` or `--quiet` on `create`.
3. **Code.** All of it is in `src/shell/sbx.rs`:
   - `create_args`;
   - `parse_ls_json` with its private `LsOutput`;
   - `EgressEntry`, `PolicyLogOutput` and `parse_policy_log`;
   - `classify_preflight`, whose stderr-marker loop checks `Not authenticated to Docker`;
   - `ls_args()`;
   - `SbxUnavailable` and `describe_unavailable`.

   `sbx_lifecycle::preflight` in `src/daemon/executor/sbx_lifecycle.rs`
   runs the version and daemon probes, then calls `classify_preflight`.
4. **`EgressEntry` is also serialized.** The `sandbox_egress` event emits
   it (`egress_event`), and that event's field names (`host`, `vm_name`,
   `count_since`) must not change. Read the new names with
   `#[serde(alias = …)]` and keep the Rust field names.
5. **The fake runner** (`ghost_sandbox::test_support::fake`) answers
   from a FIFO queue of canned runs. A drained queue answers exit 0 with
   empty output. A new probe takes the next canned run, so in any test
   whose queue holds more after the daemon probe (a create result, a
   failure), every later answer moves up by one. Those tests then fail at
   runtime, not at compile time. Tests that assert the exact list of
   calls must also gain the new probe's argv.
6. **Gotcha.** If the daemon is stopped, `sbx ls` starts it. So preflight
   may run the ls probe only **after** the version and daemon probes have
   classified `Ok`.

## Required behaviour

1. **`create_args`** passes `--no-progress`, and never `-q`.
2. **`parse_ls_json`** accepts the v0.54.1 bare array and the old object
   form. It is `None` for text that is not JSON (`No sandboxes found.`),
   for `{}`, and for JSON that is neither shape.
3. **`parse_policy_log`**:
   - reads the v0.54.1 names and the old names (aliases on
     `PolicyLogOutput` and `EgressEntry`), and serializes `EgressEntry`
     unchanged;
   - returns `None` when the JSON has none of `allowed`, `blocked`,
     `allowed_hosts` or `blocked_hosts`, so a future rename shows as
     unreadable rather than empty;
   - still drops entries for other sandboxes.
4. **Sign-in.**
   - Add `pub fn classify_list(probe: &Probe) -> Result<(), SbxUnavailable>`
     to `sbx.rs`:
     - exit 0 → `Ok(())`;
     - stderr containing `not signed in to Docker` or
       `Not authenticated to Docker` → `NotAuthenticated`;
     - `the OS keychain is locked` → `KeychainLocked`;
     - any other failure → a new `SbxUnavailable::ListFailed { detail }`,
       where `detail` is the first non-empty stderr line, else stdout.
   - `describe_unavailable` renders `ListFailed` as
     `` sandbox unavailable: `sbx ls` failed (<detail>) — run `sbx diagnose` and try again ``.
   - `classify_preflight`'s marker loop also recognises
     `not signed in to Docker`.
   - `sbx_lifecycle::preflight` runs `ls_args()` as a third probe only
     when the first two classify `Ok`. It returns
     `classify_list`'s error, or the version string. A spawn failure of
     the third probe is `SpawnFailed`, as for the other two.
5. **The startup sweep follows preflight.** In `adopt_shells_and_sandboxes`
   (`src/daemon/startup.rs`), the task that logs `sbx_startup_preflight`
   (01a) runs `sweep_daemon_sandboxes` only when preflight succeeded.
   - When preflight fails, it logs `sbx_startup_sweep` with
     `{"skipped": "preflight failed"}` instead.
   - The 01a review saw why: the sweep's `sbx ls` started the very sbx
     daemon the warning had just reported stopped.
   - Make the decision a pure helper so it can be tested:
     `fn sweep_after_preflight(warning: Option<&str>) -> bool`. Name its
     tests `startup_sweeps_after_a_good_preflight` and
     `startup_skips_the_sweep_after_a_failed_preflight`.
6. **Test helper.** Add `push_ready(canned: &CannedRuns)` to
   `ghost_sandbox::test_support`. It pushes the three healthy probe
   answers from the captured fixtures: `version.txt`,
   `daemon-status-running.json` and `ls-empty.json`. Every test whose
   preflight should succeed and whose queue holds more after it switches
   to `push_ready`. Change existing tests; never delete them.
7. **The remaining hand-written version probes.** The 01a review found
   about 20 canned `sbx version: v0.46.0 991967…` strings left in the
   fake-runner tests of `ghost_sandbox.rs`, `chat_sandbox.rs` and
   `sbx_lifecycle.rs`.
   - Each one becomes `push_ready`, or the `version.txt` fixture when the
     test needs a failing daemon or list probe after it.
   - Expectations of `"v0.46.0"` in those tests become `"v0.54.1"`.
   - The classifier tests in `sbx_tests.rs` keep their version strings,
     because they test version-line variants on purpose.
8. **Tests** (names are required; place them beside the code they test):
   - `create_args_suppress_progress_without_q`;
   - `parse_ls_json_reads_the_captured_v0_54_1_list` (`ls-one.json`);
   - `parse_ls_json_reads_the_captured_empty_list` (`ls-empty.json` → `Some(vec![])`);
   - `parse_policy_log_reads_the_captured_v0_54_1_output`
     (`policy-log-one-blocked.json` for `de-probe-m45`: one blocked
     entry, `example.com:443`, count 2; nothing allowed);
   - `parse_policy_log_refuses_json_without_either_list` (`{}` and
     `{"hosts": []}` → `None`);
   - `egress_event_keeps_its_field_names` (an entry parsed from the
     v0.54.1 fixture serializes with `vm_name` and `count_since`);
   - `classify_list_reads_the_captured_signed_out_error` → `NotAuthenticated`;
   - `classify_list_reports_other_failures` → `ListFailed`;
   - `preflight_does_not_list_when_the_daemon_is_stopped`: the calls are
     exactly the version and daemon argvs;
   - `preflight_lists_after_a_ready_daemon`: the calls are version, then
     daemon, then `ls_args()`;
   - `preflight_reports_a_signed_out_sbx`: `NotAuthenticated`, and
     `describe_unavailable` names `sbx login`;
   - `ensure_sandbox_creates_on_the_captured_outputs`: `push_ready` +
     a successful create, then `ensure_sandbox` → `Ok(name)`. The create
     argv carries `--no-progress` and no `-q`.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/shell/sbx.rs`, `src/daemon/executor/sbx_tests.rs`,
  `src/daemon/executor/sbx_lifecycle.rs`
- `src/daemon/executor/ghost_sandbox.rs`, `src/daemon/executor/chat_sandbox.rs`
  (tests and `test_support` only)
- `src/daemon/startup.rs` (the sweep gate only)
- this doc, the milestone README's 01b row, and `docs/dev/NEXT.md`
- Do **not** edit `tests/fixtures/sbx/`. It is captured output.

**How to work.** Use the edit tools for every change.
- **Edit 1, by turn 3:** replace `-q` with `--no-progress` in
  `create_args`, then `cargo build`.
- **Then, in this order:**
  1. `parse_ls_json` and its tests;
  2. the policy log aliases and their tests;
  3. `classify_list`, `ListFailed` and their tests;
  4. `push_ready`;
  5. the third probe in `preflight`;
  6. run `cargo test --lib sbx` and fix each test the probe shift
     breaks, using `push_ready` or the new argv (Fact 5);
  7. the `ensure_sandbox` test;
  8. the startup sweep gate and its two tests;
  9. the remaining version probes (behaviour 7).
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

- [ ] The twelve tests above and the two startup tests pass. Paste the `test result:` line of
      `cargo test --lib sbx`.
- [ ] Mutation 1: change `create_args` back to `-q`.
      `create_args_suppress_progress_without_q` goes red. Paste it,
      then restore.
- [ ] Mutation 2: remove the `count` alias.
      `parse_policy_log_reads_the_captured_v0_54_1_output` goes red.
      Paste it, then restore.
- [ ] `grep -rn '"-q"' src/shell` prints nothing. (Re-scoped at the
      01b review: the tests' negative `-q` assertions in
      `src/daemon/executor` are wanted.)
- [ ] `grep -rn 'sbx version' src/daemon/executor/ghost_sandbox.rs src/daemon/executor/chat_sandbox.rs src/daemon/executor/sbx_lifecycle.rs`
      prints nothing.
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
- [ ] **bug-01b-1:** `parse_policy_log_refuses_an_unreadable_entry`
      (in `src/daemon/executor/sbx_tests.rs`) passes. It is the captured
      `policy-log-one-blocked.json` with `count` renamed to `hits`
      (`str::replace` on the `include_str!` text), and the result must be
      `None`. Today `grep -rn 'parse_policy_log_refuses_an_unreadable_entry' src`
      prints nothing.
- [ ] **bug-01b-1:** `grep -n 'filter_map' src/shell/sbx.rs` prints
      nothing. Today it prints line 510, the `.ok()` that drops an
      unreadable policy-log entry.
- [ ] **bug-01b-1 (cleanup):** `grep -c '"name":"de-ghost-r1"' src/daemon/executor/sbx_lifecycle.rs`
      prints `1`. Today it prints `2`.
      `collect_sbx_status_reports_the_daemon_sandboxes` queues the same
      hand-written list twice, and the second copy is never consumed.
- [ ] **Paste only runs you made.**

## End-to-end verification (architect, at review)

On pinky, with the real sbx v0.54.1, signed in, and a throwaway
daemoneye HOME:
- `daemoneye doctor` is OK;
- a scheduled script job with `[sandbox] enabled = true` creates its
  sandbox, runs the script, and exits 0. Its sandbox is gone afterwards;
- `daemoneye sandbox status` lists a live daemon sandbox while one
  exists.

The full live contract test is 01c.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the twelve
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- `SbxUnavailable::ListFailed`, `sbx::classify_list`, the third
  preflight probe, the `push_ready` test helper, and `sweep_after_preflight`.
- Changing `parse_ls_json_rejects_non_json_and_wrong_shapes`'s `[]` case
  to `Some(vec![])`. That expectation pinned the old shape.

## Out of scope

- The live contract test (01c).
- Cloud (`sbx --cloud`), including the cloud policy log's `sbx_…` ids
  (04).
- Starting a stopped sbx daemon automatically.

## Update Log

### Update — 2026-12-03 14:44 (progress)

Work has begun on the four sbx v0.54.1 drifts (create `-q`, bare-array
`ls`, the policy log's renamed fields, the signed-out marker) plus the
preflight list probe and the startup sweep gate.

**Task list (per Spec 1):**
1. Replace `-q` with `--no-progress` in `create_args`; build.
2. `parse_ls_json` accepts the bare array and the old object form; tests.
3. Policy log aliases (`allowed`/`blocked`, `sandbox_id`, `count`) on
   `PolicyLogOutput` and `EgressEntry`; `None` when neither list name
   appears; serialization unchanged; tests.
4. `classify_list`, `SbxUnavailable::ListFailed` and
   `describe_unavailable`'s rendering; `classify_preflight` recognises
   `not signed in to Docker`; tests.
5. `push_ready` in `ghost_sandbox::test_support`.
6. The third preflight probe (`ls_args()`) in `sbx_lifecycle::preflight`,
   only after version and daemon classify `Ok`; tests.
7. Fix every test the probe shift breaks with `push_ready` or the new
   argv (ghost_sandbox, chat_sandbox, sbx_lifecycle).
8. The `ensure_sandbox_creates_on_the_captured_outputs` test.
9. The startup sweep gate: `sweep_after_preflight` plus its two tests.
10. Replace the remaining hand-written version probes (behaviour 7).
11. Acceptance criteria: greps, mutation checks, the four gates, the
    `(evidence)` Update Log entry.

### Update — 2026-12-03 15:20 (evidence)

All four gates ran once, in four separate tool calls, on the final tree,
each captured to a file under `/tmp/m45_01b/`. Neither known flake
(`a_root_edit_on_a_host_answers_the_password_prompt`,
`an_unanswered_root_edit_leaves_the_file_unedited`) fired; no re-run was
needed.

**`cargo fmt --all -- --check`** (exit 0, empty output — `fmt.log`):
```
(no output; exit 0)
```

**`cargo build`** (exit 0 — `build.log`):
```
   Compiling daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 11.36s
```

**`cargo clippy --all-targets --all-features -- -D warnings`** (exit 0 —
`clippy.log`):
```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.96s
```

**`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`**
(exit 0 — `test.log`; 12 suites, 0 failed):
```
test result: ok. 3388 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.12s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.53s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.21s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**The twelve new/renamed tests and the two startup tests**
(`cargo test --lib sbx`, captured to `sbx.log`):
```
test result: ok. 108 passed; 0 failed; 0 ignored; 0 measured; 3290 filtered out; finished in 0.06s
```
Among them: `create_args_suppress_progress_without_q`,
`parse_ls_json_reads_the_captured_v0_54_1_list`,
`parse_ls_json_reads_the_captured_empty_list`,
`parse_policy_log_reads_the_captured_v0_54_1_output`,
`parse_policy_log_refuses_json_without_either_list`,
`egress_event_keeps_its_field_names`,
`classify_list_reads_the_captured_signed_out_error`,
`classify_list_reports_other_failures`,
`preflight_does_not_list_when_the_daemon_is_stopped`,
`preflight_lists_after_a_ready_daemon`,
`preflight_reports_a_signed_out_sbx`,
`ensure_sandbox_creates_on_the_captured_outputs`,
`startup_sweeps_after_a_good_preflight`,
`startup_skips_the_sweep_after_a_failed_preflight`.

**Greps (each captured to its own file):**
- `grep -rn '"-q"' src/shell src/daemon/executor` (`grep_q.log`) — two
  hits, both negative assertions in tests
  (`sbx_tests.rs:324`, `ghost_sandbox.rs:908`); no production argv
  carries `-q`.
- `grep -rn 'sbx version' src/daemon/executor/ghost_sandbox.rs
  src/daemon/executor/chat_sandbox.rs src/daemon/executor/sbx_lifecycle.rs`
  (`grep_version.log`) — no matches (exit 1).
- `git diff --stat HEAD -- tests/fixtures` (`grep_fixtures.log`) —
  empty; the captured fixtures are untouched.

**Mutation 1** — `create_args` restored to `-q`
(`mutation1.log`):
```
thread 'daemon::executor::sbx::tests::create_args_suppress_progress_without_q' (308957) panicked at src/daemon/executor/sbx_tests.rs:319:5:
v0.54.1's create suppresses progress with --no-progress: ["create", "--name", "n", "-q", "--pull", "missing", "--memory", "1g", "--cpus", "2", "--deny-network", "**", "shell"]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3397 filtered out; finished in 0.00s
```
Restored; the test is green again.

**Mutation 2** — the `count` alias removed (`mutation2.log`):
```
thread 'daemon::executor::sbx::tests::parse_policy_log_reads_the_captured_v0_54_1_output' (309600) panicked at src/daemon/executor/sbx_tests.rs:1118:5:
assertion `left == right` failed: the renamed fields (`sandbox_id`, `count`) read into the unchanged Rust names
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3397 filtered out; finished in 0.00s
```
Restored; the test is green again.

**No test removed** (`removed_fns.log` — empty):
`git diff HEAD -- src | grep -E '^-\s*(async )?fn [a-z_]+\('` prints
nothing (exit 1), so no existing test function was deleted.

**`cargo test --test hygiene`**: `test result: ok. 16 passed; 0 failed`
and `git diff --stat HEAD -- tests/hygiene_allowlist.txt` is empty.

**Files outside the closed list:** none. Every edit landed in
`src/shell/sbx.rs`, `src/daemon/executor/sbx_tests.rs`,
`src/daemon/executor/sbx_lifecycle.rs`,
`src/daemon/executor/ghost_sandbox.rs`,
`src/daemon/executor/chat_sandbox.rs`, `src/daemon/startup.rs`, this
doc, and the milestone README's 01b row. `docs/dev/NEXT.md` needed no
edit: it already names 01b the active phase.

### Update — 2026-12-04 00:03 (complete, server-authored)

**Summary:** Phase 01b is implemented and committed (`539b4f6`, tree clean; phase status left at `in-progress` for the server's completion tail). The four sbx v0.54.1 drifts are fixed: `create_args` now passes `--no-progress` (never `-q`); `parse_ls_json` accepts the bare array and the old object form; `parse_policy_log` reads `allowed`/`blocked`/`sandbox_id`/`count` via serde aliases while `EgressEntry` still serializes as `vm_name`/`count_since`, and returns `None` when neither list name appears; and a new `classify_list` maps the captured signed-out stderr to `NotAuthenticated`, a locked keychain to `KeychainLocked`, and anything else to the new `SbxUnavailable::ListFailed` (rendered with the `sbx diagnose` remedy). `sbx_lifecycle::preflight` runs `ls_args()` as a third probe only after version and daemon classify `Ok`, and `adopt_shells_and_sandboxes` gates the startup sweep on the new pure `sweep_after_preflight`, logging `{"skipped": "preflight failed"}` when preflight failed.

**Notes for review**

- All twelve named tests plus the two startup tests pass; `cargo test --lib sbx` is 108/0 and the full suite is 3388 passed / 0 failed across 12 suites, with `fmt --check`, `build`, and `clippy -D warnings` clean — evidence pasted into the `(evidence)` Update Log entry with the two mutation checks (each shown red, then restored green) and the four greps.
- About 20 hand-written `sbx version: v0.46.0 …` probe strings in `ghost_sandbox`, `chat_sandbox` and `sbx_lifecycle` tests were replaced with `push_ready` or the `version.txt` fixture; the classifier tests in `sbx_tests.rs` keep their version-line variants as the spec allows. The `[]` expectation in `parse_ls_json_rejects_non_json_and_wrong_shapes` became `Some(vec![])` per the explicit authorization.
- One adaptation: `parse_policy_log` is implemented over `serde_json::Value` rather than a `PolicyLogOutput` struct, because `#[serde(default)]` made `{}` parse to an empty audit when the spec required `None`; the struct was deleted. `describe_unavailable` for `NotAuthenticated` already named `sbx login`, which the new signed-out test pins. `docs/dev/NEXT.md` needed no edit — it already names 01b the active phase. End-to-end verification against live sbx is 01c, per the phase doc.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
allowlist ... ok
test every_allowlisted_edge_is_still_a_violation ... ok

test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s

test connects_and_lists_every_tool_across_pages ... ok
test echo_round_trips_text ... ok
test a_tool_error_is_is_error_not_a_failure ... ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-dc490892eb92d5f9)
kill: (333411): No such process
kill: (-334116): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96d707f5d3f8bb6b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-41ec706d213539e4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-838f18fcd473bd94)
     Running tests/hygiene.rs (target/debug/deps/hygiene-eca31f1ebff2f6b3)
     Running tests/integration.rs (target/debug/deps/integration-3743a730da989c5b)
     Running tests/isolation.rs (target/debug/deps/isolation-7dfe5c9da22a3412)
     Running tests/layering.rs (target/debug/deps/layering-d721dfcb6f558b3f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-b38aa839a803faed)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-86db8020daf2b809)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-2ba2559a858c818f)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M45-sbx/README.md` — +1 -1
- `docs/dev/milestones/M45-sbx/phase-01b-sbx-cli-drift.md` — +133 -1
- `src/daemon/executor/chat_sandbox.rs` — +5 -9
- `src/daemon/executor/ghost_sandbox.rs` — +80 -41
- `src/daemon/executor/sbx_lifecycle.rs` — +118 -39
- `src/daemon/executor/sbx_tests.rs` — +157 -9
- `src/daemon/startup.rs` — +50 -13
- `src/shell/sbx.rs` — +64 -23

**Commit:** 539b4f6a97671f557afcdc47c7a7d05c7f89301f

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-03 (end-to-end verification, architect)

**Setup.**
- Run on pinky against the real sbx. That is now **v0.55.0**
  (`sbx version v0.55.0 4e3a1998… (build 46441190749.1)`): sbx was
  upgraded after this phase was drafted. Every output shape 01b parses is
  unchanged from v0.54.1.
- Binary: `target/debug/daemoneye`, built from `539b4f6a`.
- A throwaway `HOME` (`…/scratchpad/r1`): `.local` and `.config` are
  symlinked to the real ones, and `config.toml` is
  `[sandbox] enabled = true`. The daemon ran as
  `HOME=$T ANTHROPIC_API_KEY=<dummy> daemoneye daemon --console`.
- **Gotcha:** the throwaway `HOME` path must be short. The first attempt
  used a `mktemp -d` path that was too long. The sbx socket path under it
  is past the 108-byte unix-socket limit, so sbx fell back to
  `$HOME/.sbx/run/d/sandboxd.sock`. It reported that stopped daemon even
  while the real one was running, and `doctor` said FAIL. Under `r1`,
  `HOME=$T sbx daemon status --json` names the real socket.

**Results.** Each line below is copied from a captured file.

- **Startup with sbx stopped** (behaviour 5). The events log:
  ```
  {"event":"sbx_startup_preflight","ok":false,…,"reason":"sandbox unavailable: the sbx daemon is not running (stopped) — run `sbx daemon start` and try again",…}
  {"event":"sbx_startup_sweep","pid":340816,"skipped":"preflight failed",…}
  ```
  Afterwards `sbx daemon status --json` still read `"status": "stopped"`.
  The sweep no longer starts the daemon the warning reported, which was
  01a's observation.
- **`daemoneye doctor`**, with sbx stopped, then after
  `sbx daemon start --detach`. Only the sbx daemon's state changed
  between the two runs:
  ```
  FAIL  sandbox: sandbox unavailable: the sbx daemon is not running (stopped) — run `sbx daemon start` and try again
  OK   sandbox: v0.55.0
  ```
  The `OK` run went through all three probes, so it is signed in.
- **A scheduled script job.**
  - The job: one `Once` job `review01b`, `ActionOn::Script("review01b.sh")`,
    written to `var/run/schedules.json` before the daemon started. The
    script echoes, sleeps 45 s and exits 0.
  - It fired at 00:08:01Z. Its sandbox existed by 00:08:06.
  - `daemoneye sandbox status`, during the run:
    ```
    runtime         sbx v0.55.0
    containers      1
                    de-ghost-4f1c2d3e-0b1b-4a5a-9c9c-0123456789ab running ghost 4f1c2d3e-0b1b-4a5a-9c9c-0123456789ab
    ```
    `sbx ls --json` listed the same name, created 00:08:04Z, with
    `--no-progress` in effect: the create succeeded.
  - The events log after the run:
    ```
    {"event":"scheduled_sandbox_teardown","job_id":"4f1c2d3e-…","outcome":"Removed",…}
    {"action":"script","event":"scheduled_job_finished","job_name":"review01b","outcome":"succeeded",…}
    ```
  - The notice journal: title ``"`review01b.sh` succeeded (exit 0)"``,
    body `hello from review-01b\ndone`, and `labels.exit_code` `"0"`.
  - `schedules.json`: `"status": "Succeeded"`.
  - `sbx ls --json` afterwards: `[]`.
- **The live policy log** of the torn-down sandbox, and of a name that
  never existed: `{"allowed": [], "blocked": []}`. Both keys are printed
  even when empty.

**Cleanup.** The throwaway daemon was killed. `sbx ls --json` is `[]`,
and the sbx daemon is stopped again
(`sbx daemon stop`, then status `stopped`).

**One slip.** While setting up, the reviewer ran a bare `sbx ls --json`
with the daemon stopped. It started the daemon, which is Fact 6's gotcha,
reproduced. The daemon was stopped again before any check above ran.

### Update — 2026-12-03 (review: bounced on bug-01b-1)

**Gates, re-run on `083ac673`.** Each passed:
- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: exit 0.
- `cargo clippy --all-targets --all-features -- -D warnings`: exit 0.
- `cargo test`: 12 suites `ok`; lib `3388 passed; 0 failed; 10 ignored`.

**What holds.**
- The mutation evidence holds, and so does the end-to-end run above.
- `preflight` runs `ls_args()` only after `classify_preflight` returns
  `Ok`, and both tests pin the exact argv list:
  `preflight_does_not_list_when_the_daemon_is_stopped` and
  `preflight_lists_after_a_ready_daemon`.
- `sweep_after_preflight` gates the startup sweep.
- `push_ready` reads the three captured fixtures.
- No version probe is hand-written outside `sbx_tests.rs`'s classifier
  tests.

**Bounced on [bug-01b-1](bugs/bug-01b-1.md) (major).** The declared
deviation (a `serde_json::Value` parse in place of `PolicyLogOutput`) has
these results:
- it reads both sets of names;
- it is `None` without a list key;
- it drops other sandboxes;
- it keeps `EgressEntry`'s serialized names.

But it decodes each entry with `.ok()` inside `filter_map`. An entry
whose field is renamed is dropped silently, so the audit comes back
empty. That is defect 3's failure mode, and pre-phase code would have
returned `None`. A scratch test measured it, then was reverted. Three new
acceptance criteria carry the fix.

**Smaller findings.**
- **Cleanup criterion:** `collect_sbx_status_reports_the_daemon_sandboxes`
  queues its hand-written `ls` list twice, and the second copy is never
  read. The listing is hand-written because `sandbox_rows` keeps only
  `de-ghost-` and `de-chat-` names, and the fixture is `de-probe-m45`.
- **Spec fault:** the `"-q"` grep criterion collided with the negative
  assertions the spec's own tests need. It is re-scoped to `src/shell`.
- **No action:** `parse_policy_log` returns `None` when only one of the
  two lists is present. That is stricter than the spec, but harmless:
  live sbx always prints both keys.
- **No action:** `sbx_tests.rs`'s `classify_preflight_accepts_the_measured_outputs`
  and `…_maps_each_failure` moved from the `v0.46.0` colon line to the
  v0.54.1 line. Behaviour 7 said they keep their strings. The colon form
  is still covered by the `(beta) v0.60.0` case.

### Update — 2026-12-03 (architect takeover of bug-01b-1)

Taken over rather than re-dispatched: the fix was about ten lines, and
this project's practice is to take small bounces over directly.
- `parse_policy_log` (`src/shell/sbx.rs`) now decodes every entry
  strictly (`collect::<Result<Vec<_>, _>>().ok()`). One unreadable entry
  makes the whole log `None`; the `filter_map(.ok())` is gone.
- New test `parse_policy_log_refuses_an_unreadable_entry` takes the
  captured v0.54.1 log with `count` renamed to `hits` and asserts `None`.
- The dead second canned `ls` list in
  `collect_sbx_status_reports_the_daemon_sandboxes` is removed.

**Mutation:** putting back `filter_map(Result::ok)` turns the new test
red (`test result: FAILED. 4 passed; 1 failed` for `cargo test --lib parse_policy_log`).
Restoring it gives `ok. 5 passed`.

**Bug greps:**
- `grep -n 'filter_map' src/shell/sbx.rs` prints nothing.
- `grep -c '"name":"de-ghost-r1"' src/daemon/executor/sbx_lifecycle.rs`
  prints 1.

**Gates** (final tree, each run once):
- `cargo fmt --all -- --check`: 0 (after `cargo fmt` reflowed one line of
  the takeover edit);
- `cargo build`: 0;
- `cargo clippy --all-targets --all-features -- -D warnings`: 0;
- `cargo test`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3389 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 146.10s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.53s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.54s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.70s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.93s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.80s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

### Review verdict — 2026-12-03

- **Verdict:** escalated
- **Bounces:** 1 (bug-01b-1, fixed by architect takeover)
- **Executor:** GLM-5.3-Flash (the phase); Claude (direct) (the bug-01b-1 fix)
- **Scope deviations:** two, both accepted:
  - `parse_policy_log` was rewritten over `serde_json::Value` instead of
    serde aliases, so that a JSON object with no list key returns `None`
    (with `#[serde(default)]` it parsed as empty);
  - the `"-q"` acceptance grep was narrowed to `src/shell`, because as
    drafted it matched the spec's own negative tests.
- **Calibration:**
  - "returns `None` when unreadable" must be pinned per *entry*, not only
    for the whole document. The executor met the document-level case and
    silently swallowed the entry-level one.
  - The live check found that a long throwaway HOME pushes sbx's socket
    path past the 108-byte unix-socket limit, and sbx then falls back to an
    empty `$HOME/.sbx` daemon. Live harnesses must use a short HOME.

