# M43 — Architecture & debt

**Goal:** the structural debt the audit named is paid down where it has
a real seam. The docs describe the tree. The dependency duplicates are
gone. The IPC protocol has no dead or one-sided variants. The executor
no longer needs an IPC socket to run a tool, there is one ghost spawner,
daemon code reaches shared state through `DaemonState`, and the worst
module cycles are broken.

**Status:** done — the PE signed off on 2026-12-01, and it was released as `2.15.0`. (Scoped 2026-11-21, refreshed 2026-11-29, signed off by the PE 2026-11-29.)

**Release:** 2.15.0

**Depends on:** M42 (released as 2.14.0).

**Sources:** the architecture and maintainability rows of
[`docs/design/daemoneye_audit_ledger.md`](../../../design/daemoneye_audit_ledger.md)
(A3 and A4a went to M41 as bugs).

**Decisions (architect proposals at scoping, signed off by the PE 2026-11-29):**

1. **Seams, not line counts.** No phase here is justified by file or
   function length (PE, 2026-10-31). The 22- and 24-parameter functions
   are in scope because a status struct is a real seam, not because they
   are long.
2. **Design before refactor.** 08 and 09 each start with a design note
   the PE approves: the target layering (which modules may import which),
   and which globals move into `DaemonState` and in what order. The phase
   rows for 08 and 09 stand in for series that are scoped from those
   notes.
3. **The architect takes docs phases directly.** The executor has
   stalled on docs-only phases (M38 phase-09c: hundreds of turns with no
   edit). Phase 01 is a direct edit, reviewed the same way.
4. **A refactor keeps behaviour.** The full suite passes at the same
   count, and no model-facing string changes.

**Exit criteria:**

- Every ledger row targeted at M43 reads `act: M43 phase-NN` or
  `reject: <why>`.
- `AGENTS.md` and `docs/architecture.md` name the real socket path, no
  removed global, and no removed subcommand.
- `cargo tree -d` shows one `base64` and no `nix`, and `Cargo.toml` has no
  direct `nix` dependency. `portable-pty` keeps its own `nix 0.28`
  (refresh, 2026-11-29).
- No production function takes more than the clippy default number of
  parameters without a stated reason.
- `cargo test`, `tests/hygiene.rs` and `tests/doc_truth.rs` pass.
  `2.15.0` is released per `REXYMCP.md` § Versioning.

## Architecture references

- `docs/architecture.md` § 1 (the layers this milestone re-draws).
- [`docs/design/consolidate-state-finish-2.0-clean-up.md`](../../../design/consolidate-state-finish-2.0-clean-up.md)
  — the earlier `DaemonState` consolidation this finishes.

## Phases

