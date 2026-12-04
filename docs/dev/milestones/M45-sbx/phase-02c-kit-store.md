# Phase 02c — kit-store: the kits directory and the AI's read tools

**Milestone:** M45 — sbx support
**Status:** in-progress
**Drafted:** 2026-12-03
**Depends on:** phase 02b (done)
**Estimated diff:** about +350 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Kits are AI artifacts, like runbooks (Decision 3). The AI reads them
through a deferred tool group, `kits`, and writes them through
approval-gated core tools.

This phase builds the store and the read side:
- **`src/config/kits.rs`:** list and read the kits under
  `~/.daemoneye/kits/`.
- **`read_kit` and `list_kits`:** two new AI tools in the deferred group
  `kits`.

`write_kit` and `delete_kit` (approval-gated, and validated with 02b's
`validate_kit` before the write) are phase 02d.

## Facts (do not re-derive)

1. **A kit is a directory.** Its name is the directory's basename, and
   its spec is the `kit.yaml` inside it (kit-spec v3). The daemon seeds
   one, `daemoneye`, which `Config::ensure_dirs` restores on every start
   (02a). `config::kits_dir()` returns `~/.daemoneye/kits`.
   `tests/fixtures/sbx/v0.55.0/kits/` holds two real kits:
   - `daemoneye`: `kind: mixin` and `displayName`, no `args`;
   - `argkit`: one declared arg, no `displayName`.
2. **The crate has no YAML dependency**, and this phase adds none.
   - The fields `list_kits` shows are top-level `key: value` lines: the
     line starts in column 0, and the value may be quoted (`"3"`).
   - `kind`, `displayName` and `description` are read that way.
   - A field that is absent is `None`.
3. **The runbook tools are the analogue.**
   - `read_runbook` / `list_runbooks` live in
     `src/daemon/executor/knowledge/artifacts.rs`.
   - They are dispatched from `dispatch_artifacts.rs` as
     `ArtifactCall::ReadRunbook` / `ListRunbooks`.
   - Follow the same path for `ReadKit` / `ListKits`.
4. **The tool checklist** is CLAUDE.md § "Adding a new AI tool
   (checklist)". Read it first. Both tools are deferred
   (`deferred_group: Some("kits")`) with `category: Read`, and neither
   prompts, so neither goes in `APPROVAL_GATED_TOOLS`. The counts become
   **45 tools: 29 core + 16 deferred**. `tests/doc_truth.rs` checks
   CLAUDE.md's table and count line, and README.md's tables and prose
   numbers.
5. **Masking.** Tool output goes through
   `crate::ai::filter::mask_sensitive`.

## Required behaviour

1. **The store** (`src/config/kits.rs`, a child of `src/config/mod.rs`
   and re-exported like its siblings). Every function takes the kits dir
   as a parameter, so tests pass a temp dir.
   - `kit_name_is_valid(name) -> bool`: 1–63 characters from
     `[a-z0-9_-]`, starting with a letter or digit. So `.`, `..`, `a/b`,
     `A`, `-x` and the empty string are refused.
   - `KitInfo { name, kind, display_name, description: Option<String>…, files: Vec<String> }`.
     The three text fields are `Option<String>`. `files` lists the kit
     directory's regular files other than `kit.yaml`, sorted, by name.
   - `list_kits(kits_dir) -> Vec<KitInfo>`, sorted by name:
     - every subdirectory that holds a `kit.yaml` and whose name is
       valid;
     - a missing kits dir is an empty list;
     - other entries are skipped.
   - `read_kit(kits_dir, name) -> Result<String, String>`:
     - the `kit.yaml` text;
     - an invalid name → `Err` naming the rule;
     - a missing kit → `Err` naming the kit and the kits dir.
2. **`read_kit` tool**, with one argument, `name`. It returns the masked
   `kit.yaml`. A kit with extra files adds a last line:
   `other files: a.sh, b.txt`. An error comes back as
   `Error reading kit '<name>': <reason>`.
3. **`list_kits` tool**, with no arguments. It returns:
   - the line `<n> kit(s) in ~/.daemoneye/kits/`;
   - then, per kit, one line: `<name> — <kind or "?">`, with
     `: <displayName>` added when there is one and `. <description>`
     when there is one;
   - the whole output masked.
4. **The tool descriptions** say:
   - a kit is a sbx kit-spec v3 directory under `~/.daemoneye/kits/`;
   - a sandbox profile names it with `kit` / `mixins`;
   - `daemoneye` is the daemon's own mixin.
