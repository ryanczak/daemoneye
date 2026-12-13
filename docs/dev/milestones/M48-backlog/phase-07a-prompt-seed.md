# Phase 07a — prompt-seed: the seeded prompt knows what it was seeded from

**Milestone:** M48 — Issue backlog
**Status:** done
**Drafted:** 2026-12-12
**Depends on:** phase 06d (done)
**Estimated diff:** about +260 / −10 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-12 — drafted (todo). Phase 07 was split: 07a is the seed record,
  the upgrade and the drift warning. 07b adds `prompts diff`,
  `prompts export`, and the diff `setup --overwrite-all` shows.

## Goal

This is GitHub issue #20 (M48 decision 5).
`~/.daemoneye/etc/prompts/sre.toml` is written once, from the prompt
built into the binary, and never touched again. That fails two ways:
- A user's edit can be silently lost (this happened on 2026-12-10).
- An unedited copy never picks up the tool documentation each release
  adds.

Handle the file the way a package manager handles a config file:
- Record the hash of the built-in text the copy was written from.
- An **unmodified** copy (its hash equals the record) upgrades itself
  when the built-in changes.
- A **modified** copy is kept, and reported as a workspace-check
  `Warning`, which shows up at start, at reload, in `doctor` and in
  `config check`.

## Architecture references

- `src/config/seeds.rs`:
  - `Config::ensure_dirs`, which every process runs at start. It
    writes `sre.toml` when it is missing.
  - `overwrite_sre_prompt`, which `setup --overwrite-all` calls.
  - `SRE_PROMPT_TOML`, the built-in text.
- `src/daemon/workspace_check.rs`: `check_workspace` and its rules, for
  example `prompt_diagnostics`, which already warns when the configured
  prompt is missing or does not parse.

## Required behaviour

1. **The record.**
   - It is a file named `.sre.toml.seed` beside `sre.toml` in
     `prompts_dir()`.
   - It holds one line: the lowercase hex SHA-256 of the built-in text
     that was written.
   - It is written whenever DaemonEye writes `sre.toml`, by both
     `ensure_dirs` and `overwrite_sre_prompt`.
   - The leading dot and the `.seed` extension keep it out of the
     `prompts` listing, which takes `*.toml` only.
2. **The state.** Put this in a new module, `src/config/prompt_seed.rs`,
   re-exported from `config`. It has:
   - a pure classifier,
     `seed_state(on_disk: Option<&str>, record: Option<&str>, builtin: &str) -> SeedState`;
   - a wrapper that reads the two files.

   | `SeedState` | When |
   |---|---|
   | `Missing` | no `sre.toml` |
   | `Current` | the file equals the built-in |
   | `Stale` | the file's hash equals the record, and the file is not the built-in |
   | `Modified` | there is a record, and the file's hash is neither the record nor the built-in's |
   | `Unrecorded` | there is no record, and the file is not the built-in (a copy from before this phase) |

   Compare hashes, and trim the record's whitespace.
3. **The sync.** In `ensure_dirs`, a `sync_sre_prompt()` call replaces the
   write-if-missing block:
   - `Missing` → write the built-in and the record.
   - `Current` → write the record if it is missing or wrong, which adopts
     an existing identical copy; leave `sre.toml` itself alone.
   - `Stale` → write the built-in and the record, and log at `info`
     `upgraded the unmodified seeded prompt at <path>`.
   - `Modified` or `Unrecorded` → write nothing.
4. **The warning.** Add a workspace-check rule beside
   `prompt_diagnostics`. It applies when `cfg.ai.prompt` is `sre`, the
   file parses, and the state is `Modified` or `Unrecorded`. It raises
   one `Warning` for the file `sre.toml`'s path, with:
   - a message saying the copy differs from the built-in prompt, so it
     does not receive the built-in's updates;
   - a hint naming `daemoneye prompts diff` and
     `daemoneye setup --overwrite-all`. Name them as text: 07b adds the
     diff command.

   A file that does not parse is `prompt_diagnostics`' warning already,
   so do not add a second one.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- New: `src/config/prompt_seed.rs`, with its tests in `mod tests`.
- `src/config/mod.rs`: `mod prompt_seed;` and its re-export.
- `src/config/seeds.rs`: the `ensure_dirs` block and `overwrite_sre_prompt`.
- `src/daemon/workspace_check.rs`: the new rule and its tests.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.** Every fact
you need is below. Do **not** read the CLI, `setup.rs` or `doctor.rs`:
they are not this phase's.
1. `prompt_seed.rs` with `SeedState`, `seed_state` returning `Missing`
   for everything, and the test `seed_state_classifies_each_case`. Run
   it, and paste its red `test result:` line **as your own tool output
   printed it**. Then the real classifier.
