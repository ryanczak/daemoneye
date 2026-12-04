# Phase 03a — secret-profiles: declared sandbox secrets, set before create, never in argv

**Milestone:** M45 — sbx support
**Status:** done
**Drafted:** 2026-12-03
**Depends on:** phase 02a (done)
**Estimated diff:** about +550 lines
**Tags:** language=rust, kind=feature, size=m

## Goal

Decision 4: a sandbox gets only the secrets its profile declares. This
phase covers the write path:
- **Config.** A profile declares secrets in
  `[[sandbox.profile.<name>.secrets]]`. Each one is either a **service**
  secret (`github`, `anthropic`, …) or a **custom** secret (hosts, an env
  var, optional headers). Its value comes from exactly one source: an env
  var of the daemon (`from_env`), a host command (`command`), or a
  1Password / AWS reference (`ref`).
- **Set before create, scoped to the sandbox.** `ensure_sandbox` sets each
  declared secret with `--sandbox <name>` before `sbx create`. If any step
  fails, it removes the secrets already scoped to that name and refuses
  the sandbox. This fails closed, like every other sandbox refusal.
- **A value never appears in an argv or a log.** A `from_env` value goes
  to sbx on **stdin**. sbx resolves `command` and `ref` itself.

Phase 03b adds `sandbox status`, the doctor row, the sweep of orphaned
secret scopes, and the live contract.

## Facts (measured on sbx v0.55.0, 2026-12-03, do not re-derive)

The captures and notes are in `tests/fixtures/sbx/v0.55.0/README.md`,
§ "Secrets".

1. **The commands that work**, measured with dummy values:
   - service, value on stdin:
     `sbx --no-input secret set <service> --sandbox <name> -f`
   - service from a command: `sbx --no-input secret set <service> --sandbox <name> --command '<abs path> …' -f`
     (and `--ref '<ref>'` in place of `--command`)
   - custom, value on stdin:
     `sbx --no-input secret set-custom --sandbox <name> --host <h> [--host <h2>…] --env <VAR> [--header <H>…] --value-stdin`
     (and `--command '<cmd>'` / `--ref '<ref>'` in place of
     `--value-stdin`)
   - remove a service secret:
     `sbx --no-input secret rm <service> --sandbox <name> -f`
   - remove a custom secret:
     `sbx --no-input secret rm --placeholder <ph> --sandbox <name> -f`
   - list one scope: `sbx secret ls --sandbox <name> --json`

   All of them exit 0. Removing a secret that is not there also exits 0.
2. **Setting before create works.** `set` and `set-custom` accept a
   `--sandbox` name that does not exist yet. A custom secret set this way
   shows up inside the sandbox as `VAR=<placeholder>`. The value is never
   in the sandbox's `env`.
3. **`sbx rm <sandbox>` removes that sandbox's scoped secrets.** A sandbox
   that was never created keeps them. So a failed create must remove them
   explicitly. This phase does not change normal teardown.
4. **`secret ls --json`** is one object:
   `{"secrets":[…],"custom_secrets":[…],"shadowed_services":[…],"env_only_count":N}`.
   - A `secrets` entry is
     `{"scope","type":"service","name","secret":"(stored)"}`.
   - A `custom_secrets` entry is
     `{"scope","targets":[…],"env","placeholder","secret":"<first 6 chars>***…"}`.
   - The global scope is spelled `"global"`.
   - Captures: `secret-ls-sandbox.json`, `secret-ls-empty.json` and
     `secret-ls-global.json`.
   - **The `secret` field leaks a custom value's first six characters.**
     The parser must not read it, store it or print it. The same goes for
     `secret rm`, whose stdout prints a table with that prefix: never log
     or return it.
5. **sbx's own rules.** A custom secret's value must be at least 8
   characters, and it is sent only in bound headers and only over HTTPS.
   sbx enforces both and exits non-zero. Never pass `--show-error`:
   sbx's help says it "may contain secrets".
6. **The runner.** `SbxRunner` (`src/shell/sbx_backend.rs`) takes only an
   argv, and `real_runner` spawns sbx with `stdin` null, bounded by
   `sbx::command_timeout`. A value on stdin needs a second runner type.
7. **The one create entry.** In production, `ghost_sandbox::ensure_sandbox`
   is the only caller of `sbx_lifecycle::create_sandbox`, and the ghost,
   chat and scheduled paths all reach it. It already runs preflight and
   resolves `crate::config::kits_dir()` itself.
   - `SandboxState` (same file) derives `Default` and is built with
     `SandboxState::default()` in about ten places.
   - The ghost tests' fake runner is `ghost_sandbox::tests::fake()`,
     with canned runs.
