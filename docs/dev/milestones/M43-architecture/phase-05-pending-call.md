# Phase 05 — pending-call: `id` and `thought_signature` live once, on a `PendingCall` struct wrapping a `CallKind`

**Milestone:** M43 — Architecture & debt
**Status:** done
**Drafted:** 2026-11-29
**Depends on:** phase 04b (done)
**Executor:** Claude Code (architect, direct). PE decision, 2026-11-29: the
mechanical lift touches about 475 references in 31 files, and none of them
compiles until all of them change, so the architect takes it. Phase 05b
goes to the executor.
**Tags:** language=rust, kind=refactor, size=l

## Goal

This is ledger row A6, the first half.

**Today:**
- `PendingCall` is an enum of 45 tool variants, and every one carries
  `id: String` and `thought_signature: Option<String>`.
- Reading either field needs the 45-arm `pending_field!` macro, and
  `thought_signature` appears 121 times in `pending.rs`.
- `Background` also carries `_credential: Option<String>`, which nothing
  reads.

**After this phase:**
- `pub struct PendingCall { pub id: String, pub thought_signature: Option<String>, pub kind: CallKind }`.
- `CallKind` is the enum, and its variants carry only their own
  arguments.
- `pending_field!` and `_credential` are gone.
- **Behaviour is unchanged:** every test passes at the same count, and no
  model-facing string changes (M43 decision 4).

`route` matching once, through per-family sub-enums, is phase 05b.

## Spec

1. **The types** (`src/ai/types/pending.rs`):
   - The enum is renamed `CallKind`, and its variants lose `id`,
     `thought_signature` and `_credential`.
   - `PendingCall` becomes the struct above, with `#[derive(Debug)]`.
   - `id()` and `thought_signature()` read the struct fields.
   - `tool_name()` and `should_emit_tool_feedback()` match `self.kind`.
   - `pending_field!` is deleted.
2. **Every site:**
   - A construct becomes `PendingCall { id, thought_signature, kind: CallKind::X { … } }`.
   - A match reads `.kind`, and an arm that used the variant's `id` reads
     the struct's.
3. **Docs** describe the new shape:
   - CLAUDE.md's `src/ai/types/` row;
   - step 1 of CLAUDE.md's tool checklist;
   - step 1 of AGENTS.md's tool checklist.

## Acceptance criteria

- [ ] `grep -c 'pending_field' src/ai/types/pending.rs` prints `0`.
- [ ] `grep -rn '_credential' src/ai` prints nothing.
- [ ] `grep -c 'thought_signature' src/ai/types/pending.rs` prints 10 or
      fewer: the struct field and its accessor, plus tests. *(Amended at
      the takeover, see the Update Log: counted over the production lines
      before `#[cfg(test)]`, since the test fixtures now build struct
      literals.)*
- [ ] `grep -rnE 'PendingCall::[A-Z]' src` prints nothing. Every variant
      path is `CallKind::`.
- [ ] `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'` prints
      the same as before the phase, and the full suite passes.
- [ ] `git diff` touches no `format!`/string literal that reaches the
      model, apart from paths renamed in code.
- [ ] All four gates pass.

## Update Log

<!-- entries appended below this line -->

### 2026-11-29 — takeover (architect, direct; PE decision 2026-11-29)

**Method.** A brace-aware rewrite script (job tmp `lift_pending.py`) ran in a
scratch worktree detached at 1bba1afa: every `PendingCall::X { … }` became
`CallKind::X { … }` with `id`, `thought_signature` and `_credential`
dropped; a construct site was wrapped as `PendingCall { id,
thought_signature, kind: CallKind::X { … } }`, a pattern site left bare.
The compiler drove the rest (257 errors at the first `cargo check`):

- every scrutinee is a reference, so `match call {` / `match self {` became
  `match &call.kind {` / `match &self.kind {`, and `matches!(call, …)`
  became `matches!(call.kind, …)`;
- the 19 pattern arms that bound the variant's `id` (and the one that bound
  `thought_signature`) read the struct's: each family `dispatch` binds
  `let id = &call.id;` (`call_id` in `dispatch_schedule.rs`) before its
  match, and the tests destructure `PendingCall { id, kind: CallKind::X {
  .. }, .. }`;
- the eleven family fallbacks `other => bail!("{} …", other.tool_name())`
  became `_ => bail!("{} …", call.tool_name())` — the same text, since
  `tool_name` moved to the struct;
- `impl_tool_args!` builds the struct; `CallKind` is re-exported from
  `crate::ai` and imported where used (test-only imports inside the test
  modules); `tests/integration.rs`'s two `SpawnGhost` fixtures wrapped.

