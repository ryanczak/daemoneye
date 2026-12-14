# Phase 04 — profile-mounts: a profile's host mounts, passed as `--mount` at create, and the refused paths

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress (bounced at review: bugs/bug-04-1.md, bugs/bug-04-2.md)
**Drafted:** 2026-12-13
**Depends on:** phase 03
**Estimated diff:** about +350 / −5 lines (about half tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-13 — drafted (todo).
- 2026-12-13 — review → in-progress: bounced on bug-04-1 (`create_sandbox` resolves mounts against `~/.daemoneye`, not `$HOME`) and bug-04-2 (a warning whose text says " mounts" becomes an Error).

## Goal

A fitted sandbox can read host files. It does so through a kit's `host-mount@1` capability, which names only the sandbox path and the mode: "There is no host-path field." sbx binds the host side at create time with `sbx create --mount HOST:SANDBOX_PATH`. From `sbx create --help` on v0.56.0: "Bind a host directory to a kit host-mount@1 path (can be repeated): HOST:SANDBOX_PATH. Can only be used when creating a new sandbox."

So DaemonEye must carry the host path, and it does so in the profile. This phase adds:

```toml
[[sandbox.profile.<name>.mounts]]
host = "/srv/reports"   # absolute, or ~/…
path = "/mnt/reports"   # the sandbox path a kit's host-mount@1 declares
```

It passes each mount as `--mount <canonical host>:<path>` on the local create. It also refuses the paths the PE ruled never mountable (M49 README § Decisions, Mounts):
- `~/.daemoneye`, and its secrets directory inside it;
- `/`;
- `$HOME` itself;
- sbx's own state.

The mode, read-only or read-write, belongs to the kit's `host-mount@1`, not to the profile. Phases 06–09 write the kit; this phase is only the profile key and the create.

## Architecture references

- `src/config/sandbox.rs`:
  - `SandboxProfile`, its `Default` impl (the only literal that spells out every field; every other site uses `..Default::default()`);
  - `SandboxConfig::warnings` and `diagnostics`. `diagnostics` picks each message's severity and key path from its text.
- `src/config/mod.rs`: `mod sandbox; pub use sandbox::*;`. Add the new module beside it the same way.
- `src/paths.rs`: `config_dir()` is `$HOME/.daemoneye`, so its `parent()` is `$HOME`.
- `src/daemon/executor/sbx_lifecycle.rs`:
  - `create_sandbox` builds the argv through `sbx::create_args`, whose **last element is the workload**, the positional argument;
  - `profile_for`;
  - the tests use `fake()` and `default_config()`, as in `create_sandbox_runs_create_with_limits_and_no_egress`.
- `src/daemon/executor/ghost_sandbox.rs` `ensure_sandbox`. Its cloud and chat check runs "before any sbx call", and the new mount pre-check goes right after it. Its tests are in the inline `mod tests`, for example the one around `ensure_sandbox(` at line 1593.

## Required behaviour

1. **The profile key.**
   - `SandboxProfile` gains `mounts: Vec<SandboxMount>`, `#[serde(default)]`, with a doc comment. The doc comments become the config reference.
   - `SandboxMount { host: String, path: String }` lives in a new `src/config/sandbox_mount.rs` with `#[serde(deny_unknown_fields)]`, deriving what `SandboxSecret` derives.
   - The `Default` impl gets `mounts: Vec::new()`.
2. **The refused set is one pure function**, in `sandbox_mount.rs`: `pub fn refused_mount(host: &Path, home: &Path) -> Option<String>`. It returns the reason, naming the host path and what it would expose.
   - A host path is refused when it is `/`, or equals `home`.
   - It is also refused when it is **inside or an ancestor of** any of:
     - `home/.daemoneye`: the daemon's own state, which holds `etc/secrets/`;
     - `home/.sbx`, `home/.local/share/sandboxes`, `home/.local/state/sandboxes` and `home/.config/sbx`: sbx's own state, its daemon socket and its credential binding.
   - "Ancestor" is what refuses `/home` or `~/.local`: mounting a parent exposes the child.
   - It is pure: no file system and no `HOME`. The caller passes `home`.
3. **The lexical check**, in `sandbox_mount.rs`: `pub fn check_mount(mount: &SandboxMount, home: &Path) -> Result<PathBuf, String>`. It returns the host path with `~/` expanded against `home`. It refuses:
   - a `host` that is neither absolute nor `~/…`;
   - a `path` that is not absolute, or is `/`;
   - a `..` component in either;
   - a `:` in either, which would break `HOST:SANDBOX_PATH`;
   - and then whatever `refused_mount` refuses on the expanded host.
4. **The config check.** In `SandboxConfig::warnings`, each profile mount that `check_mount` refuses gives `[sandbox] profile.<name> mounts[<i>]: <reason>`, with `home` from `super::config_dir().parent()`.
   - A profile with a `cloud` table and any mount gives `[sandbox] profile.<name> mounts: a cloud sandbox has no host mounts`.
   - In `diagnostics`, every such message is a `Severity::Error` at key path `sandbox.profile.<name>.mounts`. sbx would refuse the create, so a mount problem is never only a warning.
5. **The create.** In `sbx_lifecycle.rs`, add `pub fn resolve_mounts(profile: &SandboxProfile, home: &Path) -> Result<Vec<String>, String>`:
   - a cloud profile with any mount → `Err`;
   - for each mount: `check_mount`, then `std::fs::canonicalize` the expanded host. A missing path is an `Err` that names the path and says it does not exist. Symlinks are resolved, so `refused_mount` sees the real path;
   - then `refused_mount` on the canonical path, against the canonical `home` (falling back to `home` as given if it does not canonicalize);
   - the result is `["--mount", "<canonical>:<path>", …]` in the profile's order.

   `create_sandbox` calls it before the create. A refusal returns `Err` before `run` is ever called. Otherwise the flags are inserted **immediately before the workload**, the argv's last element.
6. **Fail before any sbx call.** In `ensure_sandbox`, right after the cloud/chat `kind` block and before the `created` lookup, call the same `resolve_mounts`. On `Err(r)`, return `sandbox unavailable: {r}`.
   - A refused mount then makes no preflight, no secret set and no create.
   - `create_sandbox` still calls `resolve_mounts` itself, since it has callers other than `ensure_sandbox`.
7. **Nothing else changes.**
   - A profile without mounts produces exactly today's argv.
   - `sbx::create_args` is untouched, and so is `src/shell/sbx.rs`: it sits at its allowlist count, 953 lines.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any other file.
- `src/config/sandbox_mount.rs` (new) and `src/config/mod.rs`.
- `src/config/sandbox.rs`.
- `src/daemon/executor/sbx_lifecycle.rs` and `src/daemon/executor/ghost_sandbox.rs`.
- `assets/memory/knowledge/config-reference.md`. This is generated, never hand-edited: run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then the same command without the variable.
- `tests/hygiene_allowlist.txt`, only if a gate requires it; see the gotcha on caps.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.**
1. Create `src/config/sandbox_mount.rs` with the `SandboxMount` struct, `refused_mount`, `check_mount` and their inline tests, and add its `mod` / `pub use` lines to `src/config/mod.rs`. Run `cargo test --lib sandbox_mount` once, and paste the `test result:` line.
2. Add the `mounts` field, its `Default` entry and the config check (behaviours 1 and 4). Run the config test.
3. Add `resolve_mounts` and the `create_sandbox` wiring, with their tests.
4. Add the `ensure_sandbox` pre-check and its test.
5. Bless the config reference, then run the gates.

**The tests.** Use these names. Each one is listed with what it must assert.
- `sandbox_mount.rs` inline tests, with a fake `home` such as `Path::new("/home/u")`, so they need no HOME guard:
  - `refused_mount_refuses_root_home_and_daemoneye`: `/`, `/home/u`, `/home/u/.daemoneye`, `/home/u/.daemoneye/etc/secrets` and `/home` are all refused.
  - `refused_mount_refuses_sbx_state`: `/home/u/.sbx`, `/home/u/.local/share/sandboxes`, `/home/u/.local/state/sandboxes`, `/home/u/.config/sbx` and `/home/u/.local` are all refused.
  - `refused_mount_allows_an_unrelated_directory`: `/srv/reports` and `/home/u/projects/data` give `None`.
  - `check_mount_refuses_relative_dotdot_colon_and_root_path`: one case per refusal in behaviour 3. `~/data` expands to `/home/u/data`.
- `src/config/sandbox.rs` tests: `profile_mount_problems_are_errors`.
  - A profile with a `/` mount gives an `Error` diagnostic at `sandbox.profile.<name>.mounts`.
  - A cloud profile with a good mount gives one too.
  - This test reads the real `HOME` through `config_dir()`, so pick mounts whose verdict does not depend on it: `/` and `/srv/x`.
- `sbx_lifecycle.rs` tests:
  - `create_sandbox_passes_each_mount_before_the_workload`. The host is a `tempfile::tempdir()`, which is outside any `HOME`. The recorded argv equals `create_args(…)` for the same profile, with `--mount`, `<canonical tempdir>:/mnt/data` inserted before the last element.
  - `create_sandbox_refuses_a_refused_mount_before_any_sbx_call`: host `/`. The `Err` names `/`, and `calls` is empty.
  - `resolve_mounts_refuses_a_missing_host_and_a_cloud_profile`: two `Err`s.
- `ghost_sandbox.rs` tests: `ensure_sandbox_refuses_a_refused_mount_before_any_sbx_call`. A profile with a `/` mount gives an `Err` starting `sandbox unavailable:`, and the fake runner recorded no call at all, not even a preflight.

**Gotchas.**
- **The caps** (`tests/hygiene.rs`): at most 800 production lines per file, 2000 test lines and 150 lines per function. Headroom today:
  - production: `config/sandbox.rs` about 180, `sbx_lifecycle.rs` about 150, `ghost_sandbox.rs` about 250;
  - tests: `sbx_lifecycle.rs` about 640, `ghost_sandbox.rs` about 870.

  **Do not shrink code to fit a cap.** Do not delete blank lines, rewrap comments or reformat existing code. If a file does go over, add one line to `tests/hygiene_allowlist.txt` in its format with the new count, log the reason in the Update Log, and move on. The PE accepts an allowlist line with a stated reason.
- **Real `HOME`.** No test may write under the real `HOME`. The pure functions take `home` as a parameter for exactly this reason. Tests that need files use `tempfile::tempdir()`. If a test needs `HOME` moved, use `crate::test_home()`, which returns `(guard, dir)`; hold both. It is not re-entrant, so take it once per test.
- **No test may reach the real `sbx`.** Use only an injected runner: `fake()` in `sbx_lifecycle`, or the fake runner the `ensure_sandbox` tests use. Under a test's temp `HOME`, a real `sbx rm` or `sbx stop` starts an sbx daemon that never exits. The architect checks this at review with a logging `sbx` shim placed first on `PATH`.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module.
- No new `#[allow]`, and no `unwrap`/`expect` outside tests. Do not use `sed -i`.
- `create_args` doc says the workload is the last element. Insert with `argv.splice(argv.len() - 1..argv.len() - 1, mounts)` or equivalent, and say so in a one-line comment.

## Acceptance criteria

Today the first four print `missing: …` or `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in refused_mount_refuses_root_home_and_daemoneye refused_mount_refuses_sbx_state refused_mount_allows_an_unrelated_directory check_mount_refuses_relative_dotdot_colon_and_root_path profile_mount_problems_are_errors create_sandbox_passes_each_mount_before_the_workload create_sandbox_refuses_a_refused_mount_before_any_sbx_call resolve_mounts_refuses_a_missing_host_and_a_cloud_profile ensure_sandbox_refuses_a_refused_mount_before_any_sbx_call; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The key is documented.** `grep -c 'mounts' assets/memory/knowledge/config-reference.md` prints at least `1`, and `cargo test --lib -- config::reference::` passes.
3. **Mutation check, run once each.**
   - Make `refused_mount` return `None` always. `refused_mount_refuses_root_home_and_daemoneye` and `create_sandbox_refuses_a_refused_mount_before_any_sbx_call` fail. Restore it.
   - Delete the `ensure_sandbox` pre-check. `ensure_sandbox_refuses_a_refused_mount_before_any_sbx_call` fails. Restore it.

   Paste the `test result:` lines as your tool output printed them.
4. **Preservation.**
   - `cargo test --lib create_sandbox` and `cargo test --lib ensure_sandbox` pass, with every existing test unchanged.
   - `git diff --stat HEAD -- src/shell/sbx.rs Cargo.toml Cargo.lock` prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth` passes.
6. **Bounce 1 (bug-04-1, bug-04-2).** Read both bug docs first. Today this loop prints all three names:
   `for t in create_sandbox_expands_a_tilde_mount_against_home create_sandbox_refuses_sbx_state_under_home sandbox_diagnostics_keep_a_warning_whose_text_says_mounts; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
   - It prints nothing, each test asserts what its bug's Definition of done says, and `cargo test` passes.
   - Mutation, run once: put `&crate::config::config_dir()` back as `create_sandbox`'s `home` argument to `resolve_mounts`. `create_sandbox_expands_a_tilde_mount_against_home` and `create_sandbox_refuses_sbx_state_under_home` fail. Restore it. Paste the `test result:` line.
   - The `resolve_mounts` verdict in `create_sandbox` and in the `ensure_sandbox` pre-check uses the same `home`.
   - `profile_mount_problems_are_errors` and every phase-04 test above pass unchanged.

5. **Evidence.** Paste into the Update Log:
   - the line from edit step 1;
   - the lines from criterion 3;
   - the green lines for criteria 1, 2 and 4.

## Test plan

- The unit tests above.
- **At review (the architect)**, with the sbx daemon started for it and stopped after, as found:
  - Run the lib suite with a logging `sbx` shim first on `PATH`: 0 calls. Afterwards, `pgrep -fc '^/usr/bin/sbx daemon start'` must print the same count as before the run.
  - Run the live contract (`DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`).
  - Measure `--mount` against a throwaway mixin kit that declares one `host-mount@1` with `mode: ro`. Record:
    - (a) a file in the mounted temp directory reads back in the sandbox;
    - (b) a write there fails;
    - (c) what sbx says to a `--mount` whose sandbox path no kit declares.

    Record the result in `tests/fixtures/sbx/v0.56.0/README.md`, and remove the probe sandbox and kit.

## Authorizations

- The `mounts` key, the two pure functions, `resolve_mounts`, the two wiring points and the tests.
- An allowlist line with a stated reason, if a cap needs it.

## Out of scope

- The kit side (`host-mount@1`, `volume@1`): phases 06–09.
- `sandbox status`, `doctor` and the `sre.toml`, CLAUDE.md and README docs: phase 10.
- Positional workspace paths (`sbx create … PATH[:ro]`): not used.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–7, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-14 02:33 (started)

**Task breakdown:**
1. Create `src/config/sandbox_mount.rs` (`SandboxMount`, `refused_mount`, `check_mount`, inline tests) + `mod`/`pub use` in `src/config/mod.rs`; run `cargo test --lib sandbox_mount`.
2. Add `mounts` to `SandboxProfile` (field, `Default` entry) and the config check (behaviour 4) in `src/config/sandbox.rs`.
3. Add `resolve_mounts` in `sbx_lifecycle.rs` and wire it into `create_sandbox`, with tests.
4. Add the `ensure_sandbox` pre-check in `ghost_sandbox.rs`, with its test.
5. Bless the config reference (`DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`), run the mutation checks, then the four gates.

**Executor:** work begun.
<!-- entries appended below this line -->

### Update — 2026-12-14 03:08 (evidence)

**Edit step 1** — `cargo test --lib sandbox_mount`:
```
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 4371 filtered out; finished in 0.00s
```

**Acceptance criterion 1** — the loop printed nothing; `cargo test`:
```
test result: ok. 4370 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 167.07s
```
(all integration suites green as well — 0 failed on every `test result:` line)

**Acceptance criterion 2** — `grep -c 'mounts' assets/memory/knowledge/config-reference.md` prints `2`
(`sandbox.profile.<name>.mounts[].host` and `.mounts[].path` rows), and
`cargo test --lib -- config::reference::` after the blessing (bless run first, then unmodified re-run):
```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 4375 filtered out; finished in 0.01s
```

**Acceptance criterion 3** — mutation checks:
- `refused_mount` neutered (all three checks and the sbx-state find disabled):
  ```
  test config::sandbox_mount::tests::refused_mount_refuses_root_home_and_daemoneye ... FAILED
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4379 filtered out; finished in 0.00s
  ```
  and, with the sbx-state check neutered second,
  ```
  test daemon::executor::sbx_lifecycle::tests::create_sandbox_refuses_a_refused_mount_before_any_sbx_call ... FAILED
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4379 filtered out; finished in 0.00s
  ```
- `ensure_sandbox` pre-check deleted:
  ```
  test daemon::executor::ghost_sandbox::secret_tests::ensure_sandbox_refuses_a_refused_mount_before_any_sbx_call ... FAILED
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4379 filtered out; finished in 0.01s
  ```
- All three mutations restored; after restore: `test result: ok. 5 passed; 0 failed …` (sandbox_mount + profile_mount), `test result: ok. 20 passed; 0 failed …` (create_sandbox/ensure_sandbox/mount filter).

**Acceptance criterion 4** — preservation:
- `cargo test --lib -- create_sandbox ensure_sandbox`:
  ```
  test result: ok. 15 passed; 0 failed; 0 ignored; 0 measured; 4365 filtered out; finished in 0.05s
  ```
  (every pre-existing test unchanged)
- `git diff --stat HEAD -- src/shell/sbx.rs Cargo.toml Cargo.lock` prints nothing.
- `cargo test --test hygiene --test layering --test doc_truth`:
  ```
  test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
  test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.28s
  test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.21s
  ```

**Gates** — `cargo fmt --all` clean; `cargo build` zero new warnings; `cargo clippy --all-targets --all-features -- -D warnings` clean; `cargo test` green (criterion 1 line above). No hygiene-allowlist line was needed: the caps were not reached.

<!-- entries appended below this line -->

### Update — 2026-12-14 03:12 (complete, server-authored)

**Summary:** Phase 04 (profile-mounts) is implemented on the closed file list. `SandboxProfile` gains `mounts: Vec<SandboxMount>` (documented in the new `src/config/sandbox_mount.rs`, which also holds the pure `refused_mount` and `check_mount`); the config check turns every refused mount — and a cloud profile with any mount — into a `Severity::Error` at `sandbox.profile.<name>.mounts`. `resolve_mounts` canonicalizes each expanded host (refusing missing paths, resolving symlinks before the refusal check) and both `create_sandbox` and `ensure_sandbox` run it before any sbx call; the `--mount` flags are spliced immediately before the workload. The config reference was blessed (2 `mounts` rows), all named tests exist, all three mutation checks failed as required and were restored, and the four gates plus hygiene/layering/doc_truth run green — full `cargo test`: 4370 passed, 0 failed.

**Notes for review**
- `mounts` lives between `secrets` and `cloud` in `SandboxProfile`; the only literal field-list initializer (`Default`) was updated, all other sites use `..Default::default()`.
- The diagnostics `profile.<name> mounts` key-path matcher is a small dedicated helper (`mount_profile`) because the cloud message has no space between the profile name and `mounts`.
- No allowlist line was needed; no file crossed a cap.
- The status flip to `in-progress` and the two Update Log entries (started + evidence) are committed; the phase doc's Status is left at `in-progress` for the server to finalize, per the contract.
- Test-plan items marked "at review" (sbx-shim run, live contract, the throwaway `--mount` probe kit) were left for the architect per the phase doc.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
st a_call_past_its_timeout_is_cancelled_on_the_server ... ok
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


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.32s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 3.10s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (480368): No such process
kill: (-481047): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/memory/knowledge/config-reference.md` — +2 -0
- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-04-profile-mounts.md` — +69 -1
- `src/config/mod.rs` — +1 -0
- `src/config/sandbox.rs` — +134 -3
- `src/config/sandbox_mount.rs` — +258 -0
- `src/daemon/executor/ghost_sandbox.rs` — +51 -0
- `src/daemon/executor/sbx_lifecycle.rs` — +164 -1

**Commit:** 3a7f14304ccd53e8e33f55e0b82426a19c88fab5

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-13 (bounced)

- Gates at 3a7f1430: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test`: `test result: ok. 4370 passed; 0 failed; 10 ignored; …` (lib), every suite 0 failed.
- Criteria 1–4 hold as pasted; the reviewer's mutation re-runs failed as required (`test result: FAILED. 0 passed; 2 failed; …` for `refused_mount` → `None`, `0 passed; 1 failed` for the deleted pre-check) and were restored.
- Real-`HOME` leak check: nothing. Lib suite under a logging `sbx` shim first on `PATH`: 0 calls; `pgrep -fc '^/usr/bin/sbx daemon start'` 0 before and after.
- **bug-04-1 (major):** `create_sandbox` passes `config_dir()` (`~/.daemoneye`) as `home`, so a `~/etc` mount binds `~/.daemoneye/etc` and `~/.sbx` is not refused there.
- **bug-04-2 (minor):** the diagnostics severity matcher turns any `[sandbox]` warning whose operator text says " mounts" into an `Error`.
- Reviewer nits fixed in 79961ce8: the duplicated pre-check comment, the dead `home` binding and `let _ = home;` in `profile_mount_problems_are_errors`, and `mount_profile`'s false "no space" doc sentence.
- See acceptance criterion 6.
