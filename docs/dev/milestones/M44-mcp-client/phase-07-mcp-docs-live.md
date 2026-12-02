# Phase 07 — mcp-docs-live: the MCP docs and the live rexyMCP check

**Milestone:** M44 — MCP client
**Status:** done (architect-run by design: a docs phase plus a live check the executor cannot drive, 2026-12-02)
**Drafted:** 2026-12-02
**Depends on:** phases 01–06c (done)
**Tags:** language=rust, kind=docs, size=s

## Goal

Document the MCP client for its users and the model, and prove the
milestone's live exit criterion: with `rexymcp serve` configured as a
stdio server, a chat session calls `executor_health` and
`model_scorecard`, and rexyMCP's roots check passes.

`docs/architecture.md` is protected. Its MCP section and the corrected
roadmap line go to the PE as proposed text at the milestone boundary,
not in this phase.

## Spec

1. **Live check.** Run the throwaway-HOME harness with `rexymcp serve`
   as a stdio server, and record each exit-criterion observation in the
   Update Log. Done when that entry is written.
2. **Docs.**
   - README: a `[mcp.servers.<name>]` reference section; the
     not-sandboxed note; the doctor line.
   - `assets/etc/config.toml` and `config-reference.md`: rexyMCP's
     `--config` argument and `CLAUDE_PROJECT_DIR`.
   - `sre.toml`: a paragraph on the `mcp:<server>` groups.
   - CLAUDE.md: the not-sandboxed line.

   Done when the four gates pass.

## Acceptance criteria

- [x] A live chat loads `mcp:rexymcp`, calls `executor_health` through
      the approval panel and `model_scorecard` through `auto_approve`.
      Both results are in the session history; each call wrote one
      `mcp_call` event, and none carries arguments.
- [x] rexyMCP's roots check is live: an `execute_phase` whose
      `repo_path` lies outside the configured `CLAUDE_PROJECT_DIR` is
      refused, and the model gets the server's error text.
- [x] `daemoneye reload` restarts a changed entry (new pid, and the old
      process is gone). Killing the server's process restarts it.
      `daemoneye stop` leaves no server process.
- [x] All four gates pass.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-02 (evidence: live check)

**The harness.**
- A throwaway `HOME=/tmp/de44-live` and a release build of `d46da08d`.
- A private tmux (`-S /tmp/de44-live/emu.sock`, `TMUX` and every
  `CLAUDE*` variable unset).
- The model was GLM-5.3-Flash at `brain:8000`, with `[approvals]
  commands = false`.

The server entry:
```toml
[mcp.servers.rexymcp]
transport    = "stdio"
command      = "/home/matt/.cargo/bin/rexymcp"
args         = ["serve", "--config", "/home/matt/src/daemoneye/rexymcp.toml"]
roots        = ["/home/matt/src/daemoneye"]
env          = { HOME = "/home/matt" }   # + CLAUDE_PROJECT_DIR, added before the reload step
auto_approve = ["model_scorecard"]
timeout_secs = 60
```

**Observations, in order:**
1. **The server connected.** `daemoneye mcp list` after start:
   ```
   rexymcp  stdio  connected  pid 1410574
     tools: continue_phase, execute_phase, executor_health, executor_log_search, executor_log_tail, get_run_status, get_turn, model_profile, model_scorecard, stop_phase
   ```
2. **`executor_health` went through the panel.** Asked to load
   `mcp:rexymcp` and call `executor_health`, the model ran
   `load_tools: mcp:rexymcp`. The panel then read
   `🔌 AI wants to call MCP tool executor_health on server rexymcp` /
   `{}` /
   `Approve? [Y]es  [A]pprove for this tool  [N]o  or type a message ›`.
   `a` answered
   `✓ approved — rexymcp/executor_health auto-approved for this session`.
   The call ran in 8.7 s and returned
   `{"base_url": "http://brain:8000/v1", "models": ["GLM-5.3-Flash"], "reachable": true}`.
3. **`model_scorecard` skipped the panel.** It was in `auto_approve`,
   so no panel appeared. It ran in 0.0 s, and the model summarised the
   135-run scorecard.