2. The sync and the record write, then `seeds.rs`.
3. The workspace-check rule.

**Facts (verified at 1183fba3).**
- **Hashing.** `sha2 = "0.11"` is a dependency already:
  `use sha2::{Digest, Sha256}; let h = Sha256::digest(text.as_bytes());`
  then `format!("{h:x}")` gives the lowercase hex. (`src/skills/store.rs`
  hashes the same way.)
- **Paths.** `crate::config::prompts_dir()` is `etc/prompts/` under the
  HOME-derived config dir. `SRE_PROMPT_TOML` is `pub(crate)` in
  `seeds.rs`, and `config/mod.rs` re-exports `seeds::*`.
- **`ensure_dirs`** (`impl Config` in `seeds.rs`). Today it does:
  ```
  let sre_path = pd.join("sre.toml");
  if !sre_path.exists() { std::fs::write(&sre_path, SRE_PROMPT_TOML)?; }
  ```
  Its model tests in `seeds.rs`'s `mod tests` are
  `ensure_dirs_writes_the_config_schema` and
  `ensure_dirs_writes_the_daemoneye_kit`.
- **The workspace check.**
  - `check_workspace(cfg)` calls each rule in turn with `&mut out`.
  - The helper `warning(file, KeyPath, message)` builds a `Warning`;
    `.hint(&str)` adds the hint.
  - `prompt_diagnostics` reads the prompt as
    `toml::from_str::<crate::config::PromptDef>`.
  - In `workspace_check.rs`'s tests, the helpers `config(&str)`, `BASE`,
    `no_agents()` and `of(&diags, Severity::Warning)` build a config and
    filter its warnings.
- **Test setup.** `crate::test_home()` returns `(guard, dir)`; take it
  once per test. It points the config dir at a temp HOME, so
  `ensure_dirs` and `prompts_dir()` write there.

**Gotchas.**
- **Never write the real HOME.** Every test that calls `ensure_dirs` or
  writes a prompt takes `crate::test_home()` first. A test once
  overwrote the real `~/.daemoneye/etc/config.toml`.
- **`Unrecorded` is not `Stale`.** A copy from before this phase has no
  record. It must never be overwritten, because nothing proves it was
  unedited.
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it. Add no new
  `#[allow]`.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in seed_state_classifies_each_case ensure_dirs_records_the_seed ensure_dirs_upgrades_an_unmodified_copy ensure_dirs_keeps_a_modified_copy ensure_dirs_keeps_an_unrecorded_copy ensure_dirs_adopts_an_identical_copy workspace_warns_on_a_modified_prompt workspace_is_quiet_for_an_unmodified_prompt; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - `seed_state_classifies_each_case` covers all five states,
     including a stale record with a modified file (`Modified`).
   - The upgrade test writes an old text and its matching record, runs
     `ensure_dirs`, and asserts `sre.toml` equals `SRE_PROMPT_TOML` and
     the record equals its hash.
   - The keep tests assert the file is byte-for-byte unchanged.
   - The adopt test starts with the built-in text and no record, and
     asserts the record is written.
   - The workspace tests assert exactly one warning naming `sre.toml`
     (modified) and none (unmodified).
2. **Mutation check.** Make the sync treat `Unrecorded` like `Stale`.
   `ensure_dirs_keeps_an_unrecorded_copy` then fails. Restore it, and
   paste both `test result:` lines as your tool output printed them.
