# Phase 11a — sbx-template-profile: the profile's `template` and `pull`, and the template argv and parser

**Milestone:** M50 — Live sandboxes
**Status:** done
**Drafted:** 2026-12-17 (facts checked against `d01b765e`)
**Depends on:** none
**Estimated diff:** about +400 lines: two profile keys, one check module, one pure sbx module, one create hook, about eleven tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).
- 2026-12-17 — review: bounced (bug-11a-1 the template check refuses tags the goal-2 regex accepts — `my_env:v1`, `ghcr.io/o/x`, `a/b`; bug-11a-2 `a_bad_template_profile_is_a_config_error` picks each diagnostic with `find` instead of comparing the whole list). Status `in-progress`.
- 2026-12-17 — the bounce taken over by the architect (1d6c0733); done.

## Goal

A profile can build its sandbox from a **saved sbx template** (`template`) and choose the image pull policy (`pull`). This phase also adds the pure `sbx template` argv builders and the `template ls --json` parser that phase 11c's `save_template` tool uses.

1. **The keys**, on `SandboxProfile` (`src/config/sandbox.rs`), each `#[serde(default)]` and each with a doc comment:
   - `template: Option<String>`: a local sbx template tag such as `my-env:v1`, made with `sbx template save`.
   - `pull: Option<String>`: `always`, `missing` or `never`. Unset means `never` with a template and `missing` without one; `missing` is today's hard-coded value.
2. **The checks** go in a new `src/config/sandbox_template.rs`, which is pure, as `sandbox_env.rs` is. `diagnostics()` reports them at `sandbox.profile.<p>.template` / `.pull` through a third producer pair, `template_warnings` / `template_warnings_matching`.
   - The **producer returns each problem's severity**, so the classification never reads message text (phase 10a's bug-10a-2). The pair returns `(profile, key, message, Severity)`.
   - The exact messages are below; `<p>` is the profile name.
   - **Error**, a template that is not `^[a-z0-9][a-z0-9._/-]*(:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?$`: `[sandbox] profile.<p> template "<t>": an image tag, such as my-env:v1`
   - **Error**, a pull that is not one of the three: `[sandbox] profile.<p> pull "<x>": one of always, missing, never`
   - **Warning**, `pull = "always"`: `[sandbox] profile.<p> pull "always": sbx reaches the registry on every create, which fails while the OS keychain is locked`
   - **Error**, a cloud profile with a template: `[sandbox] profile.<p> template: a cloud sandbox is not built from a local template`
   - **Error**, a cloud profile with a pull: `[sandbox] profile.<p> pull: a cloud sandbox takes no pull policy`
   - The order is template, then pull. A cloud profile reports only the cloud message for each key it sets.
3. **The pure sbx side**, in a new child module `src/shell/sbx_template.rs`, re-exported from `src/shell/sbx.rs` as `sbx_env` is:
   - `template_save_args(name, tag)` → `["--no-input", "template", "save", <name>, <tag>]`. These are local sandboxes only, so no `cloud_first`.
   - `template_ls_args()` → `["template", "ls", "--json"]`
   - `template_rm_args(tag)` → `["template", "rm", "--force", <tag>]`
   - `parse_template_ls_json(&str) -> Option<Vec<TemplateImage>>`, where `TemplateImage { repository: String, tag: String, id: String, created_at: String, size: u64, flavor: Option<String> }`. It ignores unknown keys, needs `repository` and `tag`, gives `None` on unparseable JSON and `Some(vec![])` for `[]`.
   - `TemplateImage::short_ref()`: `<repository>:<tag>`, with a leading `docker.io/library/` removed. `docker.io/library/m50-probe-tpl` + `v1` gives `m50-probe-tpl:v1`; `ghcr.io/o/x` + `v2` gives `ghcr.io/o/x:v2`.
   - `apply_template_args(argv: &mut Vec<String>, template: Option<&str>, pull: Option<&str>)` does two things. First, it sets the value after the argv's existing `--pull` to the effective policy (goal 1); a cloud argv has no `--pull` and is left alone. Second, when `template` is `Some`, it inserts `-t <template>` **before the workload** (the last element).
