# M44 — MCP client

**Goal:** DaemonEye uses MCP servers as tools: local servers over stdio and
remote servers over Streamable HTTP. Each configured server's tools are
available to a chat session and, where a runbook allows it, to a ghost
run. They go through the same approval gate, masking and turn log as
DaemonEye's own tools. The reference server is rexyMCP (`rexymcp serve`).

**Status:** done — the PE signed off on 2026-12-02, and it was released as `2.16.0`. (Scoped 2026-12-01 against the 2.15.0 tree, signed off by the PE 2026-12-01.)

**Release:** 2.16.0

**Depends on:** M43 (released as 2.15.0).

**Sources:** the PE's goal (2026-12-01): "enable daemoneye to use MCP
servers locally via stdio and remotely via http … daemoneye needs to be
able to use rexymcp". Also the client half of `docs/design/daemoneye-2.0.md`
§ 2.8 (`[mcp.servers.<name>]` as deferred tool groups, brokered through
the approval gate), and ledger row A10.

**Decisions (PE, 2026-12-01):**

1. **The protocol is `rmcp`** (the official Rust SDK, the crate rexyMCP
   uses), version 3.12, `default-features = false`, with only these
   features:
   - `client`;
   - `transport-child-process` (stdio);
   - `transport-streamable-http-client-reqwest` (HTTP, on the reqwest 0.13
     DaemonEye already uses).

   No server, macros or OAuth features. rmcp negotiates the protocol
   revision: it knows 2024-11-05 through 2026-07-28, including the
   revision that dropped the `initialize` handshake. DaemonEye never
   writes JSON-RPC itself.
2. **Client only.** DaemonEye *serving* MCP (`daemoneye mcp serve`,
   design 2.0 § 2.8) is a later milestone. It needs its own trust design
   for unattended callers.
3. **One deferred tool group per server.**
   - Server `<name>` is the `load_tools` group `mcp:<name>`. The catalog
     lists it with its tool names.
   - Its tools reach the model as `mcp__<name>__<tool>`, sanitized to
     the providers' common name grammar (`[A-Za-z0-9_-]`, at most 64
     characters). A name that would collide after sanitizing or
     truncation is refused at listing and logged, never silently merged.
   - A per-server `always_load = true` renders the group on every
     request.
4. **Approval is gated by default, with an allow-list in config.**
   - Every MCP call prompts: **Y** / **A** (session, per tool) / **N** /
     a typed redirect. The prompt names the server, the tool and the
     masked arguments.
   - A per-server `auto_approve = ["tool", …]` skips the prompt.
   - Server-declared annotations (`readOnlyHint`, `destructiveHint`) are
     shown in the prompt and never trusted.
   - **Ghosts:** a ghost may call an MCP tool only when its agent
     `ToolPolicy` *explicitly* allows `mcp__<name>__<tool>`
     (`explicitly_allows`, as `send_input`). Ghosts never prompt.
5. **HTTP auth uses headers from the environment.**
   - Per-server static `headers`, plus `bearer_token_env = "VAR"`, read
     from the daemon's environment at connect time.
   - No secret is stored in `config.toml`, and every header value is
     masked in logs and events.
   - OAuth is a later milestone, because rmcp's `auth` feature pulls in
     `oauth2`.
6. **stdio servers start with the daemon and are supervised.**
   - Each enabled server starts in `run_daemon`, and its tool list feeds
     the catalog. A server that fails or exits restarts with capped
     backoff.
   - `daemoneye reload` starts added servers, stops removed ones, and
     restarts any whose config changed.
   - Daemon shutdown ends every server and leaves no orphan process.
   - HTTP servers connect at start and reconnect on failure the same
     way.
7. **Test fixtures use rmcp's server side as a dev-dependency.** The
   client needs real servers to talk to in tests, so `rmcp` is also a
   *dev-dependency* with its `server`, `macros`,
   `transport-io` and `transport-streamable-http-server` features. Tests
   then run an in-process stdio server (over a duplex pipe), a stdio
   server process (a test-only `[[bin]]` or a re-exec of the test
   binary, chosen at phase 03), and an HTTP server on a loopback port.
   None of it enters the release binary. Hand-written JSON-RPC fixtures
   were rejected, because they would fall out of date as rmcp moves
   through protocol revisions.

**Exit criteria:**
- A config with one stdio and one HTTP `[mcp.servers.*]` entry starts
  both. `daemoneye mcp list` shows each server's state (connected,
  restarting, failed with its reason), its transport and its tools.
- A chat session can load `mcp:<name>`, call a tool, see the approval
  prompt, and get the masked result in history and the turn log. That
  holds for both transports, against the fixture servers in `cargo test`.
- **Live with rexyMCP:** with `rexymcp serve` configured as a stdio
  server, a chat session calls `executor_health` and `model_scorecard`.
  rexyMCP's roots check passes, through the configured `roots` or `env`.
- A ghost whose runbook's agent explicitly allows one MCP tool can call
  it, and is refused every other MCP tool.
