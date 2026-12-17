# Phase 11b — sbx-keep: a kept sandbox shell, which outlives its shell (stopped) and is reused

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-17 (facts checked against `3a631037`)
**Depends on:** 11a (done)
**Estimated diff:** about +350 lines: one profile key, one name helper, one reuse step, one teardown branch, one sweep filter, about nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).
- 2026-12-17 — the executor hard-failed (CumulativeOutputFlood, turn 247) with the work nearly done and uncommitted; the architect took it over (728b7425); done.

## Goal

A profile with `keep = true` gives **sandbox shells** (`open_shell` with `sandbox`) one long-lived sandbox per profile, named `de-shell-keep-<profile>`. The sandbox keeps its files across shells and daemon restarts:

- When no shell uses it, it is **stopped**, never removed.
- The next sandbox shell of that profile **reuses** it.
- `sbx exec` starts a stopped sandbox by itself (measured, Fact 1).
- The daemon never removes a kept sandbox. The user removes it with `sbx rm`.
- Ghosts, chat `wait: false`, `run_sandbox` and trials ignore `keep`, because they mint their own names.

1. **The key.** Add `keep: bool` to `SandboxProfile` (`src/config/sandbox.rs`), with `#[serde(default)]` and a doc comment saying it applies only to sandbox shells.
2. **The checks** go in `profile_template_problems` (`src/config/sandbox_template.rs`). That producer becomes the lifecycle-keys producer: update its module doc and its order note to template, pull, keep. `<p>` is the profile name.
   - **Error**, a cloud profile with `keep = true`: `[sandbox] profile.<p> keep: a cloud sandbox is not kept (its ttl ends it)`
   - **Error**, `keep = true` on a profile whose name is not `^[a-z0-9][a-z0-9-]{0,48}$`: `[sandbox] profile.<p> keep: a kept sandbox is named de-shell-keep-<p>, so the profile name must be lowercase letters, digits and -, at most 49 characters`
   - The rule exists because `sandbox_name` lower-cases a name and maps other characters to `-`, so `a_b` and `a-b` would share one sandbox; the 49-character limit keeps the name within sbx's 63.
   - A cloud profile reports only the cloud message.
3. **Names**, in `src/shell/sbx_names.rs`, re-exported from `sbx.rs` like the other name helpers:
   - `kept_sandbox_name(profile)` → `sandbox_name(SandboxKind::Shell, &format!("keep-{profile}"))`
   - `is_kept_sandbox(name)` → true only for names starting `de-shell-keep-`
   - A random shell name is 12 hex characters, so it never starts `keep-`.
   - A kept name is still a shell sandbox (`is_shell_sandbox` is true), so adoption at startup, the counters, `inspect_sandbox` and the ports tools treat it as one unchanged.
4. **Never removed.** `forget_and_teardown` (`src/daemon/executor/ghost_sandbox.rs`) is the single place that forgets a sandbox, so it is the place that spares one.
   - For a kept name it still forgets the name from `created`, then runs `sbx::stop_args(&[name])` instead of `teardown_sandbox`.
   - Exit 0 gives a new `Teardown::Kept` variant. Any other exit gives `Teardown::Failed { error: <trimmed stderr> }`.
   - The compiler names every `match` that needs a `Kept` arm. A sweep arm pushes to `stopped`; a sweep never reaches it. The trial and `run_sandbox` reports say `teardown: kept`.
   - This one change covers the hourly reaper (`reap_shell_sandboxes_in`) and both failed-open paths in `open_sandbox_shell_with`.
5. **The sweep spares it.** `stale_daemon_sandboxes` (`src/shell/sbx.rs`) never returns a kept name, whatever its status. A kept sandbox's secret scope already survives, because the orphan-scope sweep spares any listed sandbox.
6. **Reuse.** Add `reuse_kept(sandboxes, run, name) -> Result<bool, String>` in `src/daemon/executor/shell_sandbox.rs`:
   - First run `sbx_lifecycle::preflight`. A failure is `Err(sbx::describe_unavailable(&r))`.
   - Then run `sbx::ls_args()` and `sbx::parse_ls_json`.
   - A listed sandbox of that name, in any status, is `ghost_sandbox::adopt_created`ed and gives `Ok(true)`.
   - Not listed gives `Ok(false)`.
   - A failed listing gives `Err("sandbox unavailable: sbx ls failed: <trimmed stderr>")`; an unparseable one gives `Err("sandbox unavailable: unrecognised sbx ls output")`.
