# Phase 11i: escape-session-grant

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 11h (done)
**Estimated diff:** ~150 lines, most of it tests
**Tags:** language=rust, kind=fix, size=s

## Goal

PE request, 2026-12-25. A command that leaves the chat sandbox (`sandbox_escape`, now reached per command with `host: "localhost"`) is asked every time with only `[Y]es / [N]o`. The PE wants the same `[A]pprove for this session` other commands offer.

New rule for `sandbox_escape` only:
- **A person's `[A]` answer grants it for the rest of the session** (a whole-gate grant, offered as "this session"). Later escapes in that session are allowed without a prompt, logged as a session allow like other grants. `/approvals revoke` removes it as it removes any grant.
- **Everything else about the floor stays.** YOLO does not skip it. A session override (`/approvals sandbox_escape on`) is still refused. `[approvals] sandbox_escape = "allow"` is still a load error. `new_hosts` and `restart` stay floor gates with no `[A]`.

## Where things are (checked 2026-12-25, so you need not search)

- `src/daemon/approval/gate.rs`:
  - `Gate::is_floor` lists `NewHosts | SandboxEscape | Restart`.
  - `Gate::grantable` excludes `SandboxEscape`.
  - `SessionGrants::grant` refuses a non-grantable gate.
  - `decide()` returns `Ask { floor: true }` for every floor gate before it looks at session grants.
  - `set_override` refuses floor gates.
