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
  - No bindings file existed on this host. Writing one was not tried at capture; the phase 01 review measured it (below).
- **Volumes.** `sbx volume ls --json` is a bare array (`[]`).
- **Not measured yet:**
  - `volume@1` surviving `sbx rm`;
  - a failing startup hook (HTTP 422);
  - install-phase kit allows under `--deny-network '**'`.

## `credential@1` binding, measured at the phase 01 review (2026-12-13)

Local sandboxes, sbx v0.56.0, signed in, dummy values only. Probe sandboxes were `m49-probe-cred1`–`4`. Afterwards the sandboxes, their scoped secrets, the probe kit and `~/.config/sbx/` (which did not exist before) were removed. `sbx ls --json` and `sbx secret ls --json` both read `[]`. Header values were compared inside a script and never printed.

**The probe kit** validates (`sbx kit validate <dir> --json` → `"valid": true`):

```yaml
# syntax=docker/sandbox-kit:3
schemaVersion: "3"
kind: mixin
displayName: M49 credential probe
capabilities:
  - type: com.docker.sandbox/credential@1
    config:
      service: m49probe
      phase: runtime
      apiKey:
        name: M49_PROBE_KEY
        proxyManaged: true
        inject:
          - domain: httpbin.org
            header: X-Probe
            format: "%s"
  - type: com.docker.sandbox/network-policy@1
    config:
      runtime:
        allow: ["httpbin.org:443"]
```

- **An inject domain must be in the kit's runtime network allow list.** Without the `network-policy@1` capability, validation fails with: `capabilities[0].config.apiKey.inject[0].domain: capabilities[0] (m49probe): inject domain "httpbin.org" is not in the network policy's runtime allow list`.
- **Any service name works.** The secret is stored with `printf … | sbx --no-input secret set m49probe --sandbox <name>`, even though `m49probe` is not in sbx's list of built-in services. It lists as `{"scope": "<name>", "type": "service", "name": "m49probe"}`.

**Unbound at create.** Ran `sbx --no-input create --name m49-probe-cred1 --no-progress --pull missing --memory 1g --cpus 1 shell --kit ./kits/m49cred`, with no binding file. With no secret stored, it exits **0** and stderr reads:

```
WARN: required credential has no binding; sandbox will start without it
WARN: no credential resolved for required service; sandbox will start without it
WARN: required credential not found for service
Note: no binding authorizes m49probe — the credential was not injected. Create a binding (re-run interactively, or edit ~/.config/sbx/credentials.yaml) to use it.
```

Nothing refuses the create; the sandbox starts without the credential. Inside the sandbox:
- `M49_PROBE_KEY=proxy-managed` and `SBX_CRED_M49PROBE_MODE=none`;
- `curl https://httpbin.org/headers` carries no `X-Probe`.

**The binding format.** An interactive `sbx create` (in a tty, no `--no-input`) with the scoped secret stored first prompts:

```
  This kit wants to use these credentials:
    m49probe:  API key sent to httpbin.org (stored)
  Approve these credentials?
    1. Approve all
    2. Review each
    3. No   start without them
  Choice [1-3, default 3]: 1
  ✓ Binding saved to /home/user/.config/sbx/credentials.yaml
```

sbx then wrote `~/.config/sbx/credentials.yaml` with mode `0600` in a `0700` directory. The whole file, which holds no value:

```yaml
bindings:
    m49probe:
        apiKey:
            domains:
                - httpbin.org
```

The binding is per service and per host, not per sandbox. It names the service and the domains its API key may be sent to.

**Injection with a binding: yes, locally.**
- `m49-probe-cred2` (the interactive create):
  - `SBX_CRED_M49PROBE_MODE=apikey`, and `M49_PROBE_KEY=proxy-managed`;
  - `curl https://httpbin.org/headers` reached the server with `X-Probe` equal to the dummy value, so the proxy substitutes it.
- `m49-probe-cred3` was created with `--no-input` while the binding file existed, its scoped secret set first:
  - the create exited 0 with no `WARN` or `Note` lines;
  - `MODE=apikey`, and the header was injected.

  So an unattended create works once the binding exists.
- `m49-probe-cred1`, created before the binding existed, also got the header once the binding was written. Its `MODE` variable stayed `none`, which is set at create. The proxy reads the binding per request.

