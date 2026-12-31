# Phase 01: Model settings

**Milestone:** M55 Native executor
**Status:** in-progress
**Depends on:** none
**Estimated diff:** ~300 lines, more than half tests
**Tags:** language=rust, kind=feature, size=s

## Goal

`reasoning_effort` on a `[models.<name>]` entry works for every provider, a level that a provider has no word for is refused when the config is loaded, and a factory role whose reply was cut off at the token limit is told so.

## What is there already

The commit before this doc is the skeleton. Read `git show HEAD~1` first; it is short. It has:
- `src/ai/effort.rs`: `ReasoningEffort` with `as_str()`.
- `ModelEntry::reasoning_effort`, passed by every caller to `make_client(…, effort)`.
- `OpenAiClient::with_effort` and `chat_body`: the pattern for the other clients, with its test `the_chat_body_carries_the_set_effort_only`.
- `AiEvent::Truncated`, sent by the chat-completions path in place of a `Notice`. The chat shows `TRUNCATED_NOTICE` for it. The role loop only logs it.

`make_client` drops the effort for Anthropic and Gemini, and the Responses path of `OpenAiClient` ignores it. That is this phase's work.

## Behaviour

**1. What each provider is sent.** With no effort set, a request is exactly what it is today.

| Path | A set effort is sent as |
|---|---|
| chat completions | `"reasoning_effort": "<level>"` (done) |
| OpenAI Responses | `"reasoning": {"effort": "<level>"}` |
| Anthropic, `low` to `max` | `"output_config": {"effort": "<level>"}` and `"thinking": {"type": "adaptive"}` |
| Anthropic, `none` | `"thinking": {"type": "disabled"}` and no `output_config` |
| Gemini | `"generationConfig": {"maxOutputTokens": …, "thinkingConfig": {"thinkingLevel": "<level>"}}` |

These are from the providers' documents of December 2026. Whether one model takes a level is the provider's rule; its refusal reaches the user as any other API error does.

**2. A level that the provider has no word for is an `Error` at load:** `minimal` for Anthropic; `none` and `max` for Gemini. The message names the entry, the level and the levels that the provider has. The diagnostic's path is `models.<name>.reasoning_effort`. OpenAI-compatible providers take all seven.

**3. A cut-off reply is `AiEvent::Truncated` on every path:** Anthropic `stop_reason = max_tokens`, Gemini `finishReason = MAX_TOKENS`, Responses `incomplete_details.reason = max_output_tokens`. It replaces today's `Notice` for that case alone; a refusal, a content filter and other reasons stay notices.

**4. The role loop tells the model.** With N the entry's `effective_max_tokens()`:
- **Cut off with no call in it:** the reminder begins with `Your reply was cut off at the limit of N tokens. Write less before the next call.` and goes on with today's sentence. It counts as a call-free reply, as today.
- **Cut off with calls in it:** the calls that arrived run as today, and the **last tool result's content** ends with a blank line and `Your reply was cut off at the limit of N tokens; a call after this one did not arrive.` It goes in the result's content because the backends do not send a message's `content` beside `tool_results`.
- **A refused result tool in a cut-off reply** gets its error as today, but does not count towards the two refusals that end the step. A valid one ends the step as today.

## Scope

The closed file list:
- `src/ai/mod.rs` (`make_client`), `src/ai/backends/anthropic.rs`, `gemini.rs`, `openai.rs`, `openai_responses.rs`, `openai_responses_tests.rs`
- `src/config/load.rs`: an `effort_diagnostics` beside `pricing_diagnostics`, whose shape it can take. `at_path` in the same file puts the line on a diagnostic.
- `src/factory/role_loop.rs`, `role_loop_tests.rs`
- `README.md`: one row in the `[models.<name>]` table after `max_tokens`
- this doc's Update Log

Out of scope: a ghost's or a summary's handling of `Truncated`; the `rexymcp.toml` that the factory makes; any setting for a budget in tokens; any request to a real provider.

**Scoping hints.** The first edit can be made after reading the skeleton commit and one backend. `gemini.rs` builds its body inside `chat`; move that into a function as `chat_body` does, so that a test can read it. `load.rs` may pass 800 production lines: then put the function into a new `src/config/models_effort.rs` with its tests.

## Spec

1. **Send it** — the Responses, Anthropic and Gemini bodies, and `make_client`.
2. **Refuse it** — the diagnostic at load.
3. **Know a cut-off reply** — `Truncated` on the three other paths. Tests that pin the old notice are changed to it: `src/ai/backends/gemini.rs` (`contains("truncated")`) and `openai_responses_tests.rs` (`contains("max_output_tokens")`).
4. **Tell the model** — the role loop.
5. **README row, the four gates, the Update Log.**

## Tests

Each new behaviour has a test that fails without it. At least:
- for each of the three bodies: a set effort in the table's form, and an unset one with none of its keys;
- Anthropic `none`;
- each refused level gives one `Error` at its path; `medium` gives none for every provider;
- `Truncated` once, and no `Notice`, on each of the three paths; a refusal on Anthropic is still a `Notice`;
- the role loop: the three cases of behaviour 4, each reading what the model is sent on its next call.

## Definition of Done

- [ ] `cargo fmt --all`, `cargo build`, `cargo clippy --all-targets --all-features -- -D warnings` and `cargo test` pass.
- [ ] `git diff --stat HEAD` names only files of the closed list (and the new one, if made).
- [ ] The Update Log has, for one test each of behaviours 2, 3 and 4, its failure with the new code taken out, pasted from the run.

## Update Log

### Update — 2026-12-31 03:30 (progress)

Work has begun: reading the skeleton commit, the four backend bodies, the
config diagnostics and the role loop. Starting with task 1 — the Responses,
Anthropic and Gemini bodies and `make_client` — then the load diagnostic,
the `Truncated` events, and the role-loop reminders.

### Update — 2026-12-31 04:20 (progress)

Behaviour 2's refusal is pinned end-to-end through the real
`check_config_text` (`config::models::effort_load_tests`, two tests), and the
mutation that takes the `effort_diagnostics` call out of the loader fails
both. The four gates are green: `cargo fmt --all` (clean check), `cargo
build` (no warnings), `cargo clippy --all-targets --all-features -- -D
warnings` (clean), `cargo test` (5802 lib tests, 0 failed; all integration
suites green, one ignored live test per suite as before). The full end-to-end
transcripts — including the three mutation runs — are captured in
`.rexymcp/e2e-notes.md`. Working tree committed; `git status` clean.
