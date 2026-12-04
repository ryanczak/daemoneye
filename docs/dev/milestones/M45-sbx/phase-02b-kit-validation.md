# Phase 02b — kit-validation: sbx checks the kits a profile names

**Milestone:** M45 — sbx support
**Status:** todo
**Drafted:** 2026-12-03
**Depends on:** phase 02a (done)
**Estimated diff:** about +300 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

A sandbox profile can now name local kits (02a). A broken kit shows up
only when a sandboxed command's create fails. This phase adds three
things:
- **Validation:** DaemonEye can ask sbx whether a kit is valid
  (`sbx kit validate --json`) and read its answer.
- **Doctor:** `daemoneye doctor` gets a `kits` row. It validates every
  local kit a profile names, with that profile's arguments for it.
- **Live check:** the live contract test checks validation against the
  installed sbx.

The AI tools (`write_kit`, `delete_kit`, `read_kit`, `list_kits`) are
phase 02c, which uses this validation before every write.

## Facts (measured on sbx v0.55.0, 2026-12-03, do not re-derive)

The fixtures are in `tests/fixtures/sbx/v0.55.0/`, and its README's
"Kits" section lists the command behind each file.

1. **The command.** Its form is
   `sbx kit validate <ref> [--kit-arg name=value]… --json`.
   - `<ref>` is a directory, ZIP, git or OCI reference.
   - A local kit's argument is passed unqualified (`scripts_dir=…`):
     there is one kit, so there is nothing to qualify.
   - `--offline` refuses v3 source kits ("no kit builder configured"),
     so it is never used.
   - Online validation needs the sbx daemon and takes under a second.
2. **Its output.** These are the captured shapes:
   - **Valid:** exit 0, and stdout is `{"reference","kind","valid":true,"warnings":[]}`
     (`kit-validate-valid.json`).
   - **Invalid:** exit 1, and stdout is the same object with
     `"valid":false` and an `"error"` string
     (`kit-validate-invalid-arg.json`, `kit-validate-undeclared-arg.json`).
     The invalid-arg error reads
     `kit arg "scripts_dir": value "bad path" does not match pattern "^/[A-Za-z0-9_/.-]+$"`.
   - **Missing kit:** exit 1, stdout empty, and stderr
     `error: kit path ./nonexistent does not exist` plus a `try:` line
     (`kit-validate-missing-stderr.txt`).

   `warnings` is empty in every capture. Read each element as a string
   when it is one, and as its JSON text otherwise.
3. **`real_runner`** gives every non-create command 10 s, which is enough.
   A runner result with `code: None` is a spawn error or a timeout.
4. **The test kits.** `kits/daemoneye/kit.yaml` takes no arguments.
   `kits/argkit/kit.yaml` declares `scripts_dir` with a pattern, so
   `scripts_dir=bad path` is invalid.
5. **Doctor** (`src/cli/doctor.rs`):
   - It gathers facts asynchronously in its input-gathering function.
     The sbx preflight already runs there and fills
     `sandbox_preflight_ok` / `sandbox_unavailable`.
   - The pure `*_check(inputs)` functions turn those facts into rows.
   - It exits 1 only on a `FAIL`.

## Required behaviour

1. **Argv.** `sbx::kit_validate_args(reference, args)`
   (`src/shell/sbx.rs`) returns `kit validate <reference>`, then one
   `--kit-arg <arg>=<value>` per argument in sorted order, then `--json`.
   `args` is a `BTreeMap<String, String>`.
2. **The answer.** `sbx::KitValidation` has three variants:
   - `Valid { warnings: Vec<String> }`
   - `Invalid { error: String }`
   - `Unchecked { reason: String }`: sbx gave no answer.

   `sbx::parse_kit_validate(code, stdout, stderr)` is pure. It answers:
   - stdout is a JSON object with a boolean `valid` → `Valid` or
     `Invalid`. A missing `error` on an invalid answer becomes
     `sbx reported the kit invalid without a reason`.
   - otherwise, `code` is `None` → `Unchecked`, with stderr trimmed.
   - otherwise, a non-zero code → `Invalid`. The error is the first
     non-empty stderr line, with a leading `error: ` removed and trimmed.
     For the missing-kit fixture it is
     `kit path ./nonexistent does not exist`.
   - otherwise (exit 0 with output it cannot read) → `Unchecked`, with
     `unreadable sbx kit validate output`. Output DaemonEye cannot read
     is never reported as valid.
3. **Running it.** `sbx_lifecycle::validate_kit(run, reference, args)`
   runs the argv through the injected runner and returns the parsed
   answer.