**Unanswered:**
- **File permissions.** The sbx binary carries a `credentials file %q has unsafe permissions %#o; refusing to read (… chmod 600 …)` refusal. It did not appear on this create path with the file at `0644`: the create printed no binding warning, only the no-secret ones. Write the file `0600` anyway.
- **Malformed or hand-edited files.** A hand-written file with extra keys, and a malformed one, were not tried.

## `host-mount@1` + `--mount`, measured at the phase 04 review (2026-12-13)

Local sbx daemon, dummy data only. The host directory was a temp directory outside `$HOME`
holding one file, `probe.txt`. The probe mixin kit (a temp directory, removed afterwards):

```yaml
# syntax=docker/sandbox-kit:3
schemaVersion: "3"
kind: mixin
capabilities:
  - type: com.docker.sandbox/host-mount@1
    config:
      path: /mnt/probe
      mode: "0555"
```

**`mode` is an octal file mode, not `ro`/`rw`.** `mode: ro` fails `sbx kit validate`
(exit 1): `capabilities[0].config.mode: capabilities[0]: invalid octal mode "ro"`.
`mode: "0444"` and `"0555"` validate, and so does no `mode`. `readOnly`, `readonly` and `access`
are each `unknown field "<name>"`. The config fields are `path` and `mode` only.

**(i) Read: yes.** `sbx create --name de-probe-mount --no-progress --pull missing --static-mcp none
--kit <kitdir> --mount <hostdir>:/mnt/probe shell` exited 0. `sbx exec de-probe-mount cat
/mnt/probe/probe.txt` printed the file's content, exit 0.

**(ii) Write: it does not fail. A `--mount` is always read-write.**
- `/proc/mounts` in the sandbox: `none /mnt/probe virtiofs rw,nosuid,nodev,relatime 0 0`, with
  `mode: "0555"` in the kit.
- As the `agent` user, both creating `/mnt/probe/new.txt` and appending to `probe.txt` exited 0.
  As root (`sbx exec -u root`) a create also exited 0. All three writes reached the host directory.
- `--mount <hostdir>:/mnt/probe:ro` is refused at create, exit 1:
  `error: --mount "<hostdir>:/mnt/probe:ro" must be read-write`.
- With no `--mount`, the kit-declared path is an empty `dr-xr-xr-x` directory, which is the
  kit's `mode`, and the create exits 0. `mode` only sets the permissions of that empty directory;
  it does not make a bound host directory read-only.

**(iii) A `--mount` whose sandbox path no kit declares is refused at create, exit 1.**
- No kit, `--mount <hostdir>:/mnt/undeclared`: `error: no kit declares host-mount@1 at "/mnt/undeclared"`.
- The probe kit (declaring `/mnt/probe`), with `--mount <hostdir>:/mnt/other`:
  `error: no kit declares host-mount@1 at "/mnt/other"`.

**The read-only route sbx does offer is a positional extra workspace.**
- `sbx create … shell <hostdir>:ro`, as the only workspace, exited 1:
  `error: primary workspace must be read/write (remove ':ro' or ':readonly')`.
- `sbx create … shell <rw-primary> <hostdir>:ro` exited 0. The directory appears at the **same
  absolute path** in the sandbox as `virtiofs ro`. Reading it works, and a write fails with
  `cannot create …/w.txt: Read-only file system` (exit 2). Nothing reached the host.

Every probe sandbox that was created (`de-probe-mount`, `de-probe-nomount`, `de-probe-ws`) was
removed with `sbx rm -f`. The refused creates left no sandbox behind. Afterwards `sbx ls --json` and `sbx volume ls --json` were both `[]`.

### Workspaces at a chosen path, measured for the PE's ruling (2026-12-13)

The PE ruled that fitted mounts are sbx workspaces after a scratch primary. Two follow-up probes,
local sbx daemon, dummy data, no kit at all (only `shell`):

- `sbx create … shell <primary> <hostdir>:/mnt/data:ro` exited 0. `/proc/mounts`:
  `none /mnt/data virtiofs ro,…` and `none <primary> virtiofs rw,…`. The file read back, and
  `touch /mnt/data/w.txt` failed with `Read-only file system`. Nothing reached the host.
- `sbx create … shell <primary> <hostdir>:/mnt/data` exited 0: `/mnt/data` is `virtiofs rw`, and a
  write reached the host.
- In both, the sandbox's working directory is the primary, at its own host path, and it is
  writable. A write there reached the host directory.
- `sbx create … shell <hostdir>:/mnt/data:ro` as the only workspace exited 1, the same refusal
  as above: the primary must be read-write.

