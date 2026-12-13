# sbx v0.56.0 — captured output

Verbatim output of the real `sbx` CLI (v0.56.0, Linux x86_64), captured 2026-12-13 for M49 phase 01. Only the home directory in paths was changed (`/home/user/`). Probe sandboxes were named `m49-probe-*`, and every secret was a dummy value. All probe sandboxes, secrets and rules were removed afterwards.

The cloud set (`../v0.55.0/cloud-*`) was not re-captured: the cloud live contract covers it at the phase 01 review.

## Local set (the same commands as `../v0.55.0/`)

| File | Command |
|---|---|
| `version.txt` | `sbx version` |
| `daemon-status-running.txt` / `.json` | `sbx daemon status [--json]`, daemon up |
| `diagnose-daemon-running.json` | `sbx diagnose --json` |
| `ls-empty.json` / `ls-one.json` | `sbx ls --json` |
| `create-stdout.txt` / `create-stderr.txt` | `sbx create --name … --no-progress --pull missing --memory 1g --cpus 1 --deny-network example.com shell` (3 s) |
| `create-q-stderr.txt` | `sbx create … -q …` (exit 1) |
| `create-undeclared-kit-arg-stderr.txt` / `create-missing-kit-stderr.txt` | as in v0.55 (exit 1) |
| `policy-log-one-blocked.json` | `sbx policy log <name> --json` after two refused requests |
| `kit-validate-*` | as in v0.55, against `kits/` (a copy of `../v0.55.0/kits/`) |
| `secret-ls-empty.json` | `sbx secret ls --json` with nothing stored |
| `secret-ls-sandbox.json` | `sbx secret ls --sandbox m49-probe-orphan --json`: one service and one custom secret scoped to a sandbox that did not exist yet |
| `volume-ls-empty.json` | `sbx volume ls --json` with no volumes (new in v0.56) |

## What changed from v0.55

- **The same parsed shapes.** The top-level keys of `ls`, `policy log` entries, `kit validate`, `diagnose` and `daemon status` are unchanged.
- **`secret ls`.** A `custom_secrets` entry gains `header_binding`.
- **`secret set-custom` for a sandbox that does not exist yet** now also prints a warning: `warning: saved, but no sandbox named "<n>" exists; the secret applies once a sandbox with that name is created`.
- **`create-stderr.txt`.** It now carries `info: "shell" now ships as a kit; resolving docker.io/sbx/shell:latest`.
- **The default policy is deny.** The host's local policy is the Balanced preset: `default-deny-all` plus `local-policy` with 194 network allows. `example.org` is refused with `No matching allow rule (default deny)` and lands in `sbx policy approval ls --json` as a pending approval. It did not in the v0.55 captures, which ran under an allow-all policy.
- **Filesystem rules exist in sbx policy, but cannot be set locally.** `local-policy` holds `filesystem:read` and `filesystem:write` allow `**` (`default-fs-read-allow-all`, `default-fs-write-allow-all`), and `sbx policy inspect` says "filesystem rules cannot be modified with the CLI". Only an organization's governance policy can change them. Locally, what a sandbox can see on the host is decided by its mounts.

## Measured for M49

- **The live contract holds on v0.56.** `tests/sbx_live.rs` passed with only its version pin moved to `v0.56.0` (20 s).
- **Local custom-secret injection still fails.**
  - A sandbox-scoped `set-custom` secret (target `httpbin.org`, env `DE_TEST_KEY`) shows its placeholder in the sandbox.
  - A request to `https://httpbin.org/headers` (or `http://`) carrying it in `Authorization` and `X-Probe` reached the server with the placeholder unreplaced, although the proxy intercepts TLS (issuer `O=Docker Sandboxes`, `CN=Docker Sandboxes Proxy CA`).
  - It fails exactly as on v0.55.
- **`credential@1` needs a binding.**
  - A mixin with `credential@1` (`service`, `phase: runtime`, `apiKey{name, proxyManaged: true, inject[{domain, header, format}]}`) validates; `phase` is required.
  - With a value stored by `sbx secret set <service>`, the create succeeds but prints `WARN: credential not sent: no binding authorizes this service` and `Note: no binding authorizes <service> — the credential was not injected. Create a binding (re-run interactively, or edit ~/.config/sbx/credentials.yaml) to use it.`
  - The sandbox gets `SBX_CRED_<SERVICE>_MODE` and the `apiKey.name` variable.
  - No bindings file existed on this host. Writing one was not tried.
- **Volumes.** `sbx volume ls --json` is a bare array (`[]`).
- **Not measured yet:**
  - `volume@1` surviving `sbx rm`;
  - a failing startup hook (HTTP 422);
  - install-phase kit allows under `--deny-network '**'`.
