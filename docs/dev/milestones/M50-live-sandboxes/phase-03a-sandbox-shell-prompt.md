# Phase 03a — sandbox-shell-prompt: the approval panel for opening a sandbox shell

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 02b
**Estimated diff:** about +350 lines: one pure line builder, two IPC variants, one client panel module, one session grant, one daemon-side ask helper, eight tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).
- 2026-12-16 — work begun: status in-progress (executor).

## Update Log

### Update — 2026-12-16 07:20 (started)

Work on the sandbox-shell-prompt phase has begun: the pure line builder, the
two IPC variants, the client panel with the per-profile session grant,
`ask`'s denial and the daemon-side ask helper, with the eight named tests.

### Update — 2026-12-16 07:20 (end-to-end verification)

The gate set and the acceptance criteria, run against the real artifacts after
`cargo fmt --all`:

- `cargo fmt --all -- --check` — clean.
- `cargo build` — clean, no new warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — clean.
- `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0`
  (every `test result:` line is `ok.`; full suite green).
- AC1: the eight named tests all exist — the `for t in …; do grep -rqE
  "fn $t\b" src/ || echo "missing: $t"; done` loop printed nothing.
- AC2: `grep -c "SandboxShellPrompt" src/cli/program_status_emit.rs` → `2`.
- AC3: `grep -c "sandbox_profiles" src/cli/commands/approval.rs` → `3`.
- AC4 (preservation): `git diff 0481bcfc -- src/ipc.rs | grep -c
  "PROTOCOL_VERSION"` → `0`.
- AC5 (preservation): `cargo test --lib draft_grants` →
  `test result: ok. 3 passed; 0 failed; …`.
- AC6 (preservation): full suite's non-`ok.` `test result:` count → `0`.

Mutation checks (each run once against the real test, then restored with the
file byte-identical to the committed copy):

1. Removing the session-grant short-circuit from `decide_sandbox_shell` →
   `test cli::commands::stream::prompts_sandbox::tests::the_sandbox_panel_grants_the_profile_for_the_session ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.
2. Making `parse_sandbox_shell_reply` ignore the reply's id →
   `test daemon::executor::shell_sandbox::ask_tests::ask_sandbox_shell_reads_approved_declined_and_redirect ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.
3. Emitting the secret's `source` in a secret line →
   `test config::sandbox_shell_lines::tests::sandbox_shell_lines_name_every_grant_in_order ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`.

