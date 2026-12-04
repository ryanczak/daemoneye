# Bug 1 on phase-01b: `parse_policy_log` silently drops an entry it cannot read

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-03)
**Filed:** 2026-12-03

## What's wrong

`src/shell/sbx.rs:510`, in the `Value`-based `parse_policy_log` that
replaced `PolicyLogOutput`:

```rust
.filter_map(|e| serde_json::from_value::<EgressEntry>(e.clone()).ok())
```

An entry that does not deserialize as `EgressEntry` is thrown away
without a word. If sbx renames an entry field again, every entry fails to
deserialize, every entry is dropped, and the audit comes back
`Some(EgressAudit { allowed: [], blocked: [] })`. That is an empty audit,
not an unreadable one.

Measured on `539b4f6a`. A scratch test, added and then reverted, fed the
v0.54.1 shape with `count` renamed to `hits`:

```
{"allowed": [], "blocked": [{"sandbox_id": "de-probe-m45", "host": "example.com:443", "hits": 2}]}
```

`parse_policy_log(text, "de-probe-m45")` returned
`Some(EgressAudit { allowed: [], blocked: [] })`.

Before this phase, the same drift failed the `Vec<EgressEntry>` decode
inside `PolicyLogOutput`, so the whole parse was `None`. The new code is a
regression on that path.

## What should happen

- **The phase's goal (defect 3):** the old audit was "always empty and
  nothing says so". Required behaviour 3 adds the `None` rule "so a future
  rename shows as unreadable rather than empty". A renamed entry field is
  a future rename, so it must show as unreadable too.
- **STANDARDS.md §2.1:** "Never silently swallow a `Result`".
- **STANDARDS.md §2.2:** "No silent degradation."

So an entry in either list that cannot be read as `EgressEntry` makes
`parse_policy_log` return `None`.

These behaviours must not change:
- both the v0.54.1 names and the old names are read;
- the result is `None` when there is no list key;
- entries for other sandboxes are dropped. This filter runs on entries
  that parsed. An unreadable entry is not just another sandbox's entry;
- `EgressEntry` serializes with `host`, `vm_name` and `count_since`.

The spec asked for aliases on a `PolicyLogOutput` struct and on
`EgressEntry`. Any shape is fine if it meets the above.

## Root cause

The declared deviation: `parse_policy_log` now uses `serde_json::Value`
in place of `PolicyLogOutput`. It does fix the `{}` case. But it decodes
each entry on its own and discards the decode error with `.ok()`, where
the struct decode failed the whole list.

## Definition of done

- [x] A new test `parse_policy_log_refuses_an_unreadable_entry` in
      `src/daemon/executor/sbx_tests.rs` passes. It uses the captured
      `policy-log-one-blocked.json` fixture with one entry field renamed
      (for example `count` → `hits`, done with `str::replace` on the
      `include_str!` text) and asserts `None`. Today it does not exist:
      `grep -rn 'parse_policy_log_refuses_an_unreadable_entry' src` prints
      nothing. Against the current `parse_policy_log` it is red: the
      scratch run above returned `Some(…empty…)`.
- [x] `grep -n 'filter_map' src/shell/sbx.rs` prints nothing. Today it
      prints line 510.
- [x] Every existing `parse_policy_log*` and `egress_event*` test still
      passes unchanged.
