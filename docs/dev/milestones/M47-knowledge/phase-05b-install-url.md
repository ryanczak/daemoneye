# Phase 05b — install-url: archive and `SKILL.md` URLs

**Milestone:** M47 — Knowledge: Agent Skills
**Status:** todo
**Drafted:** 2026-12-08
**Depends on:** phase 05a (done)
**Estimated diff:** about +700 / −30 lines (more than half of it tests)
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-08 — drafted (todo).

## Goal

A user installs a skill from an `https` URL in either of two forms:

- an archive URL (`.zip` / `.skill` / `.tar.gz` / `.tgz`), extracted
  with phase 05a's hardened extraction;
- a direct `SKILL.md` URL, which installs that one file.

The download is `https` only, and every redirect must be `https` too.
It is streamed, and capped by a new live-reloadable key
`[skills] max_download_bytes` (default 10 MiB). The lock records the
URL and the downloaded file's sha256, and `skill update` downloads it
again.

## Architecture references

- `docs/design/m47-skills.md` § 1 (sources: archive URLs, a direct
  `SKILL.md` URL), § 4 step 1 ("archive URL: `reqwest`, `https` only,
  streamed with a size cap (default 10 MiB, `[skills]
  max_download_bytes`)"; "direct `SKILL.md` URL: the one file"), § 8
  (`[skills]`: `max_download_bytes`, live-reloadable).
- Phase 05a's code:
  - `src/skills/install/extract.rs`: `ArchiveKind::from_name`,
    `extract_archive`, `Caps::DEFAULT`.
  - `src/skills/install/source.rs`: the `Archive` variant and
    `Source::from_lock`.
  - `src/skills/install.rs`: `prepare_source(source, requested_name,
    replaces, skills_dir, quarantine_root, transport)`, its `Archive`
    arm and `file_sha256`; `Prepared.kind`; `Plan.sha256`.
- `src/skills/install/git.rs` (`FileTransport`) is the model for a
  test-only seam: the permissive value exists only under
  `#[cfg(test)]`.
- `src/config/skills.rs` (`SkillsConfig`, `ByteSize`). The generated
  reference `assets/memory/knowledge/config-reference.md` is checked by
  `config::reference`'s test. Regenerate it with
  `DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::`,
  then run the test once more without the variable.
- `reqwest` 0.13 is already a dependency, with features `json` and
  `stream`; TLS works, since the AI backends use it.
  `tokio::runtime::Builder::new_current_thread()` is how sync code in
  this crate runs one async call (see `src/ai/mod.rs`).

## Required behaviour

1. **Config.** Add `max_download_bytes: ByteSize` to `SkillsConfig`,
   with a default of `"10MiB"` and a doc comment that the generated
   reference picks up. It is live-reloadable like the section's other
   keys. Regenerate the reference as described above.

2. **Parse.** An `http://` or `https://` URL is a download, not git,
   when its path ends, ignoring case, in one of these. The path is the
   part before any `?` or `#`.
   - **`.zip`, `.skill`, `.tar.gz` or `.tgz`:** an archive URL. Its
     lock kind is `archive`, and its spec is the URL.
   - **A last segment of `SKILL.md`:** a skill-file URL. Its lock kind
     is `url`, and its spec is the URL.

   Both use a new `Source` variant, something like `Download { spec,
   url, file }`, where `file` is either an archive of an `ArchiveKind`
   or a `SKILL.md`.
   - **Refused:**
     - such a URL with `http://`: the reason says `https` only;
     - a URL holding credentials (`user@` before the host);
     - a URL with a `--ref` on update.
   - **Re-parsing a lock entry by its recorded kind:**
     - `Source::from_lock(Archive, spec)`: a spec starting `https://` is
       a download; otherwise it is 05a's archive file.
     - `Source::from_lock(Url, spec)` is a `SKILL.md` download.
   - **Must not change:**
     - an `https://` URL with no such suffix is still git (04b);
     - local paths and archive files keep 05a's rules;
     - `https://github.com/o/r.git@v1` is still git.

3. **Download.** Put it in a new file, `src/skills/install/download.rs`,
   since `install.rs` is at about 720 lines of the 800 cap.
   - **Request.** One GET through `reqwest`, run on a current-thread
     tokio runtime built for the call: the CLI is synchronous, and
     phase 07 will call it from `spawn_blocking`.
   - **Timeout.** 60 s for the whole download; a timeout is a refusal.
   - **Redirects.** At most 5, through a custom `redirect::Policy` that
     refuses any hop whose URL is not `https`. The refusal names the
     hop's scheme and host.
   - **User agent.** Send `daemoneye/<version>`.
   - **Status.** A non-2xx status is a refusal naming the status.
   - **The cap** is `max_download_bytes`, passed in:
     - a `Content-Length` over the cap is refused before the body is
       read;
     - the body is streamed (`bytes_stream`) and refused as soon as the
       running total passes the cap, so a server that sends no length,
       or lies about it, is still stopped.
   - **Where it lands.** The bytes go to a file inside a quarantine
     directory of their own (a `QuarantineDir`), never in the
     discovery tree. Its sha256 (lowercase hex) is computed over the
     downloaded bytes.
   - **The test seam.** A policy parameter, like `FileTransport`.
     Production allows `https` only. A `#[cfg(test)]`-only value also
     allows `http://127.0.0.1:<port>`, so the tests can serve fixtures
     from a loopback server. A redirect from loopback to any other
     `http` host is refused under the test value too.

4. **Pipeline and lock.** `prepare_source`'s download arm:
   - **Archive URL.** Download, then `extract_archive` the file into the
     discovery quarantine with `Caps::DEFAULT`. The plan's
     `source_kind` is `archive`.
   - **`SKILL.md` URL.** Download, then write the bytes as `SKILL.md`
     in a fresh subdirectory of the discovery quarantine. The plan's
     `source_kind` is `url`. The usual validation and name rules
     apply.

   In both cases `Prepared.kind`, `Plan.sha256` and the lock carry the
   URL kind, the URL spec and the sha256; `commit` is `None`.
   - **Options.** `prepare_source`'s parameters grow, so bundle the
     transport, the URL policy and the download cap into one options
     struct. Production builds it from `config::current().skills`.
   - **Update** downloads again. It is "up to date" when the content
     hash is unchanged. Otherwise the usual plan and commit run, with
     the new `sha256`.

5. **CLI.**
   - The `skill install` help names `https` archive and `SKILL.md` URLs.
   - The success line ends `(sha256 <12 hex>)`, as for archive files.
   - A refusal exits 1.

## Scope

**Closed file list.** Log a reason in the Update Log before touching
any other file.
- `src/config/skills.rs`, `assets/memory/knowledge/config-reference.md`
  (regenerated)
- `src/skills/install.rs`, `src/skills/install_tests.rs`,
  `src/skills/install/` (new: `download.rs`, `download_tests.rs`;
  existing: `source.rs`, `update.rs`, `git_tests.rs` and the other
  tests, only where a signature changes)
- `src/cli/commands/skill.rs`, `src/cli/commands/skill_tests.rs`
- This phase doc and the milestone README's row

**Edit order.** Make the first file edit by turn 25: behaviour 1, the
config key with the reference regenerated, is the smallest. Then
behaviour 2 (pure parse, with its tests), then 3 with its loopback
tests, then 4, then 5.

**Gotchas.**
- **No test may touch the network or the real `~/.daemoneye`.**
  - **Server.** Download tests use a loopback server written in the
    test: a `std::net::TcpListener` on `127.0.0.1:0` in a thread. It
    reads the request up to the blank line, then writes a canned
    `HTTP/1.1` response with `Connection: close`. No new dependency.
  - **Threads.** Join the server thread at the end of each test. A test
    past 60 s is a deadlock, not slowness.
  - **Responses to test:** 200 with a zip body; 404; a 302 to
    `http://example.invalid/x.zip`, which must be refused before any
    connection; a body larger than the cap, once with a truthful
    `Content-Length` and once with none; a `SKILL.md` body.
- **Use `tempfile::TempDir`**, held to the end of the test, for every
  path; never a hand-named `/tmp` path. `crate::test_home_guard()` is
  **not re-entrant**: take it, or `crate::test_home()`, once per test.
- **Tests go through the real pipeline:** `prepare_source`, then
  `commit_install` or `commit_update`, never a hand-built `Prepared`.
  An update test uses different text before and after. Phase 04b
  shipped two tests that passed without exercising anything.
- **No `reqwest::blocking`:** its feature is not enabled. Add no
  dependency and change no dependency's features.
- **The runtime.** Never build the runtime inside an async context:
  `prepare_install` is called from sync code only, and phase 07 wraps
  it in `spawn_blocking`.
- The post-write `clippy --fix` hook deletes imports that only tests
  use. Put test-only imports inside `#[cfg(test)]` items.
- Do not use `sed -i`; the executor refuses it.

## Acceptance criteria

1. `cargo test --lib -- skills::` passes. These names exist, and this
   loop prints nothing:
   `for t in download_specs_parse a_download_streams_to_a_file_with_its_sha256 a_non_2xx_download_is_refused a_redirect_off_https_is_refused a_download_over_the_cap_is_refused install_from_an_archive_url install_from_a_skill_md_url update_from_a_url_brings_the_new_content; do grep -rqE "fn $t\\b" src/skills || echo "missing: $t"; done`
   - `download_specs_parse` covers:
     - an `https` archive URL and an `https` `SKILL.md` URL, each
       ignoring case and with a `?query`, parse as downloads;
     - the same URLs over `http://`, and a URL holding `user@`, are
       refused;
     - `https://github.com/o/r` is still git;
     - `from_lock(Archive, "https://…zip")` is a download, and
       `from_lock(Archive, "/abs/x.zip")` is 05a's archive file.
   - `a_download_over_the_cap_is_refused` covers both the declared and
     the undeclared length, and asserts that the download quarantine
     is gone afterwards.
   - `update_from_a_url_brings_the_new_content` serves different text
     on the second request. The installed file holds the new text, and
     the lock's `sha256` changes.
2. `cargo test --lib -- config::` passes. `skills.max_download_bytes`
   appears in `assets/memory/knowledge/config-reference.md` with
   `10MiB`.
3. **Preservation:**
   `git diff --stat HEAD -- Cargo.toml Cargo.lock tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
   prints nothing.
4. **Preservation — real-HOME check:**
   `touch /tmp/de-m47-05b-marker; cargo test; find ~/.daemoneye -newer /tmp/de-m47-05b-marker 2>/dev/null`
   prints nothing.
5. **Preservation — no /tmp leak:**
   `n0=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); cargo test --lib -- skill; n1=$(ls -d /tmp/de_* /tmp/.tmp* 2>/dev/null | wc -l); echo $((n1-n0))`
   prints `0`.
6. **End to end, the network** (run once, from one `bash -c`, with
   fresh scratch HOMEs; never `rm -rf` them):
   - `HOME=$H ./target/debug/daemoneye skill install https://raw.githubusercontent.com/anthropics/skills/main/skills/pdf/SKILL.md --yes; echo $?`
     prints a line ending `(sha256 <12 hex>)` and `0`. The lock shows
     `"kind": "url"`.
   - `HOME=$H ./target/debug/daemoneye skill update pdf --yes; echo $?`
     prints `pdf is up to date …` and `0`.
   - In a second HOME `H2`:
     `HOME=$H2 ./target/debug/daemoneye skill install https://github.com/anthropics/skills/archive/refs/heads/main.zip --name pdf --yes; echo $?`
     prints `0`. It follows the redirect to `codeload.github.com`
     (about 4.4 MiB), and the lock shows `"kind": "archive"`.
   - In a third HOME `H3`, after
     `HOME=$H3 ./target/debug/daemoneye config set skills.max_download_bytes 1MiB`,
     the same archive install prints `1`, and the reason names the cap.
   - `HOME=$H ./target/debug/daemoneye skill install http://example.com/x.zip --yes; echo $?`
     prints `1`, and the reason says `https`.
   - `ls -A $H/.daemoneye/var/skills-quarantine` prints nothing, and
     likewise for `$H2` and `$H3`.

   If the host has no network, paste the error and say so. The
   reviewer re-runs it.
