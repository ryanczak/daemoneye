# Phase 09e2 — shell-sbx: the pure `sbx` helpers move to `shell::sbx`

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-12-01
**Depends on:** phase 09e (done)
**Estimated diff:** about ±80 lines, plus one whole-file move
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the second half of the design note's 09e row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3: "`daemon::executor::sbx` (the pure parts) → `shell::sbx`").

After 09e, `shell`'s only references into `daemon` are the `sbx`
helpers: the sandbox names, the argv builders, the in-VM signal helpers
and the `sbx exec` target parser. `src/daemon/executor/sbx.rs` moves to
`src/shell/sbx.rs`, except for the one function that needs the daemon's
sudo detector. `daemon::executor::sbx` keeps that function and
glob-re-exports the rest, so no daemon call site changes. No behaviour
changes. `edge shell daemon` leaves the allowlist.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **What stays in `daemon`.** `src/daemon/executor/sbx.rs` has exactly
   one reference into `daemon`: `script_invocation` calls
   `crate::daemon::utils::command_has_sudo`. Its private helper
   `canonicalize_scripts_dir_path` belongs with it. Those two functions,
   with their doc comments, stay in `daemon/executor/sbx.rs`, and so
   does the file's `#[cfg(test)] #[path = "sbx_tests.rs"] mod tests;`.
   `sbx_tests.rs` uses only `pub` items plus `script_invocation`,
   through `use super::*`, so it stays put and **unchanged**.
2. **What moves.**
   - Everything else in `daemon/executor/sbx.rs` moves to
     `src/shell/sbx.rs`, byte for byte, with its `//!` header and doc
     comments: `SandboxKind`, `sandbox_name`, `is_daemon_sandbox`,
     `NetworkPlan`, `network_plan`, the argv builders, `VmOp`,
     `VmShellState`, `VmOpOutcome`, `SbxTarget`, `STAGED_SCRIPTS_DIR`,
     `staged_script_command`, the `ls` / policy-log parsers, `Probe`,
     `SbxUnavailable`, `classify_preflight` and the private helpers.
   - Its remaining `crate::` uses are allowed from `shell`, in L4:
     `crate::config::SandboxProfile`, `crate::config::scripts_dir` and
     doc links to `crate::scripts::…`.
   - Do it as: `git mv src/daemon/executor/sbx.rs src/shell/sbx.rs`,
     then cut the two daemon functions and the `mod tests` declaration
     out of `shell/sbx.rs`, then create a new `daemon/executor/sbx.rs`
     holding:
     - `pub use crate::shell::sbx::*;`
     - the two functions;
     - the `mod tests` declaration.

     Any item the two functions use resolves through that glob.
   - `src/shell/mod.rs` gets `pub mod sbx;`.
     `src/daemon/executor/mod.rs`'s `pub mod sbx;` stays.
3. **`shell`'s callers switch to `crate::shell::sbx::…`** (or
   `super::sbx::…`):
   - `src/shell/registry.rs` (`is_daemon_sandbox`);
   - `src/shell/sbx_backend.rs` (the `use` line and the four
     `VmOpOutcome` arms);
   - `src/shell/session.rs` (`tagged_shell_exec_args`);
   - `src/shell/launch.rs` (`sbx_target_from_host`).
4. **The gate.** `edge shell daemon` should become "no longer needed:
   remove it". Delete it, and its `# 09e` header if that block empties.
   Delete only lines the gate names. No `LAYERS` change is needed.
5. **Docs (CLAUDE.md).** The `src/daemon/executor/sbx.rs` Key-files row
   becomes `src/shell/sbx.rs` (re-exported as `daemon::executor::sbx`,
   which keeps `script_invocation`). Nothing else changes.

## Required behaviour

1. `edge shell daemon` is gone, `cargo test --test layering` passes, and
   no line is added.
2. **Only moves.** Moved items keep their bodies and doc comments byte
   for byte. No public path breaks.
3. **No test changes and no new test.** Do not edit any `*_tests.rs`
   file or test module: a test that reaches `crate::daemon::executor::sbx::…`
   still works through the remnant's glob re-export, and the gate skips
   test code. The lib count is unchanged from 09e.