4. **The create hook.** `create_with` (`src/daemon/executor/sbx_lifecycle.rs`) calls `sbx::apply_template_args(&mut argv, profile.template.as_deref(), profile.pull.as_deref());` as **one line, before** the `insert_env_args` call. The flags then come in the order `-t …`, `-e …`, `--env-file …`, `-p …`, then the workload.

## You have 1200 turns (max_turns). Use them efficiently.

**Make your first edit by turn 5.** Everything is named below, so do not survey the tree.

**Edit order:**
1. `src/shell/sbx_template.rs` with its tests, plus the re-export.
2. `src/config/sandbox_template.rs` with its tests.
3. The two fields, the `diagnostics()` producer pair and its tests, and every `SandboxProfile { … }` literal the compiler names.
4. The create hook and its test.
5. Bless the config reference.

**Finish.** When the gates pass and the evidence is pasted, commit and call `complete` at once. Do not go on reading unrelated code: phase 10a's run finished its work and then stalled on 100 read-only turns.

## Facts (checked at drafting)

1. **Measured**, `tests/fixtures/sbx/v0.56.0/README.md`, last section. The fixtures are `template-ls-one.json` (with `flavor`), `template-ls-kit-src.json` (without), `template-save-stdout.txt`, `create-template-missing-stderr.txt` and `stop-stdout.txt`.
   - `create -t <tag> --pull never` builds from the saved snapshot.
   - A missing template fails the create with `image "<tag>" is not cached locally and pull_policy=never`.
   - Saving needs a stopped sandbox (phase 11c).
2. **The analogues.** `create_args` (`src/shell/sbx.rs`, around line 160) pushes `"--pull", "missing"` in the `CreateShape::Local` arm. `insert_publish_args` / `insert_env_args` are the insert-before-the-workload helpers. `sandbox_env.rs` is the check module, and `SandboxConfig::env_warnings` / `env_warnings_matching` (`src/config/sandbox.rs`) are the producer pair to mirror, plus a severity. `create_with_sets_the_profiles_environment` is the create test to copy.
3. **Caps.** `src/config/sandbox.rs` (871), `src/daemon/executor/sbx_lifecycle.rs` (803) and `src/shell/sbx.rs` are allowlisted.
   - A file the gate names gets its line raised to **the count the gate reports** (set it to `1`, run `cargo test --test hygiene`, read the number; never `wc -l`), with a `# M50 11a — <why>` comment.
   - The hook must stay one line in `sbx_lifecycle.rs`, and all logic goes in the new modules.
4. **The config reference.** After the fields exist, run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once. Commit `assets/memory/knowledge/config-reference.md` with the work. Add no `x-reload`.
5. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.

## Calibration: assert whole values

Compare every argv, `Vec<TemplateImage>`, message and `(severity, path, message)` list whole with `assert_eq!`. Do not use `contains`, `starts_with`, `is_err()` alone, `<=` bounds or `assert!(a && b)`.

## Tests (named)

In `src/shell/sbx_template.rs`'s tests:
1. `template_argv_builders`: the three builders, whole.
2. `template_ls_parses_the_captured_shapes`: both fixtures and `[]`, as whole `Vec<TemplateImage>`s.
3. `template_ls_rejects_garbage`: `"not json"` and `[{"tag":"v1"}]` (no repository) each give `None`.
4. `a_short_ref_drops_the_default_registry`: the two goal-3 examples.
5. `template_args_set_the_pull_policy_and_the_tag`: the argv is `["create", "--name", "n", "--no-progress", "--pull", "missing", "--memory", "1g", "shell"]`. Check four inputs, each whole:
   - `(Some("my-env:v1"), None)` gives `never`, plus `-t my-env:v1` before `shell`.
   - `(None, Some("always"))` gives `always` and no `-t`.
   - `(None, None)` leaves the argv unchanged.
   - `(Some("my-env:v1"), Some("missing"))` gives `missing` plus the `-t`.
6. `a_cloud_argv_keeps_no_pull`: on a `--cloud create …` argv with no `--pull`, the call with `(None, Some("never"))` leaves the argv unchanged.

In `src/config/sandbox_template.rs`'s tests:

7. `template_tags_are_image_refs`: `my-env:v1`, `ghcr.io/o/x:v2` and `plain` pass; `My-Env:v1`, `a b` and `:v1` give the whole message.
8. `pull_is_one_of_three`: the three pass, with `always` also giving the Warning; `sometimes` gives the whole Error.
9. `a_cloud_profile_takes_no_template_or_pull`: both cloud messages, in order.

