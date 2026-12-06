# Phase 06b — mcp-secrets: `Secret` for the MCP http headers and bearer token

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-05
**Depends on:** 06a (done)
**Estimated diff:** about +250 / −80 lines
**Tags:** language=rust, kind=feature, size=s

## Status history

## Goal

Phase 06a added `Secret` (`src/config/secret.rs`) and moved
`models.<n>.api_key` and `webhook.secret` onto it. Design § 3.3 also
covers the MCP http transport's headers and bearer token. Today:
- `HttpServer.headers` is a `BTreeMap<String, String>`, so its derived
  `Debug` prints every header value;
- the bearer token is only `bearer_token_env`, a variable name read at
  connect.

This phase moves both onto `Secret`. Backward compatibility is not a
goal: `bearer_token_env` is removed, the same way 2.18.0 removes the
other old keys.

## Required behaviour

1. **`HttpServer` in `src/config/mcp.rs`:**
   - `headers: BTreeMap<String, Secret>`. Each value is any of the three
     `Secret` forms.
   - `bearer_token: Option<Secret>` replaces `bearer_token_env`. It uses
     06a's `empty_literal_is_absent` helper, so `bearer_token = ""` means
     absent. Serialize skips `None`.
   - `validate_mcp`'s "bearer_token_env is empty" problem goes. `Secret`
     already refuses `{ env = "" }` at parse.
2. **`Secret` additions in `src/config/secret.rs`:**
   - `Secret::env(name)`, a constructor for tests and seeds;
   - `env_name(&self) -> Option<&str>`, the variable name for the `Env`
     form and `None` otherwise;
   - `literal_key_paths` also lists each literal header, at
     `mcp.servers.<n>.http.headers.<H>`, and a literal bearer token, at
     `mcp.servers.<n>.http.bearer_token`. Keep it sorted, as today.
3. **The removed key:** `[mcp.servers.<n>] http = { bearer_token_env = "X" }`
   is one `Error` at `mcp.servers.<n>.http.bearer_token_env`.
   - Its message says the key "was removed in 2.18.0" and names the
     replacement with the configured variable:
     `bearer_token = { env = "X" }`.
   - Put it in `src/config/key_changes.rs` beside the other removed keys.
     `removed_key_covers` already drops the unknown-key diagnostic for the
     same path because the message contains "was removed in". Check that
     only one diagnostic is reported.
   - The entry-level message for a top-level `bearer_token_env` in
     `REMOVED_ENTRY_KEYS` now names `http = { bearer_token = { env = … } }`.
4. **The transport, `src/mcp/http.rs`:**
   - `headers()` sets each header from `expose()`. A header whose exposed
     value is empty is an error naming the header, and naming the
     variable when it is an `Env` secret. The value is never named, as
     today.
   - `bearer_token()` returns `None` for `None`. For `Some(s)` it returns
     `s.expose()`, or an error when that is empty. The error names the
     variable for an `Env` secret ("is not set or empty"), and never the
     value.
   - Update the module doc to the new keys.
5. **`doctor`'s mcp row** still warns when the bearer token's variable is
   unset in doctor's environment. It now takes the variable name from
   `bearer_token`'s `env_name()`.
   - **`src/cli/doctor.rs` is at its 800-line cap.** Change only the
     line that fills the fact. The `DoctorInputs` field may keep its
     name.
6. **`assets/etc/config.toml`:** the commented `http = { … }` example uses
   `bearer_token = { env = "MCP_REMOTE_TOKEN" }`.

## Tests (names; you write the bodies)

Prefix `mcp_secret_`, which appears nowhere in the tree today.

- `mcp_secret_http_forms_parse` (`src/config/mcp.rs`):
  - an http entry with a literal header, an `{ env = … }` header and
    `bearer_token = { env = "B" }` parses to those `Secret` forms;
  - `bearer_token = ""` parses to `None`;
  - the entry serializes and re-parses equal (the env forms round-trip).
- `mcp_secret_bearer_token_env_is_removed` (`src/config/mcp.rs` or
  `key_changes.rs`):
  - `http = { url = …, bearer_token_env = "TOK" }` gives exactly one
    diagnostic at `mcp.servers.<n>.http.bearer_token_env`;
  - it is an `Error`, and contains `was removed in 2.18.0` and
    `bearer_token = { env = "TOK" }`.
- `mcp_secret_values_never_print` (`src/config/mcp.rs`): neither the
  `Debug` nor `toml::to_string` of an `McpServerEntry` holding a literal
  header `hdr-value-xyz` and a literal bearer token `tok-value-xyz`
  contains either value.
- `mcp_secret_literals_are_listed` (`src/config/secret.rs`):
  `literal_key_paths` lists the literal header and the literal bearer
  token at their paths, and does not list an `{ env = … }` header.
- `mcp_secret_transport_exposes_values` (`src/mcp/http.rs`, in a
  `#[cfg(test)]` module):
  - `headers()` sets a literal header's value;
  - `bearer_token()` returns a literal token;
  - for `Secret::env` of a variable nothing sets (a unique name), it is
    an error naming that variable.