7. **The open.** In `open_sandbox_shell_with`, when `profile_for(cfg, Some(profile)).keep`:
   - The id is `keep-<profile>` and the sandbox is `kept_sandbox_name(profile)`, not the random hex.
   - Under the lifecycle lock, call `reuse_kept` **before** `ensure_sandbox`. A reused name is already in `created`, so `ensure_sandbox` returns at once with no secret set and no create. A name that is not listed is created as today, under the kept name.
   - Shells of one kept profile share its sandbox.
   - `SandboxShell` gains `kept: bool` and `reused: bool`.
8. **The result.** Add a pure `kept_note(&SandboxShell) -> Option<String>` in `shell_sandbox.rs`. `dispatch_open_shell.rs` appends it, after one space, to the `Opened shell …` result. `<n>` is the sandbox name and `<p>` the profile.
   - Not kept: `None`.
   - Kept and reused: `Reused the kept sandbox <n>: it keeps its files, is stopped when no shell uses it, and picks up no profile change until it is removed with \`sbx rm <n>\`.`
   - Kept and new: `The sandbox <n> is kept: it is stopped when no shell uses it, and the next sandbox shell of profile <p> reuses it; remove it with \`sbx rm <n>\`.`

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** Everything you need is named below.

**Edit order:**
1. `sbx_names.rs` and its test.
2. The sweep filter and its test.
3. The `keep` field, its checks and their test.
4. `Teardown::Kept` in `forget_and_teardown`, with its tests and the match arms the compiler names.
5. `reuse_kept`, the open, `kept_note` and their tests.
6. The result line.
7. Bless the config reference.

**Finish.** Once the gates pass, commit and call `complete` at once. Do not go on reading unrelated code.

## Facts (checked at drafting)

1. **Measured on sbx v0.56.0** (2026-12-17), with a probe sandbox that was then removed:
   - `sbx exec <n> …` on a **stopped** sandbox starts it, prints `✓ sandbox <n> — started`, runs the command and exits with the command's code. A file written before the `stop` is still there. `exec -it` behaves the same.
   - `sbx stop` on a stopped sandbox exits 0 with `Stopped sandbox <n>`.
   - The fixture README (`tests/fixtures/sbx/v0.56.0/README.md`) has `ls-stopped.json`, with `"status": "stopped"`, and `stop-stdout.txt`.
