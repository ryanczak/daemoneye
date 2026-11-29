# Phase 03f — tmux client move: `src/tmux/` is deleted

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 03e (done)
**Estimated diff:** about ±600 lines, moves only (net ≈ 0)
**Tags:** language=rust, kind=refactor, size=s

## Goal

This is the last code phase of the tmux removal. See milestone decision
6 and [`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md) § 4
and § 8 item 2.

The daemon no longer uses tmux. What remains in `src/tmux/` is either
chat-client code that uses tmux **as the terminal it runs in**, or code
that is not tmux-specific at all. This phase moves both to where they
belong, then deletes `src/tmux/`. Nothing changes behaviour.

1. **Client helpers → `src/cli/tmux_client.rs`** (new, a module of
   `src/cli/mod.rs`). Everything in `src/tmux/pane.rs` and
   `src/tmux/session.rs` moves there, with its tests:
   - `query_pane_width`;
   - `session_name_from_tmux_env` and `current_session_name`;
   - `client_supports_rgb` and its private helpers
     (`termfeatures_have_rgb`, `infocmp_args`, `terminfo_advertises_rgb`);
   - `set_pane_passthrough`, `unset_pane_passthrough` and
     `pane_option_argv`.

   Two inline tmux calls in the CLI join them, so that **every
   production `Command::new("tmux")` lives in that one file**:
   - **`wait_for_tmux_attachment`** (`src/cli/commands/chat_loop.rs:16–35`)
     moves whole, as `pub(crate) async fn wait_for_tmux_attachment`.
     `chat_loop.rs` calls it from there.
   - **The transcript viewer's `y` copy** (`src/cli/viewer.rs:~139–158`)
     moves too. The `tmux load-buffer -w -` child spawn and stdin write
     become `pub(crate) fn tmux_load_buffer(text: &str) -> bool` (or
     whatever return the call site already uses), and `viewer.rs` calls
     it. The viewer's key handling and messages stay in `viewer.rs`.
2. **`src/tmux/ansi.rs` → `src/shell/ansi.rs`**, a module of
   `src/shell/mod.rs`. PTY output uses it through `src/process.rs:4`
   (`annotate_ansi`), and it sits beside `src/shell/status.rs`. Move the
   file unchanged, tests included. Update `process.rs:4` to
   `crate::shell::ansi::annotate_ansi`.
3. **Delete `src/tmux/`** (`mod.rs`, plus the now-empty `pane.rs` and
   `session.rs`), and the `pub(crate) mod tmux;` line in `src/lib.rs:27`.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **Every caller outside `src/tmux/`**, as of drafting. Phase 03e may
  have removed the `ask.rs` ones:
  - `src/process.rs:4`: `annotate_ansi`.
  - `src/cli/program_status_emit.rs:281, 300`: the passthrough helpers.
  - `src/cli/program_status_emit_tests.rs:147, 174, 260, 280`: the same.
  - `src/cli/palette.rs:88`: `client_supports_rgb`.
  - `src/cli/commands/chat.rs:102, 106, 125`: `current_session_name` and
    `query_pane_width`.
  - `src/cli/commands/ask.rs:51, 122`: `current_session_name`, if still
    present.
- **Use `git mv` for `ansi.rs`**, so the history follows the file.
- **Visibility:** the helpers are `pub fn` today. In `cli/tmux_client.rs`
  they can be `pub(crate)`. Keep them `pub` if a `tests/` file needs one
  (check with grep).
- **`tests/tmux_read_only.rs`** scans all of `src/`, so it keeps working
  unchanged. It must still pass: the moved code makes only read calls,
  plus the passthrough `set`, which it already allows.

## Required behaviour

- No behaviour change. Every moved function's body and every moved test
  is unchanged; only paths and `use` lines change.
- The lib suite's passed count is **exactly** 3264 (the count
  after phase 03e). Moved tests still run.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
note why in the Update Log before editing it.
- `src/tmux/mod.rs`, `pane.rs`, `session.rs`: deleted.
- `src/tmux/ansi.rs` → `src/shell/ansi.rs`, and `src/shell/mod.rs`.
- `src/cli/tmux_client.rs` (new) and `src/cli/mod.rs`.
- `src/lib.rs`, `src/process.rs`, `src/cli/palette.rs`,
  `src/cli/program_status_emit.rs`, `src/cli/program_status_emit_tests.rs`,
  `src/cli/viewer.rs`, `src/cli/commands/chat.rs`,
  `src/cli/commands/chat_loop.rs`, and `src/cli/commands/ask.rs` if it
  still calls one.
- `CLAUDE.md`: the key-files table only.
  - The `src/tmux/mod.rs` row ("All `tmux` subprocess calls") becomes a
    `src/cli/tmux_client.rs` row: "the chat client's tmux calls
    (pane width, session name, truecolor detection, OSC 7501
    passthrough, attach wait, the viewer's `y` copy); the daemon makes
    none".
  - Any row naming `tmux/ansi.rs` names `shell/ansi.rs`.
  - Leave the rest of the docs to phase 03g.
- `tests/hygiene_allowlist.txt`, only if `tests/hygiene.rs` says
  "remove it" (for example for a deleted path).
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**How to work:**
1. **First edit by turn 5:** `git mv src/tmux/ansi.rs src/shell/ansi.rs`.
   Add `pub(crate) mod ansi;` to `src/shell/mod.rs`, fix `process.rs:4`,
   then run `cargo build --all-targets`.
2. Create `src/cli/tmux_client.rs`. Move the contents of `pane.rs`, then
   `session.rs`, into it with their tests. Point every caller at
   `crate::cli::tmux_client::…`, then delete `src/tmux/` and its
   `lib.rs` line. Build.
3. Move `wait_for_tmux_attachment`, then the viewer's `y` copy. Build
   after each.
4. Edit the CLAUDE.md rows.
5. Make a file edit at least every 10 turns.

**Running commands** (lessons from phase 02):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- A run that ends at exactly its timeout is a **hang**.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 150.

## Acceptance criteria

- [ ] `ls src/tmux` fails ("No such file or directory").
- [ ] `grep -rn 'crate::tmux\|mod tmux;' src tests` prints nothing.
- [ ] `grep -rln 'Command::new("tmux")' src | grep -v '_tests\.rs$'`
      prints exactly `src/cli/tmux_client.rs`. Paste the output.
- [ ] `git diff -M --stat` against this doc's drafting commit shows
      `src/tmux/ansi.rs => src/shell/ansi.rs` as a rename.
- [ ] **Moves only.**
      - The lib suite's passed count is exactly 3264.
      - Every other test binary's count is unchanged from the
        phase-03e evidence.
      - Paste both.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line that the last command prints. If the only
      failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`,
      then:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Make the moves in the "How to work" order, building
   after each. Done when `cargo build --all-targets` is clean and
   `src/tmux/` is gone.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- Moving the files and functions named above, and deleting `src/tmux/`.
- The CLAUDE.md key-files rows.

## Out of scope

- **Phase 03g** (architect-written docs):
  - `docs/architecture.md` §§ 1.4, 2.1, 2.2 and 4;
  - README's tmux prose ("Inside tmux", the setup text);
  - `daemoneye setup`'s stale "creates a session" text;
  - the CLAUDE.md prose outside the key-files table.
- Any change to what the moved code does.

## Update Log

<!-- entries appended below this line -->
