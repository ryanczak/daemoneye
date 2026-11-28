# Phase 21 — tooling

**Milestone:** M41 — Correctness & reliability
**Status:** todo
**Drafted:** 2026-11-28
**Depends on:** 20
**Estimated diff:** ~200 lines
**Tags:** language=rust, kind=bugfix, size=s

## Goal

Close **issue #17** and **issue #18**.

1. **#17: `sandbox status` is always unavailable on current sbx**
   (`src/daemon/executor/sbx.rs`, `classify_version` and
   `classify_preflight`).
   - **The colon.** `classify_version` demands the token `version:`, but
     sbx 0.54.0 prints `sbx version v0.54.0 4bec4a5…`, with no colon,
     so every preflight fails as `UnrecognisedVersion`. The test
     fixtures only use the old colon form.
   - **The second parse.** `classify_preflight` throws away the version
     `classify_version` returns and parses it again with a hard-coded
     `nth(2)`.
2. **#18: `audit-prompts` reports existing files as unknown paths**
   (`src/config/path_audit.rs`, `classify_text`; the CLI is
   `src/cli/commands/audit_prompts.rs`). A real install reports 22 of 47
   findings for files that exist, so the command never passes.
   - **Exact matching.** `classify_text` matches a literal exactly
     against the hand-kept `INVENTORY`. That table lists directories and
     a few well-known files, so a file inside a known directory, such as
     `scripts/pw.py` or `memory/knowledge/x.md`, is `Unknown` even when
     it exists.
   - **Placeholders.** `normalise` collapses only placeholders written
     with `<…>`. `var/run/shells/sN.lock` and
     `var/log/events/events-YYYYMMDD.jsonl` are documentation, and they
     can never match.
   - **Arguments in the literal.** Outside a fence, a backtick span is
     taken whole. So `scripts/opnsense-rules-write.py --firmware-status [--refresh]`
     becomes one literal, arguments included.

## Required behaviour

1. **`classify_version`** accepts a first stdout line in which:
   - token 0 is `sbx`;
   - token 1 is `version` **or** `version:`;
   - the version is the **first later token** that starts with `v`.

   It returns that token. With no such token, the result is the same
   `Err` as today.
2. **`classify_preflight`** returns the version `classify_version`
   produced, unchanged. The `nth(2)` re-parse goes.
3. **`normalise`** also truncates at a placeholder segment, as it
   already does at `<…>`. A segment is a placeholder when either:
   - it contains `YYYY`; or
   - its stem, the text before the first `.`, is a possibly empty run of
     lowercase ASCII letters followed by one uppercase `N`, such as `N`,
     `sN` or `shellN`.

   Must **not** truncate: `README.md`, `daemon.log`, `pw.py`,
   `Nginx.conf`, `notes.md`.
4. **Outside a fence, a backtick span's literal** is its first
   whitespace-separated token. Spans are still recognised by the same
   prefixes. Fenced extraction is unchanged.
5. **A root-aware classifier:**
   `classify_text_in(text, root: Option<&Path>)`.
   - **With `None`** it is exactly today's `classify_text`, and
     `classify_text(text)` becomes `classify_text_in(text, None)`.
   - **With `Some(root)`,** each literal is classified in this order:
     1. an exact inventory match is classified as today;
     2. otherwise, when `root.join(normalised)` exists, the literal is
        `Current`;
     3. otherwise it is `Unknown`.
   - **The CLI** (`audit_prompts.rs`) calls it with the runtime root,
     `config_dir()`.
6. **Unchanged:**
   - `INVENTORY`;
   - the legacy handling;
   - `audit_text` / `audit_text_with` / `audit_asset`, which stay
     root-less;
   - the seeded-asset gates (`all_assets_audit_clean_with_empty_quarantine`,
     `seeded_assets_have_no_unknown_fenced_paths`);
   - `classify_text_returns_unknown_for_invented_path`.

## Statement of work

