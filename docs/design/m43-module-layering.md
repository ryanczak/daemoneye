# M43 09 (A1) — module layering: which modules may import which

**Status:** decided. The PE took every recommendation on 2026-11-30:
- D1: the layer table and the `tests/layering.rs` gate;
- D2 (a): inside L4, no cycles, with no strict order;
- D3 (a): `src/webhook/` moves under `src/daemon/webhook/` (09g);
- D4 (a): `memory`, `runbook` and `scripts` form one knowledge unit;
- D5: `cli → daemon` is out of M43, and a new ledger row tracks it;
- D6: 09a first, then 08a–08e, then 09b–09g.
- D7 (2026-12-01, found while drafting 09c): the event log cannot sit at
  L0 as a pure move. It masks through `ai` (L1), takes its paths from
  `config` (L3), and hands every event to the memory index (L4). The PE
  chose:
  - the HOME-derived event paths move to a new L0 module, `paths`, which
    `config` re-exports;
  - `events` sits at **L1**, beside `ai`;
  - the index step goes through a one-slot sink that `main` installs.
  The sink is the one callback-shaped exception to "every fix is a move".
  It replaces a slot that already existed: `log_event` read the installed
  `IndexWriter`.
- D8 (2026-12-01, found while drafting 09d): `daemon/stats.rs` uses
  `ipc::RecentCommand` (L2) and the event log (L1), so it cannot sit at L0
  as a pure move. The PE chose to move the whole file to `crate::metrics`
  at **L2**, beside `ipc`. That is still below every caller, all of which
  are in L4. `daemon::stats` becomes an alias of it.
  *Amended at 09d's takeover:* `metrics` sits in **L3**, beside `config`.
  At L2, `metrics → ipc` closed a same-layer cycle through the allowlisted
  `bus → daemon` edge, and the allowlist may not grow. The PE approved
  the amendment on 2026-12-01.

**Drafted:** 2026-11-30, against `e46c61e0`.
**Ledger:** A1, "20 bidirectional module cycles; `daemon` as utility
bag; `daemon -> cli`, `config -> cli` inversions".
**Milestone decision 2:** row 09 stands in for a series. This note scopes
it.
**Companion:** [`m43-daemon-state.md`](m43-daemon-state.md) (08, A2).

## 1. Where it stands

A script read every production line (no `*_tests.rs`, no `#[cfg(test)]`
module) and recorded each `crate::<module>` reference between the 31
top-level modules. It found **20 bidirectional pairs**: the 19 below,
plus `ipc ↔ agents`. That last one hides behind
`#[path = "ipc_types.rs"]`: `GhostConfig.tool_policy` is an
`agents::ToolPolicy`, and `agents` builds `GhostConfig`s.

Most cycles are **one or two lines on the back edge**. The one large
exception is the cycle at the centre of the graph. Lower-level modules
reach **up** into `daemon` for four things that are not daemon logic at
all:

| What lower modules take from `daemon` | Who takes it |
|---|---|
| `daemon::utils::log_event` and the event-log segment readers | `bus`, `cost`, `scheduler`, `memory`, `search`, `webhook` |
| `daemon::stats::inc_*` / `record_*` counters | `memory`, `scripts`, `runbook`, `scheduler`, `webhook` |
| `daemon::instance::InstanceLock`, `daemon::server::check_peer_identity`, `daemon::utils::PromptKind` | `shell` |
| `daemon::executor::sbx`, which CLAUDE.md already calls "pure" | `shell` |

That is the audit's "`daemon` as utility bag". The real inversions are:

