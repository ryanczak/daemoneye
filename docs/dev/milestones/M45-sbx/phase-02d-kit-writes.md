# Phase 02d — kit-writes: `write_kit` and `delete_kit`, validated and always asked

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-03
**Depends on:** phase 02c (done)
**Estimated diff:** about +400 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

The AI can read kits (02c). This phase gives it the write side, which is
core and approval-gated (Decision 3):
- **`write_kit`** creates or replaces `~/.daemoneye/kits/<name>/kit.yaml`.
  sbx validates the content first, so an invalid kit is never written and
  never offered for approval.
- **`delete_kit`** removes a kit directory.
- **`daemoneye` is daemon-owned.** Both tools refuse it.

Both prompts reuse the existing file-edit approval panel
(`Response::EditFilePrompt`) with `always_asked: true`. The user sees the
real diff of `kit.yaml`, and no session approval ever covers a kit. That
fits what a kit can do: it runs install hooks as root inside every
sandbox that names it, and it can widen egress under a `proxy` profile.
So this phase adds **no** IPC variant and no client code.

## Facts (measured on sbx v0.55.0, 2026-12-03, do not re-derive)

1. **Validation** is 02b's `sbx_lifecycle::validate_kit(run, reference, args)`,
   which returns `sbx::KitValidation` (`Valid { warnings }` /
   `Invalid { error }` / `Unchecked { reason }`). It needs the sbx
   daemon. A local kit's name is its directory's basename.
2. **A kit with a required argument** (one with no default) validates
   only when it is given a value. Without one, sbx answers `Invalid` with
   `create-phase kit arg "<arg>" has no resolved value`
   (`tests/fixtures/sbx/v0.55.0/kit-validate-required-arg.json`, kit
   `kits/reqkit`). The kit itself is correct: the profile that uses it
   supplies the value. So `write_kit` must not refuse it.
3. **A schema error** (a misspelled field) is `Invalid`, and its `error`
   is a whole build log. Its **last non-empty line** names the problem:
   `  line 4: field dispalyName not found in type spec.Descriptor`
   (`kit-validate-schema-error.json`, kit `kits/badfield`). Build
   progress goes to stderr, so stdout stays one JSON object.
4. **The approval panel.** `Response::EditFilePrompt` (`src/ipc.rs`)
   carries `path`, `operation` (`"create"` / `"edit"` / `"delete"`),
   `existing_content`, `new_content` and `always_asked`.
   - The analogue is the `config.toml` edit in
     `src/daemon/executor/file_ops/ops.rs`. It sends the prompt with
     `always_asked: is_config`, then awaits the reply with
     `file_ops::write::await_edit_file_response`.
   - Use the same await. It returns `Err(outcome)` for a denial or a
     typed redirect; pass that outcome through unchanged.
5. **The store** is `src/config/kits.rs` (02c):
   - `kit_name_is_valid`;
   - the store never follows a symlink (`plain_kit_yaml`);
   - `read_kit` / `list_kits`.

   `tempfile` is a dev-dependency only, so production code cannot use
   it.
6. **The runbook write tools are the model** for the rest:
   `write_runbook` / `delete_runbook` in
   `src/daemon/executor/knowledge/artifacts.rs`. Copy their ghost
   refusal, their `log_event` and their stats calls. The tool checklist
   is CLAUDE.md § "Adding a new AI tool (checklist)".
   - Both tools are **core** (`deferred_group: None`) with
     `category: Write`.
   - Both go in `APPROVAL_GATED_TOOLS`, with `**⚠**` in README.md.
   - The counts become **47 tools: 31 core + 16 deferred**.
   - `tests/doc_truth.rs` checks all of this.
7. **`log_event` in a unit test** needs the crate's HOME guard and a
   temporary HOME. Use `crate::test_home()` and hold it for the whole
   test body. Never `mem::forget` the guard: that keeps the lock held for
   good and deadlocks the next test that takes it.

## Required behaviour

1. **Store writes** (`src/config/kits.rs`; every function takes the kits
   dir):
   - `write_kit_yaml(kits_dir, name, content) -> Result<(), String>`:
     - it refuses an invalid name and `daemoneye`. The `daemoneye`
       refusal reads: the kit is daemon-owned and restored at every
       start, so write a mixin of your own;
     - it refuses a `<name>` that exists as a symlink or as a
       non-directory, and a `kit.yaml` that is a symlink;
     - it creates the directory, then writes `kit.yaml` atomically: a
       temp file in the same directory, then a rename.
   - `delete_kit_dir(kits_dir, name) -> Result<Vec<String>, String>`:
     - it refuses an invalid name, `daemoneye` and a symlink;
     - a missing kit is an `Err` that names it;
     - otherwise it removes the directory and returns the names of the
       files it held.
   - `stage_for_validation(kits_dir, name, content) -> Result<PathBuf, String>`:
     - it writes `content` to `<kits_dir>/.validate-<pid>-<n>/<name>/kit.yaml`
       and returns that kit directory;
     - `<n>` is a process-wide counter;
     - the leading `.` makes the name an invalid kit name, so
       `list_kits` never shows the staging dir.

     `remove_staging(path)` removes the `.validate-…` dir. The caller
     runs it on every path.
