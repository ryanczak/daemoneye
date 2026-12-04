# Bug 1 on phase-02c: `list_kits`'s name check is untested — the named skip test's invalid-name dir has no `kit.yaml`

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-03)
**Filed:** 2026-12-03

## What's wrong

The phase's code is correct and every gate passes; the reviewer re-ran
all four and the `kit_name_is_valid` mutation (red at
`src/config/kits.rs:138:9`, as the Update Log shows). The defect is in
one named acceptance test.

1. **`list_kits_skips_entries_without_a_kit_yaml` does not exercise the
   invalid-name case** (major). The acceptance criterion says the test
   shows that "a file, a dir without `kit.yaml`, and a dir with an
   invalid name are all skipped". The invalid-name dir is created empty
   (`src/config/kits.rs:163`):

   ```rust
   std::fs::create_dir(dir.join("BadName")).expect("mkdir");
   ```

   It has no `kit.yaml`, so `list_kits` skips it at the `read_to_string`
   of `kit.yaml` (`src/config/kits.rs:74`) whether or not the name check
   at `src/config/kits.rs:65` runs. The reviewer deleted that check
   (lines 65–67) and ran the store's tests:

   ```
   $ cargo test --lib config::kits 2>&1 | grep -E 'panicked|^test |test result'
   test config::kits::tests::kit_name_is_valid_refuses_paths_and_capitals ... ok
   test config::kits::tests::list_kits_of_a_missing_dir_is_empty ... ok
   test config::kits::tests::read_kit_reports_a_missing_kit ... ok
   test config::kits::tests::read_kit_returns_the_fixture_spec ... ok
   test config::kits::tests::read_kit_refuses_an_invalid_name ... ok
   test config::kits::tests::list_kits_skips_entries_without_a_kit_yaml ... ok
   test config::kits::tests::list_kits_reads_the_fixture_kits ... ok
   test result: ok. 7 passed; 0 failed; 0 ignored; 0 measured; 3423 filtered out; finished in 0.00s
   ```

   All green: no test pins the name filter. STANDARDS.md §3.3: "Check by
   mutation: break the production line and the test must fail."

2. **`read_kit_refuses_an_invalid_name`'s second assertion is vacuous**
   (nit). `src/config/kits.rs:185` asserts
   `!dir.parent().unwrap().join("etc").exists()`. A read never creates a
   file, so the assertion holds whatever `read_kit` does; it does not
   show that "nothing outside the kits dir is read". The first assertion
   (the `invalid kit name` error) does go red if the name check is
   removed, so the refusal itself is pinned. The executor may decline
   this item with reasoning.

3. **The store tests leak their temp dirs** (nit).
   `temp_kits_dir()` (`src/config/kits.rs:123–128`) calls
   `std::mem::forget(dir)` on the `TempDir`, so every `cargo test` run
   leaves four directories in `/tmp`. The executor may decline this item
   with reasoning (the pattern has precedent in `shell/session_tests.rs`).

## What should happen

1. `list_kits_skips_entries_without_a_kit_yaml` (or the test that
   carries the invalid-name case) puts a `kit.yaml` inside the
   invalid-name directory, so the only reason `list_kits` can skip it is
   the name. Deleting the name check at `src/config/kits.rs:65–67` must
   turn a test red.
2. (nit) The "nothing outside the kits dir is read" half of
   `read_kit_refuses_an_invalid_name` either observes something that
   would differ if `read_kit` read outside the kits dir — a `kit.yaml`
   planted where `../etc` would reach, whose content the result must not
   contain — or is removed.
3. (nit) The store tests remove their temp dirs when they finish.

## Root cause

The test builds the invalid-name case from an empty directory, so two
skip rules (no `kit.yaml`; invalid name) overlap on that entry and the
test cannot tell them apart.

## Noted, not part of this bug

`list_kits` and `read_kit` follow symlinks (`fs::metadata`,
`fs::read_to_string`). A symlinked kit dir, or a `kit.yaml` that is a
symlink, under `~/.daemoneye/kits/` is read wherever it points, masked.
This adds no capability: planting a symlink needs a shell, which is
approval-gated and can read the file directly, and `read_file` already
reads any user-readable path. Phase 02d's write path should refuse to
write through a symlinked kit dir; whether `read_kit` should also refuse
symlinks is the architect's call when drafting 02d.

## Definition of done

- [ ] Delete the name check at `src/config/kits.rs:65–67` (an edit, not
      `sed -i`), run `cargo test --lib config::kits`, and see a test go
      red. Paste the red, then restore the check and confirm
      `git diff -- src/config/kits.rs` shows only the test change.
      (Confirmed failing against `73f2078f`: the run above is all green.)
- [ ] `list_kits_skips_entries_without_a_kit_yaml` passes on the restored
      tree.
- [ ] All four gates pass on the final tree, pasted as captured.
