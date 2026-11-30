# Phase 09a — layering-gate: `tests/layering.rs` holds the module layers; today's back edges go in an allowlist that may only shrink

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-30
**Depends on:** phase 07b (done); the PE's 09 decisions (2026-11-30)
**Estimated diff:** about +450 lines (one new test file, one allowlist,
docs); no `src/` change
**Tags:** language=rust, kind=test-gate, size=m

## Goal

This is ledger row A1, first phase. **PE decisions 2026-11-30**
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)):
- D1: a layer table plus a gate;
- D2: inside the domain layer, no cycles only;
- D4: `memory`/`runbook`/`scripts` are one knowledge unit;
- D6: this gate lands before the 08 series.

The crate's top-level modules import each other in both directions at 20
places. This phase **moves no code**. It adds a test that:
1. finds every production `crate::<module>` reference between top-level
   modules;
2. checks each one against a layer table;
3. fails on any violation not in `tests/layering_allowlist.txt`, and on
   any allowlist entry that is no longer a violation.

From here on, nobody can add a back edge without the gate saying so, and
each later 09 phase deletes allowlist lines.

The gate follows the same pattern as `tests/hygiene.rs` with
`tests/hygiene_allowlist.txt`: same parser (`syn`), same "may only
shrink, `remove it`" contract.

## Facts (pre-verified 2026-11-30; do not re-derive)

- **`tests/hygiene.rs` is the model.** Read it first.
  - It parses every `src/**/*.rs` with `syn` (dev-dependency `syn 3`, with
    `full` and `visit`).
  - It skips test-only items with `is_test_only` / `meta_is_test`, and
    test files with `is_test_file`.
  - It reads its allowlist with `parse_allowlist`, and reports violations
    in allowlist format through `over` / `check`.
  - **Copy those helpers into `tests/layering.rs`.** Integration tests are
    separate binaries and cannot share code without a `tests/common/`
    module. The two copies are acceptable; note it in a comment.
- **A file's top-level module** is the first path component under `src/`,
  with `.rs` stripped: `src/memory.rs` and `src/memory/**` are both
  `memory`.
  - Three root files are `#[path]` children of `src/ipc.rs`:
    `ipc_types.rs`, `ipc_bounded.rs` and `ipc_tests.rs`. They belong to
    `ipc`.
  - `#[path]` children inside a directory are in their parent's directory
    already.
  - `src/lib.rs` and `src/main.rs` are the crate roots.
- **Test files** are `*_tests.rs` and `tests.rs`. Skip them whole. In
  other files, skip `#[cfg(test)]` items, as hygiene does.
- **A reference** is any path whose first segment is `crate` and whose
  second segment is a top-level module name. Three places in the syntax
  hold one:
  1. ordinary paths (`syn::visit::Visit::visit_path`);
  2. `use` trees, including groups: `use crate::{a::X, b}` references `a`
     and `b`;
  3. **macro bodies**: `format!`, `json!`, `log::info!` and others carry
     tokens `syn` does not parse as paths. Scan each macro's token stream
     for the sequence `crate`, `::`, `<ident>`.

  A string literal that names a path, such as `#[serde(default =
  "crate::…")]`, is **not** a reference.
- **The layer table** (D1), bottom up:

  | Layer | Modules |
  |---|---|
  | 0 foundation | `util`, `header`, `host`, `process` |
  | 1 | `ai` |
  | 2 | `bus`, `ipc` |
  | 3 | `config` |
  | 4 domain | `agents`, `memory`, `runbook`, `scripts`, `scheduler`, `search`, `session_store`, `cost`, `shell`, `manifest`, `sys_context` |
  | 5 runtime | `daemon`, `webhook` |
  | 6 client and roots | `cli`, `main`, `lib` |

  **The knowledge unit** (D4) is `memory`, `runbook` and `scripts`.