2. **Pure helpers** (`src/shell/sbx_kit.rs`):
   - `missing_arg_value(error) -> Option<String>`: the argument name
     when `error` is exactly the Fact 2 shape, `None` otherwise;
   - `error_summary(error) -> String`: the last non-empty line, trimmed.
3. **`write_kit { name, content }`**
   (`src/daemon/executor/knowledge/artifacts.rs`). The function takes
   the runner and the kits dir as parameters, so tests inject both.
   In order:
   1. **A ghost is refused.** The wording is the runbook tool's, with
      "kits".
   2. **The store's refusals come first**, before any sbx call: an
      invalid name, `daemoneye`, a symlink.
   3. **Stage and validate** the content with no arguments, then remove
      the staging dir. The answer decides what happens next:
      - `Invalid` with `missing_arg_value` → `Some(arg)`: carry on. The
        result will note
        `argument <arg> has no default; a profile using this kit must set kit_args.<name>.<arg>`.
      - Any other `Invalid` → return
        `Kit '<name>' not written: sbx refused it: <error_summary>`,
        with no prompt and no write.
      - `Unchecked` → return
        `Kit '<name>' not written: it could not be validated (<reason>). Start the sbx daemon with \`sbx daemon start --detach\` and retry.`,
        with no prompt and no write. A kit is never written unchecked.
   4. **Prompt.** Send `EditFilePrompt`:
      - `path`: the absolute `kit.yaml` path;
      - `operation`: `"create"` when there is no `kit.yaml` yet,
        otherwise `"edit"`;
      - `existing_content`: the current `kit.yaml`, or `None`;
      - `new_content`: `Some(content)`;
      - `always_asked: true`, `sudo: false`.

      Then await the reply.
   5. **On approval**, write with `write_kit_yaml` and log an event
      `kit_write` with `session` and `kit`. The result reads
      `Kit '<name>' written to ~/.daemoneye/kits/<name>/kit.yaml (validated by sbx)`,
      followed by any warnings and the Fact 2 note on their own lines.
4. **`delete_kit { name }`**:
   - It refuses a ghost and makes the store's refusals before
     prompting. A missing kit is reported without a prompt.
   - It sends `EditFilePrompt` with `operation: "delete"`, `path` = the
     kit directory, `existing_content` = its `kit.yaml`, and
     `always_asked: true`.
   - On approval it calls `delete_kit_dir` and logs a `kit_delete`
     event. The result names the files removed.
5. **Dispatch** (`dispatch_artifacts.rs`) builds the production runner:
   - `crate::shell::real_runner(crate::shell::which_sbx().unwrap_or_else(|_| "sbx".to_string()))`;
   - `crate::config::kits_dir()`.
6. **Tool descriptions** say:
   - the content is a kit-spec v3 `kit.yaml`;
   - sbx validates it before the user is asked;
   - every write is approved one by one;
   - `daemoneye` cannot be written or deleted.
