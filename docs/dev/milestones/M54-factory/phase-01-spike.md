# Phase 01 — spike: measure the pieces the factory stands on

**Milestone:** M54 — Factory foundations
**Status:** todo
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

- [ ] Steps 1–5 each have an Update Log entry with captured output or a recorded failure and its cause.
- [ ] `spike-findings.md` exists, with a section per step and **What changes in M54**.
- [ ] The teardown checks in step 7 are all empty.
- [ ] The PE has read the findings and answered any decision they raise.

## Authorizations

- **Billing:** two API calls (one per role model) and one small cloud sandbox for at most an hour, approved by the PE with the M54 README (decision 12).
- **Sandboxes:** `m54-spike-*` local and cloud sandboxes are created and removed directly with `sbx`. They are not `de-*` names, so DaemonEye's sweeps don't touch them, and step 7 checks them.
- **No change** to the cloud account policy, the real `config.toml` or production code.

## Out of scope

- Any production code: the findings feed phases 02–12.
- Cost accounting, a cloud executor, the Claude Code and Codex runners.

## Update Log

<!-- entries appended below this line -->
