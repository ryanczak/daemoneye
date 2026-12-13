# M49 research: what kit-spec v3 can express beyond install hooks

Date: 2026-12-13. Researched against sbx v0.55.0 (client + daemon). **Matt ran
`apt-get dist-upgrade` at 13:49:43 during this research, which upgraded
docker-sbx to 0.56.0** (from `/var/log/apt/history.log`: `Commandline: apt-get dist-upgrade`,
`Requested-By: matt (1000)`). The daemon is still v0.55.0. Every sbx command that
needs the daemon now fails with `warning: Docker Sandboxes has been updated and needs to
restart; all running sandboxes will be stopped` / `error: ensure daemon: cannot prompt for
restart: stdin is not a terminal`. All the probe results below came from the v0.55.0 client,
before the upgrade. I did not restart the daemon. The one probe I could not run is noted in §3.

Both v0.55.0 and v0.56.0 embed the spec library **`github.com/docker/sandbox-kit-spec/v3@v3.0.0-m.13`**
(`go version -m /usr/bin/sbx`). The local build frontend it pulls reports itself as
`sandbox-kit 3.0.0-m.14`.

Primary sources:
- github.com/docker/sandbox-kit-spec: `docs/spec/SPEC-v3.md` and
  `docs/spec/capabilities/com.docker.sandbox/*.md`. These are normative, and the spec says
  "where this document and the code disagree, the code wins".
- docs.docker.com/ai/sandboxes/customize/author{,/capabilities,/debug,/tool-mixins},
  customize/use-kits, configuration/credentials, governance/local,
  governance/reference/network-rules, and the release notes.

I diffed m.13 against HEAD for the pages cited here. The args section, lifecycle@1,
credential@1, network-policy@2 and host-mount@1 are identical. There are two differences:
- network-policy@1 at HEAD adds an explicit rule that the runtime lists are runtime-phase only.
- resources@1 at m.13 still has a `gpu` field, which HEAD moved to `gpu@1`.

## 1. Kinds, top-level fields, capability types

