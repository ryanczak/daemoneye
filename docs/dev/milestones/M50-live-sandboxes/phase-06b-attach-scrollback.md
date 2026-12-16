# Phase 06b — attach-scrollback-resize: scroll back while attached; a resize reaches the VM

**Milestone:** M50 — Live sandboxes
**Status:** todo
**Drafted:** 2026-12-16
**Depends on:** phase 06a (`attach_keys` with the detach key and `ShellModes.alternate_screen`)
**Estimated diff:** about +280 lines: one key rule, the model and status line, the paused resume, one live contract test, about eight tests
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-16 — drafted (todo).

## Goal

1. **Scrollback in attached mode.**
   - On the normal screen, **Shift-PgUp** (`ESC [ 5 ; 2 ~`) and **Shift-PgDn** (`ESC [ 6 ; 2 ~`) scroll the local grid one page back and forward through the history the attach model already holds (`TailModel::scroll_up` / `scroll_down`). Neither key is sent to the shell.
   - While scrolled back, output keeps feeding the grid but the view holds, and the status line says so.
   - **Any other key** returns the view to the newest output and is then handled as usual: sent, a chord, or the detach key.
   - On the **alternate screen**, both keys are ordinary bytes, sent to the program. A full-screen program has no scrollback, and it may use them.
2. **While paused, `Ctrl-p` resumes, whatever the screen.** Phase 06a passes `Ctrl-p` through as a byte on the alternate screen. But a paused program cannot read its input, and the paused line offers `ctrl-p resume`. So while the model is paused, the keys are read as on the normal screen. 06a's review found this gap.
3. **A resize reaches the VM.** Add a live contract test (ignored, run on demand) proving that resizing the PTY of an `sbx exec -it <sandbox> bash` child changes `stty size` inside the VM. This is the check that lets attached mode drive a full-screen agent at the user's terminal size.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if one proves wrong (log why in the Update Log). **Make your first edit by turn 5.** Edit 1 is the `scroll` field on `AttachKeys`.

## Facts (checked at drafting)

1. **`attach_keys(chunk, pending, modes, detach)`** in `src/cli/attach.rs` returns `AttachKeys { send, detach, pending, chord }`.
   - Add `scroll: Option<Scroll>` with `enum Scroll { PageBack, PageForward }`.
   - On the normal screen, `ESC [ 5 ; 2 ~` and `ESC [ 6 ; 2 ~` are taken the way the chords are: the bytes before are sent, the scroll is returned, and the rest of the chunk is dropped.
   - On the alternate screen, both are sent as bytes.
   - Every other existing rule is unchanged.
2. **The model.** `TailModel` (`src/cli/tail.rs`) has `scroll_up(n)`, `scroll_down(n)`, `offset()` and `follow`. A page is the body height: the terminal rows minus the status line, which is what `body_size` in `attach.rs` computes.
3. **The loop.** In `attach_loop` (`attach.rs`):
   - `keys.scroll` calls `scroll_up` / `scroll_down` with the page size and redraws.
   - When `model.offset() > 0` and a chunk arrives that gives no scroll, call `model.scroll_down(usize::MAX)` (back to the newest) before acting on the chunk.
4. **The status line.** `attached_status` (`src/cli/tail_view.rs`), checked before the paused and running branches and after the exited and pending branches. When `model.offset() > 0`: `attached {id} · scrolled back {n} lines · shift-pgdn forward · any key returns`, where `{n}` is `model.offset()`.
5. **The live test** goes in `tests/sbx_live.rs` as a **new** `#[tokio::test] #[ignore]` function, `a_resize_reaches_the_vm`, gated on `DAEMONEYE_SBX_LIVE=1` exactly as `sbx_contract_holds_on_the_installed_sbx` is.
   - It creates a sandbox with `create_sandbox(&run, &cfg, Some("live"), SandboxKind::Ghost, &format!("live-rs-{}", std::process::id()), kits_dir.path(), None)`, the same shape as that test, and holds a `SandboxGuard`.
   - It spawns `daemoneye::shell::PtyBackend::spawn(<which_sbx path>, &["exec","-it",<name>,"bash"] as Strings, 24, 80, 100, <tempdir>/rs.cast, 0)`.
   - It types `stty size\n` and polls `screen_contents()` (up to 30 s) until `24 80` appears. Then it calls `resize(40, 120)`, types `stty size\n` again, and polls until `40 120` appears.
   - It ends with `teardown_sandbox` → `Teardown::Removed` and disarms the guard.
   - **Do not run it.** It needs a live sbx and is run by the architect at review. Build it (`cargo test --test sbx_live --no-run`), and confirm that `cargo test` lists it as ignored.
   - Check that `PtyBackend`, `which_sbx`, `create_sandbox` and `teardown_sandbox` are reachable from the integration test (the existing test imports the last three). If `PtyBackend` is not `pub` through `daemoneye::shell`, re-export it and note that.