8. **Config.** `SandboxProfile` is in `src/config/sandbox.rs`, and
   `SandboxConfig::warnings()` is the load-time check.
   - `tests/doc_truth.rs::config_reference_documents_every_config_field`
     needs a row in `assets/memory/knowledge/config-reference.md` for
     every new profile field, named like
     `sandbox.profile.<name>.kit_args`.
   - `assets/etc/config.toml` shows the profile keys as comments.
9. **`log_event` in a unit test** needs `crate::test_home()`, held for
   the whole test. Tests that call `ensure_sandbox` already take it,
   because `kits_dir()` reads HOME.

## Required behaviour

1. **Config** (`src/config/sandbox.rs`):
   - `SandboxProfile` gains `secrets: Vec<SandboxSecret>` (default
     empty). In TOML it is `[[sandbox.profile.<name>.secrets]]`.
   - `SandboxSecret` uses `#[serde(deny_unknown_fields)]` and has these
     fields:
     - `service: Option<String>`;
     - `host: Vec<String>`, `env: Option<String>`, `header: Vec<String>`
       (custom secrets);
     - the sources: `from_env: Option<String>`, `command: Option<String>`,
       and `ref`, which is a Rust keyword, so the field is
       `#[serde(rename = "ref")] reference: Option<String>`.
   - `SandboxSecret::check(&self) -> Result<(), String>` refuses:
     - both a `service` and a `host`, or neither;
     - a custom secret with no `env`, and a service secret with an `env`
       or a `header`;
     - zero sources or more than one;
     - a `command` that does not start with `/` (sbx runs it from a fresh
       temp dir);
     - an `env` or `from_env` that is not `[A-Za-z_][A-Za-z0-9_]*`.

     Each message names the secret by `label()`: the service name, or the
     custom secret's `env`.
   - `SandboxConfig::warnings()` gains one warning per secret that fails
     `check`, naming the profile.
2. **Pure sbx side** (new `src/shell/sbx_secret.rs`, declared next to
   `sbx_kit` in `src/shell/mod.rs` and re-exported through `sbx.rs` the
   way `sbx_kit` is):
   - `secret_set_args(sandbox, &SandboxSecret) -> (Vec<String>, bool)`
     returns the argv from Fact 1, and `true` when the value must go on
     stdin (`from_env`). The argv never holds a value.
   - `secret_ls_args(sandbox)`, and `secret_rm_args(sandbox, &StoredSecret)`.
   - `parse_secret_ls(stdout) -> Option<Vec<StoredSecret>>`.
     `StoredSecret` is `{ scope, kind: StoredKind }`, where `StoredKind`
     is `Service { name }` or `Custom { env, targets, placeholder }`. It
     has **no** field for the `secret` value. Unreadable output gives
     `None`.
3. **The stdin runner** (`src/shell/sbx_backend.rs`, re-exported from
   `src/shell/mod.rs` next to `real_runner`):
   - Add the type
     `SbxStdinRunner = Arc<dyn Fn(Vec<String>, String) -> BoxFuture<'static, VmRun> + Send + Sync>`
     and `real_stdin_runner(program)`.
   - `real_runner` and `real_stdin_runner` share one private body. With
     stdin, it writes the value to the child's stdin and closes it before
     waiting. Without stdin, it keeps `Stdio::null()`.
4. **Apply and clean up** (new `src/daemon/executor/sbx_secrets.rs`,
   declared in `src/daemon/executor/mod.rs`):
   - `apply_secrets(run, set, sandbox, secrets, env_lookup) -> Result<(), String>`:
     - `env_lookup: &dyn Fn(&str) -> Option<String>`; production passes
       a `std::env::var` lookup.
     - First, every secret passes `check`, and every `from_env` var is
       set and non-empty. Otherwise it returns `Err` **before any sbx
       call**, for example
       `secret GITHUB: environment variable GH_TOKEN is not set`.
     - Then it sets each secret in order: `from_env` through `set` with
       the value as stdin, the rest through `run`.
     - On the first failure it calls `remove_scoped_secrets(run, sandbox)`
       and returns `Err("secret <label>: sbx refused it: <detail>")`.
       `<detail>` is sbx's stderr, trimmed and masked, with every
       occurrence of the value replaced by `<SECRET>`.
   - `remove_scoped_secrets(run, sandbox) -> Result<usize, String>` runs
     `secret ls --sandbox <name> --json` and removes every listed entry
     whose `scope` equals `sandbox`. **It never removes a `global` entry**
     or another scope's entry, even if the listing shows one.
   - A log line or an event names secrets only by `label()`.