In `src/config/sandbox.rs`'s tests:

10. `a_bad_template_profile_is_a_config_error`: a profile with `template = "Bad Tag"` and `pull = "always"` gives exactly `[(Error, …template, …), (Warning, …pull, …)]`, whole.

In `src/daemon/executor/sbx_lifecycle_tests.rs`:

11. `create_with_builds_from_the_profiles_template`: a profile with `template = "my-env:v1"` and `env = {A: "1"}`. The recorded create argv is the whole expected vec: `--pull never`, and `-t my-env:v1 -e A=1` just before the workload.

Changed at the bounce:

- (bug-11a-1) Test 7, `template_tags_are_image_refs`, also passes `my_env:v1`, `ghcr.io/o/x` and `a/b`: a template is an Error exactly when it does not match the goal-2 regex. See [bug-11a-1](bugs/bug-11a-1.md).
- (bug-11a-2) Test 10, `a_bad_template_profile_is_a_config_error`, compares the whole `(severity, path, message)` list `diagnostics()` returns with `assert_eq!`, no `find`. See [bug-11a-2](bugs/bug-11a-2.md).

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Default the pull to `missing` even with a template → `template_args_set_the_pull_policy_and_the_tag` fails.
2. Insert `-t` after the workload → `template_args_set_the_pull_policy_and_the_tag` fails.
3. Classify the `pull "always"` problem as an Error → `a_bad_template_profile_is_a_config_error` fails.
4. (bounce) Make the template check refuse `_` in the name again → `template_tags_are_image_refs` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from goals 1–4.
2. **Implement.** Follow the edit order above.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and **each mutation's `FAILED` test name with its `test result:` line, pasted rather than described**.
5. **Finish.** Commit, then call `complete`.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/shell/sbx_template.rs && test -f src/config/sandbox_template.rs && for t in template_argv_builders template_ls_parses_the_captured_shapes template_ls_rejects_garbage a_short_ref_drops_the_default_registry template_args_set_the_pull_policy_and_the_tag a_cloud_argv_keeps_no_pull; do grep -qE "fn $t\b" src/shell/sbx_template.rs || echo "missing: $t"; done; for t in template_tags_are_image_refs pull_is_one_of_three a_cloud_profile_takes_no_template_or_pull; do grep -qE "fn $t\b" src/config/sandbox_template.rs || echo "missing: $t"; done; grep -qE "fn a_bad_template_profile_is_a_config_error\b" src/config/sandbox.rs || echo "missing: a_bad_template_profile_is_a_config_error"; grep -qE "fn create_with_builds_from_the_profiles_template\b" src/daemon/executor/sbx_lifecycle_tests.rs || echo "missing: create_with_builds_from_the_profiles_template"` prints nothing.
2. `sed -n '/pub struct SandboxProfile {/,/^}/p' src/config/sandbox.rs | grep -cE 'pub (template|pull): '` prints `2`.
3. `grep -c 'contains(' src/config/sandbox.rs` prints the same number before and after the phase. Record both counts in the Update Log. No new message-text classification.
4. `for f in src/shell/sbx_template.rs src/config/sandbox_template.rs; do sed -n '/mod tests/,$p' $f | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'; done` prints `0` twice.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
6. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).
7. (bug-11a-1) `bash -c "sed -n '/fn template_tags_are_image_refs/,/^    }/p' src/config/sandbox_template.rs | grep -oE '\"(my_env:v1|ghcr\\.io/o/x|a/b)\"' | sort -u | wc -l"` prints `3`. Today it prints `0`.
8. (bug-11a-2) `bash -c "sed -n '/fn a_bad_template_profile_is_a_config_error/,/^}/p' src/config/sandbox.rs | grep -c '\\.find('"` prints `0`. Today it prints `2`.

## Out of scope

- `keep` (phase 11b) and the `save_template` tool (phase 11c).
- Cloud templates.
- Checking at load that the template exists; the create fails, as measured.

## Update Log

### Update — 2026-12-17 07:12 (started)

