# Phase 12a — sbx-clone: a kept sandbox shell on a clone of a host Git repository

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (facts checked against `06332998`)
**Depends on:** 11b (done)
**Estimated diff:** about +300 lines: one profile key, its checks, one pure argv helper, one resolution step, one create branch, one note, about seven tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).

## Goal

A profile with `clone = "~/src/project"` and `keep = true` gives its **kept sandbox shell** a private, in-sandbox clone of that host Git repository, made with `sbx create --clone`. The agent works on the clone. The host repository is mounted read-only and gains a git remote `sandbox-<n>`, from which the user fetches the agent's commits.

**Clone needs keep.** The clone's commits live only in the sandbox until they are fetched, and `sbx rm` drops them (Fact 1). So `clone` requires `keep = true`, and it applies only when the sandbox being created is a kept sandbox shell (`is_kept_sandbox(name)`). Ghosts, chats, `run_sandbox` and trials ignore it.

1. **The key.** `SandboxProfile` (`src/config/sandbox.rs`) gains `clone: Option<String>`, `#[serde(default)]`, with a doc comment saying all of the above.
2. **The checks** go in `profile_template_problems` (`src/config/sandbox_template.rs`), after `keep`; the order is now template, pull, keep, clone. A cloud profile reports only the cloud message. `<p>` is the profile name, `<c>` the value.
   - **Error**, a cloud profile with `clone`: `[sandbox] profile.<p> clone: a cloud sandbox has no host repository`
   - **Error**, `clone` without `keep = true`: `[sandbox] profile.<p> clone: needs keep = true — the agent's commits live only in the sandbox until fetched, and a sandbox that is not kept is removed when its shell ends`
   - **Error**, a value that is neither absolute nor `~/…`: `[sandbox] profile.<p> clone "<c>": an absolute path or ~/…, to a Git repository`
   - When `keep` is missing and the path is also bad, both Errors are reported, the keep one first.
3. **The pure argv**, in a new `src/shell/sbx_clone.rs`, re-exported from `sbx.rs`: `insert_clone_args(argv: &mut Vec<String>, repo: &str, mounts: &[String])`.
   - Insert `--clone` immediately **before** the workload, which is the argv's last element.
   - Then append `repo` and then every mount after the workload, so the repository is the first workspace (Fact 1).
4. **The resolution**, in a new `src/daemon/executor/sbx_clone.rs`, declared in `executor/mod.rs`: `clone_for(name, profile, home) -> Result<Option<String>, String>`.
   - `Ok(None)` unless `sbx::is_kept_sandbox(name)` and `profile.clone` is `Some`.
   - Expand `~/` against `home` and canonicalize. A missing path is `Err("clone <c>: does not exist — create it, or fix the profile's clone")`.
   - Refuse with `crate::config::sandbox_mount::refused_mount(&canonical, &canonical_home)`, giving `Err("clone <c>: <reason>")`. `canonical_home` is `home` canonicalized, falling back to `home`, as `resolve_mounts` does.
   - Otherwise `Ok(Some(<canonical path>))`.
   - Do **not** check that the path is a repository. sbx refuses it, as measured.
5. **The create.** In `create_with` (`src/daemon/executor/sbx_lifecycle.rs`), after `resolve_mounts`:
   - Call `let clone = super::sbx_clone::clone_for(name, profile, &mount_home()).map_err(anyhow::Error::msg)?;`.
   - With `Some(repo)`, call `sbx::insert_clone_args(&mut argv, &repo, &mounts)` **instead of** the scratch-primary block: no scratch workspace is made, because the clone is the primary.
   - With `None`, the existing `if !mounts.is_empty()` block runs unchanged. It becomes the `else` branch.
6. **The note.** `SandboxShell` (`shell_sandbox.rs`) gains `clone: Option<String>`, the profile's `clone` value as written, set by `open_sandbox_shell_with`. When it is `Some`, `kept_note` appends, after one space: `The agent works on a clone of <c>: fetch its commits with \`git -C <c> fetch sandbox-<n>\` before removing the sandbox.`

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** The first edit is `src/shell/sbx_clone.rs` with its test.

**Edit order:**
1. `sbx_clone.rs` (shell) and its test.
2. The key and its checks, with their test.
3. `clone_for` and its tests.
4. The create branch and its test.
5. The note and its test.
6. Bless the config reference.

**Iterate with targeted runs**, such as `cargo test --lib -- clone`. Run the full `cargo test` **once**, at the end, piped through `| grep -E "test result|FAILED|panicked"`; unfiltered full runs flooded phase 11b's output.

**Finish.** When the gates pass, commit and call `complete` at once.

## Facts (checked at drafting)

1. **Measured on sbx v0.56.0**, in `tests/fixtures/sbx/v0.56.0/README.md`, section "Clone, measured for M50 phase 12". The fixtures are `create-clone-stdout.txt`, `create-clone-not-repo-stderr.txt` and `rm-clone-stderr.txt`.
   - The argv is `create --clone … <workload> <repo> [HOST:PATH:ro …]`.
   - The clone sits at the repository's host path inside the VM, and `origin` is `/run/sandbox/source`, mounted read-only.
   - The host repository gains the remote `sandbox-<n>`.
   - `sbx rm` warns that unfetched commits are lost, then removes the sandbox and the remote.
