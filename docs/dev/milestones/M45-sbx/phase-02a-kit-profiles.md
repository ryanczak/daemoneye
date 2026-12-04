# Phase 02a — kit-profiles: sandbox profiles name their kits

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-03
**Depends on:** phase 01c (done)
**Estimated diff:** about +350 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Every daemon sandbox today is the bare `shell` workload. DaemonEye then
prepares it with a root `sbx exec -u root … mkdir /de/scripts` before every
script it stages. Cloud sandboxes refuse `-u root` (measured), so that
preparation cannot work there.

This phase does three things:
- **Profiles name their kits.** A sandbox profile names its workload kit,
  extra mixin kits and kit arguments.
- **A seeded `daemoneye` mixin does the setup.** It is a kit-spec v3
  mixin that DaemonEye ships, and it goes into every daemon sandbox. Its
  install hook creates `/de/scripts` at create time, which replaces the
  root `exec` preparation.
- **Create gets time to pull.** A sandbox create gets a bound long enough
  for a cold kit pull.

Kit validation (doctor, `write_kit`) is 02b.

## Facts (measured on sbx v0.55.0, 2026-12-03, do not re-derive)

The fixtures are in `tests/fixtures/sbx/v0.55.0/`, and its README's
"Kits" section has the details.

1. **The mixin.** This exact file, `kits/daemoneye/kit.yaml` in that
   fixture directory, works:
   ```yaml
   # syntax=docker/sandbox-kit:3
   schemaVersion: "3"
   kind: mixin
   displayName: DaemonEye
   description: Prepares a sandbox for DaemonEye ghost runs and scheduled jobs
   capabilities:
     - type: com.docker.sandbox/lifecycle@1
       config:
         install:
           - command: [sh, -c, "mkdir -p /de/scripts && chown agent:agent /de/scripts"]
             user: "0"
             description: Create the staged-scripts directory
   ```
   With `sbx create … --kit <dir> shell`, `/de/scripts` exists and is owned
   by `agent`. The create takes about 4 s.
2. **Create's kit flags.** The usage is
   `sbx create AGENT|SANDBOX_KIT [PATH...] [flags]`.
   - The workload is the positional argument: an agent name such as
     `shell`, or a kit reference.
   - `--kit <ref>` adds a **mixin** (a directory, ZIP, git or OCI
     reference) and can be repeated.
   - `--kit-arg kit.name=value` sets an argument for one kit, and can be
     repeated. A local kit's name is its directory's basename.
   - An argument that no kit in the composition declares fails the
     create (`create-undeclared-kit-arg-stderr.txt`). So does a missing
     kit directory (`create-missing-kit-stderr.txt`).
3. **Network.** A mixin can carry its own network allow rules.
   `--deny-network '**'` (the `network = "none"` plan) still blocks them
   (403). Under a `proxy` profile they do widen egress. That is the
   profile author's choice, so this phase changes no network rule.
4. **`real_runner`** (`src/shell/sbx_backend.rs`) gives every sbx command
   10 s. A cold kit pull takes minutes, so a first create times out.

## Required behaviour

1. **Profile fields.** `SandboxProfile` (`src/config/sandbox.rs`) gains:
   - `kit: String`: the workload, default `"shell"`.
   - `mixins: Vec<String>`: default empty.
   - `kit_args: BTreeMap<String, BTreeMap<String, String>>`: kit name →
     argument → value, default empty. In TOML it is written
     `[sandbox.profile.<p>.kit_args.<kit>]`.

   `SandboxConfig`'s warnings (beside the existing profile network
   warning) warn about a `kit_args` key that names no kit in that
   profile's composition. The composition is the `daemoneye` mixin, the
   profile's mixins and its workload, each named by its basename (the
   last path segment, without a `.zip` suffix). sbx would refuse that
   create.
2. **Kit references.** A new `resolve_kit_ref(name, kits_dir)` in
   `sbx_lifecycle.rs`:
   - a name with no `/` and no `:` whose directory
     `<kits_dir>/<name>` exists → that directory's absolute path;
   - anything else → the name, verbatim (`shell`, `./x`, `org/kit:tag`,
     git URLs).
