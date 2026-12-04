# Phase 04d — cloud-live: the live cloud contract

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-04
**Depends on:** phase 04c (done)
**Estimated diff:** about +350 lines
**Tags:** language=rust, kind=test, size=s

## Goal

Phases 04a–04c built the cloud path against captured fixtures. This
phase adds the **live cloud contract**: one opt-in integration test that
drives DaemonEye's own cloud calls through the installed `sbx` against
the real Docker cloud. It is the cloud counterpart of
`tests/sbx_live.rs`.

It must **never** run in plain `cargo test` or CI. It costs money, so it
must leave nothing billing, even when it panics.

## Facts (do not re-derive)

1. **The local contract** is `tests/sbx_live.rs`: one `#[tokio::test]
   #[ignore]` test, gated on `DAEMONEYE_SBX_LIVE=1`. Reuse its patterns:
   - `live_runner`, a 300 s-bounded runner. The production runner bounds
     every call at 10 s, and a cloud create takes longer.
   - The armed `Drop` guard that removes a sandbox on panic.
   - `DaemonRestore`.
2. **The public API the test drives:**
   - `daemoneye::daemon::executor::ghost_sandbox::{SandboxState,
     ensure_sandbox, forget_and_teardown, stage_script}`.
     `SandboxState::default()` is public.
   - `daemoneye::daemon::executor::sbx_lifecycle::{cloud_preflight,
     read_egress, sweep_cloud_sandboxes, Teardown}`.
   - `daemoneye::daemon::executor::sbx_cloud_ledger::names`.
   - `daemoneye::shell::sbx` holds the argv builders (`cloud_ls_args`,
     `cloud_secret_ls_all_args`, `exec_args`, `rm_args`, the secret
     `rm` builder) and the parsers (`parse_ls_json`, `parse_secret_ls`).
3. **`ensure_sandbox` with a cloud profile** names the sandbox
   `de-cloud-<id>`. Its id is the `id` you pass, so pass an id starting
   `live-`.
   - Its preflight is `sbx version` plus `sbx --cloud ls --json`. It
     needs **no local sbx daemon**, and never starts one.
   - It reads a `from_env` secret's value from the process environment,
     and sets it on stdin.
   - It records the name in the ledger at
     `$HOME/.daemoneye/var/run/sbx-cloud-sandboxes`.
4. **HOME.** The ledger, the kits dir and the config all come from
   `$HOME`. Before anything else, the test sets `HOME` to a fresh temp
   dir and calls `daemoneye::config::Config::ensure_dirs()`. It is the
   only test in its binary, so setting the variable is safe there.
5. **Cloud facts** (measured, `tests/fixtures/sbx/v0.55.0/README.md`):
   - `sbx --cloud rm` leaves the sandbox's scoped secrets behind.
   - `cp` drops the file mode. `stage_script` chmods after the copy.
   - `exec` runs as user `agent`.
   - The cloud policy log names a sandbox by its `sbx_…` id.
     `read_egress` looks the id up.
6. **The `secret` field.** `sbx secret ls --json`'s `secret` field
   leaks a prefix of the value. Never print it, never assert on it, and
   never print a whole `secret ls` stdout. Parse it with
   `parse_secret_ls`, which has no value field.

## Required behaviour

A new file, `tests/sbx_cloud_live.rs`, holds one test,
`sbx_cloud_contract_holds`, with `#[tokio::test] #[ignore]`.

1. **Opt-in.** Unless `DAEMONEYE_SBX_CLOUD_LIVE=1`, it prints a skip
   line and returns.
2. **Setup.**
   - Set a temp `HOME` (Fact 4).
   - Set a dummy secret value in a test-only env var, never a real
     token.
   - Capture the local daemon's state, as `DaemonRestore` does.
3. **Guard.** Every cloud name the test creates is held by an armed
   `Drop` guard, created **before** the call that creates the sandbox.
   On drop it runs `sbx --cloud rm -f <name>`, then removes the
   sandbox's scoped secrets by name (`--cloud secret ls --json`, then
   the cloud secret `rm` argv for each). It asserts that the name starts
   `de-cloud-live-`, and touches nothing else.