| Back edge | Sites | What it uses |
|---|---|---|
| `daemon → cli` | 2 | `cli::commands::format_reload` (`file_ops/ops.rs`), `cli::render::escape_controls` (`shell_screen.rs`) |
| `config → cli` | 3 | `cli::status_glyphs::GlyphSet`, `cli::status_bar::{glyph_set_by_name, GLYPH_DIALECTS}`, used to validate the glyph setting |
| `config → agents` | 1 | `agents::agent_dir` (a seeding path) |
| `config → webhook` | 1 | `webhook::server::validate_webhook_bind` (`config/handle.rs`, reload) |
| `config ↔ host` | 2 / 1 | `config` uses `host::{HostId, is_self_destination}`; `host` uses `config::HostEntry` |
| `agents → daemon` | 1 | `daemon::run::RunResult` (the mailbox record) |
| `session_store → daemon` | 1 | `daemon::session::apply_capped_tail` |
| `search → daemon` | 2 | `daemon::session::archive_file`, `daemon::utils::event_segment_paths_between` |
| `memory → search` | 2 | `search::json_to_readable` |
| `memory ↔ runbook`, `memory ↔ scripts` | 2+2 / 3+2 | `runbook` and `scripts` index their files (`memory::index::{index_artifact, remove_artifact}`, which points downward). `memory::index::reconcile` lists them back (`runbook::list_runbooks`, `scripts::list_scripts_with_tags`, …), which points upward |
| `memory → daemon` | 6 | the stats counters, `daemon::context::epochs::read_epochs`, the event-segment readers |
| `bus → daemon` | 3 | the event log (journal), and `daemon::session::sessions_lock_held`, the lock-order guard in `publish` |
| `cost → daemon` | 2 | `daemon::spend::record_under_lock`, `log_event` |
| `ipc ↔ agents` | 1 / 4 | `ToolPolicy` in `GhostConfig` |
| `webhook ↔ daemon` | 23 / 20 | `webhook` uses `log_event`, the stats, `notice_sinks::analyze_routed`, `ghost::spawn`, `spend`, `SessionStore`. `daemon` uses `AlertRegistry`, `untrusted_alert_block`, `inject_into_sessions`, `notify_chats`, `run_watchdog_query`, `bind` |

One edge is not a cycle but sits in the wrong place: `process → shell`
(`shell::ansi::annotate_ansi`, used by `process::annotate_output`).

`ai` is the clean layer, as the audit found. It depends only on `util`.

## 2. Target layers

A module may import from its own layer and from any layer **below** it,
never above. Layers are listed bottom up.