- Killing a stdio server's process restarts it. `daemoneye reload`
  applies a changed server entry. After daemon shutdown no server
  process is left (a test asserts this).
- A call that runs past its `timeout_secs` is cancelled (the server gets
  `notifications/cancelled`) and the model gets a timeout result. A turn
  cancel cancels an in-flight MCP call.
- `tests/layering.rs` has a layer for `mcp`, refuses references to
  unlayered modules (A10), and its allowlist stays empty.
- `cargo test`, `tests/hygiene.rs` and `tests/doc_truth.rs` pass.
  `2.16.0` is released per `REXYMCP.md` § Versioning.

## Architecture references

- `docs/architecture.md` § 1 (layers) and § 2 (the tool broker). The
  milestone adds an MCP section there; that file is protected, so the
  PE approves the text at phase 07.
- [`docs/design/daemoneye-2.0.md`](../../../design/daemoneye-2.0.md)
  § 2.8: the client half.
- [`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md):
  the layer table the new `mcp` module joins.

## Phases

| #  | Phase | Ledger | Status |
|----|-------|--------|--------|
| 01 | [layering-unlayered](phase-01-layering-unlayered.md) — `tests/layering.rs` refuses a reference to a module with no layer and resolves the crate-root aliases (`crate::webhook`, `crate::daemon::stats`, …) to their real module | A10 | done |
| 02 | [mcp-config](phase-02-mcp-config.md) — `[mcp.servers.<name>]` parsed and validated (transport, command / args / env / env_passthrough / cwd / roots, url / headers / bearer_token_env, enabled, always_load, auto_approve, timeout_secs); `reload` reports added / removed / changed servers; template, config-reference and `doc_truth` gates | — | done |
| 03a | [mcp-connect-stdio](phase-03a-mcp-connect-stdio.md) — the `rmcp` dependency and the `mcp` module (layer L4); `McpConnection` over stdio (cleared env + base + `env_passthrough` + `env`, stderr captured), `tools/list` across pages, `call` with timeout and cancel (server gets `notifications/cancelled`), roots from config, `close` with no orphan; a `harness = false` fixture test that re-execs itself as the server | — | done |
| 03b | [mcp-connect-http](phase-03b-mcp-connect-http.md) — Streamable HTTP: `url`, static `headers`, `bearer_token_env` read at connect, header values masked; an axum fixture on loopback checking auth | — | done |
| 04a | [mcp-supervisor](phase-04a-mcp-supervisor.md) — `McpSupervisor` in `mcp`: one task per server, capped backoff (1–30 s, reset after 60 s), `reconcile` on start and reload (added / removed / changed), `shutdown` with no orphans; `McpConnection` shareable (`Peer` + closable service); `DaemonState.mcp` wired into `run_daemon`, reload and shutdown | — | done |
| 04b | [mcp-surfaces](phase-04b-mcp-surfaces.md) — `Request::McpList` / `daemoneye mcp list` (state, transport, tools), a `status` line and a `doctor` row | — | done |
| 05a | [dynamic-tools](phase-05a-dynamic-tools.md) — `ai` gains `DynamicTool` / `ToolSelection`; `AiClient::chat` carries runtime tools; rendered for Anthropic / OpenAI / Gemini (`parametersJsonSchema`), dynamic groups in the `load_tools` catalog; `mcp__…` calls become `CallKind::Mcp` (budget bucket `mcp_call`), refused by a route stub until 06 | [bug-05a-1](bugs/bug-05a-1.md) | done |
| 05b | [mcp-tool-catalog](phase-05b-mcp-tool-catalog.md) — the daemon builds the dynamic list from the supervisor: name mangling `mcp__<server>__<tool>` (charset, 64-char cap, collision refusal), `load_tools("mcp:<server>")`, `always_load` | — | done        |
| 06a | [mcp-call](phase-06a-mcp-call.md) — the daemon runs an `mcp__…` call: catalog resolve, live connection, chat approval prompt (`McpCallPrompt`) unless `auto_approve`, ghost allow-list by exact name, the entry's timeout under keepalive, result text masked + capped, an `mcp_call` event; policy and `ToolStarted` use the wire name; ghosts see allowed MCP tools; userinfo-URL masking | — | done |
| 06b | [mcp-call-client](phase-06b-mcp-call-client.md) — the chat client renders `McpCallPrompt` (Y / A / N / typed message), session-approves per tool, `--raw` auto-denies | [bug-06b-1](bugs/bug-06b-1.md) | done |
| 06c | [mcp-call-cancel](phase-06c-mcp-call-cancel.md) — the turn's `RunCancelSignal` reaches the executor; a turn cancel cancels an in-flight MCP call (exit criterion: the server gets `notifications/cancelled`) | — | done |
| 07 | [mcp-docs-live](phase-07-mcp-docs-live.md) — sre.toml, README, CLAUDE.md, architecture.md (PE-approved text); the live rexyMCP check | — | done |

Drafted one at a time. 03, 05 and 06 are the large ones and are likely
to split.

## Notes

- **Scoped 2026-12-01** against `146213f1` (2.15.0 plus the close
  follow-ups).
- **Renumbering.** `docs/architecture.md` named M44 "the MCP surface"
  and M45 "Knowledge". M44 is now the client only, and DaemonEye as an
  MCP server becomes a later milestone (decision 2). The roadmap line is
  corrected at phase 07.
- **Where `mcp` sits.** The client module uses `config` (L3) and `ipc`
  types, so it is domain (L4), beside `shell`. Its runtime handle lives
  in `DaemonState` (L5). The provider renderers in `ai` (L1) cannot
  name `mcp`, so the dynamic tool definitions reach them as plain data:
  a `DynamicTool { name, description, input_schema }` type owned by
  `ai`, which phase 05 adds. No allowlist line may be added.
- **rexyMCP specifics the client must handle:**
  - **Roots.** `execute_phase` checks `repo_path` against the client's
    advertised roots or `CLAUDE_PROJECT_DIR`. The per-server `roots`
    (answered through `roots/list`) and `env` cover both.
  - **Long calls.** `continue_phase` can block for up to 1800 s, so
    `timeout_secs` is per server, with a per-call override up to a hard
    cap.
  - **Polling tools.** `execute_phase` returns a `run_id` at once, and
    the model polls `get_run_status`. Nothing special is needed beyond
    the approval allow-list.
- **Phase 02 re-cut (2026-12-01, architect):** the `rmcp` dependency and
  the `mcp` layer row move to 03, where the module first exists; 02 is
  config only. `env_passthrough` added: a stdio server starts with a
  cleared environment plus a fixed base, so the daemon's API keys never
  reach it unasked.
- **Not sandboxed.** stdio servers run on the daemon host as the user,
  like `[hosts.*]` commands, not inside sbx. The README and CLAUDE.md
  sandbox section say so at phase 07.
- **Pre-dispatch rule for every phase** (WORKFLOW rule 8.4 and the
  refactor fold, both 2026-12-01): every phase carries a closed file
  list, its first edit lands early, and every Fact site and grep is
  classified against the test boundary.

## Retrospective (2026-12-02)

**Every exit criterion is met:**
- **Both transports start and are listed.** `daemoneye mcp list` shows
  each server's state, transport and tools. Live for stdio; for HTTP,
  through the `mcp_client` fixture tests.
- **A chat loads, prompts and records.** A chat loads `mcp:<name>`,
  prompts, and records the masked result in the history (live with
  rexyMCP; 06a/06b tests).
- **rexyMCP works live.** `executor_health` (through the panel) and
  `model_scorecard` (through `auto_approve`) were called live, and
  rexyMCP's roots check refused an out-of-project `repo_path` through
  `env`. See phase 07.
- **The ghost allow-by-name gate holds.** Unit tests in
  `dispatch_mcp` and `catalog`; not run live.
- **Supervision works.** A killed server restarts (live and test),
  `reload` restarts a changed entry (live), and shutdown leaves no
  orphan (live and test).
- **Timeouts and cancels reach the server.** A timeout cancels on the
  server, and a run cancel cancels an in-flight call (06c, with
  `notifications/cancelled` asserted).
- **The layering gate holds.** `tests/layering.rs` has the `mcp`
  layer and refuses unlayered modules (A10), and its allowlist is
  empty.
- **Every gate passes.** `cargo test`, hygiene and doc_truth: lib 3366
  and mcp_client 29.

**Phases:**
- 01, 02, 03a, 03b, 05b and 06c were approved first try.
- 04a, 04b, 05a and 06b bounced once each, and the architect took each
  bounce over.
- 06a hard-failed on a read-only stall at turn 60 and was finished by
  architect takeover.
- 07 was architect-run by design.

**What went well:**
- **The fixture server.** The test binary re-execs itself as a stdio
  server and serves the same fixture in-process over HTTP, which made
  every transport behaviour testable without a network.
- **Keeping `ai` free of `mcp`.** The `DynamicTool` seam kept the
  layering allowlist empty.

**What to carry forward:**
- **GLM's read paralysis is unchanged.** 06a stalled despite the
  "edit by turn 3" rule. Small bounces were cheaper to take over than
  to re-dispatch, and that held for all four.
- **Live checks find what the unit tests cannot.**
  - F1: rexyMCP 0.9.1 never calls `roots/list`, so the docs now say to
    set `CLAUDE_PROJECT_DIR` in `env`. Worth fixing on the rexyMCP side.
  - F2: the seeded example's `args = ["serve"]` lacked `--config`.
    Fixed.
- **One per-call item was left undone.** The scoping note's per-call
  timeout override ("up to a hard cap") was not built: `timeout_secs`
  is per server, 1–3600 s. A rexyMCP entry that uses `continue_phase`
  should set `timeout_secs = 1800`, as the README example does.

**Close (2026-12-02).** The PE signed off and approved the
`docs/architecture.md` text in
[`architecture-proposal.md`](architecture-proposal.md). It was applied:
§ 2.5 MCP servers as tools, the non-goal, and the release table (with
the missing 2.15.0 row). The milestone was released as `2.16.0`.
