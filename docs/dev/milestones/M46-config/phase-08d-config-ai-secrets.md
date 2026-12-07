# Phase 08d — config-ai-secrets: a secret set from chat never passes through the model

**Milestone:** M46 — Configuration management
**Status:** done
**Drafted:** 2026-12-06
**Depends on:** 08c2 (done)
**Estimated diff:** about +600 lines
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-06 — drafted (todo).
- 2026-12-06 — todo → in-progress (dispatched).
- 2026-12-06 — in-progress → done (hard_fail: NoProgressStall after 71 turns with no source edit; architect takeover).

## Goal

This is design § 3.6, "Secrets never pass through the model". It adds
one tool, `set_config_secret(key)`, to the `config` group. The user is
asked for the value with the existing `CredentialPrompt` (echo off; the
reply goes to the daemon, not the model). The daemon:
1. writes the value to `~/.daemoneye/etc/secrets/<name>` with mode
   `0600`;
2. sets the key to `{ file = "~/.daemoneye/etc/secrets/<name>" }`
   through the edit core;
3. reloads.

The model only ever sees the reference. `read_file` refuses everything
under `etc/secrets/`.

## Architecture references

- `docs/design/m46-config.md` § 3.3 (the `Secret` forms; a
  `{ file = … }` source is read at load, `~/` expanded, trailing
  whitespace trimmed) and § 3.6.
- 08c1/08c2: `src/daemon/executor/dispatch_config.rs`. `change_config`
  is the order to follow:
  1. the ghost refusal;
  2. `plan_edit`;
  3. `EditFilePrompt` with `masked_text`, `always_asked: true` and
     `takes_effect`;
  4. `write_config_atomically`;
  5. the reload report.
- **The credential round trip:**
  `src/daemon/executor/shell_exec_auth.rs::credential_round_trip`. It
  sends `Response::CredentialPrompt { id, prompt }`, reads
  `Request::CredentialResponse { id, credential }` under the prompt
  timeout, and returns `PromptReply::Send(Zeroizing<Vec<u8>>)`, with a
  trailing newline appended, or `PromptReply::GiveUp(reason)`. EOF, the
  case where nobody is attached, is a `GiveUp`.
  - Reuse it: widen its visibility within `daemon::executor`, or move
    it next to `file_ops::await_edit_file_response`, which is shared
    the same way.
  - Strip the newline it appends before writing.
- **The secret paths:** `config::schema::secret_paths()`, whose patterns
  use `*` for any one segment:
  - `models.*.api_key`
  - `webhook.secret`
  - `mcp.servers.*.http.bearer_token`
  - `mcp.servers.*.http.headers.*`
- **The read block:** `file_ops::is_blocked_secret_path` (`file_ops/mod.rs`).
  `read_file` calls it first.

## Current state (what you cannot cheaply derive)

- **There is no `etc/secrets/` directory yet,** and no path constructor
  for it.
  - Add `secrets_dir()` beside `config_dir()` / `prompts_dir()` in
    `src/config/load.rs`.
  - The M6 path-audit gate (`src/config/path_audit.rs`,
    `src/config/lifecycle.rs`) may ask for a lifecycle entry for the
    new path. Add what it names.
  - Create the directory with mode `0700` when the first secret is
    written. `ensure_dirs` need not create it.
- **The file name** is the key as given, with every character outside
  `[A-Za-z0-9._-]` replaced by `_`. For example,
  `mcp.servers.gh.http.headers.Authorization` stays as it is.
  - A `..` or a leading `.` must never escape the directory. The
    replacement makes `/` impossible.
  - Refuse a name that is empty, or `.` / `..`, after the replacement.
- **`Secret::from_file` trims trailing whitespace,** so write the value
  with no newline.
  - An empty value (the user pressed Enter) is a cancel: nothing is
    written.
- **Gotchas:**
  - Every test holds `crate::test_home()` for its whole body. No test
    may write under the real `~/.daemoneye`.
  - The value is `Zeroizing` from the reply to the write. It never
    appears in a result, a log line, an event, a `Debug` print or a
    test-failure message: assert on its absence, never print it.
  - A test reply stream for an approved flow carries two lines, the
    `EditFileResponse` and then the `CredentialResponse`, both
    serialised from `Request`. Look at how `Credential` deserialises.

## Required behaviour