Kinds (SPEC §1, §4): `workload` (exactly one per composition; root filesystem plus image
config: entrypoint, cmd, env, user, workdir), `mixin` (zero or more; "An overlay that lands on a
workload's filesystem. May be declaration-only"), and `set`, an authoring kind only: a `kits:` list
of *published* registry refs, where "A local path or a git URL is refused".

Top-level fields, verbatim from §4:
```yaml
schemaVersion: "3"          # REQUIRED. Exactly the string "3".
kind: workload              # REQUIRED. "workload" | "mixin".
displayName / author / description / sourceUrl / iconUrl / version / licenses
provides: [] requires: [] integrates: [] conflicts: []   # §5 kit-to-kit names
providesFrom: {} providesCommands: true                   # workload only
capabilities: []            # optional. §7.
args: {}                    # optional. §6.
build: |                    # optional. §3.2. Exclusive with dockerfile, kits.
dockerfile: path            # optional. §3.1. Exclusive with build, kits.
kits: []                    # optional. §3.4.
```
§1.2: "Decoding uses strict field checking (`KnownFields(true)`). **Any unrecognized field
anywhere in the document is an error.**" All keys are lowerCamelCase.

**There is no top-level env, files, packages, users or mounts field.** Each of these is expressed
through one of three things:
- the content recipe (a Dockerfile),
- `args[].env`,
- a capability.

Content recipe (packages, binaries, static files, ENV). A companion `<stem>.dockerfile` beside
`<stem>.yaml`, or an inline `build: |`. For mixins (§10): "its image config records only what
its recipe explicitly stated over its base — ENV (PATH reduced to the elements the recipe
added), LABEL, EXPOSE, VOLUME … At assembly the additive fields (env, labels, ports, volumes)
merge into the composed image, PATH by appending elements". The tool-mixin doc uses a
`FROM … AS build` stage and then `FROM scratch` + `COPY --from=build /out/ /`. That doc also
says: **"The download in the Dockerfile uses the builder's network and doesn't need a rule in
the descriptor."** So a recipe installs packages without any sandbox egress, which matters
for `network = "none"` profiles. Platform floor (§12): "`bash` and `sh`, `curl`, `git`, a
populated CA store, and a non-root default user named `agent`, uid `1000`, home `/home/agent`.
Everything else a Kit needs, it installs or ships."

Capability types. §7.2 lists 35 at HEAD. The sbx v0.55 binary knows these 35 names:
`acp@1, agent-context@1/@2, agent-interactive-sessions@1, agent-sessions@1, agent-skill@1,
agent-skills@1, auto-restart@1, credential@1, docker-auth@1, dockerd@1, fuse@1, git-identity@1,
host-mount@1, host-port@1, kit-registry@1, kvm@1, lifecycle@1, long-running@1, network-policy@1/@2,
open-url@1, port@1, privileged@1, resources@1, sbx@1, ssh-agent@1, usb-device@1, volume@1`
(plus internal `api@1, mcp-gateway@1, net-attach@1, network-proxy@1, sandbox-proxy@1, slot@1`).
The docs' capability-support page gives local support status. The types relevant to M49 are below. Of the rest: agent-context, agent-skill(s), git-identity and ssh-agent are supported locally but are agent-oriented; dockerd, docker-auth, host-port, acp, auto-restart and open-url are "Not verified"; usb-device and agent-interactive-sessions are Unsupported.

| type | local sbx | config fields (verbatim names) |
|---|---|---|
| `lifecycle@1` (singleton) | v0.45.0 | `install[]{command, user, env, description}`, `startup[]{command, user, background, env, description}`, `files[]{path, content, mode, overwrite, description}`, `interactive[]` |
| `network-policy@1` (singleton) | v0.45.0 | `install{allow,deny}`, `runtime{allow,deny}`, string patterns |
| `network-policy@2` (singleton, exclusive with @1) | v0.45.0 | same phases; an entry is a host string or `{hosts, methods, paths}` |
| `credential@1` (per service+phase) | v0.45.0 | `service`, `phase`, `apiKey{name, proxyManaged, inject[]{domain, header, format, scheme, username}}`, `oauth{…}` |
| `resources@1` (singleton) | Limited | `cpu` (float), `memory` (byte-size) |
| `volume@1` (per path) | v0.45.0 | `path`, `size`, `tmpfs`, `mode` |
| `host-mount@1` (per path) | v0.50.0 | `path`, `mode`. "There is no host-path field." `sbx create --mount HOST:SANDBOX_PATH` binds one |
| `long-running@1` | v0.47.0 | config-less |
| `privileged@1` | v0.48.0 | config-less |

The docs page notes for sbx:
- resources@1: "Put these settings on the workload. **`sbx` ignores resource settings on mixins
  added separately**". A profile's `limits` (`--cpus`/`--memory`) therefore stays the only lever.
- lifecycle@1: "Local startup hooks run alongside the agent, rather than blocking its launch."
- credential@1: "`sbx` doesn't use `apiKey.inject[].scheme` in v3 kits."

lifecycle@1, verbatim from its page:
```yaml
    install:                       # once per sandbox, at create
      - command:                   # string (run via `sh -c`) or argv list
        user: "0"                  # optional execution user
        env: [WORKSPACE_DIR]       # env vars this hook may see — deny by default
        description: Seed trust flags
    startup:                       # every boot — MUST tolerate re-running
      - command: [sh, -c, "chown -R agent:agent /home/agent/.claude"]
        user: "0"
        background: false          # true detaches
    files:                         # written at start
      - path: /home/agent/.config/settings.json    # REQUIRED, absolute
        content: '{"timeout": ${{ kit.args.timeout }}}'
        mode: "0644"               # optional octal
        overwrite: false           # default true; false skips when the file exists
    interactive: []                # argv tail for an interactive (TTY) session
```
Rules:
- "A lifecycle entry declaring no hooks, no files, and no interactive tail is invalid".
- The default user is root for install, and agent (uid 1000) for startup and files.
- Hook env is deny-by-default plus the baseline `PATH, HOME, HOSTNAME, TERM, PWD, OLDPWD, SHLVL, _`.
  `sbx kit inspect` shows that sbx also passes the proxy and CA variables (`HTTP_PROXY … SSL_CERT_FILE …
  NODE_EXTRA_CA_CERTS`) through an `env -i` wrapper.
- Author doc: "Startup hooks inherit other sandbox environment variables". The exceptions are
  `WORKSPACE_DIR, SANDBOX_NAME, SANDBOX_ID, IS_SANDBOX`, which must be named in `env`.

Ordering (author doc table): Dockerfile at image build → `install` once at creation, before
the agent → `files` after the install hooks → `startup` on every start, *alongside* the agent.

Container environment variables come from three places, two of them in the kit:
- `args.<name>.env` (§6), exported at create;
- recipe `ENV` (mixin ENV merges);
- outside the kit, `sbx create -e KEY=VALUE` / `--env-file`.

`${{ kit.env.NAME }}` in capability strings reads the *final container* environment and
"neither invokes a shell nor reads host environment variables" (§6.1).

## 2. `args`

§6, verbatim:
```yaml
args:
  version:
    default: "2.98.0"
    pattern: '^[0-9]+\.[0-9]+\.[0-9]+$'
    description: Release to install
    buildArg: GH_VERSION        # resolves at BUILD; expanded into the published descriptor
  timeout:
    default: "30000"
    pattern: '^[0-9]+$'
    env: BROWSER_TIMEOUT        # resolves at CREATE; exported to the container
  team:
    required: true
    enum: [alpha, beta]
```
Field rules:
- The key must match `^[A-Za-z_][A-Za-z0-9_]*$`.
- `default` and `required` are mutually exclusive. `enum` and `pattern` are mutually exclusive,
  and `pattern` is an RE2 regexp over the whole value.
- `env`, `buildArg` and `buildSecret` are mutually exclusive: "an arg has one delivery mechanism".

Use and expansion:
- Arguments are referenced as `${{ kit.args.<name> }}` anywhere in the descriptor ("Every
  reference MUST be declared").
- "**Private by default.** An arg reaches the running container only via `env:`".
- Create-phase args expand structurally across the whole descriptor, capability configs included.
  "an arg value that widens policy gates like any widening".
- "A supplied value failing its `enum`/`pattern`, a missing `required` value, and a supplied
  name the Kit never declared are all errors."

How sbx passes values:
- `--kit-arg name=value` applies to every kit that declares the name. `--kit-arg <handle>.name=value`
  targets one kit, and the handle of a local directory is the directory name.
- `--kit-args-file FILE` takes one `name=value` per line, and `--kit-arg` overrides it.
- The same flags work on `create`, `validate`, `inspect` and `kit add`.
- use-kits warns: "Argument values are plain text and can be recorded in shell history and
  sandbox state. Use stored credentials for secrets."
- Each distinct argument set builds a distinct cached image. inspect showed a different `Template:
  sbx-kit-src:kit-<hash>` for `region=eu` and for `region=us`.

## 3. Network: kit policy vs `sbx create` / `sbx policy`, and how they combine

network-policy@1 patterns (verbatim table): exact host `api.example.com` ("any port unless one
is stated"), `api.example.com:443`, `*.example.com` ("exactly one subdomain label"), and `*` or
`**` ("all egress (typical only for install phases of build-heavy Kits)"). "The precise wildcard
matcher is runtime-owned". `install` lists are "open while the composition's lifecycle install
hooks run, and **closed before the workload's entrypoint starts**". "Deny wins". Across kits:
"allow lists union per phase and deny lists union per phase … One Kit's deny is not defeated by
another Kit's allow."

network-policy@2 adds bounded entries:
`- hosts: [api.github.com]` + `methods: [GET, HEAD]` + `paths: [/repos/**]`. Its rules:
- Uppercase methods only, or `ANY`.
- `paths` requires `methods`.
- "A bounded allow entry MUST name its hosts literally: no `*`". Probe-confirmed: sbx refused
  `*.github.com` with `methods: [GET]`.
- Refused requests get HTTP 403.

sbx local policy (`sbx policy allow network --help`, v0.55):
- Exact host, `*.example.com`, `**.example.com` (multi-label), `api?.example.com`,
  `api[12].example.com`, `host:443`, IPs and CIDR.
- "Use "**" to allow all hosts. A bare "*" … [is] rejected". That differs from the kit grammar,
  where `*` means everything.
- HTTP rules: `--method`, `--path` (default `/**`), `--query name=value`.
- Scopes are global (default) or `--sandbox NAME`.

`sbx create`:
- Local: `--deny-network` only ("a local deny can only narrow, never widen").
- Cloud: `--allow-network` too.

How they combine (governance/local, verbatim): "your rules and kit rules combine: a destination
is allowed if any rule allows it, and a deny rule from any source takes precedence over an allow
rule. Kit rules apply under any preset, including **Locked Down**". "Kit allow rules can't grant
access beyond your organization's policy". An unmatched request under Balanced or Locked Down "is
blocked and asks for your approval" (`sbx policy approval ls --json`).

Consequences for DaemonEye (`src/shell/sbx.rs` `create_args`):
- `network = "none"` emits `--deny-network '**'`. That deny beats every kit runtime allow.
- `proxy.deny` entries also beat kit allows.
- `proxy.allow` is applied after create as `sbx policy allow network --sandbox`, and is additive
  with kit allows.
- Whether a sandbox-scoped deny `**` also blocks the kit's *install-phase* allows is **not
  confirmed**. The spec says kit runtime denies don't apply during install, but a policy-level
  sandbox deny is a different source. I planned a `glob` probe for this and could not run it
  because of the upgrade. Until it is measured, assume install hooks get no egress under `none`
  and put package installs in the Dockerfile recipe.
- Cloud: "Cloud sandboxes keep installation-phase network access after setup", and @2
  method/path bounds are not enforced there.

## 4. Local directories and `sbx kit validate` errors

Local kits:
- "You can also give `sbx` a reference to a local kit directory. It builds the kit when creating
  the sandbox" (author doc).
- `kit.allowLocalKits` defaults to `true`.
- The directory handle is the directory name.
- V3 source directories cannot be signed ("Use a signed OCI image when signatures are required").
- Files are paired by stem: **`kit.yaml` pairs with `kit.dockerfile`**. Probe-confirmed: a
  `kit.dockerfile` beside `kit.yaml` was built.
- `sbx kit pack` still talks about the v2 layout (`spec.yaml` + `files/`).

Validate behaviour (probes in `/tmp/claude-1000/s/343531959343/scratchpad/kit-probe/`, v0.55.0):
- A declaration-only kit validates without a build. A kit with a recipe (companion or `build:`),
  or one whose descriptor fails to decode, is **built** with host docker (buildx), using the
  frontend `docker.io/docker/sandbox-kit:3`. This produces a local image `sbx-kit-src:kit-<hash>`.
  `sbx kit builder status` still said "not created" afterwards, and `sbx ls` was `[]`, so **no
  sandbox was created**.
- Progress rows go to the terminal (`KITS ○ ./x — building… ✓ built (1s)`). With `--json` the
  answer is `{"reference","kind":"directory","valid",["error"],"warnings":[]}`. Exit 0 or 1, and on
  failure stderr carries `error: artifact validation failed` plus the error.

Observed errors (verbatim `error` field):
- Missing required arg: `kit "./req-arg" requires an argument: bucket (kit.yaml:12); supply it and re-run: --kit-arg bucket=<value>`
- Unknown field (goes through a build, so the message embeds the BuildKit log): `…decode kit descriptor: yaml: unmarshal errors:\n  line 4: field displayname not found in type spec.Descriptor`
- `effective v3 descriptor: capabilities[1].config.apiKey.inject[0].domain: capabilities[1] (github): inject domain "api.github.com" is not in the network policy's runtime allow list`
- `build kit ./np-mix: capabilities[1].type: capabilities[1]: com.docker.sandbox/network-policy@1 already declared at capabilities[0]`
- `… lifecycle declares no hooks, no files, and no interactive tail; drop the entry instead`
- `… files[0]: path "relative/settings.json" must be absolute`
- Recipe failure: the full BuildKit log with `ERROR: failed to build: … "/hello": not found`

These were **valid** at validate time (they would only fail at create, so a trial is needed):
- an unknown *required* capability type (`com.example/frobnicate@1`). Spec §7.3 says the host
  "MUST refuse the Kit by that type's name" at resolution;
- a required `credential@1` whose service has no stored secret;
- `resources@1` on a mixin (which sbx ignores);
- the full probe kit: `network-policy@1` install+runtime, all lifecycle parts, `args` with
  `env`/`enum`/`pattern`/`required`, optional credential, tmpfs `volume@1`.

`sbx kit inspect ./dir --kit-arg … --format yaml` shows the *effective* translation. For the
probe it showed `permissions.network.allow` with `*.us.example.com` after arg expansion,
`environment.variables: {PROBE_REGION: us}`, `setup.install/startup/files`, `volumes`, and
`credentials`. The install-phase allow list did **not** appear in that view. `--offline` refuses
v3 source kits, as already noted in `src/shell/sbx_kit.rs`.

## 5. sbx v0.56.0 (2026-12-09) changes that touch kits

From docs.docker.com/ai/sandboxes/release-notes:
- "`sbx kit add` is being deprecated. In the future, you will only be able to add kits when
  creating sandboxes." In the CLI it now reads `add  Add a mixin to a sandbox (deprecated)`.
  Revising a kit for a trial therefore means a fresh `sbx create`, which DaemonEye already does.
- "When a kit startup command exits with an error, the daemon API now answers the sandbox start
  with HTTP 422 instead of 500."
- "Sandboxes now set `WORKSPACE_DIR`, `SANDBOX_NAME`, `SANDBOX_ID` and `IS_SANDBOX` themselves,
  ignoring values from a kit or `--env`, and kits can read them through `${{ kit.env.NAME }}`."
- "Kit block volumes now belong to the sandbox name and survive `sbx rm`; list them with
  `sbx volume ls` and remove them with `sbx volume rm`." This is a leak risk for per-run sandbox
  names that use non-tmpfs `volume@1`.
- "Kits that declare a TOML credential file … now get it written as TOML instead of JSON."
- "With `platform.images.registryMirror` set, building a local kit with host docker pulls the kit
  frontend … through the mirror".
- Proxy: a custom-secret placeholder sent in an unbound header now gets "a 403 that names each such
  placeholder and header".

The kit grammar itself does not change: the embedded spec library is still m.13. v0.55.0 notes
also had CVE-2026-136998: "Credential injection now enforces the approved destinations".

## 6. Signals a trial run can report

- **Egress**: `sbx policy log [SANDBOX] --json` returns `{"allowed":[…],"blocked":[…]}` where each
  entry has `sandbox_id, host ("example.org:443"), proxy_type ("forward"), rule, reason ("Denied by
  local rule"), count, first_seen, last_seen` (seen live). DaemonEye already reads this before
  teardown. Two related surfaces:
  - `sbx policy check network --sandbox NAME --json TARGET` is a read-only dry run of a candidate host.
  - `sbx policy approval ls --json` lists pending approvals.
  - Spec: runtimes "**SHOULD** surface refused connections observably". @2 refusals are HTTP 403.
- **Hook failures** (debug doc), shown in the create progress output:
  `✗ Install ripgrep (kit=my-kit, user=0, exit 100)` with the last 40 lines and a
  `docker run --rm -u 0 <base-image> sh -c '…'` repro hint.
- **Hook logs in the VM**: `/var/log/sbx-kits/<kit>/install-<n>.log` and
  `/var/log/sbx-kit-startup.log`. Startup log lines look like `> <script>`, `# <kit>: <desc>`, the
  output, then `ok <script>` or `fail <script> exit=<code>`, and "It also stops the startup commands
  after it". `sbx -D create` streams the full output.
- **Credentials**: a required credential with no binding fails resolution at create. Bindings
  (approved domains) live in `~/.config/sbx/credentials.yaml`. Unattended runs need them
  pre-approved: "Other kits ask you to approve the credentials they request".
- **File access**: I found **no sbx or kit facility that audits file access or denials**. The
  sandbox is its own VM filesystem, and the kit spec grants paths (`volume@1`, `host-mount@1`) but
  logs nothing. A trial can only report the command's own exit code and stderr (`Permission
  denied`, `not found`, missing binaries), e.g. by checking `which <tool>` via `sbx exec`.

## Not confirmed

- Install-phase kit allows under a sandbox-scoped `--deny-network '**'` (probe blocked by the upgrade).
- How an unknown required capability, or an unbound required credential, is reported at create.
  Validate passes both.
- Whether kit `credential@1` resolves DaemonEye's sandbox-scoped `sbx secret set --sandbox`
  secrets as well as global ones. The docs say the binding is "keyed by service".
- Whether the inspect view leaving out install-phase allows is display-only.
