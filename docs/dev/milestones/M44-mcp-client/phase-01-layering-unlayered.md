# Phase 01 — layering-unlayered: every `crate::X` reference resolves to a layered module

**Milestone:** M44 — MCP client
**Status:** done
**Drafted:** 2026-12-01
**Depends on:** none (M43 closed as 2.15.0)
**Estimated diff:** about +120 lines, all in `tests/layering.rs`
**Tags:** language=rust, kind=test-infra, size=s

## Goal

Ledger row A10. `tests/layering.rs` today drops every reference whose
target is not a source module: in `tree()`, an edge is skipped when
`!modules.contains(target)`. So `crate::webhook::…`, which goes through
the crate-root alias `pub use daemon::webhook;` in `src/lib.rs`, is never
checked, and neither is any future alias.

After this phase every production `crate::X` reference resolves to one
of three things:
- a **source module**;
- a **crate-root alias**, which resolves to the module it re-exports;
- a **`lib.rs` root item** (`TEST_HOME_LOCK`, `test_home_guard`,
  `TestHomeGuard`, …), which resolves to the module `lib`, already in
  the client layer.

A reference that resolves to none of these fails a new test, which names
its file and line.

## Facts (pre-verified 2026-12-01; do not re-derive)

1. **What is dropped today.** A probe printed every reference the
   `!modules.contains(target)` skip drops on the 2.15.0 tree. There were
   exactly two, both in `src/events.rs` `log_event_via`:
   - `crate::HOLDS_HOME_GUARD`, inside a `#[cfg(test)] assert!(…)`
     statement;
   - `crate::REAL_HOME`, inside a `#[cfg(test)] assert!(…)` statement.

   They are test-only **statements** inside a production function. The
   `Collector` skips `#[cfg(test)]` *items* (`is_test_only`), but not
   statements or expressions that carry the attribute. Every
   `crate::webhook::…` reference in `src/` today is inside a test module,
   so resolving the alias surfaces **no** new edge, and the allowlist
   stays empty.
2. **Crate-root aliases.** `src/lib.rs` has one: `pub use daemon::webhook;`.
   Resolve every top-level `use` item in `src/lib.rs` that is not
   test-only, in either of these forms:
   - `[crate::|self::]A::…::name` makes `name` resolve to `A`;
   - `… as alias` makes `alias` resolve to `A`.

   Here `A` is the top-level module of the path's first real segment.
   Use groups may appear. Parse `src/lib.rs` with `syn`, as the
   `Collector` does; do not hard-code `webhook`.
3. **`lib.rs` root items.** Every top-level item of `src/lib.rs` that is
   not a `mod` and not a `use` (`fn`, `static`, `struct`, `enum`,
   `const`, `type`, `trait`, `impl` targets, and items declared inside a
   `thread_local!` or other macro if you can read them) resolves to
   `lib`. `lib` is already in `LAYERS`, in the `("client and roots", 6, …)`
   row, so a production reference to a root item from a lower layer is
   correctly an upward edge. None exists today.
4. **Resolution order** for a reference's target `T`:
   1. `T` is a source module;
   2. `T` is a crate-root alias;
   3. `T` is a `lib.rs` root item;
   4. otherwise it is **unresolved**.

   An unresolved production reference goes into a new list on `Tree`
   (for example `unresolved: Vec<String>` holding
   `"<target> <- <file>:<line>"`), never silently dropped. A target equal
   to its own module (`T == from`, after resolution) still makes no
   edge.
5. **`LAYERS` and the allowlist do not change.** `tests/layering_allowlist.txt`
   keeps no `edge` line. If the resolution surfaces any violation, stop
   and write it in the Update Log: per Fact 1 none should appear, so a
   hit means a Fact is wrong. Never add an allowlist line.

## Required behaviour

1. **Skip test-only statements and expressions.** The `Collector` also
   skips any statement, expression or local that carries a `#[cfg(test)]`
   (or `cfg(any(test, …))`) attribute, by the same `meta_is_test` rule
   items use. After this, Fact 1's two references are not collected at
   all.
