# Bug 1 on phase-02b: an incomplete response for any other reason sends no notice

**Severity:** minor
**Status:** fixed
**Filed:** 2026-12-27

## What's wrong

`ResponsesFrameHandler::on_frame` (`src/ai/backends/openai_responses.rs`, the `"response.completed" | "response.incomplete"` arm) sends a notice only for the reasons `max_output_tokens` and `content_filter`. For every other reason, the `other` arm discards the value (`let _ = other;`) and returns `Ok(())` with no notice. The reason reaches only the daemon log, through `log::warn!`.

The API's other documented reasons include `max_messages`, `steered` and `reasoning_deadline_exceeded`. For any of them the user gets a cut-short answer and no explanation. `an_incomplete_response_says_why` covers only `max_output_tokens`, so nothing catches this.

## What should happen

The phase Spec, under "Stream frames", says `response.incomplete` "sends one `AiEvent::Notice`" and lists three cases: `max_output_tokens` gets the truncation notice, `content_filter` gets the content-filter notice, and "any other reason: a notice naming it". The usage is still taken, as it is today.

## Root cause

The fallback arm of the reason `match` returns early instead of building a notice from `other`.

## Definition of done

- [ ] `grep -c 'fn an_incomplete_response_for_another_reason_names_it' src/ai/backends/openai_responses_tests.rs` prints 1 (it prints 0 today).
- [ ] `an_incomplete_response_for_another_reason_names_it` passes. It checks that a `response.incomplete` frame with reason `max_messages` sends exactly one `AiEvent::Notice`, that the notice text contains `max_messages`, and that the frame's usage is taken.
- [ ] The Update Log shows a mutation: the fallback arm returned to sending no notice makes the new test fail, then passes again once restored. Paste only the `test result:` lines.
- [ ] All four gates pass.
