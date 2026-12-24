# Phase 09f3: chat-sandbox

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 09f1
**Estimated diff:** ~400 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

With `[sandbox] enabled`, a chat's `wait: false` commands run in a per-session sandbox (`de-chat-<session>`), but its foreground commands run on the host. Nothing in the config changes that, and the chat sandbox is built from the general `[sandbox] profile`. The PE decided (2026-12-24):
- **One sandbox per chat session, for foreground and background commands alike.** While chat sandboxing is on, a chat's foreground commands run in a shell inside the session's chat sandbox, and its `wait: false` commands in a dedicated shell inside the **same** sandbox. Never a second sandbox for one session: sandboxes cost RAM.
- `[sandbox] chat` (`bool`, default `true`) turns chat sandboxing on or off while `enabled` is on. With `chat = false`, both kinds run on the host, as with the sandbox off.
- `[sandbox] chat_profile` (default `"chat"`) names the profile the chat sandbox is built from. When no `[sandbox.profile.chat]` is defined, a **built-in** `chat` profile applies: the default profile with `network = "proxy"` (it follows the operator's global sbx policy), so everyday commands such as `git pull` work. A defined `[sandbox.profile.chat]` replaces it whole.
- While chat sandboxing is on, a chat command runs on the host only when it names a host shell the session opened (`open_shell` without `sandbox`), and it is asked through the `sandbox_escape` floor gate.

## Design

1. **The keys.** `chat` and `chat_profile` on `SandboxConfig` (`src/config/sandbox.rs`), with doc comments, both **live** (applied by a reload, as `sandbox.script_profile` is: `config/handle.rs` and the live-key list in `config/schema.rs`). A `chat_profile` that names a cloud profile is an `Error` diagnostic (chat sandboxes are always local). One that names no defined profile and is not `chat` is a `Warning` (the built-in applies). Re-bless the config reference: `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`, then that test once more without the variable.
2. **The built-in profile.** `sbx_lifecycle::profile_for(cfg, Some(name))` returns the defined profile, else, for the name `chat`, the built-in chat profile (the default `SandboxProfile` with `network` set to `Proxy`), else the default profile as today.
3. **The switch.** `chat_sandbox::chat_sandbox_enabled` is `enabled && chat`. `ensure_chat_sandbox` builds the sandbox from `chat_profile`, not `None`. The `wait: false` path already goes through both.
4. **Foreground in the sandbox.** In `run_terminal_command`'s foreground arm (`dispatch_foreground.rs`, `shell_exec.rs`), for a chat session's call on the local host while chat sandboxing is on:
   - no `shell`, or `shell: "new"`: `ensure_chat_sandbox`, then `shell::shell_for_owner_in_sandbox` for that sandbox (reuse the session's lowest-numbered live shell in it, or spawn one through `spawn_sbx_host` with the chat profile's exec options, as `bg_shell::start_background_sandboxed` does). `"new"` always spawns.
   - `shell` naming a shell in the chat sandbox: run there.
   - `shell` naming a host shell the session owns: run there, but the approval decision is `Gate::SandboxEscape` (a floor gate: always asked, never granted for the session), and the panel says the command runs on the host, outside the chat sandbox.
   - The approval panel's label names the sandbox shell (`shell_label` stays as it is; phase 09f2 changes its form).
   - A sandbox that cannot be had refuses the call with the `sandbox unavailable:` reason, which also names `[sandbox] chat = false`. It never runs on the host.
   - A `sudo` command in the chat sandbox runs as given, with no credential prompt and no sudo retry: the sandbox user is not the host user.
   - The command's timeout starts after the sandbox is ready, not before the create.
   - Ghost runs, scheduled jobs, `host:` commands on configured hosts and `open_shell` are unchanged.
5. **The idle reaper** already spares a chat sandbox a live shell holds. A foreground shell is such a shell, so nothing changes there. Check it with a test.

## Facts

1. `SandboxConfig` **derives `Default`: a derived `bool` is `false` and a derived `String` is empty.** `chat` must be `true` and `chat_profile` `"chat"` both from serde (key absent) and from `SandboxConfig::default()`. Use serde default functions and a hand-written `Default`, or equivalent. The test below checks both.
2. **No test may reach the real `sbx`** (it starts an sbx daemon per temp HOME). Use the fake runners the `chat_sandbox.rs` and `ghost_sandbox.rs` tests use (`test_sandboxes()`, a recording `SbxRunner`), and the shell spawn seams `bg_shell.rs` tests use.
3. The gate decision for a terminal command is built in `executor/command_gate.rs` (`Classification::EscapeHatch => Gate::SandboxEscape` is the ghost case today). `Gate`'s doc for `sandbox_escape` in `config/approvals.rs` says "A ghost reaching outside its sandbox". Widen it to name a chat command on the host while chat sandboxing is on.
4. Tests are pure. **Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line.** The real `~/.daemoneye` must not change. Config tests take the crate's test-home guard once, as the `script_profile` reload tests do.
5. Production code is capped at 800 lines per file, and test code at 2000. Run `cargo test --test hygiene` after each step. A file over its cap gets an allowlist line with a reason. Do not touch `src/cli/status_bar_tests.rs`.

**Closed file list:**
- `src/config/sandbox.rs`, `config/handle.rs`, `config/schema.rs`, `config/approvals.rs` (the doc line), `assets/memory/knowledge/config-reference.md` (blessed);
- `src/daemon/executor/sbx_lifecycle.rs`, `chat_sandbox.rs`, `bg_shell.rs`, `dispatch_foreground.rs`, `shell_exec.rs`, `command_gate.rs`, and their tests files;
- `src/shell/session.rs`, only if the in-sandbox reuse needs a seam;
- `assets/prompts/base.md`: one sentence where it describes where commands run (a chat's commands run in its chat sandbox while chat sandboxing is on);
- `CLAUDE.md`: the Sandbox section's "Chat `wait: false`" bullet;
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen the list only if a gate demands it, and log why. The base prompt is capped at 29.5 KB (`tests/doc_truth.rs` or the prompt-size test says so); keep the sentence short.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: the two keys on `SandboxConfig`, with `chat_keys_default_on_and_chat`. Edit order:
1. the keys and their defaults;
2. the built-in profile;
3. the switch and `ensure_chat_sandbox`'s profile;
4. reload and diagnostics, then re-bless;
5. the foreground route;
6. the host-shell gate;
7. base.md and CLAUDE.md.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `chat_keys_default_on_and_chat`: `SandboxConfig::default()` has `chat` `true` and `chat_profile` `"chat"`. A `[sandbox]` table with only `enabled = true` loads the same.
- `the_builtin_chat_profile_uses_the_proxy`: with no `[sandbox.profile.chat]`, `profile_for(cfg, Some("chat"))` has `network` `Proxy`. With `[sandbox.profile.chat] network = "none"`, it is `None`. An undefined other name still gives the default profile.
- `chat_sandbox_follows_the_chat_key`: `chat_sandbox_enabled` is `true` for `enabled = true` alone, `false` with `chat = false`, `false` for `enabled = false`.
- `chat_keys_are_applied_by_reload`: a reload that changes only `sandbox.chat` and `sandbox.chat_profile` applies both and names them.
- `a_cloud_chat_profile_is_an_error`: `chat_profile` naming a profile with a `cloud` table gives an `Error` diagnostic at `sandbox.chat_profile`.
- `a_foreground_command_runs_in_the_chat_sandbox`: with chat sandboxing on, a chat session's foreground call creates (fake runner) `de-chat-<session>` and runs in a shell inside it. A second call reuses that shell. A `wait: false` after it uses the same sandbox name, and no second create reaches the runner.
- `a_host_shell_command_asks_through_sandbox_escape`: with chat sandboxing on, a foreground call naming the session's host shell decides through `Gate::SandboxEscape`. With `chat = false`, the same call decides through the commands gate.
- `the_reaper_spares_a_chat_sandbox_a_foreground_shell_holds`.

## Acceptance criteria

- [ ] `cargo test --lib --bins -- chat_keys_default_on_and_chat the_builtin_chat_profile_uses_the_proxy chat_sandbox_follows_the_chat_key chat_keys_are_applied_by_reload a_cloud_chat_profile_is_an_error a_foreground_command_runs_in_the_chat_sandbox a_host_shell_command_asks_through_sandbox_escape the_reaper_spares_a_chat_sandbox_a_foreground_shell_holds 2>&1 | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `8`. Run it once.
- [ ] `grep -c 'chat_profile' assets/memory/knowledge/config-reference.md` prints a number greater than `0`.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Make `chat_sandbox_enabled` return `cfg.enabled` alone: `chat_sandbox_follows_the_chat_key` fails.
2. Drop the built-in profile's `Proxy`: `the_builtin_chat_profile_uses_the_proxy` fails.
3. Route the foreground call to the host shell path whatever the key: `a_foreground_command_runs_in_the_chat_sandbox` fails.
4. Decide the host-shell call through the commands gate: `a_host_shell_command_asks_through_sandbox_escape` fails.

## End-to-end verification

The live check (a chat with the sandbox on: foreground and `wait: false` in one `de-chat-*` sandbox, `list_sandboxes` showing one sandbox) is in phase 11.

## Authorizations

- The two `[sandbox]` keys, and the built-in `chat` profile.
- Routing a chat's foreground commands into its chat sandbox, and `sandbox_escape` for a host shell while chat sandboxing is on.
- One sentence in `assets/prompts/base.md`.

## Out of scope

- The memory budget (phase 09f4) and the shell labels (phase 09f2).
- `open_shell`'s default, ghosts, scheduled jobs, configured hosts.

## Update Log

<!-- entries appended below this line -->

### 2026-12-24 — takeover by the architect

The executor's run hard-failed (NoProgressStall: 100 read-only turns, no
edit). The architect took the phase over.

- Steps 1–4 (commit 3a96bf7a): `[sandbox] chat` and `chat_profile` (both
  live, applied by reload), the built-in `chat` profile through
  `SandboxConfig::profile_or_default`, `chat_sandbox_enabled = enabled &&
  chat`, the chat sandbox and its `wait: false` shells built from
  `chat_profile`; a cloud chat profile is an Error, an undefined one a
  Warning. The chat config went to a new `config/sandbox_chat.rs`, and
  `SandboxLimits` moved to `sandbox_limits.rs`, so `sandbox.rs` stays at its
  allowlisted 981.
- Step 5: `dispatch_foreground_chat.rs` (a child of `dispatch_foreground.rs`)
  picks a local chat call's shell in `de-chat-<session>`, spawns a new one
  there after approval (never on the host), and marks a host shell named by
  id as leaving the sandbox. `ApprovalRequest.escape` is classified
  `EscapeHatch` by `command_gate::classify_request`, so the call goes through
  `Gate::SandboxEscape`. The two existing `ensure_chat_sandbox` tests now
  expect the built-in profile's proxy plan.
- One sentence in `base.md` (17,910 bytes), the CLAUDE.md sandbox bullet, and
  the `sandbox_escape` doc line; the reference re-blessed.

Evidence:

```
criterion count: 8
grep -c chat_profile config-reference.md: 1
mutation 1 (chat_sandbox_enabled = cfg.enabled): test result: FAILED. 0 passed; 1 failed (chat_sandbox_follows_the_chat_key)
mutation 2 (built-in profile network None): test result: FAILED. 0 passed; 1 failed (the_builtin_chat_profile_uses_the_proxy)
mutation 3 (chat_sandbox_for never boxes): test result: FAILED. 0 passed; 1 failed (a_foreground_command_runs_in_the_chat_sandbox)
mutation 4 (no escape arm in classify_request): test result: FAILED. 0 passed; 1 failed (a_host_shell_command_asks_through_sandbox_escape)
gates: fmt 0, build 0, clippy 0, test 0 (lib 5029 passed)
real HOME against marker09f3: nothing newer
```

### Review verdict — 2026-12-24

- **Verdict:** escalated
- **Bounces:** none
- **Executor:** Claude Code (direct), after GLM-5.3-Flash stalled
- **Scope deviations:** the step-5 tests drive the pick, spawn and gate
  helpers directly instead of a whole `dispatch` call. A new sandbox shell's
  panel label is `sandbox:<chat_profile>:new` until 09f2 relabels it.
- **Calibration:** the third read-paralysis stall in a row on a multi-file
  sandbox phase (09f1 second run, 09f3).