Work has begun: the phase status is `in-progress`. Edit order 1–4 is under
way — `src/shell/sbx_template.rs` (argv builders, parser, `short_ref`,
`apply_template_args`, six tests), `src/config/sandbox_template.rs` (the
`profile_template_problems` producer with per-problem severity, three
tests), the `template` / `pull` keys on `SandboxProfile`, the
`template_warnings` / `template_warnings_matching` producer pair on
`SandboxConfig`, the one-line `apply_template_args` hook in `create_with`,
and the create test.

### Update — 2026-12-17 07:35 (end-to-end verification)

Baseline recorded before the work (2026-12-17 07:12):

- `grep -c 'contains(' src/config/sandbox.rs` → **29** (before)
- `sbx ls --json` → `[]` (before)

Acceptance criteria, each run from `bash -c '…'` after all gates:

1. Named files and tests present — command printed nothing (exit 0), so
   every `fn <name>` the criterion greps for exists.
2. `sed -n '/pub struct SandboxProfile {/,/^}/p' src/config/sandbox.rs |
   grep -cE 'pub (template|pull): '` → **2**.
3. `grep -c 'contains(' src/config/sandbox.rs` → **29** (after), equal to
   the 29 before: no new message-text classification. The template
   diagnostics classify by equality with the producer's messages plus the
   producer's own severity, as phase 10a's bug-10a-2 requires.
4. `for f in src/shell/sbx_template.rs src/config/sandbox_template.rs; do
   sed -n '/mod tests/,$p' $f | grep -cE 'starts_with\(|\.contains\(|is_err\(\)'; done`
   → `0` and `0`.
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → **0**
   (full run: 4876 passed, 0 failed across all targets).
6. `sbx ls --json` after the full test run → `[]` (unchanged).

Gates:

- `cargo fmt --all -- --check` — clean.
- `cargo build` — zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean.
- `cargo test` — 4876 passed, 0 failed; the only failing-test count line
  is `0`.
- Hygiene: `src/config/sandbox.rs` raised to 936 and
  `src/daemon/executor/sbx_lifecycle.rs` to 808 in
  `tests/hygiene_allowlist.txt`, with `# M50 11a — …` comments; both are
  the counts the gate reported.
- Config reference: `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib --
  config::reference::` re-blessed
  `assets/memory/knowledge/config-reference.md` (two new rows,
  `sandbox.profile.<name>.template` and `.pull`, no `x-reload` added);
  the plain run then passed 5/5.

Mutation checks (each run once, then the original line restored):

1. Default the pull to `missing` even with a template
   (`Some(_) | None if template.is_some() => "missing"`):
   `test shell::sbx_template::tests::template_args_set_the_pull_policy_and_the_tag ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4707 filtered out; finished in 0.00s`
2. Insert `-t` after the workload (dropped the pop/re-push around the
   `-t` insert):
   `test shell::sbx_template::tests::template_args_set_the_pull_policy_and_the_tag ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4707 filtered out; finished in 0.00s`
3. Classify the `pull "always"` problem as an Error
   (`Severity::Warning` → `Severity::Error` in the producer):
   `test config::sandbox::a_bad_template_profile_is_a_config_error ... FAILED`
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4707 filtered out; finished in 0.00s`

Positive control: mutation 1 shows the template-argv test fails when the
effective-pull line is wrong — the suite can fail, so its pass is
informative; the `sbx ls --json` `[]` before/after pair shows the daemon
state was real and unchanged.

### Update — 2026-12-17 07:53 (complete, server-authored)

**Summary:** Phase 11a is implemented and committed (`7bfe3bba`): `SandboxProfile` gains `template` and `pull` (both `#[serde(default)]`, doc-commented); a new pure `src/config/sandbox_template.rs` produces each problem with its severity (Error/Warning per the spec's exact messages, cloud-only messages per key, template-then-pull order) and `SandboxConfig::diagnostics()` reports them at `sandbox.profile.<p>.template`/`.pull` through the `template_warnings`/`template_warnings_matching` pair; a new pure `src/shell/sbx_template.rs` (re-exported from `shell::sbx`) ships `template_save_args`/`template_ls_args`/`template_rm_args`, `parse_template_ls_json` + `TemplateImage::short_ref`, `effective_pull`, and `apply_template_args`; `create_with` applies it as one line before `insert_env_args`, so the create flags come out `-t …, -e …, --env-file …, -p …, workload`. The config reference was re-blessed (two new rows, no `x-reload`), and the hygiene allowlist was raised to the gate-reported counts (936 / 808) with `# M50 11a` comments.

