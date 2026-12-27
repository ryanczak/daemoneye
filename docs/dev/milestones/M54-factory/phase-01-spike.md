# Phase 01 — spike: measure the pieces the factory stands on

**Milestone:** M54 — Factory foundations
**Status:** done
**Depends on:** none
**Executor:** Claude Code (direct). The spike needs the PE's sbx sign-in, a billed cloud sandbox and the API keys.
**Estimated diff:** docs and captured fixtures only; no production code
**Tags:** language=rust, kind=spike, size=m

## Goal

Measure, before anything is built, the five things M54's design assumes:
- rexyMCP can run inside a sandbox;
- a clone sandbox round-trips a run branch;
- a cloud sandbox can build and test a Rust repo, with the code moving as git bundles;
- a Rust build in a sandbox is fast enough;
- the architect's and reviewer's API keys and models work through DaemonEye's own backends.

Each result is recorded with its captured output. A result that breaks an assumption goes back to the PE as a decision before phase 02 is drafted.

## Pre-flight

- The M54 README is approved (2026-12-26); the tree is clean on master.
- **The PE provides:**
  1. the cloud account allow-list (decision 7): the package registries, and the Anthropic, OpenAI, Google Gemini and opencode.ai Go endpoints. This is the PE's account setting; the spike only reads it (`sbx --cloud policy ls`);
  2. a `[models.*]` entry for the reviewer (OpenAI 6.3 Astra) with its key, added through `daemoneye config set` / `config set-secret` or the chat, and the model's API id if it isn't obvious.
- sbx is signed in and its daemon running (`sbx daemon status`), and the keyring is unlocked.
- Take a `find -newer` marker on `~/.daemoneye` before the first step.

## Current state

