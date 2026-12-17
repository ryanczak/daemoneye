# Phase 11a — sbx-template-profile: the profile's `template` and `pull`, and the template argv and parser

**Milestone:** M50 — Live sandboxes
**Status:** todo
**Drafted:** 2026-12-17 (facts checked against `d01b765e`)
**Depends on:** none
**Estimated diff:** about +400 lines: two profile keys, one check module, one pure sbx module, one create hook, about eleven tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-17 — drafted (todo).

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

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Default the pull to `missing` even with a template → `template_args_set_the_pull_policy_and_the_tag` fails.
2. Insert `-t` after the workload → `template_args_set_the_pull_policy_and_the_tag` fails.
3. Classify the `pull "always"` problem as an Error → `a_bad_template_profile_is_a_config_error` fails.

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