**Closed file list:**
- `src/daemon/executor/sbx.rs`;
- `src/daemon/executor/sbx_tests.rs`, at 922 lines;
- `src/config/path_audit.rs`, whose tests are inline;
- `src/cli/commands/audit_prompts.rs`, for its one `classify_text` call;
- this doc.

**Facts you need:**
- **Test analogues.** `classify_preflight_accepts_the_measured_outputs`
  in `sbx_tests.rs` builds the version and daemon probes with
  `probe(ok, stdout, stderr)`. Follow it.
- **The root in tests.** `tempfile` is a dependency. Each test makes its
  own `tempfile::tempdir()` as the root, creates the files it needs and
  passes `Some(dir.path())`. No test reads the real `HOME`.
- **Do not leave an import that only tests use.** The executor's
  `lint_fix` hook (`cargo clippy --fix`, lib target) deletes it after
  every edit. Put test-only imports inside the tests module.

**Edit order:**
1. **Your first tool call is an edit** that adds the seven tests below,
   with `classify_text_in` as a stub that ignores `root` and calls
   today's classification. Do this by turn 10.
2. **Run them once, together:**
   `cargo test --lib -- classify_preflight_accepts_the_colonless classify_preflight_takes_the_first classify_preflight_rejects_a_version_line_without classify_text_in_ normalisation_truncates_at_n inline_span_stops_at_whitespace`
   - It must report **5 failed; 2 passed**. The two that pass are the
     preservation tests,
     `classify_preflight_rejects_a_version_line_without_a_v_token` and
     `classify_text_in_reports_a_missing_child_as_unknown`.
   - Paste that run's failure list and its `test result:` line
     verbatim, **into the breakdown entry, in the same edit**.
3. **The fixes,** in file order: `sbx.rs`, `path_audit.rs`, then
   `audit_prompts.rs`. Run the same command again: **7 passed**. Then run
   `cargo test --lib path_audit` once and `cargo test --lib sbx` once;
   both must report 0 failed.

**Budget:** you have **1200 turns**; use them efficiently.

## Tests

| Test | File | Asserts | Today (stub) |
|---|---|---|---|
| `classify_preflight_accepts_the_colonless_version_line` | `sbx_tests.rs` | version stdout `sbx version v0.54.0 4bec4a5ce093466e54b034146965b143d065dc09\n` with a running daemon → `Ok("v0.54.0")` | red: `UnrecognisedVersion` |
| `classify_preflight_takes_the_first_v_token` | `sbx_tests.rs` | `sbx version: (beta) v0.60.0 abc\n` → `Ok("v0.60.0")` | red |
| `classify_preflight_rejects_a_version_line_without_a_v_token` | `sbx_tests.rs` | `sbx version 0.54.0\n` → `Err(UnrecognisedVersion { .. })`; `sbx versions v1\n` → the same | passes (preservation) |
| `classify_text_in_counts_an_existing_child_of_a_known_dir` | `path_audit.rs` | root holding `scripts/pw.py` and `var/state/x/last.json`: `` `scripts/pw.py` ``, `` `~/.daemoneye/scripts/pw.py` `` and `` `var/state/x/last.json` `` are each `Current` | red: `Unknown` |
| `classify_text_in_reports_a_missing_child_as_unknown` | `path_audit.rs` | the same kind of root without the file: `` `scripts/missing.py` `` is `Unknown`, and `` `etc/config.toml` `` is still `Current` (exact match) when absent from the root | passes (preservation) |
| `normalisation_truncates_at_n_and_date_placeholders` | `path_audit.rs` | `var/run/shells/sN.lock` → `var/run/shells`; `var/log/events/events-YYYYMMDD.jsonl` → `var/log/events`; `scripts/README.md`, `var/log/daemon.log`, `etc/Nginx.conf` and `memory/notes.md` are unchanged | red |
| `inline_span_stops_at_whitespace` | `path_audit.rs` | ``run `scripts/opnsense-rules-write.py --firmware-status [--refresh]` now`` extracts exactly `["scripts/opnsense-rules-write.py"]` | red |

