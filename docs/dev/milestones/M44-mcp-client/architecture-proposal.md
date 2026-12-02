# M44 — proposed `docs/architecture.md` text (awaiting PE approval)

`docs/architecture.md` is protected, so these edits are proposed here
and applied only on the PE's approval, as part of the milestone close.
There are three edits.

## 1. A new § 2.5, after § 2.4 "Remote-host execution model"

```markdown
### 2.5 MCP servers as tools

DaemonEye is an MCP **client**: it uses tools that MCP servers provide,
next to its own. Serving MCP to other agents is a later milestone, with
its own trust design for unattended callers.

- **Transports.** A `[mcp.servers.<name>]` entry runs a local server as a
  child process over stdio, or reaches a remote one over Streamable HTTP.
  The protocol is `rmcp`, client features only; DaemonEye never writes
  JSON-RPC itself.
  - A stdio child starts with a cleared environment, plus a fixed base
    and what the entry passes.
  - HTTP auth is static headers plus a bearer token read from the
    daemon's environment at connect time. No secret lives in
    `config.toml`.
- **Supervision.** The `mcp` module (layer L4) holds an `McpSupervisor`
  in `DaemonState`, with one task per enabled server.
  - A task connects, lists the server's tools, and reconnects with
    capped backoff (1–30 s) when the server exits or the transport ends.
  - `daemoneye reload` reconciles the set: it starts added servers,
    stops removed ones and restarts changed ones.
  - Daemon shutdown ends every server, with no orphan.
- **Tools as data.** The provider renderers live in `ai` (L1) and cannot
  name `mcp`, so the supervisor's catalog hands them plain
  `DynamicTool`s.
  - Each server is the deferred group `mcp:<name>`, which `load_tools`
    pulls in, unless the entry sets `always_load`.
  - Each tool is `mcp__<name>__<tool>`, sanitized to the providers'
    common name grammar. A name that would collide after sanitizing,
    or run past 64 characters, is refused and logged, never merged.
  - The catalog maps a name back to its server and tool through its own
    table, never by splitting the string.
- **The gate.** An MCP call is a tool call like any other: the same
  per-turn budgets (bucket `mcp_call`), masking and session history.
  - **In chat it prompts**, with the server, the tool, the masked
    arguments and the server's hints, which are shown and never
    trusted. The answers are Y, A (this tool for the session), N, or a
    typed redirect. The entry's `auto_approve` skips the prompt.
  - **A ghost never prompts.** It sees and calls only the MCP tools its
    agent's `ToolPolicy` explicitly allows by name.
  - The agent tool policy judges an MCP call by its `mcp__…` name.
- **Bounds.** Each call has the entry's `timeout_secs`. A call past it,
  or one whose run is cancelled, is cancelled on the server
  (`notifications/cancelled`).
  - A result is masked and cut to 256 KiB.
  - Each call writes one `mcp_call` event with the server, the tool, the
    outcome and the time taken, never the arguments or the result.
- **Not sandboxed.** A stdio server runs on the daemon host as the user,
  like a `[hosts.*]` command. It does not run in sbx.
```

## 2. § 4 Non-goals: one bullet

```markdown
- **No MCP server (yet).** DaemonEye consumes MCP tools; it does not
  expose its own tools over MCP. That waits for a trust design for
  unattended callers.
```

## 3. § 5 "Since 2.0": the release table and the "Next" list

Add two rows to the release table. The M43 row is missing today.

```markdown
| 2.15.0 | 2026-12-01 | M43 Architecture & debt |
| 2.16.0 | <close date> | M44 MCP client |
```

Replace the "**Next:**" list:

```markdown
**Next:**
- **Knowledge (M45).**
- **DaemonEye as an MCP server** is a later milestone (M44 decision 2).
```
