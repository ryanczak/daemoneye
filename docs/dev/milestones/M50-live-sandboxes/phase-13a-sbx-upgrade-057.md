# Phase 13a — sbx-upgrade-057: sbx v0.57.0, its captures, and the cloud size sent as `--type`

**Milestone:** M50 — Live sandboxes
**Status:** todo
**Drafted:** 2026-12-17 (facts checked against `6e4775fe` plus the new `tests/fixtures/sbx/v0.57.0/`)
**Depends on:** none
**Estimated diff:** about +350 lines: about nine capture tests, the `--type` change, the version pin, four doc lines
**Tags:** language=rust, kind=upgrade, size=m

## Status history

- 2026-12-17 — drafted (todo).

## Goal

sbx v0.57.0 (stable, 2026-12-16) is now installed on pinky, as both client and daemon. The architect captured its output in `tests/fixtures/sbx/v0.57.0/`. **Read its `README.md` first**: it lists every file, the command that made it, and what changed.

The local live contract already passes on v0.57.0 with only its version pin moved.

This phase does four things:

1. **The live contract pins v0.57.0.** In `tests/sbx_live.rs`, the version assert that says `"v0.56.0"` says `"v0.57.0"`. Nothing else in that file changes.
2. **Every parser reads the v0.57.0 captures.** Add one test per parser, next to its v0.56.0 twin where one exists. Each reads its files with `include_str!` from `tests/fixtures/sbx/v0.57.0/` and compares whole values (see Calibration). The v0.54.1, v0.55.0 and v0.56.0 tests stay.
   - `classify_preflight` accepts `version.txt` with `daemon-status-running.json` and returns `v0.57.0`.
   - `parse_ls_json`:
     - `ls-one.json` is one sandbox named `m57-probe-a`, running;
     - `ls-stopped.json` is the same name, stopped;
     - `ls-empty.json` is none.
   - `parse_policy_log` reads `policy-log-one-blocked.json` for `m57-probe-a` and returns both blocked hosts, `example.com:443` and `example.org:443`.
   - `parse_kit_validate` gives each `kit-validate-*` capture the same verdict as its v0.56.0 twin:
     - `valid` is valid;
     - `invalid-arg`, `required-arg`, `schema-error`, `undeclared-arg` and `missing` are each invalid, with a non-empty reason.
   - `parse_secret_ls`:
     - `secret-ls-sandbox.json` is one service secret (`github`) and one custom secret (env `DE_TEST_KEY`, target `httpbin.org`), both scoped `m57-probe-orphan`;
     - `secret-ls-empty.json` is none.
   - `parse_diagnose` reads `diagnose-daemon-running.json` and reports no failed check.
   - `parse_inspect_json` reads `inspect.json` (no ports) and `inspect-with-ports.json` (the ports `127.0.0.1:32768->8080/tcp4` and `127.0.0.1:18081->9090/tcp`).
   - `parse_port_ls_json`:
     - `port-ls-empty.json` is none;
     - `port-ls-two.json` is two ports;
     - `port-ls-after-repeat.json` is exactly one port, host 32768 → sandbox 8080, `tcp4`: a repeated publish reuses the binding.
   - `parse_template_ls_json` reads `template-ls-one.json` (`m57-probe-tpl:v1`, flavor `shell`) and `template-ls-kit-src.json` (no flavor).
3. **The cloud size goes to sbx as `--type`.** v0.57.0's `create --help` says: `--type string  Cloud sandbox type: included, micro, small, medium, large, xl (cloud only; cannot be combined with --cpus or --memory)`, and `Use --type included for the allocation provided by your account, or select a paid shape by name`.
   - **`CloudSize`** (`src/config/sandbox.rs`) gains `Included`, serialised as `"included"`, and documented as "the allocation your account includes". The default stays `Small`.
   - **`CloudPlan`** (`src/shell/sbx.rs`) replaces `cpus` and `memory` with `size: String`, which is `CloudSize::as_str()`. `cloud_plan` fills it.
   - **The cloud arm of `create_args`** sends `--type <size>` where it sends `--cpus <c> --memory <m>` today. That is the same position, before `--platform`. A local create is unchanged.
   - **`CLOUD_SHAPES`** (`src/config/sandbox.rs`) and its re-export in `sbx.rs` are removed, since `cloud_plan` is their only reader. Fix every doc comment that names `--cpus`/`--memory` for the cloud, including the `CloudPlan` and `create_args` docs and the `size` field doc.
   - The compiler names every `CloudPlan { … }` literal. Give each one `size`.