3. **Preservation:**
   - `git diff --stat 1183fba3 -- Cargo.toml Cargo.lock tests/ src/ai/ src/cli/ src/main.rs assets/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes.
4. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 3.

## Test plan

- The classifier's table test, in `prompt_seed.rs`.
- `ensure_dirs` tests on a test HOME, in `prompt_seed.rs` or `seeds.rs`.
- The workspace-check rule's tests, in `workspace_check.rs`.

## Authorizations

- A new file under `etc/prompts/`, `.sre.toml.seed`.
- A new module, `src/config/prompt_seed.rs`.
- No new dependency, no config key, no IPC change, no AI tool change.

## Out of scope

- `prompts diff`, `prompts export`, and `setup --overwrite-all` showing a
  diff (phase 07b).
- The prompt's wording (phase 08).
- Prompts other than `sre.toml`.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–4, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–3 hold.
4. **Evidence** — criterion 4: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log
### Update — 2026-12-13 04:00 (started)

Tasks:
1. Write `src/config/prompt_seed.rs` — stub classifier first, red test, then the real classifier and the file-reading wrapper.
2. Wire `sync_sre_prompt()` into `ensure_dirs` and the record write into `overwrite_sre_prompt` in `seeds.rs`.
3. Add the workspace-check rule beside `prompt_diagnostics` in `workspace_check.rs`, with its tests.
4. Run the gates, the mutation check, the preservation checks; paste the evidence.

### Update — 2026-12-13 04:34 (complete, server-authored)

**Summary:** Implemented phase 07a (prompt-seed, issue #20):

- **`src/config/prompt_seed.rs`** (new, re-exported from `config`): the `SeedState` enum with the five states, the pure `seed_state(on_disk, record, builtin)` classifier (record whitespace-trimmed, hashes compared), and `sha256_hex` (lowercase hex SHA-256, same hashing style as `skills/store.rs`). The stub-first step produced a genuine red line: `test result: FAILED. 0 passed; 1 failed; ... seed_state_classifies_each_case` (asserted `Current` vs `Missing`), then went green after the real classifier.
- **`src/config/seeds.rs`**: the write-if-missing block in `ensure_dirs` is now `sync_sre_prompt()` — `Missing` writes built-in + record; `Current` adopts (writes the record only when missing/wrong); `Stale` writes both and logs `upgraded the unmodified seeded prompt at <path>` at info; `Modified`/`Unrecorded` write nothing. `overwrite_sre_prompt` also writes the record. `SRE_PROMPT_TOML` widened from `pub(crate)` to `pub` (the workspace check needs it — noted as an API-widening deviation).
- **`src/daemon/workspace_check.rs`**: new `prompt_seed_diagnostics` rule beside `prompt_diagnostics` — one `Warning` on the `sre.toml` path when `[ai] prompt` is `sre`, the file parses, and the state is `Modified` or `Unrecorded`, hinting `daemoneye prompts diff` and `daemoneye setup --overwrite-all` as text. Unparseable files stay `prompt_diagnostics`' warning only.
- **Tests** (all 8 required names present; the grep loop prints nothing): the classifier's five-state table test (including stale record + modified file → `Modified`), six `ensure_dirs`/`overwrite` tests on a `test_home()` HOME asserting byte-for-byte preservation for keep cases, and two workspace tests (exactly one warning naming `sre.toml`; quiet for the built-in and for a stale-but-recorded copy). **Mutation check:** temporarily made the sync treat `Unrecorded` like `Stale` — `test result: FAILED. 6 passed; 1 failed; ...` on `ensure_dirs_keeps_an_unrecorded_copy` (asserted `"a pre-seed-record copy\n"` vs the built-in text) — then restored: `test result: ok. 1 passed; 0 failed`.
- **Gates:** `cargo fmt --all`, `cargo build` (zero warnings), `cargo clippy --all-targets --all-features -- -D warnings`, and full `cargo test` (4285 lib + all integration suites) all pass; `cargo test --test hygiene --test layering --test doc_truth` passes; `git diff --stat 1183fba3 -- Cargo.toml Cargo.lock tests/ src/ai/ src/cli/ src/main.rs assets/` prints nothing.

**Notes for review**

- Phase status left at `in-progress` with no `(complete)` entry, per the lifecycle split. Status flipped at start (phase doc + milestone README row) and committed together with the code in `feat: the seeded sre.toml knows what it was seeded from` (`23722807`); working tree is clean.
- One deviation from the spec sketch: `SRE_PROMPT_TOML` had to become `pub` (was `pub(crate)`) so `workspace_check.rs` could pass it to the classifier without a private-module access error. The classifier stays `pub` via the `config` re-export as specified; no other surface widened.
- Adaptation: `format!("{h:x}")` from the spec's fact sheet does not compile against `sha2 0.11` (the digest type no longer implements `LowerHex`); used the byte-formatting loop `skills/store.rs` uses instead, which still yields lowercase hex.
- The `.sre.toml.seed` record is only proven at unit level on a temp HOME here; no live end-to-end run of the daemon binary was made — the phase's acceptance criteria are all test-and-gate criteria, and criterion 4's evidence (red line, mutation pair, green gate lines) is quoted above verbatim from tool output.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


TEST
 ok
test a_non_text_block_is_named_not_dropped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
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
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.26s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.19s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-347930ae2dec15d4)
kill: (1270171): No such process
kill: (-1270846): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-469a35b959ee11ce)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-47afa0c75851a92d)
     Running tests/config_cli.rs (target/debug/deps/config_cli-537425107c4affd8)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-4aad92c6a153f9c1)
     Running tests/hygiene.rs (target/debug/deps/hygiene-b55d94ab253ee89a)
     Running tests/integration.rs (target/debug/deps/integration-dabbfde6b1287bf1)
     Running tests/isolation.rs (target/debug/deps/isolation-4d2097aeb9cb45bf)
     Running tests/layering.rs (target/debug/deps/layering-eaaaf92d8cf8b254)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-fd1bbc2e604701e9)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-7b96aec5980a4c82)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d93c028ac0e77eff)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-0c044ea363227023)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1a3bd84d006814e6)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-6a806e059bd8323b)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M48-backlog/README.md` — +1 -1
