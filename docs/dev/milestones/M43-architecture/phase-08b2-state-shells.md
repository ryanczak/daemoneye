# Phase 08b2 — state-shells: the daemon's last nine shell-registry reads use `state.shells`; `shell::registry()` becomes test-only

**Milestone:** M43 — Architecture & debt
**Status:** in-progress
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

### Update — 2026-11-30 23:03 (started)

Work on phase 08b2 has begun: status flipped to `in-progress` here and in the
milestone README's phase table.

**Task breakdown:**
1. Add `#[cfg(test)]` to `REGISTRY` / `registry()` in `src/shell/mod.rs` (with the rewritten doc comment); run `cargo build` to enumerate the nine sites.
2. Fix `src/daemon/startup.rs` (`adopt_shells_and_sandboxes` → `ShellRegistry::default()`).
3. Fix `src/daemon/prompt.rs` + `src/daemon/server/ask_helpers.rs` / `ask.rs` (registry parameters on the wrappers and `assemble_ask_prompts_off_runtime`; gate wrappers `#[cfg(test)]`).
4. Fix `src/daemon/server/chat_presence.rs` (two sites → `state.shells`).
5. Fix `src/daemon/program_notices.rs` (registry parameter through `spawn_program_notices_task`, threaded from `startup.rs`).
6. Fix `src/daemon/scheduled.rs` (`run_script_job` gains `shells: &ShellRegistry`; pass `&state` instead if clippy's `too_many_arguments` fires).
7. Update `docs/design/m43-daemon-state.md` §2 and `docs/dev/NEXT.md`.
8. Run the acceptance-criteria greps and the four gates; write the `(evidence)` entry; commit.

<!-- entries appended below this line -->

### Update — 2026-11-30 23:2x (evidence)

All four gates, run once each on the final tree, in four separate tool calls.

**Gate 1 — `cargo fmt --all -- --check`:** clean, no output.

**Gate 2 — `cargo build`:**
```
   Compiling daemoneye v2.14.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 5.31s
```
(The non-test build succeeding is the proof of required behaviour 1: no
production code can name the now-`#[cfg(test)]` `shell::REGISTRY` /
`registry()`.)

**Gate 3 — `cargo clippy --all-targets --all-features -- -D warnings`:**
```
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.17s
```

**Gate 4 — `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`:**
```
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3293 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 140.19s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.43s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.39s
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.64s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```
Lib count stays **3293**; integration stays **45**; isolation stays **13**.
No failures. `tests/layering.rs` green (10 passed).

**Acceptance-criteria greps:**
```
$ grep -n -B2 'static REGISTRY\|pub fn registry()' src/shell/mod.rs | grep -c 'cfg(test)'
2

$ for f in src/daemon/startup.rs src/daemon/prompt.rs src/daemon/program_notices.rs src/daemon/scheduled.rs src/daemon/server/chat_presence.rs; do sed -n '1,/#\[cfg(test)\]/p' $f | grep -c 'shell::registry()'; done | grep -v '^0$'
(no output — all five files count 0)
```
