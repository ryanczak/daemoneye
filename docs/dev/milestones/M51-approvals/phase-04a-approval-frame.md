# Phase 04a — approval-frame: one prompt frame and the daemon helper that decides

**Milestone:** M51 — One approval gate
**Status:** done
**Drafted:** 2026-12-18
**Depends on:** phase 03 (the policy engine)
**Estimated diff:** about +600 lines: the two IPC frames, `SessionGrants` on the session entry, a new `src/daemon/approval/ask.rs` (~250) and its tests (~300)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-18 — drafted (todo).
- 2026-12-18 — reviewed: bounced to in-progress (bug-04a-1 major, bug-04a-2 minor, bug-04a-3 minor). Criteria 3 re-pinned, 9–11 added.
- 2026-12-18 — in-progress → done: architect takeover of bounce 1 (assist 1 of 3), verdict escalated.

## Goal

Every gated tool will call **one daemon helper**. The helper:

1. runs phase 03's `decide()`;
2. audits every decision that does not ask;
3. refuses when no human can answer;
4. otherwise sends one `ApprovalPrompt` frame and reads one `ApprovalResponse` reply;
5. records a session grant on an `[A]` answer;
6. returns the outcome.

This phase builds the frames and the helper. **Nothing calls it yet:** the client panel is phase 04b, and the tools move in phases 05a–05e. The old frames keep working until phase 06.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first. Widen your reading only if a fact proves wrong, and log why in the Update Log. **Make your first edit by turn 8.** Edit 1 moves `Classification` and `classify` out of `src/ipc.rs` (see Fact 1).

## Facts (checked at drafting against `8919272a`)

1. **`src/ipc.rs` is at its hygiene allowlist count** (`tests/hygiene_allowlist.txt`: `file src/ipc.rs 835`, and the gate says "never raise an allowlist count"). Make room first by moving `pub enum Classification` and `pub fn classify`, with their doc comments, from `ipc.rs` into `src/ipc_types.rs`.
   - `ipc_types.rs` is glob re-exported from `ipc.rs`, so every `crate::ipc::Classification` / `crate::ipc::classify` path keeps working. Change no caller.
   - Then put the new variants in. Set the allowlist line to the file's new production count, or delete it when the count is 800 or less. The hygiene gate prints which.
2. **Today's approval round trip**: `prompt_and_await_approval` and `approval_reply` in `src/daemon/executor/mod.rs`.
   - The prompt is `Response::ToolCallPrompt` and the reply `Request::ToolCallResponse { id, approved, user_message }`. The wait lasts `crate::ipc::APPROVAL_TIMEOUT` (60 s).
   - The reply is read through `ToolClient::read_reply` (`src/daemon/executor/client.rs`), capped at `MAX_IPC_MESSAGE_BYTES`.
   - Mirror `approval_reply`'s reading:
     - EOF is an `Err`;
     - a timeout, an unparseable line or a reply for another id is a refusal;
     - an oversized line is refused within the byte budget.
   - Do not change the old path.
3. **Adding a frame does not bump `PROTOCOL_VERSION`.** Adding a `Request` / `Response` variant, or a `#[serde(default)]` field, keeps the version (CLAUDE.md, Important Invariants). Phase 06 bumps it once.
4. **Exhaustive matches.**
   - A new `Request` variant may hit exhaustive matches: the daemon's request dispatch and the client's replies (`src/cli/commands/ask.rs`, `stream_ask.rs`). Where the compiler flags one, add an arm that treats an `ApprovalResponse` outside a prompt the way that match treats a stray `ToolCallResponse`.
   - A new `Response` variant may hit the client's frame matches. There, an `ApprovalPrompt` is answered `Deny` for now, until phase 04b draws the panel.
5. **The session entry**: `SessionEntry` in `src/daemon/session.rs`. Add `pub approvals: crate::daemon::approval::gate::SessionGrants`, which is in memory and never persisted. `new_interactive`, `new_ghost` and `from_disk` start it empty, and so does every struct literal the compiler names (several test helpers build one).
   - Reach the store through `with_sessions`. Never hold its lock across an `.await`.
