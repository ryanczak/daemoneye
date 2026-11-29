# Phase 03b — tmux target pane, remote-host line and alert overlay

**Milestone:** M42 — Performance & concurrency
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 03 (done)
**Estimated diff:** ~−1,000 lines (deletions; ~450 production)
**Tags:** language=rust, kind=cleanup, size=m

## Goal

The second of four phases that remove the tmux observer. See milestone
decision 6 and
[`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md) § 8, items
F4, F6 and F7. Three 1.x features go:

1. **The target pane (F4).** In 1.x, foreground commands ran in a tmux
   pane the user picked. In 2.x they run in daemon PTY shells, and the
   pin's only remaining effects are:
   - it chooses which pane's activity re-injects the context snapshot;
   - it chooses which pane the remote-host line reads.

   Everything behind it goes:
   - `src/pane_prefs.rs`, which persists to `var/run/pane_prefs.json`;
   - `src/cli/commands/pane.rs` (`resolve_target_pane` and the startup
     "Which should I use for foreground commands?" prompt);
   - `Request::SetPane`, `handle_set_pane`, `Request::ListPanesForSession`,
     `handle_list_panes`, `Response::PaneList`, `Response::PaneChanged`
     and `PaneInfo`;
   - `/pane` and `/panes` (`cmd_pane`, `render_pane_inspector`);
   - `is_valid_pane_id`;
   - `Request::Ask.target_pane`, `AskTmuxCtx.pane`,
     `SessionEntry`/`InteractiveState.default_target_pane`,
     `client_target_pane` and `last_snapshot_activity`;
   - the never-set `ToolCallPrompt.target_pane` field. Every producer
     passes `target_pane_hint: None`, so it goes with `target_pane_hint`
     and `tool_call_panel_body`'s `target_pane` parameter.
2. **The remote-host line (F6).** It reads
   `User's terminal pane: REMOTE — …` / `LOCAL — …` in the first-turn
   prompt (`src/daemon/prompt.rs`), via `get_pane_remote_host`
   (`src/daemon/utils/host.rs`, a tmux call with no timeout).
3. **The alert overlay (F7).** `notify_chat_panes`
   (`src/webhook/process.rs`) runs `crate::tmux::show_overlay` on every
   chat pane, then `presence_broadcast`. The overlay goes;
   `presence_broadcast` stays.

## Facts (pre-verified 2026-11-29; don't re-derive them)

- **Snapshot injection.** `compute_inject_snapshot`
  (`src/daemon/server/ask_helpers.rs`) returns
  `is_first_turn || (pane_activity > 0 && pane_activity > last_snapshot_activity)`,
  and `pane_activity` comes from the pinned pane. With no pin it is
  always 0, so the function becomes `is_first_turn`.
  - Replace the function, and its call, with `is_first_turn`.
  - Its `cache` argument goes with it.
  - The tests that pin the activity rule go too.
- **`client_pane` is not the target pane.** `Ask.tmux_pane` is
  `AskTmuxCtx.pane` (the pin) **or** `$TMUX_PANE`. Once the pin goes it
  is just `$TMUX_PANE`.
  - Keep the `tmux_pane` and `chat_pane` fields, and `client_pane` /
    `chat_pane()`. `src/memory/tags.rs` and the pane context still read
    them; phase 03c removes them.
- **The prompt line.** In `src/daemon/prompt.rs`, delete the
  `pane_location` binding and the `- User's terminal pane: …` line
  outright; nothing replaces it. Any prompt test that pins that line
  is updated to its absence.
- **`notice_sinks.rs` doc comment.** `deliver_chat_notice` stays
  (`off_runtime` and all). Only its doc comment changes: it no longer
  says "tmux display-message".
- **`AskTmuxCtx` keeps `session`.** Phase 03c removes it.

## Required behaviour

- After this phase, `daemoneye chat` inside tmux:
  - never prompts for a pane;
  - has no `/pane` or `/panes`, and an unknown slash command gets the
    existing unknown-command reply;
  - writes no `pane_prefs.json`.
- The first-turn prompt has no `User's terminal pane:` line.
- Alerts still reach every attached chat over the presence push.
- The approval panel no longer has a `→ target:` line. Nothing ever set
  it.
- Everything else is unchanged: the pane context block, `[PANE MAP]`,
  `get_shell_context`, the poller, and the client extras (pane width,
  truecolor, OSC passthrough, `y` copy).

## Statement of work

**Closed file list.** If the compiler names another file, record why
in the Update Log before you edit it.

- Deleted: `src/pane_prefs.rs` and `src/cli/commands/pane.rs`, plus
  their `mod` lines in `src/lib.rs` and `src/cli/commands/mod.rs`.
- Wire: `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`,
  `tests/integration.rs` (the `ToolCallPrompt` round-trip's
  `target_pane`).
- Daemon:
  - `src/daemon/server/mod.rs`, `handlers.rs`, `ingress.rs`,
    `ask.rs`, `ask_helpers.rs`, `catchup.rs` (`is_valid_pane_id` and
    its test only);
  - `src/daemon/session.rs`, `src/daemon/prompt.rs`,
    `src/daemon/utils/host.rs` and `src/daemon/utils/mod.rs` /
    `src/daemon/mod.rs` (re-exports);
  - `src/daemon/notice_sinks.rs` (the comment);
  - `src/daemon/executor/mod.rs`, `dispatch_foreground.rs`,
    `dispatch_background.rs`, `dispatch_send_input.rs`,
    `ghost_exec.rs` (the `target_pane_hint: None` sites).
- Webhook and tmux: `src/webhook/process.rs` and `src/tmux/pane.rs`
  (`show_overlay` and its tests), plus `src/tmux/mod.rs` if it
  re-exports it.
- CLI:
  - `src/cli/commands/chat.rs`, `chat_loop.rs`, `slash.rs`, `ask.rs`;
  - `stream.rs`, `stream_ask.rs`, `stream_prompts.rs`;
  - `src/cli/program_status_emit_tests.rs`, if a fixture names
    `target_pane`.
- Docs and config:
  - `src/config/runtime_tree.rs` (the `pane_prefs.json` node);
  - `README.md`: the `/pane` bullet, the `/pane` table row and the
    `pane_prefs.json` tree line;
  - `CLAUDE.md`: the `src/cli/` row's "`/panes` inspector" clause;
  - `assets/prompts/sre.toml`: "when the target pane is SSH'd, or",
    leaving "route *execution* to the remote with `host`".
- `tests/hygiene_allowlist.txt`: delete the orphaned `# M40 phase-07`
  comment block, which has no entry under it any more (phase 03's
  review nit). Also edit it if `tests/hygiene.rs` fails
  with "remove it". A deletion can bring an allowlisted file under its
  cap; then delete that file's line.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**Not in scope** — `src/daemon/run/cancel.rs`: its "pane_prefs.json"
mentions are a name list in a sentinel-predicate test, and they stay.

**How to work.** This is a deletion phase: let the compiler find the
edges.
1. **First edit by turn 5:** delete `Request::SetPane`,
   `Request::ListPanesForSession`, `Response::PaneList`,
   `Response::PaneChanged` and `PaneInfo`
   from `src/ipc.rs` / `src/ipc_types.rs`. Then run
   `cargo build --all-targets` and fix what each error names.
2. Then work in this order, building after each item:
   - `pane_prefs.rs` and `pane.rs`;
   - `Ask.target_pane` and `default_target_pane`;
   - `compute_inject_snapshot`;
   - `ToolCallPrompt.target_pane`;
   - the prompt line and `get_pane_remote_host`;
   - the overlay;
   - the docs.
3. **Never** delete a test that covers code which stays. If an error
   names one, update the test, and say so in the Update Log.
4. Make a file edit at least every 10 turns.

**Running commands (lessons from phase 02):**
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy` call.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**, not a slow
  test.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200.

## Acceptance criteria

Each grep below prints nothing once the phase is done. Today's counts
are given in brackets.

- [ ] `grep -rnE 'pane_prefs|SetPane|ListPanesForSession|PaneList|PaneChanged|PaneInfo\b|resolve_target_pane|render_pane_inspector|cmd_pane|default_target_pane|client_target_pane|last_snapshot_activity|is_valid_pane_id|target_pane_hint' src tests`
      [today 115], not counting the `pane_prefs.json` lines in
      `src/daemon/run/cancel.rs` (2).
- [ ] `grep -rn 'target_pane' src tests | grep -vE 'gemini.rs|dispatch_tests.rs|ops_tests.rs|read_tests.rs|src/daemon/prompt.rs'`
      [today 75]. The excluded files assert that the retired tool
      parameter is absent, or hold a malformed-call fixture; they stay.
- [ ] `grep -rnE 'get_pane_remote_host|show_overlay|User.s terminal pane' src`
      [today 10].
- [ ] `grep -nE '/pane\b|pane_prefs' README.md CLAUDE.md` and
      `grep -n 'target pane' assets/prompts/sre.toml` [today 3 and 1].
- [ ] `compute_inject_snapshot` is gone, or reduces to `is_first_turn`.
      Quote the call site's new line in the Update Log.
- [ ] **No behaviour change outside the Goal:** the lib suite's passed
      count drops only by the tests you deleted. Name them and give both
      counts. Baseline is 3336 (after phase 03).
- [ ] **Closed file list:** `git diff --stat` against this doc's
      drafting commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass**, each run once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`;
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.

      Paste **every** line that last command prints. If the only failure
      is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`,
      do three things:
      1. paste it;
      2. re-run that test once by its exact name, and paste that;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Delete the three features in the "How to work" order,
   building after each. Done when `cargo build --all-targets` is clean.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls and paste the results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Deleting the items above and the tests that exercise only them.
- Removing the wire fields and variants named above. Old clients and
  daemons are not supported across this release (2.x ships both halves
  in one binary).
- The doc edits listed above.

## Out of scope

- **Phase 03c:** the poller, `SessionCache`, the pane context,
  `get_shell_context`'s scopes, `Ask.tmux_session`/`tmux_pane`/
  `chat_pane`, `memory/tags.rs`, `is_daemon_window` and
  `SessionCtx.session_name`.
- **Phase 03d:** the client extras, `ansi.rs`, `docs/architecture.md`.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-28 20:44 (progress)

Phase started: status flipped to `in-progress` here, in the milestone README
and in `docs/dev/NEXT.md`. Task breakdown for this deletion phase:

1. **Wire first.** Delete `Request::SetPane`, `Request::ListPanesForSession`,
   `Response::PaneList`, `Response::PaneChanged`, `PaneInfo` from
   `src/ipc.rs` / `src/ipc_types.rs` (and round-trip tests in
   `src/ipc_tests.rs` / `tests/integration.rs`); run
   `cargo build --all-targets` and fix what each error names.
2. Delete `src/pane_prefs.rs` and `src/cli/commands/pane.rs` plus their
   `mod` lines; fix fall-out (chat, slash, chat_loop, config runtime tree,
   README/CLAUDE.md).
3. Delete `Ask.target_pane`, `AskTmuxCtx.pane`,
   `SessionEntry`/`InteractiveState.default_target_pane`,
   `client_target_pane`, `last_snapshot_activity`,
   `is_valid_pane_id`, and the never-set `ToolCallPrompt.target_pane`
   (with `target_pane_hint: None` sites).
4. Replace `compute_inject_snapshot` with `is_first_turn` (drop its `cache`
   argument); delete the tests that pin the activity rule.
5. Delete the `User's terminal pane:` prompt line and `get_pane_remote_host`
   (with `src/daemon/utils/host.rs` re-exports).
6. Delete `show_overlay` and its call in `webhook/process.rs`
   (`presence_broadcast` stays); fix `notice_sinks.rs` doc comment.
7. Docs: README `/pane` bullet + table row + `pane_prefs.json` tree line,
   CLAUDE.md `/panes` clause, `assets/prompts/sre.toml` target-pane clause,
   `tests/hygiene_allowlist.txt` orphaned `# M40 phase-07` block.
8. Run the acceptance-criteria greps and the four gates; capture evidence
   in a final Update Log entry; commit.

Working in the "How to work" order with a `cargo build --all-targets` after
each item. Expected lib-suite delta: only tests deleted, baseline 3336.

### Update — 2026-11-29 (takeover, architect)

**The run.** The executor (GLM-5.3-Flash) hard-failed at turn 318 with
`NoProgressStall` (60 consecutive read-only calls).
- By then all three deletions were in the tree and
  `cargo build --all-targets` was clean.
- Clippy's `large_enum_variant` blocked it. Removing
  `default_target_pane` and `last_snapshot_activity` shrank
  `InteractiveSession` to about 88 bytes, against `GhostSession`'s 312.
- The executor read around `SessionMode` for its last ~25 turns and
  never edited.

The architect took over. The work was otherwise finished, so a
re-dispatch would cost more than it saves.

**The takeover's edits:**
- **`src/daemon/session.rs`:** `SessionMode::Ghost(Box<GhostSession>)`,
  as clippy suggests, with `Box::new` at the one constructor.
  - It is a plain variant box, with no `#[allow]`.
  - Pattern matches auto-deref, so nothing else changed.
- **`/pane` leftovers the executor missed:**
  - `HELP_TEXT`'s `/pane` line and its `/panes` alias;
  - the `/panes` entry in `help_text_documents_aliases_and_behaviors`'s
    alias list;
  - the empty `// ── /pane ──` section comment in `slash.rs`;
  - `/pane` in `ipc_client.rs`'s doc comment.
- **`assets/memory/knowledge/agent-runtime-layout.md`:** deleted the
  `pane_prefs.json` tree line.
  - `config::runtime_tree::tests::render_matches_shipped_asset` pins
    that asset to `RUNTIME_TREE`, and the executor had already removed
    the node there.
  - This file is outside the closed list; the test named it.

**Files outside the closed list, and why:**
- `src/daemon/executor/file_ops/ops_tests.rs`: it deletes
  `get_pane_remote_host_still_has_its_callers`, which asserted that the
  deleted helper exists.
- `src/cli/commands/ipc_client.rs`: a doc comment.
- `assets/memory/knowledge/agent-runtime-layout.md`: as above.

**Acceptance:**
- **The four greps:**
  - Grep 1 prints only 5 `RichPaneInfo` lines (`src/tmux/cache.rs`,
    `src/tmux/pane.rs`). That is the poller's struct, which belongs to
    phase 03c. The spec's `PaneInfo\b` pattern also matches it; that's
    a spec bug, not leftover work.
  - Greps 2, 3 and 4 print nothing.
- **`compute_inject_snapshot` is gone.** The call site is now
  `let inject_snapshot = is_first_turn;` (`src/daemon/server/ask_helpers.rs`).
- **Lib count:** 3336 → 3312. That is exactly the 24 deleted `#[test]`s
  (24 removed, 0 added in `src/`):
  - `render_pane_inspector_*` ×4;
  - `get_pane_remote_host_still_has_its_callers`;
  - `valid_pane_ids_accepted` and `invalid_pane_ids_rejected`;
  - `response_tool_call_prompt_no_target_pane_roundtrip`;
  - the `pane_prefs` suite ×11;
  - `format_literal_*` ×4 and `overlay_argv_ends_with_double_dash_then_the_escaped_message`
    (`show_overlay`'s helpers).
- **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in the
  added production lines; checked with a grep.

**Gates.** Each was run once, after the takeover edits:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`:
```
test result: ok. 3312 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 137.11s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.44s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The first `cargo test` run failed only
`render_matches_shipped_asset`, before the asset fix above. The run
shown is the re-run.

