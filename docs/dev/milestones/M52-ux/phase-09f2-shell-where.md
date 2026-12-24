# Phase 09f2: shell-where

**Milestone:** M52 — UX and quality of life
**Status:** in-progress
**Depends on:** 09f4
**Estimated diff:** ~300 lines
**Tags:** language=rust, kind=fix, size=m

## Goal

The PE found in testing (2026-12-24) that a sandboxed shell is hard to spot:
- In chat history, a remote shell's panel reads `matt@bender:s20`. A foreground command in a sandbox shell reads `sandbox:dev:s5`, and a `wait: false` command's panel has no label at all (`dispatch_background.rs` sends `shell_label: None`).
- In `top`, a shell row shows only its id, so the user cannot tell a sandbox shell from a host shell, or a local host from a remote one.

The PE decided that a sandbox shell reads like a remote host, `<user>@sbx-<profile>:<shell>`, for example `agent@sbx-dev:s20`. `top` must name where each shell runs, with the same label the chat uses.

## Design

1. **One label function.** In `src/daemon/executor/shell_label.rs`, add `sandbox_where_label(user, place, shell)`, which returns `<user>@sbx-<place>:<shell>`, or `…:new` when no shell is picked, as `shell_where_label` does. The parts are:
   - **user**: the sandbox profile's `user` key when it sets one, else `agent` (sbx's default user);
   - **place**: the profile name the shell was opened from. A chat sandbox (`de-chat-*`) is the `[sandbox] chat_profile` name (default `chat`). A sandbox with no known profile uses its sandbox name.

   Then add one function that builds a shell's label from its registry record and the running config:
   - a sandbox shell, through `sandbox_where_label`;
   - a local shell, through `shell_where_label` (`<local user>@<daemon host>:sN`);
   - a shell on a configured host, through `named_host_where_label`.

   Both callers below use that one function, and nothing else builds a shell label.
2. **Chat history.**
   - `build_shell_label` (`dispatch_foreground.rs`) uses the function, so a foreground command in a sandbox shell is titled `agent@sbx-dev:s5`, never `sandbox:…`.
   - `pick_and_label` (`dispatch_foreground_chat.rs`, added by 09f3) labels a new shell in the chat sandbox `sandbox:<chat_profile>:new` today; it becomes `sandbox_where_label(<the chat profile's user or agent>, <chat_profile>, None)`, so `agent@sbx-chat:new`.
   - `dispatch_background.rs` sends a label on its gate call: `agent@sbx-chat:new` when the command runs in the chat sandbox (`chat_sandbox_enabled`, which since 09f3 honours `[sandbox] chat`), else the local label with `:new`. A `wait: false` on a configured host uses that host's label with `:new`.
3. **The shell list.** `ShellInfo` (`src/ipc_types.rs`) gains `where_label: Option<String>`, with `#[serde(default)]` (a defaulted field, so no protocol bump). `handle_shell_list` (`daemon/server/shells.rs`) fills it from the same function. An exited shell still gets its label.
4. **`top`.** Every shell row in `top_screen.rs` leads with `where_label` in place of the bare id, falling back to the id when the label is `None` (an older daemon):
   - the Working rows: busy, idle, and the program line;
   - the NEEDS YOU blocked or error program item.

   Selection targets keep the shell id (`Target::Shell(id)`), so attach still works. The label sits at the name's drop rank, so a narrow screen drops it last.
5. **The built-in chat profile's allow list** (PE, 2026-12-24). `builtin_chat_profile()` in `src/config/sandbox_chat.rs` keeps `network = proxy` and sets its allow list to exactly these five hosts, in this order: `"deb.debian.org"`, `"dhi.io"`, `"github.com"`, `"**.github.com"`, `"**.githubusercontent.com"`. Deny stays empty. A defined `[sandbox.profile.chat]` still replaces the built-in whole. CLAUDE.md's chat-sandbox bullet names the five hosts.

## Facts

1. A shell record's sandbox facts are `ShellRecord.sandbox` (the sandbox name) and `.profile` (the profile name, when known). Its host is `.host` (`HostId`). `build_shell_label` already reads all three.
2. A profile's user is `SandboxProfile.user: Option<String>` (`src/config/sandbox.rs`), looked up by name in `config.sandbox.profile`. Read the config through `crate::config::current()` in daemon code.
3. Layering: `cli` may use `daemon`, but `top` runs in the client and gets the label from `ShellInfo`. Do not build labels in `cli`.
4. Existing tests that pin the old form change to the new one: `a_sandbox_shell_label_names_the_sandbox` in `dispatch_foreground.rs`, and any `top_screen` test whose shell rows lead with a bare id. Every test that builds `ShellInfo` by hand needs the new field; most construct it in one helper.
5. Tests are pure. **Never run the daemoneye binary, `cargo run` included, without `HOME=<a temp dir>` on the same command line.** The real `~/.daemoneye` must not change.
6. Production code is capped at 800 lines per file, and test code at 2000. Run `cargo test --test hygiene` after each step. A file over its cap gets an allowlist line with a reason. Do not touch `src/cli/status_bar_tests.rs`, which is at its cap.

