# Phase 03b — secret-status: secrets in `sandbox status` and doctor, the orphan sweep, the live contract

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-04
**Depends on:** phase 03a (done)
**Estimated diff:** about +450 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Phase 03a sets a profile's secrets before create and cleans up after a
failure. This phase lets the operator **see** them, and removes what a
crash leaves behind (Decision 4):
- **`sandbox status`** lists secret names and scopes: the daemon's
  sandboxes' scoped secrets and the global ones. It never lists a value.
- **`doctor`** gains a `secrets` row. It warns about global secrets,
  because every sandbox, ghosts included, gets them through the proxy. It
  also warns about a profile's `from_env` variable that is unset, and
  about a malformed secret.
- **The startup sweep** also removes secrets scoped to a `de-*` name that
  has no sandbox, which is what a daemon that died between the set and
  the create leaves.
- **The live contract** (`tests/sbx_live.rs`) checks the real path: a
  secret set before create reaches the sandbox only as its placeholder,
  and `sbx rm` takes it away.

## Facts (measured on sbx v0.55.0, do not re-derive)

1. **03a's API** (`src/daemon/executor/sbx_secrets.rs`, `src/shell/sbx_secret.rs`):
   - `apply_secrets(run, stdin_runner, sandbox, secrets, env_lookup)`;
   - `remove_scoped_secrets(run, sandbox) -> Result<usize, String>`,
     which never removes a `global` entry;
   - `sbx::secret_ls_args(sandbox)`, and
     `sbx::parse_secret_ls(stdout) -> Option<Vec<StoredSecret>>`.
     `StoredSecret` is `{ scope, kind }`, with `StoredKind::Service { name }`
     or `Custom { env, targets, placeholder }`. It has no value field.
   - `crate::shell::real_stdin_runner`.
   - `sbx_secrets` is a private module today (`mod sbx_secrets;` in
     `src/daemon/executor/mod.rs`). `tests/sbx_live.rs` is an integration
     test, so it needs `pub mod`.
2. **Listing every scope.** `sbx secret ls --json` with no scope flag
   lists every scope; `-g` lists only global. A global entry's `scope` is
   `"global"` (`tests/fixtures/sbx/v0.55.0/secret-ls-global.json`). The
   listing's `secret` field leaks a custom value's first six characters,
   so never print sbx's stdout from a secret call.
3. **What a sandbox sees.** A custom secret set before create shows up
   in the sandbox as `VAR=<placeholder>`, and the value is in no
   variable. `sbx rm -f <sandbox>` removes that sandbox's scoped secrets.
   A custom value must be at least 8 characters.
4. **Status plumbing.**
   - `sbx_lifecycle::collect_sbx_status(run, cfg)` builds
     `crate::ipc::ContainerStatusReport` (`src/ipc_types.rs`).
   - `cli/status.rs::sandbox_section` renders it, for both `status` and
     `sandbox status`.
   - A new report field needs `#[serde(default)]`, so an old client still
     reads a new daemon. Under CLAUDE.md § "Important Invariants", that is
     no `PROTOCOL_VERSION` bump.
   - `ipc` is a lower layer than `shell` (`tests/layering.rs`), so the
     wire type is its own struct in `ipc_types.rs`, not `StoredSecret`.
5. **Doctor** (`src/cli/doctor.rs`):
   - `DoctorInputs` is gathered once by `gather()`, and each row is a pure
     `fn …_check(&DoctorInputs) -> Check`.
   - `kits_check` is the closest analogue: OK when the sandbox is
     disabled, and it runs sbx only when preflight is OK.
   - The `mcp` row's unset-env warning says doctor's environment may
     differ from the daemon's. Use the same wording for `from_env`.
6. **The sweep.**
   - `sbx_lifecycle::sweep_daemon_sandboxes(run, live) -> SweepReport`
     lists sandboxes and tears down every `de-*` sandbox `live` does not
     own (`sbx::stale_daemon_sandboxes`, `sbx::is_daemon_sandbox`).
   - `src/daemon/startup.rs` logs the report as `sbx_startup_sweep`.
   - An orphaned secret scope is a `de-*` scope whose name is neither a
     sandbox in that listing nor in `live`. A swept sandbox's secrets
     went with its `sbx rm`. A stopped-only sandbox still exists, and so
     do its secrets.
7. **The live test** (`tests/sbx_live.rs`, `#[ignore]` +
   `DAEMONEYE_SBX_LIVE=1`):
   - it uses `live_runner(&sbx)` (a 300 s bound), a `SandboxGuard` that
     removes `de-ghost-live-*` sandboxes on drop, and `DaemonRestore`;
   - **the executor does not run it.** The sbx daemon is stopped and must
     stay stopped. The architect runs it at review. It must compile:
     clippy `--all-targets` builds it.

## Required behaviour

1. **Wire type** (`src/ipc_types.rs`): `SecretInfo { scope: String,
   kind: String /* "service" | "custom" */, name: String, targets:
   Vec<String> }`. For a custom secret, `name` is its env var. It has no
   value field. `ContainerStatusReport` gains
   `#[serde(default)] pub secrets: Vec<SecretInfo>`.