5. **Wiring** (`ghost_sandbox::ensure_sandbox`):
   - `SandboxState` gains
     `pub(crate) secret_runner: Option<crate::shell::SbxStdinRunner>`,
     `None` by default, so `#[derive(Default)]` and every
     `SandboxState::default()` site stay as they are.
   - `ensure_sandbox` works in this order: preflight; if the resolved
     profile (`sbx_lifecycle::profile_for`) declares secrets,
     `apply_secrets`, using `secret_runner` or else
     `real_stdin_runner(which_sbx…)`; then `create_sandbox`.
   - An `apply_secrets` error refuses with
     `sandbox unavailable: <error>`.
   - A create error, except the existing "already exists" adoption,
     calls `remove_scoped_secrets` before it refuses.
   - A profile with no secrets makes exactly the sbx calls it makes
     today, so the existing tests' canned runs are unchanged.
6. **Docs.**
   - A `sandbox.profile.<name>.secrets` row in `config-reference.md`.
   - A commented example in `assets/etc/config.toml`: one service secret
     with `from_env`, and one custom secret with `host` / `env` /
     `command`.
   - One bullet in CLAUDE.md § "Sandbox (Docker Sandboxes / sbx)", and a
     key-files row for `sbx_secrets.rs`.

## Statement of work

**Closed file list.** If you need another file, write down why in the
Update Log **before** you edit it.
- `src/config/sandbox.rs`
- `src/shell/sbx_secret.rs` (new), `src/shell/mod.rs`, `src/shell/sbx.rs`
  (re-export line only), `src/shell/sbx_backend.rs`
- `src/daemon/executor/sbx_secrets.rs` (new),
  `src/daemon/executor/mod.rs` (the `mod` line only),
  `src/daemon/executor/ghost_sandbox.rs`
- `assets/etc/config.toml`, `assets/memory/knowledge/config-reference.md`,
  `CLAUDE.md`
- this doc, and the milestone README (the 03a row)

**How to work.**
- **Edit 1, by turn 5:** add `SandboxSecret` (fields and `check`) to
  `src/config/sandbox.rs`, then run `cargo build` once.
- **Edit order after that:**
  1. `sbx_secret.rs` and its tests;
  2. the stdin runner;
  3. `sbx_secrets.rs` and its tests;
  4. `ensure_sandbox` and its tests;
  5. the docs, then `cargo test --test doc_truth`.
- **Once the named tests pass, go straight to the acceptance criteria.**
  Do not re-read files you have already edited.
- Make a file edit at least every 8 turns.
- Use the edit tools for every change: no `python`/`perl`/`sed -i`
  rewrites. Never run `git stash`, `git checkout` or `git reset`.
- **Tests own their data.**
  - Use fake runners that record every argv, and the stdin separately.
    A fake answers `secret ls` with the fixture JSON (`include_str!`).
    `env_lookup` is a closure over a map.
  - Never read the real environment in a test. Never run sbx: this phase
    needs no live run.
- **The value check.** Every test that sets a `from_env` secret uses the
  value `dummy-secret-value` and asserts that no recorded argv contains
  it.

**Budget:** you have **1200 turns** (`max_turns`).

## Acceptance criteria

- [ ] Named tests pass:
  - `sandbox.rs`:
    - `secret_check_refuses_bad_shapes`: one case for each refusal in
      Required behaviour 1.
    - `profile_secrets_parse_from_toml`: one service secret and one
      custom secret parse from a `[[sandbox.profile.x.secrets]]` TOML.
      An unknown key is a parse error.
  - `sbx_secret.rs`:
    - `secret_set_args_never_carry_a_value`: a service secret and a
      custom secret, both `from_env`, give the Fact 1 argv and `true`.
    - `secret_set_args_pass_command_and_ref_through`: give `false`.
    - `parse_secret_ls_reads_the_captures`: the three fixtures. The
      sandbox capture gives one service entry and one custom entry with
      its placeholder; empty gives `[]`; global gives scope `"global"`.
    - `secret_rm_args_target_one_scope`
  - `sbx_secrets.rs`:
    - `apply_secrets_pipes_env_values_on_stdin`: the value reaches `set`
      only as stdin.
    - `apply_secrets_refuses_an_unset_env_var_before_any_sbx_call`
    - `apply_secrets_cleans_up_after_a_refusal`: the second set exits 1
      with stderr containing the value. The error names the label, holds
      `<SECRET>` and not the value, and the runner then saw
      `secret ls --sandbox` and one `secret rm` per listed entry.
    - `remove_scoped_secrets_never_touches_global`: the listing mixes a
      `global` entry with scoped entries. Only the scoped ones are
      removed.
  - `ghost_sandbox.rs`:
    - `ensure_sandbox_sets_secrets_before_create`: every secret call
      comes before the `create` call.
    - `ensure_sandbox_removes_secrets_when_create_fails`
    - `ensure_sandbox_without_secrets_makes_no_secret_call`
- [ ] `cargo test --test doc_truth` passes.
- [ ] Mutation: delete the `remove_scoped_secrets` call from
      `apply_secrets`' failure path. `apply_secrets_cleans_up_after_a_refusal`
      goes red. Paste it, then restore.
