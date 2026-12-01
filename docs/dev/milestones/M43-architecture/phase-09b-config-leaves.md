# Phase 09b — config-leaves: five moves remove the config-side back edges

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-30
**Depends on:** phase 08e2 (done)
**Estimated diff:** about ±350 lines, almost all of it moved. One file
moves whole.
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1. The design note's "09b leaf inversions" row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3, PE decisions 2026-11-30) is split in two at drafting:
- **09b** (this phase): the five edges that point out of, or into,
  `config` and `ai`;
- **09b2**: the other five.

Each fix is a **move**: a type or function goes to the module that owns
it, and the old path keeps working through a re-export. No behaviour
changes. When this phase is done, the gate `tests/layering.rs` no longer
needs these five lines of `tests/layering_allowlist.txt`:

```
edge ai config
edge config agents
edge config cli
edge config webhook
edge host config
```

## Facts (pre-verified 2026-11-30 — do not re-derive)

1. **`ai → config`.** `src/ai/mod.rs` `init_stream_timeouts(cfg: &crate::config::AiConfig)`
   reads three fields and builds `ai`'s own `StreamTimeouts`, whose fields
   are `pub`.
   - Change it to `init_stream_timeouts(t: StreamTimeouts)`.
   - Add `pub fn stream_timeouts(&self) -> crate::ai::StreamTimeouts` to
     `AiConfig` in `src/config/models.rs`. It is the same three
     `Duration::from_secs` conversions, and `config → ai` is a downward
     edge.
   - Its two callers become `crate::ai::init_stream_timeouts(x.ai.stream_timeouts())`:
     - `src/config/handle.rs` (the reload);
     - `src/daemon/startup.rs`.
   - The two test calls in `ai/mod.rs`'s tests build a `StreamTimeouts`
     directly, or call `.stream_timeouts()` on the `AiConfig` they build.
2. **`config → cli`.**
   - `src/cli/status_glyphs.rs` (the `GlyphSet` type, the
     `EMOJI` / `SYMBOLS` / `ASCII` tables and `glyph_sample`) moves whole
     to `src/config/glyphs.rs`. Use `git mv`.
   - Move `GLYPH_DIALECTS`, `glyph_set_by_name` and `glyph_set_name` from
     `src/cli/status_bar.rs` into the same file.
   - Then:
     - `src/config/mod.rs` gets `pub mod glyphs;`;
     - `src/cli/mod.rs`'s `pub mod status_glyphs;` becomes
       `pub use crate::config::glyphs as status_glyphs;`;
     - `status_bar.rs` gets
       `pub use crate::config::glyphs::{GLYPH_DIALECTS, glyph_set_by_name, glyph_set_name};`.
   - That way no CLI call site changes: `doctor.rs`, `chat_loop.rs`,
     `status_words.rs`, `status_grants.rs`, `status_bar_fit.rs` and
     `status_bar_tests.rs` keep their paths.
   - `src/config/types.rs` uses `super::glyphs::…`, at its three sites.
3. **`config → agents`.**
   - `agents_dir()` and `agent_dir(name)` move from `src/agents/mod.rs`
     to `src/config/load.rs`, beside the other path constructors.
   - `agents/mod.rs` re-exports them: `pub use crate::config::{agent_dir, agents_dir};`.
   - `src/config/seeds.rs` calls `super::agent_dir`, or the re-exported
     `crate::config::agent_dir`.
4. **`config → webhook`.**
   - `validate_webhook_bind`, which is `pub(crate)` and pure, moves from
     `src/webhook/server.rs` to `src/config/handle.rs`, its config-side
     caller. Keep its doc comment and its inline `//` comment exactly.
   - `src/webhook/server.rs` imports it with
     `use crate::config::validate_webhook_bind;`, so `bind` and the
     tests there keep calling it unqualified.
   - **Gotcha.** In `server.rs` today, the three doc lines "Bind the
     webhook listener. Fatal at startup: …" sit **above**
     `validate_webhook_bind`, but they describe `bind`. They stay in
     `server.rs`, and go directly above `pub async fn bind`.
