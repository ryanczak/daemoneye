# Bug 1 on phase-06a: tests of surviving `SessionApproval` behaviour were deleted or weakened, and the Update Log's deleted-test list is incomplete and misattributed

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-19)
**Filed:** 2026-12-19

## What's wrong

Measured at `3aac358b`. The phase authorizes deleting "the tests of deleted variants and items". Three tests that pinned only surviving production code were deleted, and one surviving test was weakened until its last assertion is vacuous. Nothing in the full suite now holds the behaviour they held.

1. **`summary_counts_each_kind` deleted** (was `src/cli/commands/approval.rs:918` at `92187c94^`). It uses no deleted item: it seeds `scripts`, `file_edits_all`, `schedules`, `hosts_regular` and `hosts_sudo` directly and reads `SessionApproval::summary()`. `summary()` (`approval.rs:144`) is live: the status bar reads it (`stream_ask.rs:40`, `:62`, `:381`; `chat_loop.rs:16`, `:205`). It was the only test of `Scope::Named(n)` and of the hosts union count.
2. **`host_approval_lines_list_each_granted_host_with_its_scope` deleted** (was `approval.rs:897`). `host_approval_lines` (`approval.rs:120`) is live: `approvals_list_body` (`:189`) renders it for `/approvals list`. The test called the deleted `record_session_approval`, but it only needed the two host sets filled.
3. **`approvals_cmd_host_grants_on_off` deleted** (was `approval.rs:1169`). It drives `/approvals host <name> [sudo] on|off` (`approval.rs:305-322`, `host_switch` at `:378`) and the list's per-host rows. That path is live through `cmd_approvals` (`slash.rs:484`). It used only the test helper `remote()` and `auto_approves`, which the phase kept `#[cfg(test)]`. No remaining test sends `host … on`; `approvals_cmd_rejects_unknown_and_always_asked_names` covers only the refusals.
4. **`approvals_cmd_all_on_spares_sudo_and_all_off_clears_everything` weakened** (`approval.rs:796`). The two `record_session_approval(&remote(…))` seed lines (were `:1146-1147`) were deleted and not replaced. Its last assertion, "'all off' clears the per-host grants too" (`:832-835`), now checks sets that were never filled.
5. **The Update Log's deleted-test list is incomplete and misattributed.** The Spec's DoD says "List each deleted test by name in the Update Log, with the deleted variant it pinned." `92187c94` deletes 97 test functions, and 56 of them are not named in the Update Log. These include items 1–2, the `auto_approves` and `record_session_approval` tests in `approval.rs`, the `edit_file_auto_approved` / `build_approval_prompt` tests in `stream.rs`, the tests inside the five deleted `stream_prompts_*.rs` files, and the eleven `diff.rs` tests. The log also says `approvals_cmd_host_grants_on_off` pinned "`PromptKind` / the session-grant sets the deleted frames recorded". It referenced neither.

Measured at review. Each mutation was made from a scratchpad copy, restored from it and confirmed with `cmp`. These four mutations of live code together leave the **whole** lib suite green:

- `summary()`: `hosts: …count() as u32` → `hosts: 0`
- `summary()`: `Scope::Named(named as u32)` → `Scope::Named(1)`
- `host_approval_lines`: `(true, true) => "commands + sudo"` → `"commands"`
- `host_switch`: the `"on"` arm's `set.insert(name.to_string());` → `let _ = name;`

```
test result: ok. 4778 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 172.27s
```

A fifth mutation leaves `approvals_cmd_all_on_spares_sudo_and_all_off_clears_everything` green. It keeps the host sets through "all off" by adding `hosts_regular: a.hosts_regular.clone(), hosts_sudo: a.hosts_sudo.clone(),` before `..SessionApproval::default()` (`approval.rs:279-282`):

```
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 4787 filtered out; finished in 0.00s
```

## What should happen

The phase deletes only tests whose subject is gone. `SessionApproval`, `summary()`, `host_approval_lines` and `/approvals host` stay until phase 07 (phase doc § Out of scope, Edit 2: "`SessionApproval` itself stays. `/approvals` and the status bar still read it"). Their tests stay with them. A test that called a deleted helper only to set up state keeps its assertions, with the state set another way. The Update Log names every deleted test and the deleted item it pinned.

## Root cause

The deletion went by test region rather than by what each test asserted. The "per-host approval scope" block in `approval.rs`'s tests mixed tests of the deleted `record_session_approval` with tests of live code, and it was removed as one block. `approvals_cmd_host_grants_on_off` went with it because it used the deleted `remote()` helper. The log's list was written from memory of the deletions, not from the diff.

## Definition of done

- [ ] `for t in summary_counts_each_kind host_approval_lines_list_each_granted_host_with_its_scope approvals_cmd_host_grants_on_off; do grep -qE "fn $t\b" src/cli/commands/approval.rs || echo "missing: $t"; done` prints nothing. Today it prints three `missing:` lines.
- [ ] Each of the five mutations above, made one at a time, makes its named test FAIL: `summary_counts_each_kind` (both `summary()` mutations), `host_approval_lines_list_each_granted_host_with_its_scope`, `approvals_cmd_host_grants_on_off`, and `approvals_cmd_all_on_spares_sudo_and_all_off_clears_everything`. Today all five pass.
- [ ] The phase doc's acceptance criterion 9 (each test deleted by `92187c94` is named in the Update Log) prints nothing. Today it prints 54 `unlisted:` lines (56 before this review's own Update Log entry named two of them).
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.

A nit, optional: `error_line_names_unexpected_variant_without_dump` (`slash.rs:928`) lost its "should not leak field value" check when it moved to `ApprovalPrompt`. The `{` check still catches a `Debug` dump. The executor may restore the leak check with a frame field that holds a secret-looking string, or decline.
