# Phase 12b — sbx-cloud-extras: the cloud profile's `platform` and `volumes`

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (facts checked against `73d0dbfa`)
**Depends on:** none
**Estimated diff:** about +220 lines: two cloud keys, their checks, the plan fields, two create flags, about five tests
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-17 — drafted (todo).
- 2026-12-17 — started.

### Update — 2026-12-17 (started)

Work on the cloud profile's `platform` and `volumes` keys has begun: fields,
checks, key-path splitting, plan fields, and create flags, in that order.

## Goal

A cloud profile (`[sandbox.profile.<p>.cloud]`) can choose the cloud sandbox's **platform** and attach existing **persistent cloud volumes**.

1. **The keys.** `CloudProfile` (`src/config/sandbox.rs`) gains two fields, each `#[serde(default)]` with a doc comment:
   - `platform: Option<String>`: `linux/amd64` or `linux/arm64`. Unset leaves the choice to sbx's server.
   - `volumes: Vec<String>`: `NAME:/MOUNTPATH`, each an existing cloud volume made with `sbx --cloud volume create`. The doc comment says that sbx calls volumes experimental, and that when two sandboxes mount one volume, the last to exit overwrites it.
2. **The checks**, appended to `profile_template_problems` (`src/config/sandbox_template.rs`), after `clone`. Both are Errors, and both apply only when the profile has a `cloud` table.
   - A bad platform: key `cloud.platform`, message `[sandbox] profile.<p> cloud.platform "<x>": linux/amd64 or linux/arm64`.
   - A bad volume, one problem per bad entry in order: key `cloud.volumes`, message `[sandbox] profile.<p> cloud.volumes "<v>": NAME:/path — a volume name (lowercase letters, digits, - and _) and an absolute path other than /`.
   - A valid volume is `<name>:<path>`, split at the first `:`. The name matches `^[a-z0-9][a-z0-9_-]*$`. The path starts with `/`, is not `/`, and contains no `:`.
3. **The key path.** The diagnostics loop in `src/config/sandbox.rs` builds each producer key into the `KeyPath`. It must split the key on `.` into one segment each, so `cloud.platform` becomes the path `sandbox.profile.<p>.cloud.platform`. The one-segment keys used today (`template`, `pull`, `keep`, `clone`) are unchanged by that.
4. **The plan.** `CloudPlan` (`src/shell/sbx.rs`) gains `platform: Option<String>` and `volumes: Vec<String>`, and `cloud_plan` copies them from the profile. The compiler names every other `CloudPlan { … }` literal: give each `platform: None, volumes: Vec::new()`.
5. **The create.** In `create_args`' `CreateShape::Cloud` arm, after `--memory <m>`, append `--platform <x>` when it is set, then `-v <volume>` for each volume, in order.

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** The first edit is the two `CloudProfile` fields.

**Iterate with targeted runs**, such as `cargo test --lib -- cloud`. Run the full `cargo test` **once**, at the end, piped through `| grep -E "test result|FAILED|panicked"`.

**Finish.** When the gates pass, commit and call `complete` at once.

## Facts (checked at drafting)

1. **sbx v0.56.0's `sbx --cloud create --help`**, quoted:
   - `--platform string`: "Target platform: linux/amd64 or linux/arm64 (cloud only). … With --template, omitting it inherits the template platform. With a sandbox kit, the kit's template is built for this platform and cached apart from other platforms; omitting it keeps the server's choice."
   - `-v, --volume stringArray`: "(Experimental) Attach an existing persistent volume, NAME:MOUNTPATH (cloud only, experimental; repeatable)"
   - `sbx volume --help`: "With --cloud, volumes belong to your cloud account. … Data is saved as a snapshot when a sandbox exits, not continuously synced. If multiple sandboxes mount the same volume concurrently, the last sandbox to exit wins and its snapshot overwrites the others."
2. **No billable measurement in this phase.** A cloud create bills, so the live cloud contract at the milestone close exercises these flags. The unit tests pin the argv.
3. **The analogues.**
   - The `cloud_plan` and `create_args` cloud tests are in `src/daemon/executor/sbx_tests.rs` (search `CreateShape::Cloud(CloudPlan`) and `sbx_create_tests.rs`.
   - `clone_needs_keep_and_a_local_profile` is the check test to copy.
   - `a_bad_template_profile_is_a_config_error` (`src/config/sandbox.rs`) is the diagnostics-path test to copy.
