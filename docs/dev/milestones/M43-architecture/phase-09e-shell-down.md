# Phase 09e — shell-down: the instance lock, the peer check, `PromptKind` and `ansi` move below `shell`

**Milestone:** M43 — Architecture & debt
**Status:** todo
**Drafted:** 2026-12-01
**Depends on:** phase 09d (done)
**Estimated diff:** about ±150 lines, plus two whole-file moves
**Tags:** language=rust, kind=refactor, size=s

## Goal

Ledger row A1, the first half of the design note's 09e row
([`docs/design/m43-module-layering.md`](../../../design/m43-module-layering.md)
§ 3: "`shell → daemon`: `InstanceLock` → L0 `instance`;
`check_peer_identity` → `util` (or `ipc`); `PromptKind` → `shell`").
The row is split at drafting:
- **09e** (this phase): four small moves. One removes the `process → shell`
  edge. The others take every `shell → daemon` reference except `sbx`.
- **09e2**: the pure `sbx` helpers move to `shell::sbx`. That removes the
  last `shell → daemon` reference.

Every fix is a move, and the old paths keep working through re-exports.
No behaviour changes.

## Facts (pre-verified 2026-12-01 — do not re-derive)

1. **`InstanceLock` → `crate::instance` (new, L0).**
   - `src/daemon/instance.rs` (213 lines, with an inline `mod tests`) has
     no `crate::` reference at all. Move it whole:
     `git mv src/daemon/instance.rs src/instance.rs`.
   - `src/lib.rs` gets `pub mod instance;`.
   - In `src/daemon/mod.rs`, `pub mod instance;` becomes
     `pub use crate::instance;`. Every `crate::daemon::instance::…` path
     keeps working, including the ~25 users in `daemon/`, `cli/` and
     tests.
   - `src/shell/registry.rs` and `src/shell/launch.rs` switch their
     `crate::daemon::instance::…` paths to `crate::instance::…`.
2. **The peer check → `crate::ipc::peer` (new child of `ipc`, L2).**
   - `src/daemon/server/mod.rs` holds `pub(crate) fn peer_euid` and
     `pub(crate) fn check_peer_identity`, with their doc comments.
     `check_peer_identity` uses `crate::util::effective_uid`.
   - Move both, byte for byte, to `src/ipc/peer.rs`. `src/ipc.rs` gets
     `pub mod peer;`.
   - `peer_euid` holds two existing `unsafe` blocks
     (`std::mem::zeroed`, `libc::getsockopt`), each with a `// SAFETY:`
     comment. They move unchanged. This adds no new `unsafe`; the move
     is authorized below.
   - `daemon/server/mod.rs` gets
     `pub(crate) use crate::ipc::peer::{check_peer_identity, peer_euid};`.
     Its own call and its tests, which call both through `super::`, stay
     unchanged.
   - `src/shell/host.rs`'s `use crate::daemon::server::check_peer_identity;`
     becomes `use crate::ipc::peer::check_peer_identity;`.
3. **`PromptKind` → `shell`.**
   - The enum, with its doc comments, is in `src/daemon/utils/sudo.rs`
     (~l.431). It has no `impl` block. Move it to a new
     `src/shell/prompt_kind.rs` (`pub mod prompt_kind;` in
     `src/shell/mod.rs`).
   - `src/shell/mod.rs`'s
     `pub use crate::daemon::utils::PromptKind;` becomes
     `pub use prompt_kind::PromptKind;`.
   - `sudo.rs` gets `pub use crate::shell::PromptKind;`. `daemon::utils`
     glob re-exports `sudo`, so `crate::daemon::utils::PromptKind` keeps
     working for `sudo.rs`'s classifiers and every other user.
4. **`ansi` → `process` (L0).**
   - `src/process.rs` calls `crate::shell::ansi::annotate_ansi`. That is
     the `process → shell` edge.
   - `src/shell/ansi.rs` (218 lines, inline tests) has no `crate::`
     reference. Move it: `git mv src/shell/ansi.rs src/process/ansi.rs`.
   - `src/process.rs` gets `pub(crate) mod ansi;` and calls
     `ansi::annotate_ansi`.
   - In `src/shell/mod.rs`, `pub(crate) mod ansi;` becomes
     `pub(crate) use crate::process::ansi;`, so `crate::shell::ansi::…`
     keeps working.

**The gate.**
- `tests/layering.rs`'s `LAYERS` gains `"instance"` in `foundation` (0).
  The design note's L0 row names it; make no other change to that file.
- `edge process shell` should become "no longer needed: remove it".
  Delete it, and its `# 09e` header if the block empties. Delete only
  lines the gate names.
- `edge shell daemon` **stays**: `sbx` still reaches `daemon` until 09e2.

**Docs (CLAUDE.md).**
- The `src/daemon/instance.rs` Key-files row's path becomes
  `src/instance.rs`, with "(aliased as `daemon::instance`)".
- The invariant that names `src/daemon/instance.rs` gets the new path.
- The `src/shell/ansi.rs` row's path becomes `src/process/ansi.rs`.
- Find them with `grep -n 'instance.rs\|ansi.rs' CLAUDE.md`. Nothing
  else changes.

## Required behaviour

1. `edge process shell` is gone, `cargo test --test layering` passes, and
   no line is added.
2. **Only moves.** Moved items keep their bodies, doc comments and
   `SAFETY` comments byte for byte. No public path breaks.
3. **No test changes and no new test.** The lib count stays **3299**.
4. **Add no new comments.**

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/instance.rs` (moved), `src/lib.rs`, `src/daemon/mod.rs`
- `src/ipc/peer.rs` (new), `src/ipc.rs`, `src/daemon/server/mod.rs`
- `src/shell/prompt_kind.rs` (new), `src/shell/mod.rs`,
  `src/daemon/utils/sudo.rs`
- `src/process/ansi.rs` (moved), `src/process.rs`
- `src/shell/registry.rs`, `src/shell/launch.rs`, `src/shell/host.rs`
- `tests/layering.rs` (the one table name), `tests/layering_allowlist.txt`
  (removals only)
- `CLAUDE.md`, this doc, the milestone README's 09e row, and
  `docs/dev/NEXT.md`

**How to work.** Use the edit tools for every change. **Do not survey;**
the Facts give every site.
- **Edit 1, by turn 3:** run the `git mv` of `instance.rs`, and make the
  `lib.rs` and `daemon/mod.rs` edits. Run `cargo build`.
- **Then do moves 2, 3 and 4 in order.** Run `cargo build` after each.
- **Then:**
  1. edit the gate table, and run
     `cargo test --test layering 2>&1 | tail -20`;
  2. delete the line it names;
  3. do the docs.
- **Make a file edit at least every 10 turns.** If you have read for 8
  turns without editing, make the next edit from the Facts.
- Pass `timeout_secs: 600` to every `cargo` call. Never background a
  command and poll it.
- No `python`/`perl`/`sed -i` rewrites. `git mv` is allowed for the two
  whole-file moves. Never run `git stash`, `git checkout` or `git reset`.
- **The `clippy --fix` hook removes imports that only tests use.** If
  `daemon/server/mod.rs`'s re-export of `peer_euid` is used only by its
  tests, gate that name with `#[cfg(test)]`.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] `test -f src/instance.rs && test -f src/ipc/peer.rs && test -f src/shell/prompt_kind.rs && test -f src/process/ansi.rs && ! test -f src/daemon/instance.rs && ! test -f src/shell/ansi.rs && echo moved`
      prints `moved`.
- [ ] `grep -c '^edge process shell$' tests/layering_allowlist.txt`
      prints `0`.
- [ ] `grep -rn 'daemon::instance\|daemon::server\|daemon::utils::PromptKind' src/shell/`
      prints nothing.
- [ ] `grep -c 'unsafe' src/ipc/peer.rs src/daemon/server/mod.rs` shows
      `src/ipc/peer.rs:2`. Paste it. `daemon/server/mod.rs`'s count is
      what its tests had.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line into an Update Log entry headed
      `### Update — <date> (evidence)`.
      - The lib count stays **3299**.
      - Integration stays 45, isolation 14, and layering 10.
      - If the only failure is
        `a_root_edit_on_a_host_answers_the_password_prompt`:
        1. paste it;
        2. re-run it by its exact name, and paste the result;
        3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when
   `cargo test --test layering` passes with `edge process shell` gone.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into the `(evidence)` Update Log entry.
   Done when that entry is written.

## Authorizations

- The four moves and their re-exports, including moving
  `peer_euid`'s two existing `unsafe` blocks unchanged into
  `src/ipc/peer.rs`.
- `"instance"` in `tests/layering.rs`'s `LAYERS`.
- Deleting the allowlist lines the gate names.

All under ledger A1, the design note's 09e row (2026-11-30).

## Out of scope

- `sbx`, which is 09e2.
- Any other `unsafe` change.

## Update Log

<!-- entries appended below this line -->
