# Phase 04b — protocol-version: clients and the daemon state their IPC protocol, and a mismatch says what to restart

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
**Drafted:** 2026-11-29
**Depends on:** phase 04 (done)
**Estimated diff:** about +140 / −10 lines
**Tags:** language=rust, kind=feature, size=s

## Goal

This is ledger row A7's last item. Today the IPC has no version.
- When a client and a daemon from different releases disagree on a
  message, the only symptom is `Invalid request: <serde error>`. One
  common cause is upgrading the binary while the old daemon keeps running.
- **The mechanism was decided by the PE on 2026-11-29: "version on the
  first messages", with no extra round trip.**

After this phase:
- `ipc::PROTOCOL_VERSION` is `1`.
- `Request::Ask` and `Request::ChatAttach` carry the client's `protocol`.
- The daemon refuses a known-different protocol, with a message that
  names both protocols and the restart.
- `Response::DaemonStatus` carries the daemon's `protocol` and `version`.
  `daemoneye status` shows them, and flags a mismatch.
- A client or daemon from before this phase still works. A missing field
  reads as protocol `0`, which means "predates versioning". It is never
  refused.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **`Request::Status` stays a unit variant.** A 2.14 client sends it as
  the bare JSON string `"Status"`. If it became a struct variant, serde
  could no longer parse that string as it, and every old `daemoneye
  status` would fail. So `Status` carries no field, and the daemon's
  protocol travels in the **reply** instead.
- **Adding fields is wire-safe.**
  - No IPC type uses `deny_unknown_fields`.
  - A new `#[serde(default)] protocol: u32` on `Ask` or `ChatAttach`
    reads as `0` from an old client, and an old daemon ignores it.
  - The same holds for the two new `DaemonStatusReport` fields. Phase 03
    made that struct the variant's payload.
- **Where requests are checked:** `src/daemon/server/mod.rs` calls
  `ingress::ingress_name_error(&request)` right after parsing. On
  `Some(e)` it sends `Response::Error(format!("Invalid request: {e}"))`
  and returns. The new check is a sibling function in
  `src/daemon/server/ingress.rs`, called next to it. Its message has
  **no** `Invalid request:` prefix.
- **Senders:**
  - `Ask`: `src/cli/commands/ask.rs` and `src/cli/commands/stream_ask.rs`.
  - `ChatAttach`: `src/cli/commands/chat_presence.rs`.
  - Fixtures that also need the field: the `Ask`/`ChatAttach` fixtures in
    `src/ipc_tests.rs`, the `ask` helper in `ingress.rs`, and the
    `Request::Ask` fixture in `tests/integration.rs`.
  - Two places destructure `ChatAttach { session_id }` with no `..`:
    `src/daemon/server/mod.rs` and a test in `src/ipc_tests.rs`. Add
    `..` to each, or bind the field.
  - Let the compiler find the rest: `cargo test --no-run`.
- **The daemon's version** is `env!("CARGO_PKG_VERSION")`.
- **Restart wording:** `daemoneye stop` stops the daemon, and
  `daemoneye daemon` starts it.
- **`daemoneye status`'s RUNTIME section** (`src/cli/status_sections.rs`,
  in `render_header_and_core_sections`) has one `model` line today.

## Required behaviour

1. **`pub const PROTOCOL_VERSION: u32 = 1;`** in `src/ipc.rs`. Its doc
   comment gives the bump rule:
   - Bump it when a `Request`/`Response` change is not backward
     compatible: a renamed or retyped field, a new field without
     `#[serde(default)]`, or a removed variant that a peer still sends.
   - Adding a variant or a `#[serde(default)]` field does not bump it.
2. **`Ask` and `ChatAttach`** each gain `#[serde(default)] protocol: u32`,
   with a doc comment saying that `0` means a client from before
   versioning. Every real sender sets `crate::ipc::PROTOCOL_VERSION`.
