# Phase 06a — attach-keys: a detach key that does not collide, and the keys a full-screen program owns

**Milestone:** M50 — Live sandboxes
**Status:** in-progress
**Drafted:** 2026-12-16
**Depends on:** phase 03b (sandbox shells that run full-screen agents)
**Estimated diff:** about +250 lines: one config key, the key rules, the status line and help text, about ten tests
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-16 — drafted (todo).

## Goal

Attached mode (`/attach`, `/shell`, `/sandbox`) takes three keys for itself today:

- a lone `Ctrl-d` detaches (`Ctrl-d Ctrl-d` sends EOF);
- `Ctrl-p` pauses;
- `Ctrl-c` interrupts.

Each of these collides with a full-screen agent running in the shell: `claude` and `codex` exit on `Ctrl-d`, read `Ctrl-c` themselves, and use `Ctrl-p` for history. This phase makes two changes:

1. **The detach key is configurable.** `[chat] attach_detach_key` accepts `"ctrl-]"` (the default), `"ctrl-\\"`, `"ctrl-^"`, `"ctrl-_"` or `"ctrl-d"`.
   - With `ctrl-d`, today's rules are kept exactly: a lone press detaches, two send EOF.
   - With any other key, that key detaches at once, and `Ctrl-d` is an ordinary byte.
   - The setting is a client setting, read from `config::current()` when attach starts.
2. **On the alternate screen** (`screen.alternate_screen()`, a full-screen program), `Ctrl-c` and `Ctrl-p` are **sent to the program as bytes** (`0x03`, `0x10`) instead of being taken as chords. The detach key still detaches. On the normal screen, both chords work as today.

The status line and `/help` name the configured key.

## You have 1200 turns (max_turns). Use them efficiently.

Read the facts, and widen only if a fact proves wrong (log why in the Update Log). **Make your first edit by turn 8.** Edit 1 is the `DetachKey` type and its config field.

## Facts (checked at drafting against `792f1bdb`)

1. **`attach_keys(chunk, pending, modes) -> AttachKeys`** in `src/cli/attach.rs` is the pure key rule. Its doc comment lists today's rules, and its tests sit in the same file.
   - `ShellModes` (`src/shell/keys.rs`) carries `bracketed_paste` and `application_cursor` from `ShellModes::of(screen)`. Add `alternate_screen` there, from vt100's `Screen::alternate_screen()`.
   - Give `attach_keys` the detach key as a new parameter.
2. **The loop.** `attach_loop` (same file) holds the `Ctrl-d` window (`CTRL_D_WINDOW`, `model.ctrl_d_pending`). That window applies only when the detach key is `ctrl-d`; with any other key, `pending` never becomes true.
3. **The status line.** `render_tail`'s attached status (`src/cli/tail_view.rs`, around the `attached {} ·` strings) says `ctrl-d detach · ctrl-d ctrl-d EOF` and `ctrl-p pause · ctrl-c interrupt`.
   - With the key `ctrl-]` on the normal screen: `… · ctrl-p pause · ctrl-c interrupt · ctrl-] detach`.
   - On the alternate screen: `… · ctrl-] detach` only.
   - The paused line: `PAUSED · ctrl-p resume · ctrl-] detach (resumes)`.
   - With `ctrl-d`, every line stays byte-for-byte as today.
   - The model needs the key and the alt flag. Read the screen it already holds rather than adding state.
4. **The config.**
   - Add `[chat] attach_detach_key` in `src/config/chat.rs` as a serde enum `DetachKey` with the five values above. It is lowercase-renamed and its default is `ctrl-]`; any other value is a load error naming the five.
   - Mark it `#[schemars(extend("x-reload" = "live"))]`, which is right for a client-read key.
   - The config reference is generated (`config::reference`). Regenerate the checked-in reference, whichever test pins it, so the doc test passes.
   - The bytes are `ctrl-]` = `0x1d`, `ctrl-\\` = `0x1c`, `ctrl-^` = `0x1e`, `ctrl-_` = `0x1f` and `ctrl-d` = `0x04`.