3. **`create_args`** (`src/shell/sbx.rs`) takes the workload, the mixin
   references and the kit args, and lays out its argv as:
   - the existing flags;
   - `--kit <daemoneye mixin>` **first**, then each profile mixin in
     order, skipping any that resolves to the same reference as the
     `daemoneye` mixin;
   - one `--kit-arg <kit>.<arg>=<value>` per argument, sorted by kit and
     then argument;
   - the network flags;
   - the workload last.

   There is no hard-coded `"shell"` left.
4. **`create_sandbox`** takes a `kits_dir: &Path`.
   - It resolves the workload, `daemoneye` and the mixins through
     `resolve_kit_ref`.
   - Production callers pass `crate::config::kits_dir()`.
   - A failed create keeps today's error shape, which carries sbx's
     stderr.
5. **The seeded mixin.**
   - `assets/kits/daemoneye/kit.yaml` holds Fact 1's file verbatim.
   - It is exposed as a `pub const` (for example
     `config::DAEMONEYE_KIT_YAML`) so the live test can write it into a
     temp dir.
   - A new `config::kits_dir()` returns `~/.daemoneye/kits`, beside
     `runbooks_dir()`. Register it wherever `runbooks_dir` is registered
     in `src/config/path_audit.rs` and `src/config/lifecycle.rs`; their
     tests say how.
   - `Config::ensure_dirs` writes `kits/daemoneye/kit.yaml` when it is
     missing **or differs** from the built-in. The file belongs to the
     daemon; a user customises with their own mixin. Log at `info` when
     it rewrites.
6. **No root preparation.**
   - `stage_script` (`ghost_sandbox.rs`) runs only the `cp`.
   - `stage_prep_args` is deleted, along with the test queues that
     answered it.
7. **Create's bound.**
   - A pure `sbx::command_timeout(args: &[String]) -> Duration` returns
     600 s for a `create`, and 10 s for every other command.
   - `real_runner` uses it.
8. **The live test** (`tests/sbx_live.rs`):
   - writes `DAEMONEYE_KIT_YAML` to `<tempdir>/daemoneye/kit.yaml` and
     passes `<tempdir>` as `kits_dir`;
   - after create, asserts `stat -c %U /de/scripts` prints `agent`, run
     through `exec_args`;
   - then stages the script as before. The root preparation is gone.
