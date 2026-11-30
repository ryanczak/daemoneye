# Phase 05c — call-families-2: the memory and artifacts families become sub-enums of `CallKind`

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 05b (done)
**Estimated diff:** about +300 / −250 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

This is ledger row A6's last part. Phase 05b turned four families into
sub-enums of `CallKind`: `RunLog(RunLogCall)`, `File(FileCall)`,
`Schedule(ScheduleCall)` and `Shell(ShellCall)`. This phase does the same
for the two biggest families that are left:

| `CallKind` variant | Sub-enum | Its variants (names unchanged) | Family module |
|---|---|---|---|
| `Memory(MemoryCall)` | `MemoryCall` | `AddMemory`, `UpdateMemory`, `DeleteMemory`, `ReadMemory`, `ListMemories`, `SearchRepository`, `RecallContext`, `AwaitAgentResult` | `dispatch_memory.rs` |
| `Artifact(ArtifactCall)` | `ArtifactCall` | `WriteScript`, `ListScripts`, `ReadScript`, `DeleteScript`, `WriteRunbook`, `DeleteRunbook`, `ReadRunbook`, `ListRunbooks`, `CreateAgent`, `ReadAgent`, `ListAgents`, `DeleteAgent` | `dispatch_artifacts.rs` |

After this phase:
- `route` has one arm for each of the two families.
- `dispatch_memory` and `dispatch_artifacts` match their sub-enum
  exhaustively, and their `_ => bail!` fallbacks are gone.
- **Behaviour is unchanged:**
  - every tool name, summary and wire argument is the same;
  - every test passes, at the same count;
  - no model-facing string changes (M43 decision 4).

## Facts (pre-verified 2026-11-29; do not re-derive)

- **Follow phase 05b's pattern exactly.** Read these first; each is the
  model for one part of this phase:
  - the four sub-enums and their doc comments in
    `src/ai/types/pending.rs`, and their re-exports in
    `src/ai/types/mod.rs` and `src/ai/mod.rs`;
  - `impl_tool_args!`'s **family form** in `src/ai/tools/args.rs`. Its
    use looks like
    `impl_tool_args!(ScheduleCommandArgs => Schedule(ScheduleCall::ScheduleCommand) { … })`;
  - the `CallKind::File(c)` and `CallKind::Schedule(c)` arms in
    `src/daemon/executor/route.rs`, which pass the sub-enum and `call`;
  - `dispatch_files::dispatch(files: &FileCall, call: &PendingCall, …)`,
    the signature shape both dispatchers here take.
- **The files that name these 20 variants** (156 sites):
  - `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`;
  - `src/ai/tools/args.rs`, `dispatch.rs`, `dispatch_tests.rs`;
  - `src/daemon/executor/route.rs`, `dispatch_memory.rs`,
    `dispatch_artifacts.rs`;
  - `src/daemon/ghost.rs`.

  `cargo test --no-run` finds every one.
- **`dispatch.rs` builds some of these by hand:** `ListScripts`,
  `ListRunbooks`, `DeleteRunbook`, `ListAgents` and `DeleteAgent`.
- **The preservation test** `every_tool_dispatches_under_its_own_name`
  (phase 05b) already exists. It must pass after each family.

## Required behaviour

1. **The two sub-enums and their `CallKind` variants**, as in the Goal
   table:
   - Each sub-enum's variants keep today's names and fields exactly.
   - The 20 flat variants are removed from `CallKind`.
   - Each sub-enum gets a one-line doc comment naming its family module,
     as 05b's do.
2. **Every site** reads the new shape. For example,
   `CallKind::AddMemory { … }` becomes
   `CallKind::Memory(MemoryCall::AddMemory { … })`.
3. **`route` and the two dispatchers.**
   - `route` has one arm for each of `Memory` and `Artifact`.
   - `dispatch_memory` and `dispatch_artifacts` match their sub-enum with
     no `_` arm, and their `bail!` fallbacks are gone.
4. **Docs.** CLAUDE.md's `src/ai/types/` and `dispatch_*.rs` rows, step 1
   of CLAUDE.md's checklist and step 1 of AGENTS.md's checklist name six
   families where they name four today.
   - The `dispatch_*.rs` row also stops saying that each family's
     dispatcher is `dispatch(call, …)`. Since 05b, a family's dispatcher
     takes its sub-enum first, and `dispatch_runs` takes only that.
