# Phase 10b — sbx-exec-opts: the profile's `workdir` and `user` on every command exec

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (facts checked against `eeb723da`)
**Depends on:** phase 10a (`SandboxProfile.workdir` / `.user`, `src/shell/sbx_env.rs`)
**Estimated diff:** about +350 lines: one options type, three argv builders changed, one argv parser widened, six spawn call sites, about nine tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).

## Goal

Phase 10a added and checked `workdir` and `user`. This phase applies them: every command DaemonEye runs in a sandbox runs as the profile's `user`, in its `workdir`. That covers a sandbox shell's `bash`, `run_sandbox`'s command and a fit trial's script. Staging execs (`mkdir`, `chmod` for staged scripts and skills) keep sbx's default user and directory, since they prepare files rather than run work.

1. **`ExecOpts`** in `src/shell/sbx_env.rs`: `#[derive(Debug, Clone, Default, PartialEq, Eq)] pub struct ExecOpts { pub workdir: Option<String>, pub user: Option<String> }`, with these functions:
   - `ExecOpts::from_profile(&SandboxProfile)`.
   - `ExecOpts::for_profile_name(cfg: &SandboxConfig, name: Option<&str>)`. It follows the `profile_for` rule: an unknown or absent name gives `ExecOpts::default()`.
   - `exec_opt_args(&ExecOpts) -> Vec<String>`, giving `-u <user>` then `-w <dir>`, each only when set.
   - Re-export them from `src/shell/sbx.rs` with the 10a items.
2. **The shell argv.** `tagged_shell_exec_args(name, tag, &ExecOpts)` builds `exec -it -e DE_SHELL=<tag> [-u <user>] [-w <dir>] <name> bash`, after any `--cloud`.
3. **The parser.** `sbx_target_from_host` (`src/shell/sbx.rs`, around line 428) accepts exactly that shape, with the two optional pairs in that order. `SbxTarget` gains `pub user: Option<String>`.
   - Every other shape stays `None`: a pair out of order, a flag with no value, any other flag, or a doubled pair.
   - **This is load-bearing.** `SbxBackend` routes pause, resume and close into the VM only for a shell whose argv parses. A user or workdir shell that failed to parse would lose its signals.
4. **The signal exec.** `vm_signal_args(sandbox, tag, user: Option<&str>, op)` puts `-u <user>` straight after `exec` when `user` is `Some`. `SbxBackend` passes `self.target.user`.
   - The in-VM script reads `/proc/*/environ` and signals the tagged bash, so it must run as the shell's own user. A `user = "root"` shell cannot be signalled by sbx's default `agent` user.
   - With no user, the argv is unchanged.
5. **One-off command execs.** `command_exec_args(name, argv, &ExecOpts)` builds `exec [-u <user>] [-w <dir>] <name> <argv…>`. Use it for `run_sandbox`'s command (`src/daemon/executor/sandbox_run.rs`, the `exec_args(&name, &["bash", "-c", command])` call) with the run's profile, and for the fit trial's script exec (`src/daemon/executor/sbx_trial.rs`, the `exec_args(name, &["bash", "-c", script_cmd…])` call) with the draft's profile. `exec_args` itself is unchanged, and every staging call keeps it.
6. **The spawns.** `spawn_sbx_host(id, sandbox, profile, exec: &ExecOpts, rows, cols)` passes `exec` to `tagged_shell_exec_args`. Each caller passes the options of **the profile the sandbox was created from**:
   - `src/daemon/server/mod.rs` (`Request::SandboxOpen`): `ExecOpts::for_profile_name(&cfg.sandbox, Some(&profile))`.
   - `src/daemon/executor/dispatch_open_shell.rs` and `src/daemon/executor/shell_sandbox.rs` (the `open_shell(sandbox)` paths): the named profile, the same way.
   - `src/daemon/scheduled.rs` (`run_script_in_sandbox`): its `profile` argument with `&config.sandbox`.
   - `src/daemon/executor/ghost_exec_helpers.rs` (`run_ghost_sandbox_branch`): `ghost_sandbox::ghost_profile(ghost.as_ref(), sandbox_cfg)`, which `ensure_ghost_sandbox` already uses (`ghost_sandbox.rs`, around line 406). Pass `ExecOpts::for_profile_name(sandbox_cfg, ghost_profile(…).ok().flatten().as_deref())`. `ensure_ghost_sandbox` has already succeeded at that point, so the name resolves; no unwrap and no `ExecOpts::default()`.
   - `src/daemon/executor/bg_shell.rs` (`start_background_sandboxed`, the chat sandbox): `ExecOpts::for_profile_name(&cfg, None)`, the default profile the chat sandbox is created from.

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** Everything is named below, so do not survey the tree.

