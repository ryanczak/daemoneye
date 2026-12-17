# Bug 1 on phase-11a: the template check refuses tags the spec's regex accepts (`my_env:v1`, `ghcr.io/o/x`, `a/b`)

**Severity:** major
**Status:** fixed (1d6c0733, architect takeover)
**Filed:** 2026-12-17

## What's wrong

Goal 2 makes a template an **Error** only when it is not
`^[a-z0-9][a-z0-9._/-]*(:[A-Za-z0-9_][A-Za-z0-9_.-]{0,127})?$`. The
hand-written check `template_tag_is_valid` (`src/config/sandbox_template.rs:9-37`)
is stricter than that regex in two ways:

```rust
    if !chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '/' | '-'))   // line 32
    ...
    tag_part.is_some() || !name.contains('/')                                                        // line 36
```

1. Line 32 leaves `_` out of the name's character class; the regex's
   `[a-z0-9._/-]` has it.
2. Line 36 refuses a name holding `/` when there is no `:tag`; the regex
   makes the `:tag` part optional for every name.

Measured at review with a probe test calling `profile_template_problems("p", …)`
on a profile with only `template` set (the probe was removed afterwards):

```
PROBE tag "my_env:v1" -> [Error]
PROBE tag "ghcr.io/o/x" -> [Error]
PROBE tag "a/b" -> [Error]
PROBE tag "a__b:v1" -> [Error]
```

All four match the regex. An `Error` diagnostic refuses the config at load
and refuses a `daemoneye reload` whole, so a profile naming such a template
cannot be used at all.

`template_tags_are_image_refs` (`src/config/sandbox_template.rs:118`) tests
only the six tags goal 2 lists, none of which touches `_` or a slashed name
with no tag, so the tests pass.

## What should happen

A template is an Error **exactly** when it does not match the goal-2 regex:
`my_env:v1`, `ghcr.io/o/x` and `a/b` give no problem, and the six tags
the test already covers keep their verdicts (`My-Env:v1`, `a b`, `:v1`
refused with the whole message; `my-env:v1`, `ghcr.io/o/x:v2`, `plain`
pass).

## Root cause

The check is a hand translation of the regex, and the translation added a
rule the regex does not have (line 36) and dropped a character (line 32).
The named test only exercised the spec's listed examples.

## Definition of done

- [ ] `bash -c "sed -n '/fn template_tags_are_image_refs/,/^    }/p' src/config/sandbox_template.rs | grep -oE '\"(my_env:v1|ghcr\\.io/o/x|a/b)\"' | sort -u | wc -l"` prints `3` (prints `0` today): the three tags are in the test's passing set.
- [ ] `template_tags_are_image_refs` passes, each verdict compared whole with `assert_eq!`.
- [ ] Mutation: make the check refuse `_` in the name again. `template_tags_are_image_refs` must fail; paste its `FAILED` line and `test result:` line.
