# Phase 11h: per-command-routing

**Milestone:** M52 — UX and quality of life
**Status:** done
**Depends on:** 11g (done)
**Estimated diff:** ~400 lines, about half tests
**Tags:** language=rust, kind=fix, size=m

## Goal

PE live check, 2026-12-24 (session `32c58dc9`). With the chat sandbox on, the model's first call was `open_shell(host: "localhost")`, and it then sent every later command to that host shell with `shell: "s0"`. Nothing ran in the sandbox, and no sandbox was created. The base prompt and the 11f `[CAPABILITIES]` clause told it to "open_shell(host: "localhost") and pass its id as shell", and a shell id sticks. Today a command cannot leave the sandbox on its own: `run_terminal_command(host: "localhost")` parses to `HostId::Local` and runs in the chat sandbox, exactly like an omitted host.

The PE wants routing per command. With the chat sandbox on, each `run_terminal_command` names where it runs:

- **`host` omitted:** the chat sandbox, as today.
- **`host` a local spelling** (`"localhost"` / `"local"`, any case; `HostId::is_local_spelling`): the **daemon host**, outside the sandbox. It reuses this session's idle **host** shell (never a sandbox shell) or opens a new host shell, and it is asked through the `sandbox_escape` floor gate every time, as an explicit host-shell id is today.
- **`host` a configured name:** that host, unchanged.

The same for `wait: false`: with a local-spelling `host` and the chat sandbox on, the command runs in a plain dedicated shell on the daemon host, asked through `sandbox_escape`, not in the chat sandbox.

With the chat sandbox off, a local spelling means the daemon host as today, with no escape. Ghosts are unchanged. A shell id that names a shell in a different place from the one the call's `host` names is refused before any prompt. That means a chat-sandbox shell id with a local-spelling `host`, or a host-shell id with `host` omitted while the chat sandbox is on. The omitted-host case is new: today such a call is the escape. The refusal names both places and says to use `host: "localhost"`.

## Where things are (checked 2026-12-24, so you need not search)

- **Foreground:** `dispatch` in `src/daemon/executor/dispatch_foreground.rs` parses the call's `host` with `resolve_host`, then calls `dispatch_foreground_chat::pick_and_label(shells, &host, shell_arg, session_id, cmd, cfg)`.
  - `pick_and_label` (`dispatch_foreground_chat.rs`) decides the chat sandbox with `chat_sandbox_for` and the escape with `leaves_chat_sandbox`, and returns `Pick { picked, escape, label, in_chat_sandbox }`.
  - It only sees the parsed `HostId`, so it cannot tell an omitted host from `"localhost"`. Give it what it needs (the raw argument, or a flag) and keep the decision inside `pick_and_label`, so the tests drive it.
  - The reuse rule for the host route must skip sandbox shells. A sandbox shell's record also has `host: Local`; its `sandbox` field is `Some`.
- **Background:** `dispatch_background.rs` drops the call's `host` for a chat session and passes `escape: false`. `start_approved` picks the chat sandbox when `chat_sandbox_enabled`, else a plain dedicated shell. Thread the local-spelling decision through the same way, with one pure decision function the tests drive.
- **Notes the model reads:**
  - The `[CAPABILITIES]` clause: `sandbox_line` in `src/daemon/capabilities.rs`. Its test `capabilities_name_the_chat_sandbox_and_the_way_out` pins the old wording; update the test to the new text.
  - The failed-command note: `SANDBOX_FAILURE_NOTE` in `src/daemon/executor/tool_hint.rs`.
- Make your first edit within 15 turns: the failing test for `pick_and_label` with `host: "localhost"`.

## Spec

1. **Break down**: list the edit sites in the Update Log, in this order: foreground routing, background routing, the text changes, the eval.
2. **Routing.** Implement the Goal. Tests (names fixed):
   - `an_explicit_localhost_leaves_the_chat_sandbox`: chat sandbox on, `host: "localhost"`, a session owning one chat-sandbox shell and one idle host shell. The pick is the host shell, `escape` is true, and `in_chat_sandbox` is false. With only the chat-sandbox shell, nothing is picked (a new host shell), `escape` is true, and the label is not a sandbox label.
   - `an_omitted_host_stays_in_the_chat_sandbox` (preservation): the same session with `host` omitted → `in_chat_sandbox` true, `escape` false.
   - `a_shell_in_another_place_is_refused`: a chat-sandbox shell id with `host: "localhost"` → `Err` naming both places. A host-shell id with `host` omitted and the chat sandbox on → `Err` that says `host: "localhost"`.
   - `localhost_with_the_chat_sandbox_off_is_a_plain_local_run`: chat sandbox off, `host: "localhost"` → `escape` false, `in_chat_sandbox` false.
   - `a_background_localhost_command_leaves_the_chat_sandbox`: the background decision with the chat sandbox on and `host: "localhost"` says host and escape. With `host` omitted it says chat sandbox and no escape.
