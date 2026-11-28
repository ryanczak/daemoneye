# Phase 18 — program-notices

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-28
**Depends on:** 17
**Estimated diff:** ~120 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close **issue #13**: a new shell that reports `blocked`, `error` or
`done` over OSC 7501 within about its first 2 s never produces a
`Shell` notice.

`ProgramWatcher::observe` (`src/daemon/program_notices.rs`) treats the
first observation of **any** shell as baseline only.
- **Why it does this.** M38 phase 06 specified it so that a daemon
  restart does not replay states held by the shells it adopts.
- **What goes wrong.** The rule cannot tell a shell that existed when
  the watcher started from one created afterwards. Take a `wait: false`
  job that hits a prompt at once: it is already `blocked` at its first
  2 s probe, and the state is recorded silently. That is exactly when
  nobody is watching the shell.

## Required behaviour

1. **Only the watcher's own first tick is baseline.**
   - Every shell in the first `collect_notices` pass after the watcher
     is created is baseline on its first sight, as today. That includes
     a shell whose probe answered `None` on that pass: its first answered
     probe later is still baseline.
   - After that pass, a shell id that is not in the baseline is a
     **new** shell, and each reportable record it holds (`blocked`,
     `done`, `error`) is news on its first sight.
2. **An empty first tick still counts.** If the daemon starts with no
   shells, the first tick is still the first pass.
   `program_notices_tick` must reach `collect_notices`, or an equivalent
   priming step, even when there are no live shells. Today it returns
   early on `targets.is_empty()`, so a daemon that starts with no shells
   would never prime.
3. **`retain`** still forgets dropped shells. A shell id reused after it
   was dropped is a new shell, so its held states are news once the
   watcher is primed.
4. **Unchanged:**
   - `observe`'s diff after a shell's first sight;
   - `Idle` and `Working` are never news;
   - a `None` probe leaves that shell's baseline untouched;
   - `program_notice`;
   - the 2 s tick.

## Statement of work

**Closed file list:**
- `src/daemon/program_notices.rs`, whose tests are inline (`mod tests`,
  with the `root`, `record` and `probe` helpers);
- this doc.

**Facts you need:**
- **Where priming lives.** `ProgramWatcher` is built with
  `ProgramWatcher::default()` in `program_notices_loop`, and in the
  tests. Keep `Default`. Whether the watcher is primed, and which ids it
  saw on its first pass, belong on the watcher, and `collect_notices`
  updates them.
- **Existing tests stay unprimed.** `watcher_first_sight_is_baseline`
  and `watcher_forgets_a_shell_dropped_by_retain` call `observe` on an
  unprimed watcher, so they keep holding. Do not change them.
- **Each test builds its own watcher.**
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the tests module.

**Edit order:**
1. **Your first tool call is an edit** that adds the three tests below.
   Do this by turn 10.
2. **Run them once, together:**
   `cargo test --lib -- collect_notices_reports_a_new collect_notices_primes collect_notices_keeps_first_tick`
   - It must report **2 failed; 1 passed**. The one that passes is the
     preservation test, `collect_notices_keeps_first_tick_shells_as_baseline`.
   - Paste that run's failure list and its `test result:` line
     verbatim, **into the breakdown entry, in the same edit**.
3. **The fix:** the watcher, `collect_notices`, then the tick's early
   return. Run the same command again: **3 passed**. Then run
   `cargo test --lib program_notices` once; it must report 0 failed.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | Asserts | Today |
|---|---|---|
| `collect_notices_reports_a_new_shell_first_seen_blocked` | pass 1: `s1` idle → no notice. Pass 2: `s1` idle, plus a new `s2` already `blocked` → exactly one notice, for `s2`, with `state` label `blocked`. Pass 3, unchanged → none. | red: pass 2 gives 0 |
| `collect_notices_primes_on_an_empty_first_tick` | pass 1 with no shells (`vec![]`). Pass 2: `s1` first seen `error` → exactly one notice. | red: 0 |
| `collect_notices_keeps_first_tick_shells_as_baseline` | pass 1: `s1` already `blocked`, and `s2` probed `None` → no notice. Pass 2: `s1` still `blocked`, and `s2` answers `done` → no notice. | passes (preservation) |

Each assertion message names the pass and the shell.

## Acceptance criteria

- [ ] **All three tests pass, and the one red run is pasted.** The step-2
      run, `2 failed; 1 passed`, is pasted **as output** copied from its
      tool result and comes before the first production edit. **Paste
      only runs you made**: a run described but not in the session log
      is treated as fabricated.
- [ ] **Mutation runs, each pasted as output.** Each is an edit, then one
      run, then an undo. Run each as
      `cargo test --lib -- <filter> 2>&1 | grep -E 'test result|panicked' -A4`,
      **once**, and paste that output. A run that does not fail as
      stated is pasted as it came out; do not describe it as a failure.
      - **(a)** **Delete** the line that marks the watcher primed after
        its first pass, and add nothing: no placeholder statement such as
        `let _ = …;`; an arm left empty is fine. Run with the filter
        `collect_notices_reports_a_new`; it must fail.
      - **(b)** **Delete** the line that records a first-pass shell whose
        probe was `None`, and add nothing: no placeholder statement such as
        `let _ = …;`; an arm left empty is fine. Run with the filter `collect_notices_keeps_first_tick`; it must fail.
      - Then run `git diff --stat`.
- [ ] **The tick primes with no shells.**
      `grep -c 'if targets.is_empty()' src/daemon/program_notices.rs`
      prints `0`, or the Update Log names the line that primes on an
      empty tick before that return.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-18-program-notices.md); f=src/daemon/program_notices.rs; LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u)`
- [ ] **Counts:** the lib suite reports exactly **3342 passed**
      (3339 + 3).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-18-program-notices.md)`
      names only `src/daemon/program_notices.rs`, this doc, the
      milestone README and the `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls, exactly as:
      - `cargo fmt --all -- --check` (the check form; never `cargo fmt --all`, which rewrites);
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep '^test result:'`.

      Paste **every** `test result:` line that last command prints,
      copied, not summed. A gate that fails and is re-run after a fix is
      pasted with both runs. Never chain a gate into another command.

## Spec

1. **Break down.** Write the three tests and run them (edit-order steps
   1 and 2). Then write a numbered task list and the pasted run into one
   Update Log entry, in one edit. Done when that entry is written.
2. **Implement.** Done when the step-3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation runs, **as output copied from their tool results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list.

## Out of scope

- **The live check** from issue #13's definition of done, where a
  `wait: false` command reporting `blocked` shows under
  `daemoneye notices --follow`. It belongs to the milestone's live
  check, run by the architect.
- **Closing issue #13**, which happens at the push.
- **The notice routes.**

## Update Log

<!-- entries below this line -->