9. **Config docs.** The `[sandbox.profile.researcher]` comment in
   `assets/etc/config.toml` gains the three keys, with one line each.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/config/sandbox.rs`, `src/config/load.rs` (`kits_dir`),
  `src/config/seeds.rs`, `src/config/path_audit.rs`,
  `src/config/lifecycle.rs`, `src/config/mod.rs` (re-exports only)
- `assets/kits/daemoneye/kit.yaml` (new), `assets/etc/config.toml`
- `src/shell/sbx.rs`, `src/shell/sbx_backend.rs`
- `src/daemon/executor/sbx_lifecycle.rs`, `ghost_sandbox.rs`,
  `chat_sandbox.rs`, `sbx_tests.rs`, and any production caller of
  `create_sandbox` the compiler names
- `tests/sbx_live.rs`
- this doc, the milestone README (the 02a row)

**How to work.**
- **Edit 1, by turn 5:** add the three `SandboxProfile` fields and their
  defaults, then run `cargo build` once.
- **Edit order after that:** `create_args` + `command_timeout` →
  `resolve_kit_ref` + `create_sandbox` → the seeded kit + `kits_dir` →
  the `stage_script` change → the live test → the docs.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Live runs:**
  - Run the live test **once** after its edit, with
    `timeout_secs: 900`:
    `sbx daemon start --detach`, then
    `DAEMONEYE_SBX_LIVE=1 cargo test --test sbx_live -- --ignored --nocapture`.
  - Leave the sbx daemon stopped when you finish (`sbx daemon stop`).
  - Never run the bare `sbx daemon start`: it runs in the foreground and
    never returns.
  - Never remove a sandbox whose name does not start with `de-`, and
    never touch `sbx-kit-builder`.
- **Tests own their data.** Kit tests use temp dirs (`tempfile`), never the
  real `~/.daemoneye`. Seeding tests take the crate's HOME guard
  (`test_home_guard`, non-reentrant: take it once per test).

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `sbx_tests.rs`:
    - `create_args_puts_the_daemoneye_mixin_first_and_the_workload_last`
    - `create_args_qualifies_kit_args_by_kit_name`
    - `command_timeout_gives_create_ten_minutes_and_the_rest_ten_seconds`
  - `sbx_lifecycle.rs`:
    - `resolve_kit_ref_prefers_a_directory_under_the_kits_dir`
    - `resolve_kit_ref_passes_other_references_through`
    - `create_sandbox_passes_the_profile_kits`
    - `create_sandbox_reports_an_undeclared_kit_arg`: the fake runner
      answers the create with exit 1 and
      `include_str!` of `create-undeclared-kit-arg-stderr.txt`; the error
      contains `no kit declares this argument`.
  - `ghost_sandbox.rs`: `stage_script_copies_without_a_root_exec`: the
    runner sees exactly one call, and it is a `cp`.
  - config:
    - `sandbox_profile_reads_kit_mixins_and_kit_args`
    - `sandbox_warns_about_kit_args_for_a_kit_outside_the_profile`
    - `ensure_dirs_writes_the_daemoneye_kit`
    - `ensure_dirs_restores_an_edited_daemoneye_kit`
- [ ] `grep -rn 'stage_prep_args\|"-u"' src/shell/sbx.rs src/daemon/executor`
      prints nothing.
- [ ] `grep -n '"shell".to_string()' src/shell/sbx.rs` prints nothing.
- [ ] `cmp assets/kits/daemoneye/kit.yaml tests/fixtures/sbx/v0.55.0/kits/daemoneye/kit.yaml`
      exits 0.
- [ ] Mutation: make `create_args` put the workload before the `--kit`
      flags. The first named test goes red. Paste it, then restore.
- [ ] The live run passes and prints `v0.55.0`. Paste its `test result:`
      line. Afterwards `sbx ls --json` lists no `de-ghost-live-` sandbox,
      and `sbx daemon status --json` shows `stopped`. Paste both.
- [ ] **All four gates pass.** Run each once, in four separate tool calls,
      each with `timeout_secs: 600`, exactly as:
      - `cargo fmt --all -- --check`
      - `cargo build`
      - `cargo clippy --all-targets --all-features -- -D warnings`
      - `cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'`

      Paste the output **as captured**, not summarised, into an
      `### Update — <date> (evidence)` entry.
- [ ] **Paste only runs you made.**

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Work in the "How to work" order. Done when the named
   tests pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is written.

## Authorizations

- Deleting `stage_prep_args` and the tests that only pinned it.
- Changing `create_sandbox`'s and `create_args`'s signatures.
- Creating and removing `de-ghost-live-*` sandboxes on pinky's sbx.

## Out of scope

- Validating kits (doctor, `write_kit`): 02b.
- Cloud: 04. Secrets: 03.
- Network-rule changes (Fact 3).

## Update Log

### Update — 2026-12-04 01:15 (started)

Breaking the phase into these tasks, worked in the "How to work" order:

1. `SandboxProfile` gains `kit`, `mixins`, `kit_args` (+ serde defaults); build.
2. `create_args` takes workload/mixins/kit args; `command_timeout` (600 s create / 10 s rest) + `real_runner` wiring.
3. `resolve_kit_ref` + `create_sandbox(kits_dir, ...)`; production callers pass `config::kits_dir()`.
4. Seeded mixin: `assets/kits/daemoneye/kit.yaml`, `DAEMONEYE_KIT_YAML`, `config::kits_dir()` (+ path_audit/lifecycle registration), `ensure_dirs` writes/restores it; sandbox-config warning for undeclared `kit_args`.
5. `stage_script` drops the root `exec`; delete `stage_prep_args` + its test queues.
6. Live test: seed kit, create, `stat -c %U /de/scripts`, stage; run once live (900 s), then `sbx daemon stop`.
7. Config docs: `[sandbox.profile.researcher]` comment gains the three keys.
8. Mutation check on `create_args`, grep checks, four gates, evidence entry.

**Executor:** started; status flipped to `in-progress` (phase doc + README row).

**Executor:** hard_fail after 267 turns (`NoProgressStall`, 60 consecutive
read-only turns) with most of the phase written; the working tree was left
uncommitted. Run `2078aff9-cc69-4a2a-9b9d-0e1583335ef4`.