4. **Caps.**
   - Already allowlisted: `src/config/sandbox.rs` (960), `src/shell/sbx.rs` (947) and `src/daemon/executor/sbx_tests.rs` (2540, test lines).
   - A file the gate names gets its line raised to **the count the gate reports**: set it to `1`, run `cargo test --test hygiene` and read the number; never use `wc -l`. Add a `# M50 12b — <why>` comment.
5. **The config reference.** Run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once. Commit `assets/memory/knowledge/config-reference.md` with the rest.
6. **The lint-fix hook** deletes imports that only tests use, so import test-only items inside `mod tests`.

## Calibration: assert whole values

Compare every argv, plan, problem list and `(severity, path, message)` list whole with `assert_eq!`. Do not use `contains`, `starts_with`, `is_err()` alone or `assert!(a && b)`.

## Tests (named)

1. `cloud_platform_and_volumes_are_checked`, in `sandbox_template.rs`. Each problem list is compared whole:
   - A cloud profile with `platform = "linux/arm64"` and `volumes = ["cache:/cache", "a_b-1:/data/x"]` gives `[]`.
   - `platform = "arm64"` gives the platform Error.
   - `volumes = ["Cache:/c", "cache", "cache:rel", "cache:/", "cache:/a:b"]` gives five volume Errors, in that order.
2. `local_profiles_ignore_cloud_only_keys`, in `sandbox_template.rs`: a profile with no `cloud` table gives `[]`, whatever its `cloud` defaults are. (`platform` and `volumes` live in `CloudProfile`, so a local profile cannot hold them; this test pins that a default `SandboxProfile` gives `[]`.)
3. `a_bad_cloud_platform_is_a_config_error_at_its_key`, in `src/config/sandbox.rs`: `diagnostics()` for a cloud profile `p` with `platform = "arm64"` is exactly `[(Error, "sandbox.profile.p.cloud.platform", <message>)]`.
4. `the_cloud_plan_carries_platform_and_volumes`, in `sbx_tests.rs`: `cloud_plan` of a profile with both set is the whole `Some(CloudPlan { … })`.
5. `a_cloud_create_sends_platform_and_volumes`, in `sbx_tests.rs`. The `create_args` of a `de-cloud-x` name with `platform` set and two volumes is the whole argv, with `--platform linux/arm64 -v cache:/cache -v data:/data` right after `--memory`. The same call with neither set is the whole argv with neither flag.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Drop the volumes from `create_args` → `a_cloud_create_sends_platform_and_volumes` fails.
2. Build the key path without splitting on `.` → `a_bad_cloud_platform_is_a_config_error_at_its_key` fails.
3. Accept a volume path of `/` → `cloud_platform_and_volumes_are_checked` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–5.
2. **Implement.** Follow goals 1–5 in order.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line, **pasted rather than described**.
5. **Finish.** Commit, then call `complete`.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. Every named test exists. This prints nothing:
   ```
   for p in "cloud_platform_and_volumes_are_checked:src/config/sandbox_template.rs" "local_profiles_ignore_cloud_only_keys:src/config/sandbox_template.rs" "a_bad_cloud_platform_is_a_config_error_at_its_key:src/config/sandbox.rs" "the_cloud_plan_carries_platform_and_volumes:src/daemon/executor/sbx_tests.rs" "a_cloud_create_sends_platform_and_volumes:src/daemon/executor/sbx_tests.rs"; do t=${p%%:*}; f=${p#*:}; test -f $f && grep -qE "fn $t\b" $f || echo "missing: $t"; done
   ```
2. `sed -n '/pub struct CloudProfile {/,/^}/p' src/config/sandbox.rs | grep -cE 'pub (platform|volumes): '` prints `2`.
3. `for f in src/config/sandbox_template.rs src/config/sandbox.rs src/daemon/executor/sbx_tests.rs; do git diff 73d0dbfa -- $f | grep -E '^\+' | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'; done` prints `0` three times.
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Extending a running cloud sandbox's ttl (`sbx --cloud ttl +D`). This needs a billed measurement of `ttl --json` and goes to a follow-up issue at the close.
- Creating or listing cloud volumes.
- `--on-timeout` choices: the daemon keeps `delete`.
- Cloud templates.

## Update Log