| Layer | Modules | Notes |
|---|---|---|
| **L0 foundation** | `util`, `header`, `host`, `process`, **new** `paths` (the HOME-derived event paths, D7), `instance` (the `InstanceLock`, out of `daemon`), `slash_commands` (the chat's slash-command table, M52 04a) | No crate imports above L0. `process` takes `ansi` down with it, or `ansi` moves into `util` |
| **L1** | `ai`, **new** `events` (the event log, moved out of `daemon::utils`; D7) | `events` masks through `ai`. The memory index is reached through the sink `main` installs |
| **L2** | `bus`, `ipc` | `bus` needs `ai::mask_sensitive` (L1). `ipc` carries bus types |
| **L3** | `config`, **new** `metrics` (the counters, `daemon/stats.rs` moved whole; D8) | It uses `ai`, `bus` and `host` types, so it sits above them |
| **L4 domain and storage** | `agents`, `memory`, `runbook`, `scripts`, `scheduler`, `search`, `session_store`, `cost`, `shell`, `manifest`, `sys_context` | Within L4, the rule is "no cycles", not a strict order (D2) |
| **L5 runtime** | `daemon`, with `webhook` beneath it (D3) | |
| **L6 client** | `cli`, `main` | `cli → daemon` (60 sites) is allowed and points downward. It is out of scope except where it forms a cycle |

## 3. How each cycle breaks

Every fix is a **move**, a type or function going to the module that owns
it. None is a trait or a callback, apart from one alternative in D4.

| Cycle | Fix |
|---|---|
| `daemon → cli` | `format_reload` moves to `config::handle`, beside the reload report it formats. `escape_controls` moves to `util` (or the new `text` home of `ansi`) |
| `config → cli` | `GlyphSet`, the three dialect tables and `glyph_set_by_name` move to `config` (a `config/glyphs.rs`). The CLI imports them from there. The data is the config's vocabulary; the CLI only draws it |
| `config → agents` | `agent_dir` moves to `config::load`, beside every other path constructor |
| `config → webhook` | `validate_webhook_bind` moves to `config`. It validates a config value |
| `config ↔ host` | `HostEntry` moves to `host`, and `config` re-exports it |
| `agents → daemon` | `RunResult` moves down, to `agents::mailbox` or `ipc_types` |
| `ipc ↔ agents` | `ToolPolicy`, a data type with `permits()`, moves to `ipc_types` |
| `session_store → daemon` | `apply_capped_tail` moves to `session_store` |
| `search / memory / bus / cost / scheduler / webhook → daemon::utils` (event log) | The event log becomes `crate::events` (L1, D7), with its paths in `crate::paths` (L0) and the index step behind an installed sink. `daemon::utils` re-exports it, so the ~66 daemon call sites do not change |
| `memory / scripts / runbook / scheduler → daemon::stats` | The counters become `crate::metrics` (L3, D8), per 08 D4 (a). `daemon::stats` is an alias of it |
| `search → daemon::session::archive_file` | The path constructor moves to `config::load` |
| `memory → daemon::context::epochs::read_epochs` | The epoch file reader (`read_epochs` and its record type) moves to `memory`, as storage. `daemon::context` keeps the logic that builds epochs, and calls down. Its 21 daemon uses keep a re-export |
| `memory → search` | `json_to_readable` moves to `util` |
| `memory ↔ runbook / scripts` | D4. `runbook` reads knowledge memories and indexes on write, and `scripts` indexes on write. Both point down. The only upward use is the index's `Corpus::Artifacts` reconcile pass listing runbooks and scripts, which also runs on its own when `open_index` finds the index empty |
| `bus → daemon` | The journal reads through `events` (L0). The lock-order guard `sessions_lock_held` (a thread-local depth counter) moves to `util`, or to a small `lockorder` module, so `bus` and `daemon::session` can both read it. **The lock order in `docs/architecture.md` § 1.2 is unchanged** |
| `cost → daemon::spend` | `record_under_lock` and the ledger move to `cost`. The daemon's spend gate (`cost_gate`) stays in `daemon::spend` and calls down. 08e then moves the ledger's instance into `DaemonState` |
| `shell → daemon` | `InstanceLock` → L0 `instance`; `check_peer_identity` → `util` (or `ipc`); `PromptKind` → `shell`; `daemon::executor::sbx` (the pure parts) → `shell::sbx` |
| `ai → config` (found by the 09a gate) | `ai::init_stream_timeouts` takes a `&config::AiConfig`. It takes the two durations instead, and `config` (which already calls down into `ai`) passes them. 09b |
| `webhook ↔ daemon` | D3 |
| `agents → runbook → memory → agents` (found while drafting 09a, 2026-11-30) | A three-module cycle through the knowledge unit: `agents::merge_runbook_ghost_config` takes a `Runbook`, and `memory::index::reconcile` calls `agents::list_agents()` to find the agent memory namespaces. Fix in 09f: `reconcile` finds the namespaces by listing `agents/*/memory/` under the config paths. That is a directory scan, and the namespace layout is the one `memory_dir_for_namespace` already owns. So `memory` no longer calls `agents` |

## 4. The gate

**One new test, `tests/layering.rs`.** It holds the layer table in § 2 as
data, and parses every production `crate::<module>` reference the same
way `tests/hygiene.rs` parses files with `syn`. Two details:
- it maps `#[path]` children to their parent;
- it skips `#[cfg(test)]` items.

It fails on any edge that points upward, and on any cycle inside a layer.
**Today's back edges go in `tests/layering_allowlist.txt`.** The
allowlist may only shrink. The gate names a line that is no longer needed
and fails until it is deleted. That is how `hygiene_allowlist.txt` works,
and the repo already runs it.

## 5. The series

Each phase is executor-sized and behaviour-preserving, and deletes
allowlist lines:

| Phase | Scope | Allowlist lines gone |
|---|---|---|
| **09a** gate | `tests/layering.rs` + the allowlist of today's edges. No code moves | 0 (it landed 29 lines) |
| **09b** leaf inversions | `daemon → cli`, `config → cli`, `config → agents`, `config → webhook`, `config ↔ host`, `agents → daemon`, `ipc ↔ agents`, `session_store → daemon`, `memory → search` | ~10 |
| **09c** events | `crate::events`, with the re-export in `daemon::utils` | `bus`, `cost`, `scheduler`, `search`, `memory` → `daemon` (log side) |
| **09d** metrics | `crate::metrics` (08 D4 (a)) | `memory`, `scripts`, `runbook`, `scheduler` → `daemon` (stats side) |
| **09e** shell | instance lock, peer check, `PromptKind`, pure `sbx` | `shell → daemon` |
| **09f** storage knots | the `memory → agents` namespace listing, `read_epochs` (the epoch file reader) into `memory`, `archive_file`, `bus`'s lock guard, `cost`'s ledger (and D4 if (b) or (c)) | the rest of `memory → daemon`, `bus → daemon`, `cost → daemon`, `search → daemon` |
| **09g** webhook | D3 | `webhook ↔ daemon` |

**What the 09a gate found beyond the regex count** (29 edges, not 23): `ai → config`, above; and five same-layer edges that are harmless in themselves but close a cycle **through** an upward edge into `daemon`: `ipc → bus`, `manifest → memory/runbook/scripts`, `session_store → memory` (and `search → memory` likewise). They need no fix of their own; each leaves the allowlist when the upward edges into `daemon` go (09f).

When 09g lands, the allowlist is empty, apart from D4's knowledge unit if (a) is chosen; the layer table names that unit, not the allowlist. The A1 exit check is the gate
passing with an empty allowlist. That is not part of `cargo test`'s
count; the count stays unchanged apart from the gate's own tests.

**Moves and re-exports.** A move keeps a `pub use` at the old path while
callers outside the moved code still use it. Callers in a *lower* layer
switch to the new path, since that is the edge being removed. Callers in
`daemon` may keep the re-export. That keeps diffs small and the
executor's edits mechanical. **No re-export may point upward**, and the
gate checks that, because it reads `use` lines too.

## 6. Decisions for the PE

- **D1.** Adopt the layer table in § 2 and the gate in § 4.
  *Recommended.*
- **D2. Inside L4: no cycles, or a strict order?**
  - **(a) Recommended: no cycles.** Domain modules may use each other
    acyclically, for example `memory` below `runbook`/`scripts`, and
    `agents` below `memory`.
  - **(b)** A strict order inside L4. That is more rules for little gain.
- **D3. `webhook ↔ daemon`.** This is the one large two-way knot, with
  about 20 sites each way. It is not a wrong-way import: the webhook
  listener **is** part of the daemon runtime. It spawns ghosts, delivers
  notices and records stats.
  - **(a) Recommended.** Move `src/webhook/` under `src/daemon/webhook/`.
    The cycle becomes internal to one module, about 40 path edits, with
    no logic change. The `AlertRegistry` stays a `DaemonState` field (08c).
  - **(b)** Split it. `webhook` keeps HTTP parsing and validation (L4).
    Alert state, delivery and the ghost trigger move into `daemon`. That
    is cleaner in principle, but it means real redesign.
- **D4. `memory ↔ runbook/scripts`.**
  - **(a) Recommended.** Declare `memory`, `runbook` and `scripts` one
    knowledge unit in the layer table. The gate allows cycles inside the
    unit, with the reason written next to it. The three modules are one
    store: artifacts are indexed where they are written, and rebuilt
    from where they live. No code change.
  - **(b)** Give the Artifacts pass its file list through a lister
    installed at startup, the pattern `install_index_writer` already
    uses. The daemon and `reindex` install it. **Risk:** any entry point
    that forgets to install it silently skips artifacts on an empty-index
    rebuild, and tests would need to install it too.
  - **(c)** `runbook`/`scripts` stop indexing on write, and the daemon
    indexes after each write. That moves 5 sites upward, but it changes
    *when* indexing happens. Not recommended for a behaviour-preserving
    series.
- **D5. `cli → daemon` (60 sites)** is allowed, because it points
  downward. The CLI reaching into daemon internals (run ids, paths,
  formatting) is a different kind of debt, a client/runtime split.
  *Recommended: out of M43's scope.* Record it as a new ledger row, if
  the PE wants it tracked.
- **D6. Order.** See 08 D5. *Recommended:*
  1. 09a first, which stops new back edges;
  2. then 08a–08e;
  3. then 09b–09g.

## 7. Out of scope

- `cli`'s internal structure, and `cli → daemon` (D5).
- Any behaviour change: when indexing happens, notice delivery, the lock
  order.
- Splitting the crate into workspace crates. The gate gives the same
  guarantee without the build churn. If the PE wants crates later, the
  layer table is the plan for them.
