# Phase 04c — cloud-sweep: the daemon's own cloud sandboxes, in a ledger, swept at startup and shown in status

**Milestone:** M45 — sbx support
**Status:** todo
**Drafted:** 2026-12-04
**Depends on:** phase 04b (done)
**Estimated diff:** about +450 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

After 04b, a ghost or scheduled script can run in a `de-cloud-*` cloud
sandbox. Two things can leave one behind:
- A daemon that dies mid-run leaves the sandbox. Its ttl bounds that.
- Its scoped secrets outlive it. Nothing bounds that:
  `sbx --cloud rm` never removes them, and neither does the ttl delete.

This phase cleans both up at startup, and shows the daemon's cloud
sandboxes in `sandbox status`.

**The key constraint.** Local sandboxes belong to this machine. Cloud
sandboxes belong to the **Docker account**, so a daemon on another
machine, signed in to the same account, mints `de-cloud-*` names too. A
sweep that removed every `de-cloud-*` name no live shell owns would
destroy the other daemon's running sandboxes. So each daemon records the
cloud names it mints in a **ledger** file. Its sweep and its status touch
only ledger names.

## Facts (do not re-derive)

1. **Cloud listing.** `sbx --cloud ls --json` is a bare array, and a row
   has `name`, `id` and `status` (`cloud-ls-one.json`). It works with the
   local sbx daemon stopped. `sbx::cloud_ls_args()` builds it.
2. **Cloud secrets.** `sbx --cloud secret ls --json` lists every scope
   (`sbx::cloud_secret_ls_all_args()`). The cloud shape is
   `cloud-secret-ls-sandbox.json`, and `parse_secret_ls` reads it.
   `remove_scoped_secrets(run, name)` removes one scope's secrets by
   name, and works for a `de-cloud-*` name.
3. **A cloud `rm` of a missing sandbox** says `not found` (exit 1), and
   `teardown_sandbox` reads that as `Removed`. Since 04b,
   `teardown_sandbox` removes a cloud name's scoped secrets after the rm.
4. **Where things are today.**
   - `sbx_lifecycle.rs`: `sweep_daemon_sandboxes` (the local listing,
     teardowns, then `sweep_orphaned_secret_scopes`), `SweepReport`,
     `collect_sbx_status`, `cloud_preflight` and `teardown_sandbox`.
     Its cloud tests live in `sbx_lifecycle_cloud_tests.rs`.
   - `ghost_sandbox.rs`: `ensure_sandbox` (the cloud name, then
     preflight, the secret set, create and the created set) and
     `forget_and_teardown`. Its cloud tests live in
     `ghost_sandbox_cloud_tests.rs`.
   - `src/daemon/startup.rs`: the startup task runs
     `startup_preflight_warning`, then `sweep_daemon_sandboxes`. It
     journals `sbx_startup_preflight` and `sbx_startup_sweep`.
   - `ContainerStatusReport` (`src/ipc_types.rs`) is rendered by
     `sandbox_section` in `src/cli/status.rs`. It already carries
     `#[serde(default)] secrets`. A new field must also be
     `#[serde(default)]`, and then needs no protocol bump.
   - Paths come from `src/config/load.rs`. `var_run_dir()` is
     `~/.daemoneye/var/run/`.

## Required behaviour

1. **The ledger** (a new child module, `sbx_cloud_ledger.rs` under
   `src/daemon/executor/`):
   - The file is `var_run_dir()/sbx-cloud-sandboxes`, one name per line.
   - `record(name)` adds a name. `forget(name)` removes it. `names()`
     answers the recorded names.
   - Writes are atomic: write a temp file in the same directory, then
     rename it.
   - A missing file is an empty ledger. A line that is not a
     `de-cloud-*` name is ignored on read, and dropped on the next write.
   - Recording a name twice keeps one line.
   - An I/O error is logged with `log::warn!` and never fails the
     caller.
   - Serialise access, so that two records do not lose one another.
2. **Recording.** `ensure_sandbox` records a cloud name **before** the
   first sbx call that can create state for it: the secret set, or the
   create. It does so after preflight succeeds.
   - A create that then fails leaves the name in the ledger. The
     failed-create cleanup already removed the secrets, and the sweep
     forgets it.
   - A local name is never recorded.
3. **Forgetting.** `forget_and_teardown` forgets a cloud name when the
   teardown returns `Removed`. Any other outcome keeps it, for the sweep.
4. **The cloud sweep** (`sweep_cloud_sandboxes(run, live) ->
   SweepReport`, in `sbx_lifecycle.rs`):
   - The targets are the ledger names not in `live`. With **no
     targets, it makes no sbx call at all**.
   - Otherwise:
     1. Run `cloud_ls_args()`. A failed or unreadable listing sets
        `list_error`, touches nothing, and keeps the ledger.
     2. A target in the listing is torn down with `teardown_sandbox`,
        which also removes its secrets. `Removed` forgets it.
     3. A target missing from the listing (ttl-deleted, or never
        created) has its secrets removed with `remove_scoped_secrets`.
        `Ok` forgets it and adds it to `secret_scopes_removed`.
   - A `de-cloud-*` name that is not in the ledger is **never** touched,
     whatever the listing shows: no rm, no stop, no secret call.
5. **The local sweep never touches a cloud name.**
   `sweep_daemon_sandboxes` and `sweep_orphaned_secret_scopes` skip
   `de-cloud-*` names, as a guard: the local listings should never show
   one.
6. **Startup.** After the local preflight and sweep, the same task runs
   the cloud sweep when the ledger is non-empty. It runs whatever the
   local preflight said: cloud does not need the local daemon.
   - It runs `cloud_preflight` first. A failure is journaled and skips
     the cloud sweep.
   - It journals `sbx_cloud_sweep` with the report's fields.
   - With an empty ledger, there is no cloud call and no
     `sbx_cloud_sweep` record.