4. **The docs name v0.57.0.**
   - `README.md`: the requirements-table row and the § Sandbox sentence that say `v0.55.0` / `v0.55.0 or later` now say `v0.57.0`, because the cloud create needs `--type`.
   - The **Known limit** note says `(sbx v0.55.0 to v0.57.0)`. Local custom-secret injection was re-measured on v0.57.0 and still fails.
   - `assets/prompts/sre.toml`: the sentence `On sbx v0.55.0 and v0.56.0 a …` covers v0.57.0 the same way.
   - Nothing else in these files changes. Bless the config reference: run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once.

## You have 1200 turns (max_turns). Use them efficiently.

**Edit order. Your first file edit is step 1, by turn 8.**

1. The pin, in `tests/sbx_live.rs`.
2. The capture tests, one parser at a time. After each one, run `cargo test --lib -- <its name>`. A capture test may pass at once; say so if it does.
3. `--type` (goal 3), then fix every compile error the compiler names.
4. The docs, and the config reference.

Iterate with targeted runs. Run the full `cargo test` **once**, at the end, piped through `| grep -E "test result|FAILED|panicked"`. When the gates pass, commit, then call `complete`.

## Facts (checked at drafting)

- **`include_str!` paths are relative to the file that holds them.** Copy the depth from the v0.56.0 tests in the same file: `../../tests/…` from `src/shell/` and `src/cli/`, `../../../tests/…` from `src/daemon/executor/`. The v0.56.0 tests are:
  - `classify_preflight_accepts_the_captured_v0_56_0_outputs`, `parse_ls_json_reads_the_v0_56_0_captures`, `parse_policy_log_reads_the_v0_56_0_capture` and `parse_kit_validate_reads_the_v0_56_0_captures`, in `src/daemon/executor/sbx_tests.rs`;
  - `parse_secret_ls_reads_the_v0_56_0_capture` (`src/shell/sbx_secret.rs`);
  - `parse_diagnose_reads_the_v0_56_0_capture` (`src/cli/doctor_diagnose.rs`);
  - the `INSPECT` / `PORT_LS_*` constants in `src/shell/sbx_inspect.rs`'s tests;
  - `template_ls_parses_the_captured_shapes` (`src/shell/sbx_template.rs`).
- **The `secret` field** in `secret-ls-sandbox.json` holds a dummy value's prefix. Never assert on it, print it or copy it. `StoredSecret` has no value field, by design.
- **Do not run the live tests.** `tests/sbx_live.rs` and `tests/sbx_cloud_live.rs` are `#[ignore]`. The architect runs both at review; the cloud one bills.
- **Caps.**
  - Already allowlisted: `src/daemon/executor/sbx_tests.rs` (`test … 2654`), `src/shell/sbx.rs` (`file … 950`) and `src/config/sandbox.rs` (`file … 970`).
  - A file the gate names gets **its existing line raised**: never add a second line for a file. Use **the count the gate reports**: set the line to `1`, run `cargo test --test hygiene`, read the number. Never use `wc -l`.
  - A line that drops below its count is lowered the same way.
  - Add a `# M50 13a — <why>` comment next to the file's own history.
- **The lint-fix hook** deletes imports that only tests use, so put test-only imports inside the test module.
- **No new `#[allow]`**, and no `unwrap`/`expect` outside tests.
- **Do not use `sed -i`**; the executor refuses it.

## Calibration: assert whole values

- Compare every parsed result whole with `assert_eq!`: the whole `Vec`, struct or `Option`. Where a type does not derive `PartialEq`, compare a whole tuple of its fields.
- Do not use `contains`, `starts_with`, `is_some()` alone, `len()` alone or `assert!(a && b)` in a new test.
- A kit-validate "non-empty reason" is the one exception: compare the verdict whole, then `assert!(!reason.is_empty())`.