4. **The records.** The session history
   (`var/log/sessions/8212f70808af832a.jsonl`) holds both tool results
   under `mcp__rexymcp__executor_health` and
   `mcp__rexymcp__model_scorecard`. The `mcp_call` events:
   ```
   {"elapsed_ms":8696,"event":"mcp_call","outcome":"ok","pid":1410556,"server":"rexymcp","session":"8212f70808af832a","tool":"executor_health","ts":"2026-12-02T12:51:12.279021177+00:00"}
   {"elapsed_ms":13,"event":"mcp_call","outcome":"ok","pid":1410556,"server":"rexymcp","session":"8212f70808af832a","tool":"model_scorecard","ts":"2026-12-02T12:51:39.384563073+00:00"}
   {"elapsed_ms":15939,"event":"mcp_call","outcome":"failed","pid":1410556,"server":"rexymcp","session":"8212f70808af832a","tool":"execute_phase","ts":"2026-12-02T12:52:42.143875797+00:00"}
   ```
   None carries arguments or results. The run turn log
   (`var/log/runs/*.jsonl`) records no tool calls for any tool, by
   design: it holds only `run_started`, `turn_started`, `note` and
   `run_finished`.
5. **`daemoneye reload` restarted the changed entry.** I added
   `CLAUDE_PROJECT_DIR = "/home/matt/src/daemoneye"` to `env` and ran
   `daemoneye reload`, which printed
   `applied (1 key): mcp.servers.rexymcp.env.CLAUDE_PROJECT_DIR`.
   `mcp list` then showed `pid 1411363`, and the old pid 1410574 was
   gone.
6. **rexyMCP's roots check refused an out-of-project repo.** I asked
   for `execute_phase` with `repo_path "/tmp/de44-live/outside"`. The
   panel showed the arguments as pretty JSON; I approved with `y`. The
   model got
   `MCP tool mcp__rexymcp__execute_phase failed: mcp server rexymcp: Mcp error: -32602: repo_path /tmp/de44-live/outside does not corroborate against any MCP root or the project-dir env var (CLAUDE_PROJECT_DIR / ANTIGRAVITY_PROJECT_DIR). Inspected roots: none advertised … Project dir: /home/matt/src/daemoneye`.
   No run started.
7. **A killed server restarted.** After `kill -9 1411363`,
   `mcp list` showed
   `restarting  attempt 1: the connection closed (the server exited or the transport ended)`,
   and 5 s later `connected  pid 1411605`.
8. **`daemoneye stop` left no server process.** After
   `daemoneye stop`, pid 1411605 was gone, and
   `pgrep -f '^/home/matt/.cargo/bin/rexymcp serve --config /home/matt/src/daemoneye'`
   printed nothing (exit 1). The `/proc` `HOME=` scan found only the
   harness pane's bash, which went with the tmux server.

**Findings:**
- **F1, rexyMCP 0.9.1 never reads `roots/list`.** In
  `mcp/src/server.rs`, `roots_list` is a hard-coded empty `Vec`, so its
  check uses `CLAUDE_PROJECT_DIR` only. DaemonEye's `roots` answer is
  correct but unused by rexyMCP today. The docs now tell users to set
  `CLAUDE_PROJECT_DIR` in `env`. This is a rexyMCP issue, not a
  DaemonEye one.
- **F2, the seeded config example's `args = ["serve"]` was wrong.**
  `rexymcp serve` requires `--config`. Fixed in `assets/etc/config.toml`,
  and the README example carries it.
- **The ghost exit criterion** (an explicit allow by name runs the tool,
  and every other MCP tool is refused) is held by unit tests:
  `dispatch_mcp::tests::a_ghost_*` and
  `catalog::tests::a_ghost_sees_only_the_tools_its_policy_allows_by_name`.
  It was not exercised live.
- **The HTTP transport** is held by the `mcp_client` fixture tests
  (`http_*`, against an in-process Streamable HTTP server). There is no
  live remote server.

### Update — 2026-12-02 (evidence: gates)

**Docs changed:**
- `README.md`: the `[mcp.servers.<name>]` sections, the not-sandboxed
  note, and the doctor line.
- `assets/etc/config.toml` and
  `assets/memory/knowledge/config-reference.md`: rexyMCP's `--config`
  and `CLAUDE_PROJECT_DIR`.
- `assets/prompts/sre.toml`: the `mcp:<server>` groups.
- `CLAUDE.md`: the not-sandboxed line.

Each run's output was redirected to a file and is pasted from that file.

**Gate 1** `cargo fmt --all -- --check`: exit 0, no output.

**Gate 2** `cargo build`: exit 0.

**Gate 3** `cargo clippy --all-targets --all-features -- -D warnings`: exit 0.

**Gate 4** `cargo test 2>&1 | grep -E …` (under `prlimit --as=24000000000`), exit 0:
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3366 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 146.73s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.54s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.47s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.74s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.92s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
The counts: lib 3366, mcp_client 29, integration 45, isolation 14, layering 13, doc_truth 19 and hygiene 16.