7. **Preservation:** the four gates pass: `cargo fmt --all -- --check`,
   `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings`
   and `cargo test`. After them,
   `pgrep -af '^/home/matt/src/daemoneye/target'` prints nothing.
8. **Mechanical evidence.** Run each command above once, with its
   output redirected to a file. Paste each file into the Update Log
   unedited, with whole `test result:` lines. Run two mutation checks,
   pasting each red `test result:` line, then reverting and confirming
   the revert with `git diff`:
   - Let the redirect policy follow any scheme:
     `a_redirect_off_https_is_refused` goes red.
   - Drop the running-total check on the streamed body:
     `a_download_over_the_cap_is_refused` goes red.

## Test plan

- Parse tests, pure (criterion 1).
- Download, install and update tests against a loopback server in the
  test, through the test-only URL policy (criterion 1).
- The config key and the regenerated reference (criterion 2).
- One networked run of the CLI (criterion 6).

## Authorizations

- No new dependency: `reqwest` (with `stream`) and `tokio` are already
  in the tree.
- A new config key, `[skills] max_download_bytes`, as the design names
  it.

## Out of scope

- Registries and search (design § 9).
- `http://` downloads, and credentials in a URL.
- The audit (phase 06) and the chat tools (phase 07).
- Resuming or caching a download.

## Spec

1. **Break down** — read the scoping hints and the files named in
   Architecture references. Record a task list in the Update Log.
2. **Implement** — Required behaviours 1–5 in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–7 hold.
4. **Evidence** — criterion 8: paste the outputs and the mutation
   checks into the Update Log, then set Status to `review` here and in
   the milestone README.

You have up to 1200 turns, so use them efficiently. Read the scoping
hints first. Widen only if you must, and log why.

## Update Log
