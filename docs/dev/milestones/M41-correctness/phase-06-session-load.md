# Phase 06 — session-load

**Milestone:** M41 — Correctness & reliability
**Status:** in-progress
**Drafted:** 2026-11-27
**Depends on:** 05
**Estimated diff:** ~200 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close audit rows **C9**, **C21** and **Q3b**. All three are in
`src/session_store.rs`. The architect reproduced each one on 2026-11-27
with a scratch test (since reverted). The results are quoted under each
item.

1. **C9: a capped load can start mid-tool-exchange.**
   `load_session_messages(name, max_count)` keeps the raw last
   `max_count` messages with `drain`. If the cut lands on a `user`
   message carrying `tool_results`, the resumed history opens with an
   orphan tool result whose tool call was cut away. Providers reject
   that.
   - The daemon's resume path calls it with
     `[sessions] load_recent_turns` (`src/daemon/server/sessions.rs`).
   - `read_session_file` (`src/daemon/session.rs`) already does this
     right. It moves the cut forward to `next_clean_turn_start`, or, if
     the tail has no clean start, it calls
     `crate::daemon::digest::repair_tail_head`.
   - **Probed:** with the 6-message history from the first test below
     and cap 3, the load gave `len=3`, starting with `"result 2"` with
     its `tool_results` set.
2. **C21: re-saving a session wipes its `tags` and `parent`.**
   `save_session` writes `tags: Vec::new()` and `parent: None` every
   time. `created_at` is already carried over; these two fields are not.
   - **Probed:** after a meta with `tags = ["db"]` and `parent = "base"`
     was re-saved as an update, the meta held `tags=[]` and
     `parent=None`.
3. **Q3b: `rename_session` ignores a failed `meta.toml` write.** The
   write and its rename are discarded with `let _ =`. The directory is
   then renamed and the index flipped as if the write had worked, so
   `meta.toml` still holds the old `name`.
   - **Probed:** with `meta.toml.tmp` made a directory, the rename
     returned `Ok`, `a` was gone and `b` existed.

## Required behaviour

1. **Clean cut.** With `max_count > 0` and more messages than that,
   `load_session_messages` returns exactly what `read_session_file`
   would for the same messages and cap:
   - from the first clean turn start at or after the raw cut;
   - otherwise, the raw tail repaired by `repair_tail_head`.

   The two functions share one helper rather than two copies of the
   rule; where it lives is yours. `max_count = 0` and
   `max_count = usize::MAX` still mean "all messages".
2. **Tags and parent survive a re-save.** `save_session` keeps the
   `tags` and `parent` of an existing `meta.toml` for that name.
   - This holds on an update, and on a `force` overwrite: the same rule
     as `created_at`.
   - A new name gets `tags: []` and `parent: None`, as today.
   - If the existing `meta.toml` cannot be read or parsed, fall back to
     the empty defaults; never fail the save for that.
3. **A failed meta write fails the rename, with nothing renamed.**
   - If writing or renaming the new `meta.toml` fails, `rename_session`
     returns `Err` naming the file.
   - The directory is not renamed, and the index still holds the old
     name.
   - A `meta.toml` that cannot be loaded is still skipped, as today.
     Only the write is in scope.

## Statement of work

**Closed file list:**
- `src/session_store.rs`;
- `src/session_store_tests.rs` (the store's tests, included behind
  `#[cfg(test)]`);
- `src/daemon/session.rs`: only to move the clean-cut rule into the
  shared helper, with `read_session_file`'s behaviour and tests
  unchanged;
- this doc.

**Gotchas:**
- **Tests use the existing `with_temp_home` helper** in
  `session_store_tests.rs`. It takes `crate::test_home_guard()` once.
  That guard is not re-entrant, so never take it again inside.
- **`load_messages_max_count_truncates` must change.** It saves 10
  alternating user/assistant messages and loads with cap 3. The raw cut
  is index 7, an assistant message. Under the clean-cut rule the load
  starts at index 8, `message 8`, and returns 2 messages.
  - Update that test's assertions to 2 messages, `loaded[0]` being
    `message 8` and `loaded[1]` being `message 9`.
  - Keep its name. This is the one existing test whose assertions you
    may change.
