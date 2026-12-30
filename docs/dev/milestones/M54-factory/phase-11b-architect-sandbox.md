# Phase 11b: The architect's commands in a sandbox

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-11
**Estimated diff:** ~350 lines of code, ~450 of tests
**Tags:** kind=feature, size=m

## Goal

With the sandbox on, no command of a factory run runs on the host. The review of phase 11 found that the architect's did: an escalation runs the gate that failed, and a takeover runs them all, on code that the executor wrote. Approved by the PE 2026-12-30.

## Behaviour

1. **With `[sandbox] enabled`,** the commands of every architect step (scope, draft, escalate, takeover) run in a factory sandbox, local or cloud, by the same rule as the gates (`[factory.sandboxes]`, the memory budget, waiting). It is opened before the model is called, so one that cannot be had parks the run as it does for a review. It is removed when the step ends.
2. **What the step edits is there when a command starts:** the sandbox's checkout is made the same as the worktree, new and deleted files included, ignored ones not. `HEAD` there is the step's start commit, so `git diff` and `git status` say what they would say in the worktree. A file that is the same is not written again, so a build stays warm.
3. **What a command changes comes back in a takeover alone,** through a git bundle that is only read as data, as the executor's work does (`StepTree::take`). In the other steps it is dropped before the next command: they write docs, with `edit_file`.
4. **When the changes do not come back,** the result says so beside the command's output, and the next command starts from the worktree again.
5. **The step's prompt says which of the two holds.** With the sandbox off nothing changes.
6. **The diff checks at the end of a step are the same:** a protected path or a manifest that a command changed parks the run.
7. **The docs say what holds then:** the README, `docs/security.md`, CLAUDE.md, and the two sentences of § 2.9 of `docs/architecture.md`.

## Spec

1. **The worktree's state as a commit** — `step_git/take.rs`: a commit of the files now on top of the step's start, in the driver's own git directory and on no branch of the repository, and a bundle of it.
2. **The place** — `src/daemon/factory/work_box.rs`: a `CommandPlace` that brings in, runs and brings out.
3. **Wiring** — `role_runner.rs` opens the sandbox for each role step; `role_prompt.rs` has the two texts.
4. **Docs** — behaviour 7.
5. **Evidence** — the gates, and `tests/factory_sandbox_live.rs` with a real local sandbox.

## Acceptance criteria

- [x] The four gates pass.
- [x] A test for each of behaviours 1 to 6 runs the real scripts through the fake `sbx`, and fails when its behaviour is taken out.
- [x] With the sandbox on, no architect step starts a command on the host.
- [x] The live factory sandbox contract passes, with an edit in and a change out through a real sandbox.
- [x] The texts of behaviour 7 agree with the code.

Added at the review of 2026-12-30; each fails on `de324f7f`:

- [x] A test has a takeover's change come back from a `de-cloud-factory-*` sandbox, over a fake `sbx` that refuses a call on one without `--cloud` ([bug-11b-1](bugs/bug-11b-1.md)).
- [x] A test has a tracked file that git ignores come back when one command removed it and the next made it again ([bug-11b-2](bugs/bug-11b-2.md)).
- [x] `grep -c 'cannot change what the gates build with' docs/security.md` prints 0, and the section says who can write the checks' cache ([bug-11b-3](bugs/bug-11b-3.md)).
- [x] A test has a file that only the person's ignore file covers stay in the sandbox and out of the worktree ([bug-11b-4](bugs/bug-11b-4.md)).
- [x] A test has the next command run after one that left an unreadable file or a read-only directory ([bug-11b-5](bugs/bug-11b-5.md)).

Added at the second review of 2026-12-30; it fails on `cb3125b6`:

- [x] A test has the architect's own new file stay in the worktree, and come back to the sandbox, after a takeover's command made git pass over it: by an ignore rule, and by a closed directory ([bug-11b-6](bugs/bug-11b-6.md)).

