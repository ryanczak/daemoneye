# M43 08 (A2) — the daemon's globals and `DaemonState`

**Status:** decided. The PE took every recommendation on 2026-11-30:
- D1: adopt the series 08a–08e;
- D2: contexts carry the whole `&Arc<DaemonState>`;
- D3: `config::current()` stays, with no phase;
- D4 (a): the counters become a low-level `metrics` facade (09d), with
  no 08f;
- D5: 09a first, then 08a–08e, then 09b–09g.

**Drafted:** 2026-11-30, against `e46c61e0`.
**Ledger:** A2, "~28 mutable globals bypass `DaemonState` (254 call
sites)".
**Milestone decision 2:** row 08 stands in for a series. This note scopes
it.
**Companion:** [`m43-module-layering.md`](m43-module-layering.md) (09,
A1). Decision D4 below depends on it.

## 1. Where it stands

`DaemonState` (`src/daemon/state.rs`) has nine fields:
- `config`
- `sessions`
- `presence`
- `shells`
- `schedules`
- `bus`
- `alerts`
- `metrics`
- `started_at`

`run_daemon` builds it once, then hands it to:
- the IPC accept loop;
- the scheduler, webhook and session-counters tasks.

**Two of those fields are still clones of a process-wide global.** `run_daemon`
fills them from `config::install` and
`stats::global()` (`shell::registry()`, `bus::global()`,
`webhook::alert_registry()` and `session::global_presence()` dropped out:
08b2, 08c, 08c2 and 08c3 build their own). Each
one is an `Arc` around the same
`Mutex`. So in production the global and the field are **one
instance**, and nothing disagrees at run time.

**The debt is in what that hides:**
- **Hidden dependencies.**
  - A function that calls `crate::shell::registry()` does not say in its
    signature that it touches shells.
  - The executor reaches the registry, the bus, the run registries and
    the spend ledger without any of them being passed in.
- **Tests that are not isolated.**
  - `DaemonState::new_for_test` builds fresh instances. But any code under
    test that reads a global gets the *process* instance, which parallel
    tests share. Tests guard that with `test_home()` locks and per-test
    statics.
  - Phase 07b's resume-leak fix had to extract a helper just to test it
    without the globals (`reply_then_run`).
- **Two sources of truth for one value.** `DAEMON_START` and
  `DaemonState.started_at` are both "daemon start".

## 2. Inventory: 59 statics, five kinds

A script counted the statics in production code (excluding `*_tests.rs`
and the `#[cfg(test)]` modules), plus the call sites of each one's
accessor functions. The audit counted 28. It counted only the mutable
daemon-side ones, which are kinds A and B below.

| Kind | What | Statics | Production call sites | Proposal |
|---|---|---|---|---|
| **A** | **Runtime state that already has a `DaemonState` field** | `config::HANDLE`, `shell::REGISTRY` (production use removed in 08b/08b2; kept `#[cfg(test)]` for the unit tests), `bus::BUS` (production use removed in 08c; kept `#[cfg(test)]`), `webhook::ACTIVE_ALERTS` (deleted in 08c2: no caller was left), `stats::GLOBAL_METRICS`, `session::CHAT_PRESENCE` (production use removed in 08c3; kept `#[cfg(test)]`), `DAEMON_START` | 28 / 35 / 12 / ~119 / 14 / 9 / 1 | Callers read the field; the static goes (except D3, D4) |
| **B** | **Runtime state with no field** | `run::{ACTIVE, DOORS}` (active.rs), `run::cancel::REGISTRY`, `run::pause::PAUSES`, `spend::LEDGER` (`DaemonState.spend` since 08e; the static kept `#[cfg(test)]`), `ghost_sandbox::CREATED` (`DaemonState.sandboxes` since 08e2; kept `#[cfg(test)]`), `chat_sandbox::{LAST_USED, CHAT_SANDBOX_LIFECYCLE}` (`DaemonState.sandboxes` since 08e2; kept `#[cfg(test)]`), `counters::COUNTERS_TRACKER` | 26 (run) / 9 (spend) / 15 (sandboxes) / 2 | New `DaemonState` fields; the static goes |
| B′ | Storage-layer state, used by the CLI too | `memory::index::{INDEX_CONN, WRITER}` | 16 | **Stays.** `daemoneye reindex` and other CLI paths open the index without a daemon |
| **C** | Process-level caches, sequence counters and guards | regex caches (`CMD_RE`, `BG_RE`, `shell::ansi::RE`, `shell_watch::ANSI`), `SEQ`, `PTY_SENTINEL_COUNTER`, `NEXT_TURN_TOKEN`, `PINNED_DIRTY_SEQ`, `DAEMON_HOSTNAME`, `SYS_CONTEXT`/`SYS_COLLECT`, `ready::REPORTER` (the fork pipe), `config::STARTUP_ERROR`, `ai::circuit::CIRCUIT_BREAKERS`, and the thread-local lock-order guards `bus::IN_PUBLISH` and `session::SESSIONS_LOCK_DEPTH` | — | **Stay.** Each is immutable once set, or process-scoped by nature. The two guards must stay thread-local to work |
| D | Constant tables | `TOOLS`, `APPROVAL_GATED_TOOLS`, `POLICY_TABLE`, `INVENTORY`, `PENDING_FIX`, `RUNTIME_TREE`, the glyph sets `EMOJI`/`SYMBOLS`/`ASCII` | — | Not state. Stay |
| E | CLI-process statics (the chat client, not the daemon) | `DEPTH` ×2, `TMUX_RGB`, `REPORTED`, `TMUX_FRAMING`, `PANE_ARMED`, `PANE`, `TERMINAL_RENDERER_LIVE`, `INSTALL_PANIC_RESTORE` | — | Out of scope. They are not daemon state |
| — | Test support | `TEST_HOME_LOCK`, `HOLDS_HOME_GUARD`, `REAL_HOME`, `META_LOADS`, `SCROLLBACK_ROWS_VISITED`, `INDEX_OPEN_ATTEMPTS`, `CORPUS_RECONCILE_COUNT` | — | Not production. Untouched |