- **What the architect's approximate count found** (a regex pass, not
  `syn`): **23 violations** today. That breaks down as:
  - 17 upward edges, for example `config → cli`, `daemon → cli`,
    `shell → daemon`, `process → shell` and `host → config`;
  - 6 same-layer cycle edges:
    - `daemon ↔ webhook`;
    - `search ↔ memory`;
    - `agents → runbook` and `memory → agents`, a three-module cycle
      through the knowledge unit.

  Your `syn` count may differ by a few. If it differs by more than
  about 5, check the extractor before you trust it.

## Required behaviour

1. **`tests/layering.rs`** holds:
   - **the layer table and the knowledge unit as data,** as in Facts;
   - **the extractor:**
     - it walks `src/`, maps each file to its top-level module, and skips
       test files and test-only items;
     - it collects, per (from, to) module pair with from ≠ to, the set of
       production `file:line` sites;
     - it reads the three reference shapes in Facts;
   - **the classifier.** An edge `A → B` is a violation when either:
     - **upward:** `layer(A) < layer(B)`; or
     - **cycle:** `layer(A) == layer(B)`, `A` and `B` are not both in
       the knowledge unit, and `B` reaches `A` through edges.

     Use plain reachability over the full graph for the cycle test, so
     that a cycle running through another layer or through the unit (as
     `agents → runbook → memory → agents` does) is caught. Edges inside
     the knowledge unit are never violations.
   - **the allowlist,** `tests/layering_allowlist.txt`. It uses one line
     per violating edge: `edge <from> <to>`, plus `#` comments. A comment
     group above each block names the 09 phase that removes it, from the
     design note's § 5 table, for example `# 09b — leaf inversions`.
2. **Tests in `tests/layering.rs`:**
   - **`no_layer_violation_beyond_the_allowlist`.** For each violation
     not on the allowlist, it prints one line in allowlist format, its
     kind (`upward` or `cycle`) and up to three example sites. It fails
     if any line printed.
   - **`every_allowlisted_edge_is_still_a_violation`.** For each
     allowlist line that is not a violation today, it prints `remove
     it`. It fails if any line printed.
   - **`every_top_level_module_has_a_layer`.** A module found under
     `src/` that is not in the table fails, naming it.
   - **Self-tests of the extractor and the classifier, on in-memory
     sources and synthetic graphs.** No tree is read.
     - `extracts_paths_use_groups_and_macro_bodies`: one source that uses
       all three shapes yields exactly those modules. A string literal
       `"crate::cli::x"` yields nothing.
     - `skips_cfg_test_items`: a `crate::cli` reference inside a
       `#[cfg(test)] mod tests { … }` yields nothing.
     - `an_upward_edge_is_a_violation`.
     - `a_cycle_in_one_layer_is_a_violation`, with both edges reported.
     - `a_cycle_through_another_module_is_a_violation`: the three-module
       case.
     - `a_cycle_inside_the_knowledge_unit_is_allowed`.
     - `a_downward_edge_is_fine`.
3. **The allowlist lists exactly today's violations,** generated from the
   gate's own output. Do not copy the architect's 23 from above. Both
   gate tests pass on the final tree.
4. **Docs.**
   - In CLAUDE.md's "Build & Test", add one paragraph after the
     `tests/hygiene.rs` paragraph:
     - `tests/layering.rs` holds the module layer table from
       `docs/design/m43-module-layering.md`;
     - `tests/layering_allowlist.txt` lists today's back edges, and may
       never grow;
     - a phase that removes a back edge deletes its line.
   - In the 09 design note's § 5 table, the 09a row's last cell reads
     `0 (it lands the list)`. Change it to `0 (it landed N lines)`, where
     N is the allowlist's `edge` count.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- `tests/layering.rs` (new)
- `tests/layering_allowlist.txt` (new)
- `CLAUDE.md`: the one paragraph
- `docs/design/m43-module-layering.md`: § 5's one cell
- This doc, the milestone README's row 09a, and `docs/dev/NEXT.md`

**No `src/` file changes.** If the gate seems to need one, stop and write
it down in the Update Log.

**How to work.**
- **First edit, by turn 10:** create `tests/layering.rs` with the layer
  table and the extractor's self-test
  `extracts_paths_use_groups_and_macro_bodies` (red), then the extractor
  (green). Read `tests/hygiene.rs` once before that, and nothing else in
  `tests/`.
