# Phase 11: Docs

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-10d3
**Estimated diff:** ~250 lines, nearly all text
**Tags:** kind=docs, size=s

## Goal

A person who reads the README can set up the factory, start a run and answer it, and knows what it protects against. Whoever works on the code finds the factory in CLAUDE.md and `docs/architecture.md`.

## Behaviour

1. **README:** a section on the factory (what it does, when it asks and what each answer means, what it needs, where the work runs, what it costs), `[factory]` in the configuration, a row for each `daemoneye factory` command, the `factory` notice source and its default route, `var/factory/`.
2. **`docs/security.md`:** what holds in a run, and that there is no barrier with the sandbox off.
3. **CLAUDE.md:** the factory's modules and the rules that must not be broken.
4. **The base prompt:** a project can also be answered in `top`. No text calls the factory unfinished: the command help, the configuration reference and the module docs.
5. **`docs/architecture.md`** changes only with the PE's approval of [architecture-proposal.md](architecture-proposal.md).

## Spec

1. **Texts** — behaviours 1 to 4, from the code.
2. **Architecture** — the proposal, then the change once it is approved.
3. **Evidence** — the gates; the commands and examples of the README tried under a temporary home.

## Acceptance criteria

- [x] The four gates pass, `doc_truth` and the configuration reference's test included.
- [x] No link inside the README leads nowhere, and its `factory.toml` and `[factory]` examples load.
- [x] `grep -rn 'Nothing reads the section yet\|answer and stop (phase 06)' src` prints nothing.
- [x] `docs/architecture.md` has what the PE approved.

Added at the review of 2026-12-30; each fails on `9c267b30`:

- [x] `sed -n '/^## The software factory/,/^---/p' docs/security.md | grep -ci architect` prints 1 or more (bug-11-1).
- [x] `sed -n '/^\*\*Where the work runs/,/^\*\*What it costs/p' README.md | grep -ci architect` prints 1 or more (bug-11-1).
- [x] `grep '^\*\*What it costs' README.md | grep -c 'rexymcp.toml'` prints 1 (bug-11-2).
- [x] `sed -n '/^## The software factory/,/^---/p' docs/security.md | grep -ciE 'yolo|shell'` prints 1 or more (bug-11-3).
- [x] The definitions of done of [bug-11-4](bugs/bug-11-4.md) and [bug-11-5](bugs/bug-11-5.md) are met.

## Out of scope

- The CHANGELOG entry, which is written at the release (phase 12).

## Update Log

### Update — 2026-12-30 (behaviours 1 to 4 done; waits for the PE)

- **Done:** the README, `docs/security.md`, CLAUDE.md, the base prompt, and the stale words in the source. `docs/architecture.md` is untouched: its change is in [architecture-proposal.md](architecture-proposal.md).
- **Tried under a temporary home:** `factory new`, then `factory add` with the README's `factory.toml` in place; `config check` on its `[factory]` example (0 errors). No link inside the README leads nowhere.
- **Gates:** format, build and clippy clean; every test binary passed, the library in 8 processes: 5736 passed, 0 failed, 12 ignored; `cargo test --doc` ok.
- **Found, for phase 12:** the workspace check says of `factory-architect` and `factory-reviewer` that without their model "its runs use the default model". A factory run does not: it refuses to start.

### Update — 2026-12-30 (the architecture change applied; ready for review)

- **Approved:** the PE approved [architecture-proposal.md](architecture-proposal.md) as written. `docs/architecture.md` now has it: § 2.9, the non-goal and the named agents' wording in § 4, the introduction, and the table and "Next" in § 5.
- **Checked:** `doc_truth`, `cargo fmt --all -- --check`, and `cargo clippy --all-targets --all-features -- -D warnings` pass. Nothing under `src/` changed since the gates of the entry above.

### Review verdict — 2026-12-30