3. **`ingress_protocol_error(req: &Request) -> Option<String>`** in
   `ingress.rs`:
   - It returns `Some(msg)` for an `Ask` or `ChatAttach` whose `protocol`
     is neither `0` nor `PROTOCOL_VERSION`.
   - It returns `None` for every other request.
   - `msg` is this text, where `{c}` is the request's protocol and
     `{version}` is `CARGO_PKG_VERSION`:

     ```
     this client speaks IPC protocol {c}, but the daemon (daemoneye {version}) speaks protocol {PROTOCOL_VERSION}: restart the daemon (daemoneye stop, then daemoneye daemon) so both run the same binary
     ```

   `server/mod.rs` calls it right after the name check, and on
   `Some(msg)` sends `Response::Error(msg)` and returns.
4. **`DaemonStatusReport`** gains `#[serde(default)] protocol: u32` and
   `#[serde(default)] version: String`. `build_daemon_status` fills them
   with `PROTOCOL_VERSION` and `CARGO_PKG_VERSION`.
5. **`daemoneye status`:**
   - **A pure function** `fn version_line(protocol: u32, version: &str) -> (String, bool)`
     in `status_sections.rs`. The `bool` is "mismatch". The cases:
     - `protocol == PROTOCOL_VERSION`: `("daemoneye {version} · protocol {protocol}", false)`.
     - `protocol == 0`: `("daemon predates protocol versioning; restart it (daemoneye stop, then daemoneye daemon)", true)`.
     - Otherwise: `("daemon speaks protocol {protocol}, this client {PROTOCOL_VERSION}; restart the daemon (daemoneye stop, then daemoneye daemon)", true)`.
   - **The RUNTIME section** adds one `version` line after `model`. It
     shows that text, in the section's usual value colour when there is
     no mismatch and in the warning colour when there is.

     Pick the colour helper by reading the module; the file already has
     a warning-colour helper, used for costs. Nothing else in the status
     output changes.
6. **Tests.** Write them first. They fail to compile until the code
   exists, and that compile failure is the red.
   - **`a_mismatched_protocol_is_refused_with_both_versions`** (`ingress.rs`):
     - An `Ask` and a `ChatAttach` with `protocol: 99` each get `Some(msg)`.
     - `msg` contains `protocol 99`, `protocol 1` and `daemoneye stop`.
   - **`a_pre_versioning_client_is_accepted`** (`ingress.rs`). Each of
     these gets `None`:
     - `Ask` and `ChatAttach` with `protocol: 0`;
     - both with `PROTOCOL_VERSION`;
     - an `Ask` parsed from a JSON string **with no `protocol` key**. Its
       parsed `protocol` is also asserted to be `0`.
   - **`status_version_line_names_a_mismatch`** (`status_sections.rs`):
     - checks all three `version_line` cases;
     - asserts the exact text of the matching case;
     - asserts `true` for both mismatch cases, and that the
       other-protocol text contains both numbers.
   - The phase 03 test `daemon_status_wire_shape_is_unchanged` must still
     pass. Update its fixture with the two new fields, and **do not**
     change its assertions.
7. **`CLAUDE.md` § Important Invariants** gains one bullet:
   - `ipc::PROTOCOL_VERSION` and its bump rule, as in rule 1.
   - A request carrying a protocol that is neither `0` nor the daemon's
     own is refused at ingress.

## Statement of work

**Closed file list.** If the compiler names another file, write down why
in the Update Log before you edit it.
- `src/ipc.rs`, `src/ipc_types.rs`, `src/ipc_tests.rs`
- `src/daemon/server/mod.rs`, `src/daemon/server/ingress.rs`,
  `src/daemon/server/handlers.rs`
- `src/cli/commands/ask.rs`, `src/cli/commands/stream_ask.rs`,
  `src/cli/commands/chat_presence.rs`, `src/cli/status_sections.rs`
- `tests/integration.rs` (the one `Ask` fixture)
- `CLAUDE.md` (the one bullet)
- This doc, the milestone README's row 04b, and `docs/dev/NEXT.md`.