The commit was rebased onto the post-04b master (bac42330, clean) and
cherry-picked as b65abb10 once 04b was approved.

**Acceptance.**

```
$ grep -c 'pending_field' src/ai/types/pending.rs
0
$ grep -rn '_credential' src/ai
src/ai/filter.rs:508:    fn url_without_credentials_not_masked() {
src/ai/types/pending.rs:952:    fn to_tool_call_background_omits_credential_when_absent() {
$ grep -rnE 'PendingCall::[A-Z]' src tests | wc -l
0
```

The two `_credential` hits are test names containing `_credentials` /
`_credential_when_absent`, not the field; no `_credential:` remains.
`thought_signature` in `pending.rs`: 121 before; 3 production lines after
(the field and the accessor's two lines, before `#[cfg(test)]` at line
402), 77 in all — the test fixtures now build `PendingCall { …,
thought_signature: None, kind: … }` literals. The criterion as drafted
(≤ 10 over the whole file) did not foresee the literals; amended above.
No model-facing string changed: the only string edits are panic texts in
tests renamed `PendingCall::X` → `CallKind::X`, and the fallback `bail!`
texts are unchanged.

**Count.** `cargo test --lib -- --list 2>/dev/null | grep -c ': test$'`:
3290 before (at 1bba1afa, in the worktree, after the lift), 3293 on master
after the cherry-pick — 04b's +3, the lift's +0.

**Gates** (master at b65abb10, four separate calls):

```
$ cargo fmt --all -- --check
fmt rc=0
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 19.88s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3283 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 140.77s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.25s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.41s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.77s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

Diff: 35 files, +1204 / −1057. rustfmt spreads the wrapped constructs, so
the line count rises although the type shrinks. Awaiting an independent
(Opus) review.

### Review verdict — 2026-11-29

- **Verdict:** approved_first_try
- **Bounces:** none
- **Executor:** Claude Code (direct). The architect did the work as a
  planned takeover on the PE's decision of 2026-11-29. An independent Opus
  review audited the diff (f5b216cb..b65abb10). No session log was involved.
- **Scope deviations:** none. The review checked these points:
  - Every arm that bound the variant's `id` now reads `&call.id`. The type
    is the same `&String`, and no dispatch function had an outer `id` that
    the new `let id` could shadow.
  - The eleven `other => bail!(…, other.tool_name())` fallbacks became
    `_ => bail!(…, call.tool_name())`. `other` was the whole call, so the
    text is identical.
  - `to_tool_call` still emits `self.id()` and `self.thought_signature()`,
    and its argument JSON arms are unchanged apart from the path.
    `Background` never serialized `_credential`.
  - The `id:` and `thought_signature:` values in every construct site are
    unchanged in every touched file. The only differences are the 45
    removed field declarations and `dispatch_schedule.rs`'s three
    `id: call_id` bindings, which became one `let call_id`.
  - No `assert` line changed. The only changed test strings are the
    `PendingCall::X` to `CallKind::X` renames in `panic!` messages.
  - The test-name sets in `src` and `tests` are identical at f5b216cb and
    b65abb10 (3295 + 118 test attributes). `--lib --list` prints 3293.
  - No production string literal changed.
  - The diff adds no unwrap, expect, `#[allow]` or unsafe outside tests.
- **Nits (not bounced):**
  1. `CLAUDE.md:90`, the `dispatch_*.rs` row, still says each family
     `dispatch` "matches its family's `PendingCall` variants". These are now
     `CallKind` variants. Phase 05b rewrites that row anyway.
  2. The `_credential` criterion's grep cannot print nothing.
     `src/ai/filter.rs:508` `url_without_credentials_not_masked`, which
     predates this phase, and the test name
     `to_tool_call_background_omits_credential_when_absent` both match it.
     The Update Log explains the two hits, and no `_credential:` field
     remains. Anchor such greps on the field form (`_credential:`).
  3. The header said `in-review`, while WORKFLOW.md's vocabulary is
     `review`.
- **Amended criterion:** acceptable. The amendment changed the
  `thought_signature` ≤ 10 count from the whole file to production lines
  only. The criterion's intent was to remove the 45 per-variant fields and
  the macro. That intent is met: 3 production lines remain, the field and
  the accessor. The other 74 hits are `thought_signature: None` in
  struct-literal test fixtures, which the drafted count did not foresee.
  The amendment is logged and its reason is stated.
- **Calibration:** a count criterion over a file whose test fixtures build
  the type must scope itself to production lines at drafting.