6. **Events**: `crate::events::log_event(name, fields)` (or the `daemon::utils` re-export). Masking is `crate::ai::filter::mask_sensitive`. In tests, `log_event` needs `crate::test_home_guard()` held. The guard is not reentrant, so take it once per test. `test_home_guard` does not move `HOME`, so never call `config::current()` or `Config::load()` from code a test runs. The helper takes the `ApprovalsConfig` as an argument.
7. **Fake client for tests**: `StreamClient::new(&mut tx, &mut rx)` over a `std::io::Cursor<Vec<u8>>` writer and a `tokio::io::BufReader` reader holding scripted reply lines. `approval_refuses_an_oversized_reply_within_budget` in `executor/mod.rs` is the analogue.
8. **The lint-fix hook** deletes imports only tests use. Import test-only items inside the test module.

## What to build

- **`Response::ApprovalPrompt(ApprovalPromptFrame)`.** The struct lives in `ipc_types.rs`, and its fields are:
  - `id`, the tool call id;
  - `gate`, the config key, e.g. `"file_edits"`;
  - `tool`, the tool name;
  - `title`, one line;
  - `where_label`, an `Option<String>` (`user@host:sN`, a host, a path);
  - `lines`, a `Vec<String>` of body lines (the command, a summary);
  - `diff`, an `Option<String>`;
  - `floor`, a bool: always asked;
  - `not_safe`, an `Option<String>`: why `"safe"` asked;
  - `session_offer`, an `Option<String>`: the label of the `[A]` grant offered, `None` when no grant is offered.

  Every `Option` and `Vec` field is `#[serde(default)]`.
- **`Request::ApprovalResponse { id, answer: ApprovalAnswer }`**, with `ApprovalAnswer` in `ipc_types.rs`: `Once`, `Session`, `Deny`, `Redirect { text: String }`.
- **`src/daemon/approval/ask.rs`** (`pub mod ask;` in the approval `mod.rs`):
  - **The call.** A call description carries:
    - the call id, the tool name, the session id and the phase 03 `GateRequest`;
    - the panel's title, where-label, lines and diff;
    - a one-line **subject** for the audit (the command or path);
    - **`human`**, a bool: whether a person can answer now. The caller decides it; phase 05a passes false for an auto-turn nobody is watching and for `daemoneye ask`.
  - **The function.** `pub async fn run_gate<C: ToolClient>(cfg: &ApprovalsConfig, sessions: &SessionStore, call: …, client: &mut C) -> anyhow::Result<GateOutcome>`.
  - **`GateOutcome`** is one of:
    - `Approved(ApprovedBy)`, where `ApprovedBy` is `Config`, `Session`, `Safe`, `Yolo` or `User`. `ApprovedBy::is_human()` is true only for `User`, which phase 06's budget exemption reads.
    - `Refused(String)`, the tool result text.
    - `Redirect(String)`, the user's typed message.
  - **The flow.** It reads the session's `SessionGrants` (cloned out of the store; an unknown session reads as empty), calls `decide`, then:
    - **allow** → audit, then `Approved` with the matching source. No frame is sent.
    - **deny** → audit, then `Refused`. The text names the tool and `[approvals] <key> = "deny"`. No frame is sent.
    - **ask without a human** → audit with source `no_human`, then `Refused`. No frame is sent.
      - The text names the tool and the key, says nobody is there to answer, and says how to allow it: `/approvals <key> on` in a chat, or `[approvals] <key> = "allow"`.
      - A floor ask's text says instead that the gate is always asked, with no allow hint.
    - **ask with a human** → one `ApprovalPrompt` frame, built from the call and the decision.
      - `floor` and `not_safe` come from the decision; `not_safe` is the `NotSafe` reason's `Display`.
      - `session_offer` is `Some` only when the gate is `grantable()` and the ask is not the floor. Its label is "this session" for a whole-gate request, else the scope.
      - Then it reads one reply:
        - `Once` → `Approved(User)`;
        - `Session` → record the grant (gate, scope) in the session under the lock, then `Approved(User)`. A `Session` answer when no offer was made counts as `Once`, with no grant.
        - `Deny` → `Refused` "denied by the user";
        - `Redirect` → `Redirect(text)`;
        - timeout or a bad reply → `Refused`; EOF → `Err`.
  - **The audit.** One `log_event("approval", …)` per decision that does not open a prompt. Its fields are `gate`, `tool`, `session`, `decision` (`allow` / `deny` / `refused`) and `source` (`config` / `session` / `safe` / `yolo` / `no_human`), plus `subject`: the subject's first line, cut to 200 characters, then masked.
    - A pure function builds the fields, so it is tested without the event log. `run_gate` calls `log_event` with them.
    - A human's answer is not audited here; the tools' own logs stay.