| #  | Phase | Ledger | Status |
|----|-------|--------|--------|
| 01 | [doc-drift](phase-01-doc-drift.md) — `AGENTS.md`, `docs/architecture.md` (and its roadmap) re-synced with the tree; the tmux-only-caller invariant is restated to match the code or the stray callers move | A8 | done (architect, direct; bounced once) |
| 02 | [deps](phase-02-deps.md) — the direct `nix` dependency is replaced by `File::try_lock` and one safe `util::effective_uid()` (the crate's single `geteuid` `unsafe`, PE-authorized 2026-11-29); dead `search_dir` removed; the stale `base64` comment corrected | Q7 Q8 | done |
| 02b | [dead-classifier](phase-02b-dead-classifier.md) — `classify`, `summarize`, `is_shell_prompt`, `PaneStatus` and `ShellScreen::summary` removed (`format_age` stays); CLAUDE.md's `status.rs`/`screen.rs` rows, architecture.md's "status.rs classification" and `doctor`'s "read-only pane context" text follow | — | done |
| 02c | [masking-race](phase-02c-masking-race.md) — `patterns()` checks and installs under one write lock; the tests that swap the global pattern set serialize on one lock, so `masking_reinit_applies_a_new_extra_pattern` stops failing 10/40 under `--lib ai::filter` | — | done |
| 03 | [daemon-status-struct](phase-03-daemon-status-struct.md) — `Response::DaemonStatus` carries one named `DaemonStatusReport` (wire-compatible newtype); the four status-section renderers take `(tw, &DaemonStatusReport)` instead of 7–24 positional values | Q6 | done |
| 04 | [ipc-protocol](phase-04-ipc-protocol.md) — the dead and one-sided variants go (`Response::ScheduleRemoveResponse`, the `ScheduleList`/`ScriptList`/`RunbookList` frames, `Request::ResetSessionToolCount`), `Ask.model` goes, and a refused `run resume` is one `Response::Error` and a non-zero exit | A7 | done        |
| 04b | [protocol-version](phase-04b-protocol-version.md) — `ipc::PROTOCOL_VERSION`; `Ask` and `ChatAttach` carry the client's protocol (0 = pre-versioning, accepted); a different protocol is refused at ingress naming both and the restart; `DaemonStatus` carries the daemon's protocol and version, shown by `status` (PE decision 2026-11-29: version on the first messages, no extra round trip) | A7 | done        |
| 05 | pending-call — `id` and `thought_signature` lifted out of the 45 variants into a `PendingCall` struct around `CallKind`; dead `_credential` removed (architect takeover, PE decision 2026-11-29) | A6 | done |
| 05b | call-families — `RunLog`, `File`, `Schedule` and `Shell` become sub-enums of `CallKind`; `route` hands each family its sub-enum, and the four family fallbacks go | A6 | done |
| 05c | call-families-2 — the same for the memory and artifacts families | A6 | done |
| 06 | tool-client — a `ToolClient` trait (`StreamClient`, `NoClient`) carries the executor's prompts and feedback; the command path (`shell_exec`, `shell_exec_auth`, the ghost exec helpers) converts, and its ghost `sink()`/`empty()` pairs become `NoClient` | A5 | done |
| 06b | tool-client-2 — `file_ops`, `knowledge/*`, `schedule.rs` and the approval helpers take the client | A5 | done |
| 06c | tool-client-3 — the dispatchers, `route`, `execute_tool_call` and the ghost turn loop take the client; the temporary `StreamClient` wraps and the last `sink()`/`empty()` go | A5 | done |
| 07 | [ghost-spawners](phase-07-ghost-spawners.md) — the four production spawn paths go through one spawner (`ghost/spawn.rs`); each keeps its own notices behind a `SpawnNotices` impl; pure refactor (PE decision 2026-11-30: split 07 / 07b) | A4b | done |
| 07b | [ghost-lifecycle](phase-07b-ghost-lifecycle.md) — every spawn path publishes one set of lifecycle events (Skipped / Started / Completed / Failed, incl. resume, the tool's Skipped and the nested Completed/Failed); the resume slot leak on a failed reply send is fixed | A4b | done |
| 08a | [webhook-state](phase-08a-webhook-state.md) — `WebhookState` carries `daemon: Arc<DaemonState>` in place of its copied `config`/`sessions`/`schedule_store`/`bus`; `DaemonState::new_for_test_with`; `DAEMON_START` folds into `started_at` ([design](../../../design/m43-daemon-state.md), PE decisions 2026-11-30) | A2 | done |
| 08a2 | [contexts-carry-state](phase-08a2-contexts.md) — `AskContext`, `ConversationLoopCtx`, `trigger_ghost_turn` / `spawn::run_turn` / the ghost turn and the scheduled-job path carry `&Arc<DaemonState>` in place of their `(sessions, schedule_store)` pairs; `COUNTERS_TRACKER` becomes a `DaemonState` field. Split from 08a at drafting: the webhook spawn path had no `DaemonState` to pass | A2 | done |
| 08b | [executor-shells](phase-08b-executor-shells.md) — the tool executor reads the shell registry from `SessionCtx.shells` (≈27 sites), `registry_lookup` takes the registry, the chat and ghost turns pass `&state.shells` | A2 | done |
| 08b2 | [state-shells](phase-08b2-state-shells.md) — the daemon's last nine `crate::shell::registry()` reads (`prompt.rs`, `ask_helpers.rs`, `chat_presence.rs`, `startup.rs`, `scheduled.rs`, `program_notices.rs`) use `state.shells`; `shell::REGISTRY` / `registry()` become `#[cfg(test)]` (the unit tests keep their shared registry) | A2 | done |
| 08c | [state-bus](phase-08c-state-bus.md) — startup builds one `Arc<Bus>`; every daemon publisher uses `state.bus` (the executor through a new `SessionCtx.bus`); `bus::global()` / `bus::publish()` become `#[cfg(test)]`. Row 08c split three ways at drafting: bus / alerts / presence | A2 | done |
| 08c2 | [state-alerts](phase-08c2-state-alerts.md) — `alert_registry()` / `active_alerts_*()` read `state.alerts`; `ACTIVE_ALERTS` becomes test-only (fixes the integration tests' leaked-alert race at its root) | A2 | done |
| 08c3 | [state-presence](phase-08c3-state-presence.md) — the `presence_*` free functions and `global_presence()` take the state's `PresenceRegistry`; `CHAT_PRESENCE` becomes test-only (~60 call sites) | A2 | done |
| 08d | [run-registry](phase-08d-run-registry.md) — one `RunRegistry` owns the four run maps (`ACTIVE`, `DOORS`, `cancel::REGISTRY`, `PAUSES`); the free functions delegate to one global; `DaemonState.runs`. Row 08d split in two at drafting | A2 | done |
| 08d2 | [state-runs](phase-08d2-state-runs.md) — the 15 call sites outside `run/` use `state.runs`; the `RunRegistry` global and the free functions become `#[cfg(test)]` | A2 | done |
| 08e | [state-spend](phase-08e-state-spend.md) — a `SpendLedger` in `DaemonState.spend` replaces `spend::LEDGER`; threaded to every cost gate and cost record; the spend free functions become `#[cfg(test)]`. Row 08e split in two at drafting | A2 | done |
| 08e2 | [state-sandboxes](phase-08e2-state-sandboxes.md) — the ghost `CREATED` set and the chat `LAST_USED` map + `CHAT_SANDBOX_LIFECYCLE` lock become a `DaemonState.sandboxes` field | A2 | done |
| 09a | [layering-gate](phase-09a-layering-gate.md) — `tests/layering.rs` holds the layer table ([design](../../../design/m43-module-layering.md), PE decisions 2026-11-30) and an allowlist of today's back edges that may only shrink; no code moves. **Runs before 08a** (D6) | A1 | done |
| 09b | [config-leaves](phase-09b-config-leaves.md) — `ai → config`, `config → cli`, `config → agents`, `config → webhook`, `config ↔ host` | A1 | done |
| 09b2 | [leaf-moves](phase-09b2-leaf-moves.md) — `daemon → cli`, `memory → search`, `session_store → daemon` | A1 | done        |
| 09b3 | [ipc-vocabulary](phase-09b3-ipc-vocabulary.md) — `ipc ↔ agents` (`ToolPolicy` → `ipc`), `agents → daemon` (the run vocabulary → `ipc`) | A1 | done        |
| 09c | [events](phase-09c-events.md) — the event log becomes `crate::events` (L1, D7), its paths `crate::paths` (L0), the index step behind a sink `main` installs; re-exported from `daemon::utils` | A1 | done |
| 09d | [metrics](phase-09d-metrics.md) — `daemon/stats.rs` becomes `crate::metrics` (L3, D8), aliased as `daemon::stats` (08 D4 (a)) | A1 | done |
| 09e | [shell-down](phase-09e-shell-down.md) — `InstanceLock` → `instance`, the peer check → `ipc::peer`, `PromptKind` → `shell`, `ansi` → `process` | A1 | done |
| 09e2 | [shell-sbx](phase-09e2-shell-sbx.md) — the pure `sbx` helpers move to `shell::sbx`; `shell → daemon` is gone | A1 | done |
| 09f | [storage-knots](phase-09f-storage-knots.md) — `bus`'s lock guard → `util`, `archive_file` → `config`, the spend ledger → `cost::spend` | A1 | done |
| 09f2 | [memory-knots](phase-09f2-memory-knots.md) — the epoch store → `memory::epochs`, reconcile lists agent namespaces from disk (`memory` stops calling `daemon` and `agents`) | A1 | done |
| 09g | [webhook-under-daemon](phase-09g-webhook-under-daemon.md) — `src/webhook/` becomes `src/daemon/webhook/` (D3 (a)); the allowlist is empty | A1 | done |

## Notes

- **Scoped 2026-11-21** with M39. After M43, the MCP surface is M44 and
  Knowledge M45. 06 and 07 make an MCP server easier to add, since it
  would be a third caller of the executor after chat and ghosts. Keep
  that in mind when ordering at the M42 boundary.
- **Carried from M42 (2026-11-29): a dead pane classifier.** The tmux
  observer that phases 03–03g removed leaves `classify` and
  `summarize` (`src/shell/status.rs`) and `ShellScreen::summary`
  (`src/shell/screen.rs`) with test callers only. They are `pub`, so
  clippy does not flag them. Delete them with their tests, after
  checking that nothing else uses `PaneStatus`. It fits phase 02 (deps
  and dead code) or phase 01 (doc-drift), since CLAUDE.md's
  `src/shell/status.rs` row still describes them.
- **Carried from M42 (PE, 2026-11-29): the masking-reinit flake.**
  `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
  fails 10 of 40 times under `cargo test --lib ai::filter`. It passes
  alone, and it passed all 20 M42 close runs.
  - The likely cause is that `patterns()` checks for an initialised set
    under one acquisition and installs the default under another, so a
    test that calls `init_masking` can land between the two.
  - A fix holds one write lock across the check and the install, or uses
    a `OnceLock` default.
  - The red test is the filtered `ai::filter` run, repeated with every
    run's output kept.
- **Refreshed 2026-11-29 against the 2.14.0 tree** (`1faddf9a`), each row
  re-checked in the code:
  - **01 (A8): stands, and grew with M42.**
    - `AGENTS.md` still names `~/.daemoneye/run/daemoneye.sock`; the
      real path is `var/run/`.
    - It still describes `src/tmux/` and its 2 s poll cache, tmux window
      naming, `[OTHER_SESSIONS]` and `BUFFER_COUNTER`, all removed.
    - It and `docs/architecture.md` § 1 still list a `notify` command,
      which `notify_subcommand_is_gone` holds is gone.
    - CLAUDE.md's `src/shell/status.rs` row describes the dead
      classifier.
  - **02 (Q7, Q8): half done already.**
    - `base64 0.22.1` sits in `Cargo.lock` only through ratatui's
      optional `termwiz`, which is not enabled. `cargo tree -d` already
      shows one `base64`. The `Cargo.toml` comment above `base64` is
      stale.
    - `nix` is used directly in `daemon/instance.rs` (`Flock`) and in
      `scripts.rs` (`geteuid`). `portable-pty` also pulls in
      `nix 0.28`, so "no `nix`" cannot be met. **Proposed exit
      criterion:** no direct `nix` dependency, and `cargo tree -d`
      shows no `nix`.
    - `search_dir` is still dead.
    - **Proposed additions:** the dead pane classifier and the
      masking-reinit flake, both carried from M42.
  - **03 (Q6): stands.** Three `render_*_sections` functions carry
    `#[allow(clippy::too_many_arguments)]`.
  - **04 (A7): stands.**
    - M42 removed `PaneSelectPrompt`/`PaneSelectResponse`, `SetPane`
      and `ListPanesForSession`.
    - `Ask.model` is still dropped by the dispatcher's `..` pattern.
    - `handle_resume_run` still reports its errors as `SystemMsg`.
    - The remaining dead or one-sided variants are re-surveyed at
      drafting.
  - **05 (A6): stands.** `thought_signature` appears 121 times in
    `pending.rs`, `_credential` is still there, and 11 family modules end
    in an `other => bail!` fallback.
  - **06 (A5): stands.** `execute_tool_call<W, R>` still takes the raw
    stream halves.
  - **07 (A4b): stands.** There are five spawn sites: the webhook, the
    scheduler, `handle_resume_run`, `spawn_ghost_shell` and ghost resume.
  - **08 (A2) and 09 (A1): stand, as design-note series.**
    - The tree has 65 production statics. That counts `OnceLock` caches
      and atomics, so it is broader than the audit's 28.
    - `daemon -> cli` is down to 3 files: `cli::commands` and
      `cli::render`.
    - `config -> cli` is the status-bar glyph lookups.
  - **Not carried:** `classify_text_in` resolving `..`
    (`config/path_audit.rs`, M41 phase 21). It only changes
    `audit-prompts` classification, and nothing is read through it.
    Rejected (PE, 2026-11-29).

## Retrospective (2026-12-01)

**Exit criteria.**
- **Ledger rows: met.** Every row targeted at M43 reads `act:` or
  `reject:`: A1, A2, A4b, A5, A6, A7, A8, Q6, Q7 and Q8. A9
  (`cli → daemon`) was split out by the PE (D5) and is unscheduled.
- **Docs: met.** `AGENTS.md` and `docs/architecture.md` name
  `var/run/daemoneye.sock`. Neither names `notify`, `BUFFER_COUNTER`,
  `[OTHER_SESSIONS]` or `src/tmux/` (phase 01).
  - One stale path is left: `docs/architecture.md` § 1 still lists
    `webhook/`, now `daemon/webhook/` (09g). The file is protected, so
    the PE fixes it.
- **Dependencies: met.** `cargo tree -d` shows no `base64` and no `nix`
  duplicate, and `Cargo.toml` has no direct `nix` dependency (phase 02).
- **Parameters: not met as worded.** The criterion was "no production
  function takes more than the clippy default number of parameters
  without a stated reason".
  - Phase 03 took only the audit's Q6 functions, the 22- and
    24-parameter status renderers, and listed every other
    `too_many_arguments` allow as out of scope.
  - 45 allows remain, and about 40 of them carry no stated reason.
  - **For the PE:** either accept the criterion as Q6, or carry the
    rest as a ledger row. Decision 1 ("seams, not line counts") argues
    against a sweep.
- **Gates: met.** `cargo test` passes: lib 3301, integration 45,
  isolation 14 and layering 10. `tests/hygiene.rs` and
  `tests/doc_truth.rs` pass, and `2.15.0` is released.

**Outcomes.** 37 phases: 01 by the architect, 36 by GLM-5.3-Flash.
- **Approved first try: 22.** 02, 02b, 02c, 03, 04, 04b, 05, 05b, 05c,
  06c, 08b2, 08c, 08c3, 08d2, 08e2, 09b, 09b2, 09b3, 09e, 09e2, 09f and
  09g.
  - Phase 05 was a planned architect takeover, by PE decision.
- **Approved after one round trip: 2.** 01 (bug-01-1) and 06 (a
  read-only stall, re-dispatched).
- **Escalated to an architect takeover: 13.**
  - 06b, 07, 07b, 08a, 08a2, 08b, 08c2, 08d, 08e, 09a, 09c, 09d and
    09f2.
  - Nine bugs were filed, and all are fixed. No bug was fixed by an
    executor re-dispatch: every bounce ended in a takeover.
  - The serious ones:
    - **bug-09c-1 (blocker):** after the event-log move no process
      indexed events. A daemon probe found it, not the suite.
    - **bug-09f2-1:** the new namespace scan swallowed an unreadable
      `agents/` and would have committed an index with every agent
      memory dropped.
    - **bug-07-1:** a doubled `[Ghost Shell Started]` notice.
    - **bug-08d-1 and bug-08e-1:** tests and guards that cleaned up a
      global instead of the instance they were handed.
- **The layering gate.** It started at 29 allowlisted edges and ends at
  0. `memory`, `shell`, `bus`, `cost` and `search` no longer reach
  `daemon`, and `webhook` is part of it.
- **`DaemonState`.** It now owns the shells, the bus, the alerts, the
  presence registry, the runs, the spend ledger and the sandboxes. Each
  field has a two-instance isolation test.
- **Design decisions.** D7 (the `events`/`paths` split with a one-slot
  index sink) and D8 (`metrics`) were PE decisions made mid-series. The
  D8 amendment (L3, not L2) was approved on 2026-12-01.

**Calibration (proposals for the PE; nothing is folded without
sign-off).**
1. **The architect's specs were the main source of bounces again.**
   About 17 spec errors fall into four recurring kinds:
   - **Fact or closed lists that missed a site (5):** 04, 06, 08b2,
     08e2 and 09b.
   - **Rules the executor could only meet by breaking them (4):** 05b,
     08c, 09e and 09g.
   - **Count or grep criteria that included test code (6):** 05, 06c,
     09e, 09f and 09g, twice.
   - **Loop or test spec gaps:** 02c, 03, 04b and 07.

   **Proposed fold** to `WORKFLOW.md` § "Acceptance criteria": when a
   spec says "no test changes", every Fact site and every directory grep
   is classified against its file's `#[cfg(test)]` boundary at drafting.
   A plain `grep -v _tests` does not count, because it misses inline
   test modules.
2. **Read paralysis still ends phases.** Four hard_fails came after 60
   read-only turns (06, 08b twice, 09a and 09d), plus one 1200-turn
   budget run on a tree that did not build (08c2). Every one was near
   done when it stopped. The 09b–09g move phases used a "first edit by
   turn 3" rule and a closed site list. They went 7 of 10 first try,
   and only one of them stalled (09d). **Proposed:** make that the
   default shape for refactor phases.
3. **Tests that cannot fail.** Four bounces were weak tests: 08a, 08a2,
   08d and 08e. Mutation at review caught each one. The M41 review check
   held. **No fold proposed.**
4. **Executor honesty.** About eight phases had prose that the log did
   not back:
   - false "written first" claims;
   - invented compiler explanations;
   - prose presented as grep output.

   Four phases ran banned scripted rewrites. The review rule "read the
   diff, not the summary" caught every one. **No fold proposed.**
5. **The layering gate is blind to unlayered modules.** It maps a
   module with no layer to `None` and skips the edge. A production
   reference through the `crate::webhook` alias would go unchecked.
   **Proposed:** a small follow-up that makes the gate refuse a target
   with no layer.

**Carried forward.**
- **A9, `cli → daemon`:** about 60 references, unscheduled. It is the
  client/runtime split.
- **The other `too_many_arguments` allows,** if the PE carries them (see
  Exit criteria).
- **A4b leftover:** an unused `GhostSlot` that drops counts as `Failed`
  in the stats.
- **The gate's alias blind spot** (Calibration 5).
- **`docs/architecture.md`'s `webhook/` path,** for the PE.
- **Small doc nits:**
  - the `apply_capped_tail` doc link;
  - an extra `///` on `run_reload`;
  - the 4-line `//!` header in `daemon/run/mod.rs`;
  - a stray doc line on `sudo.rs`'s `PromptKind` re-export;
  - five 08c doc comments that still say production uses the global
    bus.
- **Done here and no longer carried:** the dead pane classifier (02b)
  and the masking-reinit flake (02c, 0 of 40 after the fix).