5. **`host → config`.**
   - `HostEntry` (`src/config/models.rs`, with its doc comment and
     `toml` example) moves to `src/host.rs`.
   - `config/models.rs` re-exports it with `pub use crate::host::HostEntry;`,
     so every `crate::config::HostEntry` path keeps working.
   - `host.rs` drops its `use crate::config::HostEntry;` at line 8, and
     the one in its test module.
   - Nothing implements methods on `HostEntry`.

**The gate.** Delete the five allowlist lines above from
`tests/layering_allowlist.txt`. `cargo test --test layering` then passes.
If a line is still needed, the gate prints the remaining reference, and
you fix that reference rather than keeping the line.

**Docs.** CLAUDE.md's status-bar row names `status_glyphs.rs`. Add
"(now `src/config/glyphs.rs`, re-exported as `cli::status_glyphs`)".

## Required behaviour

1. **The five allowlist lines are gone,** and `cargo test --test layering`
   passes.
2. **Only moves.** No item's body changes, except
   `init_stream_timeouts`'s parameter. No public path breaks: every old
   path resolves through a re-export.
3. **No new test, and no test changes,** except the two
   `init_stream_timeouts` calls in `ai/mod.rs`'s tests, which take the
   new argument. Their assertions stay exactly as they are.
4. **Add no new comments.** Moved items keep their doc comments.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/ai/mod.rs`
- `src/config/{mod,models,handle,load,seeds,types}.rs`,
  `src/config/glyphs.rs` (moved from `src/cli/status_glyphs.rs`)
- `src/cli/{mod,status_bar}.rs`
- `src/agents/mod.rs`, `src/webhook/server.rs`, `src/host.rs`,
  `src/daemon/startup.rs`
- `tests/layering_allowlist.txt`, `CLAUDE.md`, this doc, the milestone
  README's 09b row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** delete the five allowlist lines. Run
  `cargo test --test layering 2>&1 | tail -20`. It fails, naming each
  edge's references. That output is your checklist.
- **Then do moves 1 to 5 in order.** After each move, run `cargo build`
  and then `cargo test --test layering 2>&1 | tail -5`.
- **Make a file edit at least every 10 turns.**
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. `git mv` is allowed, for move 2
  only. Never run `git stash`, `git checkout` or `git reset`.
- **The `clippy --fix` hook removes test-only imports.** Gate any such
  import with `#[cfg(test)]`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -cE '^edge (ai config|config agents|config cli|config webhook|host config)$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `grep -rn 'crate::config' src/ai/ src/host.rs | grep -v '^src/ai/.*tests'`
      prints nothing outside test modules. Paste it.
- [ ] `test -f src/config/glyphs.rs && ! test -f src/cli/status_glyphs.rs && echo moved`
      prints `moved`.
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
   `cargo test --test layering` passes with the five lines gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The five moves, the new `config::glyphs` module, the
  `AiConfig::stream_timeouts` method, and deleting the five allowlist
  lines (ledger A1; PE decisions D1–D4, 2026-11-30).

## Out of scope

- The other five 09b edges (`daemon → cli`, `agents → daemon`,
  `ipc ↔ agents`, `session_store → daemon`, `memory → search`): that is
  09b2.
- Renaming the CLI's `status_glyphs` path.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-30 23:22 (started)

Work has begun on the five config-side leaf moves. Status flipped to
`in-progress` in this doc and in the milestone README's 09b row.

**Task list:**

1. Edit 1: delete the five allowlist lines (`ai config`, `config agents`,
   `config cli`, `config webhook`, `host config`) from
   `tests/layering_allowlist.txt`; run `cargo test --test layering` and
   use its failure output as the checklist of remaining references.
2. Move 1 (`ai → config`): `init_stream_timeouts` takes `StreamTimeouts`;
   add `AiConfig::stream_timeouts()`; update the two callers and the two
   test calls.
3. Move 2 (`config → cli`): `git mv src/cli/status_glyphs.rs
   src/config/glyphs.rs`; move `GLYPH_DIALECTS`, `glyph_set_by_name`,
   `glyph_set_name` from `cli/status_bar.rs` into it; rewire `cli/mod.rs`
   (`pub use crate::config::glyphs as status_glyphs;`) and `status_bar.rs`
   re-exports; fix `config/types.rs`'s three `super::glyphs::…` sites.