**Closed file list:**
- `src/daemon/executor/shell_label.rs`, `dispatch_foreground.rs`, `dispatch_foreground_chat.rs`, `dispatch_background.rs`;
- `src/config/sandbox_chat.rs` and the test file that holds `the_builtin_chat_profile_uses_the_proxy` (`src/daemon/executor/sbx_lifecycle_tests.rs`);
- `src/ipc_types.rs`, `src/daemon/server/shells.rs` (and its tests file);
- `src/cli/commands/top_screen.rs`, `top_screen_tests.rs`;
- every test file that constructs `ShellInfo` by hand, for the new field only;
- `CLAUDE.md`: the `shell_label.rs` and `top_screen.rs` rows, and the chat-sandbox bullet;
- `tests/hygiene_allowlist.txt`, only if the gate says so;
- this phase doc.

Widen the list only if a gate demands it, and log why.

You have 1200 turns (max_turns). Use them efficiently. **Make your first edit within your first 15 turns**: `sandbox_where_label` in `shell_label.rs`, with its test. Edit order:
1. the label functions;
2. `build_shell_label`;
3. the background gate label;
4. `ShellInfo.where_label` and the shell list;
5. `top`;
6. the built-in chat profile's allow list;
7. CLAUDE.md.

Commit after each step that builds.

## Spec

1. **Break down** — read this doc and the files it names; list the steps in your Update Log.
2. **Implement** — the Design above, in the edit order given.
3. **DoD** — the four gates green; the acceptance criteria below pass.
4. **Evidence** — paste the mutation runs below into the Update Log, as output, not prose.

## Test plan

- `sandbox_where_label_reads_like_a_host`: no user and place `dev` with `s20` gives `agent@sbx-dev:s20`; user `dev` gives `dev@sbx-dev:s20`; no shell gives `agent@sbx-dev:new`.
- `a_sandbox_shell_label_names_the_sandbox` (existing, changed): a sandbox shell with profile `dev` is titled `agent@sbx-dev:<id>`. One with no profile in a `de-chat-*` sandbox is `agent@sbx-chat:<id>`. A profile with `user = "dev"` gives `dev@sbx-…`.
- `a_background_command_panel_names_where_it_runs`: the `wait: false` gate frame's `where_label` is `agent@sbx-chat:new` with the sandbox enabled and `[sandbox] chat` on. With `chat = false`, it ends `:new` and has no `sbx-`.
- `shell_list_names_where_each_shell_runs`: `handle_shell_list`'s rows carry `where_label`. A local shell's contains `@` and ends `:<id>`. A sandbox shell with profile `dev` is `agent@sbx-dev:<id>`.
- `the_builtin_chat_profile_allows_its_hosts`: with no `[sandbox.profile.chat]`, `profile_for(cfg, Some("chat"))` is `Proxy` with allow equal to the five hosts in order and deny empty; `sbx::network_plan` of it carries the same allow list.
- `top_rows_name_where_a_shell_runs`: a busy local shell and an idle sandbox shell. Their Working rows contain their `where_label`s. A shell with `where_label: None` leads with its id. A blocked program's NEEDS YOU item names the label. Every target is still `Target::Shell(<id>)`.

## Acceptance criteria

