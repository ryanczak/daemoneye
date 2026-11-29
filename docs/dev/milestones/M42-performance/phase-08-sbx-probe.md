# Phase 08 — sbx-probe: the notices tick asks for programs only, with no sbx exec

**Milestone:** M42 — Performance & concurrency
**Status:** todo
**Drafted:** 2026-11-29
**Depends on:** phase 07 (done)
**Estimated diff:** about +220 lines (≈70 production)
**Tags:** language=rust, kind=performance, size=s

## Goal

This phase covers ledger row P8 and M41 phase 18's carry-forward.

1. **One `sbx exec` per sandbox shell every 2 s.** Every 2 s the
   program-notices tick (`program_notices_tick`,
   `src/daemon/program_notices.rs`) sends each live shell host a full
   `ShellRequest::Status`.
   - For a sandbox shell, the host is an `SbxBackend`
     (`src/shell/sbx_backend.rs`). Its `status()` runs a side `sbx exec`
     into the VM (`VmOp::Find`) to decide the shell's *state*.
   - The tick reads only the `programs` records. Those come from the
     host's own inner PTY terminal and pass through untouched.
   - So each idle sandbox shell costs one microVM exec every 2 s, for
     data the host already has.
2. **Dead baseline entries.** `ProgramWatcher::prime` inserts an empty
   baseline entry for every first-pass id. `observe` never reads those
   entries: a first-pass id is not "known" whatever its entry holds.

After this phase:
- the tick sends a new `ShellRequest::Programs`;
- a host answers it from its own terminal, so an `SbxBackend` makes no
  `sbx` call for it;
- a host from an older binary still gets the old `Status` probe;
- `prime` stores only what something reads.

## Facts (pre-verified 2026-11-29; do not re-derive)

- **The wire format** is in `src/shell/proto.rs`.
  - `ShellRequest` is an internally tagged enum (`{"type": "Status"}`);
    `Status` is a unit variant.
  - `ShellResponse::Status { state, rows, cols, pid, raw_mode, alt_screen,
    foreground, programs: Vec<crate::shell::program_status::Record> }`.
  - The encode round trips are tested in the table at `proto.rs:~163`.
- **An older host** answers a request it cannot parse with
  `ShellResponse::Error { message: "malformed frame: …" }`, and keeps the
  connection open. See `handle_line` in `src/shell/host.rs`.
  - Shell hosts are detached processes, and a restarted daemon adopts
    them (`adopt_at_startup`). So an older host can stay live after an
    upgrade.
- **The `ShellBackend` trait** is in `src/shell/host.rs`. Its
  `async fn status(&self) -> ShellResponse;` is answered by `PtyBackend`
  from its local state, with no external process, and by `SbxBackend` as
  described above.
  - `SbxBackend::status` begins with `self.inner.status().await`, which
    is the inner PTY's frame and its `programs`.
  - Its `is_exited()` already avoids `sbx` the same way.
- **`client::status(sock, timeout)`** is in `src/shell/client.rs`. It
  connects, writes one frame and calls
  `read_one(sock, reader, timeout) -> anyhow::Result<ShellResponse>`.
- **The tick** maps `status(sock, PROGRAM_PROBE_TIMEOUT)` to
  `Some(programs)` on a `Status` frame, and to `None` otherwise.
- **The `sbx` test fixtures** are in `sbx_backend.rs`'s test module:
  - `fake_runner(canned, calls)` records every `sbx` argv in `calls`;
  - `spawn_inner(&dir)` gives a real inner `PtyBackend`;
  - `sbx_status_passes_programs_through` feeds the inner host a `done`
    report. Model the new test on it.

## Required behaviour

1. **`ShellRequest::Programs`.**
   - It is a new unit variant, and it encodes as `{"type": "Programs"}`.
   - The new response is `ShellResponse::Programs { programs: Vec<Record> }`.
   - Add both to `proto.rs`'s round-trip table.
2. **`ShellBackend::programs`.**
   - Add `async fn programs(&self) -> Vec<Record>` to the trait. The
     default implementation takes `programs` from `self.status().await`,
     and returns empty when the frame is not `Status`.
   - `SbxBackend` overrides it to read `self.inner.status().await`'s
     `programs`, so it makes no `sbx` call.
   - `handle_line` answers `ShellRequest::Programs` with
     `ShellResponse::Programs { programs: backend.programs().await }`.
3. **`client::programs(sock, timeout) -> anyhow::Result<Option<Vec<Record>>>`.**
   It sends `Programs`, then:
   - a `Programs` frame gives `Some(programs)`;
   - an `Error` frame whose message starts with `"malformed frame"` comes
     from an older host. Fall back to `status(sock, timeout)`, and take
     `programs` from its `Status` frame;
   - any other frame, or an error, gives `None`.
4. **The tick uses `client::programs`.** It gets the same
   `Option<Vec<Record>>` as before, and `collect_notices` is unchanged.
5. **`ProgramWatcher::prime` stores no dead entries.**
   - Drop the loop that inserts `baseline.entry(id).or_default()` for the
     first-pass ids. `primed` and `first_pass` stay as they are.
   - Every existing watcher and `collect_notices` test passes unchanged.

## Statement of work

**Closed file list.** If the compiler or a test names another file,
write down why in the Update Log before you edit it.
- `src/shell/proto.rs`, `src/shell/host.rs` (trait, dispatch and tests),
  `src/shell/sbx_backend.rs`, `src/shell/client.rs`.