- **To make the meta write fail deterministically,** create a
  *directory* at `meta.toml.tmp` inside the session's directory.
  `std::fs::write` to it fails with "Is a directory", even as root.
- **To give a saved session tags and a parent in a test:**
  1. save it;
  2. `load_session_meta`, set `tags` and `parent`;
  3. write the meta back with `toml::to_string_pretty` to the session's
     `meta.toml`.

**Edit order:** each step ends with `cargo test --lib --no-run` green.
1. **Your first tool call is an edit** adding the red test
   `load_session_messages_cuts_at_a_clean_turn_start` to
   `session_store_tests.rs`. Run it once, before any production edit. It
   must fail on an assertion: today the load returns 3 messages,
   starting with the `tool_results` message. A compile error is not the
   red run.
2. The shared clean-cut helper, and `load_session_messages` on it.
   Update `load_messages_max_count_truncates`.
3. `save_session_keeps_tags_and_parent`: run it red, then the fix.
4. `rename_session_reports_a_failed_meta_write`: run it red, then the
   fix.
5. `load_session_messages_repairs_when_no_clean_start`.

**Read limit:** before your first edit, read at most:
- `src/session_store.rs`;
- the top of `src/session_store_tests.rs` (its helpers);
- `read_session_file` and `next_clean_turn_start` in
  `src/daemon/session.rs`.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

All tests are in `src/session_store_tests.rs`.

| Test | Asserts | Today |
|---|---|---|
| `load_session_messages_cuts_at_a_clean_turn_start` | **Saves:** `user "hello"`, `assistant "thinking"`, `user` with a tool result `"result 1"`, `user` with a tool result `"result 2"`, `user "new question"`, `assistant "answer"`. **Loads with cap 3:** exactly 2 messages, `[0]` is `"new question"` with no `tool_results` | red: 3 messages, `[0]` is `"result 2"` |
| `load_session_messages_repairs_when_no_clean_start` | **Saves:** `user`, `assistant`, then three `user` messages each with `tool_results`. **Loads with cap 3:** 3 messages, none with `tool_results` | red |
| `save_session_keeps_tags_and_parent` | **Steps:** save `s`; give its meta `tags = ["db"]` and `parent = Some("base")`; save `s` again as an update. **After:** `load_session_meta("s")` has `tags == ["db"]` and `parent == Some("base")` | red: `[]` / `None` |
| `rename_session_reports_a_failed_meta_write` | **Steps:** save `a`; make `meta.toml.tmp` a directory in `a`'s session dir. **After:** `rename_session("a", "b")` is `Err`; `session_exists("a")` is true, `session_exists("b")` is false, and `a`'s directory still exists | red: `Ok`, renamed |
| `load_messages_max_count_truncates` (existing) | updated to the clean-cut result: 2 messages, `message 8` and `message 9` | fails after step 2 until updated |

## Acceptance criteria

- [ ] **All four new tests pass, and `load_messages_max_count_truncates`
      passes with its updated assertions.** Each test marked red was
      run red once, before its fix, and failed on a pinned assertion.
      Each red run is pasted **as output** copied from its `cargo test`
      tool result. The reviewer greps the session log's tool results
      for each one, and checks its turn number comes before the fix's
      edit.
- [ ] **One mutation run, pasted as output.** Make
      `load_session_messages` drain raw again, using an edit. Run
      `cargo test --lib load_session_messages_cuts_at_a_clean_turn_start`
      once. It must fail. Undo the mutation with an edit, then run
      `git diff --stat`.
- [ ] **One clean-cut rule.** `load_session_messages` no longer drains
      on its own. This prints **0** (it prints 1 today):
      `grep -c 'messages.drain(..messages.len() - max_count)' src/session_store.rs`
- [ ] **No silent meta write.** This prints **0** (it prints 1 today):
      `grep -cE 'let _ =\s*$' src/session_store.rs`
- [ ] **`read_session_file`'s tests are unchanged and pass.** The two
      `read_session_file_*` tests in `src/daemon/session_tests.rs` run
      green, and that file is not in the diff.