### Update — 2026-12-03 (takeover)

The architect took the phase over (assist 1 of 3). What the executor left
done: the profile fields and their warning, `create_args` with the kit
flags, `command_timeout` and `real_runner`, `resolve_kit_ref`, the
`kits_dir` threading, the seeded asset and `ensure_dirs`, the `stage_script`
change, the live test's `stat` step, and the named tests. What the takeover
fixed or added:

- **The two seeding tests deadlocked by design.** They `mem::forget` the
  `TestHomeGuard`, which holds `TEST_HOME_LOCK` forever: the second test to
  take it never returns. Each now holds `crate::test_home()` for its body.
- **Seven ghost/chat sandbox tests read the real HOME.** `ensure_sandbox`
  resolves `daemoneye` against `config::kits_dir()`, and these tests ran
  without a temporary HOME, so they expected `"daemoneye"` but saw
  `/home/matt/.daemoneye/kits/daemoneye`. Each now takes `test_home()`
  and expects `resolve_kit_ref("daemoneye", &kits_dir())`.
- **A real-HOME writer outside the file list.**
  `tests/integration.rs::alert_list_request_returns_the_snapshot` took the
  HOME lock but ran `Config::ensure_dirs` on the real HOME. That was a
  no-op until this phase; now it seeds `~/.daemoneye/kits/`. Found by
  bisecting after the real `kits/` reappeared; it now sets a temporary
  HOME. The stray `kits/` the executor's runs left (identical to the
  asset) was moved out of the real HOME.
- **Gates the executor never reached:** five clippy `needless_borrow`s;
  `runtime_tree.rs` and `assets/memory/knowledge/agent-runtime-layout.md`
  gain `kits/daemoneye/kit.yaml` (`every_policy_path_appears_in_tree`);
  `assets/memory/knowledge/config-reference.md` gains the three key rows
  (`config_reference_documents_every_config_field`); the asset-walk pin in
  `tests/doc_truth.rs` goes 15 → 16 for the new asset.
- **Behaviour 9:** `assets/etc/config.toml`'s researcher profile comment
  gains `kit`, `mixins` and `kit_args`.
- The live test's kits dir is now a `tempfile::TempDir`, removed on drop.

Files beyond the closed list, each for a gate above: `src/config/runtime_tree.rs`,
`assets/memory/knowledge/agent-runtime-layout.md`,
`assets/memory/knowledge/config-reference.md`, `tests/doc_truth.rs`,
`tests/integration.rs`.

### Update — 2026-12-03 (evidence)

Acceptance greps:

```
$ grep -rn 'stage_prep_args\|"-u"' src/shell/sbx.rs src/daemon/executor
(no output, exit 1)
$ grep -n '"shell".to_string()' src/shell/sbx.rs
(no output, exit 1)
$ cmp assets/kits/daemoneye/kit.yaml tests/fixtures/sbx/v0.55.0/kits/daemoneye/kit.yaml
(exit 0)
```

Mutation (`create_args` pushes the workload before the `--kit` flags), then
restored:

```
thread 'daemon::executor::sbx::tests::create_args_puts_the_daemoneye_mixin_first_and_the_workload_last' panicked at src/daemon/executor/sbx_tests.rs:371:5:
assertion `left == right` failed: two --kit flags, after the base flags: ["create", "--name", "de-ghost-r1", "--no-progress", "--pull", "missing", "--memory", "1g", "--cpus", "2", "shell", "--kit", "/tmp/kits/daemoneye", "--kit", "./extra", "--deny-network", "**"]
  left: [11, 13]
 right: [10, 12]
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3410 filtered out
```

After the restore: `test result: ok. 1 passed`.

Live run (daemon `stopped` before; `sbx daemon start --detach`, run, `sbx daemon stop`):

```
sbx version: v0.55.0
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 9.33s
$ sbx ls --json
[]
$ sbx daemon status --json
{
  "status": "stopped",
  "socket": "/home/matt/.local/state/sandboxes/sandboxes/sandboxd/sandboxd.sock"
}
```

Gates, on the final tree:

```
$ cargo fmt --all -- --check
(exit 0)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 4.74s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 14.52s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3401 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 144.60s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.52s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.49s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.72s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.91s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.83s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Architect:** done (takeover).