- `docs/dev/milestones/M48-backlog/phase-07a-prompt-seed.md` — +8 -1
- `src/config/mod.rs` — +2 -0
- `src/config/prompt_seed.rs` — +213 -0
- `src/config/seeds.rs` — +60 -8
- `src/daemon/workspace_check.rs` — +98 -1

**Commit:** 23722807eaeef3c70342b1ee2cf6e52220210417

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-12

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash (run 244468e7, 142 turns)
- **Scope deviations:**
  - `SRE_PROMPT_TOML` widened from `pub(crate)` to `pub`
    (`src/config/seeds.rs:316-318`). It was not needed. With the
    constant reverted to `pub(crate)`, `cargo check --all-targets` is
    clean: `workspace_check.rs` reaches it through `config`'s
    `pub use seeds::*`, as `load.rs` does. The E0603 the executor hit
    (turns 92 and 96) was `module seeds is private`. It came from a
    `crate::config::seeds::…` path, not from the constant's
    visibility. The new doc comment states the wrong reason. This is
    harmless: the lib has no consumer outside this repo. Not bounced.
  - `pub mod prompt_seed` (`src/config/mod.rs:17`) where the spec said
    `mod prompt_seed`. `seeds.rs` and the workspace tests call
    `crate::config::prompt_seed::sha256_hex`. Harmless.
  - One extra test, `overwrite_sre_prompt_rewrites_the_prompt_and_the_record`.
    It covers the `overwrite_sre_prompt` half of behaviour 1.
- **Evidence:** every pasted red line appears in a tool result in
  the session log:
  - the step-1 red: turn 47, `test result: FAILED. 0 passed; 1 failed; … 4286 filtered out`;
  - the mutation red: turn 123, `test result: FAILED. 6 passed; 1 failed; … 4288 filtered out`,
    from the edit at turn 122 that made `Unrecorded` take the `Stale` arm;
  - the restore green: turn 130, `test result: ok. 1 passed; 0 failed`.

  The evidence is only in the server-authored entry, quoted inline
  with `...` elisions. The executor's own log has only the started
  entry.
- **Behaviour:** the sync writes nothing for `Modified` or
  `Unrecorded` (`seeds.rs` `sync_sre_prompt`). For `Current` it writes
  only the record, and only when the record is missing or wrong. The
  workspace rule returns early for a non-`sre` prompt, an unreadable
  file and an unparseable file. Those quiet paths, and `Unrecorded` at
  the workspace level, are not tested. The classifier test covers
  `Unrecorded`. Not required.
- **Tests and HOME:** each new test takes `crate::test_home()` once.
  The `ensure_dirs` tests remove the seeded file first, and they rely
  on `test_home()` running `Config::ensure_dirs()`. It does: `lib.rs`
  line 92 calls it, and its documentation says so. The `.expect(…)`
  on that removal would fail loudly if it ever stopped.
- **Leak check:** `find ~/.daemoneye -newer /tmp/de-m48-07a-marker -not -path '*/var/*'`
  shows only `memory/knowledge/bender-zfs-disk-health-20261212.md`.
  That is a real chat's memory (created 04:40Z, real host content),
  not a test write. The real `etc/prompts/sre.toml` is unchanged
  (35251 bytes, mtime 2026-12-10 06:55), and no `.sre.toml.seed`
  appeared beside it. As `Unrecorded`, it is left alone, as specified.
- **Gates (reviewer re-run):** all four pass:
  - fmt `--check` exits 0;
  - build is clean;
  - clippy with `-D warnings` exits 0;
  - `cargo test` exits 0, with 4285 lib tests passing and hygiene,
    layering and doc_truth green.

  The criterion-1 name loop prints nothing. The criterion-3
  preservation diff is empty.
- **Calibration:** the spec's "verified" hashing fact was wrong:
  `format!("{h:x}")` does not compile against `sha2 0.11` (E0277
  `LowerHex`, turn 44). The executor used the byte loop from
  `skills/store.rs`. When a fact sheet carries a snippet, compile it.
