# Phase 01b — sbx-cli-drift: create, ls, policy log and sign-in on sbx v0.54.1

**Milestone:** M45 — sbx support
**Status:** in-progress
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
- [ ] `grep -rn '"-q"' src/shell src/daemon/executor` prints nothing.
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