1. **`set_config_secret(key)`**
   - It is a Write tool in group `config`, in `APPROVAL_GATED_TOOLS`.
     Its `ConfigCall::SetConfigSecret { key }` is plumbed like 08c1's
     four tools.
   - In order:
     1. **A ghost is refused** with the 08c1 wording, before any read.
     2. **`key` must match a `secret_paths()` pattern.** Otherwise it
        returns `Error: <key> is not a secret — use set_config.` with
        no prompt.
     3. **Plan** `Edit::Set { key, value: "{ file = \"~/.daemoneye/etc/secrets/<name>\" }" }`
        through `plan_edit`. A refusal returns as in `set_config`, with
        no prompt.
     4. **If the diff is non-empty,** send the `EditFilePrompt` (masked,
        `always_asked: true`, `takes_effect` from the plan) and await
        it. A denial returns, and nothing is written.
        - An empty diff means the key already names this file, so the
          call rotates the value. It skips straight to the credential
          prompt.
     5. **The credential prompt** names the key and the file and says
        the value is not shown to the AI. A `GiveUp` or an empty value
        returns `cancelled — nothing was written` and writes nothing.
     6. **Write the secret file** atomically: a temp file in
        `secrets_dir()` with mode `0600`, then a rename. The directory
        gets mode `0700`. A failure returns the error, naming the path
        but never the value.
     7. **If the diff is non-empty,** call `write_config_atomically`.
        If it fails after a *new* secret file was written, remove that
        file again.
     8. **Log one `config_secret_set` event** (`session`, `key`), never
        the value.
     9. **Return** `Stored the secret for <key> in ~/.daemoneye/etc/secrets/<name>.`,
        the `takes effect:` line, and the reload report.
2. **`read_file` refuses every path under `~/.daemoneye/etc/secrets/`.**
   Resolved paths count, so a symlink to the directory is also
   refused. The refusal names the directory.
3. **`sre.toml`:** the `config` group paragraph says that a secret
   (an API key, a token, a webhook secret) is set with
   `set_config_secret`, where the user types the value into a hidden
   prompt. The paragraph also says:
   - never ask the user to paste a secret into the chat;
   - `{ env = "NAME" }` stays an option through `set_config`.
4. **Docs** (the tool tables only):
   - the CLAUDE.md row and the count line, `52 tools: 31 core + 21 deferred`;
   - the CLAUDE.md `read_file` row, which gains the `etc/secrets/`
     block;
   - README's `config` Deferred row, with `set_config_secret` **⚠**,
     and the three prose numbers;
   - `src/ai/tools/dispatch_tests.rs`'s pinned tool-table numbers and
     lists (total, deferred, Write count, the deferred-group list, the
     sample args).

## Scope

**Closed file list** (log a reason in the Update Log before touching
any other file):
- `src/ai/types/pending.rs`, `pending_wire.rs`, `pending_summary.rs`
- `src/ai/tools/defs.rs`, `dispatch.rs`, `args.rs`, `dispatch_tests.rs`
- `src/daemon/executor/dispatch_config.rs`, `dispatch_config_tests.rs`,
  and a new child `dispatch_config_secret.rs` (and its tests) if you
  split the secret flow out
- `src/daemon/executor/shell_exec_auth.rs` (visibility only) or the
  file it moves to
- `src/daemon/executor/file_ops/mod.rs`, `read.rs`, `read_tests.rs`
- `src/config/load.rs`, and `src/config/path_audit.rs` /
  `src/config/lifecycle.rs` only as their gate asks
- `assets/prompts/sre.toml`, `CLAUDE.md` and `README.md` (the rows and
  counts in Required behaviour 4 only)
- this phase doc (Update Log, task breakdown)

**Edit order** (make your first edit by turn 30):
1. `ConfigCall::SetConfigSecret` and its plumbing, so the crate builds.
2. `secrets_dir()` and the file-name rule, with unit tests.
3. The flow, with its tests.
4. The `read_file` block, with its test.
5. The defs, the gate list, `dispatch_tests.rs` and the docs, until
   `tests/doc_truth.rs` passes.
6. The gates.

## Acceptance criteria

1. `cargo test --lib -- dispatch_config` passes, with tests showing:
   - **approved flow:** one `EditFilePrompt` then one
     `CredentialPrompt`; afterwards:
     - the secret file holds exactly the typed value, has mode `0600`,
       and its directory has mode `0700`;
     - `config.toml` holds the `{ file = … }` reference;
     - the result and every frame lack the value;
   - **a non-secret key** (`webhook.port`): refused, no frame;
   - **a ghost:** refused, no frame, nothing written;
   - **a denied edit:** no `CredentialPrompt`, no secret file, and the
     config is byte-identical;
   - **an empty credential:** `cancelled`, no secret file, and the
     config is byte-identical;
   - **rotation** (the key already names the file): no
     `EditFilePrompt`, one `CredentialPrompt`, and the file holds the
     new value;
   - **the file name rule:** a header key with `/` or `..` in it stays
     inside `secrets_dir()`.