4. Move 3 (`config → agents`): `agents_dir`/`agent_dir` move from
   `src/agents/mod.rs` to `src/config/load.rs`; re-export from
   `agents/mod.rs`; point `config/seeds.rs` at `super::agent_dir`.
5. Move 4 (`config → webhook`): `validate_webhook_bind` moves from
   `src/webhook/server.rs` to `src/config/handle.rs` (doc comment and
   inline comment intact); the bind doc lines stay above `bind` in
   `server.rs`; server imports it from `crate::config`.
6. Move 5 (`host → config`): `HostEntry` moves from `src/config/models.rs`
   to `src/host.rs`; `config/models.rs` re-exports it; drop the host-side
   `use` lines.
7. Gate re-check: `cargo test --test layering` passes with the five lines
   gone.
8. Acceptance criteria + four gates in four separate tool calls, pasted
   into an `(evidence)` Update Log entry; grep proofs for the byte
   criteria.
9. Docs: CLAUDE.md status-bar row note; `docs/dev/NEXT.md` 09b status;
   milestone README row; commit.


### Update — 2026-11-30 23:59 (extra file: tests/doc_truth.rs)

**Why:** `cargo test` surfaced five `doc_truth` failures
(`config_reference_*`, `seeded_config_template_*`) all panicking with
"struct HostEntry not found". `tests/doc_truth.rs` derives the documented
config keys by parsing the source text of `CONFIG_TYPES`
(`src/config/types.rs`, `sandbox.rs`, `shells.rs`, `models.rs`) with
`struct_body()`. Move 5 moved the `HostEntry` struct definition to
`src/host.rs`; the re-export satisfies every Rust path but not a text
parser, so `[hosts.*]` keys stopped being derivable and the phantom-key
gates broke. The fix is to add `src/host.rs` to that list — a test-data
path update forced by the move, not a change to any assertion.

### Update — 2026-11-30 23:59 (evidence)

All four gates run once each on the final tree, in separate tool calls.

