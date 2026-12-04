# Phase 04d — cloud-live: the live cloud contract

**Milestone:** M45 — sbx support
**Status:** in-progress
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