## Tests (named)

1. `classify_preflight_accepts_the_captured_v0_57_0_outputs`
2. `parse_ls_json_reads_the_v0_57_0_captures`
3. `parse_policy_log_reads_the_v0_57_0_capture`
4. `parse_kit_validate_reads_the_v0_57_0_captures`
5. `parse_secret_ls_reads_the_v0_57_0_capture`
6. `parse_diagnose_reads_the_v0_57_0_capture`
7. `parse_inspect_json_reads_the_v0_57_0_captures`
8. `parse_port_ls_json_reads_the_v0_57_0_captures`
9. `template_ls_parses_the_v0_57_0_captures`
10. `a_cloud_create_sends_the_size_as_type`, in `src/daemon/executor/sbx_tests.rs`. The whole `create_args` argv for a `de-cloud-x` name with size `medium` holds `--type medium`, with no `--cpus` or `--memory`.
11. `included_is_a_cloud_size`, in `src/config/sandbox.rs`. `cloud = { size = "included" }` loads as `CloudSize::Included`, and its `cloud_plan` is the whole `Some(CloudPlan { … size: "included" … })`.

The existing cloud create and cloud plan tests change their expected argv and plan to `--type` / `size`. Each stays a whole-value compare.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Send `--cpus 2 --memory 4g` after `--type` in the cloud arm → `a_cloud_create_sends_the_size_as_type` fails.
2. Map `Included` to `"small"` in `as_str` → `included_is_a_cloud_size` fails.
3. Point test 2's `ls-one.json` at `../v0.56.0/` → `parse_ls_json_reads_the_v0_57_0_captures` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed tasks from goals 1–4.
2. **Implement.** Follow the edit order.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - Run the three mutation checks once each.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line, **pasted as printed, not described**.
5. **Finish.** Commit, then call `complete`.

## Acceptance criteria (each fails today unless marked; run each once, from `bash -c '…'`)

1. Every named test exists. This prints nothing:
   ```
   for t in classify_preflight_accepts_the_captured_v0_57_0_outputs parse_ls_json_reads_the_v0_57_0_captures parse_policy_log_reads_the_v0_57_0_capture parse_kit_validate_reads_the_v0_57_0_captures parse_secret_ls_reads_the_v0_57_0_capture parse_diagnose_reads_the_v0_57_0_capture parse_inspect_json_reads_the_v0_57_0_captures parse_port_ls_json_reads_the_v0_57_0_captures template_ls_parses_the_v0_57_0_captures a_cloud_create_sends_the_size_as_type included_is_a_cloud_size; do grep -rqE "fn $t\b" src || echo "missing: $t"; done
   ```
2. `grep -c '"v0.57.0"' tests/sbx_live.rs` prints `1`, and `grep -c '"v0.56.0"' tests/sbx_live.rs` prints `0`.
3. `grep -rn 'CLOUD_SHAPES' src | wc -l` prints `0`, and `grep -cE 'pub (cpus|memory): ' <(sed -n '/pub struct CloudPlan {/,/^}/p' src/shell/sbx.rs)` prints `0`.
4. `grep -c '^file src/shell/sbx.rs ' tests/hygiene_allowlist.txt` prints `1`, and `grep -c '^test src/daemon/executor/sbx_tests.rs ' tests/hygiene_allowlist.txt` prints `1` (preservation: one line per file).
5. `grep -c 'v0.57.0' README.md` prints at least `3`, and `grep -c 'v0.57.0' assets/prompts/sre.toml` prints at least `1`.
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
7. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- `sbx --cloud ttl` (extending a cloud sandbox's TTL). This is a follow-up issue at the close.
- `--ttl none` and `--on-timeout stop`. The daemon keeps a deadline and `delete`.
- Re-capturing the cloud set. The cloud live contract covers it at review.
- Any change to the v0.54.1, v0.55.0 or v0.56.0 tests or fixtures.

## Update Log
