# Phase 02b — kit-validation: sbx checks the kits a profile names

**Milestone:** M45 — sbx support
**Status:** done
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

<!-- entries appended below this line -->

### Update — 2026-12-04 02:56 (started)

Work has begun: phase status flipped to in-progress and the milestone README's
02b row updated to match. Task breakdown, per Spec item 1:

1. Add `kit_validate_args`, `KitValidation`, and `parse_kit_validate` to
   `src/shell/sbx.rs` (Edit 1), then `cargo build` once.
2. Add the three named fixture/argv tests to `src/daemon/executor/sbx_tests.rs`
   (`kit_validate_args_lists_kit_args_sorted_before_json`,
   `parse_kit_validate_reads_the_captured_outputs`,
   `parse_kit_validate_reports_no_answer_as_unchecked`).
3. Add `validate_kit` and `kits_to_validate` (+ `KitCheck`) to
   `src/daemon/executor/sbx_lifecycle.rs` with their three named tests.
4. Extend `DoctorInputs` with the validation results, add `kits_check` after
   `sandbox_check`, wire the gather, and add the four named doctor tests.
5. Extend `tests/sbx_live.rs` with the two validation checks (right after
   preflight, before the create), then run the live suite once
   (`sbx daemon start --detach` → `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live
   -- --ignored --nocapture` → `sbx daemon stop`) with `timeout_secs: 900`.
6. Update `CLAUDE.md`'s `src/cli/doctor.rs` row only; run the mutation check
   (`parse_kit_validate` answering `Valid` on unreadable exit-0 stdout → the
   unchecked test goes red → restore) and the `--offline` preservation grep.
7. Run the four gates once each on the final tree and paste their captured
   output into an `(evidence)` entry; `cargo fmt --all` before staging; commit.

### Update — 2026-12-04 03:20 (progress)

Edits 1–4 are done and green: `kit_validate_args` / `KitValidation` /
`parse_kit_validate` in `src/shell/sbx.rs`; the three named `sbx_tests.rs`
tests; `validate_kit`, `KitCheck` and `kits_to_validate` in
`sbx_lifecycle.rs` with their three named tests; `DoctorInputs.kits`,
`kits_check` (listed after `sandbox_check`), the gather wiring and the four
named doctor tests. The live test's two validation checks are in place
(right after preflight, before the create), and `CLAUDE.md`'s doctor row is
updated. The mutation check ran: with `parse_kit_validate` answering
`Valid` for exit 0 with unreadable stdout,
`parse_kit_validate_reports_no_answer_as_unchecked` went red
(`exit 0 with unreadable output is never Valid: Valid { warnings: [] }` vs
`Unchecked`), then was restored. `grep -n '"--offline"' src/shell/sbx.rs`
prints nothing (exit 1).

Closed-file-list note: `src/cli/doctor.rs` needed no extra file, but one
fact worth recording — `kits_to_validate` always emits a `daemoneye` entry
even when `resolve_kit_ref` leaves it unresolved (the seed is missing), so
doctor reports the daemon's own mixin as `Unchecked` rather than skipping
it. The skipped-outside-kits-dir test pins that behaviour. No other files
outside the closed list were touched. Next: the live run, then the gates.

**Executor:** hard_fail (`NoProgressStall`, 60 consecutive read-only
turns) after edits 1–4, the live-test edit and the CLAUDE.md row; the live
run and the gates never ran. Run `097961d0-9acb-42b9-ba19-aa6f97cede96`.

### Update — 2026-12-03 (takeover)

The architect took the phase over (assist 1 of 3). The executor's
`parse_kit_validate`, `validate_kit`, doctor row and live checks stand as
written. The takeover changed:

- **`kits_to_validate` could reach the network.** It always listed
  `daemoneye`, even unseeded, so doctor would have run
  `sbx kit validate daemoneye`, a remote reference. Its skip test pinned
  that. It also matched profile kits by basename, so a profile mixin
  `./argkit` validated `<kits_dir>/argkit`, a different kit. It now walks
  each profile's own references (workload, `daemoneye`, mixins) through
  `resolve_kit_ref`, and skips everything that is not a directory under
  `kits_dir`, an unseeded `daemoneye` included. The skip test now covers
  `./argkit` and the unseeded mixin. `config::kit_basename` is public for
  the args lookup.
- **`src/shell/sbx.rs` went over the 800-line production cap** (840,
  `production_files_fit_the_cap`). Kit validation moved, unchanged, to a
  child module `src/shell/sbx_kit.rs`, re-exported from `shell::sbx`.
  `first_non_empty_line` is `pub(super)`. CLAUDE.md's `sbx.rs` row names
  the module.
- The executor's runs left the sbx daemon **running**; it is stopped
  again.

Files beyond the closed list: `src/shell/sbx_kit.rs` (new),
`src/shell/mod.rs` and `src/config/sandbox.rs`, for the two fixes above.

### Update — 2026-12-03 (evidence)

```
$ grep -n '"--offline"' src/shell/sbx.rs
(no output, exit 1)
```

Mutation (`parse_kit_validate` answers `Valid` for exit 0 with unreadable
stdout), then restored:

```
thread 'daemon::executor::sbx::tests::parse_kit_validate_reports_no_answer_as_unchecked' (622187) panicked at src/daemon/executor/sbx_tests.rs:132:5:
assertion `left == right` failed: exit 0 with unreadable output is never Valid: Valid { warnings: [] }
  left: Valid { warnings: [] }
 right: Unchecked { reason: "unreadable sbx kit validate output" }
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3420 filtered out; finished in 0.00s
```

After the restore: `test result: ok. 1 passed`.

Live run (`sbx daemon start --detach`, run, `sbx daemon stop`):

```
sbx version: v0.55.0
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.65s
$ sbx ls --json
[]
$ sbx daemon status --json
{
  "status": "stopped",
  "socket": "/home/matt/.local/state/sandboxes/sandboxes/sandboxd/sandboxd.sock"
}
```

Gates, on the final tree:

```
$ cargo fmt --all -- --check
(exit 0)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 17.66s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3411 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.01s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.53s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.53s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.94s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Architect:** done (takeover).
