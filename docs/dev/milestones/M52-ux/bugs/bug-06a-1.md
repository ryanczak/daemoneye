# Bug 1 on phase-06a: the stale use-when check cannot fail, and no test proves a group load passes

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-21)
**Filed:** 2026-12-21

## What's wrong
1. `every_deferred_group_says_when_to_use_it` (`src/ai/tools/dispatch_tests.rs`) checks "every line names a group in `TOOLS`" by reading the group names back out of `deferred_catalog_text()`. That text is built from the groups in `TOOLS`, so the check can never fail. A stale entry in `GROUP_USE_WHEN` (`src/ai/tools/schema.rs`) is never rendered and never seen: adding `("config", "use when stale")` to the table leaves the test green.
2. The Update Log says the group-pass assertion of `load_tools_passes_only_for_an_accepted_group` (`tests/prompt_eval.rs`) moved to the `skills` case. It did not: the `config` assertions were flipped to `!passes(..)`, and no test checks that `load_tools` of an accepted group passes. Mutating `passes()` to never pass a group load leaves `cargo test --test prompt_eval` green.
3. Minor: the `["nope"]` assertion in `dispatch_meta.rs` `core_group_tests` checks only `Unknown group(s): nope`, not that the valid groups are listed.
4. Minor: `e2e_load_tools_catalog_text` asserts nothing; it only prints.

## What should happen
The phase spec: "a line for a group that does not exist fails a test", and an unknown group is "refused with the valid groups listed". The eval's scoring rule (a `load_tools` naming an accepted group passes) must be pinned by a test.

## Root cause
The test compares the catalog with `TOOLS`, both derived from `TOOLS`, instead of comparing the `GROUP_USE_WHEN` table itself with `TOOLS`.

## Definition of done
- [x] Adding a stale `GROUP_USE_WHEN` entry fails `every_deferred_group_says_when_to_use_it`.
- [x] Making `passes()` reject every group load fails `load_tools_passes_only_for_an_accepted_group`.
- [x] Dropping the valid-groups list from the unknown-group refusal fails the `core_group_tests` test.
- [x] `e2e_load_tools_catalog_text` asserts or is gone.