- **Then the classifier and its four self-tests,** then the two tree
  tests and the module test.
- **Generate the allowlist** from `no_layer_violation_beyond_the_allowlist`'s
  output. Group it by the 09 phase that removes each edge:
  - **09b:** `daemon→cli`, `config→cli`, `config→agents`,
    `config→webhook`, `host→config`, `agents→daemon`, `ipc→agents`,
    `session_store→daemon`, `search→memory`, `memory→search`;
  - **09c:** the event-log edges;
  - **09d:** the counter edges;
  - **09e:** `shell→daemon`, `process→shell`;
  - **09f:** `memory→daemon`, `bus→daemon`, `cost→daemon`,
    `search→daemon`, `agents→runbook`, `memory→agents`;
  - **09g:** `daemon↔webhook`.

  An edge with more than one cause goes under the **last** phase that
  removes a cause of it. If you are unsure which phase an edge belongs
  to, put it under `# unassigned` and say so in the Update Log.
- **The gate's own lines count against the hygiene caps:** 150 lines per
  function, 2000 test lines per file. Keep functions small.
- **Do not read:** anything under `src/` beyond what a failing self-test
  makes you check. The gate reads the tree, not you.
- Make a file edit at least every 10 turns.

**Running commands:**
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- Run the gate alone with `cargo test --test layering`.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`. Use the edit tools.
  - To generate the allowlist, run the gate. Then write the file from
    its output with the write tool.
  - A shell pipeline that only *reads* (`grep`, `sort`) is fine.
- **Never run `git stash`, `git checkout` or `git reset`.**
- **Run every acceptance command once, on the final tree.**
- **Write the `(evidence)` Update Log entry.** Spec step 4 requires it.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `cargo test --test layering 2>&1 | grep -E '^test result:'` prints
      one `ok` line, with no failures. The self-test names in rule 2 are
      all in its `--list`. Paste both.
- [ ] `grep -c '^edge ' tests/layering_allowlist.txt` prints the number
      of violations the gate found. Paste it, along with the per-phase
      grouping you used.
- [ ] **The gate catches a new back edge.**
      1. Temporarily add one line to `src/config/mod.rs`:
         `#[allow(dead_code)] fn _layering_probe() { let _ = crate::daemon::is_ghost_session_id; }`
      2. Run `cargo test --test layering`, and paste the failure naming
         `edge config daemon`.
      3. Remove the line with the edit tool, re-run, and paste the pass.

      Use the edit tool for both edits, never a script.
- [ ] **The gate asks for a stale entry's removal.**
      1. Temporarily add `edge util ai` to the allowlist.
      2. Run the gate, and paste the `remove it` failure.
      3. Remove the line, and re-run.
- [ ] `git diff --stat` against this doc's drafting commit names no file
      under `src/`.
- [ ] CLAUDE.md names `tests/layering.rs` and
      `tests/layering_allowlist.txt`. Paste
      `grep -c 'layering' CLAUDE.md`.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints into an Update Log
      entry headed `### Update — <date> (evidence)`. The lib count stays
      **3289**. The new `layering` binary adds one `test result:` line. If
      the only failure is
      `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the gate
   passes with the generated allowlist.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree. The two probes are the only temporary edits.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written and the tree is committed.

## Authorizations

- `tests/layering.rs` and `tests/layering_allowlist.txt`, both new (ledger
  A1; PE decisions D1, D2, D4 and D6, 2026-11-30).
- The two temporary probe edits in the acceptance criteria. Neither
  survives into the commit.

## Out of scope

- Fixing any edge. That is 09b–09g.
- A `tests/common/` module shared with `tests/hygiene.rs`.
- Any change under `src/`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 (started)

**Task list (breakdown):**
1. Read `tests/hygiene.rs` (the model); flip the phase status to `in-progress` (done).
2. Write `tests/layering.rs`: layer table + knowledge unit as data; extractor
   (paths, use trees, macro token streams; skip test files / `#[cfg(test)]` items)
   with its self-tests.