- [ ] `cargo test --lib --bins -- sandbox_where_label_reads_like_a_host a_sandbox_shell_label_names_the_sandbox a_background_command_panel_names_where_it_runs shell_list_names_where_each_shell_runs top_rows_name_where_a_shell_runs the_builtin_chat_profile_allows_its_hosts 2>&1 | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'` prints `6`. Run it once.
- [ ] `cat src/daemon/executor/dispatch_foreground.rs src/daemon/executor/dispatch_foreground_chat.rs | grep -c 'format!("sandbox:{'` prints `0`.
- [ ] All four gates are green: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test`.

## Mutations

Run each one, paste the failing `test result:` line, then restore the file and check it with `git diff --stat`:
1. Make `sandbox_where_label` always use `agent`, ignoring the profile's user: `a_sandbox_shell_label_names_the_sandbox` fails.
2. Send `shell_label: None` from the background gate again: `a_background_command_panel_names_where_it_runs` fails.
3. Lead `top`'s Working rows with the id again: `top_rows_name_where_a_shell_runs` fails.
4. Drop `"dhi.io"` from the built-in allow list: `the_builtin_chat_profile_allows_its_hosts` fails.

## End-to-end verification

The live check (a sandbox shell's panel title in chat history, and `top` naming a sandbox shell and a remote shell) is in phase 11.

## Authorizations

- A defaulted `ShellInfo` field (no protocol bump).
- Changing the sandbox shell's panel title from `sandbox:<profile>:sN` to `<user>@sbx-<profile>:sN`.

## Out of scope

- `/shells`' row format (its `host:` and `sandbox:` fields stay).
- `list_shells` (the AI tool).

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 13:55

Started. Steps, from the Design and edit order:

1. `sandbox_where_label` in `shell_label.rs`, plus a one label function over the registry record and the running config.
2. `build_shell_label` (`dispatch_foreground.rs`) routes through it; `pick_and_label` (`dispatch_foreground_chat.rs`) labels a new chat-sandbox shell `agent@sbx-<chat_profile>:new`.
3. `dispatch_background.rs` sends `shell_label` on its gate call (chat sandbox → `agent@sbx-<chat_profile>:new`, else the local label with `:new`; a configured host's label with `:new`).
4. `ShellInfo.where_label` (`#[serde(default)]`), filled by `handle_shell_list` for live and exited shells.
5. `top_screen.rs`: Working rows and NEEDS YOU program items lead with `where_label`, falling back to the id; targets stay `Target::Shell(id)`.
6. `builtin_chat_profile()` allow list: the five hosts in order; deny empty.
7. CLAUDE.md: the `shell_label.rs` and `top_screen.rs` rows and the chat-sandbox bullet.

Test plan: the six named tests, then the four gates, then the four mutations.

### Update — 2026-12-24 14:10

Steps 1–3 landed: `sandbox_where_label` + `shell_label_for` (the one label
function) in `shell_label.rs`, `build_shell_label` routed through it, and
`background_gate_label` in `dispatch_background.rs` sending the label on the
gate call (host → named-host label with `:new`, chat sandbox on →
`agent@sbx-<chat_profile>:new`, else the local label with `:new`). The
`a_background_command_panel_names_where_it_runs` test drives `dispatch` and
reads the `ApprovalPrompt` frame's `where_label` from the written frames.

Adaptation: the `host` field on the background `ApprovalRequest` is now sent
too (`command_panel` falls back to it when `shell_label` is `None`, so the
`on configured host …` body line keeps working).

### Update — 2026-12-24 14:45 (mutation runs)

Each mutation was applied, the named test run, then the file restored
(`git diff --stat` clean after every restore; the pinned-list mutation also
tightened the test to name the five hosts literally, committed as 5c40af11).

1. `sandbox_where_label` ignoring the profile's user (always `agent`):
```
thread 'daemon::executor::dispatch_foreground::approved_path_tests::a_sandbox_shell_label_names_the_sandbox' panicked:
assertion `left == right` failed
  left: "agent@sbx-dev:s0"
 right: "dev@sbx-dev:s0"
test result: FAILED. 0 passed; 1 failed
```
2. `shell_label: None` from the background gate again:
```
thread 'daemon::executor::dispatch_background::tests::a_background_command_panel_names_where_it_runs' panicked
test result: FAILED. 0 passed; 1 failed
```
3. `top`'s Working rows leading with the id again:
```
the busy local shell leads with its label: ["s1 · chat:abcd1234 · cargo test · 1m", "s2 · chat:abcd1234 · idle · 1m", "s3 · chat:abcd1234 · idle · 1m"]
test result: FAILED. 0 passed; 1 failed
```
4. `"dhi.io"` dropped from the built-in allow list:
```
assertion `left == right` failed: the allow list is exactly the five built-in hosts, in order:
  left: ["deb.debian.org", "github.com", "**.github.com", "**.githubusercontent.com"]
 right: ["deb.debian.org", "dhi.io", "github.com", "**.github.com", "**.githubusercontent.com"]
```

### Update — 2026-12-24 14:50 (gate + acceptance capture)

```
cargo fmt --all -- --check  → FMT-OK
cargo build                 → Finished `dev` profile … (zero warnings)
cargo clippy --all-targets --all-features -- -D warnings → Finished … (clean)
cargo test                  → lib: 5048 passed, 0 failed, 10 ignored; every
                              integration suite ok (hygiene 16 ok, layering 13 ok)

cargo test --lib --bins -- sandbox_where_label_reads_like_a_host
  a_sandbox_shell_label_names_the_sandbox a_background_command_panel_names_where_it_runs
  shell_list_names_where_each_shell_runs top_rows_name_where_a_shell_runs
  the_builtin_chat_profile_allows_its_hosts | grep -E 'test result: ok. [1-9]' | awk '{s+=$4} END {print s}'
→ 6

cat src/daemon/executor/dispatch_foreground.rs src/daemon/executor/dispatch_foreground_chat.rs \
  | grep -c 'format!("sandbox:{'
→ 0
```