**Notes for review**

- All gates pass: `cargo fmt --all -- --check`, `cargo build` (zero warnings), `cargo clippy --all-targets --all-features -- -D warnings`, and `cargo test` (4876 passed, 0 failed; `grep 'test result' | grep -vc 'ok\.'` → 0).
- End-to-end: acceptance criteria 1–6 all verified against the real artifacts (criterion 3's `contains(` count stayed at 29 before/after; `sbx ls --json` printed `[]` before and after the full test run). All three mutation checks ran once and each made its named test FAIL, pasted in the phase Update Log.
- One adaptation: `pull_is_one_of_three` iterates `missing`/`never` in the "passes" loop rather than all three — `always` necessarily also yields the Warning, so asserting it empty would contradict the same test's Warning assertion; `always` is still covered as the Warning case. The hygiene cap for `sbx_lifecycle.rs` grew by 5 lines (803 → 808) rather than the spec's one-line hook alone because the hook line and its long-form wrapping exceeded the old cap; all logic stays in the new modules.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 17.63s


LINT
    Checking daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 20.63s


TEST
he_server ... ok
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


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_skips_test_only_items ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.52s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.21.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 8.65s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-9a8ec87f6f1f8559)
kill: (1787138): No such process
kill: (-1787817): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-5a6da90ab1e9eb31)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-d8baf12065177406)
     Running tests/config_cli.rs (target/debug/deps/config_cli-ec2d314637a4a563)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-ad4628facc5476c7)
     Running tests/hygiene.rs (target/debug/deps/hygiene-0e6baf80ccd0dbb0)
     Running tests/integration.rs (target/debug/deps/integration-db1f6e4aac01a0a2)
     Running tests/isolation.rs (target/debug/deps/isolation-e06ea5daa164d46a)
     Running tests/layering.rs (target/debug/deps/layering-dd18a88da4d6e563)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-f0aeef2cfcb5675f)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-88f46071eb83187d)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-895a4dd179b8837f)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-b6f05e3d9fa01db1)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-a11c0763e605e87f)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-240594a888a7be78)
   Doc-tests daemoneye