7. **Status.**
   - `ContainerStatusReport` gains `#[serde(default)] cloud_detail:
     Option<String>`.
   - `collect_sbx_status` fills it only when the ledger is non-empty, or
     a profile in the config has `location = "cloud"`. Otherwise it is
     `None`, and there is no cloud call.
   - When it is filled:
     - `cloud_preflight` runs, then `cloud_ls_args()`. The rows whose
       name is in the ledger are appended to `containers`, as
       `sandbox_rows` builds a ghost row, with the session taken from
       the `de-cloud-` name.
     - The ledger scopes from `cloud_secret_ls_all_args()` are appended
       to `secrets`.
     - `cloud_detail` is `Some("sbx cloud ok")`, or
       `Some(<the describe_unavailable reason>)` on a failure.
   - The cloud part runs whether or not the local preflight passed. The
     local rows and fields keep their current values.
   - `sandbox_section` adds a `cloud` line when `cloud_detail` is
     `Some`.
8. **Docs.**
   - CLAUDE.md: add the ledger to the `## Sandbox` cloud bullet, the
     startup-sweep bullet and the key-files row for `sbx_lifecycle.rs`.
     Add a key-files row for `sbx_cloud_ledger.rs`.
   - If a path-audit or lifecycle gate (`src/config/path_audit.rs`,
     `src/config/lifecycle.rs`) names the new file, register it there as
     the gate's message asks.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/daemon/executor/sbx_cloud_ledger.rs` (new),
  `src/daemon/executor/mod.rs` (the `mod` line)
- `src/daemon/executor/ghost_sandbox.rs`,
  `src/daemon/executor/ghost_sandbox_cloud_tests.rs`
- `src/daemon/executor/sbx_lifecycle.rs`,
  `src/daemon/executor/sbx_lifecycle_cloud_tests.rs`
- `src/daemon/startup.rs`, `src/ipc_types.rs`, `src/cli/status.rs`
- `src/config/path_audit.rs`, `src/config/lifecycle.rs`, only if their
  gate names the new file
- `CLAUDE.md`, this doc, the milestone README (the 04c row)
- Any file that builds a `ContainerStatusReport` literal and stops
  compiling: add `cloud_detail: None` and nothing else.
- **Never add a line to `tests/layering_allowlist.txt` or
  `tests/hygiene_allowlist.txt`.** New tests go in the `*_cloud_tests.rs`
  files, or in the new module's own tests.

**How to work.**
- **Edit 1, by turn 5:** create `sbx_cloud_ledger.rs` with
  `record` / `forget` / `names`, and its `mod` line. Run `cargo build`
  once.
- **Edit order after that:**
  1. the ledger's tests;
  2. recording and forgetting (items 2–3), with tests;
  3. the cloud sweep and the local guard (items 4–5), with tests;
  4. startup (item 6);
  5. status (item 7), with tests;
  6. the docs.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.**
  - **Every test that reaches the ledger** (directly, or through
    `ensure_sandbox`, `forget_and_teardown`, `teardown_ghost_sandbox`,
    the sweeps or `collect_sbx_status`) holds `crate::test_home()` for
    its whole body. Otherwise it writes the real
    `~/.daemoneye/var/run/`.
  - `test_home()` is not reentrant: take it once per test.
  - Use the fake runner from `ghost_sandbox::test_support`, and the
    fixtures through `include_str!`.
  - Never run sbx.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `cloud_ledger_records_forgets_and_ignores_strangers`: a round trip.
    The file is absent before the first record. A non-`de-cloud-*` line
    is ignored. A duplicate record keeps one line.
  - `cloud_ensure_records_the_name_even_when_create_fails`
  - `local_ensure_records_nothing`
  - `cloud_teardown_forgets_only_when_removed`
  - `cloud_sweep_touches_only_ledger_names`: the listing has a ledger
    name, a ledger name in `live`, and a foreign `de-cloud-*` name.
    Only the first is removed, and the other two get no argv at all.
  - `cloud_sweep_cleans_the_secrets_of_a_ttl_deleted_sandbox`
  - `cloud_sweep_with_an_empty_ledger_makes_no_sbx_call`
  - `cloud_sweep_keeps_the_ledger_when_the_listing_fails`
  - `local_sweep_never_touches_a_cloud_name`
  - `status_lists_the_ledgers_cloud_sandboxes_and_secrets`
  - `status_makes_no_cloud_call_without_cloud`
  - `sandbox_section_shows_the_cloud_detail` (in `src/cli/status.rs`'s
    tests)
- [ ] Mutation: make the cloud sweep target every `de-cloud-*` name in
      the listing, not just the ledger names.
      `cloud_sweep_touches_only_ledger_names` goes red. Paste it, then
      restore.
- [ ] `git diff --stat -- tests/layering_allowlist.txt tests/hygiene_allowlist.txt`
      prints nothing.
- [ ] After `cargo test`, `ls ~/.daemoneye/var/run/sbx-cloud-sandboxes`
      reports `No such file or directory`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**

## Test plan

Unit tests against the fake runner and the fixtures, as named above. The
architect runs the live local contract at review. The live cloud
contract is phase 04d.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the named
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- A new runtime file, `~/.daemoneye/var/run/sbx-cloud-sandboxes`.
- A new `#[serde(default)]` field, `ContainerStatusReport.cloud_detail`
  (no protocol bump).

## Out of scope (phase 04d)

- The live cloud contract (`DAEMONEYE_SBX_CLOUD_LIVE`): a real cloud
  ghost sandbox through `ensure_sandbox`, staging, egress, teardown and
  the sweep.
- Cloud sandboxes another daemon minted: they are never touched.

## Update Log
