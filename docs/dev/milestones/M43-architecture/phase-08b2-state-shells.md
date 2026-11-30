# Phase 08b2 — state-shells: the daemon's last nine shell-registry reads use `state.shells`; `shell::registry()` becomes test-only

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-11-30
**Depends on:** phase 08b (done)
**Estimated diff:** about ±120 lines in five `src/daemon/` files and
`src/shell/mod.rs`
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A2, the second half of the design note's "08b shells" row
([`docs/design/m43-daemon-state.md`](../../../design/m43-daemon-state.md),
PE decisions D1/D2 2026-11-30).

After 08b, nine production reads of the process-wide
`crate::shell::registry()` remain, all outside the tool executor. This
phase points each one at the daemon's `DaemonState.shells` and then
gates the static and its accessor behind `#[cfg(test)]`. With the gate
in place, `cargo build` (a non-test build) compiles only if no
production code reads the static any more. That compile is the proof.

**The about 66 test uses of `crate::shell::registry()` stay as they are.**
They share one registry within the test binary, exactly as they do today.
Giving each test its own registry is a separate isolation job and is out
of scope.

The refactor **preserves behaviour**. In production, the startup path
already hands the registry it adopts into `DaemonState.shells`. After
this phase, that registry is the only one.

## Facts (pre-verified 2026-11-30; do not re-derive)

The nine production sites:
- **`src/daemon/startup.rs`, in `adopt_shells_and_sandboxes`:**
  `let reg = crate::shell::registry().clone();`. The function returns
  `reg`, and `run_daemon` passes it into `DaemonState::new` as `shells`.
  Change it to `ShellRegistry::default()`; this is the daemon's single
  registry from now on.
- **`src/daemon/prompt.rs`, four sites:**
  - `build_first_turn_prompt(ctx)` and `build_subsequent_turn_prompt(ctx)`
    are wrappers that call their `_in(ctx, crate::shell::registry())`
    forms;
  - the other two sites are `hosts_context_block(crate::shell::registry(), …)`
    (08b added that parameter).
  - The wrappers' only production caller is `assemble_ask_prompts` in
    `src/daemon/server/ask_helpers.rs`. It is reached through
    `assemble_ask_prompts_off_runtime(req, sessions, config, …)`, which
    `ask.rs` calls with the ask context's state in hand (08a2).
    - Give both functions a registry parameter. `off_runtime` moves its
      arguments into a blocking closure, so pass an owned
      `ShellRegistry` (`state.shells.clone()`, a cheap `Arc` clone) where
      `'static` is needed.
    - Call the `_in` forms with it, and thread it to the two
      `hosts_context_block` calls.
    - The wrappers then have only test callers (`prompt.rs`'s own test
      module), so gate them `#[cfg(test)]`.
  - If a wrapper has no caller left, delete it. If only tests call it,
    gate it `#[cfg(test)]`.
- **`src/daemon/server/chat_presence.rs`, two sites:**
  `record_attach_counters(&state, …)` and `handle_chat_attach`'s close
  path. Both already hold `state`, so use `state.shells`.
- **`src/daemon/program_notices.rs`, one site:** `program_notices_loop()`.
  It is spawned by `spawn_program_notices_task(shutdown)`, which
  `startup.rs` calls. Give both functions the registry (`ShellRegistry`
  is a cheap `Arc` clone, so pass `state.shells.clone()`), and have
  `startup.rs` pass it.
- **`src/daemon/scheduled.rs`, one site:** `run_script_job(job,
  host_path, store, config, bus)`. Its caller is
  `run_scheduled_job_inner`, which holds `state` (08a2). Add a
  `shells: &ShellRegistry` parameter.
  - `run_script_job` already has five parameters. If clippy's
    `too_many_arguments` fires (more than 7), pass `&state` in place of
    `store` + `bus` instead of adding an allow.
- **`src/shell/mod.rs`:** `static REGISTRY: OnceLock<ShellRegistry>` and
  `pub fn registry() -> &'static ShellRegistry`. Nothing under
  `src/shell/` itself calls `registry()`.

## Required behaviour

1. **None of the nine production sites calls `crate::shell::registry()`.**
2. **`REGISTRY` and `registry()` are `#[cfg(test)]`.** Rewrite the
   accessor's doc comment to say what it is now: the registry the
   unit tests share; the daemon's lives in `DaemonState.shells`.
3. **No new test.** Rule 2's gate is the proof: a non-test build cannot
   name a `#[cfg(test)]` item.
4. **Docs.** `docs/design/m43-daemon-state.md` § 2 lists
   `shell::REGISTRY` among the kind-A statics. Add "(production use
   removed in 08b/08b2; kept `#[cfg(test)]` for the unit tests)". Leave
   CLAUDE.md alone; no row names the static.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log before you edit it.
- `src/shell/mod.rs`
- `src/daemon/startup.rs`, `prompt.rs`, `program_notices.rs`,
  `scheduled.rs`
- `src/daemon/server/chat_presence.rs`, `ask.rs`, `ask_helpers.rs` (and `ask.rs`'s `#[path]` child, if `assemble_ask_prompts_off_runtime`'s caller lives there)
- `docs/design/m43-daemon-state.md`, this doc, the milestone README's
  08b2 row, and `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey.**
The Facts list is the survey; two earlier runs in this milestone stalled
reading files instead of editing them.
- **Edit 1, by turn 3:** add `#[cfg(test)]` to `REGISTRY` and `registry()`
  in `src/shell/mod.rs`. Run `cargo build`. Its errors are exactly the
  nine sites. Fix them in the order they are listed.
- After each file, run `cargo build` again.
- When it is clean, run `cargo clippy --all-targets --all-features -- -D warnings`.
  Fix what it names, such as a wrapper that is now dead, or an import only
  tests use (gate that one `#[cfg(test)]`).
- Make a file edit at least every 10 turns.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. Never run `git stash`,
  `git checkout` or `git reset`.
- **Add no new comments,** apart from the rewritten accessor doc comment.
- `tests/layering.rs` must stay green.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `grep -n -B2 'static REGISTRY\|pub fn registry()' src/shell/mod.rs | grep -c 'cfg(test)'`
      prints `2`.
- [ ] `for f in src/daemon/startup.rs src/daemon/prompt.rs src/daemon/program_notices.rs src/daemon/scheduled.rs src/daemon/server/chat_presence.rs; do sed -n '1,/#\[cfg(test)\]/p' $f | grep -c 'shell::registry()'; done | grep -v '^0$'`
      prints nothing.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      `cargo build` succeeding is the proof of rule 1. Paste **every** line
      the last command prints into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3293**. Integration stays 45 and isolation
        13.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when `cargo build`
   and `cargo test --no-run` succeed.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- Gating `shell::REGISTRY` / `registry()` behind `#[cfg(test)]` (ledger
  A2; PE decision D1, 2026-11-30).
- Changing the signatures of `spawn_program_notices_task`,
  `program_notices_loop`, `run_script_job` and the prompt wrappers.

## Out of scope

- Per-test shell registries in the unit tests.
- The bus, the alerts, the presence registry and the runs (08c, 08d).

## Update Log

<!-- entries appended below this line -->