4. **Preflight.** `cloud_preflight` is `Ok`.
5. **Create.** Call `ensure_sandbox` with the live runner and a cloud
   profile:
   - `location = "cloud"`, `ttl = "10m"`, `cloud_size = "micro"`;
   - `network = "proxy"`, `proxy_allow = ["example.com"]`;
   - one `from_env` secret on the dummy env var (a `service` or a
     custom secret, as the 03a/04b fixtures show).

   Check:
   - it answers `de-cloud-live-<…>`, and `sbx_cloud_ledger::names()`
     holds it;
   - the cloud listing shows it;
   - the cloud secret listing holds an entry scoped to it.
6. **Run.** `stage_script` stages a script that exits 7. Running it with
   `exec_args` gives exit code 7.
7. **Egress.** From the sandbox, fetch `https://example.com` (allowed).
   Then `read_egress` answers `Some`.
8. **Teardown.** `forget_and_teardown` answers `Removed`. Afterwards:
   - the cloud listing no longer shows the name;
   - the cloud secret listing holds no entry scoped to it;
   - the ledger no longer holds it.
9. **Sweep.** Create a second sandbox the same way (its own id and
   guard) and leave it up. Then `sweep_cloud_sandboxes(&runner, &[])`
   lists it in `removed`. Afterwards the listing, the secret scopes and
   the ledger hold nothing of it.
10. **End.** No `de-cloud-live-*` sandbox and no `de-cloud-live-*`
    secret scope remain. The guards are disarmed only after their own
    check passed. If the local daemon was stopped at the start, it is
    still stopped: the test never starts it.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `tests/sbx_cloud_live.rs` (new)
- `CLAUDE.md`: in `## Build & Test`, the live cloud contract command
  next to the local one. Say that it bills and uses a temp HOME.
- This doc, and the milestone README (the 04d row).
- **No production change.** If the test cannot be written against the
  public API, stop and say so in the Update Log. Do not widen a
  visibility.
- **Never add a line to `tests/layering_allowlist.txt` or
  `tests/hygiene_allowlist.txt`.**

**How to work.**
- **Edit 1, by turn 5:** create `tests/sbx_cloud_live.rs` with:
  - the opt-in check;
  - the temp HOME;
  - the runner, copied from `tests/sbx_live.rs`;
  - the guard.

  Then run `cargo build --tests` once.
- Then add the steps, in the order of Required behaviour.
- Make a file edit at least every 8 turns. Do not re-read files you have
  already edited.
- **Never run sbx, and never set `DAEMONEYE_SBX_CLOUD_LIVE`.** The
  architect runs the live test at review.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `cargo test --test sbx_cloud_live` reports
      `0 passed; 0 failed; 1 ignored`.
- [ ] `grep -c 'DAEMONEYE_SBX_CLOUD_LIVE' tests/sbx_cloud_live.rs CLAUDE.md`
      shows at least 1 for each file.
- [ ] `grep -n '"secret"\]\|\.secret\b' tests/sbx_cloud_live.rs` prints
      nothing: the test never reads the `secret` field.
- [ ] `git diff --stat -- src/` prints nothing.
- [ ] `git diff --stat -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**
- [ ] (Architect, at review) Run
      `DAEMONEYE_SBX_CLOUD_LIVE=1 cargo test --test sbx_cloud_live -- --ignored --nocapture`
      with the local sbx daemon stopped. It passes. Afterwards:
      - `sbx --cloud ls --json` shows no `de-cloud-live-*`;
      - there is no `de-cloud-live-*` secret scope;
      - the local daemon is still stopped.

## Test plan

The test is the deliverable. Plain `cargo test` must report it ignored.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test sbx_cloud_live` reports the one ignored test.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- A new integration test binary, `tests/sbx_cloud_live.rs`, opt-in and
  ignored.
- The architect's live run creates two `micro` cloud sandboxes, each
  with a 10-minute ttl.

## Out of scope

- Any production change. A live finding becomes a fix phase.
- Chat sandboxes in cloud (refused by design), and kits beyond what
  `ensure_sandbox` adds by default.

## Update Log

### Update — 2026-12-04 12:07 (started)

Work has begun on the live cloud contract test.

Task breakdown:

1. Break down — this entry; the numbered task list.
2. Implement — create `tests/sbx_cloud_live.rs` in the "How to work" order:
   first the opt-in check, the temp `HOME`, the 300 s runner and the
   armed cloud guard (Edit 1, then `cargo build --tests` once); then the
   steps of Required behaviour in order (setup, guard, preflight, create,
   run, egress, teardown, sweep, end-checks).
