# Phase 05a — sandbox-visibility: the profile on the shell, shown wherever shells are

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 03b (`open_shell(sandbox)`), phase 02a (`de-shell-*` names, the sandbox sidecar)
**Estimated diff:** about +300 lines: a record field and its sidecar line, two IPC fields, four renders, one label, about ten tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

## Goal

A sandbox shell carries the **profile** it was opened from, and that profile survives a daemon restart. Every place that lists shells says which shells are sandboxed and in which profile:

- `/shells`;
- `top`'s Shells panel;
- the `list_shells` tool and the `[SHELLS]` prompt block;
- the approval panel's `user@host:sN` title, which today names the daemon host for a command that will run inside a VM.

Phase 05b builds the `/sandbox` slash command and the status-bar count on top of this.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts first, and widen only if a fact proves wrong (log why in the Update Log). **Make your first edit by turn 8.** Edit 1 is the `ShellRecord.profile` field, and the compiler then lists every literal to extend.

## Facts (checked at drafting against `550af758`)

1. **`ShellRecord`** (`src/shell/registry.rs`) has `sandbox: Option<String>`. Add `profile: Option<String>`, documented as the `[sandbox.profile.<name>]` a sandbox shell was opened from; `None` for a host shell, a ghost's or chat's sandbox shell, or an adopted shell whose sidecar names no profile.
2. **The sandbox sidecar** `<dir>/<id>.sandbox`:
   - It holds one line, the sandbox name. `write_sandbox_sidecar(dir, id, sandbox)` writes it from `spawn_sbx_host` in `src/shell/session.rs`, and `read_sandbox_sidecar` reads it as `SandboxSidecar::{Absent, Sandbox(String), Invalid}`.
   - `adopt_at_startup` (`registry.rs`) turns it into the record's `sandbox`.
   - Add an **optional second line**, the profile name:
     - A one-line sidecar still reads as a sandbox with no profile, so the format is backward compatible.
     - A second line that is not a valid profile name (`[A-Za-z0-9_-]+`, non-empty) is ignored: the shell is still adopted with its sandbox and `profile: None`, with one `warn`. The sandbox line stays the gate it is today.
3. **The open path.**
   - `open_sandbox_shell_with` (`src/daemon/executor/shell_sandbox.rs`) mints the sandbox and calls `crate::shell::spawn_for_in_sandbox(reg, owner, max, sandbox, false, |id| spawn(id, sandbox))`.
   - The profile must reach both the record and the sidecar.
   - Ghost and chat sandbox shells (`shell_for_owner_in_sandbox` in `session.rs`) keep `profile: None`.
   - Choose the smallest plumbing, either a parameter or a post-insert update under `with_shells`, and keep the record and the sidecar in agreement.
4. **The wire.**
   - `ShellInfo` (`src/ipc_types.rs`) gains `#[serde(default)] sandbox: Option<String>` and `#[serde(default)] profile: Option<String>`.
   - `handle_shell_list` (`src/daemon/server/shells.rs`) fills them from the record.
   - A `#[serde(default)]` field does not bump `PROTOCOL_VERSION`.
   - Test-only `ShellInfo` literals exist in `agents.rs`, `top.rs`, `slash.rs` and `top_load.rs`; extend them.
5. **The renders, each pinned:**
   - **`/shells`.** `render_shell_list` (`src/cli/commands/slash.rs`) appends `  sandbox:<profile>` after `host:<host>` for a sandboxed shell with a profile. It appends `  sandbox:<sandbox name>` for one without a profile, and nothing for a host shell.
   - **`top`.** `shells_text` (`src/cli/commands/top_text.rs`) puts the same `sandbox:<profile-or-name>` token right after the owner column for a sandboxed shell. A host shell's row is byte-for-byte unchanged.
   - **`list_shells` and `[SHELLS]`.** `src/daemon/executor/knowledge/shell.rs` shows the flag ` [sandbox <name>]` in two places. With a profile it becomes ` [sandbox <name> profile <p>]`; without one it is unchanged. `ShellRow` carries `profile`.
   - **The approval label.** `build_shell_label` (`src/daemon/executor/dispatch_foreground.rs`) titles the panel `user@host:sN` from `shell_where_label`. When the picked shell's record has a sandbox, the label is `sandbox:<profile-or-name>:sN` instead. A sandbox shell is picked only by an explicit `shell: "sN"`, because the reuse rule never hands one out.