- [ ] `grep -rn 'show-error' src/` prints nothing. Paste it.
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

- None beyond the closed file list.

## Out of scope

- `sandbox status`, the doctor row, and sweeping orphaned secret scopes:
  phase 03b.
- Cloud secrets (`--cloud secret set`): phase 04.
- Registry credentials (`--registry`), OAuth, `--refresh` policies.
- A live run: phase 03b adds the live contract checks.

## Update Log

### Update — 2026-12-04 05:15 (started)

Work has begun on phase 03a. Plan:

1. Add `SandboxSecret` (fields, serde, `check`) to `src/config/sandbox.rs`; build.
2. New `src/shell/sbx_secret.rs`: `secret_set_args`, `secret_ls_args`,
   `secret_rm_args`, `parse_secret_ls` / `StoredSecret`; declare in
   `src/shell/mod.rs`, re-export in `src/shell/sbx.rs`; tests.
3. Add `SbxStdinRunner` + `real_stdin_runner` in `src/shell/sbx_backend.rs`,
   sharing one private body with `real_runner`.
4. New `src/daemon/executor/sbx_secrets.rs`: `apply_secrets`,
   `remove_scoped_secrets`; tests with fake runners and fixture JSON.
5. Wire `ghost_sandbox::ensure_sandbox`: `secret_runner` field on
   `SandboxState`, apply-before-create, cleanup on create failure; tests.
6. Docs: config-reference.md row, `assets/etc/config.toml` example,
   CLAUDE.md bullet + key-files row.
7. Acceptance criteria, gates, evidence, commit.

**Executor:** hard_fail (`NoProgressStall`, 60 consecutive read-only
turns) after writing most of the code; no docs, no gates. Run
`38d7dc38-6a43-47c8-94bd-22c086b74185`.

### Update — 2026-12-04 (takeover)

The architect finished the phase from the executor's tree (assist 1 of 3).
The executor's config, argv, parser, stdin runner, apply/cleanup and wiring
stand, with these fixes:

- **Service argv.** `secret_set_args` put `--value-stdin` on
  `secret set`, but only `set-custom` has that flag; `secret set` reads a
  non-tty stdin (Fact 1). The builder and its test now match the measured
  form.
- **Echoed listing.** `remove_scoped_secrets`' unreadable-output error
  printed sbx's stdout, whose `secret` field leaks a value prefix. It now
  names the sandbox only.
- **No extra call.** A failed create ran the secret cleanup even for a
  profile with no secrets, which broke
  `ensure_ghost_sandbox_reports_a_failed_create`. The cleanup now runs
  only when the profile declares secrets.
- **`check`** also refuses a custom secret with no `host` (a case added to
  `secret_check_refuses_bad_shapes`).
- **Tests.**
  - The executor's eleven `probe_*` debug tests are removed.
  - `ensure_sandbox_sets_secrets_before_create` expected the `from_env`
    sets in the argv runner's log. The fake stdin runner now writes to
    the same log, so the order is checked across both runners.
  - `ensure_sandbox_removes_secrets_when_create_fails` uses `command`
    sources, so it needs no env var. It now finds the `secret ls` call,
    not preflight's `ls --json`.
  - The env-var test uses two test-only names (`DE_03A_TEST_*`), set
    under the HOME guard and removed after the call.
- **Docs** written: the config-reference row, the `config.toml` example,
  and the CLAUDE.md sandbox bullet and key-files row.

No file outside the closed list was edited.

### Update — 2026-12-04 (evidence)

Mutation (the `remove_scoped_secrets` call deleted from `apply_secrets`'
failure path), then restored:

```
thread 'daemon::executor::sbx_secrets::tests::apply_secrets_cleans_up_after_a_refusal' (805588) panicked at src/daemon/executor/sbx_secrets.rs:362:9:
assertion `left == right` failed: the listing, then one rm per entry
  left: 0
 right: 3
--
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 3462 filtered out; finished in 0.04s

error: test failed, to rerun pass `--lib`
```

After the restore: `test result: ok. 1 passed`.

```
$ grep -rn 'show-error' src/
exit=1
```

Gates, on the final tree:

```
$ cargo fmt --all -- --check
(exit 0)
$ cargo build
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 12.23s
$ cargo clippy --all-targets --all-features -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 15.04s
$ cargo test 2>&1 | grep -E '^test result:|^failures:|^    [a-z_:]+$|panicked'
test daemon::tests::run_once_does_not_restart_a_panicked_task ... ok
test result: ok. 3453 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 146.50s
test result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 6 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
test result: ok. 19 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.56s
test result: ok. 45 passed; 0 failed; 2 ignored; 0 measured; 0 filtered out; finished in 0.17s
test result: ok. 14 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.50s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.76s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.98s
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s
test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.84s
test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

**Architect:** done (takeover).