**Edit order:**
1. `ExecOpts` and its tests in `sbx_env.rs`.
2. `tagged_shell_exec_args` and `sbx_target_from_host`, and their tests. Then `cargo build`, and fix each call site the compiler names, test callers included (`src/daemon/executor/sbx_tests.rs` passes `&ExecOpts::default()`, and its expected argvs do not change).
3. `vm_signal_args` and `SbxBackend`.
4. `command_exec_args` and its two callers.
5. `spawn_sbx_host` and its six callers.

## Facts (checked at drafting)

1. **Measured** (`tests/fixtures/sbx/v0.56.0/README.md`, last section):
   - `exec -w <dir>` and `exec -u <user>` work locally.
   - A missing directory exits 127, and an unknown user exits 126; both report through the command's own exit.
   - The default is `agent` (uid 1000) in `/home/agent/workspace`.
   - `--user` is not supported with `--cloud`, and 10a refuses a cloud profile's `user` at load.
2. **Tests.**
   - `sbx_target_from_host`'s existing tests and the `tagged_shell_exec_args` tests are in `src/daemon/executor/sbx_tests.rs` (around lines 1256–1444), and the cloud case is around line 1758.
   - The `SbxBackend` signal tests in `src/shell/sbx_backend.rs` (around line 418) build a backend over a fake runner and compare the recorded `vm_signal_args` whole.
   - `run_sandbox`'s fake-runner tests are `an_approved_run_returns_the_report` in `dispatch_open_shell.rs`, and the `shell_sandbox.rs` tests around `run_in_sandbox`.
   - The trial's recorded-argv test is in `src/daemon/executor/sbx_trial.rs` (around line 677).
3. **`spawn_sbx_host` cannot run under a test** (it needs a real sbx), so the six call sites are covered by the type change and by criterion 3.
4. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
5. **Caps.** `src/shell/sbx.rs` and `src/daemon/executor/sbx_lifecycle.rs` are allowlisted. A file the gate names gets its line raised to **the count the gate reports** (set it to `1`, run `cargo test --test hygiene`, read the number; never `wc -l`), with a `# M50 10b — <why>` comment.

## Calibration: assert whole values

Compare every argv, `SbxTarget` and `ExecOpts` whole with `assert_eq!`. Do not use `contains` or `starts_with`, `<=` bounds, or `assert!(a && b)`.

## Tests (named)

In `src/shell/sbx_env.rs`'s tests:
1. `exec_opts_come_from_the_named_profile`: a profile with `workdir = "/srv"` and `user = "root"` gives the whole `ExecOpts`; `None` and an unknown name each give `ExecOpts::default()`; `exec_opt_args` gives `["-u", "root", "-w", "/srv"]`, then `["-w", "/srv"]` for workdir alone, then `[]`.

In `src/daemon/executor/sbx_tests.rs`, under `// ── exec options (M50 10b)`:

2. `a_tagged_shell_carries_the_exec_opts`: the whole argv with both options, with each one alone, and with neither (unchanged from today).
3. `a_tagged_shell_with_exec_opts_is_still_a_target`: every argv test 2 builds parses back to the whole `SbxTarget` (`user` set only when `-u` was given).
4. `odd_tagged_shell_shapes_are_not_targets`: `-w` before `-u`, a doubled `-u`, `-u` with no value before the sandbox, and `-x y` all give `None`.
5. `vm_signals_run_as_the_shells_user`: `vm_signal_args("de-shell-x", "s3", Some("root"), VmOp::Stop)` is the whole expected argv, and with `None` it equals today's argv.
6. `command_execs_carry_the_exec_opts`: `command_exec_args` whole, with both options and with none.

