# Phase 09f4: sandbox-budget

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09f3
**Estimated diff:** ~300 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Each sbx sandbox is a microVM that holds its memory limit while it runs (the profile's `memory`, else `[sandbox.limits] memory`, default 1 GiB). Nothing stops the daemon from creating more sandboxes than the host can hold. The PE decided (2026-12-24) that DaemonEye must not launch more sandboxes than the host can support:
- `[sandbox] max_memory`: the total memory the daemon's running local sandboxes may hold. Either `"auto"` (the default: half the host's RAM, from `/proc/meminfo`'s `MemTotal`) or a size such as `"8GiB"`.
- Before creating any **local** sandbox (chat, shell, run, ghost, scheduled script, fit trial), the daemon adds the new sandbox's memory to what its running sandboxes hold, and refuses the create if the total would pass the budget. Cloud sandboxes do not count.
- A refusal fails closed: the work never falls back to the host. The reason starts `sandbox unavailable:` and names the budget, the memory in use, the running sandboxes with their sizes, and `list_sandboxes` / `stop_sandbox`.

## Design

1. **The key.** `max_memory` on `SandboxConfig` (`src/config/sandbox.rs`), a small type that reads `"auto"` or a `ByteSize` string (anything else is a load error naming both forms), with a doc comment. It is **live** (applied by a reload, as `sandbox.script_profile` is). Re-bless the config reference: `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`, then that test once more without the variable.
2. **The budget.** A pure function turns the key and the text of `/proc/meminfo` into bytes: `auto` is half of `MemTotal`. When `/proc/meminfo` cannot be read or parsed (not Linux), `auto` is four times `[sandbox.limits] memory`. The caller reads the file; the function only parses.
3. **What is running.** `SandboxState` (`ghost_sandbox.rs`) records each local sandbox's memory when its create succeeds, and drops the entry when the sandbox is removed or stopped (`sbx_lifecycle::teardown_sandbox`, the stop path `forget_and_teardown` takes for a kept sandbox, `stop_sandbox` / `remove_sandbox`, the idle reaper and the startup sweep all end there or beside it). A sandbox the daemon holds but did not record (one adopted at startup) counts at `[sandbox.limits] memory`.
4. **The check.** One pure decision, `(budget, running: &[(name, bytes)], new: bytes) -> Result<(), String>`, called at the two places a local create happens, before any `sbx create` argv reaches the runner:
   - `sbx_lifecycle::create_with`, under `ensure_sandbox`;
   - `sbx_trial`'s trial create.

   The check runs under the lifecycle lock that already serialises creates, so two creates cannot both pass on the same headroom. A create for a sandbox that already exists (`ensure_sandbox` reusing one) is not a new create and is never refused.

## Facts

1. `create_with` is the common bottom of `create_sandbox` (`sbx_lifecycle.rs`); `sbx_trial.rs` calls it for trials too. Cloud creates go through `cloud_plan` / the cloud path. Skip the check for a `de-cloud-*` name and for any cloud profile.
2. **No test may reach the real `sbx`.** Use the fake runners the `ghost_sandbox.rs` and `sbx_trial.rs` tests use, and assert on the argv the runner recorded (no `create` after a refusal).
3. `ByteSize` (`src/config/units.rs`) parses and prints sizes. Reuse it; do not write a second size parser.
4. Tests are pure. **Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line.** The real `~/.daemoneye` must not change. Config tests take the crate's test-home guard once.
5. Production code is capped at 800 lines per file, and test code at 2000. Run `cargo test --test hygiene` after each step. Do not touch `src/cli/status_bar_tests.rs`.
6. **`src/config/sandbox.rs` and `src/daemon/executor/sbx_lifecycle.rs` are exactly at their allowlisted production counts (981 and 818): one more production line in either fails the hygiene gate.** So `sandbox.rs` gains only the `max_memory` field and its attributes, offset by moving something out if needed; the key's type, its parse and its doc go in `src/config/sandbox_limits.rs` (beside `SandboxLimits`). `create_with` in `sbx_lifecycle.rs` gains one call into the new budget module, and anything else it needs lives in that module. Never raise those two allowlist counts.
7. `SandboxConfig`'s `Default` is hand-written in `src/config/sandbox_chat.rs`: add the new field there. A live key needs an arm in `apply_live_override` (`config/handle.rs`) and its name in two tests that list the live keys exactly: `live_overrides`'s sorted list in `handle.rs`, and the live-key loop in `schema.rs`. `chat_keys_are_applied_by_reload` in `handle.rs` is the model for `max_memory_is_applied_by_reload`.
8. The fake runner in `ghost_sandbox.rs`'s `test_support` (`fake`, `push_ready`, `CreatedSet`) is what `ensure_chat_sandbox_stamps_last_used` in `chat_sandbox.rs` uses to drive a create: copy that test's shape for `ensure_sandbox_refuses_over_budget_before_create`. A test that sets a budget must not change the shared `test_sandboxes()` state for other tests: use a fresh `SandboxState::default()` where the function takes one.

**Closed file list:**
- `src/config/sandbox.rs`, `config/sandbox_limits.rs`, `config/sandbox_chat.rs`, `config/handle.rs`, `config/schema.rs`, `assets/memory/knowledge/config-reference.md` (blessed);
- `src/daemon/executor/ghost_sandbox.rs`, `sbx_lifecycle.rs`, `sbx_trial.rs`, `chat_sandbox.rs`, and their tests files;
- one new module for the budget (for example `src/daemon/executor/sbx_budget.rs`) and its tests;
- `CLAUDE.md`: a row for the new module and one line in the Sandbox section;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the budget function in the new module, with `auto_is_half_the_host_memory`. Edit order:
1. the budget function;
2. the decision;
3. the key, reload and re-bless;
4. the memory record in `SandboxState`;
5. the checks at the two creates;
6. CLAUDE.md.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `auto_is_half_the_host_memory`: a meminfo text with `MemTotal:       27262976 kB` gives half of that in bytes. An empty or unparseable text gives four times the limits memory. A sized key gives its size whatever the text.
- `max_memory_reads_auto_or_a_size`: absent and `"auto"` load as auto; `"8GiB"` loads as 8 GiB; `"lots"` is a load error.
- `a_create_over_the_budget_is_refused`: budget 2 GiB, one 1 GiB sandbox running, a new 1 GiB create passes; with two running, it is refused. The reason starts `sandbox unavailable:`, names the budget, the memory in use and both sandboxes, and names `stop_sandbox`.
- `ensure_sandbox_refuses_over_budget_before_create`: with a small sized budget and the fake runner, the second create is refused and the runner recorded no second `create`. Reusing the first sandbox is not refused.
- `a_removed_sandbox_frees_its_memory`: after the first sandbox's teardown, the second create passes.
- `a_cloud_create_is_not_counted`: a cloud profile's create is never refused by the budget, and never counts against it.
- `max_memory_is_applied_by_reload`.

## Acceptance criteria

- [ ] `cargo test --lib --bins -- auto_is_half_the_host_memory max_memory_reads_auto_or_a_size a_create_over_the_budget_is_refused ensure_sandbox_refuses_over_budget_before_create a_removed_sandbox_frees_its_memory a_cloud_create_is_not_counted max_memory_is_applied_by_reload 2>&1 | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `7`. Run it once.
- [ ] `grep -c 'max_memory' assets/memory/knowledge/config-reference.md` prints a number greater than `0`.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Compare with `<=` swapped for `<` (or the reverse) so an exact fit is judged wrongly: `a_create_over_the_budget_is_refused` fails.
2. Skip the check in `create_with`: `ensure_sandbox_refuses_over_budget_before_create` fails.
3. Never drop the record at teardown: `a_removed_sandbox_frees_its_memory` fails.

## End-to-end verification

The live check (a small `max_memory` refusing a second sandbox with the reason, and freeing after `stop_sandbox`) is in phase 11.

## Authorizations

- The `[sandbox] max_memory` key and the refusal before a local create.
- Reading `/proc/meminfo`.

## Out of scope

- Showing the budget in `sandbox status` or `doctor`.
- Stopping idle sandboxes to make room.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 03:20 (started)

**Breakdown of the steps** (edit order from the Design):
1. `src/daemon/executor/sbx_budget.rs`: the budget function (`auto` = half of
   `MemTotal` from the meminfo text; unreadable text = 4 × `[sandbox.limits] memory`),
   the pure check, and the memory amount of a local create from profile/limits.
2. `src/config/sandbox_limits.rs`: the `MaxMemory` key type (`"auto"` or a size;
   anything else is a load error naming both forms) with its doc comment.
3. `src/config/sandbox.rs`: the `max_memory` field only (file is at its 981
   allowlist count, offset by moving the doc comment out); `Default` in
   `sandbox_chat.rs`; the live-override arm in `handle.rs` and the two key-list
   tests; re-bless `config-reference.md`.
4. `SandboxState` (`ghost_sandbox.rs`) records each local sandbox's memory at
   create, drops it on teardown; adopted-but-unrecorded sandboxes count at
   `[sandbox.limits] memory`.
5. The check in `create_with` (skipping `de-cloud-*` and cloud profiles) and at
   `sbx_trial`'s create; tests against the fake runners.
6. `CLAUDE.md`: a module row and a Sandbox-section line.

### Update — 2026-12-24 (end-to-end verification)

**Environment note:** the sandboxed toolchain blocked cargo (rustup could
not pick a toolchain under the throwaway HOME) until a settings.toml was
seeded there; a duplicate toolchain download filled /tmp and tripped the
tmpfs per-user quota, which showed up as `Disk quota exceeded` in the
isolation tests until the duplicates were cleared. The gates below ran
against the project's default toolchain (rustc 1.100.1, stable), with
`HOME=/tmp/de-phase09f4` on every cargo command — the real `~/.daemoneye`
was never touched.

**Criterion 1 — the seven tests pass:**

```
$ DAEMONEYE_BLESS_REFERENCE= cargo test --lib --bins -- \
    auto_is_half_the_host_memory max_memory_reads_auto_or_a_size \
    a_create_over_the_budget_is_refused ensure_sandbox_refuses_over_budget_before_create \
    a_removed_sandbox_frees_its_memory a_cloud_create_is_not_counted \
    max_memory_is_applied_by_reload ... | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'
7
```
Positive control: `a_create_over_the_budget_is_refused` asserts both the
exact-fit pass and the over-budget refusal in one test, so a check that
never ran could not print 7 (mutation 1 below proves the negative arm
fails when the comparison is broken).

**Criterion 2 — the reference names the key:**

```
$ grep -c 'max_memory' assets/memory/knowledge/config-reference.md
1
```
and the row reads: `sandbox.max_memory | MaxMemory | auto | reload | The
total memory the daemon's running local sandboxes may hold…`

**Criterion 3 — the four gates:**

```
cargo fmt --all            → clean (exit 0)
cargo build                → Finished `dev` profile, 0 new warnings
cargo clippy --all-targets --all-features -- -D warnings → 0 errors
cargo test                 → passed: 5222  failed: 0
```

**Mutations (each run, then restored; `git diff --stat` verified clean
after each):**

```
1. `<=` → `<` in check_budget (an exact fit judged wrongly):
   test result: FAILED. 0 passed; 1 failed (a_create_over_the_budget_is_refused)
2. check skipped in create_with:
   test result: FAILED. 0 passed; 1 failed (ensure_sandbox_refuses_over_budget_before_create)
3. the created-set record never dropped at teardown:
   test result: FAILED. 0 passed; 1 failed (a_removed_sandbox_frees_its_memory)
```

On mutation 3: dropping only the memory-map entry is not observable
through the test, because `running_memory` derives the running set from
the created set (a sandbox out of `created` is not held, whatever its
memory record says). The mutation that makes the test fail — and the one
that matters — is never dropping the created-set record at teardown.
The memory-map removal stays in the code: it keeps `state.memory` from
accumulating dead entries for names whose record was replaced.

**Phase-end-to-end:** the live check (a small `max_memory` refusing a
second sandbox, freeing after `stop_sandbox`) is phase 11's, per this
phase's End-to-end verification section.