2. **Resolve aliases and root items** per Facts 2–4, in `tree()`, before
   the edge is recorded.
3. **New test `every_crate_reference_resolves_to_a_module`:** it asserts
   `tree().unresolved` is empty. Its failure message lists each
   unresolved reference with its file and line, and says to add a layer
   or fix the path.
4. **New self-tests,** on in-memory sources or pure functions, as the
   existing self-tests do. No tree is read.
   - `skips_cfg_test_statements`: a fn body holding
     `#[cfg(test)] assert!(crate::daemon::x());` and
     `#[cfg(test)] let _ = crate::bus::y();` collects neither `daemon`
     nor `bus`, while a plain `crate::ai::z()` in the same body is still
     collected.
   - `resolves_crate_root_aliases_and_items`: given a lib source with
     `pub use daemon::webhook;`, `pub use crate::shell::sbx as sandbox;`,
     `pub fn test_home_guard() {}` and `pub mod ai;`, the resolution
     maps:
     - `webhook` to `daemon` and `sandbox` to `shell`;
     - `test_home_guard` to `lib`;
     - `ai` to `ai`, as a module;
     - `nope` to unresolved.
   - Write the resolution as a function the test can call: for example
     one that takes the module set and the parsed lib roots and returns
     `Option<String>`. Name it as you like.
5. **Existing tests keep passing unchanged.** That includes
   `no_layer_violation_beyond_the_allowlist`,
   `every_allowlisted_edge_is_still_a_violation` and
   `every_top_level_module_has_a_layer`, and the existing self-tests
   are not edited.
6. **No change outside `tests/layering.rs`,** apart from the docs in the
   Statement of work. The lib count stays **3301**.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `tests/layering.rs`
- `CLAUDE.md`: in the `tests/layering.rs` paragraph near the top, after
  "including use groups and macro bodies", add that crate-root aliases
  and `lib.rs` items resolve to their module, test-only statements are
  skipped, and a reference that resolves to no module fails.
- this doc, the milestone README's 01 row, and `docs/dev/NEXT.md`

**How to work.**
- **First edit by turn 3:** write the two new self-tests (red: they do
  not compile, or they fail). Run `cargo test --test layering`, and
  paste the failure.
- **Then:**
  1. the statement skip; run the tests;
  2. the resolution and `unresolved`; run the tests;
  3. the `every_crate_reference_resolves_to_a_module` test;
  4. the CLAUDE.md sentence.
- **Probe, once:** to show the blind spot is closed, add one line to a
  production function in `src/search.rs` (L4):
  `let _ = crate::webhook::now_secs;`.
  - Run `cargo test --test layering 2>&1 | grep -E 'search|webhook|daemon|test result'`.
    It must now report the upward edge `search → daemon`, where the old
    gate would not.
  - Paste the output, then remove the line with the edit tool.
  - `git diff --stat src/` must print nothing. Paste that too.
- Use the edit tools for every change. No `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- **Make a file edit at least every 10 turns.**

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `cargo test --test layering 2>&1 | grep -E 'test result'`: layering
      passes with **13** or more tests (10 existing + 3 new).
- [ ] The red run of the two self-tests, then their green run. Paste
      both.
- [ ] The probe output showing `search → daemon` reported, and the empty
      `git diff --stat src/` after its removal.
- [ ] `grep -c '^edge ' tests/layering_allowlist.txt` prints `0`
      (a preservation criterion).
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3301**.
      - Integration stays 45, and isolation 14.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when every
   layering test passes and the probe has been run and removed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The `tests/layering.rs` changes, the probe line (added and removed),
  and the CLAUDE.md sentence (ledger A10, PE decision 2026-12-01).

## Out of scope

- Any `src/` change: the probe line must not survive.
- New `LAYERS` rows; `mcp` joins the table in phase 02.
- Resolving aliases declared below the crate root (for example
  `daemon::stats`). A `crate::daemon::stats::…` path already attributes
  to `daemon`, which is conservative.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-01 20:03 (started)

**Executor note:** work has begun on phase 01. Status flipped to
in-progress here and in the milestone README's 01 row.

**Task breakdown (Spec item 1):**

1. Write the two new self-tests (`skips_cfg_test_statements`,
   `resolves_crate_root_aliases_and_items`) red; run
   `cargo test --test layering` and paste the failure.
2. Add the statement/local-expression `#[cfg(test)]` skip to the
   `Collector`; run the tests.
