# Phase 04b1 — mcp-transports: an MCP server's transport becomes one typed table

**Milestone:** M46 — Configuration management
**Status:** in-progress
**Drafted:** 2026-12-05
**Depends on:** 04a2 (done)
**Estimated diff:** about +300 / −250 lines
**Tags:** language=rust, kind=refactor, size=m

## Status history

## Goal

An MCP server entry (`[mcp.servers.<name>]`, `McpServerEntry` in
`src/config/mcp.rs`) holds today:
- a `transport = "stdio" | "http"` string;
- five stdio-only keys: `command`, `args`, `env`, `env_passthrough`, `cwd`;
- three http-only keys: `url`, `headers`, `bearer_token_env`.

`McpServerEntry::problems` then warns, key by key, when a stdio entry sets
an http key or the reverse. Design § 3.1 ("An MCP server becomes
`stdio = { command = …, args = … }` or `http = { url = …, headers = … }`")
makes the transport one value the type checks:

```toml
[mcp.servers.rexymcp]
stdio = { command = "rexymcp", args = ["serve"], env = { CLAUDE_PROJECT_DIR = "/w" }, env_passthrough = ["MCP_TOKEN"], cwd = "/w" }
roots = ["/w"]
timeout = "30m"

[mcp.servers.remote]
http = { url = "https://mcp.example.com/mcp", headers = { X_Api_Version = "2" }, bearer_token_env = "MCP_REMOTE_TOKEN" }
```

Exactly one transport, and only that transport's keys, become load-time
facts, not warnings. `roots`, `enabled`, `always_load`, `auto_approve` and
`timeout` stay on the entry, for both transports.

## Required behaviour

1. **Types** in `src/config/mcp.rs`:
   - `StdioServer { command: String, args, env, env_passthrough, cwd }` and
     `HttpServer { url: String, headers, bearer_token_env }`. Both set
     `deny_unknown_fields`. `command` and `url` are **required**; the rest
     keep today's types and defaults.
   - A data enum `McpServerTransport { Stdio(StdioServer), Http(HttpServer) }`.
     `McpServerEntry` replaces the transport and the eight transport keys
     with `pub transport: McpServerTransport`.
   - The existing Copy enum `McpTransport { Stdio, Http }` stays, as the
     kind the status code reports (`McpServerStatus`, `daemoneye mcp list`,
     doctor). Add `McpServerTransport::kind() -> McpTransport`. The
     `mcp list` output and `McpServerInfo.transport` strings are unchanged.
   - **Serde.** In TOML the entry has `stdio = { … }` or `http = { … }`,
     never both and never neither. Gotcha: `#[serde(flatten)]` cannot be
     combined with `deny_unknown_fields`. Use the same pattern as
     `SecretSource` in `src/config/sandbox.rs`: a TOML-facing struct
     `McpServerToml` (with `deny_unknown_fields`, the fields `stdio:
     Option<StdioServer>`, `http: Option<HttpServer>`, `roots`, `enabled`,
     `always_load`, `auto_approve` and `timeout`), and `McpServerEntry`
     declared `#[serde(try_from = "McpServerToml", into = "McpServerToml")]`.
   - **Serialize must round-trip** (bug-04a2-1 was this exact mistake): the
     serialize side writes `stdio` or `http` and skips the unset one, and
     the output parses back to an equal entry.
   - **Load errors.** Each gives a load `Error` whose path starts with
     `mcp.servers.<name>`:
     - neither `stdio` nor `http`;
     - both;
     - a stdio table without `command`, or an http table without `url`;
     - an http key inside `stdio = { … }` (for example `url`), or a stdio
       key inside `http = { … }`.

     Check what serde/toml report for each. If the neither/both message
     is unclear, word it like `SecretSource`'s: "declare exactly one of
     `stdio` or `http`".
2. **`problems()` keeps every rule except the cross-transport ones.** It
   keeps:
   - the name rule;
   - an empty or blank stdio `command` ("stdio transport needs a
     command");
   - the http `url` scheme check;
   - the timeout range;
   - an absolute `cwd`, and absolute `roots`;
   - a non-empty `bearer_token_env`, and non-empty `env_passthrough` names.

   The eight "must not set" messages and the http "needs a url" message
   (`url` is now required) are deleted. Every other message is unchanged.
3. **Consumers match on the transport.** The compiler names them:
   - `src/mcp/mod.rs` `connect_unbounded`;
   - `src/mcp/stdio.rs` and `src/mcp/http.rs`, which may take
     `&StdioServer` / `&HttpServer` instead of the entry;
   - `src/mcp/supervisor.rs`, which reports `entry.transport.kind()`;
   - `src/cli/doctor.rs`'s mcp row: command on PATH, and
     `bearer_token_env` unset;
   - `src/daemon/server/mcp.rs`;
   - the test fixtures, including `tests/mcp_client.rs`.

   **What a server is started with, or connected to, stays the same:**
   - the same command, args, cleared environment, `env_passthrough`,
     `env` and `cwd`;
   - the same url, headers and bearer token;
   - a value is never put in an error or a log.
4. **The old keys are refused.**
   - `transport`, `command`, `args`, `env`, `env_passthrough`, `cwd`,
     `url`, `headers` and `bearer_token_env` directly in an entry each
     give exactly one `Error`, at `mcp.servers.<name>.<key>`. Its message
     contains `was removed in 2.18.0` and names the new form: ``stdio = {
     … }`` for the stdio keys, ``http = { … }`` for the http keys, and
     both for `transport`.
   - They go in `src/config/key_changes.rs`, in the per-server loop that
     already handles `timeout_secs`. `into_config` makes them a
     `RemovedKeysError`. As in 04a2, `removed_key_covers` must keep the
     unknown-field diagnostic from appearing a second time.
5. **Docs, seeds and fixtures:**
   - the commented `[mcp.servers.*]` examples in `assets/etc/config.toml`;
   - the `[mcp.servers.<name>]` rows in
     `assets/memory/knowledge/config-reference.md`. The nine old rows
     become two, `mcp.servers.<name>.stdio` and `mcp.servers.<name>.http`
     (type `table`, each listing its keys and what each does, as the
     `sandbox.profile.<name>.cloud` row does);
   - the README's `[mcp.servers.<name>]` section: the example and the key
     table.

   **`tests/doc_truth.rs`: exactly two edits, nothing else.** It reads the
   MCP entry's fields from the struct named in `config_sections`.
   - In `config_sections`, `"McpServerEntry"` becomes `"McpServerToml"`.
   - In the `config_sections(transport)` assertion, the field
     `"transport"` becomes `"stdio"`, and its message says `stdio`.

   Do not edit `CLAUDE.md`, `docs/architecture.md` or `CHANGELOG.md`.

## Tests (names; you write the bodies)

In `src/config/mcp.rs`'s tests, each through `check_config_text` unless it
says otherwise:

- `mcp_shape_stdio_and_http_parse`: one entry of each transport parses to
  its variant. Every key is intact, and `roots` and `timeout` sit on the
  entry.
- `mcp_shape_needs_exactly_one_transport`: an entry with neither, one
  with both, a stdio table without `command` and an http table without
  `url` each give an `Error` whose path starts with `mcp.servers.x`.
- `mcp_shape_foreign_key_in_a_transport_is_an_error`:
  `stdio = { command = "a", url = "https://b" }` and
  `http = { url = "https://b", command = "a" }` each give an `Error`.
- `mcp_shape_old_keys_are_refused`:
  - each of the nine old keys, written directly in the entry beside a
    valid `stdio` or `http` table, gives exactly one `Error` in total;
  - the Error is at `mcp.servers.x.<key>`, and its message contains
    `2.18.0` and `stdio = {` or `http = {`;
  - `into_config` returns an error that downcasts to `RemovedKeysError`.
- `mcp_shape_serializes_as_it_parses`: through `toml::to_string` and
  back, each transport is equal to the original. The text has `stdio` or
  `http` and no `transport =` key.

**Existing tests:**
- Fixtures move to the new shape.
- `validate_mcp_reports_transport_exclusive_and_empty_fields` keeps its
  empty-field cases and drops the cross-transport ones, which
  `mcp_shape_foreign_key_in_a_transport_is_an_error` now covers.
- Any other test whose subject is now unrepresentable is replaced, not
  deleted. Name each one in an Update Log entry headed `(replaced tests)`,
  with the test that now covers it.
- No other test is deleted or weakened.

## Acceptance criteria

- **The four gates pass:**
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste the `test result:` lines into an `(evidence)` entry, never
  per-test `… ok` lines.
- `cargo test --lib -- mcp_shape_` runs 5 tests, and all pass. It runs 0
  today. Run it once.
- `grep -c "must not set" src/config/mcp.rs` prints `0`. It prints 8
  today. Run it once.
- `grep -nE '^# *(transport|url|bearer_token_env) *=|^# *command *= *"rexymcp"' assets/etc/config.toml`
  prints nothing. It prints 5 lines today; the notification `command =`
  line does not match. Run it once.
- `grep -cE '^\| `mcp\.servers\.<name>\.(transport|command|args|env|env_passthrough|cwd|url|headers|bearer_token_env)`' assets/memory/knowledge/config-reference.md`
  prints `0`. It prints 9 today. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md`
  prints nothing. Run it once.
- `git diff -- tests/doc_truth.rs | grep -c '^[-+] '` prints `4` or
  less: the two edits above. Run it once.
- **Closed file list:**
  - `src/config/mcp.rs` and `key_changes.rs`;
  - `src/mcp/mod.rs`, `stdio.rs`, `http.rs`, `supervisor.rs` and
    `catalog.rs`;
  - `src/cli/doctor.rs` and `src/daemon/server/mcp.rs`;
  - the other test files that build an entry (the compiler names them),
    and `tests/mcp_client.rs`;
  - `tests/doc_truth.rs`, the two edits only;
  - `assets/etc/config.toml`,
    `assets/memory/knowledge/config-reference.md` and `README.md`;
  - this doc.

  Name any other file in the Update Log.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - **First edit by turn 3:** add `StdioServer`, `HttpServer` and
    `McpServerTransport` to `src/config/mcp.rs`.
  - **Then:** swap the fields, run `cargo build`, and fix each line it
    names. After that come the old-key rows, the tests, the fixtures and
    the docs.
  - Make an edit at least every 8 turns. Work compiler-first. Do not
    survey callers or search git history.
  - **Never use `sed -i`.**
  - Gate test-only imports with `#[cfg(test)]`; the post-write lint hook
    strips them otherwise.
  - `tests/mcp_client.rs` is `harness = false` and re-execs itself as
    its fixture server. Change only the entries it builds.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–4 and the tests. Done when
   `cargo build` passes and `cargo test --lib -- mcp_shape_` runs 5 tests,
   all passing.
3. **Docs and fixtures.** Required behaviour 5. Done when
   `cargo test --lib`, `cargo test --test doc_truth` and
   `cargo test --test mcp_client` pass.
4. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
5. **Capture the evidence.** Write the `(replaced tests)` and
   `(evidence)` entries, then set **Status** to `review`.

## Authorizations

- Replacing `transport` and the eight transport keys with `stdio = { … }`
  / `http = { … }`, and refusing the old keys. The PE approved this on
  2026-12-04: design § 3.1 and README decision 3.
- The two `tests/doc_truth.rs` edits named in Required behaviour 5.

## Out of scope

- Model providers (phase 04b2).
- Phase 06's `Secret` type for the http headers and bearer token.
- `CLAUDE.md`, `docs/architecture.md` and `CHANGELOG.md` (the milestone
  close).
- New dependencies.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-05 18:35 (started)

Work has begun: phase status flipped to `in-progress`.

Task list (Spec items 1–5):

1. **Break down.** This entry.
2. **Implement.**
   2.1 Add `StdioServer`, `HttpServer` and `McpServerTransport` (with `kind()`)
       to `src/config/mcp.rs`; make `McpServerEntry` the `try_from`/`into`
       `McpServerToml` shape (round-tripping serialize, like `SecretSource`).
   2.2 Rewrite `problems()`: drop the eight cross-transport "must not set"
       rules and the http "needs a url" rule; keep every other rule.
   2.3 Add the nine old-key refusal rows to `src/config/key_changes.rs` in the
       per-server loop; check `removed_key_covers` still suppresses the
       unknown-field copy.
   2.4 Update consumers so they compile: `src/mcp/mod.rs` (`connect_unbounded`),
       `src/mcp/stdio.rs`, `src/mcp/http.rs` (take `&StdioServer` /
       `&HttpServer`), `src/mcp/supervisor.rs` (`entry.transport.kind()`),
       `src/cli/doctor.rs`, `src/daemon/server/mcp.rs`, and the test fixtures
       (including `tests/mcp_client.rs`).
   2.5 Write the five `mcp_shape_*` tests; move existing fixtures/tests to the
       new shape; keep `validate_mcp_reports_transport_exclusive_and_empty_fields`'
       empty-field cases; name every replaced test in a `(replaced tests)` entry.
3. **Docs and fixtures.** `assets/etc/config.toml`, the config-reference rows,
   the README section, and the two `tests/doc_truth.rs` edits only.
4. **Meet the acceptance criteria.** Run each pinned command once on the final
   tree; run the four gates.
5. **Capture the evidence.** Write the `(replaced tests)` and `(evidence)`
   entries.

### Update — 2026-12-05 19:55 (replaced tests)

Existing tests moved to the new shape, and the tests whose subject is now a
load error rather than a warning. Every case below is still covered by the
test named after the arrow:

- `src/config/mcp.rs::tests::mcp_config_parses_stdio_and_http_servers` — the
  fixture entries moved to `stdio = { … }` / `http = { … }`; the
  `transport == McpTransport::*` assertions became `kind()` assertions.
- `src/config/mcp.rs::tests::validate_mcp_reports_bad_entries` — the
  `nocmd` stdio case (a stdio table without `command`) is now a load error;
  moved to `mcp_shape_needs_exactly_one_transport`. The other eight cases
  remain.
- `src/config/mcp.rs::tests::validate_mcp_reports_transport_exclusive_and_empty_fields`
  — kept its empty-field cases (`bearer_token_env = " "`, `env_passthrough =
  [""]`); the cross-transport cases moved to
  `mcp_shape_foreign_key_in_a_transport_is_an_error`, as the phase doc states.
- `src/config/handle.rs::tests::reload_reports_added_removed_and_changed_mcp_servers`
  — fixtures moved to the new shape; the changed-field path is now
  `mcp.servers.b.stdio.args`.
- `src/config/load.rs::renamed_key_tests::{every_renamed_key_is_refused, renamed_key_in_a_name_map_entry}`
  — the fixture entry moved to `stdio = { command = "x" }` beside
  `timeout_secs`, so the one remaining refused key is the renamed one.
- `src/config/unknown_key.rs::tests::every_config_table_refuses_an_unknown_key`
  — the sweep fixture's `[mcp.servers.s]` moved to the new shape.
- `src/daemon/server/mcp.rs::tests::mcp_list_reports_disabled_and_invalid_servers`
  — the `off`/`nourl` entries moved to the new shape; the invalid detail
  assertion now pins the scheme message (url is required at load, so the
  "needs a url" message no longer exists).
- `src/mcp/stdio.rs`, `src/mcp/http.rs`, `src/mcp/mod.rs`,
  `src/mcp/supervisor.rs` tests that built entries — moved to
  `StdioServer`/`HttpServer` fields or `transport.kind()`.
- `tests/mcp_client.rs` — every entry builder (`entry`, `http_entry`,
  `entry_with_mark`, the inline `toml::from_str` fixtures) moved to
  `stdio = { … }` / `http = { … }`; no test was deleted.

### Update — 2026-12-05 19:58 (evidence)

All four gates on the final tree (capture mechanically from `/tmp/gates.txt`
of this run; each command ran once):

```
$ cargo fmt --all -- --check
fmt: ok

$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 13.03s

$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.20s

$ cargo test
test result: ok. 3573 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 147.12s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.73s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.18s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.50s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.87s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.12s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s (x2)
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.99s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The phase's pinned commands, each run once on the final tree (captured from
`/tmp/acceptance.txt`):

```
$ cargo test --lib -- mcp_shape_
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 3578 filtered out; finished in 0.00s

$ grep -c "must not set" src/config/mcp.rs
0

$ grep -nE '^# *(transport|url|bearer_token_env) *=|^# *command *= *"rexymcp"' assets/etc/config.toml
(no output)

$ grep -cE '^\| `mcp\.servers\.<name>\.(transport|command|args|env|env_passthrough|cwd|url|headers|bearer_token_env)`' assets/memory/knowledge/config-reference.md
0

$ git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt Cargo.toml docs/architecture.md CLAUDE.md CHANGELOG.md
(no output)

$ git diff -- tests/doc_truth.rs | grep -c '^[-+] '
4
```

Positive control: the `mcp_shape_` count went from 0 to 5 and the
`must not set` grep from 8 to 0 in this session — both would have read
differently had the phase not landed.
