# sbx v0.54.1 — captured output

Verbatim output of the real `sbx` CLI (v0.54.1, Linux x86_64), captured
2026-12-03 for M45. Only the home directory in socket paths was changed
(`/home/user/`). Every byte else — the two-space indent, the doubled spaces
and the `U+25CF` bullet in `daemon-status-running.txt` — is what sbx prints.

Tests that parse sbx output feed these files (`include_str!`), not
hand-written strings: hand-written fixtures are how #17 and #21 shipped.
A new sbx version gets its own sibling directory.

| File | Command |
|---|---|
| `version.txt` | `sbx version` |
| `daemon-status-running.txt` / `.json` | `sbx daemon status [--json]`, daemon up |
| `daemon-status-stopped.txt` / `.json` | `sbx daemon status [--json]`, daemon stopped (exit 0) |
| `ls-empty.json` | `sbx ls --json`, no sandboxes |
| `ls-one.json` | `sbx ls --json`, one sandbox |
| `policy-log-one-blocked.json` | `sbx policy log <name> --json` after one denied request |
| `create-q-stderr.txt` | `sbx create … -q …` (exit 1: `-q` no longer exists) |
| `not-signed-in-stderr.txt` | any verb that needs auth (`ls`, `create`, `--cloud …`) while signed out (exit 1). `sbx version` and `sbx daemon status` still succeed signed out. |

### Cloud (`sbx --cloud`, captured 2026-12-03)

| File | Command |
|---|---|
| `cloud-ls-empty.json` / `cloud-ls-one.json` | `sbx --cloud ls --json`: a bare array, as local; a row adds `id` (`sbx_…`), `image`, `expires_at` |
| `cloud-create-stdout.txt` / `-stderr.txt` | `sbx --cloud create --name … --ttl 30m --on-timeout delete --cpus 1 --memory 2g --deny-network '**' shell`: stdout is the bare `sbx_…` id, progress goes to stderr (6 s) |
| `cloud-inspect.json` | `sbx --cloud inspect <name> --format json` (`state`, `on_timeout`, `expires_at`) |
| `cloud-ttl.json` | `sbx --cloud ttl <name> --json` |
| `cloud-policy-log-one-blocked.json` | `sbx --cloud policy log <name> --json`: same shape as local; `sandbox_id` is the `sbx_…` id, not the name |
| `cloud-exec-u-root-stderr.txt` | `sbx --cloud exec -u root …` (exit 125): `--user` is refused in cloud |

A new sbx version is checked against the live contract test
(`DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`)
before its fixture directory is captured.