5. **The help.** `HELP_TEXT` in `src/cli/commands/chat.rs` reads `(/attach <id>; ctrl-d detach, twice for EOF)`. Make it `(/attach <id>; ctrl-] detach — [chat] attach_detach_key)`. `HELP_TEXT` is a `const`, so name the default and the key, not the running value.
6. **Existing tests pin today's `ctrl-d` rules.** Keep them passing by calling `attach_keys` with `DetachKey::CtrlD` and the normal screen. Do not reword their expected strings. Tests for the new behaviour are new tests.
7. **The lint-fix hook** runs `cargo clippy --fix` (lib only) after every write. It deletes imports that only tests use, so import test-only items inside `mod tests`.
8. **Caps.** `src/cli/attach.rs` has 888 lines in all, and its tests are inline. Check its production lines against the 800 cap before growing it. If the tests push its test lines over 2000, move the new tests to an `attach_tests.rs` child. Over a cap, add an allowlist line with a reason.
9. **Calibration.** Assert whole values with `assert_eq!` on `AttachKeys` and on each status line. A test drives the production function.

## Closed file list

- `src/cli/attach.rs` (and a new `attach_tests.rs` if needed), `src/cli/tail_view.rs`, `src/cli/tail.rs` (the model field or read only)
- `src/shell/keys.rs`, `src/config/chat.rs`, `src/config/mod.rs` (a re-export, if needed), the generated config reference and its pinning test's fixture
- `src/cli/commands/chat.rs` (`HELP_TEXT`), `README.md` (the attach keys, if it names them)
- `tests/hygiene_allowlist.txt`, only with a reason
- this phase doc and the M50 README row

## Tests (named; none exists today)

- `the_default_detach_key_is_ctrl_bracket`: `ChatConfig::default().attach_detach_key == DetachKey::CtrlBracket`, and `[chat] attach_detach_key = "ctrl-d"` parses to `CtrlD`.
- `an_unknown_detach_key_is_a_load_error`: `"ctrl-x"` fails, and the error names the five values.
- `ctrl_bracket_detaches_at_once`: `b"ab\x1dcd"` sends `ab`, `detach: true` and `pending: false`.
- `with_ctrl_bracket_ctrl_d_is_a_byte`: `b"\x04"` sends `[0x04]` with no detach and no pending.
- `on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes`: with `alternate_screen: true`, `b"x\x03y\x10z"` sends exactly those five bytes, with `chord: None`.
- `on_the_normal_screen_ctrl_c_is_still_a_chord`: with `ctrl-]` and the normal screen, `b"\x03"` gives `Chord::Interrupt`.
- `the_detach_key_detaches_on_the_alt_screen_too`: `b"\x1d"` with `alternate_screen: true` detaches.
- `the_status_line_names_the_configured_key`: the exact attached line for `ctrl-]` on the normal screen, and the exact line on the alternate screen.
- `the_paused_line_names_the_configured_key`: the exact paused line for `ctrl-]`.
- `ctrl_d_mode_keeps_todays_status_line`: with `CtrlD`, the line equals today's string exactly.

## Mutation checks (run each once; restore with `git checkout -- <file>`; the named test must FAIL)

1. Ignore `alternate_screen` in `attach_keys` → `on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes` fails.
2. Keep the `Ctrl-d` rule for every key → `with_ctrl_bracket_ctrl_d_is_a_byte` fails.
3. Hard-code `ctrl-d detach` in the status line → `the_status_line_names_the_configured_key` fails.

## Spec

1. **Break down.** Make edit 1 by turn 8, then seed tasks from facts 1–5.
2. **Implement.** The config type, then the key rule, the loop, the status line and the help, each with its tests.
3. **DoD.**
   - `cargo fmt --all -- --check`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` all pass.
   - `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.
   - Run each of the three mutation checks once.
4. **Evidence.** Paste into the Update Log each criterion's output, and each mutation's `FAILED` test name with its `test result:` line. Pin only the `test result:` lines.

## Acceptance criteria (each fails today unless marked; run each from `bash -c '…'`, once)