```

**Files changed:**

- `assets/memory/knowledge/config-reference.md` — +2 -0
- `docs/dev/milestones/M50-live-sandboxes/phase-11a-sbx-template-profile.md` — +72 -0
- `src/config/mod.rs` — +1 -0
- `src/config/sandbox.rs` — +122 -0
- `src/config/sandbox_template.rs` — +191 -0
- `src/daemon/executor/sbx_lifecycle.rs` — +5 -0
- `src/daemon/executor/sbx_lifecycle_tests.rs` — +57 -0
- `src/shell/mod.rs` — +1 -0
- `src/shell/sbx.rs` — +4 -0
- `src/shell/sbx_template.rs` — +326 -0
- `tests/hygiene_allowlist.txt` — +6 -2

**Commit:** 7bfe3bba70717e406311b63a012928704688fe08

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-17 (bounced)

The run completed and committed the phase (7bfe3bba feat; 6af492dc the server-authored bookkeeping). `git status --short` was clean.

Gates were re-run once each at `6af492dc`:
- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: exit 0.
- `cargo clippy --all-targets --all-features -- -D warnings`: exit 0.
- `cargo test`: 16 `test result:` lines, all `ok.` (lib `4698 passed; 0 failed; 10 ignored`).
- `sbx ls --json` printed `[]` before and after the test run.
- The real-HOME leak check (`find ~/.daemoneye -newer /tmp/claude-m50-p11a-marker …`) printed nothing.

The three spec mutation checks were re-run as the doc words them:
1. Defaulting the pull to `missing` with a template: `template_args_set_the_pull_policy_and_the_tag ... FAILED`, `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4707 filtered out`.
2. Inserting `-t` after the workload: `template_args_set_the_pull_policy_and_the_tag ... FAILED`, same result line.
3. Classifying `pull "always"` as an Error: `config::sandbox::a_bad_template_profile_is_a_config_error ... FAILED`, same result line.

Criteria 1–6 hold (criterion 3: `contains(` is 29 at `446b3aa9` and 29 now). The allowlist counts `sandbox.rs 936` and `sbx_lifecycle.rs 808` are exactly what the gate measures (set to `1` and re-read), with an `M50 11a` reason. The 5-line hook is rustfmt's wrap of the one call.

Held:
- Severity comes from the producer: `profile_template_problems` returns `(key, message, Severity)`, and `diagnostics()` finds the problem by message equality and takes the producer's severity, as the env pair does. No message-text classification.
- `pull_is_one_of_three` asserts `always` whole as exactly `[(pull, <Warning message>, Warning)]`: it passes (no Error) and warns.
- `effective_pull`: an explicit pull wins, unset gives `never` with a template and `missing` without (probe: `(None,None)` → missing, `(Some,None)` → never, `(Some,always)` → always).
- `apply_template_args` leaves a cloud argv (no `--pull`) alone. `-t` lands before the workload, and before the `-e` that `insert_env_args` adds after it (the create test's whole argv).
- `parse_template_ls_json` gives the whole expected vec for both fixtures, `Some([])` for `[]`, `None` for garbage and for an entry with no `repository` (probe).
- Cloud profiles give only the two cloud messages, in order (probe, with `pull = "always"` too).
- The config reference is blessed and committed (two rows, no `x-reload`).
- No new `unwrap`, `expect`, `panic!`, `#[allow]` or `TODO` in production code (the two `panic!` are inside test 10's `unwrap_or_else`).

Note, not filed: `parse_template_ls_json` also needs `id`, `created_at` and `size` (the spec's struct has them non-optional); sbx v0.56.0 always prints them.

Bounced on:
- [bug-11a-1](bugs/bug-11a-1.md) (major): `template_tag_is_valid` (`src/config/sandbox_template.rs:9-37`) leaves `_` out of the name (line 32) and refuses a slashed name with no tag (line 36). A probe gave Error for `my_env:v1`, `ghcr.io/o/x`, `a/b` and `a__b:v1`, all of which match the goal-2 regex. An Error refuses the config at load and the reload whole.
- [bug-11a-2](bugs/bug-11a-2.md) (minor): `a_bad_template_profile_is_a_config_error` picks each diagnostic with `find` (`src/config/sandbox.rs:1327`, `:1350`) instead of comparing the whole list, so a duplicate, extra or reordered diagnostic would pass. A probe showed the list is exactly the two entries today.

The changed tests 7 and 10, mutation check 4 and acceptance criteria 7–8 carry the outstanding work.

### Review verdict — 2026-12-17 (after takeover)

- **Verdict:** escalated
- **Bounces:** 1, with two bugs, both small and taken over per the PE's standing rule:
  - bug-11a-1: the tag check was stricter than the spec's regex.
  - bug-11a-2: the config-error test looked up each diagnostic with `.find` instead of comparing the whole list.
- **Executor:** GLM-5.3-Flash built the phase in 156 turns; Claude Code (architect) fixed the bounce in 1d6c0733.
- **Scope deviations:** none left. The 5-line create hook is rustfmt's wrapping. The allowlist counts `sandbox.rs 936` and `sbx_lifecycle.rs 808` are the gate's measured counts.
- **Fixes:**
  - bug-11a-1: `template_tag_is_valid` allows `_` in the name, and a name containing `/` no longer needs a `:tag`.
  - bug-11a-2: `a_bad_template_profile_is_a_config_error` now compares the whole `(severity, path, message)` list.
- **Evidence:**
  - Gates: `cargo fmt --all -- --check` exit 0; clippy `-D warnings` clean; `cargo test` gave 16 `test result:` lines, all `ok.`, with the lib at `test result: ok. 4698 passed; 0 failed; 10 ignored`.
  - `sbx ls --json` printed `[]` before and after; the real-HOME leak `find` printed nothing.
  - Criterion 7 prints `3`, criterion 8 prints `0`, criterion 3 prints `29`, and criterion 4 prints `0` twice.
  - Mutation 4 (refuse `_` again) gave `template_tags_are_image_refs ... FAILED` with `test result: FAILED. 0 passed; 1 failed`.
  - Mutation 3 (classify `always` as an Error) gave `a_bad_template_profile_is_a_config_error ... FAILED` with `test result: FAILED. 0 passed; 1 failed`.
- **Calibration:** a spec regex needs passing examples that exercise each character class and each optional part (`_`, `/` without a tag). Six examples left two branches untested.