5b. **The paused modes.** Add `fn key_modes(model: &TailModel) -> ShellModes` in `attach.rs`. It returns `ShellModes::of(model.screen())` with `alternate_screen` forced to `false` when `model.paused`. The loop passes it to `attach_keys` where it passes `ShellModes::of(model.screen())` today.
6. **The help.** `HELP_TEXT`'s `/attach` line (`src/cli/commands/chat.rs`) gains `shift-pgup scrolls back`. Keep the line within 80 columns; wrap it onto a second indented line, as `/approvals` does, if it does not fit.
7. **Existing tests** stay byte-for-byte. The new behaviour gets new tests.
8. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
9. **Calibration: assert whole values.** Three phases in a row have bounced for this. Use `assert_eq!` on the whole `AttachKeys`, the whole `ShellModes`, and the whole status line (the bottom row, trimmed at the end). Do not use `contains` or `starts_with` in any new test, and no `assert!(a && b)` over a value's fields either. `bottom_line(m, width, height)` in `tail.rs`'s tests renders the status row.

## Closed file list

- `src/cli/attach.rs`, `src/cli/tail_view.rs`, `src/cli/tail.rs` (read only, unless a helper is needed), `src/cli/commands/chat.rs` (`HELP_TEXT`)
- `tests/sbx_live.rs`, `src/shell/mod.rs` (a re-export, if needed)
- `tests/hygiene_allowlist.txt`, only with a reason
- this phase doc and the M50 README row

## Tests (named; none exists today)

- `shift_pgup_scrolls_back_on_the_normal_screen`: `b"ab\x1b[5;2~cd"` gives `send: b"ab"` and `scroll: Some(PageBack)`, with everything else default.
- `shift_pgdn_scrolls_forward`: `b"\x1b[6;2~"` gives `scroll: Some(PageForward)`.
- `on_the_alt_screen_shift_pgup_is_a_byte_sequence`: with `alternate_screen: true`, the six bytes are sent and `scroll` is `None`.
- `the_attach_loop_scrolls_and_any_key_returns` (`attach_loop` with fake sources):
  - feed output longer than the screen, then send Shift-PgUp: `offset() > 0`, and nothing is sent to the shell;
  - then send `x`: `offset() == 0` and `Input(b"x")` is sent.
- `the_scrolled_status_line`: for `TailModel::new("s3", 9, 100, …)` scrolled back 12 lines, `assert_eq!` that the bottom row, trimmed at the end, equals `attached s3 · scrolled back 12 lines · shift-pgdn forward · any key returns`.
- `a_paused_alt_screen_reads_keys_as_the_normal_screen`: a model fed `\x1b[?1049h`, with `paused = true`, gives `key_modes(&m).alternate_screen == false`. The same model with `paused = false` gives `true`. Assert whole `ShellModes` values.
- `help_names_attach_scrollback`: `HELP_TEXT` holds the exact new `/attach` line or lines.
- `a_resize_reaches_the_vm` (`tests/sbx_live.rs`, ignored).

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Take Shift-PgUp on the alternate screen too → `on_the_alt_screen_shift_pgup_is_a_byte_sequence` fails.
2. Drop the return-to-newest step → `the_attach_loop_scrolls_and_any_key_returns` fails.
3. Show the running line while scrolled → `the_scrolled_status_line` fails.
4. Make `key_modes` ignore `paused` → `a_paused_alt_screen_reads_keys_as_the_normal_screen` fails.

## Spec

1. **Break down.** Make edit 1 by turn 5, then seed tasks from facts 1–6.
2. **Implement.** The key rule, the loop, the status line, the help and the live test, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the four mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

0. `sed -n '/Attach scrollback (M50 06b)/,$p' src/cli/attach.rs src/cli/tail.rs | grep -cE 'starts_with\(|\.contains\('` prints `0`. Mark the new tests in each file with a `// ── Attach scrollback (M50 06b)` comment line.
1. `for t in shift_pgup_scrolls_back_on_the_normal_screen shift_pgdn_scrolls_forward on_the_alt_screen_shift_pgup_is_a_byte_sequence the_attach_loop_scrolls_and_any_key_returns the_scrolled_status_line help_names_attach_scrollback a_paused_alt_screen_reads_keys_as_the_normal_screen; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "fn a_resize_reaches_the_vm" tests/sbx_live.rs` prints `1`.
3. `cargo test --test sbx_live 2>&1 | grep -c "a_resize_reaches_the_vm ... ignored"` prints `1`.
4. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
5. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Scrollback in `top`'s attach view.
- Mouse-wheel scrolling.

## Update Log