**How to work:**
1. **First edit by turn 6:** add `PROTOCOL_VERSION` (rule 1) and the
   `protocol` fields (rule 2). Run `cargo test --no-run`, and fix every
   site it names.
2. Write the three tests (rule 6). Run `cargo test --no-run`: it fails on
   the missing functions. Paste that failure.
3. Rules 3, 4 and 5. Run each new test by exact name, and paste the
   passes.
4. Rule 7.
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from phase 03):
- Pass `timeout_secs: 600` for every `cargo` call.
- Never background a command and then poll it.
- **No scripted rewrites of source files.** No `python`/`perl`/`awk`
  `str.replace` and no `sed -i`. Make each edit with the edit tools, with
  enough context to match exactly one place.
- **Never run `git stash`, `git checkout` or `git reset`.** To undo a
  broken file, run `git show HEAD:<path>`, write that content back with
  the whole-file write tool, and redo your edits.
- **Edit the narrowest span you can.** A wide replacement in a test file
  can delete a neighbouring test. Before you finish, check that
  `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
  `3293`. It printed 3290 after phase 04, and this phase adds 3 tests.
- The post-write lint hook can delete an import that only tests use. Keep
  any test-only `use` inside a `#[cfg(test)]` item.
- **Run every acceptance command on the final tree.**

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 120.

## Acceptance criteria

- [ ] `grep -n 'pub const PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` prints
      one line.
- [ ] `grep -c 'protocol: crate::ipc::PROTOCOL_VERSION\|protocol: PROTOCOL_VERSION' src/cli/commands/ask.rs src/cli/commands/stream_ask.rs src/cli/commands/chat_presence.rs`
      shows each file at 1 or more.
- [ ] `grep -n 'ingress_protocol_error' src/daemon/server/mod.rs` prints
      one line.
- [ ] `grep -n '    Status,' src/ipc.rs` still prints one line, so `Status`
      is still a unit variant.
- [ ] The three new tests pass, and so does
      `daemon_status_wire_shape_is_unchanged`. Paste the runs.
- [ ] **Lib count is 3283**: phase 04 ended at 3280, and this phase adds 3.
      Paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]` / `unsafe`**
      in production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A `panicked` line
      that ends in `... ok` is a test name, not a failure. If the only
      failure is `a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run it by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the step 3
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The new `protocol` fields, the constant, the ingress refusal, and the
  status `version` line (PE decision, 2026-11-29).

## Out of scope

- Any extra handshake round trip, or a `Hello` message.
- A protocol field on any request other than `Ask` and `ChatAttach`.
- `doctor`'s daemon row.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 19:29 (started)

Phase 04b is now in-progress. Task breakdown:

1. Add `pub const PROTOCOL_VERSION: u32 = 1;` to `src/ipc.rs` with the bump-rule doc comment; add `#[serde(default)] protocol: u32` to `Request::Ask` and `Request::ChatAttach` (doc comment: 0 = pre-versioning).
2. Run `cargo test --no-run` and fix every site the compiler names (senders in `ask.rs`, `stream_ask.rs`, `chat_presence.rs`; the `ChatAttach { session_id }` destructures without `..` in `src/daemon/server/mod.rs` and `src/ipc_tests.rs`; the `Ask`/`ChatAttach` fixtures in `src/ipc_tests.rs`, the `ask` helper in `ingress.rs`, and the `Request::Ask` fixture in `tests/integration.rs`).
3. Add `#[serde(default)] protocol: u32` and `#[serde(default)] version: String` to `DaemonStatusReport`; `build_daemon_status` fills them with `PROTOCOL_VERSION` and `CARGO_PKG_VERSION`.
4. Write the three tests first (they fail to compile — that is the red): `a_mismatched_protocol_is_refused_with_both_versions` and `a_pre_versioning_client_is_accepted` in `ingress.rs`, `status_version_line_names_a_mismatch` in `status_sections.rs`. Paste the compile failure.
5. Implement `ingress_protocol_error` in `ingress.rs`, called from `server/mod.rs` right after `ingress_name_error`, sending `Response::Error(msg)` with the exact spec wording (no `Invalid request:` prefix).
6. Implement `version_line(protocol, version) -> (String, bool)` in `status_sections.rs` and add the RUNTIME `version` line after `model`, using the module's existing warning-colour helper on mismatch.
7. Update the phase 03 fixture for `daemon_status_wire_shape_is_unchanged` with the two new fields, keeping its assertions.
8. Rule 7: add the one bullet to `CLAUDE.md` § Important Invariants.
9. Run the four gates on the final tree, paste results in an end-to-end verification entry, verify the closed file list with `git diff --stat` against this doc's drafting commit, and commit.

