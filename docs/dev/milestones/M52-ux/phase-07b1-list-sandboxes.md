# Phase 07b1: list-sandboxes

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** phase-07a (done)
**Estimated diff:** ~350 lines, about half tests and docs
**Tags:** language=rust, kind=feature, size=m

## Goal

No tool lists the daemon's sandboxes (milestone README, Findings, "Tool awareness"). Asked "which sandboxes are running?", the model runs `sbx ls` by hand and sees every sandbox on the machine, including ones DaemonEye never made. The PE approved a read-only `list_sandboxes` tool, with no approval, showing only the sandboxes this daemon created. Stop and remove follow in 07b2.

## Design

**The tool.** `list_sandboxes`, core (`deferred_group: None`), `Category::Read`, no parameters, not approval-gated. Follow the "Adding a new AI tool" checklist in CLAUDE.md, steps 1–9 (step 10 does not apply). It sits beside `inspect_sandbox`: its dispatch arm in `route.rs` calls a new seam in `dispatch_sandboxes.rs`, shaped like `inspect_sandbox_with`, that takes the registry and an `SbxRunner` so tests use the fake runner.

**What it lists.** One line per sandbox this daemon created, sorted by name. A sandbox counts when:
- it is a local `sbx ls --json` entry whose name passes `sbx::is_daemon_sandbox`, the same filter `sandbox_rows` uses; or
- it is a cloud name in this daemon's ledger (`sbx_cloud_ledger::names`), with its status from `sbx --cloud ls --json`. Run that listing only when the ledger is non-empty.

Each line carries:
- the name;
- its kind, read from the name prefix (`ghost`, `chat`, `shell`, `kept shell` for `de-shell-keep-*`, `run`, `fit`, `cloud`; `sbx_names.rs` has the prefixes);
- sbx's status word (`running`, `stopped`, …);
- the live shells in it: registry records whose `sandbox` is that name and `exited_unix` is `None`, by id (`shells: s3, s5`), or `no shells`.

A sandbox `sbx ls` shows on the machine but not made by this daemon never appears. A ledger name that `sbx --cloud ls` no longer shows is listed as `gone`.

**Other answers.** Each is a plain result, never an error frame:
- With `[sandbox] enabled = false`: say the sandbox is off.
- When preflight fails: `sandbox unavailable: <reason>` (`preflight` and `describe_unavailable` in `sbx_lifecycle.rs`).
- With nothing to list: say there are none.
- A Ghost Shell's call is refused, like `inspect_sandbox`.

The output is masked.

**Text.**
- `assets/prompts/base.md`: one bullet in the sandbox-tools list, nothing else.
- `src/daemon/capabilities.rs`: the sandbox-on line names `list_sandboxes` among the tools.
- CLAUDE.md: a tools-table row, and the count line becomes 68 tools, 45 core.
- README § "AI tools": the Core table and the numbers. `tests/doc_truth.rs` checks these and names anything wrong.

## Facts

1. `tests/fixtures/prompt_eval/cases.toml` already has a `sandbox-list` case accepting `list_sandboxes`. Leave the fixture alone.
2. The fake runner and its canned runs are in `ghost_sandbox.rs`'s test helpers (`fake_runner`, `fake`, `ok_run`, `push_ready`). `inspect_sandbox`'s tests in `dispatch_sandboxes.rs` use them; follow those tests. The `sbx ls --json` fixture shape is in `tests/fixtures/sbx/` and `parse_ls_json`.
3. `dispatch_sandboxes.rs` is over 2000 lines with its tests. Put the new seam and its tests in a new file, `src/daemon/executor/dispatch_sandbox_list.rs`, as a child module, and keep `dispatch_sandboxes.rs` to a few lines.
4. Never run the `daemoneye` binary (`cargo run` included) without `HOME` set to a temporary directory **on the same command line**. Never run `sbx` itself: tests use the fake runner only.

**Closed file list:**
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/ai/tools/defs.rs`, `src/ai/tools/dispatch.rs`, `src/ai/tools/args.rs` (only if an args struct is needed)
- `src/daemon/executor/route.rs`, `dispatch_sandboxes.rs` (the `mod` line), `dispatch_sandbox_list.rs` (new)
- `src/daemon/capabilities.rs` (the tool name, and its test if it pins the line)
- `assets/prompts/base.md` (the one bullet)
- `CLAUDE.md`, `README.md`
- this phase doc
- any exhaustive `match` over `CallKind` the compiler names, for that arm only.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: add the `CallKind::ListSandboxes` variant, then let the compiler name each match. Edit order: the variant and its arms, `defs.rs`, `dispatch.rs`, the seam with its tests, `route.rs`, the texts, the docs. Commit after each step that builds.

## Tests (names are fixed)

- `list_sandboxes_shows_only_the_daemons_sandboxes`: a canned `ls --json` with `de-chat-a` (running), `de-shell-keep-dev` (stopped) and `someone-else` (running), and a registry shell `s3` in `de-chat-a`. The result names both `de-` sandboxes with their kind and status, `s3` on the chat line and `no shells` on the kept one. It never names `someone-else`.
- `list_sandboxes_says_when_the_sandbox_is_off_or_unavailable`: sandbox disabled gives the off sentence and no sbx call; a failed preflight gives `sandbox unavailable:`.
- `list_sandboxes_is_core_and_not_gated`: `select_tools(&[])` includes it, and it is not in `APPROVAL_GATED_TOOLS`.

## Mutation checks (run each once under `timeout 300`; copy the file first, restore from the copy, and confirm with `cmp`; the named test must FAIL — a mutation that does not compile is not evidence)

1. Drop the `is_daemon_sandbox` filter → `list_sandboxes_shows_only_the_daemons_sandboxes`.
2. Skip the enabled check → `list_sandboxes_says_when_the_sandbox_is_off_or_unavailable`.

**Paste a failure only from a run you made at that step.**

## Spec

1. **Break down** — write your task list into the Update Log, following the edit order.
2. **Implement** — the Design and the three named tests.
3. **DoD** — `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass. Run the two mutation checks.
4. **Capture the end-to-end evidence** — run each acceptance criterion once and paste its output into a new Update Log entry titled "(end-to-end verification)", with each mutation's failed test name and its `test result:` line.

