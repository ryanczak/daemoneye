# Bug 1 on phase-03e: an out-of-list file not logged, an inaccurate closed-list claim, and a doubled test comment

**Severity:** minor
**Status:** fixed (architect takeover, 2026-11-29)
**Filed:** 2026-11-28

The code change is sound. The fields, struct, params and function the
phase names are all gone. The chat loop still feeds its local
`tmux_session` to `wait_for_tmux_attachment`
(`src/cli/commands/chat.rs:102` → `TmuxCtx` → `RatatuiCtx` →
`chat_loop.rs:367`). `Request` has no `deny_unknown_fields`, and the new
compat test parses a real old-client frame. `last_detach`,
`detach_time_utc` and `messages_at_detach` are kept, and the
presence-driven catch-up reads them. `notify_chats_pushes_over_presence`
still pins the alert push. All four gates pass on the committed tree.
AC1 and AC3 print nothing, and AC2 prints only the allowed kinds. The
lib count is 3264 = 3263 + 1, and no test was deleted (the diff removes
no `#[test]` / `#[tokio::test]` attribute). The pasted `cargo test`
output matches the real tool result at turn 227 of the session log.

Everything left to fix is docs or a comment. **Architect takeover
recommended. Do not re-dispatch.**

## What's wrong

### 1. A file outside the closed list was edited without an Update Log reason, and AC6 claims otherwise (minor)

`git diff --stat b917bd30..39613206` names `src/daemon/ghost/turn_helpers.rs`
(+0 −2). That file is not in the phase's closed file list. The edit is
correct and the compiler forced it: it drops the two removed
`SessionCtx::new` arguments at `turn_helpers.rs:468`. But the
statement of work says: *"If the compiler or a test names a file not
listed here, record why in the Update Log before editing it."* No
entry records it. The `end-to-end verification` entry then states, at
phase doc line 304:

```
closed list. Nothing outside the list.
```

That is false. AC6 ("`git diff --stat` … names only the files above")
is not met as written.

### 2. The server-authored note misdescribes AC1 (minor)

The `complete, server-authored` entry says that the compat test's split
string "keeps the literal identifiers off single tokens while the
grep-pinned wire bytes remain intact in the file (the grep for them
now only matches inside that test, as the spec's AC1 wording permits
the test itself to carry the names)". In fact AC1 prints nothing,
because `concat!` splits each name across fragments. And AC1's wording
permits no exception. The real reason for the split is that AC1
(`grep -rnw`, which matches `"tmux_pane"` inside a JSON string) and the
required compat test conflict. That conflict is a spec fault (see
Calibration below), not a permission.

### 3. The compat test's comment says the same thing twice (nit)

`src/ipc_tests.rs:116–120`:

```rust
    // An old client still sends the removed pane/session fields; serde must
    // ignore the unknown fields and yield a plain Ask. The literal field names
    // stay out of identifiers on purpose — they are wire bytes now.
    // The removed field names live inside this string on purpose — they are
    // wire bytes an old client still sends; serde must ignore them.
```

The second sentence pair repeats the first. Also, `let json =
raw.to_string();` (`:127`) is a needless copy: `serde_json::from_str(raw)`
takes the `&str` directly.

## What should happen

- The Update Log names `src/daemon/ghost/turn_helpers.rs` and why
  (a `SessionCtx::new` call site the compiler named; the Facts'
  "update every literal / `::new` site the compiler names" covers the
  edit). The inaccurate "Nothing outside the list" claim is corrected
  by an appended correction entry. Server-authored entries are not
  rewritten.
- The same correction says why the compat fixture is split: AC1's `-w`
  grep would otherwise match the JSON keys.
- The compat test carries one comment, which explains both why the
  names are wire bytes and why the literal is split.

## Root cause

The executor fixed the compiler error in `turn_helpers.rs` as the
"How to work" loop told it to. It then checked AC6 against the closed
list from memory, not against the `--stat` output. The doubled comment
is leftover from two edit passes on the same test.

## Definition of done

- [x] `grep -c '^closed list. Nothing outside the list.$' docs/dev/milestones/M42-performance/phase-03e-tmux-session-fields.md`
      prints `0`. Today it prints `1`.
- [x] `grep -n 'turn_helpers.rs' docs/dev/milestones/M42-performance/phase-03e-tmux-session-fields.md`
      includes a line in an Update Log entry, not the
      server-authored "Files changed" list and not the acceptance
      criterion that asks for it, that names `SessionCtx::new` as the
      reason. Today no such line exists.
- [x] `sed -n '/fn request_ask_backward_compat_ignores_removed_tmux_fields/,/^}/p' src/ipc_tests.rs | grep -c 'wire bytes'` prints `1`. Today it
      prints `2`.
- [x] `grep -rnwE 'tmux_pane|chat_pane|client_tmux_session|AskTmuxCtx|notify_chat_panes' src tests`
      still prints nothing.
- [x] `cargo test --lib ipc::tests::request_ask_backward_compat_ignores_removed_tmux_fields`
      passes, and the four gates pass.

## Calibration (architect)

Two spec faults made finding 2 likely. AC1 used `grep -w` over `src
tests`, and the spec also required a test whose JSON holds those exact
keys. A future spec that pins a "name is gone" grep and also asks for a
fixture holding the name should exclude the fixture's file from the
grep, or allow its one line, explicitly.
