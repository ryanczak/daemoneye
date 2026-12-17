# Phase 13c — live-findings: kept-profile wording, shells ended by save_template, the false unused-profile warning

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-17 (at `d81571e8`)
**Depends on:** 13a (done). 13b (the close) waits on this phase.
**Tags:** language=rust, kind=fix, size=s

## Goal

Fix the three findings from the live session (13b § 3, the PE's decision of 2026-12-17):

- **F2.** A `keep = true` profile is described as removed.
- **F3.** Shells ended by `save_template` stay `live`.
- **F4.** The workspace check warns that a profile used only by sandbox shells is unused.

## Statement of work

You have up to 1200 turns (max_turns), so use them efficiently. Read the scoping hints first, and widen beyond them only if absolutely necessary; say why in the Update Log.

**Files (closed list):**
- `src/config/sandbox_shell_lines.rs`
- `src/daemon/executor/dispatch_open_shell.rs`
- `src/daemon/executor/dispatch_sandboxes.rs`
- `src/daemon/workspace_check.rs`
- `src/ai/tools/defs.rs` (one description)
- `assets/prompts/sre.toml` (one sentence)
- `src/cli/commands/stream_prompts_sandbox.rs` (tests only, if needed)
- this doc's Update Log

**Edit order:** F4, then F2, then F3. **Make your first edit by turn 40.**

### F2 — say "kept" for a kept profile

- **`sandbox_shell_lines`.** When `profile.keep` is true, the last line becomes:
  `the sandbox is kept: it is stopped when the shell closes and reused by the next shell of this profile`.
  Without `keep`, the line stays `the sandbox is removed when the shell closes`.
- **`sandbox_run_lines`** still ends with `the sandbox is removed when the command ends`, even for a `keep` profile. `run_sandbox` never keeps its `de-run-*` sandbox.
- **The `open_shell(sandbox)` result.** `close_shell ends it, and its sandbox is removed within a minute.` stays for a shell whose sandbox is not kept. For a kept one the sentence is `close_shell ends it.`, and the existing `kept_note` follows unchanged.
- **The `sandbox` parameter's description** (`open_shell` in `src/ai/tools/defs.rs`) and the matching sentence in `assets/prompts/sre.toml` (`… its sandbox is removed within a minute of the shell closing`) each gain one clause. A profile with `keep = true` keeps the sandbox instead, stopped, for the next shell of that profile.
- **Tests:**
  - `a_kept_profile_says_the_sandbox_is_kept`
  - `a_kept_profiles_run_lines_still_say_removed`
  - `a_kept_open_result_does_not_say_removed`. A kept shell's result contains `close_shell ends it.` and the kept note, and does not contain `removed within a minute`.

### F3 — stamp the shells `save_template` ended

- **When.** In `save_template_with`, as soon as `sbx stop` succeeds. This covers both paths after it: a failed save and a successful one.
- **Which shells.** Every shell that was listed as ending: the same filter as `shell_list`, meaning the same sandbox and not yet exited.
- **How.** Observe that each shell's host is gone (`crate::shell::host_is_alive(&crate::shell::lock_path(id))` is false), then stamp its record's `exited_unix` (`get_or_insert(crate::shell::now_unix())`).
  - Poll for up to 1.5 s in all, with **no registry lock held while probing or sleeping**.
  - Stamp in short `with_shells` acquisitions.
  - A host still alive at the deadline is left unstamped, since it may still be alive.
  - `closed_by_observed_end` in `src/daemon/executor/knowledge/shell_life.rs` is the analogue. Reusing or sharing it is fine if the seam is real; otherwise write a small helper in `dispatch_sandboxes.rs`.
- **The result text is unchanged.**
- **Tests** (in the existing `run_save_template` test seam):
  - `save_template_stamps_the_shells_it_ended`: a shell of another sandbox stays unstamped.
  - `a_failed_save_still_stamps_the_ended_shells`
  - `a_declined_save_stamps_nothing`
  - `a_live_host_is_not_stamped`: hold the shell's lock the way the `shell_life` close tests do.

### F4 — drop the "named by no agent" warning

- Since M50, any configured profile is usable by `open_shell(sandbox)`, `run_sandbox` and `/sandbox`, so "nothing uses it" is false. Remove that warning from `unused_profile_diagnostics`.
- **Keep** its `host` warning (`[sandbox.profile.host] is never used …`), and rename the function to what it now does.
- **Tests:**
  - `workspace_check_unused_profile_warns` becomes `a_profile_named_by_nothing_is_not_reported` (no diagnostic for that profile).
  - `workspace_warns_once_on_an_unparseable_schedules_file` asserts "the other rules still report" through the unused warning. Switch it to a rule that still reports (for example the `host` profile warning, by adding `[sandbox.profile.host]` to that test's config).
  - Tests that only asserted the warning's *absence* may stay.

### Gotchas

- **Test-only imports.** The post-write `cargo clippy --fix` hook deletes imports that only tests use. Put test imports inside `#[cfg(test)] mod tests`.
- **Test HOME.** Tests take `crate::test_home()` once each; it is not reentrant. Never touch the real `~/.daemoneye`.
- **Line caps.** No file here is near its 800-line production cap. If one goes over, add an allowlist line with a reason.

## Spec

1. **Break down** — read the hints above; list the edits per finding in the Update Log.
2. **Implement** — F4, then F2, then F3, each with its tests.
3. **DoD** — the four gates green: `cargo fmt --all -- --check`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
4. **Evidence** — paste the acceptance outputs below into the Update Log.

## Acceptance criteria

- `grep -rn "named by no agent" src` prints nothing.
- `grep -c "removed within a minute" src/daemon/executor/dispatch_open_shell.rs` is at least 1 (preservation: the non-kept sentence stays).
- `cargo test --lib -- a_kept_ save_template_stamps a_failed_save_still_stamps a_declined_save_stamps a_live_host_is_not_stamped a_profile_named_by_nothing workspace_warns_once` passes, and every test named above ran. Run it once; pin only its `test result:` line.
- `cargo test` prints only `ok` `test result:` lines.

## Out of scope

- A shell whose host dies on its own outside `close_shell` / `save_template` (for example an `sbx stop` by hand) staying `live` until the hourly reap. That is a follow-up issue.
- F5 and F6 (cosmetic labels; follow-ups).

## Update Log

### Update — 2026-12-17 (started)

Phase started; status flipped to in-progress. Breakdown:

- **F4** (`src/daemon/workspace_check.rs`): remove the "named by no agent" warning from
  `unused_profile_diagnostics`, keep the `host` warning, rename the function to what it
  does; update `workspace_check_unused_profile_warns` → `a_profile_named_by_nothing_is_not_reported`
  and repoint `workspace_warns_once_on_an_unparseable_schedules_file` at the `host` warning.
- **F2** (wording): `src/config/sandbox_shell_lines.rs` kept-profile last line; kept
  `open_shell(sandbox)` result says `close_shell ends it.` + kept note instead of
  `removed within a minute`; one clause added to the `sandbox` parameter description in
  `src/ai/tools/defs.rs` and the matching sentence in `assets/prompts/sre.toml`;
  `sandbox_run_lines` unchanged. Tests: `a_kept_profile_says_the_sandbox_is_kept`,
  `a_kept_profiles_run_lines_still_say_removed`, `a_kept_open_result_does_not_say_removed`.
- **F3** (`src/daemon/executor/dispatch_sandboxes.rs`): stamp `exited_unix` for shells of
  the sandbox listed as ending (same filter as `shell_list`) as soon as `sbx stop` succeeds
  in `save_template_with`, probing hosts (up to 1.5 s total, no registry lock held while
  probing/sleeping, stamps in short `with_shells` acquisitions). Result text unchanged.
  Tests: `save_template_stamps_the_shells_it_ended`, `a_failed_save_still_stamps_the_ended_shells`,
  `a_declined_save_stamps_nothing`, `a_live_host_is_not_stamped`.
