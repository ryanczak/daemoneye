# Bug 1 on phase-07b: a failed `/approvals` or `--yolo` reply is drawn as a panel, `ask.rs` keeps a dead config load behind `_`, and the evidence misses three deleted tests

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-19)
**Filed:** 2026-12-19

## What's wrong

Measured at `c6d53753`. The gates are green and both mutations fail their named tests. Four findings, each checked against the tree:

1. **A failure is a panel, not a note line.** Goal 1 says an `Error` reply, another variant or a failed request "becomes one note line". Goal 2 says a `--yolo` failure "becomes one note line". Both paths draw every reply, failures included, as the `approvals` panel:
   - `src/cli/commands/slash.rs:489`: `cmd_approvals` always calls `ctx.renderer.commit_panel("approvals", &lines, false)` on what `approvals_reply_lines` returns, and that function turns `Error`, a foreign variant and `Err` into a `✗ …` line (`slash.rs:493-500`).
   - `src/cli/commands/chat.rs:321-329`: `yolo_panel` does the same, and `chat_loop.rs:403` commits the result as the `approvals` panel. Its doc comment says "becomes one note line instead", which the code does not do.
   - `slash.rs` already has the helper for this: `error_line` (`slash.rs:90`, "The scrollback line for a non-success daemon reply … we name but do not debug-dump") and `render_error` (`slash.rs:97`), which draws it through `note`. The phase wrote that `match` out twice more, in `approvals_reply_lines` and `yolo_panel`. `grep -c 'unexpected reply from daemon'` prints `2` for `slash.rs` and `1` for `chat.rs`.
2. **`ask.rs` keeps a dead config load behind an underscore.** `src/cli/commands/ask.rs:24`: `let _ask_config = Config::load().unwrap_or_default();`. Before the phase, `ask_config` existed only to build `SessionApproval`. Now nothing reads it. The `_` prefix silences `unused_variables`, and `use crate::config::Config;` (`ask.rs:12`) stays only for this line. STANDARDS DoD: no lint-silencing shims. The Update Log's "Notes for review" says "`ask.rs`'s now-unused `ask_config` load was removed with the approval state", which is false.
3. **The new test sits outside the file's test module.** `slash.rs:1040-1041` puts `#[test] fn approvals_reply_lines_render_the_daemons_answer` at the top level, after `mod tests` closes. Its path is `cli::commands::slash::approvals_reply_lines_render_the_daemons_answer`, with no `tests::`. Fact 6 says "Put a new helper's tests in the file's existing test module".
4. **The deleted-test list is incomplete.** `git show c6d53753` removes 22 `#[test]` functions, all in `src/cli/commands/approval.rs`. The Update Log names 19. It omits `summary_counts_each_kind`, `host_approval_lines_list_each_granted_host_with_its_scope` and `approvals_cmd_host_grants_on_off`. All three test only `SessionApproval` (`summary()` and the client's host-grant `/approvals` interpreter), so the deletion itself is correct. Spec step 4 says to generate the list from `git diff`.

## What should happen

- `/approvals`: a `Response::Approvals` reply's `lines` show as the `approvals` panel. An `Error`, another variant or a failed request shows as one note line, drawn the way `note` draws it, with no panel and no `Debug` dump.
- `chat --yolo`: the same split. A failure is one note line before the first prompt, and the chat goes on.
- A non-success reply's line has one wording, `error_line`'s. A failed request (`Err`) names the failure.
- `ask.rs` loads no config it does not use.
- Every new test is inside its file's `#[cfg(test)] mod tests`.
- The Update Log names every test the phase deleted.

## Root cause

1. `approvals_reply_lines` returns one `Vec<String>` for every case, so its caller cannot tell a reply from a failure and draws both as the panel. The existing `error_line` / `render_error` pair was not reused.
2. When the compiler reported `ask_config` unused, the executor renamed it with `_` instead of deleting the load.
3. The test was appended at the end of the file, after the module's closing brace.
4. The list was written from the `approval.rs` test module's first part. The last three tests in that module (lines 930-990 of the deleted file) were missed.

## Definition of done

- [ ] `grep -c 'ask_config' src/cli/commands/ask.rs` prints `0`. Today it prints `1`.
- [ ] `grep -rqE "fn a_failed_approvals_reply_is_a_note_line\b" src/cli/commands || echo missing` prints nothing. Today it prints `missing`. The test pins, for both `/approvals` and `--yolo`, that a `Response::Approvals` reply is the panel with its `lines`, and that `Response::Error`, another variant and an `Err` are each one note line, not a panel.
- [ ] `grep -c 'unexpected reply from daemon' src/cli/commands/slash.rs src/cli/commands/chat.rs` prints `src/cli/commands/slash.rs:1` and `src/cli/commands/chat.rs:0`. Today it prints `2` and `1`.
- [ ] `grep -cE '^(#\[test\]|fn approvals_reply_lines_render_the_daemons_answer)' src/cli/commands/slash.rs` prints `0`. Today it prints `2`. `approvals_reply_lines_render_the_daemons_answer` still exists, inside `mod tests`, and still pins that an `Approvals` reply's lines pass through unchanged.
- [ ] Run from the repo root: `for t in summary_counts_each_kind host_approval_lines_list_each_granted_host_with_its_scope approvals_cmd_host_grants_on_off; do awk '/^## Update Log/{f=1} f' docs/dev/milestones/M51-approvals/phase-07b-approvals-client.md | grep -q "$t" || echo "unlisted: $t"; done` prints nothing. Today it prints three `unlisted:` lines.
- [ ] Mutations 1 and 2 still fail their named tests, and new mutation 3 (a failed request, `Err`, drawn as the `approvals` panel again) makes `a_failed_approvals_reply_is_a_note_line` FAIL.
- [ ] `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