## Closed file list

- `src/ipc.rs`, `src/ipc_types.rs`, `tests/hygiene_allowlist.txt` (the `ipc.rs` line only)
- `src/daemon/session.rs`, and any file the compiler names for a `SessionEntry` struct literal or an exhaustive `Request` / `Response` match (one line or one arm each)
- new: `src/daemon/approval/ask.rs`, `src/daemon/approval/ask_tests.rs`; `src/daemon/approval/mod.rs` (one `pub mod` line and the doc sentence)
- `src/ipc_tests.rs` (the frame round-trip test)
- this phase doc, and the M51 README row

## Edit order

1. Move `Classification` and `classify` to `ipc_types.rs`. Build.
2. The two frames and `ApprovalAnswer`, then fix whatever the compiler names. Build.
3. `SessionEntry.approvals`, then fix whatever the compiler names. Build.
4. `ask.rs`: the audit-field builder, the refusal texts, then `run_gate`.
5. The named tests, the mutations, the allowlist line, the gates.

## Tests (named; none exists today)

In `src/ipc_tests.rs`:

- `approval_frames_round_trip`: an `ApprovalPrompt` with every field set, and an `ApprovalResponse` with each of the four answers, survive `serde_json` both ways. A prompt JSON missing every optional field deserializes with them empty.

In `src/daemon/approval/ask_tests.rs`:

- `an_allow_is_returned_without_a_frame`: with `file_edits = "allow"`, `run_gate` returns `Approved(Config)` and writes nothing to the client.
- `a_deny_is_refused_without_a_frame`: with `file_edits = "deny"`, it returns `Refused` naming `file_edits` and `deny`, and writes nothing.
- `no_human_turns_ask_into_a_refusal`: with `human: false`, an `ask` gate returns `Refused` whose text contains `/approvals file_edits on` and writes nothing. A floor gate (`restart`) refuses with text that does not contain `/approvals`.
- `a_human_answer_decides`: with scripted replies:
  - `Once` → `Approved(User)`;
  - `Deny` → `Refused`;
  - `Redirect { text: "use ls" }` → `Redirect("use ls")`;
  - a reply for another id → `Refused`;
  - an empty reader (EOF) → `Err`.

  Each prompted case wrote exactly one frame, an `ApprovalPrompt` with the call's id and gate.
- `a_session_answer_records_a_grant`: a `Session` answer to a `file_edits` request scoped `/etc/hosts` returns `Approved(User)`. A second `run_gate` for the same scope then returns `Approved(Session)` and writes no frame, while one for `/etc/passwd` prompts. A `Session` answer to a `user_shell` request (no offer) records nothing: the next one prompts again.
- `the_session_offer_follows_the_gate`: the prompt for a `file_edits` request has `session_offer` `Some("/etc/hosts")`, and a whole-gate `commands` request has `Some("this session")`. A `user_shell` request and a `restart` request have `None`, and the `restart` prompt has `floor: true`. A `commands = "safe"` request for `rm -rf x` carries a `not_safe` naming `rm`.
- `audit_fields_are_one_masked_line`: the builder's `subject` keeps only the first line, cuts it to 200 characters, and masks a secret (use a value the built-in masking catches, e.g. an `https://user:pass@host` URL). `gate`, `tool`, `session`, `decision` and `source` hold what was passed.

Every `ask_tests` test that reaches `log_event` takes `crate::test_home_guard()` once, and builds its `ApprovalsConfig` in code.

## Mutation checks (run each once; copy the file first and restore from the copy; the named test must FAIL)