7. **Docs** (checklist steps 7–10):
   - `sre.toml` prose for both tools;
   - CLAUDE.md rows and the count line;
   - README.md's core table (with `**⚠**`) and prose numbers;
   - `APPROVAL_GATED_TOOLS`.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/config/kits.rs`, `src/shell/sbx_kit.rs`, `src/shell/sbx.rs`
  (re-export line only)
- the tool checklist's files: `src/ai/types/pending.rs`,
  `src/ai/types/pending_wire.rs`, `src/ai/types/pending_summary.rs`,
  `src/ai/tools/defs.rs`, `src/ai/tools/args.rs`,
  `src/ai/tools/dispatch.rs`, `src/ai/tools/dispatch_tests.rs`,
  `src/daemon/executor/dispatch_artifacts.rs`,
  `src/daemon/executor/knowledge/artifacts.rs`,
  `src/daemon/executor/knowledge/mod.rs`
- `assets/prompts/sre.toml`, `CLAUDE.md`, `README.md`
- this doc, the milestone README (the 02d row)

**How to work.**
- **Edit 1, by turn 5:** add `missing_arg_value` and `error_summary` with
  their tests to `src/shell/sbx_kit.rs`, then run `cargo build` once.
- **Edit order after that:** store writes and their tests → `write_kit`
  → `delete_kit` → the checklist → the docs →
  `cargo test --test doc_truth`.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.**
  - Use `tempfile` kits dirs and a fake `SbxRunner` that answers with the
    fixture JSON (`include_str!`).
  - Drive the prompt with the test client the runbook-tool tests use.
  - Never touch the real `~/.daemoneye`, and never run sbx: this phase
    needs no live run.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `sbx_kit.rs`:
    - `missing_arg_value_reads_the_required_arg_capture`: `reqkit` →
      `Some("token_dir")`; the invalid-arg capture → `None`.
    - `error_summary_takes_the_last_line_of_a_build_log`: the
      schema-error capture → the `dispalyName` line.
  - `kits.rs`:
    - `write_kit_yaml_refuses_daemoneye_and_bad_names`
    - `write_kit_yaml_refuses_a_symlinked_kit`
    - `write_kit_yaml_creates_then_replaces`
    - `delete_kit_dir_removes_the_kit_and_names_its_files`
    - `staging_dirs_are_not_listed`
  - `artifacts.rs`, or the file its tests live in:
    - `write_kit_refuses_an_invalid_kit_without_prompting`: the
      schema-error answer. No frame was sent, and no file was written.
    - `write_kit_refuses_when_sbx_cannot_check`: runner `code: None`.
      No prompt, no file.
    - `write_kit_accepts_a_kit_that_needs_an_arg`: the required-arg
      answer, then an approval. The file is written, and the result has
      the `kit_args` note.
    - `write_kit_prompts_always_asked_and_writes_on_approval`: the
      prompt frame has `always_asked: true` and `operation: "create"`.
    - `write_kit_denied_writes_nothing`
    - `write_kit_refuses_daemoneye_before_any_sbx_call`: the runner saw
      no call.
    - `delete_kit_prompts_then_removes`
- [ ] `cargo test --test doc_truth` passes: counts 47 / 31 / 16.
- [ ] Mutation: make `write_kit` skip the validation (treat every answer
      as `Valid`). `write_kit_refuses_an_invalid_kit_without_prompting`
      goes red. Paste it, then restore.
- [ ] `ls ~/.daemoneye/kits 2>&1` after `cargo test` prints
      `No such file or directory`. Paste it.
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

- Adding `write_kit` and `delete_kit` to `APPROVAL_GATED_TOOLS`. Both
  prompt through `EditFilePrompt`, so the entry is true.

## Out of scope

- Files other than `kit.yaml` in a kit (scripts a kit ships): a later
  phase, if needed.
- `session_origin` stamping of kits.
- A live sbx run: validation is pinned by the captures, and the live
  contract test already covers `validate_kit`.

## Update Log

**Executor:** hard_fail at turn 60 (`NoProgressStall`, 60 consecutive
read-only turns, **no edit made**). Run `e4b4610e-8b68-4f9e-a652-b64f49fa1320`.

### Update — 2026-12-03 (takeover)

The architect implemented the phase (assist 1 of 3), as specified, with
these placements:

- The two tools live in a new child module,
  `src/daemon/executor/knowledge/kit_writes.rs`, with its tests in
  `kit_writes_tests.rs`. `artifacts.rs` stays the read side.
- `file_ops::write::await_edit_file_response` is now
  `pub(in crate::daemon::executor)`, re-exported from `file_ops`, so the
  kit tools share the edit-reply await.
- Store: `check_kit_writable` is the one pre-check that write, delete and
  the tool share. It refuses an invalid name, `daemoneye`, a symlink, and
  a non-directory or non-regular `kit.yaml`. `DAEMON_KIT` names the
  daemon's mixin.
- The prompt masks both sides of the diff, as the `config.toml` edit does.
- The pinned tool counts in `src/ai/tools/dispatch_tests.rs` go to
  47 / 31 / 16 (Write 15).
- `write_kit_refuses_an_invalid_kit_without_prompting` holds a temporary
  HOME. Without one, a regression that writes panics in `log_event`
  first, and the test goes red for the wrong reason (seen on the first
  mutation run).

Files beyond the closed list: `kit_writes.rs`, `kit_writes_tests.rs`
(new), `src/daemon/executor/file_ops/mod.rs` and
`src/daemon/executor/file_ops/write.rs` (visibility only).

### Update — 2026-12-03 (evidence)

Mutation (`write_kit` treats every answer as `Valid`), then restored:

```
thread 'daemon::executor::knowledge::kit_writes::tests::write_kit_refuses_an_invalid_kit_without_prompting' (759525) panicked at src/daemon/executor/knowledge/kit_writes_tests.rs:94:5:
got: Kit 'mine' written to ~/.daemoneye/kits/mine/kit.yaml (validated by sbx)
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3445 filtered out; finished in 0.04s
```

After the restore: `test result: ok. 1 passed`.

Real HOME after `cargo test`:

```
$ ls ~/.daemoneye/kits 2>&1
ls: cannot access '/home/matt/.daemoneye/kits': No such file or directory
```

Gates, on the final tree:

```
$ cargo fmt --all -- --check
(exit 0)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.25s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.58s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3436 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.31s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.54s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.97s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Architect:** done (takeover).