Added at the third review of 2026-12-30; each fails on `ad00d966`:

- [x] A test has the architect's edit of a file, and the removal of another, stay as they are when one command made git ignore them and a later one took the rule out ([bug-11b-7](bugs/bug-11b-7.md)).
- [x] `a_takeover_leaves_what_it_leaves_without_a_sandbox` fails with the `work_box.rs` of `cb3125b6` and with that of `ad00d966` ([bug-11b-8](bugs/bug-11b-8.md)).

## Out of scope

- The architect's `read_file` and `edit_file`, which stay on the host, held to the worktree.
- `daemoneye factory answer` from a shell (documented in phase 11).

## Update Log

### Update — 2026-12-30 (written by the architect, no dispatch)

- **Done:** `src/daemon/factory/work_box.rs` (the place that follows the worktree), `StepTree::files_now` / `give` / `taken`, one way out of a sandbox shared with the executor's (`bring_out`), the sandbox for every role step in `role_runner.rs`, the two prompt texts, and the docs with § 2.9.
- **Decided on the way:** the architect has a build cache of its own (`…/architect`). With the checks' it could change what its own takeover is judged with, and the executor's can be emptied while a sandbox that rests still has it.
- **Gates:** format, build and clippy clean; every test binary passed: 5939 passed, 0 failed, 20 ignored; `cargo test --doc` ok.
- **Mutations:** 16 faults, each alone. 15 make a test fail. The one that does not makes the sandbox's own index anew each time, which gives the same files and only reads them again.
- **Live:** `tests/factory_sandbox_live.rs` passed on the installed sbx. An edit in, a command and its changes out took 2.5 s; a command that changed nothing 0.9 s. The sandboxes before and after are the same.
- **Known:** each architect step now opens a sandbox (about 40 s for the built-in profile), also one that runs no command. A sandbox that is lost in the middle of a step is an error to the model, as it is for the reviewer.

### Review verdict — 2026-12-30

- **Verdict:** bounced
- **Bugs:** bug-11b-1 to 3 (major), bug-11b-4 and 5 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect, and so no telemetry record
- **Verified at review:** the four gates at `de324f7f`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5748 passed, 0 failed, 12 ignored); `cargo test --doc` ok. `tests/factory_sandbox_live.rs` passed on sbx v0.57.0 in 95 s (in, run and out 1.8 s; a command that changed nothing 0.5 s), and `sbx ls` was the same before and after. No file under the real `~/.daemoneye/etc` changed. The mutations were read in the log, which names no failing run, and were not repeated.
- **Trials,** in a scratch worktree over the fake `sbx`: a cloud sandbox (bug 1); a tracked file that is ignored (bug 2); the person's ignore file (bug 4); unreadable files and read-only directories (bug 5). These behaved: files and directories that swap places, on either side and over ignored ones; links, one to `/etc/passwd` among them; executable bits; names with a line break, a quote and a backslash; `eol=crlf` and `ident` attributes; a submodule, empty and with files in it; a commit, a stash, another branch and `git gc --prune=now` by a command; a clean filter set in the sandbox's `.git/config`.
- **Read and found right:**
  - Every command of a role step goes to its place when there is one, and a step without its sandbox does not call the model. No path leads back to the host.
  - What comes out is a plain file under a size limit, and is read by the driver's own git directory with `fsckObjects`. No filter, hook or config of the sandbox has a part in it, and git writes no `.git` and through no link.
  - The step's end compares the worktree with its start as before, so a protected path or a manifest that came back parks the run.
  - The sandbox is released after the model loop however that ended, and at the end of the drive. A stop lets a step at work finish. A daemon that ends in between leaves it to the startup sweep.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. From reading: when `exec` itself fails (a command that kills its own parent, or a lost call), a takeover's changes are not looked at. The result says that the command did not run to its end, but not that what it changed is dropped.
  2. From reading: when git on the host ends in the middle of `take` (its time limit, a full disk), the worktree can have a part of the changes, while the result says that they are dropped.
  3. The size limit is of the bundle, which is compressed. A file of zeros far larger than it passes and is written out on the host. The executor's way out has the same.
  4. A file that git ignores in the worktree is overwritten without a word when a command stops ignoring it and makes one of that name.
  5. The prompt says that the checkout "has your edits". One to a file that git ignores is not there.
  6. A command that adds to the sandbox's `.git/info/exclude` hides its new files from the way back.