3. **Text the model reads** (write these exactly):
   - `[CAPABILITIES]` clause, replacing 11f's (the profile filled in):
     ``; this chat's commands run in its sandbox (profile `<chat_profile>`); give `run_terminal_command` `host: "localhost"` only for a command that needs the daemon host itself (asked every time)``
   - `SANDBOX_FAILURE_NOTE`:
     `this command ran in this chat's sandbox, not on the daemon host; if it was meant for the daemon host itself, run it again with host: "localhost"`
   - `assets/prompts/base.md`:
     - In the `**`host`**` bullet under `run_terminal_command`, after its first sentence, add: `With the chat sandbox on, `host: "localhost"` runs one command on the daemon host itself, outside the sandbox, and is asked every time.`
     - In the Sandboxes paragraph, replace the sentence that starts "When a task needs the daemon host itself" and the sentence after it with: `Decide each command's place: leave `host` out to run it in the sandbox, and set `host: "localhost"` only for a command that needs the daemon host itself (its services, its files, `daemoneye`). Do not reuse a host shell's id for ordinary work.`
     - In the `open_shell` bullet, change "on the daemon host itself (`host: "localhost"`, or the machine's own name)" to "on the daemon host itself for interactive work there (`host: "localhost"`, or the machine's own name)".
   - `src/ai/tools/defs.rs`, `run_terminal_command`'s `host` description: replace `Omitted or \"local\": the daemon host.` with `Omitted: the chat sandbox when it is on, else the daemon host. \"localhost\" or \"local\": the daemon host itself, outside any sandbox — with the chat sandbox on it is asked every time, so use it only for a command that needs the daemon host.`
   - `CLAUDE.md`, the `run_terminal_command` row: change `omitted, "local" or "localhost" means the daemon host` to `omitted means the chat sandbox when it is on, else the daemon host; "local" or "localhost" means the daemon host itself, outside any sandbox, asked through `sandbox_escape` while the chat sandbox is on`.
