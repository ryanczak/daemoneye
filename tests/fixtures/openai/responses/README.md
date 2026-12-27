# OpenAI Responses API fixtures

Captured 2026-12-27 from `POST https://api.openai.com/v1/responses` with `gpt-6.3-astra`, `stream: true`, `store: false`, `include: ["reasoning.encrypted_content"]`, one function tool (`list_shells`, no parameters) and `max_output_tokens` set. Each `.sse` file is the raw stream: `event: <type>` and `data: <json>` lines, a blank line after each frame. Every `data` payload carries its own `type`.

- `tool-call.sse`: no `reasoning` setting. One `function_call` output item, with no reasoning item.
- `reasoning-tool-call.sse`: `reasoning: {effort: "high", summary: "auto"}`. A `reasoning` item (output 0, with summary deltas) and then a `function_call` item (output 1).
- `text-answer.sse`: the next request of that conversation. Its input was `round-trip-input.json`, which the API accepted (200): the user message, both output items from `reasoning-tool-call.sse` exactly as `response.output_item.done` gave them, and a `function_call_output`. The answer is one `message` item streamed as `response.output_text.delta`.

Usage comes only on `response.completed`, in `response.usage`.

The only edit: every `encrypted_content` value is replaced by `gAAAAA-fixture-placeholder` (the real values were 1,400 to 2,980 characters of opaque ciphertext).