5. **Docs** (checklist steps 7–9):
   - `assets/prompts/sre.toml`: one sentence naming the `kits` group and
     what it is for, wherever the deferred groups are listed;
   - CLAUDE.md: the two table rows and the count line;
   - README.md: the deferred table and the prose numbers.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/config/kits.rs` (new), `src/config/mod.rs`
- the tool checklist's files: `src/ai/types/pending.rs`,
  `src/ai/types/pending_wire.rs`, `src/ai/types/pending_summary.rs`,
  `src/ai/tools/defs.rs`, `src/ai/tools/args.rs`,
  `src/ai/tools/dispatch.rs`,
  `src/daemon/executor/dispatch_artifacts.rs`,
  `src/daemon/executor/knowledge/artifacts.rs`
- any other file the compiler names for a non-exhaustive match on
  `ArtifactCall` (note each one in the Update Log)
- `assets/prompts/sre.toml`, `CLAUDE.md`, `README.md`
- this doc, the milestone README (the 02c row)

**How to work.**
- **Edit 1, by turn 5:** create `src/config/kits.rs` with
  `kit_name_is_valid` and its test, wire the module, and run
  `cargo build` once.
- **Edit order after that:** the rest of the store and its tests → the
  two tools through the checklist → the docs → `cargo test --test doc_truth`.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.** Store tests build their kits dir with
  `tempfile`, and copy the fixture kits from
  `tests/fixtures/sbx/v0.55.0/kits/`. Never read or write the real
  `~/.daemoneye`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `src/config/kits.rs`:
    - `kit_name_is_valid_refuses_paths_and_capitals`
    - `list_kits_reads_the_fixture_kits`: both fixtures. `daemoneye` has
      kind `mixin` and display name `DaemonEye`; `argkit` has kind
      `mixin` and no display name.
    - `list_kits_skips_entries_without_a_kit_yaml`: a file, a dir
      without `kit.yaml`, and a dir with an invalid name are all
      skipped.
    - `list_kits_of_a_missing_dir_is_empty`
    - `read_kit_refuses_an_invalid_name`: `../etc` is refused, and
      nothing outside the kits dir is read.
    - `read_kit_reports_a_missing_kit`
  - `artifacts.rs`, or the file its tests live in:
    `read_kit_tool_lists_other_files` and
    `list_kits_tool_names_each_kit`.
- [ ] `cargo test --test doc_truth` passes: counts 45 / 29 / 16.
- [ ] Mutation: make `kit_name_is_valid` accept `.`. The
      `kit_name_is_valid_refuses_paths_and_capitals` test goes red.
      Paste it, then restore.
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

- None beyond the closed file list. No sbx runs: this phase never calls
  sbx.

## Out of scope

- `write_kit` / `delete_kit` and their approval prompts: phase 02d.
- Validating kits: 02b, and 02d's write path.

## Update Log

### Update — 2026-12-03 19:52 (started)

Work has begun on phase 02c (kit-store).

**Task list:**

1. Create `src/config/kits.rs` with `kit_name_is_valid` + its test; wire the module into `src/config/mod.rs`; `cargo build`.
2. Add the rest of the store: `KitInfo`, `list_kits`, `read_kit`, with fixture-based and temp-dir tests.
3. Add the two tool plumbing pieces per the checklist: `ArtifactCall::ReadKit` / `ListKits` in `pending.rs`, `tool_name`/`should_emit_tool_feedback` arms, wire serialization in `pending_wire.rs`, `pending_summary.rs` arm, `args.rs` structs, `dispatch.rs` arms, `defs.rs` ToolDefs (deferred group `kits`, `Category::Read`).
4. Executor side: `dispatch_artifacts.rs` arms and `knowledge/artifacts.rs` `read_kit` / `list_kits` tool functions (masked output, other-files line, count line), with tests `read_kit_tool_lists_other_files` / `list_kits_tool_names_each_kit`.
5. Fix any other non-exhaustive `ArtifactCall` matches the compiler names.
6. Docs: `assets/prompts/sre.toml` (kits group sentence), `CLAUDE.md` table rows + count line (45 / 29 / 16), `README.md` deferred row + prose numbers.
7. Mutation check on `kit_name_is_valid` (accept `.` → test red → restore).
8. Run the four gates, capture evidence entry, commit.

### Update — 2026-12-03 20:10 (mutation check)

Made `kit_name_is_valid` accept `.` (early `return true` for `"."`); the
`kit_name_is_valid_refuses_paths_and_capitals` test went red as required:

```
thread 'config::kits::tests::kit_name_is_valid_refuses_paths_and_capitals' (694872) panicked at src/config/kits.rs:138:9:
assertion failed: !kit_name_is_valid(".")
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3429 filtered out
```

Restored the function; the test is green again (`test result: ok. 1 passed`).

### Update — 2026-12-03 20:20 (evidence)

All four gates, run once each on the final tree:

`cargo fmt --all -- --check` — clean (exit 0, no output).

`cargo build`:
```
   Compiling daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.30s
```

`cargo clippy --all-targets --all-features -- -D warnings`:
```
    Checking daemoneye v2.16.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 24.55s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3420 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 145.62s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.55s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.95s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

`cargo test --test doc_truth`: counts 45 / 29 / 16 pass (19 tests, 0 failed).

Spec-literal grep — the `kits` deferred group and both tool names landed in
`defs.rs`:
```
$ grep -n 'read_kit\|list_kits' src/ai/tools/defs.rs
486:        name: "read_kit",
497:            description: "Name of the kit directory to read, as list_kits prints it.",
501:        name: "list_kits",
```