2. `cargo test --lib -- file_ops` passes, including a test that
   `read_file` of a file under `etc/secrets/` is refused.
3. `cargo test --test doc_truth` and `cargo test --lib -- ai::tools`
   pass, and `grep -c '52 tools: 31 core + 21 deferred' CLAUDE.md`
   prints `1`.
4. `grep -c set_config_secret assets/prompts/sre.toml` prints at least
   `1`.
5. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/*allowlist* src/main.rs src/ipc.rs src/ipc_types.rs`
   prints nothing.
6. **Real-HOME check:**
   `touch /tmp/de-08d-marker; cargo test; find ~/.daemoneye/etc ~/.daemoneye/agents -newer /tmp/de-08d-marker`
   prints nothing, and `ls ~/.daemoneye/etc/secrets 2>&1` reports no
   such directory.
7. The four gates pass: `cargo fmt --all -- --check`, `cargo build`,
   `cargo clippy --all-targets --all-features -- -D warnings` and
   `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.

## Test plan

- `dispatch_config` tests drive `StreamClient` over a two-line reply
  stream, as 08c1's tests do with one.
- `read_tests.rs` adds the `etc/secrets/` refusal.

## Authorizations

- CLAUDE.md and README.md: the rows and counts named above only.
- No IPC change: `CredentialPrompt` and `EditFilePrompt` exist. No new
  dependencies (`zeroize` is already one).

## Out of scope

- A CLI `daemoneye config set-secret` (a hidden-input read in the
  terminal). It is a follow-up, not this phase.
- Masking a stored secret's value in shell output.
- The self-restart (08e/08f).

## Spec

1. **Break down** — read this doc, `dispatch_config.rs`,
   `credential_round_trip` in `shell_exec_auth.rs`, and
   `is_blocked_secret_path` in `file_ops/mod.rs`; write a task
   breakdown into the Update Log.
2. **Implement** — Required behaviour 1–4, in the edit order above.
3. **DoD** — the four gates and acceptance criteria 1–7.
4. **Evidence** — paste each criterion's command and its output (the
   `test result:` line for test runs) into the Update Log.

You have up to 1200 turns; use them efficiently. Read the scoping
hints first and widen only if you must, logging why.

## Update Log

### Update — 2026-12-06 16:36 (started)

Work on phase 08d has begun: status flipped to in-progress, README phase-table row updated.

**Task breakdown:**

1. Read the referenced code: `dispatch_config.rs` (change_config flow),
   `credential_round_trip` in `shell_exec_auth.rs`,
   `is_blocked_secret_path` in `file_ops/mod.rs`, `secret_paths()` in
   `config/schema.rs`, `plan_edit` / `write_config_atomically`,
   pending/wire/summary plumbing from 08c1.
2. Plumbing: `ConfigCall::SetConfigSecret { key }` in
   `src/ai/types/pending.rs` (and wire/summary), args parsing in
   `src/ai/tools/args.rs`, dispatch arm in `src/ai/tools/dispatch.rs`,
   so the crate builds.
3. `secrets_dir()` in `src/config/load.rs` beside `config_dir()` /
   `prompts_dir()`; the file-name sanitisation rule
   (`[A-Za-z0-9._-]` else `_`, refuse empty/`.`/`..`), with unit tests;
   add whatever `path_audit`/`lifecycle` gate asks for.
4. Widen `credential_round_trip` visibility within `daemon::executor`
   (or move it beside `await_edit_file_response`).
5. The flow in `dispatch_config.rs` (or a new
   `dispatch_config_secret.rs`): ghost refusal → secret-path check →
   `plan_edit` → EditFilePrompt (masked, always_asked, takes_effect) if
   diff non-empty → credential round trip → atomic secret write
   (0600 file, 0700 dir) → `write_config_atomically` (removing a newly
   written secret file on failure) → `config_secret_set` event →
   result line. Rotation path skips the edit prompt.
6. `read_file` block: refuse every path under
   `~/.daemoneye/etc/secrets/` (resolved), naming the directory; test
   in `read_tests.rs`.
7. Tool defs, `APPROVAL_GATED_TOOLS`, `dispatch_tests.rs` pinned
   numbers, `sre.toml` config paragraph, CLAUDE.md rows/counts
   (`52 tools: 31 core + 21 deferred`), README row and prose numbers,
   until `doc_truth` passes.
8. DoD: fmt/build/clippy/test gates, acceptance criteria 1–7 with
   evidence pasted here.

### Update — 2026-12-06 (escalation)

**Lever:** session takeover (assist 1 of 3). The run ended `hard_fail`
(`NoProgressStall`, 60 consecutive read-only turns, 71 turns). It
wrote only the task breakdown and the status flip. The architect
implemented the phase directly.

### Update — 2026-12-06 (review: takeover, done)

- **`ConfigCall::SetConfigSecret { key }`** is plumbed like 08c1's
  tools. `set_config_secret` is a Write tool in group `config` and in
  `APPROVAL_GATED_TOOLS`.
- **`src/daemon/executor/dispatch_config_secret.rs`** is a child of
  `dispatch_config.rs`. `change_config` was split into shared helpers
  (`read_current`, `plan_or_refusal`, `refusal_text`, `ask_edit`,
  `applied_text`, `GHOST_REFUSAL`), which both flows use. The flow
  runs in this order:
  1. a ghost is refused;
  2. a key that matches no `secret_paths()` pattern is refused;
  3. `secret_file_name` maps every character outside `[A-Za-z0-9._-]`
     to `_` and refuses an empty name, `.` or `..`;
  4. the plan;
  5. `ask_edit`, unless the diff is empty, which means a rotation;
  6. `credential_round_trip`; a `GiveUp` or an empty value cancels;
  7. the `0600` file in a `0700` directory, written atomically through
     a temp file and a rename;
  8. a **strict** re-plan, then `write_config_atomically`, removing a
     newly written file on either failure;
  9. the `config_secret_set` event (`session`, `key`);
  10. `applied_text`.
- **Deviation (logged): a pending-file allowance in the edit core.**
  `Secret::from_file` reads the file when the config is checked, so a
  plan of `{ file = "<not yet written>" }` is refused by its own
  missing file. The spec's ordering (the panel before the value) cannot
  check that plan. `config::edit::plan_edit_with_pending_secret_file`
  forgives only the error `cannot read secret file \`<that path>\``.
  Once the file exists, the flow re-plans strictly with `plan_edit`, so
  no other error can pass. A new `edit_tests.rs` test pins that the
  allowance covers only the named file.
- **`read_file` refuses everything under `etc/secrets/`.** The check
  runs on the resolved path, so a symlink is refused too, and the
  refusal names the directory.
- **Files outside the closed list:**
  - `src/config/edit.rs` and `edit_tests.rs`, for the allowance above;
  - `src/daemon/executor/shell_exec.rs`, which re-exports
    `credential_round_trip`;
  - `src/config/path_audit.rs`, where the inventory and the constructor
    list gain `etc/secrets` / `secrets_dir`. The path-audit gate asked
    for it because `sre.toml` names `etc/secrets/`.
- **A flake, not a regression.** The first full `cargo test` failed
  `tests/isolation.rs::daemon_webhook_returns_200`: the harness
  released its ephemeral webhook port and something else bound it
  first ("failed to bind the webhook listener"). The file then passed
  3 runs in a row, and the full rerun was clean.
- **Evidence:**
  1. `cargo test --lib -- dispatch_config` gave
     `test result: ok. 16 passed; 0 failed`: 6 new tests for the
     approved flow, a non-secret key and a ghost, a denied edit, an
     empty value, a rotation, and the file-name rule.
  2. `cargo test --lib -- file_ops` gave
     `test result: ok. 94 passed; 0 failed; 4 ignored`, including
     `read_file_refuses_the_secrets_directory`.
  3. `cargo test --test doc_truth` gave 14 passed, and
     `cargo test --lib -- ai::tools` gave 61 passed.
     `grep -c '52 tools: 31 core + 21 deferred' CLAUDE.md` printed `1`.
  4. `grep -c set_config_secret assets/prompts/sre.toml` printed `1`.
  5. The preservation diff-stat printed nothing.
  6. The real-HOME `find -newer /tmp/de-08d-marker` printed nothing, and
     `ls ~/.daemoneye/etc/secrets` gave "No such file or directory".
  7. Gates:
     - `cargo fmt --all -- --check` is clean;
     - clippy with `-D warnings` is clean;
     - `cargo test` exits 0, with 16 `test result: ok` and no `FAILED`;
     - `pgrep` printed nothing.