2. **Status** (`collect_sbx_status`):
   - After the sandbox listing, run `sbx secret ls --json` (every scope;
     add an argv builder for it in `sbx_secret.rs`).
   - Keep the entries whose scope is `"global"` or a daemon sandbox name
     (`is_daemon_sandbox`), in listed order. Any other scope is not the
     daemon's to show.
   - A failed or unreadable listing gives an empty `secrets` and one
     `log::warn!` that does not echo stdout.
   - `sandbox_section` prints `secrets <n>`, then one line per secret:
     `<scope> <kind> <name>`, plus the targets for a custom secret.
3. **Doctor `secrets` row** (after `kits`). `DoctorInputs` gains what the
   row needs:
   - the global secrets, listed with `sbx secret ls -g --json` when
     preflight is OK;
   - every profile secret's `check()` result;
   - every `from_env` variable unset or empty in doctor's environment.

   The row is:
   - **OK** `sandbox disabled`, when the sandbox is disabled;
   - **WARN** `not checked: …`, when the sandbox is unavailable or the
     listing is unreadable;
   - **WARN**, naming every problem, when there are global secrets
     (`N global secret(s) every sandbox, ghosts included, gets through
     the proxy: <names>`), a failed `check`, or an unset `from_env` var
     (`… is not set in doctor's environment (the daemon's may differ)`);
   - **OK** `<n> declared, no global secrets` otherwise.

   It never FAILs, and it never prints a value.
4. **Orphan sweep** (`sweep_daemon_sandboxes`):
   - After the teardowns, list every secret scope. For each orphaned
     `de-*` scope (Fact 6), call `remove_scoped_secrets`.
   - `SweepReport` gains `secret_scopes_removed: Vec<String>`. The
     startup event carries it.
   - A failed or unreadable secret listing leaves the sandbox sweep's
     result untouched and is logged once.
   - It never touches `global` or a non-`de-*` scope.
5. **Live contract** (`tests/sbx_live.rs`), a new section after the
   existing create/exec checks. It uses its own `de-ghost-live-secret`
   sandbox and its own `SandboxGuard`:
   - `apply_secrets` with `real_stdin_runner` (or a stdin twin of
     `live_runner`), using one custom secret: `host = ["api.example.com"]`,
     `env = "DE_LIVE_KEY"`, `from_env` read through an `env_lookup`
     closure that answers `"dummy-live-secret-value"`. No real env var.
   - Create the sandbox, then `exec … sh -c 'printenv DE_LIVE_KEY'`. The
     output starts with `sbx-cs-` and is not the value. `exec … env`
     does not contain the value.
   - `sbx rm -f` the sandbox. Then `secret ls --sandbox <name> --json`
     parses to an empty list.
   - The failed-create path: `apply_secrets` on a second name that is
     never created, then `remove_scoped_secrets`. The scope lists empty.
   - Make `sbx_secrets` `pub mod` for this.
6. **Docs.** CLAUDE.md: the doctor key-files row names the `secrets`
   row; the Sandbox section's Secrets bullet names the status listing
   and the orphan sweep.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ipc_types.rs`, `src/shell/sbx_secret.rs`,
  `src/daemon/executor/sbx_lifecycle.rs`,
  `src/daemon/executor/sbx_secrets.rs`, `src/daemon/executor/mod.rs`
  (the `pub mod` line only), `src/daemon/startup.rs` (the sweep event
  only)
- `src/cli/status.rs`, `src/cli/doctor.rs`
- `tests/sbx_live.rs`
- `CLAUDE.md`, this doc, the milestone README (the 03b row)
- Any other file that builds a `ContainerStatusReport` or a
  `SweepReport` literal and stops compiling: add the new field there and
  nothing else. List those files in the Update Log.

**How to work.**
- **Edit 1, by turn 5:** add `SecretInfo` and the `secrets` field to
  `src/ipc_types.rs`, then run `cargo build` once and fix every literal
  it names.
- **Edit order after that:**
  1. the every-scope argv builder;
  2. `collect_sbx_status` and `sandbox_section`, with their tests;
  3. the orphan sweep and its tests;
  4. the doctor row and its tests;
  5. the live section;
  6. CLAUDE.md.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.**
  - Use fake runners whose canned `secret ls` answers are the fixture
    JSON (`include_str!`), or JSON built from it.
  - Doctor tests build `DoctorInputs` directly.
  - Never run sbx, and never start the sbx daemon.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `sbx_lifecycle.rs`:
    - `collect_sbx_status_lists_daemon_and_global_secrets`: a listing
      mixing a `de-ghost-*` scope, a `global` entry and a foreign scope
      (`my-sandbox`). The report holds the first two, not the foreign
      one.
    - `collect_sbx_status_survives_an_unreadable_secret_listing`
    - `sweep_removes_orphaned_secret_scopes`: a listing with a live
      `de-ghost-a` sandbox and secret scopes `de-ghost-a`,
      `de-ghost-gone`, `global` and `my-sandbox`. Only `de-ghost-gone` is
      removed.
    - `sweep_keeps_its_result_when_the_secret_listing_fails`
  - `status.rs`:
    - `sandbox_section_lists_secrets_without_values`: the rendered text
      names the scope, kind and name. Built from a report whose custom
      secret came from the fixture, it contains no `dummy-`.
  - `doctor.rs`:
    - `secrets_check_ok_when_sandbox_disabled`
    - `secrets_check_warns_on_global_secrets`
    - `secrets_check_warns_on_an_unset_from_env`
    - `secrets_check_warns_on_a_malformed_secret`
    - `secrets_check_ok_with_declared_secrets_and_no_global`
    - `secrets_check_warns_when_not_checked`
  - `ipc` round-trip: a `ContainerStatusReport` JSON **without**
    `secrets` still deserializes, giving an empty `secrets`. Put the test
    next to the existing ipc tests.
- [ ] `cargo test --test sbx_live --no-run` compiles. Paste the last line.
- [ ] Mutation: make the orphan sweep skip its `is_daemon_sandbox` filter.
      `sweep_removes_orphaned_secret_scopes` goes red. Paste it, then
      restore.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the named
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- A `#[serde(default)]` field on `ContainerStatusReport` (no protocol
  bump, per CLAUDE.md § "Important Invariants").