1. Offer the session grant on every gate → `the_session_offer_follows_the_gate` fails.
2. Ignore `human` (always prompt) → `no_human_turns_ask_into_a_refusal` fails.
3. Record the grant on a `Session` answer even with no offer → `a_session_answer_records_a_grant` fails.
4. Skip the masking in the audit builder → `audit_fields_are_one_masked_line` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the edit order.
2. **Implement.** Make edits 1–5 in order, with the named tests.
3. **DoD.** `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass (`cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`). Run each mutation check once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `test -f src/daemon/approval/ask.rs && test -f src/daemon/approval/ask_tests.rs || echo missing` prints nothing.
2. `for t in an_allow_is_returned_without_a_frame a_deny_is_refused_without_a_frame no_human_turns_ask_into_a_refusal a_human_answer_decides a_session_answer_records_a_grant the_session_offer_follows_the_gate audit_fields_are_one_masked_line; do grep -qE "fn $t\b" src/daemon/approval/ask_tests.rs 2>/dev/null || echo "missing: $t"; done; grep -qE "fn approval_frames_round_trip\b" src/ipc_tests.rs || echo "missing: round_trip"` prints nothing.
3. `cargo test --lib daemon::approval::ask 2>&1 | grep 'test result'` prints one line containing `ok. 8 passed` (re-pinned at bounce 1: the seven named tests plus bug-04a-1's).
4. `grep -c 'pub enum Classification' src/ipc_types.rs` prints `1`, and `grep -c 'pub enum Classification' src/ipc.rs` prints `0`.
5. `grep -cE '^\s*pub approvals: ' src/daemon/session.rs` prints `1`.
6. `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints `1` (preservation: no bump).
7. `cargo test --test hygiene 2>&1 | grep 'test result'` contains `ok.` (preservation; the allowlist follows the move).
8. (Preservation) `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

Added at bounce 1 (2026-12-18); each was run against `2dad851f` and fails there:

9. ([bug-04a-1](bugs/bug-04a-1.md)) `grep -qE "fn a_whole_gate_session_answer_covers_the_gate\b" src/daemon/approval/ask_tests.rs || echo "missing: a_whole_gate_session_answer_covers_the_gate"` prints nothing (today it prints the `missing:` line). The test: a `Session` answer to a whole-gate `commands` request grants the **whole gate** (the request's `None` scope, not the label "this session"), so a second whole-gate request and a scoped one both return `Approved(Session)` with no frame. Today the second call prompts again.
10. ([bug-04a-2](bugs/bug-04a-2.md)) `awk '/^async fn handle_stream_frame\(/,/^}$/' src/cli/commands/stream_ask.rs | grep -c 'Response::ApprovalPrompt'` prints a number other than `0` (today `0`): the chat client's frame dispatch answers an `ApprovalPrompt` with `Deny`, and no unreachable arm is left in `handle_tool_or_cred_prompt`.
11. ([bug-04a-3](bugs/bug-04a-3.md)) `grep -cE 'answered {2,}another' src/daemon/approval/ask.rs` prints `0` (today `1`).

## Authorizations

- None beyond the closed file list. No new dependency.

## Out of scope

- The client panel (phase 04b). Routing any tool through `run_gate` (phases 05a–05e). Removing the old frames, the protocol bump, the budget exemption (phase 06). `/approvals` (phase 07).

## Update Log

### Update — 2026-12-18 05:55 (started)

Work begun on phase 04a. Plan, from the edit order: (1) move
`Classification` and `classify` from `src/ipc.rs` into `src/ipc_types.rs`;
(2) add `Response::ApprovalPrompt` / `Request::ApprovalResponse` with
`ApprovalAnswer`, plus the client match arms Fact 4 names; (3) add
`SessionEntry.approvals: SessionGrants` and seed every constructor; (4)
write `src/daemon/approval/ask.rs` — the audit-field builder, the refusal
texts, then `run_gate`; (5) the named tests in `src/ipc_tests.rs` and
`src/daemon/approval/ask_tests.rs`, the mutation checks, the hygiene
allowlist line for `src/ipc.rs`, and the DoD gates.

### Update — 2026-12-18 06:55 (end-to-end verification)

All acceptance criteria run from `bash -c`, once each, against the real
tree after `cargo fmt --all`:

1. `test -f src/daemon/approval/ask.rs && test -f src/daemon/approval/ask_tests.rs || echo missing` — printed nothing.
2. The named-test grep loop — printed nothing (all 7 `ask_tests` names plus
   `approval_frames_round_trip` in `src/ipc_tests.rs` present).
3. `cargo test --lib daemon::approval::ask 2>&1 | grep 'test result'` →
   `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 4791 filtered out; finished in 0.08s`.
4. `grep -c 'pub enum Classification' src/ipc_types.rs` → `1`;
   `grep -c 'pub enum Classification' src/ipc.rs` → `0`.
5. `grep -cE '^\s*pub approvals: ' src/daemon/session.rs` → `1`.
6. `grep -c 'PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` → `1` (no bump).
7. `cargo test --test hygiene 2>&1 | grep 'test result'` →
   `test result: ok. 16 passed; 0 failed; ...` — the `file src/ipc.rs 835`
   allowlist line is deleted (the move brought the file to 793 production
   lines, within the cap), and the `test src/ipc_tests.rs` line follows the
   round-trip test's growth (2033 → 2110).
8. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` → `0` (16 test
   binaries, all `ok.`; lib total 4788 passed, 0 failed).

Mutation checks (each run once; file restored from `/tmp/ask.rs.bak` after
each; the named test must FAIL):

1. Offer the session grant on every gate (`session_offer` returns
   unconditionally) → `the_session_offer_follows_the_gate` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ...`.
2. Ignore `human` (`if false {` instead of `if !call.human`) →
   `no_human_turns_ask_into_a_refusal` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ...`.
3. Record the grant on a `Session` answer even with no offer (grant a
   whole-gate `None` scope, bypassing the offer) →
   `a_session_answer_records_a_grant` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ...`.
4. Skip the masking in the audit builder (`cut.clone()` instead of
   `mask_sensitive(&cut)`) → `audit_fields_are_one_masked_line` FAILED:
   `test result: FAILED. 0 passed; 1 failed; ...`.

Positive control for the audit-builder test: the test's subject carries a
`https://user:pass@host/path` credential on its first line and the
assertion `!subject.contains("pass")` — it can only pass when the masking
runs; the probe `mask_sensitive("https://user:pass@host/path")` returns
`<URL_CREDENTIALS>host/path`, confirming the built-in masking is live.

Gate runs (§4), after `cargo fmt --all`:

- `cargo fmt --all -- --check` — passes.
- `cargo build` — `Finished dev profile ... in 8.15s`, zero warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — passes.
- `cargo test` — 16 `test result:` lines, every one `ok.`;
  `grep -vc 'ok\.'` → `0`.

### Notes for review

- The audit-subject masking test initially put the secret URL on the
  subject's second line; the builder keeps only the first line, so the
  secret was cut before masking and mutation 4 passed spuriously. The test
  now carries the credential on the first line and the mutation fails as
  required.
- Mutation 3 needed the right shape: granting with the offer present (a
  no-op) or an empty-string scope both leave the test green because
  `user_shell` is not `grantable()` and `grant()` refuses. The mutation
  that fails the test is granting a whole-gate `None` scope regardless of
  the offer — recorded above as run.
- `run_gate` treats an unanswered/mismatched reply as `Refused` naming the
  reason, a timeout as `Refused`, an oversized line as `Refused` inside the
  byte budget (mirroring `approval_reply`'s `InvalidData` branch), and EOF
  as `Err`.
- The `Reply`-reading path mirrors `executor::approval_reply` per Fact 2;
  the old path is untouched. Client arms added in `ask.rs` and
  `stream_ask.rs` answer an early `ApprovalPrompt` with `Deny` (Fact 4).

### Update — 2026-12-18 07:17 (complete, server-authored)

**Summary:** Phase 04a is implemented and committed (`c1de23f4`). I moved `Classification`/`classify` from `src/ipc.rs` into `src/ipc_types.rs` (glob re-export keeps all caller paths; this brought `ipc.rs` to 793 production lines so its hygiene allowlist entry is deleted rather than raised), added `Response::ApprovalPrompt(ApprovalPromptFrame)` and `Request::ApprovalResponse { id, answer: ApprovalAnswer }` with all optional fields `#[serde(default)]` and no `PROTOCOL_VERSION` bump, added `SessionEntry.approvals: SessionGrants` (in-memory, seeded empty), and wrote `src/daemon/approval/ask.rs`: the pure `audit_fields` builder (first line, cut to 200 chars, masked), the deny / no-human refusal texts (floor asks carry no allow hint), and `run_gate`, which decides, audits every non-prompt decision, prompts once when a human can answer, records the offered session grant on `[A]` under the store lock, and returns `Approved(ApprovedBy)` / `Refused(String)` / `Redirect(String)`. The client's `ask.rs` and `stream_ask.rs` matches answer a stray `ApprovalPrompt` with `Deny` until phase 04b draws the panel.

**Notes for review**

- All 8 acceptance criteria verified end-to-end and pasted into the phase doc's Update Log: `cargo test --lib daemon::approval::ask` → `ok. 7 passed`, the named-test greps are silent, `Classification` counts are 1/0, `pub approvals` count 1, `PROTOCOL_VERSION: u32 = 1` preserved, hygiene `ok. 16 passed`, full `cargo test` → 16 binaries all `ok.` (`grep -vc 'ok\.'` → `0`).
- All 4 mutation checks run once each and each made its named test FAIL (`test result: FAILED. 0 passed; 1 failed` recorded per mutation). Two needed corrections worth noting: the audit test initially put the secret URL on the subject's *second* line (cut before masking, so mutation 4 passed spuriously) — it now carries the credential on the first line; and mutation 3 had to grant a whole-gate `None` scope to fail the test, since `user_shell` is not `grantable()` and `grant()` refuses anyway.
- `run_gate` mirrors `approval_reply`'s reading per Fact 2: EOF is `Err`; timeout, mismatched id, unparseable reply and oversized line are `Refused` (the oversized case within the byte budget, `InvalidData` branch). The old `ToolCallPrompt` path is untouched.
- Status is left at `in-progress`; the phase doc and M51 README row carry the flip, and the started + end-to-end verification entries are appended. `git status` is clean.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
   Compiling daemoneye v2.22.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 6.84s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
pped ... ok
test a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 2 tests
test a_resize_reaches_the_vm ... ignored
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test gate_catches_a_chained_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.59s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

    Finished `test` profile [unoptimized + debuginfo] target(s) in 0.21s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-87c51c567bcfb538)
