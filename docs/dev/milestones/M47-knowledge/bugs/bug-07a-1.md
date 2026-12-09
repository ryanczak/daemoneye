# Bug 1 on phase-07a: the catalog cap-search test stays green when the fix is reverted

**Severity:** major
**Status:** open
**Filed:** 2026-12-08

## What's wrong

All four gates pass on the reviewer's re-run (lib `4062 passed; 0
failed; 10 ignored`, 16 `test result: ok` lines, zero FAILED), the
`list_skills` refusal tests go red under their mutations, and
`skill list` prints as before. The defect is the test that is meant to
prove behaviour 3's cap search.

`catalog_lists_every_skill_when_a_larger_cap_fits`
(`src/skills/catalog_tests.rs:163`) calls `render_block(&entries, 434)`.
At budget 434 the pre-phase binary search finds a fitting cap on its
own, so the test passes with the fix reverted:

- **Mutation A**: step 2 of `render_block`
  (`src/skills/catalog.rs:120-126`) put back to the pre-phase binary
  search (`git show 7c3a5c24:src/skills/catalog.rs`, the
  `while lo <= hi` loop). Result:
  `cargo test --lib -- skills::catalog` →
  `test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 4060 filtered out`.
- **Mutation B**: the descending scan made ascending (drop `.rev()` at
  `src/skills/catalog.rs:120`, so the **smallest** fitting cap wins).
  Result: `test result: ok. 12 passed; 0 failed; ...`.
  No catalog test pins that the chosen cap is the **largest** one.

The reviewer measured the probe's block length f(C), using the real
header and the `shorten` rule (cap−1 chars plus the 3-byte `…`):
f(60) = 436, f(61) = 433, f(62) = 434, f(63) = 435, then one more byte
per step. At budget 434 the binary search probes 180, 119, 89, 74, 66
and then 62. f(62) = 434 fits, so it lists all five skills. Only budget
**433** separates the two searches. There the only fitting cap is 61,
and the binary search jumps from 62 straight to 60 and misses it. With
the test's budget changed to 433, Mutation A fails, as it should:

```
long must be listed: "... - s3 — ddd…\n(+1 more — list_skills)\n"
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4071 filtered out
```

The fixed code passes at 433
(`test result: ok. 1 passed; ...`).

The test's comment and the Update Log both claim "a binary search can
land on the smaller cap and never probe the larger one" at 434. That is
not true at 434, and the claim was never checked with a mutation. The
red-first line in the Update Log came from the spec's original budget,
430. At 430 the **fixed** code drops a skill too (433 > 430), so that
red line did not show the fix doing anything.

The spec's own figure was also wrong. "At C = 61 all five fit in
exactly 430 B" is 433 B with the real header. That is the architect's
arithmetic error, and the phase doc now carries the corrected figure.

## What should happen

Behaviour 3: "The search must return the **largest** C ≥ 60 at which
the block fits", including when the fit is not monotone. The catalog
tests must pin both parts:

- the non-monotone case, where a binary search over C misses the only
  fitting cap. The probe at budget 433 is one such case;
- that the cap chosen is the largest fitting one, not merely some
  fitting one.

## Root cause

The test's budget was chosen without measuring which budgets separate
the two searches, and no mutation run checked it. Nothing in the suite
asserts which cap was chosen; the tests check only that every skill is
listed.

## Definition of done

- [ ] With Mutation A applied (the pre-phase binary search in step 2 of
      `render_block`), `cargo test --lib -- skills::catalog` reports
      `FAILED`, naming a catalog test. On the current tree it reports
      `test result: ok. 12 passed` — confirmed at review.
- [ ] With Mutation B applied (the scan ascending, so the smallest
      fitting cap wins), `cargo test --lib -- skills::catalog` reports
      `FAILED`. On the current tree it reports `test result: ok. 12 passed`
      — confirmed at review.
- [ ] With neither mutation, `cargo test --lib -- skills::catalog`
      passes, and `catalog_lists_every_skill_when_a_larger_cap_fits`
      still exists, uses the reviewer's probe (four 61-char descriptions
      and one 300-char one), and asserts all five names, no overflow
      line, and the block within its budget.
- [ ] The test's comment states the measured byte lengths truthfully.
- [ ] Both mutation runs' `test result: FAILED` lines are pasted into
      the phase Update Log, and each mutation is reverted afterwards.
      Check with `git diff --stat -- src/skills/catalog.rs`, which must
      show only the intended changes.
- [ ] The four gates pass, and
      `find ~/.daemoneye -newer /tmp/de-m47-07a-marker` prints nothing
      after a fresh `touch` and `cargo test`.
