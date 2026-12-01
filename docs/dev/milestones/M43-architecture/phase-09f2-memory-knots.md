# Phase 09f2 — memory-knots: the epoch store moves into `memory`; reconcile lists agent namespaces from disk

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-12-01
**Depends on:** phase 09f (done)
**Estimated diff:** about ±200 lines, mostly moved
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the second half of the design note's 09f row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3). It covers two rows there:
- **`memory → daemon::context::epochs::read_epochs`:** "the epoch file
  reader (`read_epochs` and its record type) moves to `memory`, as
  storage. `daemon::context` keeps the logic that builds epochs".
- **`agents → runbook → memory → agents`:** "`reconcile` finds the
  namespaces by listing `agents/*/memory/` … so `memory` no longer calls
  `agents`".

After this phase `memory` reaches neither `daemon` nor `agents`. The
same-layer cycle lines that closed only through those edges leave the
allowlist with them.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **The epoch store → `crate::memory::epochs` (new file,
   `src/memory/epochs.rs`; `pub mod epochs;` in `src/memory.rs`).**
   - The first part of `src/daemon/context/epochs.rs` is the epoch
     **storage**. It runs from the `TALLY_LIST_CAP` const through the end
     of `append_epoch`, just before the `// ── Chapter rollup` comment.
     These items are all `pub`, and they move byte for byte with their doc
     comments:
     - `TALLY_LIST_CAP`;
     - `EpochTally` and its `merge` impl;
     - `EpochRecord`;
     - `epochs_file`, `read_epochs` and `append_epoch`.
   - Their `crate::` uses all point down from `memory` (L4), or at
     `memory` itself:
     - `crate::config::sessions_dir`, through the file's `use crate::config;`;
     - `crate::ai::mask_sensitive`;
     - `crate::memory::index::index_epoch`.

     The new file needs `use crate::config;`, `use std::io::Write;` and
     `use std::path::PathBuf;`.
   - **Stays in `daemon/context/epochs.rs`:** `ROLLUP_FOLD`,
     `RENDER_EPOCHS`, everything from "Chapter rollup" on, the `extract`
     child module, and the inline `#[cfg(test)] mod tests`, which stays
     **unchanged**.
   - The remnant gets
     `pub use crate::memory::epochs::{EpochRecord, EpochTally, TALLY_LIST_CAP, append_epoch, epochs_file, read_epochs};`.
     Every `crate::daemon::context::epochs::…` path and every
     `super::…` in the remnant and its tests keeps working.
   - Drop any `use` lines that only the moved code needed: the compiler
     and clippy will name them.
   - `src/memory/index/reconcile.rs` calls `crate::memory::epochs::read_epochs`.
2. **Agent namespaces from disk.** `reconcile.rs` `rebuild_memories`
   builds its namespace list as `"global"` plus
   `crate::agents::list_agents()?` names.
   - Replace that with `"global"` plus the name of every subdirectory `D`
     of `crate::config::agents_dir()` for which `D/memory` is a
     directory, sorted by name. A missing `agents_dir()` gives none.
   - That is the layout `memory::memory_dir_for_namespace` already owns:
     a non-global namespace's memory is under
     `agents/<ns>/memory/<category>`.
   - **The one, design-approved behaviour difference:**
     - `list_agents` skipped an agent directory with no valid
       `config.toml`. The scan still indexes such a directory's memories,
       if it has any.
     - An agent with a valid config and no `memory/` has nothing to index
       either way.
   - `list_agents` stays as it is for its other callers.
3. **A new test** in reconcile's tests (`src/memory/index/tests.rs`,
   beside the reconcile tests), named
   `reconcile_finds_agent_namespaces_from_disk`. It takes
   `crate::test_home()`, then:
   - writes one memory file under
     `agents/<name>/memory/knowledge/<key>.md`, using the frontmatter
     shape `add_memory` writes, **with no `config.toml`** for that agent;
   - writes a second agent directory with no `memory/`;
   - runs `reconcile_index()`;
   - asserts that the memory is in the index under namespace `<name>`
     (through `fts5_search` or a `memories` row count for that
     namespace).

   **Red first:** on today's tree it fails, because `list_agents` skips
   the configless directory. Paste the failing assertion, then the green
   `test result:` line.
