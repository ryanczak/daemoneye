# M54 phase 01 — spike findings (2026-12-26/27)

Measured by Claude Code, directly, on the PE's machine with sbx v0.57.0, rexyMCP 0.9.1 and DaemonEye 2.25.0. The evidence for each step is its entry in [phase-01-spike.md](phase-01-spike.md)'s Update Log.

## 1. API keys and models

- **Architect, `claude-opus-5-5`:** works through DaemonEye's Anthropic backend. A two-turn tool-calling probe cost $0.227.
- **No prompt caching on Anthropic.** `src/ai/backends/anthropic.rs` sets no `cache_control`, so every turn pays the full input price for the whole prompt (~28k tokens in the probe). The opencode Go model's second turn, by contrast, read 19,712 of 19,965 tokens from cache.
- **Reviewer, `gpt-6.3-astra`** (the API id): the key is valid. **The model cannot use function tools on Chat Completions**: `reasoning_effort` refuses `none`, and every supported effort "conflicts with function tools". On `/v1/responses` the same tool call works. DaemonEye's OpenAI backend speaks only `/chat/completions`.
- **The default model, `deepseek-v4.1-flash` on opencode Go:** works, with caching.

## 2. The clone round trip

- `sbx create --clone` makes a sandbox in about 4 s. The repo is mounted read-only, and the clone sits at the host path.
- sbx adds a `sandbox-<name>` remote to the **host** repo, using `sbx upload-pack` through the sbx socket. A commit made inside comes back with a plain `git fetch` (133 ms, same SHA). The host checkout is never touched.
- Fetched branches are mirrored into `refs/sandboxes/<name>/*` and survive removal. Commits not fetched before `sbx rm` are lost, and sbx warns about it.

## 3. rexyMCP in a local sandbox

- **It works.** The binary (glibc ≤ 2.39) runs in the VM (glibc 2.41), and `rexymcp health` reaches GLM through sandbox-scoped allow rules for the endpoint.
- A one-task phase **completed within 45 s in 15 turns**, with all four gates green in the VM. Its commits came back to the host by `git fetch`.
- **MCP over `sbx exec -i … rexymcp serve --config <toml>`.** `execute_phase` returns a `run_id` at once, and `get_run_status` reports progress, so the 1800 s blocking-call problem is gone.
- **Closing the stdio connection cancels the run.**
- rexyMCP 0.9.1 **commits its own work** (plus a bookkeeping commit) and leaves `.rexymcp/sessions/*.jsonl` modified in the tree.

## 4. Rust build time

- **The `shell` image has no `cargo` and no `cc`.** rustup takes 9.5 s (605 MB). gcc and libc6-dev take ~20 s by apt, and need **`dhi.io`** as well as `deb.debian.org`, because the image's libc is a Docker Hardened Images build.
- **DaemonEye's build + test compile:**
  - 245 s in a sandbox with an empty cache;
  - **42 s** in a new sandbox reusing a mounted cache (`RUSTUP_HOME`, `CARGO_HOME`, `CARGO_TARGET_DIR`);
  - 12 s incremental.
- The cache was 13 GB after one build.

## 5. A cloud sandbox with git bundles

- **Account-level allow rules work.** At the PE's request they were added to the cloud governance policy: the registries for the four presets, the Rust installer, the Debian mirrors, and the Anthropic, OpenAI, Gemini and opencode.ai endpoints. The default stays `deny-all`.
- **The cloud path is fast:** create 6.6 s (small: 2 CPUs, 4 GiB); bundle in 1.2 s; clone, gcc, rustup, build and test, commit and bundle in one 32 s exec; bundle out 1.4 s; same SHA on the host.
- `sbx --cloud policy log` returned no entries, so cloud egress can't be audited from it.
- `sbx --cloud rm` needs `--force` when stdin isn't a terminal. DaemonEye's rm argv already passes `-f`.

## Teardown

- No `m54-spike-*` sandbox is left, locally or in the cloud. The 13 GB cache was deleted. No process ran under the throwaway `HOME`, and no local policy rule outlived its sandbox.
- Real `~/.daemoneye`:
  - `etc/config.toml`, `agents`, `runbooks` and `scripts` are unchanged since the marker. Only the running daemon's own `var/` files changed.
  - `etc/`'s directory mtime moved at 23:51 UTC with no file changed. No spike command used the real `HOME`; the cause is most likely the live daemon or the PE's own session.

## What changes in M54

**Confirmed:**
- The executor runs sandboxed. The host fallback is kept only for sandbox-off mode.
- The clone round trip and the cloud bundle path both work as designed.
- The driver polls rexyMCP instead of holding a long blocking call.

**New design points:**
1. **The executor's MCP connection lives as long as its run.** The driver owns the `sbx exec -i` child. A daemon restart loses it, and so cancels the run, so recovery means re-dispatching or calling `continue_phase`, never re-attaching. Phase 04 and phase 08 must say so.
2. **rexyMCP's own commits.** The driver puts `.rexymcp/` in the worktree's `.git/info/exclude`, takes rexyMCP's commits as the attempt, and squashes at approval.
3. **Fetch before teardown.** The driver fetches a clone sandbox's branch before removing the sandbox. The `refs/sandboxes/*` mirror is the backstop.
4. **The factory's Rust kit** carries rustup, clippy, rustfmt, gcc and libc6-dev, or a template that holds them. Its profile allows the registries, `static.rust-lang.org`, `sh.rustup.rs`, `deb.debian.org` and `dhi.io`, and the executor's sandbox also allows the GLM endpoint.
5. **The build cache** is a writable mount outside `/tmp` (the tmpfs quota), per repo and toolchain, with a size policy. A cold build is paid once; later sandboxes build DaemonEye in under a minute.
6. **A cloud executor later** can reach the local GLM through an SSH or WireGuard tunnel, from the cloud sandbox to a LAN host (the PE's idea, 2026-12-26). An M55 candidate.

**Decisions for the PE:**
- **Add OpenAI Responses API support to DaemonEye.** Without it the chosen reviewer model can't call tools.
- **Add Anthropic prompt caching to DaemonEye.** Without it every Opus architect turn pays full price for its whole prompt.
- **The reviewer's `[models.*]` entry needs its prices set.** DaemonEye knows no pricing for `gpt-6.3-astra`.
