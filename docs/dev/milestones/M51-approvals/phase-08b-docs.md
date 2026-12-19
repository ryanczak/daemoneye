# Phase 08b — docs: README, CLAUDE.md, `sre.toml`, the `[approvals]` reference, and `architecture.md`

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-19
**Depends on:** phases 01–08a
**Executor:** the architect, directly. Docs phases go to a takeover, not the executor.
**Tags:** language=markdown, kind=docs, size=s

## Status history

- 2026-12-19 — drafted and started (in-progress, architect).
- 2026-12-19 — architecture.md wording approved by the PE and applied (done).

## Goal

Describe the one approval gate wherever the old per-tool approvals are still described.

1. **README § "Collaborative Execution & Safety".** Cover:
   - the one panel and its `[A]` scopes;
   - the diff view;
   - the 24 gates and their four modes;
   - `safe_commands`;
   - the precedence;
   - the `approval` event;
   - the floor;
   - YOLO;
   - `/approvals`;
   - the daemon-fed grants segment.

   Also update the "load-bearing properties" bullet and the `/approvals` row of the slash-command table.
2. **CLAUDE.md.**
   - Request lifecycle step 3: `ApprovalPrompt` / `ApprovalResponse`, `run_gate` and `decide`.
   - Key files: `src/daemon/approval/`, `src/config/approvals.rs`, the panel and diff modules, and the doctor approvals row.
   - The tool checklist's note on the budget exemption.
3. **`sre.toml`.** The "Approvals (single source of truth)" block and the `/approvals` slash-command line.
4. **`[approvals]` doc comments** in `src/config/approvals.rs`. Drop the "takes effect in M51" notes, which are now false, and regenerate `assets/memory/knowledge/config-reference.md` (`DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`).
5. **`docs/architecture.md` § 1 (trust spectrum) and § 4 (non-goals).** Rewrite "no global approval-bypass" per milestone decision 5. **This item needs the PE to approve the wording before it lands**; the architect proposes it at the stop.

## Acceptance

- `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass, including `tests/doc_truth.rs` and `config_reference_is_generated`.
- `grep -c 'ToolCallPrompt\|ToolCallResponse' CLAUDE.md` prints `0`.
- `grep -c 'policy engine in M51' src/config/approvals.rs assets/memory/knowledge/config-reference.md` prints `0` for each file.

## Update Log

### Update — 2026-12-19 (architect)

- **Items 1–4 are done.**
  - README: the "Collaborative Execution & Safety" section is rewritten, covering the panel, the diff view, the gate table, the modes, `safe_commands`, the precedence, the `approval` event, the floor, YOLO, `/approvals` and the grants segment. The "Nothing runs without a gate" bullet and the `/approvals` slash row are updated too.
  - CLAUDE.md: lifecycle step 3 now describes `run_gate` / `decide` / `ApprovalPrompt` / `ApprovalResponse`. There are new key-file rows for `src/daemon/approval/`, `src/config/approvals.rs`, the panel and diff modules, and the doctor approvals row. The checklist's budget-exemption note is updated, and the integration-test list no longer names `ToolCallResponse`.
  - `sre.toml`: the approvals block and the `/approvals` slash line.
  - `src/config/approvals.rs`: the false "takes effect in M51" notes are gone, and `config-reference.md` is regenerated (`DAEMONEYE_BLESS_REFERENCE=1`).
- **Acceptance.**
  - `grep -c 'ToolCallPrompt\|ToolCallResponse' CLAUDE.md` prints `0`.
  - `policy engine in M51` prints `0` in both files.
  - Gates: fmt clean, clippy exit 0, `cargo test --no-fail-fast` exit 0 with 16 `test result: ok.` lines and 0 others. lib: `ok. 4804 passed; 0 failed; 10 ignored`.
- **Item 5 (architecture.md) waits for the PE.** The proposal follows; nothing in `docs/architecture.md` has changed.

### Update — 2026-12-19 (architect)

- **Item 5 is done.** The PE approved the proposed wording as written; § 1 and § 4 of `docs/architecture.md` now carry it.

### Review verdict — 2026-12-19

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct)
- **Scope deviations:** none
- **Calibration:** none

### Proposed docs/architecture.md wording (approved by the PE 2026-12-19, applied)

§ 1, the trust spectrum's last sentence. Replace "Every action that touches the user's environment passes through a gate appropriate to its trust level; there is no global approval-bypass." with:

> Every action that touches the user's environment passes through a gate appropriate to its trust level. An interactive session's trust can be widened deliberately: per gate in `[approvals]`, or all at once with YOLO. YOLO is an explicit, visible, interactive-only opt-in:
>
> - a fixed floor is always asked: a self-restart, a new host, a ghost leaving its sandbox, credentials and any `[approvals]` change;
> - a gate set to `deny` stays refused;
> - ghosts never inherit it.

§ 4, the non-goal bullet. Replace it with:

> - **No unattended action without a gate, and no silent approval-bypass.** Interactive tool calls pass one daemon-side gate, set per gate to `ask`, `allow`, `deny` or `safe`. Autonomous ghost actions require a runbook and a dual policy. YOLO is the one switch that approves what would otherwise be asked, and it is bounded:
>   - it is opted into per session or in the config;
>   - the status bar shows it while it is on;
>   - it never reaches a ghost;
>   - it stops at a fixed floor that no setting can lower.