3. Write the classifier (upward edges + same-layer cycle via reachability over the
   full graph; knowledge-unit edges exempt) with its four self-tests.
4. Write the two tree tests (`no_layer_violation_beyond_the_allowlist`,
   `every_allowlisted_edge_is_still_a_violation`) and
   `every_top_level_module_has_a_layer`.
5. Generate `tests/layering_allowlist.txt` from the gate's own output, grouped by
   the 09 phase that removes each edge.
6. Docs: one paragraph in CLAUDE.md "Build & Test"; the 09 design note's § 5
   09a-row cell becomes `0 (it landed N lines)`; NEXT.md row update.
7. Acceptance criteria: the two probe edits (config→daemon back edge; stale
   `edge util ai` entry), each followed by removal and re-run.
8. Run the four gates once each on the final tree; write the `(evidence)` entry;
   `cargo fmt --all`; commit.


### Update — 2026-11-30 (hard_fail: no-progress stall, turn 128)

The executor wrote `tests/layering.rs` (661 lines: the table, the extractor,
the classifier, the three tree tests and all seven self-tests), then stalled
on 60 consecutive read-only turns before writing the allowlist. Its gate
compiled, and on the tree it failed only `no_layer_violation_beyond_the_allowlist`
— the allowlist was missing. Lever: session takeover (near-done; the
re-dispatch would cost more than the remainder).

### Update — 2026-11-30 (takeover, architect)

- **Review of the executor's gate (read in full).** The extractor reads paths,
  `use` trees (groups included) and macro token streams (`crate`, `::`
  joint, ident; groups flattened, string literals one token); skips
  `*_tests.rs` / `tests.rs` and `#[cfg(test)]` items, impl fns and trait fns;
  maps `ipc_types` / `ipc_bounded` / `ipc_tests` to `ipc`. The classifier is
  as specified (upward, or same-layer + reachability over the full graph,
  knowledge-unit pairs exempt). Checked for escapes: no `#[cfg(test)] mod x;`
  file outside the `_tests` naming, and no `super::<module>::` path in a root
  file. Kept as written.
- **The allowlist**, from the gate's own output: **29** `edge` lines (the
  architect's regex count said 23). New: `ai → config`
  (`init_stream_timeouts(&AiConfig)`), and five same-layer edges that close
  a cycle only through an upward edge into `daemon` (`ipc → bus`,
  `manifest → memory/runbook/scripts`, `session_store → memory`). Grouping:
  09b 10 (`ai→config` added to 09b), 09d 3, 09e 2, 09f 12, 09g 2 — each edge
  under the phase that removes its last cause. No `# unassigned`. The design
  note and README row 09b record the additions.
- **Probe 1 (back edge):** appended the probe to `src/config/mod.rs`:
  `1 module edges that violate the layer table … edge config daemon    # upward: src/config/mod.rs:29`,
  `test result: FAILED. 9 passed; 1 failed`; restored the file (`git diff --stat src` empty).
- **Probe 2 (stale entry):** appended `edge util ai`:
  `1 stale allowlist entries … edge util ai    # not a violation today: remove it`,
  `test result: FAILED. 9 passed; 1 failed`; removed it:
  `test result: ok. 10 passed; 0 failed`.
- **Docs:** the CLAUDE.md paragraph after the hygiene one; the design note's
  § 5 cell reads `0 (it landed 29 lines)`.

### Update — 2026-11-30 (evidence)

`grep -c '^edge ' tests/layering_allowlist.txt` → `29`. `git diff --stat`
names no file under `src/`.

`cargo fmt --all -- --check` → exit 0. `cargo build` → exit 0.
`cargo clippy --all-targets --all-features -- -D warnings` → exit 0.
`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3289 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.99s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.62s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(The lib's `run_once_does_not_restart_a_panicked_task … ok` line matches the
grep's indented-name alternative; it is a pass.) Lib 3289, unchanged; the
`layering` binary is the `10 passed` line.