3. Meet the acceptance criteria — each command once, on the final tree,
   including the four gates.
4. Capture the evidence — an `(evidence)` Update Log entry with the
   captured gate output.

### Update — 2026-12-04 12:30 (evidence)

All four gates, run once each on the final tree, output captured as-is.

`cargo fmt --all -- --check` — no output (exit 0).

`cargo build`:

```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
```

`cargo clippy --all-targets --all-features -- -D warnings`:

```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.38s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3510 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.36s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.61s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.47s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.00s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(The `0 passed; 0 failed; 1 ignored` line twice is `tests/sbx_cloud_live.rs`
and `tests/sbx_live.rs`: each holds one ignored live-contract test.)

Acceptance criteria, checked on the final tree:

- `cargo test --test sbx_cloud_live` →
  `test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out`
- `grep -c 'DAEMONEYE_SBX_CLOUD_LIVE' tests/sbx_cloud_live.rs CLAUDE.md` →
  `tests/sbx_cloud_live.rs:3`, `CLAUDE.md:1`
- `grep -n '"secret"\]\|\.secret\b' tests/sbx_cloud_live.rs` → no output
  (exit 1: the test never reads the `secret` field)
- `git diff --stat -- src/` → no output
- `git diff --stat -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt`
  → no output

### Update — 2026-12-04 12:33 (complete, server-authored)

**Summary:** Built `tests/sbx_cloud_live.rs` (453 lines), the live cloud contract: one `#[tokio::test] #[ignore]` test, `sbx_cloud_contract_holds`, gated on `DAEMONEYE_SBX_CLOUD_LIVE=1`. It sets a temp `HOME` + `Config::ensure_dirs()`, sets a dummy test-only secret env var, captures a `DaemonRestore`, and drives the public cloud API through a 300 s-bounded runner: `cloud_preflight` → `ensure_sandbox` with a `cloud` profile (`micro`/`10m`/proxy-allow `example.com`, one `from_env` custom secret) → ledger + listing + secret-scope checks → `stage_script` of an exit-7 script → allowed-host curl + `read_egress` retrying up to 30 s → `forget_and_teardown` → a second sandbox swept by `sweep_cloud_sandboxes(&runner, &[])` → final no-`de-cloud-live-*`-anything check. Every name is held by a `CloudGuard` created before the create, which on drop runs `sbx --cloud rm -f` and then removes the scoped secrets by name via `cloud_secret_ls_all_args` / `secret_rm_args` (cloud `rm` leaves them behind). The test never reads, prints, or asserts on the `secret` field. CLAUDE.md got the billing/temp-HOME cloud contract line next to the local one; the phase doc and README row carry the bookkeeping. No production change.

**Notes for review:**
- All four gates pass (captured verbatim in the `(evidence)` Update Log entry): fmt clean, build clean, clippy `-D warnings` clean, `cargo test` green (3510 lib + all integration binaries, no failures). `cargo test --test sbx_cloud_live` reports `0 passed; 0 failed; 1 ignored`.
- Acceptance greps verified: `DAEMONEYE_SBX_CLOUD_LIVE` appears 3× in the test and 1× in CLAUDE.md; the `"secret"]`/`.secret` grep prints nothing; `git diff --stat -- src/` and both allowlist diffs print nothing.
- I did **not** run the live test (per spec — never run sbx, never set the env var); the architect's run at review is the E2E verification. Static verification only: the test compiles, is ignored in plain `cargo test`, and the hygiene/layering gates pass with the new file.
- Adaptations within spec: the guard removes scoped secrets via the public `sbx::secret_rm_args` argv builder rather than re-deriving rm argv; egress step 7 waits for a non-empty `allowed` list (retry to 30 s) because the policy log lags, matching the local contract's retry pattern; both sandboxes use ids derived from the pid, so a rerun in the same pid would collide only if a prior run leaked (guards prevent that).
- One deviation worth flagging: `stage_script` + run reuses a temp dir under `/tmp/de-cloud-live-<pid>` (same pattern as `tests/sbx_live.rs`) rather than a `tempfile::TempDir`, so the staged host script outlives no scope the test holds — harmless, but noted.
- The `(complete)` entry and status flip to `review` are left to the server, per the contract.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.14s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
t_fns ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.99s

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

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-dc490892eb92d5f9)
kill: (1234469): No such process
kill: (-1235149): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-96d707f5d3f8bb6b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-41ec706d213539e4)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-838f18fcd473bd94)
     Running tests/hygiene.rs (target/debug/deps/hygiene-eca31f1ebff2f6b3)
     Running tests/integration.rs (target/debug/deps/integration-3743a730da989c5b)
     Running tests/isolation.rs (target/debug/deps/isolation-7dfe5c9da22a3412)
     Running tests/layering.rs (target/debug/deps/layering-d721dfcb6f558b3f)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-b38aa839a803faed)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-86db8020daf2b809)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-b8d0911c6e429df6)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-105596a27d3aac73)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-2ba2559a858c818f)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +3 -0