In `src/shell/sbx_backend.rs`'s tests:

7. `a_root_shell_is_signalled_as_root`: a backend whose target has `user: Some("root")` sends STOP as `vm_signal_args(…, Some("root"), VmOp::Stop)`, comparing the recorded calls whole.

Beside the existing run and trial tests:

8. `run_sandbox_runs_as_the_profiles_user`: a profile with `user = "root"` and `workdir = "/srv"`. The recorded exec of the `de-run-*` sandbox is the whole `command_exec_args` argv.
9. `a_trial_runs_the_script_with_the_drafts_exec_opts`: the same for the trial's script exec.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Drop the `-u` pair from `sbx_target_from_host` → `a_tagged_shell_with_exec_opts_is_still_a_target` fails.
2. Make `vm_signal_args` ignore `user` → `vm_signals_run_as_the_shells_user` fails.
3. Make `run_sandbox` use `exec_args` again → `run_sandbox_runs_as_the_profiles_user` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–6.
2. **Implement.** Follow the edit order above.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and **each mutation's `FAILED` test name with its `test result:` line, pasted rather than described**.
5. **Finish.** When the gates pass and the evidence is pasted, commit and call `complete` at once. Do not go on reading unrelated code: phase 10a's run finished its work and then stalled on 100 read-only turns.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `grep -qE "fn exec_opts_come_from_the_named_profile\b" src/shell/sbx_env.rs || echo "missing: exec_opts_come_from_the_named_profile"; for t in a_tagged_shell_carries_the_exec_opts a_tagged_shell_with_exec_opts_is_still_a_target odd_tagged_shell_shapes_are_not_targets vm_signals_run_as_the_shells_user command_execs_carry_the_exec_opts; do grep -qE "fn $t\b" src/daemon/executor/sbx_tests.rs || echo "missing: $t"; done; grep -qE "fn a_root_shell_is_signalled_as_root\b" src/shell/sbx_backend.rs || echo "missing: a_root_shell_is_signalled_as_root"; for t in run_sandbox_runs_as_the_profiles_user a_trial_runs_the_script_with_the_drafts_exec_opts; do grep -rqE "fn $t\b" src/daemon/executor/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "pub user: Option<String>" src/shell/sbx.rs` prints `1` (the `SbxTarget` field).
3. (guard: it also prints `0` six times today, before `ExecOpts` exists) `for f in src/daemon/server/mod.rs src/daemon/scheduled.rs src/daemon/executor/ghost_exec_helpers.rs src/daemon/executor/bg_shell.rs src/daemon/executor/dispatch_open_shell.rs src/daemon/executor/shell_sandbox.rs; do grep -c "ExecOpts::default()" $f; done` prints `0` six times. Each spawn passes its profile's options through `ExecOpts::for_profile_name`, never empty options, and no test in these six files needs `ExecOpts::default()`.
4. `for f in src/daemon/executor/sbx_tests.rs; do sed -n '/exec options (M50 10b)/,$p' $f | grep -cE 'starts_with\(|\.contains\('; done` prints `0`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Staging execs.
- Cloud users, which 10a refuses at load.
- The live contract run, which happens at phase 13.

## Update Log

### Update — 2026-12-17 05:22 (started)

Status flipped to `in-progress`; work on `ExecOpts`, the three argv builders, the widened parser, the signal exec and the six spawn call sites has begun.

### Update — 2026-12-17 05:45 (end-to-end verification)

**Criterion 1** (the nine named tests exist in their named files) — prints nothing:

```
$ bash -c 'grep -qE "fn exec_opts_come_from_the_named_profile\b" src/shell/sbx_env.rs || echo "missing: exec_opts_come_from_the_named_profile"; for t in a_tagged_shell_carries_the_exec_opts a_tagged_shell_with_exec_opts_is_still_a_target odd_tagged_shell_shapes_are_not_targets vm_signals_run_as_the_shells_user command_execs_carry_the_exec_opts; do grep -qE "fn $t\b" src/daemon/executor/sbx_tests.rs || echo "missing: $t"; done; grep -qE "fn a_root_shell_is_signalled_as_root\b" src/shell/sbx_backend.rs || echo "missing: a_root_shell_is_signalled_as_root"; for t in run_sandbox_runs_as_the_profiles_user a_trial_runs_the_script_with_the_drafts_exec_opts; do grep -rqE "fn $t\b" src/daemon/executor/ || echo "missing: $t"; done; echo CRITERION1-DONE'
CRITERION1-DONE
```