2. **The analogues:**
   - `forget_and_teardown_forgets_then_removes` (in `ghost_sandbox.rs`'s tests) is the teardown test to copy.
   - `reap_tears_down_only_unused_shell_sandboxes` (in `shell_sandbox.rs`'s tests) is the reaper test.
   - The `open_sandbox_shell_with` tests in the same module are the open tests, with their fake runner and their spawn served in-process.
   - The `stale_daemon_sandboxes` tests in `src/daemon/executor/sbx_tests.rs` are the sweep tests.
   - The `profile_template_problems` tests are the check tests.
3. **Caps.**
   - `src/config/sandbox.rs` (936), `src/daemon/executor/sbx_lifecycle.rs` (808) and `src/shell/sbx.rs` (947) are allowlisted.
   - `ghost_sandbox.rs` and `shell_sandbox.rs` are not allowlisted, and their test sections are large. A file the gate names gets an allowlist line at **the count the gate reports**: set it to `1`, run `cargo test --test hygiene` and read the number; never use `wc -l`. Add a `# M50 11b — <why>` comment.
4. **The config reference.** After the field exists, run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once. Commit `assets/memory/knowledge/config-reference.md` with the work.
5. **The lint-fix hook** deletes imports that only tests use, so import test-only items inside `mod tests`.
6. **Locking.** `reuse_kept` runs under the lifecycle lock that `open_sandbox_shell_with` already holds. It must not take that lock again, because the lock is a `tokio` mutex and is not re-entrant.

## Calibration: assert whole values

Compare every argv, every recorded-call list, every `Teardown`, every `SandboxShell`, every problem list and every note whole with `assert_eq!`. Do not use `contains`, `starts_with`, `is_err()` alone or `assert!(a && b)`.

## Tests (named)

1. `kept_names_are_shell_sandboxes`, in `sbx_names.rs`:
   - `kept_sandbox_name("web")` is `"de-shell-keep-web"`.
   - That name is both kept and a shell sandbox.
   - `sandbox_name(SandboxKind::Shell, "0123456789ab")` is not kept.
   - `"de-shell-keepx"` is not kept.
2. `the_sweep_spares_kept_sandboxes`, in `sbx_tests.rs`: given a listing of `de-shell-keep-web` (stopped), `de-shell-0123456789ab` (running) and `de-chat-x`, with an empty live set, the stale list is exactly `["de-shell-0123456789ab", "de-chat-x"]`.
3. `keep_needs_a_local_profile_with_a_sandbox_name`, in `sandbox_template.rs`. Each problem list is compared whole:
   - cloud + keep gives the cloud message;
   - `My_Prof` + keep gives the name message;
   - a 50-character name + keep gives the name message;
   - a 49-character name gives `[]`;
   - `web` gives `[]`.
4. `a_kept_sandbox_is_stopped_never_removed`, in `ghost_sandbox.rs`: `forget_and_teardown` on `de-shell-keep-web` records exactly `[stop_args(["de-shell-keep-web"])]` and returns `Teardown::Kept`. The name is no longer in `created`.
5. `a_kept_sandbox_that_will_not_stop_is_a_failure`, in `ghost_sandbox.rs`: when the stop exits 1 with stderr `boom`, the result is `Teardown::Failed { error: "boom" }`.
6. `a_kept_profile_reuses_its_listed_sandbox`, in `shell_sandbox.rs`:
   - Setup: a profile `web` with `keep = true`, a passing preflight, and `ls` listing `de-shell-keep-web` as stopped.
   - The open succeeds, and no recorded call has `create` in position 0 or 1: compare the recorded subcommand list whole.
   - The `SandboxShell` has `sandbox: "de-shell-keep-web"`, `kept: true` and `reused: true`.
7. `a_kept_profile_creates_when_nothing_is_listed`, in `shell_sandbox.rs`: when `ls` gives `[]`, the create argv names `--name de-shell-keep-web` (compare the whole argv), and the shell has `reused: false` and `kept: true`.
8. `the_reaper_stops_a_kept_sandbox_no_shell_uses`, in `shell_sandbox.rs`: `reap_shell_sandboxes_in`, with `de-shell-keep-web` in `created` and `in_use` false, returns exactly `[ReapedShellSandbox { name: "de-shell-keep-web", teardown: Teardown::Kept }]`. No `rm` call is recorded.
9. `kept_notes_name_the_sandbox`, in `shell_sandbox.rs`: the three cases of goal 8, each a whole `Option<String>`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. `forget_and_teardown` tears a kept name down like any other → `a_kept_sandbox_is_stopped_never_removed` fails.
2. `stale_daemon_sandboxes` does not spare kept names → `the_sweep_spares_kept_sandboxes` fails.
3. `reuse_kept` always answers `Ok(false)` → `a_kept_profile_reuses_its_listed_sandbox` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–8.
2. **Implement.** Follow the edit order above.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line, **pasted rather than described**.
5. **Finish.** Commit, then call `complete`.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. Every named test exists. This prints nothing:
   ```
   for p in "kept_names_are_shell_sandboxes:src/shell/sbx_names.rs" "the_sweep_spares_kept_sandboxes:src/daemon/executor/sbx_tests.rs" "keep_needs_a_local_profile_with_a_sandbox_name:src/config/sandbox_template.rs" "a_kept_sandbox_is_stopped_never_removed:src/daemon/executor/ghost_sandbox.rs" "a_kept_sandbox_that_will_not_stop_is_a_failure:src/daemon/executor/ghost_sandbox.rs" "a_kept_profile_reuses_its_listed_sandbox:src/daemon/executor/shell_sandbox.rs" "a_kept_profile_creates_when_nothing_is_listed:src/daemon/executor/shell_sandbox.rs" "the_reaper_stops_a_kept_sandbox_no_shell_uses:src/daemon/executor/shell_sandbox.rs" "kept_notes_name_the_sandbox:src/daemon/executor/shell_sandbox.rs"; do t=${p%%:*}; f=${p#*:}; grep -qE "fn $t\b" $f || echo "missing: $t"; done
   ```
2. `sed -n '/pub struct SandboxProfile {/,/^}/p' src/config/sandbox.rs | grep -cE 'pub keep: bool'` prints `1`.
3. `grep -c 'Kept' src/daemon/executor/sbx_lifecycle.rs` prints at least `1`. This is the enum variant; it prints `0` today.
4. `for f in src/daemon/executor/shell_sandbox.rs src/daemon/executor/ghost_sandbox.rs src/config/sandbox_template.rs; do git diff 3a631037 -- $f | grep -E '^\+' | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'; done` prints `0` three times. No new loose assertion is added.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- A tool to discard a kept sandbox (the user runs `sbx rm`).
- Listing kept sandboxes in `sandbox status`; the docs pass names them.
- Picking up profile changes in a reused sandbox.
- `keep` for ghosts, chats, runs or trials.

## Update Log

### Update — 2026-12-17 08:12 (started)

Work on phase 11b has begun: the `keep` profile key, the kept-sandbox name helpers, the teardown `Kept` branch, the sweep filter, the reuse step and the result note, with the named tests.

### Review verdict — 2026-12-17 (after takeover)

- **Verdict:** escalated
- **Bounces:** none. The dispatch hard-failed at turn 247 on `CumulativeOutputFlood` (1,010,024 bytes over a window of 6). It left every goal implemented and uncommitted, with one of the nine named tests failing. Per the PE's standing rule for small remainders, the architect took the phase over.
- **Executor:** GLM-5.3-Flash built goals 1–8 and nine tests. Claude Code (architect) finished and verified the phase in 728b7425.
- **Architect fixes:**
  - `a_kept_profile_creates_when_nothing_is_listed` queued the create path's preflight before the reuse `ls`, so the reuse `ls` read a version string and the open refused. The queue order is fixed, and the expected call list now includes the create path's own preflight.
  - The reuse and create tests now compare `(sandbox, kept, reused)` and the whole recorded call list, instead of `assert!` and an `.all(…)` scan.
  - The two kept-teardown tests check `is_created` instead of `.contains` on the set (criterion 4).
  - The config reference is blessed (the `keep` row).
  - Allowlist, with reasons, at the gate's measured counts: `sandbox.rs 946`, `sbx_lifecycle.rs 811` and `sbx_tests.rs 2540`.
- **Spec error (architect's):** criterion 1 and Fact 2 named `src/shell/sbx_tests.rs`; the sweep tests live in `src/daemon/executor/sbx_tests.rs`. Both are corrected in this doc.
- **Evidence:**
  - Gates: `cargo fmt --all -- --check` exit 0; clippy `-D warnings` clean; `cargo test` gave 16 `test result:` lines, all `ok.`, with the lib at `test result: ok. 4707 passed; 0 failed; 10 ignored`.
  - `sbx ls --json` printed `[]` before and after; the real-HOME leak `find` printed nothing.
  - Criterion 1 (corrected path) prints nothing, criterion 2 prints `1`, criterion 3 prints `4`, and criterion 4 prints `0` three times.
  - Mutation 1 (tear a kept name down like any other): `a_kept_sandbox_is_stopped_never_removed ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
  - Mutation 2 (the sweep does not spare kept names): `the_sweep_spares_kept_sandboxes ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
  - Mutation 3 (`reuse_kept` never reuses): `a_kept_profile_reuses_its_listed_sandbox ... FAILED`, `test result: FAILED. 0 passed; 1 failed`.
- **Calibration:** check every file path a criterion names with `test -f` at drafting. The output flood came from repeated full `cargo test` runs; the next spec should name `cargo test --lib -- <names>` for iteration and one full run at the end.