4. **What to validate.**
   `sbx_lifecycle::kits_to_validate(cfg: &SandboxConfig, kits_dir: &Path)`
   returns the kits doctor checks, as a `Vec<KitCheck>`. Each `KitCheck`
   holds:
   - `label`: the kit's name, followed by ` (profile <p>)` when a
     profile named it;
   - `reference`: the resolved absolute directory;
   - `args`: that kit's arguments, unqualified.

   The rules:
   - It always includes `daemoneye` with no arguments, labelled
     `daemoneye`.
   - For each profile, in name order, it includes every kit in that
     profile's composition (its workload and its mixins) that
     `resolve_kit_ref` turns into a directory under `kits_dir`, along
     with `profile.kit_args[<basename>]`.
   - It skips any other reference (`shell`, `org/kit:tag`, a path that is
     not under `kits_dir`). Validating one of those would pull an image
     or clone a repository.
   - If a profile names `daemoneye` with arguments, that is its own
     entry.
   - It drops an entry whose `(reference, args)` pair repeats one already
     listed. The first label wins.
5. **Doctor.**
   - `DoctorInputs` gains the validation results, as a list of
     `(label, KitValidation)` pairs. The gather fills them only after
     the preflight passes. It uses the same runner, `config::kits_dir()`
     and `kits_to_validate`.
   - A new `kits_check`, listed right after `sandbox_check`, answers:
     - sandbox disabled → `OK kits  sandbox disabled`;
     - preflight failed → `WARN`: `not checked: the sandbox is unavailable`;
     - any `Invalid` → `FAIL`, naming each invalid kit as
       `<label>: <error>`, joined with `; `;
     - otherwise, any `Unchecked` → `WARN`, naming each one the same way;
     - otherwise → `OK`: `<n> valid`, and `(<w> warnings)` after it when
       there are warnings.
6. **The live test** (`tests/sbx_live.rs`) checks validation right after
   preflight, before the create:
   - `validate_kit` on the temp `daemoneye` kit dir → `Valid`;
   - it copies `tests/fixtures/sbx/v0.55.0/kits/argkit/kit.yaml` into a
     temp `argkit` dir. `validate_kit` with `scripts_dir = "bad path"`
     → `Invalid`, and the error contains `does not match pattern`.
7. **Docs.** `CLAUDE.md`'s `src/cli/doctor.rs` row lists `kits` among the
   checks, with one clause: it validates each local kit a profile names
   with `sbx kit validate`, FAIL on an invalid kit, WARN when it cannot
   check.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/shell/sbx.rs`, `src/daemon/executor/sbx_tests.rs`
- `src/daemon/executor/sbx_lifecycle.rs`
- `src/cli/doctor.rs`
- `tests/sbx_live.rs`
- `CLAUDE.md` (the doctor row only)
- this doc, the milestone README (the 02b row)

**How to work.**
- **Edit 1, by turn 5:** add `kit_validate_args`, `KitValidation` and
  `parse_kit_validate` to `src/shell/sbx.rs`, then run `cargo build` once.
- **Edit order after that:** the `sbx_tests.rs` tests → `validate_kit` +
  `kits_to_validate` and their tests → doctor → the live test → the docs.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.**
  - Fixture tests read the captures with `include_str!`.
  - `kits_to_validate` tests build their kits dir with `tempfile`.
  - Never read or write the real `~/.daemoneye`, and never call
    `config::kits_dir()` in a test.
- **The live run:**
  - Run it **once** after its edit, with `timeout_secs: 900`: first
    `sbx daemon start --detach`, then
    `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`,
    then `sbx daemon stop`.
  - Never run the bare `sbx daemon start`: it runs in the foreground and
    never returns.
  - Never remove a sandbox whose name does not start with `de-`, and
    never touch `sbx-kit-builder`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `sbx_tests.rs`:
    - `kit_validate_args_lists_kit_args_sorted_before_json`
    - `parse_kit_validate_reads_the_captured_outputs`: all four captures
      (valid, invalid-arg, undeclared-arg, missing);
    - `parse_kit_validate_reports_no_answer_as_unchecked`: `code: None`,
      and exit 0 with stdout `not json`.
  - `sbx_lifecycle.rs`:
    - `kits_to_validate_takes_local_kits_with_their_args`
    - `kits_to_validate_skips_references_outside_the_kits_dir`
    - `validate_kit_runs_the_validate_argv`
  - `doctor.rs`:
    - `kits_check_fails_on_an_invalid_kit`
    - `kits_check_warns_when_it_cannot_check`
    - `kits_check_is_ok_when_every_kit_validates`
    - `kits_check_is_ok_when_the_sandbox_is_disabled`
- [ ] `grep -n '"--offline"' src/shell/sbx.rs` prints nothing. (preservation: it prints
      nothing today and must still print nothing.)
- [ ] Mutation: make `parse_kit_validate` answer `Valid` for exit 0 with
      unreadable stdout. `parse_kit_validate_reports_no_answer_as_unchecked`
      goes red. Paste it, then restore.
- [ ] The live run passes and prints `v0.55.0`. Paste its `test result:`
      line. Afterwards `sbx ls --json` lists no `de-ghost-live-` sandbox,
      and `sbx daemon status --json` shows `stopped`. Paste both.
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

- Creating and removing `de-ghost-live-*` sandboxes on pinky's sbx.

## Out of scope

- The AI tools `write_kit`, `delete_kit`, `read_kit` and `list_kits`:
  phase 02c.
- Validating a kit at sandbox create time. sbx refuses a bad kit then
  anyway, and 02a reports its stderr.

## Update Log