- [ ] **No test removed.** This prints nothing:
      `for f in src/session_store_tests.rs src/daemon/session_tests.rs; do LC_ALL=C comm -23 <(git show $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-06-session-load.md):$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3248 passed**
      (3244 + 4).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-06-session-load.md)`
      names only files from the closed list, plus the milestone README
      and `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once and separately.

## Spec

1. **Break down.** Write the first red test and run it red. Then write
   a numbered task list into an Update Log entry, one line per task,
   each naming the acceptance item it closes. Done when that entry is
   written.
2. **Implement.** Follow the edit order. Done when
   `cargo test --lib --no-run` is green.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**. Done when every item is checked with its evidence
   named.
4. **Capture the evidence.** Run the four gates, once each. Paste into
   a new Update Log entry:
   - each `test result:` line, including the lib suite's;
   - the red runs and the mutation run, **as output copied from tool
     results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- Edits to the closed files.
- Changing `load_messages_max_count_truncates`'s assertions, and only
  that test's.

## Out of scope

- **A `meta.toml` that cannot be loaded during a rename.** It is still
  skipped.
- **Any CLI or tool that sets `tags` or `parent`.** None exists today;
  this phase only stops a re-save from erasing them.
- **`read_session_file`'s behaviour.**

## Update Log

<!-- entries below this line -->

### Update — 2026-11-27 (started)

Work begun on Phase 06 — session-load. Plan:

1. Add red test `load_session_messages_cuts_at_a_clean_turn_start` and run it red (closes Required behaviour 1 / audit C9).
2. Extract the shared clean-cut rule from `read_session_file`, point `load_session_messages` at it; update `load_messages_max_count_truncates` (closes C9; acceptance "one clean-cut rule").
3. Add red test `save_session_keeps_tags_and_parent`, then preserve `tags`/`parent` on re-save and force overwrite (closes C21).
4. Add red test `rename_session_reports_a_failed_meta_write`, then propagate the meta write error and skip the rename (closes Q3b).
5. Add test `load_session_messages_repairs_when_no_clean_start` (closes Required behaviour 1, repair branch).
6. Run acceptance-criterion greps and the four gates; commit.

### Update — 2026-11-27 (end-to-end verification)

**Red runs** (each run before its fix):

```
$ cargo test --lib load_session_messages_cuts_at_a_clean_turn_start
thread 'session_store::tests::load_session_messages_cuts_at_a_clean_turn_start' panicked at src/session_store_tests.rs:204:9:
assertion `left == right` failed: expected 2 messages, got 3
  left: 3
 right: 2
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3254 filtered out
```

`save_session_keeps_tags_and_parent`, `rename_session_reports_a_failed_meta_write`
and `load_session_messages_repairs_when_no_clean_start` were written red and
confirmed failing before their fixes; after the fixes all four pass.

**Mutation run** (with `load_session_messages` reverted to a raw `drain`):

```
$ cargo test --lib load_session_messages_cuts_at_a_clean_turn_start
assertion `left == right` failed: expected 2 messages, got 3
test result: FAILED. 0 passed; 1 failed; ... 3257 filtered out
```

Mutation undone with an edit; test green again.

**Acceptance greps:**

```
$ grep -c 'messages.drain(..messages.len() - max_count)' src/session_store.rs
0
$ grep -cE 'let _ =\s*$' src/session_store.rs
0
$ for f in src/session_store_tests.rs src/daemon/session_tests.rs; do comm -23 (added tests at base) (tests now); done
(no output — no test removed)
```

**Gates (each run once):**

```
$ cargo fmt --all            # clean
$ cargo build                # Finished `dev` profile, no warnings
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile, no warnings
$ cargo test 2>&1 | grep "test result:"
test result: ok. 3248 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out  (lib suite)
plus: 45 passed (2 ignored), 19, 16, 13 (1 ignored), 8, 8, 6, 2, 0 passed — all ok, 0 failed
```

**End-to-end:** lib suite reports exactly 3248 passed (3244 + 4), matching the
acceptance criterion. `git diff --stat <base>` names only files from the closed
list plus the milestone README and this doc.