## Acceptance criteria

- [ ] **All seven tests pass, and the one red run is pasted.** The step-2
      run, `5 failed; 2 passed`, is pasted **as output** copied from its
      tool result and comes before the first production edit. **Paste
      only runs you made**: a run described but not in the session log
      is treated as fabricated.
- [ ] **Mutation runs, each pasted as output.** Each is an edit, then one
      run, then an undo. Run each as
      `cargo test --lib -- <filter> 2>&1 | grep -E 'test result|panicked' -A4`,
      **once**, and paste that output. A run that does not fail as
      stated is pasted as it came out; do not describe it as a failure.
      In every pasted run, passed + failed + `filtered out` must equal the
      lib target's test count, which is 3355 once this phase's tests exist.
      - **(a)** Inside the body of `classify_version` in
        `src/daemon/executor/sbx.rs`, change only the accepted token-1
        spellings back to `version:` alone. Run with the filter
        `executor::sbx`; `classify_preflight_accepts_the_colonless_version_line`
        must fail.
      - **(b)** Inside the body of `classify_text_in` in
        `src/config/path_audit.rs` (touch no caller), **delete** the existence branch,
        and add nothing: no placeholder statement such as
        `let _ = …;`; an arm left empty is fine. Run with the filter
        `path_audit`; `classify_text_in_counts_an_existing_child_of_a_known_dir`
        must fail.
      - Then run `git diff --stat`.
- [ ] **No second version parse.**
      `grep -c 'nth(2)' src/daemon/executor/sbx.rs` prints `0`.
- [ ] **The CLI uses the root.**
      `grep -c 'classify_text_in' src/cli/commands/audit_prompts.rs`
      prints at least `1`.
- [ ] **No test was removed.** This prints nothing:
      `B=$(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-21-tooling.md); for f in src/daemon/executor/sbx_tests.rs src/config/path_audit.rs; do LC_ALL=C comm -23 <(git show $B:$f | grep -A2 '#\[\(tokio::\)\?test' | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u) <(grep -A2 '#\[\(tokio::\)\?test' $f | grep -oE 'fn [a-z_0-9]+' | LC_ALL=C sort -u); done`
- [ ] **Counts:** the lib suite reports exactly **3355 passed**
      (3348 + 7).
- [ ] **Closed file list:**
      `git diff --stat $(git log --diff-filter=A --format=%h -- docs/dev/milestones/M41-correctness/phase-21-tooling.md)`
      names only the files listed above, plus the milestone README and
      `docs/dev/NEXT.md` status mirrors.
- [ ] **All four gates pass,** each run once, in four separate tool
      calls, exactly as:
      - `cargo fmt --all -- --check` (the check form; never `cargo fmt --all`, which rewrites);
      - `cargo build`;
      - `cargo clippy --all-targets --all-features -- -D warnings`;
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`.

      Paste **every** line that last command prints, including any failing
      test's name,
      copied, not summed. A gate that fails and is re-run after a fix is
      pasted with both runs. Never chain a gate into another command.

## Spec

1. **Break down.** Write the seven tests and run them (edit-order steps 1
   and 2). Then write a numbered task list and the pasted run into one
   Update Log entry, in one edit. Done when that entry is written.
2. **Implement.** Done when the step-3 commands pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls. Paste into a new Update Log entry:
   - each `test result:` line;
   - the mutation runs, **as output copied from their tool results**;
   - the comm output.

   Done when the entry is written and the tree is committed.

## Authorizations

- The edits in the closed file list, including:
  - the new `classify_text_in`;
  - the placeholder rule.

## Out of scope

- **Re-baselining** a real install's audit count. That belongs to the
  milestone's live check.
- **Prefix matching for legacy paths.**
- **New `INVENTORY` rows.**
- **Fenced-block extraction.**
- **Closing the issues,** which happens at the push.

## Update Log

<!-- entries below this line -->