## Out of scope

- Cloud secrets (`--cloud`): phase 04.
- A create in flight during the startup sweep. Its secrets could be
  swept before its sandbox is listed. The startup sweep runs once, before
  most work starts. Phase 06's live close watches for this.
- Running the live contract: the architect runs it at review.

## Update Log

### Update — 2026-12-04 06:20 (started)

Work has begun. Status flipped to `in-progress`.

**Task breakdown:**
1. Wire type: `SecretInfo` in `src/ipc_types.rs` + `#[serde(default)] secrets: Vec<SecretInfo>` on `ContainerStatusReport`; fix every literal that stops compiling.
2. `sbx_secret.rs`: the every-scope argv builder (`secret_ls_args` twin without `--sandbox`).
3. `collect_sbx_status` collects secrets; `sandbox_section` renders them — with their named tests.
4. Orphan sweep in `sweep_daemon_sandboxes` + `SweepReport.secret_scopes_removed`, startup event carries it — with tests.
5. Doctor `secrets` row (`DoctorInputs` gains global secrets, `check()` results, unset `from_env` vars) — with tests.
6. Live section in `tests/sbx_live.rs`; `pub mod sbx_secrets`.
7. ipc round-trip test for a report without `secrets`.
8. CLAUDE.md docs; mutation check; the four gates; evidence entry.

### Update — 2026-12-04 (executor hard_fail; architect takeover)

The run (`2e5337ed-a391-43ca-8d9f-74e8078b7561`) ended `hard_fail` at turn
369 on `VerifierFailurePersistent`: an edit to `src/cli/doctor.rs` left a
`hosts_check` stub with an unmatched `)`, and six fixes did not close it.
The rest of the phase was written. The architect took it over from the
working tree.

**Fixes:**
- `doctor.rs`: removed the broken `hosts_check` stub and restored the
  `host_count == 0` early return the edit had cut; removed a duplicated
  `is_absolute` block in `login_shell_executable`; removed a second copy of
  the six `secrets_check_*` tests (they live in `doctor_secrets.rs`); wired
  `doctor_secrets.rs` in (`#[path]` child of `doctor`, as `ipc_types.rs`);
  dropped an unused test import.
- `tests/sbx_live.rs`: the secret section set its secrets on
  `de-ghost-live-secret-<pid>` but created the sandbox from the main
  section's `id`, so the created sandbox (a second create of an existing
  name) never carried them. It now uses its own id, scopes the secrets to
  `sbx::sandbox_name(Ghost, secret_id)`, and asserts the created name is
  that scope.

**Evidence (architect runs):**

```
$ cargo fmt --all -- --check        → exit 0
$ cargo build                        → Finished `dev` profile
$ cargo clippy --all-targets --all-features -- -D warnings → clean
$ cargo test 2>&1 | grep -E '^test result:|^failures:|panicked'
test result: ok. 3467 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.07s
(every other binary: ok, 0 failed)
$ cargo test --test sbx_live --no-run
  Executable tests/sbx_live.rs (target/debug/deps/sbx_live-105596a27d3aac73)
```

Mutation — the orphan sweep without its `is_daemon_sandbox` filter:

```
thread '…sbx_lifecycle::tests::sweep_removes_orphaned_secret_scopes' panicked at src/daemon/executor/sbx_lifecycle.rs:1312:9:
a foreign scope must never be touched, whatever the sweep's filter does: [… ["secret", "ls", "--sandbox", "my-sandbox", "--json"]]
test result: FAILED. 0 passed; 1 failed
```

Restored: `test result: ok. 1 passed`.

Live contract (sbx v0.55.0, `sbx daemon start --detach`, then stopped):

```
$ DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture
sbx version: v0.55.0
test sbx_contract_holds_on_the_installed_sbx ... ok
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 23.98s
```

Afterwards `sbx ls --json` is `[]`, `sbx secret ls --json` lists no
secret in any scope, and the sbx daemon is `stopped`, as found. The real
`~/.daemoneye/kits` is still absent after `cargo test`.
