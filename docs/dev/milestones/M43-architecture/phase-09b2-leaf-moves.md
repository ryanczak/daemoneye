# Phase 09b2 — leaf-moves: four small moves remove three more back edges

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-30
**Depends on:** phase 09b (done)
**Estimated diff:** about ±250 lines, almost all of it moved
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the second slice of the design note's "09b leaf inversions"
row ([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3, PE decisions 2026-11-30). The row's ten edges are split three ways:
- 09b did the five config-side edges;
- **09b2** (this phase) does three edges whose fix is a small pure
  function moving down a layer;
- 09b3 does `ipc ↔ agents` and `agents → daemon`, where whole type
  modules move into `ipc`.

Each fix is a **move**, and the old path keeps working through a
re-export. No behaviour changes. When this phase is done, the gate
`tests/layering.rs` no longer needs these three lines of
`tests/layering_allowlist.txt`:

```
edge daemon cli
edge memory search
edge session_store daemon
```

## Facts (pre-verified 2026-11-30 — do not re-derive)

`daemon → cli` has two production references. (The
`approval_for_tests` call in `dispatch_send_input.rs` is inside
`mod tests`, and the gate skips it.)

1. **`escape_controls`.**
   - It is used by `src/daemon/executor/knowledge/shell_screen.rs`
     `program_line`, through `use crate::cli::render::escape_controls;`.
   - It lives in `src/cli/render.rs`, and calls that file's private
     `fn visible_control(ch)`, which `render.rs` also uses itself.
   - Move **both** functions, with their doc comments, to `src/util.rs`:
     - `visible_control` becomes `pub(crate)`;
     - `escape_controls` stays `pub`.
   - `render.rs` then:
     - imports `visible_control` from `crate::util`;
     - re-exports with `pub use crate::util::escape_controls;`, so its
       other users keep `crate::cli::render::escape_controls`.
   - `shell_screen.rs`'s import becomes
     `use crate::util::escape_controls;`.
2. **`format_reload`.**
   - It is used by `src/daemon/executor/file_ops/ops.rs`, through
     `crate::cli::commands::format_reload`.
   - It is pure, and lives in `src/cli/commands/reload.rs`. It moves to
     `src/config/handle.rs`, beside the reload report it formats.
   - `reload.rs` gets `pub use crate::config::format_reload;`. Then:
     - `cli/commands/mod.rs`'s `pub use reload::{format_reload, run_reload};`
       stays valid;
     - so does the `use super::format_reload;` in `reload.rs`'s tests,
       which stay in `reload.rs`, **unchanged**.
   - `ops.rs` calls `crate::config::format_reload`, and its doc link
     changes to match.

**`memory → search`.**

3. **`json_to_readable`** (`src/search.rs`, `pub(crate)`, pure
   `serde_json`) moves to `src/util.rs`.
   - `search.rs` gets `pub(crate) use crate::util::json_to_readable;`,
     so `search.rs` and `search_tests.rs` keep their calls.
   - Three callers change their path to `crate::util::json_to_readable`:
     - `src/memory/index/mod.rs`;
     - `src/memory/index/reconcile.rs`;
     - `src/daemon/utils/event_log.rs`.

**`session_store → daemon`.**

4. **The tail-repair functions.**
   - `src/session_store.rs` calls
     `crate::daemon::session::apply_capped_tail`.
   - That function, in `src/daemon/session.rs`, calls the same file's
     `next_clean_turn_start` and `crate::daemon::digest::repair_tail_head`
     (in `src/daemon/digest.rs`).
   - All three are pure over `crate::ai::Message`. Move all three, with
     their doc comments, to `src/session_store.rs`.
   - Then:
     - `daemon/session.rs` gets
       `pub use crate::session_store::{apply_capped_tail, next_clean_turn_start};`;
     - `daemon/digest.rs` gets `pub use crate::session_store::repair_tail_head;`.
   - Every `crate::daemon::session::…` / `crate::daemon::digest::…` call
     site, and every test, keeps its path.
   - `session_store.rs` calls the moved `apply_capped_tail` directly.

**The gate.** Delete the three allowlist lines above. `cargo test --test layering`
then passes. If a line is still needed, the gate prints the remaining
reference; fix that reference rather than keeping the line.

## Required behaviour

1. **The three allowlist lines are gone,** and `cargo test --test layering`
   passes.
2. **Only moves.** No moved item's body changes, apart from
   `visible_control` turning `pub(crate)` and the `crate::…` paths inside
   bodies. No public path breaks: every old path resolves through a
   re-export.
3. **No test changes,** and no new test.
4. **Add no new comments.** Moved items keep their doc comments.
   `tests/hygiene.rs` stays green, with its allowlist unchanged.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/util.rs`, `src/cli/render.rs`, `src/cli/commands/reload.rs`,
  `src/config/handle.rs`
- `src/daemon/executor/knowledge/shell_screen.rs`,
  `src/daemon/executor/file_ops/ops.rs`
- `src/search.rs`, `src/memory/index/mod.rs`,
  `src/memory/index/reconcile.rs`, `src/daemon/utils/event_log.rs`
- `src/session_store.rs`, `src/daemon/session.rs`, `src/daemon/digest.rs`
- `tests/layering_allowlist.txt`, this doc, the milestone README's 09b2
  row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** delete the three allowlist lines. Run
  `cargo test --test layering 2>&1 | tail -20`. It fails, naming each
  edge's references. That output is your checklist.
- **Then do moves 1 to 4 in order.** After each move, run `cargo build`
  and then `cargo test --test layering 2>&1 | tail -5`.
- **Make a file edit at least every 10 turns.**
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **The `clippy --fix` hook removes imports that only tests use.** If a
  re-export is used only by tests, gate it with `#[cfg(test)]`, or keep it
  `pub`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -cE '^edge (daemon cli|memory search|session_store daemon)$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `grep -n 'crate::daemon' src/session_store.rs` prints nothing, or
      only lines inside its `#[cfg(test)]` module. Paste it.
- [ ] `grep -rn 'fn escape_controls\|fn visible_control\|fn json_to_readable' src/util.rs | wc -l`
      prints `3`.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3298**. Integration stays 45, isolation 13,
        and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with the three lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The four moves and their re-exports, and deleting the three allowlist
  lines (ledger A1; PE decisions D1–D4, 2026-11-30).

## Out of scope

- `ipc ↔ agents` and `agents → daemon`: that is 09b3.
- Moving any test.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 (started)

Work has begun on the three back-edge removals (`daemon → cli`, `memory → search`, `session_store → daemon`) via the four authorized pure-function moves.

**Task breakdown (Spec 1):**
1. Delete the three allowlist lines; run `cargo test --test layering` to get the reference checklist.
2. Move `escape_controls` + `visible_control` from `src/cli/render.rs` to `src/util.rs` (visible_control → `pub(crate)`), re-export `escape_controls` from `render.rs`, and fix `shell_screen.rs`'s import.
3. Move `format_reload` from `src/cli/commands/reload.rs` to `src/config/handle.rs`; re-export from `reload.rs`; `ops.rs` calls `crate::config::format_reload`.
4. Move `json_to_readable` from `src/search.rs` to `src/util.rs`; `pub(crate) use` in `search.rs`; three callers re-point to `crate::util::json_to_readable`.
5. Move `apply_capped_tail`, `next_clean_turn_start`, `repair_tail_head` into `src/session_store.rs`; re-export from `daemon/session.rs` and `daemon/digest.rs`.
6. Run the acceptance-criteria greps; run the four gates once each and capture output into an `(evidence)` entry; `cargo fmt --all`; commit.

### Update — 2026-12-01 (evidence)

Acceptance-criteria greps, run once each on the final tree:

```
$ grep -cE '^edge (daemon cli|memory search|session_store daemon)$' tests/layering_allowlist.txt
0

$ grep -n 'crate::daemon' src/session_store.rs
(no output — exit 1, no matches anywhere in the file, test module included)

$ grep -n 'fn escape_controls\|fn visible_control\|fn json_to_readable' src/util.rs | wc -l
3
```

The four gates, run once each in four separate tool calls:

```
$ cargo fmt --all -- --check
(no output, exit 0)

$ cargo build 2>&1 | tail -20
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
(zero warnings)

$ cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -20
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.88s

$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3298 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.62s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.47s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.29s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Counts match the requirement: lib 3298, integration 45, isolation 13, layering 10.

`cargo test --test layering` (after the moves, allowlist lines deleted):

```
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
```