`grep -cE '^edge (ai config|config agents|config cli|config webhook|host config)$' tests/layering_allowlist.txt` → `0`
(exit 1 from grep -c's no-match exit status; count is 0)

`grep -rn 'crate::config' src/ai/ src/host.rs | grep -v '^src/ai/.*tests'` →
prints nothing (exit 1, no matches outside test modules). The two remaining
`crate::config` references in `src/ai/` are both inside the
`#[cfg(test)] mod stream_timeout_reinit_tests` block at lines 930 and 956.

`test -f src/config/glyphs.rs && ! test -f src/cli/status_glyphs.rs && echo moved` → `moved`

`cargo fmt --all -- --check` → no output, exit 0.

`cargo build 2>&1 | tail -3`:
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.32s
```

`cargo clippy --all-targets --all-features -- -D warnings 2>&1 | tail -3`:
```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.39s
```

`cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3298 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.41s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.45s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Lib count 3298 (unchanged); integration 45, isolation 13, layering 10 —
all as required. `cargo test --test layering` on the final tree:
`test result: ok. 10 passed; 0 failed` with the five allowlist lines gone.

### Update — 2026-12-01 07:51 (complete, server-authored)

**Summary:** Phase 09b (config-leaves) is implemented and committed as `4a024c23` — all five config-side back edges are closed by pure moves with re-exports, no behaviour changes, and no test changes except the two `init_stream_timeouts` calls the spec named:

1. **ai → config**: `init_stream_timeouts(t: StreamTimeouts)`; new `AiConfig::stream_timeouts()` in `config/models.rs` does the three `Duration::from_secs` conversions; both callers updated.
2. **config → cli**: `src/cli/status_glyphs.rs` moved whole via `git mv` to `src/config/glyphs.rs`; `GLYPH_DIALECTS`, `glyph_set_by_name`, `glyph_set_name` moved into it from `status_bar.rs`; `cli::status_glyphs` is now `pub use crate::config::glyphs as status_glyphs`, so no CLI call site changed.
3. **config → agents**: `agents_dir`/`agent_dir` moved to `config/load.rs`, re-exported from `agents/mod.rs`; `config/seeds.rs` uses `super::agent_dir`.
4. **config → webhook**: `validate_webhook_bind` (doc + inline comments verbatim) moved to `config/handle.rs`; the bind doc lines stayed above `bind` in `server.rs`, which imports the validator from `crate::config`.
5. **host → config**: `HostEntry` moved to `src/host.rs`, re-exported from `config/models.rs`.

The five allowlist lines are deleted and `cargo test --test layering` passes (10 passed). All four gates pass on the final tree: `fmt --check` clean, build zero warnings, clippy `-D warnings` clean, and `cargo test` green — lib 3298, integration 45, isolation 13, layering 10. The acceptance greps are pasted in the `(evidence)` Update Log entry; the closed-file-list requirement is intact.

**Notes for review**

- One file outside the closed list was edited: `tests/doc_truth.rs` — documented in its own Update Log entry before the edit. Its `CONFIG_TYPES` list text-parses `config/models.rs` to derive the `[hosts.*]` keys, so after `HostEntry`'s struct definition moved to `src/host.rs` five doc-truth tests panicked with "struct HostEntry not found"; adding `"src/host.rs"` to the list restores it. No assertion changed.
- One deviation from the Facts: the spec said `config/models.rs` re-exports with `pub use crate::host::HostEntry;` — done exactly, and the struct's doc comment and `toml` example moved verbatim.
- `status_bar.rs` keeps a `#[cfg(test)] use …SYMBOLS;` import (test-only, gated per the spec's clippy-hook warning) since only tests there still reference `SYMBOLS` through `super::*`.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.16s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.18s


TEST
is_recorded_active ... ok
test webhook_alert_error_severity_passes_warning_gate ... ok
test webhook_alert_no_severity_is_below_threshold ... ok
test webhook_alert_publishes_one_notice ... ok
test webhook_alert_unknown_severity_publishes_debug ... ok
test webhook_alert_unrankable_severity_is_below_threshold ... ok
test webhook_alert_without_sinks_reaches_no_history ... ok
test webhook_alert_to_event_log ... ok

test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s


running 14 tests
test webhook_ghost_e2e_http ... ignored
test held_port_cannot_be_rebound ... ok
test webhook_ports_differ_between_environments ... ok
test stub_returns_canned_response_via_make_client ... ok
test webhook_ghost_records_its_ssh_target_resolution ... ok
test webhook_ghost_e2e_deterministic ... ok
test daemon_installs_no_tmux_hooks ... ok
test an_empty_session_starts_no_tmux_server ... ok
test config_contains_webhook_and_stub_url ... ok
test daemon_boots_in_throwaway_root ... ok
test notices_follow_streams_a_webhook_alert ... ok
test default_server_unchanged ... ok
test daemon_webhook_returns_200 ... ok
test daemon_start_replays_active_alerts ... ok

test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.40s


running 10 tests
test a_cycle_in_one_layer_is_a_violation ... ok
test a_cycle_through_another_module_is_a_violation ... ok
test a_cycle_inside_the_knowledge_unit_is_allowed ... ok
test a_downward_edge_is_fine ... ok
test an_upward_edge_is_a_violation ... ok
test skips_cfg_test_items ... ok
test extracts_paths_use_groups_and_macro_bodies ... ok
test every_top_level_module_has_a_layer ... ok
test every_allowlisted_edge_is_still_a_violation ... ok
test no_layer_violation_beyond_the_allowlist ... ok

test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.66s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test the_gate_scans_code_below_a_cfg_test_item ... ok
test the_gate_sees_both_forms_and_ignores_comments ... ok
test the_gate_sees_rwlock_and_try_forms ... ok
test the_gate_skips_cfg_test_impl_and_trait_fns ... ok
test the_gate_ignores_plain_comment_lines ... ok
test the_gate_skips_test_only_items_and_non_guards ... ok
test production_lock_sites_never_unwrap_or_expect ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.86s


running 8 tests
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.17s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-070561cf21b2a77a)
kill: (3980590): No such process
kill: (-3981294): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-8bd32caba60da064)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-689d3f60bb713f9e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-f11e8c67dace52d2)
     Running tests/hygiene.rs (target/debug/deps/hygiene-e4c491d9b34c284f)
     Running tests/integration.rs (target/debug/deps/integration-4b8140497747dc3e)
     Running tests/isolation.rs (target/debug/deps/isolation-edbbbe1c5ec17f64)
     Running tests/layering.rs (target/debug/deps/layering-fee64fa8ceef3747)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-62448b67354428c3)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-aeb2d69deed5a09b)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +1 -1