- **Calibration:** none

### Update — 2026-12-30 (bug-11b-1 to 5 fixed; ready for its second review)

- **1, cloud:** the way out names a cloud sandbox with `--cloud`. The fake `sbx` now refuses a call without it, for every test.
- **2, ignored but tracked:** both scripts begin their index at the step's start, as the worktree's own does.
- **3, the promise:** `docs/security.md` and `cache.rs` say that the code under review can write the checks' cache when the gates or the reviewer run it.
- **4, own ignore rules:** the person's ignore file and `.git/info/exclude` hold in the sandbox too. They are written before each way, so a command cannot hide a file with rules of its own (note 6 of the review).
- **5, closed files:** a way that fails is tried once more with the files opened to their owner.
- **Notes taken up:** 1 and 2 (what the result says when changes did not all come back), 5 (the prompt on ignored files).
- **Left as they are:** the size limit counts the compressed bundle, and an ignored file in the worktree is overwritten when a command makes a tracked one of its name; the executor's way out has both. Git passes over a new directory that it cannot open, on the host as well.
- **Mutations** on the fixes, by the test that fails: the index kept from before, `a_tracked_file_that_git_ignores_is_kept`; no `chmod`, `what_nothing_can_read_or_remove_stops_no_command`; no rules, the command's own rules, a directory in their place, or no ignore file, `the_persons_own_ignore_rules_hold_there`; no `--cloud`, `a_takeover_works_in_a_cloud_sandbox`; a silent lost command, `a_command_that_did_not_end_says_that_its_changes_stay_there`. A `git add -u` that no test missed was not needed, and is gone.

### Review verdict — 2026-12-30 (second review)

