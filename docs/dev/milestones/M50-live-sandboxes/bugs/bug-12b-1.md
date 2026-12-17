# Bug 1 on phase-12b: `src/shell/sbx.rs` has two allowlist lines, and the cap the file shows (947) is not the one the gate reads

**Severity:** minor
**Status:** fixed (41367d62, architect takeover)
**Filed:** 2026-12-17

## What's wrong

`tests/hygiene_allowlist.txt` now holds two lines for the same file:

```
36:file src/shell/sbx.rs 947
123:file src/shell/sbx.rs 950
```

The phase's Fact 4 says `src/shell/sbx.rs (947)` was already allowlisted, and that a file the gate names gets **its line raised**. Commit 0266b1d3 added a second line for the file instead, below the `src/config/sandbox.rs` comment block. The 12b comment for it is in that block too, away from the file's own history (the M45 04a / M49 07a comment above line 36).

`parse_allowlist` (`tests/hygiene.rs:313-330`) inserts each line into a `BTreeMap`, so the later line wins and line 36 is dead. The review measured this. With line 123 removed, the gate fails with:

```
file src/shell/sbx.rs 950    # grew past its allowlisted 947
test result: FAILED. 15 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.48s
```

A reader of the allowlist sees two caps for one file, and the one next to the file's history is wrong. A later phase that raises line 36 would change nothing. `allowlist_has_no_stale_entries` does not catch a duplicate, so the gate stays green.

Secondary (same phase, nit): the doc comments in `src/config/sandbox_template.rs` were not updated for the two new checks. bug-12a-1 raised the same thing for `clone`.
- The module doc (lines 1–4) names only "`template`, `pull`, `keep` and `clone`".
- The function doc of `profile_template_problems` still says the problems come "in template, pull, keep, clone order". `cloud.platform` and `cloud.volumes` now follow `clone`.

## What should happen

Each file has **one** allowlist line, and its count is the count the gate measures (950 for `src/shell/sbx.rs`, today). That line carries the `# M50 12b — …` reason and sits with the file's own comment history. Both doc comments name the cloud checks, and the function doc gives their place in the order, after `clone`.

## Root cause

When the gate named `src/shell/sbx.rs`, the executor appended a new allowlist line instead of raising the existing one. The doc comments were left as they were before the keys were added.

## Definition of done

- [ ] `grep -c '^file src/shell/sbx.rs ' tests/hygiene_allowlist.txt` prints `1` (prints `2` today).
- [ ] `grep -c '^file src/shell/sbx.rs 950$' tests/hygiene_allowlist.txt` prints `1`. Take the count from the gate, not `wc -l`: set the line to `1`, run `cargo test --test hygiene`, read the number, then set the line to it.
- [ ] `cargo test --test hygiene 2>&1 | grep 'test result'` shows `0 failed`.
- [ ] `sed -n '1,5p' src/config/sandbox_template.rs | grep -cE 'platform|volumes'` prints at least `1` (prints `0` today).
- [ ] `sed -n '/^\/\/\/ One profile/,/^pub fn profile_template_problems/p' src/config/sandbox_template.rs | grep -cE 'platform|volumes'` prints at least `1` (prints `0` today). Run it from a script file or `bash -c`, so the sed escapes survive.