- `--clone` exists (`src/shell/sbx_clone.rs`; a profile's `clone` needs `keep`).
- DaemonEye's OpenAI backend posts only to `/chat/completions` (`src/ai/backends/openai.rs`). `daemoneye ask` has no model flag, so it uses `[ai] model`.
- rexyMCP 0.9.1 is a dynamically linked x86-64 binary at `~/.cargo/bin/rexymcp`. The repo's `rexymcp.toml` points the executor at a GLM endpoint on the local network.
- The cloud account was deny-all at M50's close, and sbx v0.57.0 ignores a per-sandbox `--allow-network` at create (#38).

## Spec

Every step ends when its result is recorded in the Update Log with the captured output, or with the failure and its cause. Captured outputs go under `docs/dev/milestones/M54-factory/spike/`, with values and hostnames of the local network removed.

1. **API keys and models.**
   - Set up a throwaway `HOME` holding only the architect's (`claude-opus-5-5`) and reviewer's `[models.*]` entries. Keys come by reference, never as literals in scratch files.
   - For each entry, set `[ai] model` to it and run `daemoneye ask --raw` once with a request that makes the model call one read-only tool. A `--raw` call is auto-denied; the attempt is what counts.
   - Record, from the run log: that the call reached the model, the tool it called, the token counts and the cost.
   - The reviewer's result answers whether the model works on `/chat/completions` with tools, and gives its exact API id.
   - The step ends after one call per model. A failure is recorded with the provider's error.
2. **The clone round trip.**
   - Create a throwaway Rust repo with one dependency (`cargo new`, then `anyhow`) and one commit.
   - Create a clone sandbox for it, with no `keep`: `sbx create --clone` with the `shell` agent, named `m54-spike-clone`.
   - Inside it, commit a change on a branch `factory/spike`. On the host, `git fetch sandbox-m54-spike-clone`, and check the fetched SHA matches the one inside.
   - Record the commands, both SHAs and the create time. Remove the sandbox.
3. **rexyMCP in a local sandbox.**
   - In a clone sandbox of the throwaway repo, put `rexymcp` on the PATH (`sbx cp`), add a `rexymcp.toml` and a one-task phase doc (add a function and its test), and allow the GLM endpoint in the sandbox's policy.
   - Run `sbx exec -i <sandbox> rexymcp serve` as an MCP stdio server, from a throwaway-`HOME` daemon's `[mcp.servers]` entry or a direct client.
   - Call `executor_health`, then `execute_phase` on the phase.
   - Record: whether the binary runs in the VM (glibc), whether the sandbox reaches the GLM endpoint on the local network, the health result, and the `PhaseResult` status with its files changed.
   - The step ends at the `PhaseResult`, or at the first blocker with its cause. A blocker means the host executor fallback (decision 6) for M54.
4. **Rust build time in a local sandbox.**
   - In a local sandbox with a Rust toolchain (from a kit, or rustup through the registries), time `cargo build` and `cargo test` for the throwaway repo and for a clone of this repo (DaemonEye).
   - Time each cold, then warm with a writable cache mount for `CARGO_HOME` and the target directory.
   - Record the four times per repo and what the toolchain kit needed (hosts allowed, image size).
5. **A cloud sandbox with git bundles.**
   - Read `sbx --cloud policy ls` and record the account rules.
   - Create one cloud sandbox (`--type small`, `--ttl 1h`, `--on-timeout delete`, named `m54-spike-cloud`).
   - Copy in a `git bundle` of the throwaway repo, clone it, and run `cargo build && cargo test` (this fetches `anyhow` from crates.io). Commit a change, bundle it out with `sbx --cloud cp`, and fetch it on the host.
   - Record each command's outcome and time, and `sbx --cloud policy log` for the sandbox. Remove the sandbox.
   - If the build can't reach crates.io, record the blocked hosts and stop the step there. The PE decides between the allow-list and vendoring.
6. **Findings.** Write `docs/dev/milestones/M54-factory/spike-findings.md`:
   - one section per step: what was measured, the result, the evidence file;
   - then **What changes in M54**: the design assumptions confirmed or broken, and the decisions the PE must make.

   The step ends when every step above has its section.
7. **Teardown and leak check.**
   - `sbx ls` and `sbx --cloud ls` list no `m54-spike-*` sandbox.
   - No process runs under the throwaway `HOME`; kill only by that `HOME`.
   - `find ~/.daemoneye -newer <marker>` lists nothing the spike wrote.
   - If `sbx ls` restarted a daemon that had been stopped, stop it again.
   - Record the three checks.

## Acceptance criteria

- [x] Steps 1–5 each have an Update Log entry with captured output or a recorded failure and its cause.
- [x] `spike-findings.md` exists, with a section per step and **What changes in M54**.
- [x] The teardown checks in step 7 are all empty.
- [x] The PE has read the findings and answered any decision they raise.

## Authorizations

- **Billing:** two API calls (one per role model) and one small cloud sandbox for at most an hour, approved by the PE with the M54 README (decision 12).
- **Sandboxes:** `m54-spike-*` local and cloud sandboxes are created and removed directly with `sbx`. They are not `de-*` names, so DaemonEye's sweeps don't touch them, and step 7 checks them.
- **No change** to the cloud account policy, the real `config.toml` or production code.

## Out of scope

- Any production code: the findings feed phases 02–12.
- Cost accounting, a cloud executor, the Claude Code and Codex runners.

## Update Log

<!-- entries appended below this line -->

### Step 1 — API keys and models — 2026-12-26 (Claude Code, direct)

A throwaway `HOME` with `[webhook] enabled = false` and one `[models.default]` entry at a time, its key by `{ file = … }` reference to the real secrets file. Release build 2.25.0. Each probe: `daemoneye ask --raw "Call the list_shells tool exactly once, then reply with the single word done."`. Results come from the run's `events` records.

| Model | Result | Turns | Tool calls | Tokens (input / cache read / output) | Cost |
|---|---|---|---|---|---|
| `claude-opus-5-5` (anthropic) | complete, `done` | 2 | 1, ok | 56,560 / 0 / 30 | $0.227 |
| `gpt-6.3-astra` (openai) | **hard_fail**: `429 insufficient_quota`, `credit_balance_exhausted` ("You have no credits remaining") | 1 | 0 | 0 | $0 |
| `deepseek-v4.1-flash` (opencode Go) | complete, `done` | 2 | 1, ok | 19,965 / 19,712 / 76 | $0.0062 |

- **The OpenAI key is valid:** `GET /v1/models` with it lists 95 models, including `gpt-6.3-astra`, the reviewer's API id. The account has no API credits, so whether the model works on `/chat/completions` with tools is **not yet measured**. DaemonEye classed the quota error as permanent and did not retry (`retry_class`).
- **Finding: the Anthropic backend never uses prompt caching.** There is no `cache_control` in `src/ai/backends/anthropic.rs`. Both Opus turns sent the full ~28k-token prompt at the full input price (`cache_read_tokens: 0`, `cache_write_tokens: 0`). The opencode Go turn 2 read 19,712 of 19,965 tokens from cache. At `[models.opus]`'s prices, a cached read costs a twentieth of a fresh one, so an architect that rereads the docs every turn needs caching.
- The pricing warning names `gpt-6.3-astra` as having no known pricing. The reviewer's `[models.*]` entry needs its prices set.
- The probe daemon was stopped with `daemoneye stop`, and no process was left under the throwaway `HOME`.

### Step 1 — the reviewer, after the PE added OpenAI credits — 2026-12-26

- Through DaemonEye: `gpt-6.3-astra` **hard_fail**, `400 invalid_request_error` on `reasoning_effort`: "On this model, function tools conflict with the default 'reasoning_effort' in Chat Completions. For reasoning across tool turns, check whether /v1/responses supports your model and settings."
- Direct requests with the same key and one function tool (`docs/dev/milestones/M54-factory/spike/` keeps the probe script's output):
  - `/v1/chat/completions`, `reasoning_effort: none`: 400, "does not support 'none' with this model. Supported values are: 'low', 'medium', 'high', and 'xhigh'".
  - `/v1/chat/completions`, `low` and `high`: 400, "function tools conflict with the requested 'reasoning_effort' in Chat Completions".
  - `/v1/responses`, `reasoning.effort: high`: **200**, output `function_call list_shells` (43 input, 15 output tokens).
- **Finding: the reviewer model needs the Responses API.** On Chat Completions it cannot use tools at all. DaemonEye's OpenAI backend posts only to `/chat/completions` (`src/ai/backends/openai.rs`), so a Responses API path is an M54 prerequisite for an OpenAI reviewer.

### Step 2 — the clone round trip — 2026-12-26

- A throwaway Rust repo (`cargo new`, `anyhow = "1"`, one commit) under the session scratchpad.
- `sbx --no-input create --clone --name m54-spike-clone shell <repo>`: created in **4.0 s**, with the `shell` kit image (233 MB). The source is mounted read-only at `/run/sandbox/source`, and the clone sits at the same path as on the host (workspace and working directory).
- sbx adds a remote to the **host** repo: `sandbox-m54-spike-clone`, URL `/sandbox/m54-spike-clone`, with `uploadpack = … /usr/bin/sbx upload-pack 'm54-spike-clone'` (it names the sbx daemon socket), plus a second fetch refspec into `refs/sandboxes/m54-spike-clone/*`.
- Inside: `git checkout -b factory/spike`, a change, a commit → `b99474a8a947deeabce0a71968bc6a14cc89c059`.
- Host: `git fetch sandbox-m54-spike-clone` in **133 ms** → `sandbox-m54-spike-clone/factory/spike` = `b99474a8…`, **the same SHA**. The host checkout was untouched (`## master`, still at `init`).

### Step 3 — rexyMCP in a local sandbox — 2026-12-26

- **Network.** The local global policy is `default-deny-all`, and the sandbox got 403 from the GLM endpoint. Sandbox-scoped allow rules for the endpoint's host name and address (port 8000) gave 200. A Rust toolchain needed `sh.rustup.rs`, `static.rust-lang.org`, `crates.io`, `index.crates.io` and `static.crates.io`. A C linker needed `deb.debian.org` **and** `dhi.io`: the image is a Docker Hardened Image whose `libc6` is a `+dhi` build, so Debian's `libc6-dev` can't be installed without the dhi.io archive.
- **Toolchain in the VM.** The `shell` image has `git`, `curl` and `python3`, but no `cargo` and no `cc`.
  - rustup minimal profile with clippy and rustfmt: **9.5 s**, 605 MB (cargo/rustc 1.101.0).
  - `gcc` and `libc6-dev` through apt: **21 s**.
  - The factory's Rust kit needs both baked in, or set up once per sandbox.
- **The binary.** rexyMCP 0.9.1 needs at most glibc 2.39, and the VM has 2.41. Copied in with `sbx cp`, it ran. `rexymcp health` reached GLM-5.3-Flash.
- **MCP over `sbx exec -i`.**
  - A host-side stdio client ran `sbx exec -i m54-spike-clone env CLAUDE_PROJECT_DIR=<repo> … rexymcp serve --config <repo>/rexymcp.toml`. `serve` requires `--config`.
  - `initialize` returned protocol `2025-06-18`, and `tools/list` gave 10 tools. `executor_health` returned `reachable: true`.
  - `execute_phase` takes `{repo_path, phase_doc_path, model?}` and **returns a `run_id` at once**. The run is then polled with `get_run_status`.
  - **Closing the stdio connection cancels the run**: the first attempt closed after `run_id` and `serve` logged `context canceled`. The driver must keep the connection open for the run's life.
- **The phase.** A one-task phase (add `add()` and its test, drop the unused dependency) **completed within 45 s, in 15 turns**.
  - All four gates passed in the VM (`test tests::add_sums ... ok`, `test result: ok. 1 passed`).
  - rexyMCP 0.9.1 **commits the work itself** (`feat: add add function…`, then `docs: server-authored completion bookkeeping`). It leaves its session log `.rexymcp/sessions/…jsonl` modified in the tree.
  - A host `git fetch sandbox-m54-spike-clone` brought both commits back, and the host's `master` stayed untouched.
- **Result: the executor can run sandboxed in M54.** The host fallback (decision 6) is not needed for local sandboxes.

### Step 4 — Rust build time in a local sandbox — 2026-12-26

DaemonEye itself (this repo at `b8c5682a` + docs), in two successive `--clone` sandboxes of it (`shell` kit, sbx defaults: 16 CPUs, memory auto). Both share one writable host mount at `/cache` holding `RUSTUP_HOME`, `CARGO_HOME` and `CARGO_TARGET_DIR`. Measured: `cargo build && cargo test --no-run` (compile only; the test run itself is not a sandbox cost), then an incremental build after `touch src/util.rs`.

| | Sandbox A (empty cache) | Sandbox B (new sandbox, cache from A) |
|---|---|---|
| create (`--clone` + mount) | 7.8 s | 8.1 s |
| toolchain (gcc by apt; rustup only when not cached) | 27.8 s | 20.0 s (gcc again; rustup from cache) |
| build + test compile | **245 s** (`cargo build` 1m30s) | **42 s** (`cargo build` 11.7 s) |
| incremental after a touch | 12 s | 12 s |

- The cache holds 13 GB after one build (target directory plus toolchain), so the factory's cache needs a home outside `/tmp` (the tmpfs user quota) and a size policy.
- A fresh sandbox with a warm cache builds in well under a minute. The cold cost is paid once per repo and toolchain.
- gcc costs ~20 s per sandbox until the Rust kit or template carries it.
- The throwaway repo, for scale: cold build+test 1.5 s, warm 0.4 s.

### Step 5 — a cloud sandbox with git bundles — 2026-12-27

- **Account policy.** Before: `Default: deny-all`, no rules. On the PE's go-ahead, account-level allow rules were added with `sbx --cloud policy allow network …` for:
  - Rust: `crates.io`, `index.crates.io`, `static.crates.io`, `static.rust-lang.org`, `sh.rustup.rs`;
  - Debian packages: `deb.debian.org`, `dhi.io`;
  - Go: `proxy.golang.org`, `sum.golang.org`;
  - Python: `pypi.org`, `files.pythonhosted.org`;
  - npm: `registry.npmjs.org`;
  - models: `api.anthropic.com`, `api.openai.com`, `generativelanguage.googleapis.com`, `opencode.ai`.

  sbx calls this "your Docker governance policy", and it applies to every cloud sandbox without rules of its own. The default stays `deny-all`.
- **The run.**
  - `sbx --cloud create --name m54-spike-cloud --type small --ttl 1h --on-timeout delete shell`: **6.6 s**, 2 CPUs, 4 GiB.
  - `git bundle create` of the throwaway repo, then `sbx --cloud cp` in: **1.2 s**.
  - In the VM, in one `sbx --cloud exec` of **32 s** total: `git clone in.bundle`, gcc and libc6-dev by apt, rustup minimal, `cargo build` and `cargo test` (fetching `anyhow` from crates.io; 1 s), a commit on `factory/cloud` → `949b913e…`, and `git bundle create`.
  - `sbx --cloud cp` out: **1.4 s**. Host: `git fetch <bundle> factory/cloud` → `949b913e…`, **the same SHA**.
  - The sandbox was removed with `sbx --cloud rm`.
- **Account-level rules work where #38's per-sandbox create-time rules did not.** crates.io, the Rust installer and the Debian mirrors were all reached.
- `sbx --cloud policy log m54-spike-cloud` read "No policy log entries found", so cloud egress can't be audited from the log here.
- **Minor:** `sudo` warns `unable to resolve host sbx-…` in a cloud VM. It is harmless.

### Steps 6 and 7 — findings and teardown — 2026-12-27

- [`spike-findings.md`](spike-findings.md) is written, with a section per step and **What changes in M54**. The PE's decisions are open: Responses API support, Anthropic prompt caching, and the reviewer's pricing.
- Teardown: `sbx ls` and `sbx --cloud ls` list no `m54-spike-*` sandbox. The cloud sandbox needed `--force` from a non-terminal. The 13 GB cache under `~/.cache` was deleted, and no process ran under the throwaway `HOME`. `find` on `~/.daemoneye/{etc,agents,runbooks,scripts}` shows only `etc/`'s own directory mtime (23:51 UTC, no file changed; not the spike). The rest are the running daemon's own `var/` files.
- The sbx local policy is back to its two defaults; the sandbox-scoped rules went with their sandboxes.

### Done — 2026-12-27

The PE read the findings and decided: add Anthropic prompt caching (phase 02a) and the OpenAI Responses API (phase 02b) to M54. On the PE's request the reviewer's entry was created in the real `config.toml` with `daemoneye config set`: `[models.openai]`, `provider = "openai"`, `model = "gpt-6.3-astra"`, the key by `{ file = … }` reference, and OpenAI's standard prices ($8 input, $0.40 cache read, $10 cache write, $40 output per million tokens). `config check`: 0 errors, and the pricing warning is gone.