5. **Two clean-ups from phase 05b's review.**
   - **`dispatch_shells::dispatch`** has an unused `_call: &PendingCall`
     parameter. Remove it, and its argument at the `CallKind::Shell(c)`
     arm in `route.rs`.
   - **`every_tool_dispatches_under_its_own_name`** skips any event that
     is not `AiEvent::Tool` with a blanket `continue`. Narrow it:
     - `run_terminal_command` must dispatch to `AiEvent::ToolCall`, and is
       then skipped;
     - every other tool must dispatch to `AiEvent::Tool`, and fails the
       test otherwise, naming the tool.

     The test must still pass.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`,
  `mod.rs`
- `src/ai/mod.rs`, `src/ai/tools/args.rs`, `src/ai/tools/dispatch.rs`,
  `src/ai/tools/dispatch_tests.rs`
- `src/daemon/executor/route.rs`, `dispatch_memory.rs`,
  `dispatch_artifacts.rs`, `dispatch_shells.rs` (rule 5)
- `src/daemon/ghost.rs`
- `CLAUDE.md` (the two rows and step 1), `AGENTS.md` (step 1)
- This doc, the milestone README's row 05c, and `docs/dev/NEXT.md`.

**How to work.** Do one family at a time: `Memory` first, then `Artifact`.
Each family compiles on its own.
1. **First edit by turn 6:** add `MemoryCall` and `CallKind::Memory`, and
   remove the eight flat memory variants.
2. **For each family:**
   - run `cargo test --no-run`, and fix every site it names, file by file;
   - when it compiles, run `cargo test --lib every_tool_dispatches_under_its_own_name`
     once, and paste the pass;
   - only then start the next family.
3. Rules 3, 4 and 5.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 03, 04b and 05b):
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **`cargo build` does not compile tests.** Use `cargo test --no-run` to
  find the sites.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`. Make each edit with the edit tools, with
  enough context to match exactly one place.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Edit the narrowest span you can.** A wide replacement in a test file
  can delete a neighbouring test. Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints the
  same as phase 05b's final value.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). Phase 05b took 379
turns for 134 sites; this one has 156.

## Acceptance criteria

- [ ] `grep -rnE 'CallKind::(AddMemory|UpdateMemory|DeleteMemory|ReadMemory|ListMemories|SearchRepository|RecallContext|AwaitAgentResult|WriteScript|ListScripts|ReadScript|DeleteScript|WriteRunbook|DeleteRunbook|ReadRunbook|ListRunbooks|CreateAgent|ReadAgent|ListAgents|DeleteAgent)\b' src tests`
      prints nothing.
- [ ] `grep -cE 'CallKind::(Memory|Artifact)\(' src/daemon/executor/route.rs`
      prints `2`.
- [ ] `grep -c 'bail!' src/daemon/executor/dispatch_memory.rs src/daemon/executor/dispatch_artifacts.rs`
      prints `0` for each file. On the drafting commit, each prints `1`:
      its fallback.
- [ ] `every_tool_dispatches_under_its_own_name` passes after each family.
- [ ] `grep -c '_call: &PendingCall' src/daemon/executor/dispatch_shells.rs`
      prints `0`. On the drafting commit, it prints `1`.
- [ ] `grep -n 'continue;' src/ai/tools/dispatch_tests.rs` prints no line
      in `every_tool_dispatches_under_its_own_name` that is reached by
      anything except `run_terminal_command`. Paste the test's final
      loop.
- [ ] **The lib count is unchanged from phase 05b's final count.** Paste
      both numbers.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the
   `Artifact` family compiles and the step 2 test passes.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The two sub-enums, their `CallKind` variants, and removing the 20 flat
  variants (ledger A6, PE decision 2026-11-29: the family phases go to the
  executor).
- Changing the two family dispatchers' signatures, as 05b changed its
  four.

## Out of scope

- The meta family (`InvalidArgs`, `LoadTools`, `SpawnGhost`), and the five
  single-variant families (`Foreground`, `Background`, `GetShellContext`,
  `OpenShell`, `SendInput`). Their fallbacks stay.
- Renaming any variant or field, or changing any tool name, summary or
  wire argument.
- Changing anything phase 05b built, apart from rule 5.

## Update Log

<!-- entries appended below this line -->