- `docs/dev/NEXT.md` — +1 -1
- `docs/dev/milestones/M43-architecture/README.md` — +1 -1
- `docs/dev/milestones/M43-architecture/phase-09b-config-leaves.md` — +99 -1
- `src/agents/mod.rs` — +1 -8
- `src/ai/mod.rs` — +4 -8
- `src/cli/mod.rs` — +1 -1
- `src/cli/status_bar.rs` — +4 -27
- `src/cli/status_glyphs.rs` — +0 -228
- `src/config/glyphs.rs` — +254 -0
- `src/config/handle.rs` — +23 -4
- `src/config/load.rs` — +10 -0
- `src/config/mod.rs` — +1 -0
- `src/config/models.rs` — +14 -37
- `src/config/seeds.rs` — +1 -1
- `src/config/types.rs` — +4 -6
- `src/daemon/startup.rs` — +1 -1
- `src/host.rs` — +40 -2
- `src/webhook/server.rs` — +1 -21
- `tests/doc_truth.rs` — +1 -0
- `tests/layering_allowlist.txt` — +0 -5

**Commit:** 4a024c23702b2bd1587ad61207f7c8dec2e2e151

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-11-30

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** (1) one file outside the closed list,
  `tests/doc_truth.rs` (`"src/host.rs"` added to `CONFIG_TYPES`, so the
  text parser still finds `struct HostEntry`). It was logged in the Update
  Log at turn 130, before the patch at turn 132, as the SOW requires; a
  test-data path the move forced, no assertion changed. (2) One new doc
  comment, on the authorized new method `AiConfig::stream_timeouts`
  (three lines, naming the old `init_stream_timeouts(&AiConfig)`); the
  method is authorized and a doc comment on a new `pub fn` is standard.
  (3) Nits, not bounced: `agents/mod.rs` keeps the old `agents_dir` doc
  line above the `pub use crate::config::{agent_dir, agents_dir};`
  re-export, and `host.rs`'s test module gained a redundant
  `use super::HostEntry;` beside `use super::*;`.
- **Review checks:** every moved body diffed against `72371ffa` —
  `status_glyphs.rs` → `config/glyphs.rs` (first 228 lines identical),
  `GLYPH_DIALECTS` / `glyph_set_by_name` / `glyph_set_name`, `HostEntry`,
  `validate_webhook_bind` (doc + inline `//` comment) all byte-identical;
  the "Bind the webhook listener…" doc lines sit directly above
  `pub async fn bind`. `AiConfig::stream_timeouts` maps
  `first_token_timeout_secs` → `first_token`, `stream_idle_timeout_secs` →
  `stream_idle`, `connect_timeout_secs` → `connect`, as the old body did.
  Old paths (`agents::agent_dir`, `cli::status_bar::glyph_set_name`,
  `cli::status_glyphs::*`, `config::HostEntry`) still resolve. Only test
  change: the two `init_stream_timeouts` calls; no `#[test]` added or
  removed. Layering allowlist: exactly the five lines removed, none added;
  hygiene allowlist unchanged. Independent gates: fmt clean, build clean,
  clippy `-D warnings` clean, `cargo test` lib 3298, integration 45,
  isolation 13, layering 10, all ok.
- **Calibration:** the closed file list missed `tests/doc_truth.rs`,
  whose `CONFIG_TYPES` text-parses struct definitions: moving a config
  struct out of `src/config/` needs that list in the file list.
