# Bug 1 on phase-04b: an HTTP error's message keeps only the parsed `error` object, so a plain-text or non-`error` body is dropped

**Severity:** major
**Status:** fixed (99474170, architect takeover)
**Filed:** 2026-11-27

## What's wrong

`src/ai/mod.rs:352-381`, `send_with_retry_inner`. The body is read once,
at line 352, and only its parsed `error` object is kept:

```rust
                let error = match resp.bytes().await {
                    Ok(bytes) => error_object(&String::from_utf8_lossy(&bytes)),
                    Err(_) => None,
                };
                ...
                let text = match error {
                    Some(e) => e.to_string(),
                    None => String::new(),
                };
                anyhow::bail!("API error {status}: {text}");
```

So the text after `API error {status}: ` is now:

- **nothing**, when the body is not JSON (a proxy's HTML 502, a plain-text
  401 or 404 from a wrong `base_url`), or is JSON without an `error` key
  (vLLM-style `{"object":"error","message":…}`, FastAPI's `{"detail":…}`);
- **a re-serialization of the `error` object only**, when there is one.
  Its keys are reordered, and every field outside `error` is dropped.

At `d92ffd88` the text was the whole body (`src/ai/mod.rs:353-355`
there: `resp.bytes().await.unwrap_or_default()`, then
`String::from_utf8_lossy`). The user-facing error for a misconfigured
endpoint or a failing proxy now carries no diagnosis at all.

**Probed 2026-11-27** by the reviewer, with a scratch test added to
`circuit_request_path_tests` at `a80a4bb6` (since removed). A local
server answers `HTTP/1.1 400 Bad Request`, `Content-Type: text/plain`,
body `upstream exploded`. The test asserts that the `send_with_retry`
error contains `upstream exploded`:

```
thread 'ai::circuit_request_path_tests::probe_plain_text_body_is_kept' (1499693) panicked at src/ai/mod.rs:1130:9:
got: API error 400 Bad Request: 
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3250 filtered out; finished in 0.02s
```

## What should happen

The phase doc, § "Required behaviour", HTTP path: "Anything else fails
with today's `API error {status}: {text}` message." Today's `{text}` is
the response body as UTF-8 (lossy), whole and unchanged, whatever its
format. The classifier still gets the parsed `error` object; the message
does not change.

## Root cause

The body can be read only once, and the rewrite kept the parsed object
in place of the text. The message is built from the classifier's input
rather than from the body.

## Definition of done

- [x] A new test `a_non_json_error_body_is_kept_in_the_message` in
      `circuit_request_path_tests` (`src/ai/mod.rs`): a local server
      answers `400 Bad Request` with the plain-text body
      `upstream exploded`. The `send_with_retry` error's `to_string()`
      **equals** `API error 400 Bad Request: upstream exploded`, and
      the server got exactly **1** request. Today it does not exist
      (`cargo test --lib a_non_json_error_body_is_kept_in_the_message`
      reports `0 passed`). Run it red once before the fix; it must fail
      on the equality assertion, with the left value
      `API error 400 Bad Request: `.
- [x] `a_quota_429_is_not_retried` still passes unchanged.
- [x] The lib suite reports exactly **3241 passed**.

## Also noted (no action required)

- **Six of the seven "red: N" tests were never run red.** The session log
  shows `a_408_is_retried`, `should_retry_false_stops_a_503`,
  `should_retry_true_retries_a_409`, `openai_server_error_frame_is_retried`,
  `gemini_unavailable_frame_is_retried` and
  `anthropic_timeout_frame_is_retried` were each written after their fix
  (turns 139-147, 185, 188 and 172, after the edits at 109-127, 177, 180
  and 167). Only `a_quota_429_is_not_retried` was run red (turn 101,
  before the first production edit at 102). The Update Log pasted only
  that one, so nothing was fabricated, but its acceptance box was checked
  while unmet. The reviewer re-ran all seven against an emulation of the
  pre-phase rule (status 429/5xx only; Anthropic `overloaded_error` /
  `api_error` frames only), and each failed on its pinned hits count
  (408: 1 vs 3; 503 + `false`: 3 vs 1; 409 + `true`: 1 vs 3; OpenAI,
  Gemini, Anthropic timeout: 1 vs 3; quota 429: 3 vs 1), and
  `anthropic_billing_frame_is_not_retried` passed. The tests are real.
- `a_quota_429_is_not_retried` pre-loads the breaker with
  `CB_FAILURE_THRESHOLD - 1` failures, which its assertions do not use.
  A leftover from its debugging; harmless.