6. **Caps.** `tests/hygiene.rs` holds files to 800 production lines and functions to 150. Check `wc` before you grow `registry.rs`, `slash.rs`, `knowledge/shell.rs` and `dispatch_foreground.rs`. Over a cap, add an allowlist line with a reason (the PE accepts it); do not squeeze lines.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
8. **Calibration from 02a–04b.** Assert whole values: `assert_eq!` on each rendered row, flag, label and sidecar read, never `contains`. A test drives the production function it names.

## Closed file list

- `src/shell/registry.rs`, `registry_tests.rs`, `session.rs` (the sidecar write), `session_tests.rs` if a signature changes
- `src/daemon/executor/shell_sandbox.rs`, `dispatch_foreground.rs`, `knowledge/shell.rs` and its tests
- `src/ipc_types.rs`, `src/daemon/server/shells.rs`
- `src/cli/commands/slash.rs`, `top_text.rs`, `top.rs`, `top_load.rs` and `agents.rs` (test literals and the render)
- `tests/hygiene_allowlist.txt`, only if a cap is crossed, with a reason
- this phase doc and the M50 README row

## Tests (named; none exists today)

- `a_sidecar_with_a_profile_line_reads_both`: `de-shell-0123456789ab\ndev\n` gives the sandbox and `Some("dev")`.
- `a_one_line_sidecar_reads_with_no_profile`: the old format still reads as before.
- `a_bad_profile_line_keeps_the_sandbox`: `de-shell-0123456789ab\n../x\n` gives the sandbox and `None`.
- `adoption_restores_the_profile`: `adopt_at_startup` over a two-line sidecar gives a record with that `profile`.
- `an_opened_sandbox_shell_records_its_profile`: `open_sandbox_shell_with` with the fake runner and an in-process host leaves a record with `profile: Some(<p>)` and a sidecar whose second line is `<p>`.
- `shell_list_carries_sandbox_and_profile`: the `ShellInfo` for that record has both fields; a host shell has `None` for both.
- `render_shell_list_names_a_shells_sandbox`: three rows (profile, no profile, host) `assert_eq!` exactly.
- `shells_text_names_a_shells_sandbox`: the same three, exactly.
- `list_shells_flags_a_sandbox_with_its_profile`: the flag text, exactly.
- `a_sandbox_shell_label_names_the_sandbox`: `sandbox:dev:s3`, and `sandbox:de-shell-0123456789ab:s3` with no profile.
- `a_shell_info_without_sandbox_fields_deserialises`: JSON with neither field gives `None`, `None`.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Drop the profile line from the sidecar write → `an_opened_sandbox_shell_records_its_profile` fails.
2. Make `build_shell_label` ignore the sandbox → `a_sandbox_shell_label_names_the_sandbox` fails.
3. Make the sidecar reader return `Invalid` on a bad profile line → `a_bad_profile_line_keeps_the_sandbox` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed your tasks from the facts' order.
2. **Implement.** Facts 1–5 in order, with the named tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each acceptance criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in a_sidecar_with_a_profile_line_reads_both a_one_line_sidecar_reads_with_no_profile a_bad_profile_line_keeps_the_sandbox adoption_restores_the_profile an_opened_sandbox_shell_records_its_profile shell_list_carries_sandbox_and_profile render_shell_list_names_a_shells_sandbox shells_text_names_a_shells_sandbox list_shells_flags_a_sandbox_with_its_profile a_sandbox_shell_label_names_the_sandbox a_shell_info_without_sandbox_fields_deserialises; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "pub profile: Option<String>" src/shell/registry.rs` prints `1`.
3. `git diff 550af758 -- src/ipc.rs | grep -c PROTOCOL_VERSION` prints `0` (preservation).
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- `/sandbox` and the status-bar count (phase 05b).
- A profile for ghost or chat sandbox shells.

## Update Log
### Update — 2026-12-16 13:55 (started)

Flipped the phase's `Status:` to `in-progress` and the M50 README's 05a row
with it. Facts re-checked against the tree (they hold: `ShellRecord.sandbox`
in `registry.rs`, the one-line sidecar write from `spawn_sbx_host`, and the
test-only `ShellInfo` literals in `agents.rs`, `top.rs`, `slash.rs`,
`top_load.rs`). Beginning Edit 1: the `ShellRecord.profile` field.