**About the A/B call sites:**
- **Almost all are in `daemon/` and `webhook/`.** The exceptions are the
  counters (`stats::inc_*` in `memory`, `scripts`, `runbook`,
  `scheduler`), 3 `config::current()` calls in `shell/`, and one
  run-registry call in `shell/`. 09 places those modules below `daemon`,
  so they cannot take a `DaemonState` (§ 4, D4).
- **`CIRCUIT_BREAKERS` is real mutable state.** The audit also flagged its
  global tripping. It belongs to the `ai` layer, which is the crate's
  cleanest and depends only on `util`. Moving it means the AI client owns
  its breaker. That is a separate change, and not this note's.

## 3. How state reaches the code today

The daemon's long-lived contexts carry **pieces** of the state, not the
state itself:

| Context | Carries today |
|---|---|
| `handle_client` (`server/`) | `Arc<DaemonState>` |
| `AskContext` (`server/ask.rs`) | `&SessionStore`, `schedule_store`, a `config` snapshot, unpacked from the state |
| `ConversationLoopCtx` (`stream/`) | `sessions`, `schedule_store`, a `config` snapshot |
| `SessionCtx` (executor) | `session_id`, `&SessionStore`, `&ShellRegistry` (from `crate::shell::registry()`) |
| `trigger_ghost_turn` / `spawn::run_turn` | `sessions`, `config`, `schedule_store` as separate arguments |
| `WebhookState` (`webhook/`) | `Arc<DaemonState>` plus its HTTP maps |
| scheduled job (`scheduled.rs`) | `sessions`, `store`, `config`, `bus` as separate arguments |

The 2.0 design ([`consolidate-state-finish-2.0-clean-up.md`](consolidate-state-finish-2.0-clean-up.md)
§ D4) planned:
- `AskContext` holding the state;
- `trigger_ghost_turn(session_id, &state)`;
- `run_scheduled_job(job, name, state)`.

That stopped half-way. `handle_client` and the webhook got `DaemonState`.
`AskContext`, the ghost loop, the scheduler and the executor unpack it
back into pieces.

## 4. Proposal

**One rule:** daemon-layer code (`daemon/`, and `webhook/` wherever 09
puts it) gets runtime state from `&DaemonState`, reached through the
context it already has. It never reads it from a process-wide static.
The per-turn `&Config` snapshot stays a separate argument where a path
takes one today, because it pins one turn to one config.

**The series**, smallest first. Each phase is executor-sized and
preserves behaviour. Each one deletes a static, or adds a field and then
deletes the static:

| Phase | Scope | Sites | Deletes |
|---|---|---|---|
| **08a** contexts-carry-state | `AskContext`, `SessionCtx`, `ConversationLoopCtx`, `trigger_ghost_turn` / `spawn::run_turn`, the scheduled-job and webhook spawn paths take `&Arc<DaemonState>` in place of their `(sessions, schedule_store[, shells, bus])` tuples. **No static moves yet**: it is pure plumbing, and every later phase needs it. `DAEMON_START` folds into `started_at`. `COUNTERS_TRACKER` becomes state owned by the counters loop (08a2). | ~40 signatures | `DAEMON_START`, `COUNTERS_TRACKER` |
| **08b** shells | Every `crate::shell::registry()` in the daemon becomes `state.shells`, or `ctx.shells`, through 08a's contexts | 35 | `shell::REGISTRY` |
| **08c** bus, alerts, presence | `bus::global()` / `bus::publish()`, `alert_registry()` / `active_alerts_*()`, `global_presence()` | 12 + 14 + 9 | `BUS`, `ACTIVE_ALERTS`, `CHAT_PRESENCE` |
| **08d** runs | `RunRegistry { active, doors, cancels, pauses }` becomes a `DaemonState` field, and the free functions in `run::{active, cancel, pause}` become methods (one `RunRegistry` since 08d; production use of its global removed in 08d2, kept `#[cfg(test)]`) | 26 | `ACTIVE`, `DOORS`, `run::cancel::REGISTRY`, `PAUSES` |
| **08e** spend, sandboxes | `spend::LEDGER` → `state.spend`; the sandbox maps → `state.sandboxes` | 9 + 15 | `LEDGER`, `CREATED`, `LAST_USED`, `CHAT_SANDBOX_LIFECYCLE` (`DaemonState.sandboxes` since 08e2; kept `#[cfg(test)]`) |
| *(08f)* metrics | Only if D4 says so | ~104 daemon-side | `GLOBAL_METRICS` |

**Each phase has the same proof:**
- the static is gone (a grep);
- the full suite passes at the same count;
- at least one test that used to need `test_home()` or a global reset now
  runs on `DaemonState::new_for_test` alone. That is the isolation the
  phase buys.

**After 08a–08e**, kind A and B go from 18 statics to 2 or 3 (D3, D4),
and every daemon dependency on runtime state is visible in a signature.

## 5. Risks

- **The bus has two publishers:**
  - the daemon side, via `state.bus`;
  - code below the daemon (09's lower layers). Today that is only
    `daemon/` callers.

  If 09 lets a lower layer publish, it needs the bus passed in. Today
  none does.
- **Inline bus subscribers run inside `publish`.** `notice_sinks`
  registers them on the global bus. 08c must register on `state.bus`
  before anything publishes. That is the same order `run_daemon` uses
  today, so it is a one-line move. The lock order in
  `docs/architecture.md` § 1.2 is unchanged.
- **Test churn.** Tests that call functions taking state build
  `DaemonState::new_for_test(Config::default())`. That is the point, but
  it touches many test call sites per phase. M42 and M43 show the
  executor handles mechanical test churn well when a phase's spec gives
  the exact rewrite rule.
- **The verifier's consecutive-error rule.** 06b hard-failed when one
  file was converted function by function. 08a–08e specs must say
  "signature and body in one patch", as 06c and 07 did.

## 6. Decisions for the PE

- **D1. Adopt the rule in § 4,** that daemon-layer code takes runtime
  state from `&DaemonState`, and the series 08a–08e.
  *Recommended.*
- **D2. Contexts carry `&Arc<DaemonState>`,** not a curated subset of its
  fields. That means one parameter instead of tuples. The cost is that a
  signature no longer names *which* state a function touches. The
  alternative is per-field parameters, which are precise but bring back
  the 4- to 7-argument signatures the 2.0 design removed.
  *Recommended: the whole state.*
- **D3. `config::current()` stays** as the documented process-wide config
  handle (CLAUDE.md, Important Invariants). `state.config` *is* that
  handle, so it is not split-brained. Its 28 daemon reads could become
  `state.config.current()` in passing where a context is at hand, but the
  free function stays: the CLI and code below the daemon use it.
  *Recommended: keep it. Do not schedule a phase for it.*
- **D4. Metrics.** `stats::inc_*` is called from `memory`, `scripts`,
  `runbook` and `scheduler`, which 09 places below the daemon.
  - **(a) Recommended.** The counters stay a process-wide, write-only
    telemetry facade in a low-level `metrics` module (09). `DaemonState.metrics`
    stays the read path for `status`. There is no 08f.
  - **(b)** Lower layers stop counting, and the daemon counts at its call
    sites. That is about 11 sites moved upward. It needs 08f.
- **D5. Order relative to 09.** 08a–08e touch only daemon-layer code, and
  09's moves touch the layers below it, so they do not collide.
  *Recommended:*
  1. 09's layering gate (09a) first, because it is cheap and stops new
     back-edges during 08;
  2. then 08a–08e;
  3. then the rest of 09.

## 7. Out of scope

- The CLI-process statics (kind E), the constant tables (D), the caches
  and guards (C), and the memory index (B′).
- The circuit breakers' scope (`ai::circuit`).
- Changing what any state holds, or any lock's order or scope.