## Acceptance criteria (1 and 2 fail today; run each from `bash -c '…'`, once)

1. `for t in list_sandboxes_shows_only_the_daemons_sandboxes list_sandboxes_says_when_the_sandbox_is_off_or_unavailable list_sandboxes_is_core_and_not_gated; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done` prints nothing.
2. `grep -c 'name: "list_sandboxes"' src/ai/tools/defs.rs` prints `1`.
3. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## End-to-end verification

At review the architect will re-run the live prompt eval against the 2.23.0 baseline (the `sandbox-list` case).

## Authorizations

- The new core tool (PE, Architect proposals). No new dependency.

## Out of scope

- `stop_sandbox` and `remove_sandbox` (07b2).
- Any other prompt text (05c).
- Sandboxes another daemon or the user made.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-22 07:26 (started)

Work has begun. Task breakdown, in edit order:

1. Add `CallKind::ListSandboxes` variant and let the compiler name each exhaustive match; add pending/wire/summary arms.
2. `defs.rs`: the `list_sandboxes` tool def (core, `Category::Read`, no params, no approval).
3. `dispatch.rs`: route `ListSandboxes` to the sandbox dispatch seam.
4. `dispatch_sandboxes.rs`: `mod dispatch_sandbox_list;` line only.
5. New `src/daemon/executor/dispatch_sandbox_list.rs`: the seam, listing logic, masking, and the three named tests.
6. `route.rs`: the dispatch arm.
7. `assets/prompts/base.md` bullet, `capabilities.rs` tool list, CLAUDE.md table row + counts, README Core table + numbers.
8. Mutation checks, DoD commands, end-to-end evidence entry.

### Update — 2026-12-22 07:55 (end-to-end verification)

**Acceptance criteria** (each run once from `bash -c '…'`):

1. The three named tests exist:
   ```
   $ for t in list_sandboxes_shows_only_the_daemons_sandboxes list_sandboxes_says_when_the_sandbox_is_off_or_unavailable list_sandboxes_is_core_and_not_gated; do grep -rqE "fn $t\b" src tests || echo "missing: $t"; done
   (no output; exit 0)
   ```
2. The tool def landed:
   ```
   $ grep -c 'name: "list_sandboxes"' src/ai/tools/defs.rs
   1
   ```
   `grep -n` pins it to `src/ai/tools/defs.rs:945`.
3. Preservation — no failing test result line anywhere in the suite:
   ```
   $ cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'
   0
   ```

**Mutation checks** (each run once under `timeout 300`; file copied first,
restored from the copy, `cmp` confirmed identical):

1. Dropped the `.filter(|s| is_daemon_sandbox(&s.name))` line —
   `list_sandboxes_shows_only_the_daemons_sandboxes` **FAILED**:
   ```
   assertion `left == right` failed
     left: "de-chat-a (chat, running): shells: s3\nde-shell-keep-dev (kept shell, stopped): no shells\nsomeone-else (cloud, running): no shells"
    right: "de-chat-a (chat, running): shells: s3\nde-shell-keep-dev (kept shell, stopped): no shells"
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4964 filtered out
   ```
2. Skipped the `if !enabled` check —
   `list_sandboxes_says_when_the_sandbox_is_off_or_unavailable` **FAILED**:
   ```
   the off sentence: "sandbox unavailable: sandbox unavailable: unrecognised `sbx version` output () — check the installed sbx version"
   test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4964 filtered out
   ```
   (the call ran sbx instead of answering the off sentence — the failure is
   the positive control: the check gate is live.)

**Command output tails** (§4 sequence, after `cargo fmt --all`):

```
$ cargo fmt --all -- --check && echo FMT_OK
FMT_OK
$ cargo build 2>&1 | tail -2
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s
$ cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -2
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 26.37s
$ cargo test 2>&1 | grep 'test result' | sort | uniq -c
      1 test result: ok. 4955 passed; 0 failed; 10 ignored; 0 measured; … (lib)
      (…16 more binaries, all `ok.`, 0 failed)
```

**doc_truth** cross-checks the docs (`14 passed`, includes
`claude_md_tools_table_matches_the_code` and `readme_tools_tables_match_the_code`,
both updated to 68 tools / 45 core).

**Live prompt eval** is left to the architect per the phase doc ("At review the
architect will re-run the live prompt eval against the 2.23.0 baseline — the
`sandbox-list` case"); the fixture already accepts `list_sandboxes` and was
left untouched as the spec required.