So a workspace takes `HOST:SANDBOX_PATH[:ro]` (the `sbx create --help` example
`/path/to/data:/workspace/data`), needs no kit declaration, and is the only form that can be
read-only. Both probe sandboxes were removed; `sbx ls --json` and `sbx volume ls --json` were `[]`
afterwards, and the sbx daemon was stopped again.

## Inspect and ports, captured for M50 phase 09 (2026-12-16)

One local probe sandbox, `m50-probe-ports`. It was created with `sbx create --name m50-probe-ports --no-progress --pull missing --memory 1g --cpus 1 shell` and removed afterwards. Afterwards `sbx ls --json` read `[]`.

| File | Command | Exit |
|---|---|---|
| `inspect.json` / `inspect.txt` | `sbx inspect <n> --json` / `sbx inspect <n>`, no ports | 0 |
| `port-ls-empty.json` | `sbx port ls <n> --json` | 0 |
| `port-publish-stdout.txt` | `sbx port publish <n> 8080`: an ephemeral host port, tcp4 by default | 0 |
| `port-ls-one.json` | `sbx port ls <n> --json` | 0 |
| `port-publish-fixed-stdout.txt` | `sbx port publish <n> 127.0.0.1:18081:9090/tcp` | 0 |
| `port-ls-two.json` | `sbx port ls <n> --json`: two ports, sorted by host port | 0 |
| `inspect-with-ports.json` | `sbx inspect <n> --json` with the two ports. `ports` is a list of `"<ip>:<host>-><sandbox>/<proto>"` strings | 0 |
| `port-unpublish-stdout.txt` | `sbx port unpublish <n> 127.0.0.1:18081:9090/tcp` | 0 |
| `port-ls-after-unpublish.json` | `sbx port ls <n> --json` | 0 |
| `port-publish-bad-spec-stderr.txt` | `sbx port publish <n> notaport` | 1 |
| `inspect-missing-stderr.txt` | `sbx inspect m50-probe-nonexistent --json` | 1 |

- **`port ls --json` is a bare array.** Each entry has the shape `{host_ip: string, host_port: number, sandbox_port: number, protocol: string}`.
- **Publishing without a protocol uses `tcp4`.** Without a host port, sbx allocates an ephemeral one (32768 here). Without a host IP, the port binds on loopback.
- **`inspect --json`** has these top-level keys:
  - `id`, `created_at`, `name`, `agent`, `kits[]`, `state`, `created_version`, `uptime`;
  - `image`, `image_digest`, `cpus` (number), `memory` (string), `network`;
  - `network_policy{scope}`, `proxy`, `mcp_gateway`, `mcp_mode`, `mcp_servers[]`;
  - `runtime_mounts[]`, `ports[]`, `sessions` (number), `daemon_version`, `daemon_uptime`;
  - `host_mounts[]`, `working_dir`, `effective_working_dir`.
- **Unpublish answers "requested".** `port ls` right after it no longer lists the port.

## Environment, working directory and user, measured for M50 phase 10 (2026-12-17)

One local probe sandbox, `m50-probe-env`. It was created with `sbx create --name m50-probe-env --no-progress --pull missing -e PROBE_A=alpha -e BOTH=from-flag --env-file <file> --deny-network '**' shell`, where `<file>` held `FROMFILE=file-value`, a `#` comment line and `BOTH=from-file`. It was removed afterwards, and `sbx ls --json` read `[]`.

| File | Command | Exit |
|---|---|---|
| `exec-workdir-missing-stderr.txt` | `sbx exec -w /nonexistent-dir <n> pwd` | 127 |
| `exec-user-missing-stderr.txt` | `sbx exec -u nosuchuser <n> id` | 126 |

- **`create -e` and `create --env-file` reach every later `exec`**, with or without `-it`.
  - `sbx exec <n> sh -c 'echo $PROBE_A $FROMFILE $BOTH'` printed `alpha file-value from-flag`, so a `-e` wins over the file.
  - An `exec -e X=1` adds to the create-time environment; it does not replace it.
  - `inspect --json` shows none of these variables.
- **The default exec** runs as `agent` (uid 1000) in `/home/agent/workspace`.
- **`exec -w /tmp`** runs in `/tmp`. A missing directory exits 127, with sbx's `chdir to …` line printed twice.
- **`exec -u root`** runs as uid 0. An unknown user exits 126 with `user <u> not found`. `sbx exec --help` says `--user` is not supported with `--cloud`.

