# Phase 11: Docs

**Milestone:** M54 Factory foundations
**Status:** in-progress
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