- **Verdict:** bounced
- **Bugs:** bug-11-1 to 3 (major), bug-11-4 and 5 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `9c267b30`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5736 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **`docs/architecture.md`:** § 2.9 is the proposal's text to the character, and the other changes are the proposal's too, but for line breaks. Nothing else in the file changed.
- **For the PE,** since only the PE can change § 2.9. Two of its sentences are not true of the code:
  1. "With `[sandbox] enabled`, commands run in `de-factory-*` sandboxes": the architect's run on the host (bug-11-1). The other way out is to change the code.
  2. "No tool of a model can": a shell command can, with YOLO, with `commands = "allow"`, or from a factory role on the host (bug-11-3).
- **Read against the code and found true:** the commands and their arguments, the defaults of `[factory]`, the presets, what `new` and `add` write, the other parks and answers, the retry times, the default routes, the paths, the ghost refusals, the driver's own git directory, and the reworded comments and help.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The status line still said `in-progress` when the phase came to review.
  2. § 2.9 says that an architect's step that leaves the docs parks the run. A takeover does not (`src/factory/diffcheck.rs`); the bullet on escalation implies it.
  3. The daily spend cap parks as `quota` as well. The README names only a provider's limit.
  4. A `quota` or `infra` park is not under NEEDS YOU, and only the first of a streak reaches the chat. "A park reaches every chat, … NEEDS YOU" comes right after those two and reads as if it held for them.
  5. `cache_max` is looked at before a sandbox opens, so a cache can grow past it while one is open.
- **Calibration:** none

### Update — 2026-12-30 (bugs 11-1 to 11-5 fixed in the texts; blocked on the PE)

- **Fixed:** the README, `docs/security.md`, CLAUDE.md and two comments in `role_runner.rs` now say what the code does: the architect's commands run on the host, which costs are counted, when a shell can answer a park, what parks as `infra`, and what a turn budget and a first gate failure lead to.
- **Blocker, for the PE:** two sentences of the approved § 2.9 of `docs/architecture.md` are false. "With `[sandbox] enabled`, commands run in `de-factory-*` sandboxes" leaves out the architect's, and "No tool of a model can" answer a park leaves out a shell command.
- **The first is more than wording.** An exit criterion of the milestone says that with the sandbox on "no step sees `~/.daemoneye` or the user's secrets". The architect's commands on the host can read both. Either they move into a sandbox, or the criterion changes.

### Update — 2026-12-30 (the PE decided; ready for its second review)

- **Decided:** the PE chose the code change, [phase 11b](phase-11b-architect-sandbox.md), and approved the correction of the two sentences of § 2.9. The texts that bug-11-1 asked for now say what holds after 11b.

### Review verdict — 2026-12-30 (second review)

- **Verdict:** escalated
- **Bounces:** 1 (bug-11-1 to 5, fixed by the architect in `a0276af8`, and bug-11-1 by the code of phase 11b, `de324f7f`)
- **Executor:** Claude Code (direct); there was no executor run to inspect, and so no telemetry record
- **Verified at review:** the four gates at `de324f7f`: format, build and clippy clean; every test binary passed, the library in 8 processes (lib 5748 passed, 0 failed, 12 ignored); `cargo test --doc` ok. No file under the real `~/.daemoneye/etc` changed.
- **The bugs' definitions of done are met,** each command run again. Read against the code: `role_runner.rs` gives every role step's commands to a sandbox when it is on; `record_cost` in `dispatch.rs` gives $0 without a model entry; `state.rs` sends a first gate failure back to the executor and the rest to the architect; the daily cap parks as `quota`, a sandbox that does not start as `infra`.
- **`docs/architecture.md`:** § 2.9 is the proposal's text to the character, but for the two sentences whose correction the PE approved on 2026-12-30. Nothing else in the file changed since `9c267b30`.
- **Not part of this verdict:** what phase 11b added to `docs/security.md` about the build caches is not true (bug-11b-3), and is fixed there. Until bug-11b-1 is fixed, "a takeover's changes come back" is not true of a cloud sandbox; there the code gives way, not the text.
- **Scope deviations:** none.
- **Notes, none blocking:** the README and § 2.9 name the chat's agent alone as able to run `daemoneye factory answer` unasked. With the sandbox off a role's command can too, as `docs/security.md` says; the README links there.
- **Calibration:** none