## Templates and stop, measured for M50 phase 11 (2026-12-17)

Two local probe sandboxes were used. `m50-probe-tpl` was created with `sbx create --name m50-probe-tpl --no-progress --pull missing --deny-network '**' shell`; a marker file was written into it with `sbx exec`. `m50-probe-tpl2` was created from the saved template. Both were removed afterwards, and so was the template. Afterwards `sbx ls --json` read `[]`, and `sbx template ls --json` listed no `m50-probe` image.

| File | Command | Exit |
|---|---|---|
| `template-save-running-noinput-stderr.txt` | `sbx --no-input template save <running n> m50-probe-tpl:v1` | 1 |
| `stop-stdout.txt` | `sbx stop <n>` | 0 |
| `ls-stopped.json` | `sbx ls --json` after the stop: `"status": "stopped"` | 0 |
| `template-save-stdout.txt` | `sbx --no-input template save <stopped n> m50-probe-tpl:v1` | 0 |
| `template-ls-one.json` | `sbx template ls --json`, filtered to the saved template; it has a `flavor` key | 0 |
| `template-ls-kit-src.json` | one `sbx-kit-src` entry from the same listing; it has no `flavor` key | 0 |
| `create-template-missing-stderr.txt` | `sbx create … --pull never -t m50-probe-nosuch:v1 … shell` | 1 |
| `template-rm-stdout.txt` | `sbx template rm --force m50-probe-tpl:v1` | 0 |

- **Saving needs a stopped sandbox.** On a running one, `template save` asks `Sandbox <n> is running and must be stopped before saving. Stop it now? (y/N)`. With `--no-input` (or no terminal) it fails instead. So DaemonEye runs `sbx stop <n>` first, then `sbx --no-input template save <n> <tag>`.
- **Saving the same tag again** overwrites it without a prompt.
- **`create -t <tag> --pull never`** builds from the saved snapshot. The marker file written before the save is there, and `inspect`'s `image_digest` is the template's id.
- **A missing template** with `--pull never` fails the create with `image "<tag>" is not cached locally and pull_policy=never`.
- **`template ls --json`** is a bare array of `{id, repository, tag, digest, created_at, size}`. Saved templates also carry `flavor` (the agent), and the store also lists sbx's own `sbx-kit-src` images.
- **`template inspect`** is cloud-only in v1.

## Clone, measured for M50 phase 12 (2026-12-17)

These measurements used a throwaway Git repository in the scratchpad (`/tmp/claude-1000/s/752875364609/scratchpad/clone-probe/repo`, two commits) and a plain directory beside it (`plain`). The probe sandboxes were created with `sbx create --clone --name <n> --no-progress --pull missing --deny-network '**' shell <repo> [<plain>:/mnt/plain:ro]`. All of them were removed afterwards, along with the repository. `sbx ls --json` then read `[]`.

| File | Command | Exit |
|---|---|---|
| `create-clone-stdout.txt` | `sbx create --clone … shell <repo>` | 0 |
| `create-clone-not-repo-stderr.txt` | `sbx create --clone … shell <plain>` | 1 |
| `rm-clone-stderr.txt` | `sbx rm --force <n>` for a clone sandbox | 0 |

- **The clone.** The agent works on a private clone at the repository's own host path, which is also the effective working directory. Its `origin` is `/run/sandbox/source`, where the host repository is mounted read-only.
- **Inspect.** `sbx inspect --json` gains `workspace` and `source_repo_dir`, both the repository path, and a `host_mounts` entry `{container_target: "/run/sandbox/source", read_only: true}`.
- **The host repository gains a remote**, `sandbox-<n>`, with an `uploadpack` that runs `sbx upload-pack <n>` and a second fetch refspec into `refs/sandboxes/<n>/*`.
- **Getting the commits.** `git fetch sandbox-<n>` on the host brings in the agent's commits, as `sandbox-<n>/master` and `refs/sandboxes/<n>/master`.
- **Writes stay in the clone.** A file written inside the clone never reaches the host repository.
- **Not a repository.** `--clone` on a plain directory fails with `--clone requires a Git repository`.
- **Extra workspaces still work.** A further `HOST:PATH:ro` workspace after the repository is mounted read-only as usual.
- **Removal.** `sbx rm` warns that unfetched commits are lost, then removes the sandbox and the `sandbox-<n>` remote. The `refs/sandboxes/<n>/*` refs stay in the host repository.