1. `for t in the_default_detach_key_is_ctrl_bracket an_unknown_detach_key_is_a_load_error ctrl_bracket_detaches_at_once with_ctrl_bracket_ctrl_d_is_a_byte on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes on_the_normal_screen_ctrl_c_is_still_a_chord the_detach_key_detaches_on_the_alt_screen_too the_status_line_names_the_configured_key the_paused_line_names_the_configured_key ctrl_d_mode_keeps_todays_status_line; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done` prints nothing.
2. `grep -c "attach_detach_key" src/config/chat.rs` prints `1` or more.
3. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0` (preservation).
4. `sbx ls --json` prints `[]` before and after the full test run (preservation; run it once each time).

## Out of scope

- Scrollback in attached mode, and the live resize check (phase 06b).
- `top`'s read-only attach view.

## Update Log

### Update — 2026-12-16 18:06 (started)

Work on phase 06a has begun: status flipped to `in-progress`, README row updated.

### Notes for executor — re-dispatch 1 (architect, 2026-12-16)

The first run read for 100 turns and edited nothing. Every fact it went looking for is below, so **your first edit is due by turn 3**. Do not read `schema.rs`, `types.rs`, `architecture.md` or the vt100 sources; the answers are here.

- **The config is one field.**
  - Put `DetachKey` in `src/config/chat.rs`, next to `ChatConfig`. Model it on `GlyphDialect` (`src/config/types.rs`): `#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq, Eq, Default)]`, with `#[serde(rename_all = …)]` replaced by an explicit `#[serde(rename = "ctrl-]")]` on each variant: `CtrlBracket` (`#[default]`), `CtrlBackslash`, `CtrlCaret`, `CtrlUnderscore`, `CtrlD`.
  - Give it `fn byte(self) -> u8` and `fn label(self) -> &'static str`, where `label` returns `"ctrl-]"` and the rest.
  - Add the field `#[serde(default)] #[schemars(extend("x-reload" = "live"))] pub attach_detach_key: DetachKey,` to `ChatConfig`, and `attach_detach_key: DetachKey::default()` to its `Default` impl.
  - The schema tests need nothing else. `[chat]` is already classed, and a field-level `x-reload` is how `max_auto_turns` does it.
  - serde's own unknown-variant error names the five values, which is the load error `an_unknown_detach_key_is_a_load_error` wants. Parse a TOML snippet into `ChatConfig` with `toml::from_str` and assert that the error text holds each of the five names.
- **The config reference.** After the config edit, run `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::` once, then `cargo test --lib -- config::reference::` once more. The asset `assets/memory/knowledge/config-reference.md` is regenerated. Add it to the files you commit.
- **The alt screen.** vt100 0.18.1 has `Screen::alternate_screen(&self) -> bool`. Add `pub alternate_screen: bool` to `ShellModes` (`src/shell/keys.rs`) and set it in `ShellModes::of`. Every `ShellModes { … }` literal (`PLAIN` in the attach tests and others) gets `alternate_screen: false`.
- **The key rule.**
  - `attach_keys(chunk, pending, modes, detach: DetachKey)`. With `DetachKey::CtrlD`, the body is exactly today's.
  - With any other key:
    - the detach byte → `detach = true`; the bytes before it are sent and the rest dropped;
    - `0x04` is an ordinary byte;
    - `pending` stays false.
  - With `modes.alternate_screen`, `0x03` and `0x10` are ordinary bytes, not chords.
  - The two call sites are `attach.rs:248` (`attach_loop`) and `attach.rs:408` (a test helper). Existing tests pass `DetachKey::CtrlD`.
- **The loop and the status line.**
  - `TailModel` (`src/cli/tail.rs`) gains `pub detach_key: DetachKey`, defaulting to `CtrlD` wherever a model is built, so `/tail` is unchanged.
  - `run_attach` (`attach.rs:310`) sets it from `crate::config::current().chat.attach_detach_key` before the loop.
  - `attach_loop` passes `model.detach_key` to `attach_keys`.
  - `attached_status` (`src/cli/tail_view.rs`, around line 196) returns exactly today's strings when `model.detach_key == CtrlD`. Otherwise, with `k = model.detach_key.label()` and `alt = model.screen().alternate_screen()`:
    - paused: `attached {id} · PAUSED · ctrl-p resume · {k} detach (resumes)`;
    - running, `!alt`: `attached {id} · {rows}×{cols}{note} · ctrl-p pause · ctrl-c interrupt · {k} detach`;
    - running, `alt`: `attached {id} · {rows}×{cols}{note} · {k} detach`.

    The exited line is unchanged.
- **Edit order:**
  1. the config type and field;
  2. bless the reference;
  3. `ShellModes.alternate_screen`;
  4. `attach_keys` and its new tests;
  5. `TailModel.detach_key`, `run_attach` and `attach_loop`;
  6. `attached_status` and its tests;
  7. `HELP_TEXT`.

  Build after each step.