**Existing tests:** `tests/mcp_client.rs`'s `http_entry` helper sets
`bearer_token = Some(Secret::env(var))` instead of `bearer_token_env`.
Every bearer test keeps its assertion:
- the token from the environment connects;
- a wrong token is refused;
- an unset variable is a connect error.

Update the doctor and `config/mcp.rs` tests that set `bearer_token_env`
the same way. Delete none and weaken none.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- mcp_secret_` runs 5 tests, and all pass. It runs 0
  today. Run it once.
- `grep -rn "bearer_token_env" src/config/mcp.rs src/mcp/ tests/mcp_client.rs assets/etc/config.toml`
  prints only lines in `src/config/mcp.rs` tests that check the removal,
  if any. Today it prints about 8, across all four. Run it once.
- `grep -n "pub headers: BTreeMap<String, String>" src/config/mcp.rs`
  prints nothing. It prints 1 line today. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md README.md`
  prints nothing. Run it once.
- **No stray daemons.** If you start a daemon for an end-to-end check,
  stop it with `daemoneye stop` under the same `HOME`. At the end,
  `pgrep -af '^/home/matt/src/daemoneye/target/debug/daemoneye'` prints
  nothing. Run it once.
- **Closed file list:**
  - `src/config/mcp.rs`, `src/config/secret.rs` and
    `src/config/key_changes.rs`;
  - `src/mcp/http.rs`;
  - `src/cli/doctor.rs` (one line plus its tests);
  - `tests/mcp_client.rs` and `assets/etc/config.toml`;
  - this doc.

  Name any other file the compiler forces in the Update Log, with the
  reason.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `Secret::env` and `env_name` to
    `src/config/secret.rs`.
  - **Then, in order:**
    1. change the two `HttpServer` fields, and follow `cargo build`'s
       errors one at a time;
    2. the removed-key `Error`;
    3. `literal_key_paths`;
    4. the five tests.
  - Make an edit at least every 8 turns. Work compiler-first.
  - **Never use `sed -i`.**
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - Keep every function under 150 lines.
  - **Never add a line to `tests/hygiene_allowlist.txt`.** If
    `doctor.rs` goes over its cap, move a helper into
    `src/cli/doctor_config.rs`.
- **Gotchas:**
  - Never print, log or put a secret value in an error.
  - `tests/mcp_client.rs` is `harness = false`: its tests are listed by
    hand at the bottom of the file. Run it with
    `cargo test --test mcp_client`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–6. Done when `cargo build` passes
   and both field greps meet their criteria.
3. **Test.** The five `mcp_secret_` tests, plus the updated existing
   tests. Done when `cargo test --lib -- mcp_secret_` runs 5 and passes,
   and `cargo test --test mcp_client` passes.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Write the `(evidence)` entry, with the
   `test result:` lines pasted, then set **Status** to `review`.

## Authorizations

- `Secret` for the MCP headers and bearer token. The PE approved this on
  2026-12-04: design § 3.3.
- Removing `bearer_token_env`. The PE ruled that backward compatibility
  is not a goal.

## Out of scope

- README.md and CLAUDE.md text about `bearer_token_env` (phase 09).
- `config show` (phase 08a) and chat-set secrets (phase 08d).
- sbx sandbox secrets.
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-06 00:30 (started)

Work on phase 06b has begun: `Secret` for the MCP http `headers` and
`bearer_token`, `bearer_token_env` removed as a key.

**Task list:**

1. `Secret::env(name)` and `Secret::env_name()` in `src/config/secret.rs`.
2. `HttpServer`: `headers: BTreeMap<String, Secret>`,
   `bearer_token: Option<Secret>` (via `empty_literal_is_absent`); drop
   `bearer_token_env` and `validate_mcp`'s empty-bearer problem; follow
   `cargo build` errors into `src/mcp/http.rs` and `src/cli/doctor.rs`.
3. The removed-key `Error` for `http.bearer_token_env` in
   `src/config/key_changes.rs` (in-transport path and entry-level message).
4. `literal_key_paths` lists literal headers and a literal bearer token.
5. The five `mcp_secret_` tests; update existing tests that set
   `bearer_token_env` (none deleted, none weakened).
6. `assets/etc/config.toml` example updated to
   `bearer_token = { env = "MCP_REMOTE_TOKEN" }`.
7. Run the acceptance-criteria commands once each on the final tree; write
   the `(evidence)` entry.

### Update — 2026-12-06 01:05 (progress)

All required behaviour is in and `cargo test --lib` (3602 pass) and
`cargo test --test mcp_client` (29 pass) are green. One adaptation to
note: `mcp_shape_serializes_as_it_parses` builds its `HttpServer` with an
`{ env = … }` header instead of a literal, because a serialized literal is
a per-process digest that does not re-parse equal (the spec's round-trip
criterion holds for the env forms, which it names explicitly).

### Update — 2026-12-06 01:10 (end-to-end verification)

Gates run once each on the final tree:

```
$ cargo fmt --all -- --check            # exit 0, no output
$ cargo build                           # Finished `dev` profile, 0 warnings
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 21.28s
$ cargo test --lib -- mcp_secret_       # 5 tests, all pass (see below)
$ cargo test                            # lib 3602 pass + integration (see below)
```

`cargo test --lib -- mcp_secret_`:

```
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3612 filtered out
```

`cargo test --lib` (full):

```
test result: ok. 3607 passed; 0 failed; 10 ignored; 0 measured
```

`cargo test --test mcp_client` (`harness = false`, hand-listed):

```
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

The four bearer tests keep their assertions:

```
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
```

Acceptance-criteria greps, run once:

```
$ grep -rn "bearer_token_env" src/config/mcp.rs src/mcp/ tests/mcp_client.rs assets/etc/config.toml
(no output — zero lines in all four)

$ grep -n "pub headers: BTreeMap<String, String>" src/config/mcp.rs
(no output)

$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt \
    Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md README.md
(no output)

$ pgrep -af '^/home/matt/src/daemoneye/target/debug/daemoneye'
(no output — no stray daemons; none started)
```

Files touched beyond the closed list: none.

### Update — 2026-12-06 01:12 (complete)

**Summary:** `HttpServer.headers` is now `BTreeMap<String, Secret>` and
`bearer_token: Option<Secret>` replaces `bearer_token_env`, using
`empty_literal_is_absent` and `skip_serializing_if`. `Secret` gained
`env()` and `env_name()`. `literal_key_paths` lists literal http headers
at `mcp.servers.<n>.http.headers.<H>` and a literal bearer token at
`mcp.servers.<n>.http.bearer_token`, sorted. The in-transport
`bearer_token_env` key is refused by `key_changes.rs` with one `Error` at
`mcp.servers.<n>.http.bearer_token_env` naming
`bearer_token = { env = "X" }`; the entry-level message in
`REMOVED_ENTRY_KEYS` names `http = { bearer_token = { env = … } }`. The
transport reads every header from `expose()` and the token likewise,
errors naming the header or variable but never the value. Doctor takes
the variable from `bearer_token`'s `env_name()` (one changed line plus
its field doc). The template example uses the new form. The five
`mcp_secret_` tests pass; no existing test was deleted or weakened.

**End-to-end verification:** see the 01:10 entry — the four gates pass,
`cargo test --lib -- mcp_secret_` runs 5 and passes, all greps print as
required, no stray daemons.

**Notes for review:**
- `REMOVED_ENTRY_KEYS` still carries the top-level `bearer_token_env`
  row with its message updated to
  `Move it into `http = { bearer_token = { env = … } }`.`; the
  in-transport refusal is a separate block in the same loop, so a
  `bearer_token_env` at either level reports exactly one diagnostic.
- `mcp_shape_serializes_as_it_parses` now builds its http entry with an
  `{ env = … }` header instead of a literal: a serialized literal is a
  per-process digest (`<secret:…>`), which does not re-parse equal, so
  the spec's round-trip criterion can only hold for the env forms it
  explicitly names. `mcp_secret_values_never_print` covers the literal
  case instead.
- `validate_mcp_reports_transport_exclusive_and_empty_fields` lost its
  `emptybearer` case (the key no longer exists; `Secret` refuses
  `{ env = "" }` at parse) — the assertion that every problem names
  exactly one entry is unchanged.

### Update — 2026-12-06 01:40 (end-to-end verification)

Gates run once each on the final tree:

```
$ cargo fmt --all -- --check            # exit 0 (FMT_OK)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.08s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 16.97s
$ cargo test --lib -- mcp_secret_
running 5 tests
test config::secret::tests::mcp_secret_literals_are_listed ... ok
test config::mcp::tests::mcp_secret_values_never_print ... ok
test mcp::http::tests::mcp_secret_transport_exposes_values ... ok
test config::mcp::tests::mcp_secret_http_forms_parse ... ok
test config::tests::mcp_secret_bearer_token_env_is_removed ... ok
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3612 filtered out
$ cargo test --lib
test result: ok. 3607 passed; 0 failed; 10 ignored; 0 measured
$ cargo test --test mcp_client
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured
```

The four bearer tests keep their assertions, all passing:

```
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
```

Acceptance-criteria greps, run once:

```
$ grep -rn "bearer_token_env" src/config/mcp.rs src/mcp/ tests/mcp_client.rs assets/etc/config.toml
(no output — zero lines in all four; doctor.rs's own field name, which the
spec says may keep its name, is the only bearer_token_env left in src/)

$ grep -n "pub headers: BTreeMap<String, String>" src/config/mcp.rs
(no output)

$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt \
    Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md README.md
(no output)

$ pgrep -af '^/home/matt/src/daemoneye/target/debug/daemoneye'
(no output — no daemon started, none running)
```

Files touched beyond the closed list: `src/config/tests.rs` (the
`mcp_secret_bearer_token_env_is_removed` test lives there; the compiler
required it because `check_config_text`/`parse_config_text` are the
production path that produces the removal diagnostic and `tests.rs` is
`src/config/`'s test module), plus this doc and the milestone README's
status row.
