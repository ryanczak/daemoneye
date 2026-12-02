# Bug 1 on phase-04b: the `detail` masking can be deleted with no red test, and `McpServerEntry::default()` disagrees with the config defaults

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-02)
**Filed:** 2026-12-02

## What's wrong

The production code is right. Every gate passes, and the review reproduced
every `test result:` line in the evidence. The defects are in the tests
and in one derive.

### 1. Deleting the Fact 3 masking leaves every test green

Fact 3 says every `detail` string goes through `crate::ai::mask_sensitive`.
`server_info` does this at `src/daemon/server/mcp.rs:48`:

```rust
        detail: crate::ai::mask_sensitive(&detail),
```

Both IPC paths reach it: `handle_mcp_list` → `servers_info`
(`mcp.rs:54`), and `build_daemon_status` → `servers_info`
(`src/daemon/server/handlers.rs:335`).

The review replaced that line with `detail,` and ran
`cargo test --lib mcp`. No `daemon::server::mcp` test failed:
`server_info_maps_every_state` and
`mcp_list_reports_disabled_and_invalid_servers` both stayed green,
because no fixture's `detail` holds anything `mask_sensitive` redacts.

The masking does work in production. A review probe gave
`server_info` a `Restarting` state whose `last_error` was
`connect failed: token=abc123SECRETxyz`, and it returned
`attempt 1: connect failed: <REDACTED>`. Nothing pins this, so a later
edit can drop it silently. STANDARDS §3.3 says: "break the production
line and the test must fail."

The spec contributed to this. Required behaviour did not name a masking
test, though Fact 3 made masking part of the contract.

### 2. `McpServerEntry` derives `Default`, which contradicts its serde defaults

The derive was added at `src/config/mcp.rs:29`. That file is outside the
closed file list, and the Update Log named it only in the completion
notes, not before the edit. With the derive, `McpServerEntry::default()`
has `enabled: false, timeout_secs: 0`. An entry deserialized from
`transport = "stdio"` alone has `enabled: true, timeout_secs: 120`
(`mcp_default_true`, `mcp_default_timeout_secs`). The review probe printed
`serde_enabled=true serde_timeout=120 default_enabled=false default_timeout=0`.

Consequences:

- Test 2's `nourl` entry (`src/daemon/server/mcp.rs:187-192`) is built
  with `..Default::default()`, so it is **disabled** as well as missing
  its url. The spec asked for "one http entry with no url", meaning a
  normal, enabled entry. The test passes only because the supervisor
  checks `Invalid` before `Disabled` (`src/mcp/supervisor.rs:137` vs
  `:142`). It does not cover an enabled invalid entry.
- Any later `McpServerEntry { …, ..Default::default() }` would silently
  build a disabled server with a zero timeout.

## What should happen

- Fact 3's masking is pinned. Removing `mask_sensitive` from the `detail`
  conversion must turn a `daemon::server::mcp` test red.
- `McpServerEntry::default()`, if it exists at all, agrees with what serde
  produces for an entry that sets only `transport`, at least for `enabled`
  and `timeout_secs`. Test 2's http-with-no-url entry is enabled, as the
  spec describes.

## Root cause

1. Every test fixture's `detail` is plain text that `mask_sensitive`
   passes through unchanged, so the masking call has no observable effect
   in any test.
2. `#[derive(Default)]` uses each field type's own default (`bool` →
   `false`, `u64` → `0`). It ignores the `#[serde(default = …)]`
   functions at `src/config/mcp.rs:51-58`.

## Definition of done

- [ ] With `detail: crate::ai::mask_sensitive(&detail),` at
      `src/daemon/server/mcp.rs` replaced by `detail,`,
      `cargo test --lib daemon::server::mcp` **fails**, naming a test.
      Restore the line after the check. (Today it passes. Confirmed at
      review.)
- [ ] `McpServerEntry::default()` either does not exist, or a test pins
      `enabled == true` and `timeout_secs == 120` on it. (Today it exists
      and gives `false` / `0`. Confirmed at review by probe.)
- [ ] In `mcp_list_reports_disabled_and_invalid_servers`, the http entry
      with no url is enabled (`enabled == true`), and the test still
      asserts it is listed `invalid` with a detail naming the missing url.
- [ ] Every test that passes today still passes. The lib count rises
      only by the tests you add. Integration 45, isolation 14, layering 13
      and mcp_client 25 are unchanged.
- [ ] All four gates pass, run once each and pasted, as in the phase
      doc's acceptance criteria.
