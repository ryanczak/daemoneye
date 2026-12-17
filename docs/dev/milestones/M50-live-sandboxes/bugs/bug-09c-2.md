# Bug 2 on phase-09c: the port tools' schema descriptions carry runs of 20–30 literal spaces

**Severity:** minor
**Status:** fixed (97c98a67, architect takeover)
**Filed:** 2026-12-17

## What's wrong

The five new description strings in `src/ai/tools/defs.rs` (lines 936, 942, 948, 956, 962) are single source lines with long runs of spaces inside the string literal, e.g. line 936:

```
description: "Publish a port out of a sandbox shell's live sandbox so the user can                       reach it from this machine (127.0.0.1 only). `spec` is                       [[127.0.0.1:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL] …
```

Those spaces are part of the string, so every provider's tool schema (Anthropic, OpenAI, Gemini via `render_gemini`) sends the model `can                       reach it`.

## What should happen

The descriptions read as the neighbouring `ToolDef`s do: single spaces between words. The other entries split long strings with a trailing `\` line continuation, which strips the next line's leading whitespace.

## Root cause

The line continuations were lost: the newline and indentation of each continued line ended up inside the literal instead of being consumed by a `\` escape.

## Definition of done

- [ ] `sed -n '/name: "publish_port"/,/name: "read_shell"/p' src/ai/tools/defs.rs | grep -cE '[^ ]   +[^ ]'` prints `0` (prints `5` today).
- [ ] `cargo test --test doc_truth` and `cargo test --lib tools` pass.
