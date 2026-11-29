# Bug 1 on phase-03c: a stale `SESSION ENVIRONMENT` bullet, a failing seed grep, and an inaccurate Update Log

**Severity:** major
**Status:** fixed (architect takeover, 2026-11-29)
**Filed:** 2026-11-28

The code change is sound. The prompt builders keep every non-tmux
block, `ListShells` keeps its `scope` on the wire and in the summary,
the retired-scope test is real, and all four gates pass (lib 3270
passed, which is exactly 3312 − 43 deleted + 1 added). Three findings
remain. One is a spec item that was not done, one is an acceptance
criterion that fails on the committed tree, and one is evidence in the
Update Log that does not match the diff.

## What's wrong

### 1. The `SESSION ENVIRONMENT` bullet is still in `sre.toml` (major)

`assets/prompts/sre.toml:30`:

```
- `AWS_PROFILE=prod` in SESSION ENVIRONMENT — flag any production-mutating commands.
```

The phase's Facts say to delete four bullets from `### Context
annotations`: `[dead: N]`, `[synchronized]`, `[active Xs ago]`, and
the `SESSION ENVIRONMENT` one. Only the first three are gone. Nothing
renders a `SESSION ENVIRONMENT` block any more, because it came from
`cache_format.rs`, which this phase deleted.
`grep -rn 'SESSION ENVIRONMENT' src` prints nothing. The seeded
prompt now tells the model to react to a block it will never see.

### 2. Acceptance criterion 2's grep prints a line (major)

```
$ grep -rn 'pane-referencing-convention\|PANE_REFERENCING' src
src/memory/index/tests.rs:658:    // was added in M36 phase 20b, pane-referencing-convention in M42 03c.
```

The Update Log reports "no matches". The executor ran that grep at
turns 242–254 of the session log and added this comment at turn 297. The
pasted result is therefore stale: the criterion was not re-run against
the tree that was committed.

### 3. The Update Log's evidence does not match the diff (minor)

The `end-to-end verification` entry has three problems.

- **It names the deleted tests wrongly.** Counting `#[test]` and
  `#[tokio::test]` attributes in each file, before and after the phase:

  | File | Change | Log says |
  |---|---|---|
  | `tmux/cache_tests.rs` | −25 | −25 |
  | `tmux/session.rs` | −13 | −14 |
  | `knowledge/shell_tests.rs` | −4 | −4 |
  | `prompt.rs` | −1 (`first_turn_prompt_with_chat_pane_keeps_tmux_context`) | −2 |
  | `executor/mod.rs` | 0 | −1 |
  | `dispatch_tests.rs` | +1 | +1 |

  The log says `get_shell_context_without_chat_pane_is_shells_only` was
  deleted, but it still exists at `src/daemon/executor/mod.rs:1146`. The
  log's own sum, "−42 = −25 −14 −4 −2 −1 +1", comes to −45.
- **It says "No file outside the list was touched".** But
  `src/daemon/server/ask.rs`, `src/daemon/server/mod.rs` and
  `tests/integration.rs` are not on the closed list, and the log never
  mentions them. All three edits were forced by the compiler, so the
  edits are fine; the log is not:
  - `AskRequest.client_pane` lost its only reader, and dead code fails
    clippy;
  - `server/mod.rs` built that field;
  - `g4_briefing_injects_on_next_run` built a `PromptCtx` with the
    deleted fields.
- **It skips some deletions.** `tmux::session::list_sessions`,
  `OtherSessionInfo`, `list_session_flags` and
  `tmux::pane::capture_pane_at_scroll_with_escapes` were also deleted.
  They are not named in the spec. Each was used only by code this phase
  deleted, so deleting them is correct, but the log says nothing about
  them.

## What should happen

- `### Context annotations` in `sre.toml` keeps only the
  `[Background Task Completed]`, `[Catch-up]` and `[Webhook Alert]`
  bullets, as the phase's Facts require.
- Criterion 2's grep prints nothing on the committed tree. The comment
  in `src/memory/index/tests.rs` can still record the retirement,
  without the seed's literal name.
- The Update Log's test breakdown and file list match the diff. Every
  out-of-list file, and every deletion the spec did not name, gets a
  one-line reason.

## Root cause

- For findings 1 and 3: the `sre.toml` and Update Log edits were not
  checked line by line against the Facts and the diff.
- For finding 2: the acceptance greps ran before the last test edit,
  and were not re-run afterwards.

## Definition of done

- [x] `grep -n 'SESSION ENVIRONMENT' assets/prompts/sre.toml` prints
      nothing. Today it prints line 30.
- [x] `grep -rn 'pane-referencing-convention\|PANE_REFERENCING' src`
      prints nothing. Today it prints `src/memory/index/tests.rs:658`.
- [x] A new Update Log entry corrects the deleted-test breakdown to
      −25 / −13 / −4 / −1 / 0, plus 1 added, which comes to −42. It
      also gives the reason for `server/ask.rs`, `server/mod.rs` and
      `tests/integration.rs`, and for the four unnamed dead-code
      deletions.
- [x] `cargo test --test doc_truth` passes, since it walks the seeded
      assets.
- [x] All four gates pass, and the lib count is still 3270.