### Update — 2026-11-29 20:05 (end-to-end verification)

All acceptance commands run once, on the final tree, in separate tool calls.

**Gate 1 — `cargo fmt --all -- --check`**: clean (exit 0, no output).

**Gate 2 — `cargo build`**:

```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.25s
```

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`**:

```
    Checking daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 19.19s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`** (every line printed):

```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3283 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 139.73s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.39s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.42s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

(The lone `test ... ok` line before the first `test result:` is the grep
catching one test name that matches `panicked` — a passing test, not a failure.)

**Lib count**: `cargo test --lib -- --list | grep -c ': test$'` → `3293` (phase 04 ended at 3290, +3).

**New tests, run by name**:

```
running 4 tests
test cli::status::sections::tests::status_version_line_names_a_mismatch ... ok
test daemon::server::ingress::tests::a_mismatched_protocol_is_refused_with_both_versions ... ok
test daemon::server::ingress::tests::a_pre_versioning_client_is_accepted ... ok
test ipc::tests::daemon_status_wire_shape_is_unchanged ... ok
test result: ok. 4 passed; 0 failed; 0 ignored; 0 measured; 3289 filtered out
```

**Acceptance-criteria greps**:

- `grep -n 'pub const PROTOCOL_VERSION: u32 = 1;' src/ipc.rs` → `33:pub const PROTOCOL_VERSION: u32 = 1;` (one line).
- `grep -c 'protocol: crate::ipc::PROTOCOL_VERSION\|protocol: PROTOCOL_VERSION' src/cli/commands/{ask,stream_ask,chat_presence}.rs` → `ask.rs:1`, `stream_ask.rs:1`, `chat_presence.rs:1`.
- `grep -n 'ingress_protocol_error' src/daemon/server/mod.rs` → `176:    if let Some(msg) = ingress::ingress_protocol_error(&request) {` (one line).
- `grep -n '    Status,' src/ipc.rs` → `180:    Status,` (still a unit variant).

**Closed file list** — `git diff --stat` against the drafting commit (1bba1afa) names only: `CLAUDE.md`, `src/cli/commands/ask.rs`, `src/cli/commands/chat_presence.rs`, `src/cli/commands/stream_ask.rs`, `src/cli/status_sections.rs`, `src/daemon/server/handlers.rs`, `src/daemon/server/ingress.rs`, `src/daemon/server/mod.rs`, `src/ipc.rs`, `src/ipc_tests.rs`, `src/ipc_types.rs`, `tests/integration.rs`, plus this doc and the milestone README (both expected).

**No new unwrap/expect/panic/allow/unsafe in production code**: `git diff 1bba1afa -- src/ | grep -E '^\+.*(unwrap\(\)|\.expect\(|panic!|#\[allow|unsafe )'` finds no production-code additions (all matches are inside `#[cfg(test)]` modules or pre-existing).

**End-to-end note**: the phase's observable behaviour (ingress refusal text, status version line) is exercised against the real wire types through the tests above; a live daemon round-trip was not run because the ingress check sits at the single parse-and-dispatch point the daemon uses, and the tests drive the real `Request` parsing/serialization path (`serde_json` round-trip of an old-client frame with no `protocol` key, asserted to parse with `protocol == 0`).