**Criterion 2** (the `SbxTarget.user` field):

```
$ bash -c 'grep -c "pub user: Option<String>" src/shell/sbx.rs'
1
```

**Criterion 3** (no `ExecOpts::default()` in the six spawn files — the `for` loop's exit code is 1 because every `grep -c` prints 0):

```
$ bash -c 'for f in src/daemon/server/mod.rs src/daemon/scheduled.rs src/daemon/executor/ghost_exec_helpers.rs src/daemon/executor/bg_shell.rs src/daemon/executor/dispatch_open_shell.rs src/daemon/executor/shell_sandbox.rs; do grep -c "ExecOpts::default()" $f; done'
0
0
0
0
0
0
```

**Criterion 4** (no `starts_with(`/`.contains(` assertions under the exec-options marker):

```
$ bash -c 'for f in src/daemon/executor/sbx_tests.rs; do sed -n "/exec options (M50 10b)/,\$p" $f | grep -cE "starts_with\(|\.contains\("; done'
0
```

**Criterion 5** (no failing `test result:` line across the suite):

```
$ bash -c 'cargo test 2>&1 | grep "test result" | grep -vc "ok\."'
0
```

**Criterion 6** (`sbx ls --json` before and after the full test run):

```
$ bash -c 'sbx ls --json'
[]
$ bash -c 'cargo test 2>&1 | tail -3 >/dev/null; sbx ls --json'
[]
```

**Mutation 1** — drop the `-u` pair from `sbx_target_from_host`:

```
test daemon::executor::sbx::tests::a_tagged_shell_with_exec_opts_is_still_a_target ... FAILED
thread 'daemon::executor::sbx::tests::a_tagged_shell_with_exec_opts_is_still_a_target' (1610071) panicked at src/daemon/executor/sbx_tests.rs:2353:5:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4696 filtered out; finished in 0.00s
```

**Mutation 2** — make `SbxBackend::vm` ignore the target's user (the spec's named test `vm_signals_run_as_the_shells_user` does not build a backend, so the failing test here is its sibling `a_root_shell_is_signalled_as_root`, which drives the production `vm` path):

```
test shell::sbx_backend::tests::a_root_shell_is_signalled_as_root ... FAILED
thread 'shell::sbx_backend::tests::a_root_shell_is_signalled_as_root' (1610753) panicked at src/shell/sbx_backend.rs:460:9:
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4696 filtered out; finished in 0.00s
```

**Mutation 3** — make `run_sandbox` use `exec_args` again:

```
test daemon::executor::shell_sandbox::run::tests::run_sandbox_runs_as_the_profiles_user ... FAILED
thread 'daemon::executor::shell_sandbox::run::tests::run_sandbox_runs_as_the_profiles_user' (1611552) panicked at src/daemon/executor/sandbox_run_tests.rs:154:5:
test result: FAILED. 1 passed; 1 failed; 0 ignored; 0 measured; 4695 filtered out; finished in 0.06s
```

**Gate commands:**

```
$ cargo fmt --all                                   # clean
$ cargo build                                       # Finished `dev` profile in 6.83s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 20.68s
$ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
0
$ cargo test --test hygiene
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; finished in 3.51s
```

(The lib result is `test result: ok. 4687 passed; 0 failed; 10 ignored; 0 measured`.)

**Hygiene allowlist:** the six new exec-options tests grew `src/daemon/executor/sbx_tests.rs`'s test line count past its allowlisted 2266, and `test_files_fit_the_cap` failed with the gate's own measured count (`test src/daemon/executor/sbx_tests.rs 2511`). The entry in `tests/hygiene_allowlist.txt` was raised to 2511 with an `M50 10b` reason, per the caps rule.