Notes: fact 6 applied — `src/ipc.rs` went over the 800-line cap
(808 production lines), so `file src/ipc.rs 808` was added to
`tests/hygiene_allowlist.txt` with a one-line reason, as the fact authorizes.
The daemon-side test drives the real `StreamClient` over in-memory buffers
(the same seam `dispatch_fit_apply.rs`'s tests use), not a hand-rolled fake.


## Goal

M50 decision 2 says opening a sandbox shell is asked. The panel names the profile, the workload or agent, the network plan, the mounts and the secret names, and `[A]pprove session` covers later opens of the same profile in the same session.

This phase builds that ask end to end **without wiring it to a tool**:

- the plain-language lines;
- the `Response::SandboxShellPrompt` and `Request::SandboxShellResponse` frames;
- the chat client's panel, with a per-profile session grant;
- `daemoneye ask`'s automatic denial;
- the daemon-side helper that sends the prompt and reads the reply.

Phase 03b adds `open_shell(sandbox, agent?)`, which calls the helper before `open_sandbox_shell`.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 is the pure line builder and its test.

## Facts (checked at drafting against `0481bcfc`)

1. **The template to copy is M49's trial prompt.** Follow it at every layer:
   - `Response::TrialPrompt { id, target, grants }` and `Request::TrialResponse { id, approved }` in `src/ipc.rs`, with their serde round-trip tests in the same file's test items;
   - the `kind()` name in `src/ipc_types.rs`;
   - the blocked-state and permission-kind arms in `src/cli/program_status_emit.rs`;
   - `auto_deny_raw_prompt` in `src/cli/commands/ask.rs`, with the test `raw_mode_denies_a_trial_prompt`;
   - the client panel module `src/cli/commands/stream_prompts_trial.rs`, declared in `stream.rs` with `#[path]`;
   - the dispatch arm in `stream_ask.rs`;
   - the daemon side, `ask_once` in `src/daemon/executor/dispatch_fit.rs`: send the frame, then read one reply under `USER_PROMPT_TIMEOUT`. EOF is an error; anything else that is not an approval for this id is a decline.
2. **The difference: this prompt has a session approval and a typed redirect**, as the MCP prompt does:
   - `src/cli/commands/stream_prompts_mcp.rs`: `build_approval_prompt`, `parse_approval_response` and `read_approval_input`; the `✓ auto-approved (session)` line; a grant inserted into `SessionApproval` on `A`;
   - `parse_mcp_reply` in `src/daemon/executor/dispatch_mcp.rs`: approved, declined, or a redirect carrying the typed text, and a reply for another id is a decline.
3. **`SessionApproval`** (`src/cli/commands/approval.rs`) holds the session grants, for example `mcp_tools: HashSet<String>`. Add `sandbox_profiles: HashSet<String>`, keyed by the profile name. Do **not** add it to `summary()` or `GrantSummary`: the status bar's sandbox view is phase 05.
4. **The plain-language wording already exists** for fit drafts. `src/config/fit_grants.rs`'s private `profile_grants` writes `workload: …`, `mixin: …`, `network: none (no host is reachable)` / `network: through the sbx proxy` / `host denied: …`, and `mount: <host> at <path>, read-only|read-write`. Factor the network and mount wording into a shared function so both use it. `draft_grants`'s output must not change: its existing tests (`draft_grants_names_every_grant_in_order` and the others in that file) are the preservation check.
5. **`SandboxSecret`** (`src/config/sandbox.rs`) has `service: Option<String>` (a service secret) or `env: Option<String>` (a custom secret's variable name). A secret line names only those, **never** `source`.
6. **`src/ipc.rs` is about 785 production lines** (its tests begin near line 786), and the cap is 800. If the two variants push it over, add `file src/ipc.rs <n>` to `tests/hygiene_allowlist.txt` with a one-line reason. That is accepted (PE). Keep the variants' doc comments short.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside the test module.
8. **Adding a `Request` or `Response` variant does not bump `PROTOCOL_VERSION`** (CLAUDE.md invariant). Do not bump it.
9. **Calibration from 02a and 02b.** Assert whole values. Use `assert_eq!` on the line vectors and on the panel lines, never `contains` alone. A test of the session grant drives the real handler logic, not a copy of it.

## Closed file list

- `src/config/fit_grants.rs`, and a new `src/config/sandbox_shell_lines.rs` (or the builder inside `fit_grants.rs` if you prefer one file; `config/mod.rs` declares a new module)
- `src/ipc.rs`, `src/ipc_types.rs`
- `src/cli/program_status_emit.rs`, `src/cli/commands/ask.rs`, `src/cli/commands/approval.rs`, `src/cli/commands/stream.rs` (the `#[path]` declaration only), `src/cli/commands/stream_ask.rs`, and a new `src/cli/commands/stream_prompts_sandbox.rs`
- `src/daemon/executor/shell_sandbox.rs` (the ask helper)
- `tests/hygiene_allowlist.txt` (only if fact 6 applies), this phase doc, and the M50 README row

## Edit order

1. **The line builder** (pure, in `config`):

   ```
   pub fn sandbox_shell_lines(profile_name: &str, profile: &SandboxProfile, agent: Option<&str>) -> Vec<String>
   ```

   The lines, in order:
   - `profile: <profile_name>`;
   - `workload: <agent> (an sbx built-in agent)` when `agent` is given, else `workload: <profile.kit>`;
   - one `mixin: <m>` per mixin;
   - the network line or lines, in fit_grants' wording;
   - one `mount: …` per mount, in fit_grants' wording;
   - one `secret: <service>` per service secret and one `secret: <env> (custom)` per custom secret;
   - last, the fixed line `the sandbox is removed when the shell closes`.

   It never reads `source`, so a secret's source can never appear.
2. **The frames.**
   - `Response::SandboxShellPrompt { id: String, profile: String, lines: Vec<String> }`;
   - `Request::SandboxShellResponse { id: String, approved: bool, #[serde(default)] user_message: Option<String> }`;
   - the `kind()` name `SandboxShellPrompt`;
   - the two `program_status_emit` arms;
   - `ask.rs` denies it (`approved: false`, no message).
3. **The session grant.** Add `SessionApproval.sandbox_profiles`.
4. **The client panel**, a new `stream_prompts_sandbox.rs` with a `handle_sandbox_shell_prompt` in the trial handler's shape:
   - the header `\n  ⧉ AI wants to open a shell in a new sandbox\n`, then each line indented four spaces;
   - when the session already holds the profile, commit `  ✓ auto-approved (session)\n` and approve without reading input;
   - otherwise read one answer with `build_approval_prompt("this profile", true)`, parsed by `parse_approval_response`:
     - `A` inserts the profile and commits `  ✓ approved — profile <name> auto-approved for this session\n`;
     - `Y` commits `  ✓ approved\n`;
     - a timeout commits `  ⏱ approval timed out — no shell was opened\n` and declines;
     - a typed message declines and carries the text as `user_message`.
   - Then send `Request::SandboxShellResponse`.
   - Keep the decision logic in a pure function the tests can drive. The pure part takes the panel input (or `None` for a timeout) and `&mut SessionApproval`, and returns `(approved, user_message)` together with the commit lines. That way no renderer is needed in the tests.
5. **The daemon-side helper**, in `shell_sandbox.rs`:

   ```
   pub async fn ask_sandbox_shell<C: ToolClient>(call_id: &str, profile: &str, lines: Vec<String>, client: &mut C) -> anyhow::Result<SandboxShellReply>
   ```

   - `pub enum SandboxShellReply { Approved, Declined, Redirect(String) }`.
   - Mask each line (`crate::ai::mask_sensitive`) before the send.
   - EOF (`Ok(Ok(0))`) is an `Err`. A timeout, a reply for another id, another request kind or an unparseable line is `Declined`.
   - Make it `pub` like `open_sandbox_shell`, so it is not dead code before 03b wires it.

## Tests (named; none exists today)

- `sandbox_shell_lines_name_every_grant_in_order` (config). A profile with kit `k`, one mixin, `network = "proxy"` with one deny, one read-only mount, a service secret `github` and a custom secret `env = "API_TOKEN"` whose source is `from_env = "SHOULD_NOT_SHOW"`. Called with `agent: None`, the result `assert_eq!`s the exact vector. A second call with `Some("claude")` changes only the workload line, again by exact vector. Assert also that no line contains `SHOULD_NOT_SHOW`.
- `sandbox_shell_lines_say_none_for_a_mountless_offline_profile`: the default profile's exact vector (`network: none (no host is reachable)`, with no mount or secret lines).
- `a_sandbox_shell_prompt_round_trips` and `a_sandbox_shell_response_round_trips` (`ipc.rs` tests): serde both ways. `kind()` is `"SandboxShellPrompt"`. A response JSON without `user_message` deserialises to `None`.
- `raw_mode_denies_a_sandbox_shell_prompt` (`ask.rs`).
- `the_sandbox_panel_grants_the_profile_for_the_session` (client, the pure decision function):
  - `"a"` on profile `p` approves and inserts `p`;
  - a second decision on `p` with **no input** (`None` is a timeout, so this proves the grant short-circuits before reading) approves with the auto-approved line;
  - a decision on profile `q` with `None` declines with the timeout line.
- `the_sandbox_panel_redirects_a_typed_message`: input `"use the default profile"` declines with `user_message == Some("use the default profile")` and inserts nothing.
- `ask_sandbox_shell_reads_approved_declined_and_redirect` (`shell_sandbox.rs`). Drive it with a fake `ToolClient`, as `dispatch_fit.rs`'s and `dispatch_mcp.rs`'s tests do:
  - an approving reply for the id gives `Approved`;
  - an approving reply for another id gives `Declined`;
  - a reply carrying `user_message` gives `Redirect`;
  - EOF gives `Err`;
  - the sent frame's `lines` `assert_eq!` the masked input.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Remove the session-grant short-circuit in the decision function → `the_sandbox_panel_grants_the_profile_for_the_session` fails.
2. Make `ask_sandbox_shell` ignore the reply's id → `ask_sandbox_shell_reads_approved_declined_and_redirect` fails.
3. Emit the secret's `source` in a secret line → `sandbox_shell_lines_name_every_grant_in_order` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–5 in order, with the named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass: `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name together with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in sandbox_shell_lines_name_every_grant_in_order sandbox_shell_lines_say_none_for_a_mountless_offline_profile a_sandbox_shell_prompt_round_trips a_sandbox_shell_response_round_trips raw_mode_denies_a_sandbox_shell_prompt the_sandbox_panel_grants_the_profile_for_the_session the_sandbox_panel_redirects_a_typed_message ask_sandbox_shell_reads_approved_declined_and_redirect; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "SandboxShellPrompt" src/cli/program_status_emit.rs` prints `2`.
3. `grep -c "sandbox_profiles" src/cli/commands/approval.rs` prints `1` or more.
4. `git diff 0481bcfc -- src/ipc.rs | grep -c "PROTOCOL_VERSION"` prints `0` (preservation).
5. `cargo test --lib draft_grants 2>&1 | grep "test result"` shows 0 failed (preservation: the fit wording is unchanged).
6. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).

## Out of scope

- `open_shell`'s new arguments and the call to the helper. That is phase 03b.
- The status bar's grant summary and `/sandbox`. That is phase 05.

## Update Log
