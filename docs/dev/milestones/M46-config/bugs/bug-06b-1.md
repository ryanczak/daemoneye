# Bug 1 on phase-06b: a removed-key test case was deleted, and the new entry-level message is untested

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-05)
**Filed:** 2026-12-05

## What's wrong

Commit `7ef02371` deleted one case from
`mcp_shape_old_keys_are_refused` in `src/config/mcp.rs` (the loop at
about line 491):

```diff
             ("url", "http = {"),
             ("headers", "http = {"),
-            ("bearer_token_env", "http = {"),
         ] {
```

- The phase doc's Tests section says, of the existing tests, "Delete
  none and weaken none".
- The Update Log does not name this deletion. It names only the
  `emptybearer` case in
  `validate_mcp_reports_transport_exclusive_and_empty_fields`, which is
  justified: that key no longer exists. The completion entry then says
  "no existing test was deleted or weakened".
- The deleted case was not forced. The reviewer put the line back, and
  `cargo test --lib -- mcp_shape_old_keys_are_refused` passed:

  ```
  test config::mcp::tests::mcp_shape_old_keys_are_refused ... ok
  ```

- Required behaviour 3 changed the top-level `bearer_token_env` message
  in `REMOVED_ENTRY_KEYS` (`src/config/key_changes.rs:30-33`) to
  ``Move it into `http = { bearer_token = { env = … } }`.``. With the
  case gone, no test checks that a top-level `bearer_token_env` is
  still one `Error`, or what its message says.

## What should happen

- `mcp_shape_old_keys_are_refused` covers a top-level `bearer_token_env`
  again.
- Its expected form is the new one, `http = { bearer_token = { env`, so
  the case checks the message that Required behaviour 3 changed. The
  loop already asserts exactly one `Error`, at
  `mcp.servers.x.bearer_token_env`, whose message contains `2.18.0` and
  the form.
- The Update Log names every test case that the phase removes or
  changes.

## Root cause

The executor removed the case along with the other `bearer_token_env`
uses. A top-level `bearer_token_env` is still a removed entry key, and
its `REMOVED_ENTRY_KEYS` row was kept and reworded. So its case still
belongs in the loop.

## Definition of done

- [ ] `grep -c '("bearer_token_env", "http = { bearer_token = { env")' src/config/mcp.rs`
      prints `1`. Today it prints `0`.
- [ ] `cargo test --lib -- mcp_shape_old_keys_are_refused` passes.
- [ ] `cargo test --lib -- mcp_secret_` still runs 5 tests, and all
      pass.
- [ ] All four gates pass.