3. Add crate-root alias / `lib.rs` root-item resolution and the
   `unresolved` list on `Tree`; run the tests.
4. Add the `every_crate_reference_resolves_to_a_module` gate test.
5. Run the probe (`let _ = crate::webhook::now_secs;` in
   `src/search.rs`), show `search → daemon` reported, remove the line,
   confirm `git diff --stat src/` is empty.
6. Add the CLAUDE.md sentence.
7. Run the four gates, write the `(evidence)` entry, commit.

### Update — 2026-12-01 (executor hard_fail → architect takeover)

The executor wrote the statement skip, the resolution (`lib_roots`,
`resolve_target`, `Tree.unresolved`) and the two self-tests. It then
stalled: 60 read-only turns, `NoProgressStall` at turn 176. At that point
`resolves_crate_root_aliases_and_items` was red on the rename case
(`sandbox` → `None`): `collect_use_names` bound `r.ident` (`sbx`), not
`r.rename`. The architect took over.

**Takeover changes (`tests/layering.rs` only):**
- `collect_use_names` + `use_prefix` replaced by one `use_bindings` walk.
  Each binding takes the module from its own path, so a rename binds its
  new name and a use group (`use crate::{ai::X, shell::y as z}`) resolves
  each name to its own module. The executor's `use_prefix` gave every
  name in a group the *first* item's module. A glob binds nothing.
- `tree()` panics if `src/lib.rs` cannot be read or parsed. It used to
  fall back to an empty root map, which would have reported every alias
  as unresolved, or hidden a parse break.
- Added the `every_crate_reference_resolves_to_a_module` test, which the
  executor had not written.
- The self-test gained two group cases (`Client` → `ai`,
  `starter` → `shell`).
- `expr_is_test_only` also covers the `Call`, `MethodCall`, `Assign` and
  `If` forms.

**Spec error (architect):** the probe line `crate::webhook::now_secs`
does not compile. `webhook::now_secs` is a `#[cfg(test)]` re-export
(`src/daemon/webhook/mod.rs:33-34`). The probe used
`crate::webhook::active_severity_rank`, which is `pub`, inside
`search_repository_with_namespaces`. Note that `search_repository` itself
is `#[cfg(test)]`, so a line there is skipped.

### Update — 2026-12-01 (evidence)

**Red** (the executor's tree, before the takeover):
```
test resolves_crate_root_aliases_and_items ... FAILED
assertion `left == right` failed: a renamed crate-root re-export resolves to its module
  left: None
 right: Some("shell")
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.64s
```
**Green:** `cargo test --test layering`
```
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.71s
```
**Probe.** With `let _ = crate::webhook::active_severity_rank;` in
`search_repository_with_namespaces`:
```
--- new gate:
edge search daemon    # upward: src/search.rs:36
test result: FAILED. 12 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s
--- old gate (HEAD) on the same tree:
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.65s
```
The probe was then removed: `git diff --stat src/` printed nothing.

`grep -c '^edge ' tests/layering_allowlist.txt` printed `0`.

**Gates:**
- `cargo fmt --all -- --check`: exit 0.
- `cargo build`: `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 33.41s`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished \`dev\` profile [unoptimized + debuginfo] target(s) in 38.55s`.
- `cargo test`:
```
test result: ok. 3301 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.20s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.46s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.20s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.67s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.88s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.79s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
(`cargo test`'s grep also matched one unrelated `test …panicked_task ... ok` line.)

### Update — 2026-12-01 (done — architect takeover)

Every acceptance criterion is met, with the probe substitution above.
The status is now `done`. Ledger A10 is closed.
