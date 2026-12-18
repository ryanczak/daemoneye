# Bug 3 on phase-04a: the missing-reply refusal text carries a run of 14 spaces

**Severity:** minor
**Status:** fixed (architect takeover, 2026-12-18)
**Filed:** 2026-12-18

## What's wrong

`src/daemon/approval/ask.rs:268`, the `None` arm's refusal (the text the model reads as the tool result):

```
"Error: {} was not approved: the reply never arrived or answered              another prompt.",
```

The literal was joined across a line without a `\` continuation, so the string holds 14 spaces between "answered" and "another". Measured:

```
$ grep -cE 'answered {2,}another' src/daemon/approval/ask.rs
1
```

## What should happen

One space: "… never arrived or answered another prompt." No test pins this text today; the refusal tests only match `GateOutcome::Refused(_)`.

## Root cause

A broken string continuation in the `format!` literal.

## Definition of done

- [x] `grep -cE 'answered {2,}another' src/daemon/approval/ask.rs` prints `0` (today `1`).
- [x] `a_human_answer_decides`'s other-id case asserts the refusal text contains `answered another prompt` (single spaces).
- [x] The four gates pass.