- `docs/dev/milestones/M45-sbx/README.md` — +1 -1
- `docs/dev/milestones/M45-sbx/phase-04d-cloud-live.md` — +71 -1
- `tests/sbx_cloud_live.rs` — +453 -0

**Commit:** baa742e885f49a2927a39059ed424e79631190c2

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Update — 2026-12-04 (review: approved with an architect fix)

**Reviewer:** the architect.

**Independent gates** (re-run on the executor's tree):
- `cargo fmt --all -- --check` exits 0.
- `cargo clippy --all-targets --all-features -- -D warnings` finishes.
- `cargo test`: every binary reports `ok`, and the lib reports `3510
  passed; 0 failed; 10 ignored`.
- `cargo test --test sbx_cloud_live` reports `0 passed; 0 failed; 1
  ignored`.
- `git diff --stat 907a37aa -- src/ tests/layering_allowlist.txt
  tests/hygiene_allowlist.txt` prints nothing.
- The `secret`-field grep prints nothing.

**The live run found two problems with the test. Both are fixed in
`tests/sbx_cloud_live.rs`; there is no production change.**
1. **`cloud_preflight` failed with `NotAuthenticated`, and nothing was
   created.** sbx reads its sign-in from `$HOME` (measured; it ignores
   the XDG variables), and the test had pointed `HOME` at its temp dir.
   - Fix: before the HOME change, the test writes a `sbx` wrapper
     (`HOME='<real>' exec '<real sbx>' "$@"`) into a temp dir, and puts
     that dir first on `PATH`.
   - `which_sbx()` then finds the wrapper. So does every sbx call: the
     test's own, the guards', and the production stdin runner that
     `ensure_sandbox` resolves.
   - It asserts that `which_sbx()` answers the wrapper, and restores
     `PATH` at the end.
2. **The egress assertion went past the spec.** The spec asked for
   `read_egress` to answer `Some`; the test required the allowed
   `example.com` within 30 s. The second live run got `EgressAudit {
   allowed: [], blocked: [] }` and failed.
   - The cloud log lags. A later run listed both allowed and blocked
     entries within 60 s.
   - Fix: the test also fetches `https://example.org`, which the
     profile does not allow. It then polls `read_egress` for up to 60 s,
     and asserts the blocked `example.org`. The allowed entries are
     printed, not asserted.
   - Both measurements are in `tests/fixtures/sbx/v0.55.0/README.md`.

**Live cloud contract** (the local sbx daemon was stopped):
```
running 1 test
sbx cloud version: v0.55.0
denied fetch exit: Some(56)
egress audit: Some(EgressAudit { allowed: [EgressEntry { host: "example.com:443", vm_name: "sbx_001m90h2ccsa37dgg3ehgx2pxj8", count_since: 1 }], blocked: [EgressEntry { host: "example.org:443", vm_name: "sbx_001m90h2ccsa37dgg3ehgx2pxj8", count_since: 1 }] })
test sbx_cloud_contract_holds ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 89.82s
```

**Afterwards:**
- `sbx --cloud ls --json` gives `[]`.
- The cloud secret scopes are `[]`.
- `sbx daemon status` gives `Status: stopped`.
- The two failed runs left nothing behind either; their guards cleaned
  up.

After the run, the egress comment was corrected to the lag finding.
That was a comment-only change; it compiles, and the test is still
ignored in plain `cargo test`.

**Verdict:** approved. Status: done.