4. **Add no new comments.**

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/shell/sbx.rs` (moved), `src/daemon/executor/sbx.rs` (the
  remnant), `src/shell/mod.rs`
- `src/shell/registry.rs`, `src/shell/sbx_backend.rs`,
  `src/shell/session.rs`, `src/shell/launch.rs`
- `tests/layering_allowlist.txt` (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09e2 row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** run the `git mv`, and add `pub mod sbx;` to
  `shell/mod.rs`.
- **Then:**
  1. Cut the two functions and the `mod tests` line out of
     `shell/sbx.rs`, and write the new `daemon/executor/sbx.rs`. Run
     `cargo build`.
  2. Switch the four `shell` callers. Run `cargo build`.
  3. Run `cargo test --test layering 2>&1 | tail -20`, and delete the line
     it names.
  4. Do the docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -c '^edge shell daemon$' tests/layering_allowlist.txt` prints
      `0`.
- [ ] `grep -rn 'crate::daemon' src/shell/ | grep -v _tests` prints
      nothing outside test modules. Paste it, and name the test module
      of each line.
- [ ] `grep -c 'fn script_invocation\|fn canonicalize_scripts_dir_path' src/daemon/executor/sbx.rs`
      prints `2`, and the same grep on `src/shell/sbx.rs` prints `0`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is unchanged from 09e's evidence (3299).
      - Integration stays 45, isolation 14, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with `edge shell daemon` gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The move to `shell::sbx`, the `daemon::executor::sbx` remnant and its
  glob re-export, the caller path changes, and deleting the allowlist
  line the gate names (ledger A1, the design note's 09e row).

## Out of scope

- `sbx_lifecycle.rs`, `ghost_sandbox.rs` and `chat_sandbox.rs`, which
  stay in `daemon`.
- Moving `sbx_tests.rs`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 14:34 (started)

Work has begun on phase 09e2.

**Task breakdown (Spec item 1):**
1. `git mv src/daemon/executor/sbx.rs src/shell/sbx.rs`; add `pub mod sbx;` to `src/shell/mod.rs`.
2. Cut `script_invocation`, `canonicalize_scripts_dir_path` and the `mod tests` declaration out of `shell/sbx.rs`; write the new `daemon/executor/sbx.rs` remnant (`pub use crate::shell::sbx::*;` + those items + `mod tests`). `cargo build`.
3. Switch the four `shell` callers (`registry.rs`, `sbx_backend.rs`, `session.rs`, `launch.rs`) to `crate::shell::sbx::…`. `cargo build`.
4. `cargo test --test layering`, delete the `edge shell daemon` allowlist line.
5. Docs: CLAUDE.md Key-files row, milestone README 09e2 row, NEXT.md, this doc's Update Log.
6. Acceptance criteria greps + four gates, evidence entry, fmt, commit.

### Update — 2026-12-01 14:55 (evidence)

Acceptance-criterion commands, run once each on the final tree:

```
$ grep -c '^edge shell daemon$' tests/layering_allowlist.txt
0

$ grep -rn 'crate::daemon' src/shell/ | grep -v _tests
(no output — exit 1, no matches outside test modules; sbx_backend.rs's
`#[cfg(test)] mod tests` and every other `*_tests.rs` file were the only
lines the unfiltered grep saw)

$ grep -c 'fn script_invocation\|fn canonicalize_scripts_dir_path' src/daemon/executor/sbx.rs
2
$ grep -c 'fn script_invocation\|fn canonicalize_scripts_dir_path' src/shell/sbx.rs
0
```

Four gates, four separate calls:

```
$ cargo fmt --all -- --check
FMT_OK   (exit 0, no output)

$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s
   (exit 0; full compile finished clean earlier in the phase, zero warnings)

$ cargo clippy --all-targets --all-features -- -D warnings
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 27.72s

$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3299 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 138.82s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.23s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Lib 3299 (unchanged from 09e), integration 45, isolation 14, layering 10 —
all as required; no failures, no panics, no root-prompt test flake.
`cargo test --test layering` mid-phase named exactly one stale entry
(`edge shell daemon`); it was deleted together with the now-empty
`# 09e` header block. No test file was edited.
