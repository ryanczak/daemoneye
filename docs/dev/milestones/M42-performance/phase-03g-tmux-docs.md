# Phase 03g — tmux docs: the docs describe a daemon that never runs tmux

**Milestone:** M42 — Performance & concurrency
**Status:** done (architect-written)
**Drafted:** 2026-11-29
**Depends on:** phase 03f (done)
**Tags:** language=markdown, kind=docs, size=s

## Goal

This is the last of the seven tmux-removal phases. See milestone
decision 6, and [`tmux-reevaluation.md`](../../../design/tmux-reevaluation.md)
§ 5 and its addendum.

After phases 03–03f, the daemon runs no tmux and reads no tmux state. The
chat client still uses tmux, but only as its terminal, through
`src/cli/tmux_client.rs`. The docs still describe the 1.x observer. This
phase rewrites the stale passages.

The architect writes this phase rather than an executor. Docs-heavy
phases have stalled the executor repeatedly, which is the
glm-read-paralysis note.

The PE approved the `docs/architecture.md` sections as part of option A
on 2026-11-29: proposal § 5, "the stale docs, for the chosen option".

## Spec

1. **`docs/architecture.md`**
   - The introduction: the daemon reads no tmux state.
   - § 1.4 becomes "Persistence layer and the tmux client". Its
     `src/tmux/` bullet is replaced by a `src/cli/tmux_client.rs` bullet,
     which says that M42 removed the pane poller.
   - § 2.1, steps 1–3: no `$TMUX_PANE`, `tmux_session`, `target_pane` or
     pane snapshot. The snapshot is the shells context, and the approval
     panel names `user@host:sN`.
   - § 2.2: the "tmux hooks → IPC" bullet is deleted. The catch-up brief
     is presence-driven and built from the notice journal.
   - § 4: the "No terminal multiplexer" non-goal no longer says
     "Everything visual is a tmux pane". The "single daemon serves the
     tmux sessions" clause becomes "the chat clients", and remote
     execution names `[hosts.*]`.
   - The 2.0 note says M27 removed tmux execution and M42 the observer.
     The shell-engine section no longer says `"tmux"` remains the
     default.
   - The M5 history paragraphs keep their tmux mentions, because they
     record what was true then.
2. **`README.md`**
   - The "Any terminal, no tmux" bullet.
   - The tmux row of the requirements table.
   - § "Inside tmux (optional)": the pane-awareness and bell-recovery
     bullets are replaced by what the client really does: it fits its
     pane, passes OSC 7501 through, and copies with `y`. A new bullet
     records the 2.14 removal and the warn-and-ignore keys.
3. **`CLAUDE.md`**
   - The architecture overview sentence.
   - Lifecycle step 2.
   - The `[Catch-up]` paragraph: it is set by `record_chat_detach` and
     cleared by `handle_chat_attach`, not by `NotifyClient*`.
   - The `src/shell/ansi.rs` row.
4. **`assets/prompts/sre.toml`**
   - "Where commands actually run".
   - `/clear` no longer "keeps pane".
   - `var/log/panes` is labelled as legacy 1.x scrollback, swept by age.

## Acceptance criteria

- [x] `grep -nE 'SessionCache|tmux hooks|target_pane|TMUX_PANE|Everything visual is a tmux|remains the default' docs/architecture.md`
      prints nothing.
- [x] `grep -nE 'pane summaries|Pane awareness|Bell recovery|PANE MAP' README.md CLAUDE.md`
      prints nothing.
- [x] `grep -nE 'NotifyClient|read-only observer' CLAUDE.md` prints
      nothing.
- [x] `grep -nE 'tmux is read-only context|keeps pane' assets/prompts/sre.toml`
      prints nothing.
- [x] `tests/doc_truth.rs`, `tests/hygiene.rs` and `tests/tmux_read_only.rs`
      pass, and all four gates pass.

## Update Log

<!-- entries appended below this line -->

### Update — 2026-11-29 (done, architect)

**Spec.** Every item in the Spec was applied as written.

**Extra stale spots** that the acceptance greps turned up, fixed in this
phase:
- **`docs/architecture.md` § 2.4.** The managed-artifact tools "carry no
  `target_pane`" now reads "take no `host`". The operator-filesystem
  tools no longer act on "whatever host `target_pane` points at"; they
  act on the daemon host, or on a configured host named with `host`.
- **The 2.0 note.** "replaces the tmux substrate of § 1.4" now reads
  "replaces the 1.x tmux substrate".
- **`CLAUDE.md`, the `src/shell/status.rs` row.** "pane summaries" now
  reads "shell-screen summaries (`shell/screen.rs`)".

**Acceptance greps.** All four print nothing.

**Gates.** Each was run once, on the final tree, which includes phase
03f's takeover comment edit:
- `cargo fmt --all -- --check`: clean.
- `cargo build`: `Finished`.
- `cargo clippy --all-targets --all-features -- -D warnings`: `Finished`.
- `cargo test`:

```
test result: ok. 3264 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 136.40s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.40s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.24s
test result: ok. 13 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.37s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.85s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.75s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

