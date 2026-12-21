# Bug 1 on phase-02a: the edit_file and recall_context summaries name the wrong subject, or none

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-20)
**Filed:** 2026-12-20

## What's wrong

Measured at 53f11d0a with a probe test in an exported copy of the tree. Each line is the arguments, then what `summary()` returned:

```
edit_file {"path":"/etc/real","operation":"edit","old_string":"a","new_string":"b","dest_path":"/etc/other"} => [edit /etc/other]
edit_file {"path":"/etc/real","operation":"edit","old_string":"a","new_string":"b","dest_path":""}           => [edit ]
edit_file {"path":"/etc/src","operation":"copy","dest_path":"/etc/dst"}                                     => [copy /etc/dst]
recall_context {"turn_end":5}                                                                               => []
recall_context {"turn_start":5}                                                                             => [turn 5]
recall_context {"query":"","turn_start":3,"turn_end":5}                                                     => [""]
```

1. An `edit` whose arguments also hold a `dest_path` is announced as an edit of that other file. The daemon edits `path` and ignores `dest_path` (`src/daemon/executor/file_ops/write.rs`, the match on `operation`). An empty `dest_path` gives no file name at all; nothing before `summary()` turns an empty string into "absent".
2. A `copy` does not name `path`, the file being copied.
3. A recall with only `turn_end` is a valid call (`src/daemon/context/recall.rs`, `has_range`) and has no summary.
4. A recall with only `turn_start` reads every turn from there on, but the summary says one turn.
5. An empty `query` with a turn range recalls the range, but the summary shows only a pair of quotes.

## What should happen

Statement of work 4: every call with something to name has a summary; `edit_file` names the operation and path, and `recall_context` its query or turn range. The summary must name what the daemon will act on. Phase 02b draws it as the subject of an edit nobody was asked about.

## Root cause

`named_target` (`src/ai/types/pending_summary.rs`) takes `dest_path` in place of `path` whenever it is present, whatever the operation. `recall_summary`, in the same file, matches on whether `query` is present, not on whether it is empty, and has no arm for `turn_end` alone. The one new summary test calls each tool with minimal arguments only.

## Definition of done

- [ ] `a_file_edit_summary_names_the_file_it_acts_on` exists and passes. For `edit`, `create` and `delete`, with `dest_path` absent, empty, and set to another file, the summary holds the operation and `path`, and never the other file. For `copy` it holds both `path` and `dest_path`. With a `host`, it holds the host.
- [ ] `a_recall_summary_names_its_turn_range` exists and passes. `turn_end` alone gives a summary that holds the number. `turn_start: 5` alone gives a different summary from `turn_start: 5, turn_end: 5`. An empty `query` with turns 3 to 5 gives the same summary as those turns with no query. A non-empty `query` is still named.
- [ ] Mutation check 5 of the phase doc fails the first test.
- [ ] The four gates pass.