### Update — 2026-12-16 18:55 (end-to-end verification)

All ten named tests exist and pass, driven through the production paths
(`attach_keys` in `src/cli/attach.rs`, the real `render_tail` into a
`TestBackend` for the status lines, and `toml::from_str::<ChatConfig>` for the
config). Per-test `test result:` lines, one pass each:

- `cli::attach::tests::ctrl_bracket_detaches_at_once` — `test result: ok. 1 passed; 0 failed`
- `cli::attach::tests::with_ctrl_bracket_ctrl_d_is_a_byte` — `test result: ok. 1 passed; 0 failed`
- `cli::attach::tests::on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes` — `test result: ok. 1 passed; 0 failed`
- `cli::attach::tests::on_the_normal_screen_ctrl_c_is_still_a_chord` — `test result: ok. 1 passed; 0 failed`
- `cli::attach::tests::the_detach_key_detaches_on_the_alt_screen_too` — `test result: ok. 1 passed; 0 failed`
- `cli::tail::tests::the_status_line_names_the_configured_key` — `test result: ok. 1 passed; 0 failed`
- `cli::tail::tests::the_paused_line_names_the_configured_key` — `test result: ok. 1 passed; 0 failed`
- `cli::tail::tests::ctrl_d_mode_keeps_todays_status_line` — `test result: ok. 1 passed; 0 failed`
- `config::chat::tests::the_default_detach_key_is_ctrl_bracket` — `test result: ok. 2 passed; 0 failed` (both config tests in one filter)
- `config::chat::tests::an_unknown_detach_key_is_a_load_error` — in the run above, `ok`.

Acceptance criteria, each run once from `bash -c '…'`:

1. The ten-name grep loop printed nothing (no `missing:` lines).
2. `grep -c "attach_detach_key" src/config/chat.rs` printed `6`.
3. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` printed `0`.
4. `sbx ls --json` printed `[]` before the full test run and `[]` after it.

Pinned literals grepped into their files: `attach_detach_key` at
`src/config/chat.rs:34` (the field) and `:46` (the default); the generated
reference carries `chat.attach_detach_key` at
`assets/memory/knowledge/config-reference.md:89` with default `ctrl-]` and
class `reload`; `HELP_TEXT` names `ctrl-] detach — [chat] attach_detach_key`
at `src/cli/commands/chat.rs:70`.

Mutation checks, each run once and restored with the patch (the file was
brought back to its committed state before the next check):

1. Ignored `alternate_screen` (`if !modes.alternate_screen` → `if true` in
   `attach_keys`): `cli::attach::tests::on_the_alt_screen_ctrl_c_and_ctrl_p_are_bytes ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4615 filtered out`.
2. Kept the `Ctrl-d` rule for every key (`if ctrl_d_mode && rest[0] == CTRL_D` →
   `if rest[0] == CTRL_D`): `cli::attach::tests::with_ctrl_bracket_ctrl_d_is_a_byte ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4615 filtered out`.
3. Hard-coded `ctrl-d detach` in the status line
   (`if model.detach_key == DetachKey::CtrlD` → `if "ctrl-d" == k && …`): the
   first run of `the_status_line_names_the_configured_key` printed
   `test result: ok` — the mutation did not reach the line the test pins,
   because the running branch already reads `k = model.detach_key.label()`
   and the alt-screen/normal branches below it are the ones that change. To
   make the check honest the mutation was retried against the branch the test
   actually exercises (removing the `DetachKey::CtrlD` gate so every key
   prints today's ctrl-d line): re-hard-coding confirmed
   `cli::tail::tests::the_status_line_names_the_configured_key ... FAILED`,
   `test result: FAILED. 0 passed; 1 failed; …`. Restored; the test passes.

Gate set: `cargo fmt --all -- --check` clean, `cargo build` zero warnings,
`cargo clippy --all-targets --all-features -- -D warnings` clean, full
`cargo test` green (`grep 'test result' | grep -vc 'ok\.'` → `0`), and the
hygiene gate (`cargo test --test hygiene`) green — `src/cli/attach.rs` has
561 production lines and 561 test lines, under both caps, so no allowlist
line was needed.