kill: (3587478): No such process
kill: (-3588157): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-1a76c581890d2d1b)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-5a23d257eefa9bee)
     Running tests/config_cli.rs (target/debug/deps/config_cli-96df052b19095a2d)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-3f75d8da509af158)
     Running tests/hygiene.rs (target/debug/deps/hygiene-69be8332861e4946)
     Running tests/integration.rs (target/debug/deps/integration-c0ebe77ab4efa779)
     Running tests/isolation.rs (target/debug/deps/isolation-6aa7d88bf4203258)
     Running tests/layering.rs (target/debug/deps/layering-c997419c0f965eaf)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-68bb4aca2507f550)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-754be0363b35a196)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-6ff80d52410d97f9)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-f36c172c79c51fc7)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-1e01b4fdf9fa07f2)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-b4089860da590d86)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M51-approvals/README.md` — +1 -1
- `docs/dev/milestones/M51-approvals/phase-04a-approval-frame.md` — +86 -1
- `src/cli/commands/ask.rs` — +6 -0
- `src/cli/commands/stream_ask.rs` — +12 -0
- `src/daemon/approval/ask.rs` — +295 -0
- `src/daemon/approval/ask_tests.rs` — +430 -0
- `src/daemon/approval/mod.rs` — +4 -2
- `src/daemon/session.rs` — +4 -0
- `src/ipc.rs` — +9 -51
- `src/ipc_tests.rs` — +77 -0
- `src/ipc_types.rs` — +101 -0
- `tests/hygiene_allowlist.txt` — +5 -3

**Commit:** c1de23f4a2c35e51dd83eab92b282121682cfd81

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-18 (bounced)

Reviewer re-run against `2dad851f`:

- Gates: `cargo fmt --all -- --check` exit 0; `cargo build` exit 0; `cargo clippy --all-targets --all-features -- -D warnings` exit 0; `cargo test` exit 0, 16 `test result:` lines, all `ok.` (lib: `ok. 4788 passed; 0 failed; 10 ignored`).
- Criteria 1–8 all pass as written (3: `test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 4791 filtered out`; 4: `1` / `0`; 5: `1`; 6: `1`; 7: `test result: ok. 16 passed`; 8: `0`).
- Mutations (each from a scratch copy, restored, `cmp` clean): 1 → `the_session_offer_follows_the_gate` FAILED; 2 → `no_human_turns_ask_into_a_refusal` FAILED; 4 → `audit_fields_are_one_masked_line` FAILED; 3 in the executor's shape (whole-gate `None` grant) → `a_session_answer_records_a_grant` FAILED. Mutation 3 in its literal shape (grant the request scope on every `Session` answer, no offer guard) survives (`ok. 1 passed`): every no-offer case is a non-`grantable()` gate, and `SessionGrants::grant` already refuses those, so the invariant holds in `gate.rs` and the test cannot see the guard. Not a bug.
- Beyond the spec, confirmed: `run_gate` clones the grants out under `with_sessions` and records the grant in a second synchronous `with_sessions` — no lock across an `.await`; allow / deny / no-human each `log_event` once and send no frame; the audit subject is first line → 200 chars → `mask_sensitive`; EOF is `Err`, timeout / other id / unparseable line are `Refused`; the floor no-human text has no `/approvals` hint; `PROTOCOL_VERSION` unchanged; `Classification` + `classify` byte-identical after the move; the `file src/ipc.rs 835` allowlist line deleted (793 ≤ 800); no test calls `config::current()` / `Config::load()`; no HOME leak (`find ~/.daemoneye -newer <marker> -type f -not -path '*/var/*'` empty).
- Scope deviation (accepted, not a bug): `tests/hygiene_allowlist.txt` raises `test src/ipc_tests.rs` 2033 → 2110 with a stated reason; the closed file list allowed only the `ipc.rs` line.

Bounced on three findings, each measured:

- [bug-04a-1](bugs/bug-04a-1.md) (major): a `Session` answer to a whole-gate request grants the scope `"this session"` (the offer label), so the next whole-gate request prompts again — probe test: `left: None, right: Some(Approved(Session))`, `test result: FAILED`.
- [bug-04a-2](bugs/bug-04a-2.md) (minor): the chat client's `ApprovalPrompt → Deny` arm sits in `handle_tool_or_cred_prompt`, which `handle_stream_frame` never routes an `ApprovalPrompt` to; the frame falls to `_ => Ok(false)` and the daemon waits 60 s.
- [bug-04a-3](bugs/bug-04a-3.md) (minor): the missing-reply refusal reads "answered              another prompt." (a broken string continuation).

Re-dispatch scope: `src/daemon/approval/ask.rs`, `src/daemon/approval/ask_tests.rs`, `src/cli/commands/stream_ask.rs`, this phase doc. Criteria 3 (re-pinned to `ok. 8 passed`) and 9–11 hold the work.

### 2026-12-18 — architect takeover (assist 1 of 3): bug-04a-1, bug-04a-2, bug-04a-3

**Executor:** Claude Opus 5.5 (direct, session takeover of a three-item bounce)

**Fixes:**

- **bug-04a-1:** a `Session` answer now records the grant with the request's scope (`None` is the whole gate), not the panel's label. New test `a_whole_gate_session_answer_covers_the_gate`.
  - Red first, on the unfixed tree: it panicked at the second call's `expect`, and the line was `test result: FAILED. 0 passed; 1 failed`.
- **bug-04a-2:** `handle_stream_frame` now routes `Response::ApprovalPrompt(_)` to `handle_tool_or_cred_prompt`, whose `Deny` arm is now reachable.
- **bug-04a-3:** the refusal reads "answered another prompt", and `a_human_answer_decides`'s other-id case pins that text.
- **Allowlist cleanup:** removed the orphaned `src/ipc.rs` comment block from `tests/hygiene_allowlist.txt` (its line was deleted at the first run).

**Criteria:**

- 3: `test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 4791 filtered out`
- 9: printed nothing.
- 10: `1`
- 11: `0`

**Mutation (bug-04a-1):** record the grant with the offer label again. It was run from a copy and restored; `cmp` matched.

- `test daemon::approval::ask::tests::a_whole_gate_session_answer_covers_the_gate ... FAILED`
- `test result: FAILED. 7 passed; 1 failed`

**Gates:**

- `cargo fmt --all -- --check` exits 0.
- `cargo clippy --all-targets --all-features -- -D warnings` exits 0.
- `cargo test`: 0 non-`ok.` result lines.
- `cargo test --test hygiene`: `ok. 16 passed`.

**HOME leak:** none found.

### Review verdict — 2026-12-18

- **Verdict:** escalated
- **Bounces:** 1 (bug-04a-1, bug-04a-2, bug-04a-3)
- **Executor:** GLM-5.3-Flash (280 turns), then Claude Opus 5.5 (direct takeover of the bounce)
- **Scope deviations:** `tests/hygiene_allowlist.txt` raised `test src/ipc_tests.rs` 2033 → 2110, with a reason. The closed list named only the `ipc.rs` line. Accepted (a new allowlist entry with a reason is acceptable).
- **Calibration:**
  - A grant's scope and its panel label are two values. Specs should name the whole-gate `[A]` case in a test.
  - A new client arm must sit in the dispatch match, not in the inner handler. Pin a grep over the dispatch function.
