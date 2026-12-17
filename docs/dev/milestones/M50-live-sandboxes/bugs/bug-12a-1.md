# Bug 1 on phase-12a: a cloud profile with a non-host `clone` path reports the path Error as well as the cloud message

**Severity:** major
**Status:** fixed (c6b8e1f5, architect takeover)
**Filed:** 2026-12-17

## What's wrong

Goal 2 says: "A cloud profile reports only the cloud message." The function's
own doc comment says the same ("A cloud profile reports only the cloud message
for each key it sets"). For `clone`, a cloud profile whose value is neither
absolute nor `~/…` reports two Errors.

`src/config/sandbox_template.rs:110-138` puts the cloud message and the
keep message in one `if cloud … else if !profile.keep` chain, but runs the
path check after it, outside the chain:

```rust
        if !clone_is_a_host_path(clone) {          // line 128
```

A probe test at review, added to `sandbox_template.rs`'s tests and then removed,
used `cloud: Some(Default::default())` and `clone: Some("src/x")`. It failed:

```
  left: [("clone", "[sandbox] profile.p clone: a cloud sandbox has no host repository", Error), ("clone", "[sandbox] profile.p clone \"src/x\": an absolute path or ~/…, to a Git repository", Error)]
 right: [("clone", "[sandbox] profile.p clone: a cloud sandbox has no host repository", Error)]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4732 filtered out; finished in 0.00s
```

Named test 4 (`clone_needs_keep_and_a_local_profile`) only checks the cloud
case with `/r`, which is a valid path, so it does not catch this.

Secondary (same function): the doc comments were not updated for the new key.
The module doc (lines 1–4) still names only "`template`, `pull` and `keep`".
The function doc still says "template-then-pull-then-keep order", but goal 2
makes the order template, pull, keep, clone.

## What should happen

A cloud profile with `clone` reports exactly the one cloud message, whatever
the value is and whether or not `keep` is set. For a local profile nothing
changes: keep first, then path, as named test 4 pins. Both doc comments name
`clone`, and the function doc gives the four-key order.

## Root cause

The path check was written as a separate `if` after the
`cloud`/`keep` chain instead of being gated on `!cloud`. The doc comments
were left as they were before the key was added.

## Definition of done

- [ ] `grep -cE 'fn a_cloud_clone_reports_only_the_cloud_message\b' src/config/sandbox_template.rs` prints `1` (prints `0` today). The test uses a cloud profile with `clone = "src/x"` and compares the whole problem list with `assert_eq!` against the one cloud message.
- [ ] `cargo test --lib -- a_cloud_clone_reports_only_the_cloud_message` passes.
- [ ] `clone_needs_keep_and_a_local_profile` still passes, unchanged.
- [ ] `sed -n '/^\/\/\/ One profile/,/^pub fn profile_template_problems/p' src/config/sandbox_template.rs | grep -c clone` prints at least `1` (prints `0` today).
- [ ] `sed -n '1,4p' src/config/sandbox_template.rs | grep -c clone` prints at least `1` (prints `0` today).
- [ ] Mutation check 4: put the path check back outside the cloud branch (the 9232ccb8 shape). `a_cloud_clone_reports_only_the_cloud_message` FAILS. Paste its `FAILED` line and its `test result:` line.
