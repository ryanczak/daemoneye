# Bug 1 on phase-03a: `${CLAUDE_SESSION_ID}` swallows the arguments, an indented `!` fence swallows the rest of the body, and `active_skills` is keyed by the requested name

**Severity:** major
**Status:** closed (architect takeover, 2026-12-08)
**Filed:** 2026-12-08

The four gates pass, the 13 + 7 named tests exist and pass, and the
mutation evidence is real. Three defects remain against Required
behaviours 3 and 4. Each was reproduced by the reviewer with a
throwaway test calling `crate::skills::activate::substitute` on the
current tree (the test was then removed).

## What's wrong

### 1. `${CLAUDE_SESSION_ID}` counts as taking an argument (major)

`src/skills/activate.rs:180-183`:

```rust
"CLAUDE_SESSION_ID" => {
    let id = session_id.unwrap_or("").to_string();
    let took = !id.is_empty();
    Some((Some(id), consumed, took))
}
```

A body that uses `${CLAUDE_SESSION_ID}` and no argument placeholder,
activated with arguments, loses the arguments:

```
substitute("sid=${CLAUDE_SESSION_ID}\n", dir, "alpha", &[], Some("sess-1"))
  => body "sid=sess-1\n"          (no "ARGUMENTS: alpha" line)
```

The arguments the model passed reach neither the body nor the
appendix. They are silently dropped.

### 2. An indented ```` ```! ```` fence never closes (major)

The opening fence is matched after `trim_start()`
(`src/skills/activate.rs:44-45`), but the closing fence must be exactly
```` ``` ```` after `trim_end()` only (`src/skills/activate.rs:31`). A
fenced block inside a list item, where both fences are indented, runs
to the end of the body:

```
substitute("  ```!\n  uname\n  ```\nafter $0\n", dir, "z", &[], Some("sess-1"))
  => body "[not run: uname; ```; after $0]\nARGUMENTS: z\n"
```

Every line after the block — the rest of the skill's instructions — is
folded into one `[not run: …]` line, and the placeholders in it are
never substituted.

### 3. `active_skills` is keyed by the requested name, not the directory name (minor)

`src/daemon/executor/dispatch_skills.rs:65` checks
`entry.active_skills.contains(name)` and `:120` inserts
`name.to_string()`, where `name` is the tool argument. When the lookup
resolved the skill by its frontmatter `name` (`lookup`, `:149-154`),
that is not the directory name. Activating `front-name` and then
`dir-name` (the same skill) returns the body twice. Phase 03b persists
this set, so the wrong key would be persisted too.

## What should happen

- Required behaviour 3, **Unconsumed arguments**: "If arguments were
  passed but no placeholder took one, append `ARGUMENTS: <the string>`".
  `${CLAUDE_SESSION_ID}` and `${CLAUDE_SKILL_DIR}` are not argument
  placeholders; only `$ARGUMENTS`, an in-range `$ARGUMENTS[N]` / `$N`
  and a matched named argument take the arguments.
- Required behaviour 3, **Shell injection**: "A fenced block opened
  with ```` ```! ```` runs to its closing fence." A closing fence is a
  line whose only non-whitespace content is ```` ``` ````, indented or
  not (as the opening fence is recognised indented).
- Required behaviour 4, **Already active**: "keyed by directory name".
  The set holds `Entry.name` (the directory name) whichever name the
  call used.

## Root cause

1. The session-id arm sets the `took` flag that is meant only for
   argument placeholders (`activate.rs:182`).
2. The opening and closing fence tests trim differently
   (`activate.rs:31` vs `:44`).
3. The dispatcher uses the call's `name` where it has the resolved
   `entry` in hand (`dispatch_skills.rs:65`, `:120`).

## Definition of done

- [x] A test `the_session_id_does_not_consume_the_arguments` in
      `src/skills/`: `${CLAUDE_SESSION_ID}` with arguments `alpha` and a
      session id gives the session id **and** an `ARGUMENTS: alpha`
      line.
- [x] A test `an_indented_bang_fence_closes_at_its_indented_fence` in
      `src/skills/`: the body `"  ```!\n  uname\n  ```\nafter $0\n"`
      with arguments `z` gives `"[not run: uname]\nafter z\n"`.
- [x] A test `activate_skill_by_frontmatter_name_records_the_directory_name`
      in `src/daemon/executor/`: activating a skill by its frontmatter
      name, then by its directory name, in one session, returns the
      already-active note the second time.
- [x] `for t in the_session_id_does_not_consume_the_arguments an_indented_bang_fence_closes_at_its_indented_fence; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done; grep -rqE "fn activate_skill_by_frontmatter_name_records_the_directory_name\\b" src/daemon/executor || echo "missing: activate_skill_by_frontmatter_name_records_the_directory_name"`
      prints nothing (it prints three `missing:` lines on the tree
      this bug was filed against).
- [x] `cargo test --lib -- skills:: dispatch_skills` passes, and the four
      gates pass.
