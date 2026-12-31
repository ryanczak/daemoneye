# Phase 06: When it is stuck

**Milestone:** M55 Native executor
**Status:** done
**Depends on:** 05
**Estimated diff:** ~800 lines, half of them tests
**Tags:** language=rust, kind=feature, size=m

Written by the architect, with no dispatch.

## Goal

An executor that goes nowhere is told so, and is stopped when that does not help. One that works is left alone, however long it takes.

## Behaviour

**1. Progress is a change of the product's files**, by an edit or by a command. It is a state of the files that the step did not have before: a change that is taken back and made again is no progress. The phase doc and the task list do not count.

**2. Four rules**, each over the replies of one step. Each says once what is wrong, with the results of that reply, and ends the step when it goes on.

| Rule | Told | Ends |
|---|---|---|
| The same call with the same result, and no change since. Calls between them do not matter, and a reply counts once. | 3 times | 6 times |
| Replies with no progress. A reply that only runs gates, with `run_checks` or by hand, does not count. | half of `stall_replies` | `stall_replies` |
| One file changed again and again while the quick check has no fewer errors. A count that rises is a new start, three times at most: code that parses again shows errors that were there before. | 6 replies | 15 replies |
| Replies with no tool call, or cut off at the token limit | each | 2 with no call, 4 that were cut off |

Work submitted again with the same refusal is a repeated call too, whatever its numbers and order. So is a call of a tool that the step does not have.

**3. A step that is ended** counts as failed. Its work is kept. The architect gets the rule, the last twelve calls, and the last errors of the quick check.

**4. `[factory.executor] stall_replies`**, 100 by default, 0 for never. The other limits are constants.

The first three rules are the executor's alone. The last one holds for every role.

## Out of scope

The name of the rule in the ledger (phase 08).

## Acceptance criteria

- [x] The limits, and what begins each count again: `a_circle_of_the_same_calls_is_told_and_then_ended`, `many_replies_without_a_change_are_told_and_then_ended`, `a_file_whose_errors_do_not_fall_is_told_and_then_ended`
- [x] What progress is: `a_command_that_changes_the_product_is_progress`, `a_gate_run_by_hand_is_no_stall`
- [x] Cut off replies: `replies_that_are_cut_off_again_and_again_end_the_step`
- [x] The end reaches the architect with its reason, the calls and the errors: `a_stuck_executor_goes_to_the_architect`, `who_looks_next_learns_the_last_errors_and_calls`
- [x] The replay: `the_recorded_runs` (on demand)

## Update Log

### Update — 2026-12-31 (architect)

- Written with the tests named above.
- **The limits are measured** on the last 250 sessions of rexyMCP in this project. In the 178 runs that completed, the same call gave the same result at most three times with no change between, and one file was changed at most 11 times while its errors did not fall. 98 turns without a change was the most but for one run, with test runs left out.
- **The replay** of those sessions through the rules, with `stall_replies = 100`:

  | Runs that | All | Told | Ended |
  |---|---|---|---|
  | completed | 178 | 50 | 1 |
  | failed hard | 69 | 66 | 25 |
  | were cancelled | 3 | 0 | 0 |

  The one good run had 162 turns with no change. rexyMCP's own rules had ended the 69 at 60 and later at 100 turns, so the replay cannot show how long the others would have gone on. It also cannot show what a run does once it is told. A reply was one call there; here it can be several, so a hundred replies are more work.

### Update — 2026-12-31 (architect, after the review)

- `bugs/bug-06-1.md` and `bugs/bug-06-2.md` are fixed, and the table and the replay above are of the rules as they are now.
- A step that asks for the same output of a job in the background six times is still ended. `run_checks` waits for a long check itself.

### Update — 2026-12-31 (architect)

- The third independent review approved this phase. The order of a refusal's lines has its test now.
