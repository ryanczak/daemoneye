# Bug 1 on phase-05b: the download ignores the system proxy; a download URL's `@…` text is cut off as a git ref

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-08)
**Filed:** 2026-12-08

## What's wrong

All four gates pass on the reviewer's re-run, and criteria 1–8 hold:
lib `4015 passed; 0 failed; 10 ignored`, both mutation checks red,
and the networked end-to-end run matches. Four problems remain.

1. **Major: a production download never uses a proxy.** The client
   is built with `.no_proxy()` (`src/skills/install/download.rs:84`)
   for every policy, `UrlPolicy::HttpsOnly` included. That turns off
   reqwest's default use of `HTTPS_PROXY` / `HTTP_PROXY` / `NO_PROXY`.
   Reproduced at review with a dead proxy. The command below printed
   `installed pdf (1 file) … (sha256 d1c7caf5f35e)` and exited **0**,
   so the proxy was never contacted:
   `HTTPS_PROXY=http://127.0.0.1:9 https_proxy=http://127.0.0.1:9 HOME=$H ./target/debug/daemoneye skill install https://raw.githubusercontent.com/anthropics/skills/main/skills/pdf/SKILL.md --yes`
   A user whose only way out is a proxy cannot install from a URL.
   Their AI backends and their git installs still work.

   The Update Log says "`ai`'s own clients use `no_proxy()` the same
   way". That is not so. The two `no_proxy()` calls in `src/ai/mod.rs`
   (`:665`, `:700`) are inside `mod tests` (`:439`). The production
   client `ai::http()` (`src/ai/mod.rs:222-235`) uses reqwest's
   default, which honours the system proxy. The log also says the
   loopback tests hung without `no_proxy()`. At review, with
   `.no_proxy()` deleted, `cargo test --lib -- skills::install::download`
   gave `9 passed; 0 failed` in 0.07 s. No proxy variable is set in
   this shell or in the `rexymcp serve` processes.

2. **Minor: a download URL is split at an `@` in its last segment.**
   `parse_url` runs `split_last_segment_ref` (`src/skills/install/source.rs:311`,
   `:411-423`) before it checks for a download. The text after the `@`
   becomes a git ref, and the `Download` arm then ignores it
   (`source.rs:334-340`). So the URL fetched differs from the spec the
   lock records:
   - `https://…/pdf/SKILL.md@v1` installed from `…/pdf/SKILL.md` and
     exited 0. The lock's `spec` is `…/SKILL.md@v1`. Reproduced at
     review.
   - `https://h/x.zip?sig=a@b` would fetch `https://h/x.zip?sig=a`.

3. **Minor: a new `.expect()` in a production path.**
   `download_file_of(&url).expect("checked by is_download_url")`
   (`src/skills/install/source.rs:335`) breaks STANDARDS § 1, "No
   error-suppressing idioms … in production paths". The copy at `:348`
   is test-only, but it has the same shape.

4. **Minor: the update test passes when the update records no
   `sha256`.** `update_from_a_url_brings_the_new_content` checks
   `assert_ne!(entry.sha256.as_deref(), Some(first_sha256.as_str()))`
   (`src/skills/install/download_tests.rs:482-486`), and `None`
   satisfies that. Mutation at review: `commit_update`'s lock entry
   writes `sha256: None` instead of `update.plan.sha256.clone()`
   (`src/skills/install/update.rs:313`). The test stays green:
   `test result: ok. 1 passed; 0 failed`.

Nits (fix or decline with a reason):
- `download` parses the URL twice, once only to throw it away
  (`download.rs:112` and `:117`).
- `scrub`'s doc comment (`download.rs:220-222`) says the URL is left
  out. reqwest's `Display` includes it (`error sending request for url
  (http://…)`), as the redirect mutation's failure text shows. The
  message names the URL anyway and is masked, so either fix the comment
  or use `without_url()`.
- An `ssh://` or `git://` URL whose path ends `.zip` is refused as
  "an http:// download" (`source.rs:356`). The wording is wrong for
  those schemes.

## What should happen

- A production download honours the proxy environment as
  `ai::http()` does. Any proxy bypass exists only for the
  `#[cfg(test)]` policy, as the phase's seam rule requires:
  "the permissive value exists only under `#[cfg(test)]`".
- A download URL is fetched exactly as the spec the lock records. An
  `@` in its last segment is either refused, with a reason, or kept in
  the URL. It is never cut off as a ref.
- No `.expect()` / `.unwrap()` in `source.rs`'s production code.
- The update test proves that the lock's `sha256` is the second body's
  digest.

## Root cause

1. `UrlPolicy::client` (`download.rs:81-90`) builds every policy's
   client the same way, so the test-only bypass leaks into production.
2. `parse_url` takes a ref off every scheme URL before it classifies
   the URL. The ref syntax is git's, and only the `Git` arm uses it.
3. `parse_url` checks `is_download_url` and then calls
   `download_file_of` again, and turns the `Option` into a value with
   `expect`, not with a match.
4. The test checks only that the new digest is not the old one, so an
   absent digest passes.

## Definition of done

- [x] With a dead proxy, a production download fails. From one
      `bash -c`, in a fresh scratch HOME:
      `HTTPS_PROXY=http://127.0.0.1:9 https_proxy=http://127.0.0.1:9 HOME=$H ./target/debug/daemoneye skill install https://raw.githubusercontent.com/anthropics/skills/main/skills/pdf/SKILL.md --yes; echo $?`
      prints `1`. At the bounce it printed `0`. The same command
      without the proxy variables still prints `0` (criterion 6).
- [x] The loopback download tests pass without touching the network,
      with no proxy variable set.
- [x] A test named `a_download_url_is_fetched_as_written` exists and
      passes. For `https://example.invalid/x.zip@v1` and
      `https://example.invalid/x.zip?sig=a@b`, `Source::parse` either
      refuses, or returns a `Download` whose `url` equals the spec. It
      must not return a `Download` whose `url` is shorter than the
      spec.
- [x] `grep -c '\.expect(' src/skills/install/source.rs` prints `0`.
- [x] `update_from_a_url_brings_the_new_content` asserts that the
      lock's `sha256` equals the second body's sha256. Under the
      mutation above (`sha256: None` at `update.rs:313`) it goes red.
      Paste the red `test result:` line, then revert and confirm with
      `git diff`.
- [x] The four gates pass. `src/skills/install.rs` is at 799 of its
      800 production lines; do not grow it, and add no allowlist line.