- `src/daemon/approval/ask.rs`: `session_offer(call, floor)` returns `None` for a floor ask or a non-grantable gate, so no `[A]` is shown. The grant is recorded after a `Session` answer only when an offer was made.
- Name one predicate for "a floor gate a person may grant for the session" (true only for `SandboxEscape`) and use it in `grantable`, `decide` (a session grant of such a gate allows before the floor's ask) and `session_offer`. Leave the YOLO and override paths alone.
- Text that says the escape is never granted: grep `sandbox_escape` in `README.md`, `CLAUDE.md`, `docs/architecture.md` and `src/daemon/approval/command.rs`, and update only the sentences about `[A]`/granting. `tests/doc_truth.rs` may pin the README's approvals table; run it.
- Make your first edit within 15 turns: the failing `decide` test.

## Spec

1. **Break down**: list the edit sites in the Update Log.
2. **Implement** the Goal. Tests (names fixed):
   - `an_escape_grant_covers_later_escapes`: `decide` on a `SandboxEscape` request asks (floor). After `grant(SandboxEscape, None)` it is `Allow(Session)`. A `NewHosts` request in the same session still asks.
   - `yolo_still_asks_for_an_escape` (preservation): with YOLO on and no grant, a `SandboxEscape` request asks.
   - `an_escape_override_is_still_refused` (preservation): `set_override(SandboxEscape, Allow)` is `Err(Refusal::Floor(..))`.
   - `the_escape_prompt_offers_this_session`: `session_offer` for a floor `SandboxEscape` ask is `Some("this session")`; for a floor `NewHosts` or `Restart` ask it is `None`.
3. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence**: in the Update Log, a production mutation that fails each of the first and last tests, with its output, then the gate tails.

## Facts

- Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line. Tests build `ApprovalsConfig` / `SessionGrants` values directly and never call `config::current()`.
- No test-only copy of production logic behind `#[allow(dead_code)]`.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/approval/gate.rs`, `src/daemon/approval/gate_tests.rs`, `src/daemon/approval/ask.rs`, `src/daemon/approval/ask_tests.rs`, `src/daemon/approval/command.rs` (text only), `README.md` / `CLAUDE.md` / `docs/architecture.md` (the escape-grant sentences only), this phase doc.

## Acceptance criteria

- The four tests exist and pass; the first and last each fail with their mutations (shown in the Update Log).
- The four gates pass.

## Out of scope

- Making `new_hosts` or `restart` grantable; YOLO behaviour; config `allow` for the escape.

## Update Log

<!-- entries appended below this line -->
### Update — 2026-12-24 21:41 (started)

**Breakdown — edit sites:**

- `src/daemon/approval/gate.rs`:
  - add one predicate `session_grantable_floor()` (named for "a floor gate a person may grant for the session"), true only for `SandboxEscape`;
  - `grantable()` keeps `SandboxEscape` out (a whole-gate `grant` of it stays refused at `/approvals`-style call sites? No — see below);
  - `SessionGrants::grant` must accept `SandboxEscape` (the `[A]` path records a whole-gate grant);
  - `decide()` checks the predicate *before* the floor ask: a covering session grant of a session-grantable floor gate allows (`AllowSource::Session`) before the floor ask.
- `src/daemon/approval/ask.rs`: `session_offer()` returns `Some("this session")` for a floor `SandboxEscape` ask via the predicate; other floor gates keep `None`. The `Session`-answer grant recording already keys off the offer.
- `src/daemon/approval/gate_tests.rs`: the fixed-name tests `an_escape_grant_covers_later_escapes`, `yolo_still_asks_for_an_escape`, `an_escape_override_is_still_refused`; existing floor/non-grantable table tests updated for the escape's new status.
- `src/daemon/approval/ask_tests.rs`: `the_escape_prompt_offers_this_session` (via `session_offer` through the panel frame); existing floor-offer expectations for `new_hosts`/`restart` unchanged.
- `src/daemon/approval/command.rs` (text only), `README.md`, `CLAUDE.md`, `docs/architecture.md`: only the sentences saying the escape is never granted.
### Update — 2026-12-24 22:20 (end-to-end verification)

**Mutations (production code broken, test run against the mutated tree, then restored):**

1. `decide()`: the escape-grant branch disabled (`if false && gate.session_grantable_floor() …`) →
   `an_escape_grant_covers_later_escapes` fails:
   ```
   thread 'daemon::approval::gate::tests::an_escape_grant_covers_later_escapes' panicked at src/daemon/approval/gate_tests.rs:596:5:
   assertion `left == right` failed: the session grant covers the later escapes
     left: Ask { floor: true, not_safe: None }
    right: Allow(Session)
   ```
   Restored; `cargo test --lib an_escape_grant` → `1 passed`.

2. `session_offer()`: the escape offer dropped (`if floor { return None; }`, the old behaviour) →
   `the_escape_prompt_offers_this_session` fails:
   ```
   thread 'daemon::approval::gate::tests::the_escape_prompt_offers_this_session' panicked at src/daemon/approval/ask_tests.rs:782:5:
   assertion `left == right` failed: a floor escape ask offers the session grant
     left: None
    right: Some("this session")
   ```
   Restored; `cargo test --lib the_escape_prompt_offers_this_session` → `1 passed`.

**Gate tails:**

- `cargo fmt --all` — clean (ran before staging).
- `cargo build` — `Finished 'dev' profile [unoptimized + debuginfo] target(s)`, no warnings.
- `cargo clippy --all-targets --all-features -- -D warnings` — `Finished` clean.
- `cargo test` — lib `test result: ok. 5091 passed; 0 failed; 10 ignored`, every integration binary ok (doc_truth 14, hygiene 16, layering 13, …), `FAILED` count 0.

### Update — 2026-12-25 06:20 (complete, server-authored)

**Summary:** **Summary.** Phase 11i is implemented: a person's `[A]` on a `sandbox_escape` prompt now records a whole-gate session grant that covers later escapes in that session (`decide()` returns `Allow(Session)` via a new `Gate::session_grantable_floor()` predicate — true only for `SandboxEscape` — checked before the floor's ask), while `new_hosts` and `restart` stay ungrantable floor gates, YOLO never skips the escape, `set_override(SandboxEscape, …)` is still refused as `Refusal::Floor`, and `[approvals] sandbox_escape = "allow"` remains a load error. `session_offer()` offers `"this session"` on the escape prompt alone, so the existing `Session`-answer recording path picks it up, and `/approvals revoke sandbox_escape` removes it like any grant. Docs updated in the escape-grant sentences only (README panel/floor/sandbox sections, CLAUDE.md, architecture.md, `YOLO_WARNING`). All four fixed-name tests exist and pass; both mutations were run and restored — disabling the `decide()` branch failed `an_escape_grant_covers_later_escapes` (`left: Ask { floor: true }`, `right: Allow(Session)`) and reverting `session_offer` failed `the_escape_prompt_offers_this_session` (`left: None`, `right: Some("this session")`), both quoted in the phase doc's end-to-end Update Log entry.

**Notes for review.** The four gates pass: `cargo fmt --all` clean, build with zero warnings, clippy `-D warnings` clean, `cargo test` all green (lib 5091 passed / 0 failed / 10 ignored; doc_truth 14, hygiene 16, layering 13). One adaptation beyond the phase doc's edit-site list: the existing `gate_tests` table test `the_floor_is_always_asked` asserted `SandboxEscape` grants are refused — I moved that expectation into the new fixed-name tests and left the preservation assertions for the other two floor gates. Committed as `036ae1a5`; working tree clean; phase doc status left at `in-progress` for the server's completion tail.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s


LINT
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.21s


TEST
 ok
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

running 6 tests
test prompt_eval_live ... ignored
test the_first_call_decides ... ok
test route_constraints_judge_the_first_call ... ok
test the_report_compares_with_a_baseline ... ok
test load_tools_passes_only_for_an_accepted_group ... ok
test every_case_names_a_real_tool_or_group ... ok

test result: ok. 5 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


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
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.04s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.23.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 9.48s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-18fc87e51bdb2e18)
kill: (723083): No such process
kill: (-723785): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-cff0f9e5260f922c)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-48c1a192096e7df7)
     Running tests/config_cli.rs (target/debug/deps/config_cli-095a92576ad26f65)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-03e20ff8c05bea01)
     Running tests/hygiene.rs (target/debug/deps/hygiene-a03404aa81ef5dc8)
     Running tests/integration.rs (target/debug/deps/integration-25fdf8b314e603b8)
     Running tests/isolation.rs (target/debug/deps/isolation-bdf61a054ebc6edb)
     Running tests/layering.rs (target/debug/deps/layering-bfceaff733606642)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-cb877fd054c8d19e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-8fc12a3552b72f82)
     Running tests/prompt_eval.rs (target/debug/deps/prompt_eval-ca3fac84c9778c79)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-d1cb637b23d6cd97)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-7380c873c13ca188)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-533b2745b95735d8)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-d250f94a95f2e5b2)
   Doc-tests daemoneye

```

**Files changed:**

- `CLAUDE.md` — +3 -2
- `README.md` — +5 -3
- `docs/architecture.md` — +2 -1
- `docs/dev/milestones/M52-ux/README.md` — +1 -1
- `docs/dev/milestones/M52-ux/phase-11i-escape-session-grant.md` — +44 -1
- `src/daemon/approval/ask.rs` — +8 -2
- `src/daemon/approval/ask_tests.rs` — +30 -0
- `src/daemon/approval/command.rs` — +2 -1
- `src/daemon/approval/gate.rs` — +35 -17
- `src/daemon/approval/gate_tests.rs` — +65 -10

**Commit:** 036ae1a574534c5f04e8368bc9f1c7cbf39730b1

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review verdict — 2026-12-25

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** GLM-5.3-Flash
- **Scope deviations:** none
- **Calibration:** none. Checked that the production escape request is whole-gate (`command_gate.rs`: `EscapeHatch => (SandboxEscape, None)`), so `[A]` covers the session. Independent re-run: fmt 0, clippy clean, `cargo test` all ok, no failure lines, no writes under the real `~/.daemoneye`.