- **Verdict:** bounced
- **Bugs:** bug-11b-6 (major), from the fix of bug-11b-2
- **Executor:** Claude Code (direct); there was no executor run to inspect, and so no telemetry record
- **Verified at review:** the four gates at `cb3125b6`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5753 passed, 0 failed, 12 ignored); `cargo test --doc` ok. `tests/factory_sandbox_live.rs` passed on sbx v0.57.0 in 95 s, and `sbx ls` was the same before and after. No file under the real `~/.daemoneye/etc` changed. The mutations were read in the log and not repeated.
- **bug-11b-1 to 5 are fixed:** each definition of done is met. The trials of the first review for 2, 4 and 5 were repeated in a scratch worktree and now end as they should. For 1 the new test does what the trial did, over a fake `sbx` that refuses a cloud name without `--cloud`; no cloud sandbox was made.
- **Trials of the fixes,** in a scratch worktree over the fake `sbx`:
  - A random walk of edits on the host and commands in the sandbox (removed, made, closed, linked and executable files, directories in a file's place, ignore rules), 120 steps for each of 8 seeds. After each step the files on both sides were compared by an index of their own. This found bug 6 (2 seeds). Where a command took an ignore rule away, a file that the worktree had all along showed up on the host only until the next command.
  - Files that did not change keep their time, new ones and tracked ones that git ignores included.
  - The retry's `chmod` goes through no link: a file with mode 400 outside kept it.
  - Ignore rules with a `%s`, a quote, a `\r`, an escaped `!` and an anchor, 98 KB of them, and too many.
- **Read and found right:** `bring_out` for the executor is as before, since its sandbox is local. The sentences in `docs/security.md`, `cache.rs` and `role_prompt.rs` are true of the code.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. When a command puts a file in the place of `.git/info`, no later command of the step runs (`mkdir: Already exists`). The model is told.
  2. From reading: a NUL in the person's ignore file cannot be in an argument, so no command would run.
  3. When the ignore rules are too many, only the daemon's log says that the sandbox has none.
- **Calibration:** none

### Update — 2026-12-30 (bug-11b-6 fixed; ready for its third review)

- **Cause:** a file missing from the pack is removed from the worktree, and the pack left out a file that git passed over. The pack's index now begins as the worktree's files from before the command, so a file that is still there stays in it, ignored or not. The tracked files that only the step's start had are looked for by name (bug-11b-2).
- **Closed directories:** git only warns of one that it cannot open. The scripts take the warning for an error on the first try, so the retry opens it.
- **A test against the sandbox being off:** `a_takeover_leaves_what_it_leaves_without_a_sandbox` does the same random edits and commands in a plain directory and through the sandbox, and compares what git would keep after each. 3 seeds of 20 steps in the suite; `DE_WALKS=40` was run once by hand and passed.
- **Notes taken up:** 1 (a file in place of `.git/info`) and 2 (a NUL in the ignore file, with no test of its own). Note 3 stays: only the daemon's log says that there were too many rules.
- **Mutations:** nine on the shared part and both scripts, each caught by at least one test.
- **Gates:** format, build and clippy clean; 5946 tests passed, 0 failed, 20 ignored; `cargo test --doc` ok; `factory_sandbox_live` passed in 106 s, `sbx ls` the same before and after.

### Review verdict — 2026-12-30 (third review)

- **Verdict:** bounced
- **Bugs:** bug-11b-7 (major), bug-11b-8 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect, and so no telemetry record
- **Verified at review:** format, build and clippy clean at `ad00d966`; every test binary passed (5946 passed, 0 failed, 20 ignored); `cargo test --doc` ok. `tests/factory_sandbox_live.rs` passed on sbx v0.57.0 in 99 s, and `sbx ls` was the same before and after. No file under the real `~/.daemoneye/etc` changed.
- **bug-11b-6 is fixed:** its definition of done is met, and both of its ways, tried again, keep the file on both sides. The trials of bugs 2, 4 and 5 end right as well.
- **Trials of the fix,** in a scratch worktree over the fake `sbx`:
  - The random walk of the second review, 120 steps for each of 10 seeds, the two that found bug 6 among them: both sides have the same files after each step.
  - A walk against a plain directory that compares every file on disk, ignored ones too. With ignore rules that are added and closed directories: 60 seeds of 40 steps, no difference. With rules taken out as well: 3 of 60 seeds differ. One is bug 7; two are an empty directory that git does not carry.
  - A tracked file that the step removed and a command made again, ignored, unreadable and with a line break in its name, comes back. So does a change to a file that the same command starts to ignore. A file named as git's warning does no harm.
- **Notes, not blocking:**
  1. A command that breaks the checkout's `.git` stops all later commands of the step, or their way back: mode 555 on it, mode 000 on `.git/info`, `core.bare` or `core.worktree` in its config, a directory in the place of `factory-index` or `factory-gone`. The model is told each time.
  2. A tracked and ignored file that the step removed, made again by a command that closes its directory with mode 000, does not come back, and nothing is said: `git ls-files -o` only warns. The retry looks for the warning of `git add` alone.
  3. Empty directories go neither way, as with git.
- **Calibration:** none

### Update — 2026-12-30 (bug-11b-7 and 8 fixed; ready for its fourth review)

- **The cause of 2, 6 and 7 is one:** a file that git ignores by now was followed by one side only. Both sides now note the files that they had at once (`.git/factory-shared` in the sandbox, `shared` in the step's own git directory on the host), and such a file goes both ways, ignored or not. Any other ignored file goes neither way: it is the build's.
- **A file that the sandbox never had**, since git ignored it, is not replaced by a command's file of its name: the command's changes do not come back, and its result names the file (`StepTree::take_back`). The executor's way out keeps `take` as it was.
- **Note 2 of the review:** the look for the shared files heeds git's warning of a closed directory as well.
- **The comparison test (bug-11b-8)** compares every file that both sides had at once, ignored or not, takes ignore rules out again, closes directories and makes links. It fails with the scripts of `cb3125b6` and `ad00d966` at the seeds of the suite. It found one fault of this fix before the commit: a tracked file that was removed before the first command. 120 more walks of 20 steps pass (`DE_WALK_FROM`, `DE_WALKS`).
- **Mutations:** twelve, each caught by at least one test, four of them only after new cases were added.
- **Left:** notes 1 (a command that breaks the checkout's `.git`; the model is told) and 3 (empty directories go neither way).
- **Gates:** format, build and clippy clean; 5949 tests passed, 0 failed, 20 ignored; `cargo test --doc` ok; `factory_sandbox_live` passed in 98 s, `sbx ls` the same before and after.

### Review verdict — 2026-12-30 (fourth review)

- **Verdict:** escalated
- **Bounces:** 3 (bug-11b-1 to 5; bug-11b-6; bug-11b-7 and 8), all fixed by the architect
- **Executor:** Claude Code (direct); there was no executor run to inspect, and so no telemetry record
- **Scope deviations:** none
- **Verified at review:** format, build and clippy clean at `a92ca6cf`; every test binary passed (5949 passed, 0 failed, 20 ignored); `cargo test --doc` ok. `tests/factory_sandbox_live.rs` passed on the local sbx in 96 s, and `sbx ls` was the same before and after. No file under the real `~/.daemoneye/etc` changed.
- **bug-11b-7:** its steps now leave `v2` and no `lib/other`, whether a command or `edit_file` made the ignore rule. The trials of bugs 2, 4, 5 and 6 end right as well.
- **bug-11b-8:** the comparison test fails with the code of `cb3125b6` and with that of `ad00d966` (`work_box.rs` and `take.rs`), both at seed 4. With the scripts of `ad00d966` alone beside the new `take.rs` it passes at the suite's four seeds and fails at seed 6: the host's half of the fix covers those four. Its rule for what it leaves out is not too wide: at the suite's seeds it compares 396 of 399 shared files.
- **Trials of the fix,** in a scratch worktree over the fake `sbx`:
  - The walk against a plain directory, up to 40 steps for each of 160 walks (80 seeds, with and without rules taken out). Four differ, each through an empty directory, which git does not carry. Four end at the new refusal to replace a file that the sandbox never had, with its message.
  - The random walk of the second review: 120 steps for each of 6 seeds, both sides the same after each.
  - A new sandbox in the middle of a step, with the host's list kept: an ignored file goes in and comes back.
  - Shared names that become a link, a file, a directory or a git repository; names that look like patterns.
  - 20,000 tracked files: 0.4 to 0.9 s for a command that changes nothing, 1.5 s for one that makes 5,000 files.
- **Notes, not blocking:**
  1. `PACK_SCRIPT` notes the files of its commit as shared before they have come back (`share "$work"`, before the size check and before the worktree takes them). When they do not, the sandbox's list has names that the worktree never had. A command makes a `dist/` that is too large, the architect ignores `dist/`, and the next command that builds it is too large again, so its other changes do not come back either. The same holds after the refusal to replace an ignored file. The model is told each time, and a command that does not make those files works. At `ad00d966` the ignore rule was enough. Worth a small fix.
  2. After a restart in the middle of a step, a shared and ignored file that the step had removed, and that a command makes again, does not come back while it is ignored: the new sandbox does not know its name.
  3. As before: a command that breaks the checkout's `.git` stops the later ones, and the model is told; empty directories go neither way.
- **Calibration:** none