4. **The gate.** No `LAYERS` change is needed. Run
   `cargo test --test layering 2>&1 | tail -30`, and delete exactly the
   lines it reports as "not a violation today: remove it". Expect:
   - `edge memory daemon` and `edge memory agents`;
   - some or all of `edge agents runbook`, `edge manifest memory`,
     `edge manifest runbook`, `edge manifest scripts`,
     `edge session_store memory`, `edge search memory` and
     `edge ipc bus`.

   Delete only lines the gate names, and never add one.
5. **Docs.** In CLAUDE.md:
   - if a row names `daemon/context/epochs.rs` as the epoch storage, add
     "(storage in `src/memory/epochs.rs` since M43 09f2)";
   - in the `src/memory/index.rs` row, `reconcile_index()` gets
     "(agent namespaces: every `agents/*/memory/` directory)".

   Check with `grep -n 'epochs\|reconcile_index' CLAUDE.md`.

## Required behaviour

1. `edge memory daemon` and `edge memory agents` are gone.
   `cargo test --test layering` passes, and no line is added.
2. **Only moves** for item 1: the moved items keep their bodies and doc
   comments byte for byte.
3. **No test changes** apart from the one new test. The lib count goes
   from 3299 to **3300**.
4. **Add no new comments,** beyond the new file's `//!` header and the
   test's doc comment.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/memory/epochs.rs` (new), `src/memory.rs`,
  `src/daemon/context/epochs.rs`
- `src/memory/index/reconcile.rs`, `src/memory/index/tests.rs` (the new
  test only)
- `tests/layering_allowlist.txt` (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09f2 row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** write the red test. Run it by name, and paste
  the failure.
- **Then:**
  1. Do item 2, the namespace scan. Run the test green.
  2. Do item 1, the epoch move. Read `daemon/context/epochs.rs` up to
     "Chapter rollup", in chunks of at most 120 lines. Write
     `src/memory/epochs.rs` with the Write tool, then cut the moved part
     and add the re-export. Run `cargo build`.
  3. Run the gate, delete the lines it names, then do the docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **`log_event` in a test without `crate::test_home()` panics.** Take
  `crate::test_home()` first in the new test.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -cE '^edge memory (daemon|agents)$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `grep -rn 'crate::daemon\|crate::agents' src/memory.rs src/memory/ | grep -v 'tests\.rs:\|_tests\.rs:'`
      prints only lines inside `#[cfg(test)]` modules or doc comments.
      Paste it, and classify each line.
- [ ] Red, then green, for
      `reconcile_finds_agent_namespaces_from_disk`. Paste the failing
      assertion, then the `test result:` line.
- [ ] Paste the gate output that named the lines you deleted.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count is **3300**.
      - Integration stays 45, isolation 14, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the new test
   passes and `cargo test --test layering` passes with the lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The epoch-store move and its re-export, the on-disk namespace scan
  with its one design-approved behaviour difference, the new test, and
  deleting the allowlist lines the gate names (ledger A1, the design
  note's 09f rows, PE 2026-11-30).

## Out of scope

- `list_agents` and the agent config loader.
- The epoch rollup, render and compaction logic, which stays in
  `daemon::context`.
- `webhook ↔ daemon` (09g).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 15:16 (started)

Work has begun. Status flipped to `in-progress` here and in the milestone
README's phase table. No code touched yet.

Task breakdown for this dispatch:

1. Write the red test `reconcile_finds_agent_namespaces_from_disk` in
   `src/memory/index/tests.rs`, run it by name, paste the failure.
2. Item 2 of the Facts: replace the `list_agents` namespace list in
   `rebuild_memories` with an on-disk scan of `agents_dir()`
   (`<dir>/memory` is a directory), sorted; missing dir gives none. Run
   the new test green.
3. Item 1 of the Facts: move the epoch store (`TALLY_LIST_CAP` through
   `append_epoch`) byte for byte to the new `src/memory/epochs.rs`, add
   `pub mod epochs;` to `src/memory.rs`, leave the rollup/render/extract
   side in `daemon/context/epochs.rs` with the `pub use` re-export, and
   keep its tests unchanged. `cargo build`.
4. Run `cargo test --test layering`, delete exactly the allowlist lines
   the gate names (`edge memory daemon`, `edge memory agents`, plus the
   stale lines it lists), and update CLAUDE.md's two rows.
5. Run the four acceptance-criteria greps, paste and classify output.
6. Run the four gates in four separate calls, paste into an `(evidence)`
   Update Log entry; lib count 3300.
7. `cargo fmt --all`, commit, confirm clean tree.
