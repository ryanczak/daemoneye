# Bug 4 on phase-07e3b: the brief sends the README and a person's note without masking

**Severity:** minor
**Status:** fixed (e3b14ba4, takeover)
**Filed:** 2026-12-28

## What's wrong

Measured: with an `sk-ant-api03-…` key in the milestone's README and in the person's note, the brief holds both as they are. It goes to the provider so, and `brief.md` keeps it. `mask_sensitive` does mask the same key, and it was masked in the `blocked` detail and in `result.json` of the same step.

The step's own `read_file` of that README gives the masked text, so the brief shows a role what the tools hide from it.

## What should happen

`docs/architecture.md`: "No secret exfiltration surface. The masking filter runs on all captured output and artifact content." The daemon masks the context it sends to a model, and `assets/prompts/factory.md` tells the role that no secret reaches it.

## Root cause

`set_up_draft` (`src/daemon/factory/role_runner.rs`) builds the brief from raw text, and neither `architect_brief`, `write_brief` nor the role loop masks.

## Definition of done

- [x] `a_brief_holds_no_secret` in `src/daemon/factory/role_runner_tests.rs` passes: with a key in the README and in the note, neither the text the client got nor `brief.md` holds it. It fails on `fa32bc9c`.