- `src/shell/client_tests.rs`, for the fallback test.
- `src/daemon/program_notices.rs`.
- `src/shell/mod.rs`, only if `programs` needs a re-export.
- This doc, plus the status mirrors in the milestone README and
  `docs/dev/NEXT.md`.

**New tests:**
- **`sbx_backend.rs`: `sbx_programs_makes_no_sbx_call`.**
  1. Feed the inner host a `done` report, as
     `sbx_status_passes_programs_through` does.
  2. Build the `SbxBackend` with a `fake_runner` whose `calls` you keep.
     Can no runs (`vec![]`).
  3. Call `backend.programs()`.
  4. Assert that it holds the inner record, and that `calls` is empty.

  This is the red test. Run it while only the trait default exists. The
  default calls `status()`, so `calls` gets one argv, a `VmOp::Find`.
- **`program_notices.rs`: `prime_stores_no_baseline_entry`.**
  After `w.prime(["s1".to_string()])`, assert
  `!w.baseline.contains_key("s1")`. The test module is a child module,
  so it can read the private field. This is a red test too.
- **`client_tests.rs`: `programs_falls_back_to_status_on_an_older_host`.**
  1. Bind a `tokio::net::UnixListener` in a tempdir. It accepts two
     connections:
     - it answers the first frame with
       `ShellResponse::Error { message: "malformed frame: unknown variant `Programs`".into() }`;
     - it answers the second with a `Status` frame that carries one
       record.
  2. Call `programs(&sock, 1 s)`.
  3. Assert `Some([that record])`.
- **`host.rs`: `host_answers_programs`.** Through the existing host-test
  harness, which uses `write_request` and a real `PtyBackend` host, a
  `Programs` request gets a `Programs` frame.
- **`proto.rs`:** add the two new round-trip rows to the table.

**How to work:**
1. **First edit by turn 5:** add `prime_stores_no_baseline_entry`. Run
   `cargo test --lib prime_stores_no_baseline` once, and record the
   failure in the Update Log. Then drop the loop (rule 5) and re-run.
2. Add the proto variants and the trait method with its default only.
   Add `sbx_programs_makes_no_sbx_call`, run it once, and record the
   `calls` assertion's failure, which names one `sbx` argv. Then add the
   `SbxBackend` override and re-run.
3. Add the host dispatch, `client::programs` and the tick change (rules
   2–4), plus the host and fallback tests. Run `cargo test --lib shell::`
   and `cargo test --lib program_notices`.
4. Make a file edit at least every 10 turns.

**Running commands** (lessons from phases 02–07):
- The bash tool kills a command after **30 s** unless you pass
  `timeout_secs`. Pass `timeout_secs: 600` for every `cargo build`,
  `cargo test` and `cargo clippy`.
- **Never** background a command (`nohup … &`) and then poll it.
- **Check why a red test fails, not only that it fails.** A red result
  must show the assertion this doc names. Anything else is a test bug:
  fix the test first. Never re-run an unchanged test hoping for a
  different result.
- **Paste a red result only from a run you made**, at the step that
  makes it.
- The post-write lint hook can delete an import that only tests use. Put
  a test-only `use` inside the `#[cfg(test)]` item.
- **Run every acceptance command on the final tree**, after your last
  edit.

**Budget:** you have **1200 turns** (`max_turns`). This phase needs well
under 200.

## Acceptance criteria

- [ ] The Update Log records both red results, from runs made at those
      steps, each with the assertion this doc names.
- [ ] All the new tests pass, and so does every existing test in
      `program_notices.rs`, `sbx_backend.rs`, `host.rs` and `proto.rs`,
      unchanged.
- [ ] `grep -n 'or_default' src/daemon/program_notices.rs` prints
      nothing.
- [ ] `grep -n 'status(sock' src/daemon/program_notices.rs` prints
      nothing. The tick calls `programs`.
- [ ] **Behaviour preserved.** The lib count is the baseline plus the
      new tests. Name each new test. The baseline is phase 07's final
      lib count, as recorded in its doc. Paste it.
- [ ] **Closed file list.** `git diff --stat` against this doc's drafting
      commit names only the files above.
- [ ] **No new `unwrap()` / `expect()` / `panic!` / `#[allow]`** in
      production code.
- [ ] **All four gates pass.** Run each once, in four separate tool
      calls, each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste **every** line the last command prints. A line containing
      `panicked` that ends in `... ok` is a test name, not a failure. If
      the only failure is `ai::filter::reinit_tests::masking_reinit_applies_a_new_extra_pattern`
      or `daemon::executor::file_ops::ops::config_tests::a_root_edit_on_a_host_answers_the_password_prompt`:
      1. paste it;
      2. re-run that one test by its exact name, and paste the result;
      3. run `cargo test --bins --tests` once, and paste that.
- [ ] **Paste only runs you made.** Every pasted output must match a real
      tool result in the session log.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
   Done when that entry is written.
2. **Implement.** Work in the "How to work" order, recording both red
   results as you make them. Done when the two `cargo test --lib`
   filters in step 3 pass.
3. **Meet the acceptance criteria.** Check off every item, running each
   command **once**, on the final tree.
4. **Capture the evidence.** Run the four gates in four separate tool
   calls, and paste their results into a new Update Log entry. Done when
   that entry is written and the tree is committed.

## Authorizations

- The new wire variants (`ShellRequest::Programs`,
  `ShellResponse::Programs`), the trait method, and the client fallback.

## Out of scope

- `refresh_programs`, the read-side refresh, and every other `Status`
  caller. They still want the VM's state.
- Changing the tick's 2 s interval or the 1 s probe timeout.

## Update Log

<!-- entries appended below this line -->