2. **The analogues.** `resolve_mounts` (`sbx_lifecycle.rs`) is the resolution to mirror. `create_with_builds_from_the_profiles_template` and `create_with_sets_the_profiles_environment` (`sbx_lifecycle_tests.rs`) are the create tests to copy. `kept_notes_name_the_sandbox` (`shell_sandbox.rs`) is the note test.
3. **Caps.** `src/config/sandbox.rs` (946), `src/daemon/executor/sbx_lifecycle.rs` (811) and `src/shell/sbx.rs` (947) are allowlisted. A file the gate names gets its line raised to **the count the gate reports** (set it to `1`, run `cargo test --test hygiene`, read the number; never `wc -l`), with a `# M50 12a — <why>` comment.
4. **The config reference.** Run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once, and commit `assets/memory/knowledge/config-reference.md`.
5. **The lint-fix hook** deletes imports that only tests use, so import test-only items inside `mod tests`.
6. **Test directories.** Use `tempfile::tempdir()` for every path, and `crate::test_home()` where a test needs `HOME`. A test must never create anything under the real `~`.

## Calibration: assert whole values

Compare every argv, `Result`, problem list and note whole with `assert_eq!`. Do not use `contains`, `starts_with`, `is_err()` alone or `assert!(a && b)`.

## Tests (named)

1. `clone_args_put_the_repo_first`, in `src/shell/sbx_clone.rs`. The argv `["create", "--name", "n", "--no-progress", "shell"]`, with repo `/r` and mounts `["/m:/mnt/m:ro"]`, becomes exactly `[…, "--clone", "shell", "/r", "/m:/mnt/m:ro"]`.
2. `clone_applies_only_to_a_kept_sandbox`, in `src/daemon/executor/sbx_clone.rs`. A profile cloning an existing temp directory gives `Ok(None)` for `de-ghost-x`, `de-shell-0123456789ab` and `de-run-x`, and `Ok(Some(<canonical>))` for `de-shell-keep-web`.
3. `a_missing_or_refused_clone_is_an_error`, in `src/daemon/executor/sbx_clone.rs`: a missing path gives the whole `does not exist` error, and `home` itself gives `clone <c>: <refused_mount's reason>`, whole.
4. `clone_needs_keep_and_a_local_profile`, in `src/config/sandbox_template.rs`, with each list whole:
   - cloud + clone gives the cloud message only;
   - local without keep gives the keep message;
   - keep + `src/x` gives the path message;
   - no keep + `src/x` gives both, keep first;
   - keep + `~/src/x` gives `[]`.
5. `create_with_clones_the_profiles_repo`, in `src/daemon/executor/sbx_lifecycle_tests.rs`.
   - Setup: a kept name `de-shell-keep-web`, a profile with `keep = true`, `clone` set to a temp repo directory, and one read-only mount.
   - The recorded create argv is the whole expected vec.
   - No scratch workspace directory exists for the name afterwards; compare `workspace_dir(name).exists()` with `false`.
6. `create_with_ignores_clone_for_other_sandboxes`, in the same file: the same profile under `de-ghost-x` gives a create argv with no `--clone`, compared whole.
7. `kept_notes_name_the_clone`, in `shell_sandbox.rs`: the reused and the new kept note, each with a clone, as whole strings.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. `clone_for` ignores `is_kept_sandbox` → `clone_applies_only_to_a_kept_sandbox` fails.
2. Append the repo after the mounts → `clone_args_put_the_repo_first` fails.
3. Drop the clone-without-keep Error → `clone_needs_keep_and_a_local_profile` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–6.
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
   for p in "clone_args_put_the_repo_first:src/shell/sbx_clone.rs" "clone_applies_only_to_a_kept_sandbox:src/daemon/executor/sbx_clone.rs" "a_missing_or_refused_clone_is_an_error:src/daemon/executor/sbx_clone.rs" "clone_needs_keep_and_a_local_profile:src/config/sandbox_template.rs" "create_with_clones_the_profiles_repo:src/daemon/executor/sbx_lifecycle_tests.rs" "create_with_ignores_clone_for_other_sandboxes:src/daemon/executor/sbx_lifecycle_tests.rs" "kept_notes_name_the_clone:src/daemon/executor/shell_sandbox.rs"; do t=${p%%:*}; f=${p#*:}; test -f $f && grep -qE "fn $t\b" $f || echo "missing: $t"; done
   ```
2. `sed -n '/pub struct SandboxProfile {/,/^}/p' src/config/sandbox.rs | grep -cE 'pub clone: Option<String>'` prints `1`.
3. `for f in src/shell/sbx_clone.rs src/daemon/executor/sbx_clone.rs src/config/sandbox_template.rs src/daemon/executor/sbx_lifecycle_tests.rs src/daemon/executor/shell_sandbox.rs; do git diff 06332998 -- $f | grep -E '^\+' | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'; done` prints `0` five times. (The new files show in `git diff` only once they are added; run it after `git add -N` or after the commit with `06332998..HEAD`.)
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- `clone` for ghosts, chats, `run_sandbox` or trials.
- Fetching for the user, or a fetch tool.
- Checking at load that the path is a Git repository; sbx refuses it at create, as measured.

## Update Log

### Update — 2026-12-17 09:56 (started)

Work on phase 12a has begun: the phase status flipped to `in-progress`, and the
edit order is the shell argv helper first, then the profile key and checks,
the resolution, the create branch, and the note.