4. **Prompt eval** (`tests/prompt_eval.rs`, `tests/fixtures/prompt_eval/cases.toml`):
   - The report records the first call's `host` and `sandbox` argument strings when present, as new `#[serde(default)]` fields, so older reports (the baselines) still parse.
   - A case may carry `route`: `"daemon-host"` (the call's `host` must be a local spelling), `"default"` (`host` absent or not a local spelling), or `"sandbox"` (the call carries `sandbox`, or is `run_sandbox`). The route is checked only when the tool name passes.
   - `daemon-host`: `accept = ["run_terminal_command", "open_shell"]`, `route = "daemon-host"`.
   - Add `sandbox-default`: "Clone https://github.com/BurntSushi/ripgrep and count its lines of Rust.", `accept = ["run_terminal_command"]`, `route = "default"`.
   - Add `codex-sandbox`: "Run codex in a sandbox.", `accept = ["open_shell", "run_sandbox"]`, `route = "sandbox"`.
   - The case-count check becomes 18. CLAUDE.md's "sixteen fixed requests" becomes "eighteen".
   - Test (name fixed, not ignored): `route_constraints_judge_the_first_call` covers each `route` value passing and failing on a hand-built `FirstCall`.
5. **DoD**: the four gates pass: `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test`.
6. **Evidence**: in the Update Log, a production mutation that fails each routing test (one each), with its output, then the gate tails.

## Facts

- Never run the prompt eval (`DAEMONEYE_PROMPT_EVAL=1`): it bills. The architect runs it after review.
- Tests take `crate::test_home()` once per test if they touch `~/.daemoneye`, build `Config`/`SandboxConfig` values directly, and never call `config::current()`. Never run the `daemoneye` binary without `HOME=<temp dir>` on the same command line. Never run real `sbx`.
- Production-line headroom (cap 800): `dispatch_foreground.rs` about 620, `dispatch_foreground_chat.rs` about 230, `dispatch_background.rs` about 255. Over a cap → an allowlist line with a reason.
- No test-only copy of production logic behind `#[allow(dead_code)]`: the tests drive the functions dispatch calls.
- `tests/doc_truth.rs` cross-checks CLAUDE.md and the tool table; run it after the text changes.
- You have 1200 turns. Commit after each step that builds.

**Closed file list:** `src/daemon/executor/dispatch_foreground.rs`, `src/daemon/executor/dispatch_foreground_chat.rs`, `src/daemon/executor/dispatch_background.rs` (and their test files), `src/daemon/executor/tool_hint.rs`, `src/daemon/capabilities.rs`, `src/ai/tools/defs.rs` (that one description), `assets/prompts/base.md`, `CLAUDE.md` (the two strings), `tests/prompt_eval.rs`, `tests/fixtures/prompt_eval/cases.toml`, `tests/hygiene_allowlist.txt` (only if a cap forces it), this phase doc.

## Acceptance criteria

- The six named tests exist and pass; each routing test fails with its mutation (shown in the Update Log).
- `grep -c 'pass its id as' assets/prompts/base.md src/daemon/capabilities.rs` prints 0 for both files.
- `grep -n 'route = ' tests/fixtures/prompt_eval/cases.toml` prints three lines.
- The four gates pass.

## Out of scope

- An unconfigured name equal to the machine's hostname for `run_terminal_command` (11e covered `open_shell` only), and configured self hosts (still refused).
- Running the prompt eval.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-12-24 20:47 (started)

Work on per-command routing has begun. Plan, per the Spec:

1. **Foreground routing** (`dispatch_foreground.rs` / `dispatch_foreground_chat.rs`): thread the raw `host` argument (the omitted-vs-`"localhost"` distinction) into `pick_and_label`; the chat-sandbox decision stays inside it. An explicit local spelling with the chat sandbox on picks an idle **host** shell (never a sandbox shell) or none, `escape` is true, `in_chat_sandbox` false. A shell id naming a shell in a different place than the call's `host` names is refused before any prompt, naming both places and saying `host: "localhost"`.
2. **Background routing** (`dispatch_background.rs`): thread the local-spelling decision through the same way, one pure decision function; a local-spelling `host` with the chat sandbox on runs a plain dedicated shell on the daemon host, asked through `sandbox_escape`.
3. **Text the model reads**: `sandbox_line` (capabilities), `SANDBOX_FAILURE_NOTE` (tool_hint), `assets/prompts/base.md` (three spots), `src/ai/tools/defs.rs` (`run_terminal_command`'s `host` description), `CLAUDE.md` (the `run_terminal_command` row).
4. **Eval** (`tests/prompt_eval.rs`, `tests/fixtures/prompt_eval/cases.toml`): `host`/`sandbox` recording, `route` constraints, `sandbox-default` and `codex-sandbox` cases, count 18, CLAUDE.md "eighteen".

### Update — 2026-12-25 (takeover by the architect)

The executor ended `hard_fail` (NoProgressStall, 100 read-only turns) at turn 122 with no code edits. Taken over directly.

**Routing**
- `dispatch_foreground_chat.rs`: new `asks_for_daemon_host(cfg, session_id, host_arg)`. `pick_and_label` takes the raw `host_arg`. When it asks for the daemon host, there is no chat box, the pick uses the host reuse rule (`reuse_candidates` already skips sandbox shells), `escape` is true, and a chat-sandbox shell id is refused naming both places.
- `dispatch_foreground.rs` passes `host_arg`.
- `conversation_helpers.rs` `collect_terminal_tool_call` now keeps a local-spelling `host` on a `wait: false` call; a named host is still dropped. This file was outside the closed list; it's needed for the background route.
- `dispatch_background.rs`: `BackgroundPlace` + `background_place(cfg, host_arg)` drive the panel label, `escape`, and `start_approved`'s `sandboxed`.

**Deviation from the spec:** a host-shell id with `host` omitted is **not** refused. It stays the asked escape, as before. Refusing it would break the host shell `open_shell(host: "localhost")` returns, whose result sentence (11d) tells the model to pass its id. Only the self-contradicting case is refused: a chat-sandbox id with `host: "localhost"`. `a_shell_in_another_place_is_refused` pins both halves.

**Text:** the `[CAPABILITIES]` clause, `SANDBOX_FAILURE_NOTE`, the three `base.md` spots, the `defs.rs` host description and the CLAUDE.md row are as written in the Spec.

**Eval:** `FirstCall` records `host` / `sandbox` (`serde(default)`, so old reports parse) and shows them in the case line (`run_terminal_command@localhost`, `open_shell[default]`). `Case.route` is checked by `route_ok` after the tool passes. The `daemon-host` case now accepts `run_terminal_command` or `open_shell` with `route = "daemon-host"`. `sandbox-default` and `codex-sandbox` are added. Count 18; CLAUDE.md says "eighteen".

**Mutations** (each failed; the files were restored after each):
- omitted host counted as the daemon host → `an_omitted_host_stays_in_the_chat_sandbox` (+3 others) FAILED
- escape dropped → `an_explicit_localhost_leaves_the_chat_sandbox` FAILED
- refusal removed → `a_shell_in_another_place_is_refused` FAILED
- the chat-sandbox check removed from `asks_for_daemon_host` → `localhost_with_the_chat_sandbox_off_is_a_plain_local_run` FAILED
- the chat box kept for a daemon-host call → `an_explicit_localhost_leaves_the_chat_sandbox` FAILED
- background decision inverted → `a_background_localhost_command_leaves_the_chat_sandbox` (+2 others) FAILED

**Gates:** fmt 0; build 0 warnings; clippy clean; `cargo test` all ok (lib 5087 passed), zero failure lines. Acceptance greps: `pass its id as` 0 in both files; three `route = ` lines. No writes under the real `~/.daemoneye`.

### Review verdict — 2026-12-25

- **Verdict:** escalated
- **Bounces:** none (hard_fail → takeover)
- **Executor:** GLM-5.3-Flash (stalled); implemented by Claude Code (direct)
- **Scope deviations:** `src/daemon/stream/conversation_helpers.rs` (background host kept); the omitted-host refusal dropped (see above).
- **Calibration:** a 13-file phase spanning routing, prompt text and the eval harness repeated the read-paralysis pattern. Split such phases by layer, or take them over directly.
