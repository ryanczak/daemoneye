# Phase 11i: escape-session-grant

**Milestone:** M52 — UX and quality of life
**Status:** todo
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
