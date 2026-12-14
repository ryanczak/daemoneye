# Phase 10a — fit-docs: how a fit works, in the prompt, CLAUDE.md and the README

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phases 04 (workspace mounts), 07a–08b2 (`trial_sandbox`), 09a–09b3 (`apply_sandbox_fit`)
**Estimated diff:** about +40 lines of prose across three files; no code
**Tags:** language=markdown, kind=docs, size=s

## Status history

- 2026-12-14 — drafted, and taken over by the architect at once (in-progress). This is a docs-only phase, and GLM stalls on docs phases (memory: glm-read-paralysis).
- 2026-12-14 — takeover → done (7b8f3516).

## Why

M49's tools are built, but three places still describe sandboxes as they were before M49:

- **The system prompt.** `assets/prompts/sre.toml`'s `fit` bullet (lines 522–540) never states the PE's mount rules: read-only by default, writable only when a trial shows a write, and some paths never mountable. It also does not say that a trial's missing-binding note is expected.
- **The prompt's sandbox facts.** The "Sandbox facts" bullet (lines 541–546) says secret injection "works only in a cloud sandbox". That is true of a profile's `[[secrets]]` entries (`set-custom`). It is not true of a fitted kit's `credential@1` once its binding exists: that was measured injecting locally (`tests/fixtures/sbx/v0.56.0/README.md` § "Injection with a binding: yes, locally").
- **CLAUDE.md and the README.** The Sandbox section of `CLAUDE.md` and the README's "Sandboxed Agents" list have no **mounts** entry and no **fitting** entry. The README's "Known limit" on secrets sends every secret to a cloud profile.

## Facts (checked at drafting, against 7132a615)

- **Mounts.** `src/config/sandbox_mount.rs`:
  - a mount is `{ host, path, writable = false }`, an sbx workspace on the local create (`HOST:PATH:ro`, or `HOST:PATH` when writable);
  - `refused_mount` refuses `/`, `$HOME`, anything inside or above `~/.daemoneye`, and sbx's own state (`~/.sbx`, `~/.local/share/sandboxes`, `~/.local/state/sandboxes`, `~/.config/sbx`);
  - the sandbox path is absolute, never `/`, and never `/de` or below it.
- **The scratch workspace.** A profile with mounts gets an empty read-write primary workspace, `~/.daemoneye/var/run/sbx-workspaces/<sandbox>/` (`sbx_lifecycle.rs:340`).
- **Runbook `profile:`.** It wins over the agent's `sandbox` (`src/agents/mod.rs:285`).
- **Trials are local.** A cloud draft is trialled locally, with a note (`sbx_trial.rs:286`).

## Closed file list

- `assets/prompts/sre.toml`
- `CLAUDE.md` (the `## Sandbox (Docker Sandboxes / sbx)` section only)
- `README.md` (the `### 🔒 Sandboxed Agents` section only)
- this phase doc, the M49 README row, `docs/dev/NEXT.md`

`docs/architecture.md` is a contract doc. Its § 2.6 update belongs to phase 10b, with the PE.

## Spec

1. **Prompt** — In `sre.toml`'s `fit` bullet, state these rules:
   - grant exact hosts;
   - a mount is read-only, and `writable = true` only after a trial showed the target writing there;
   - never mount `~/.daemoneye`, `$HOME`, `/` or sbx's own state: a target that needs one is answered `host`, with the reason;
   - a trial's note that no binding authorizes a service is expected, because `apply_sandbox_fit` writes the binding.

   In the "Sandbox facts" bullet, limit the cloud-only injection statement to a profile's `secrets` entries, and say that a fitted kit's `credential@1` is injected locally once its binding exists.
2. **CLAUDE.md** — In the Sandbox section, add a **Mounts** bullet (workspaces, the scratch primary, the refused set) and a **Fitting** bullet (`trial_sandbox` → `apply_sandbox_fit`, the pass record, the binding, the runbook `profile:` key).
3. **README** — In "Sandboxed Agents", add **Mounts** and **Fitting** bullets in user words, and narrow the secrets "Known limit" the same way as the prompt.
4. **Gates** — `cargo fmt --all -- --check`, clippy `-D warnings`, and the full `cargo test` (doc_truth and the seeds tests read these files) all pass.

## Acceptance criteria (each fails today)

1. `grep -c 'writable = true' assets/prompts/sre.toml` prints `1` or more (today `0`).
2. `grep -c 'no binding authorizes' assets/prompts/sre.toml` prints `1` (today `0`).
3. `grep -cE '^- \*\*(Mounts|Fitting)' CLAUDE.md` prints `2` (today `0`).
4. `grep -cE '^- \*\*(Mounts|Fitting)\.\*\*' README.md` prints `2` (today `0`).
5. `cargo test 2>&1 | grep 'test result' | grep -vc 'ok\.'` prints `0`.

## Update Log

### Takeover — 2026-12-14 (done)

- **Commit:** 7b8f3516. It touches `assets/prompts/sre.toml`, the CLAUDE.md Sandbox section (new **Mounts** and **Fitting** bullets), and the README's "Sandboxed Agents" list (new **Mounts** and **Fitting** bullets, and a narrowed secrets limit).
- **Criteria:** 1 → `1`; 2 → `1`; 3 → `2`; 4 → `2`. `sre.toml` still parses (`tomllib`).
- **Gates:**
  - `cargo fmt --all -- --check`: clean.
  - `cargo clippy --all-targets --all-features -- -D warnings`: clean.
  - Full `cargo test`: `grep 'test result' | grep -vc 'ok\.'` printed `0`; the lib tests gave `test result: ok. 4471 passed; 0 failed; 10 ignored`.
- **Leak check:** `find ~/.daemoneye -newer leak-marker-p09b3 -type f`, excluding logs, run and index files, printed nothing, and `~/.config/sbx` is absent.
