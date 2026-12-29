# Phase 05b3: The factory's profile

**Milestone:** M54 Factory foundations
**Status:** done
**Depends on:** phase-05b2
**Estimated diff:** ~450 lines, half tests
**Tags:** language=rust, kind=feature, size=s

Architect-written: it is a profile, a kit and wiring (PE, 2026-12-28). The review is independent.

## Goal

With `[sandbox] enabled` and nothing else configured, a run's checks build a Rust repository in their sandbox, and the second build does not start from the beginning.

## Measured (2026-12-29, sbx v0.57.0, DaemonEye itself, 8 CPUs)

| What | Result |
|---|---|
| Create with the kit (gcc, libc6-dev, Rust) | 36 to 41 s |
| `cargo test --no-run` with 4 GiB | the compiler is killed; there is no swap |
| The same with 8 GiB | passes, with a peak of 5.9 GiB |
| build, clippy, `test --no-run`, dependencies there but nothing built | 98 s, 89 s, 167 s |
| The same in a new sandbox, with the cache | 15 s, 33 s, 34 s |
| The whole `cargo test` | 536 s; 5545 pass, 4 fail |
| The cache's build output | 20 GB after two toolchains, of which 5.2 GB from the first |

- A kit's own network policy holds while it installs and afterwards. DaemonEye's rules for a local sandbox come only after the create.
- The newest stable Rust has lints that DaemonEye's code fails with `-D warnings`. The checks of a repository without a `rust-toolchain.toml` change with Rust's releases.
- Two of the four failures need `sbx` on the `PATH`. Two need `target/` in the checkout.

## Behaviour

1. **The profile `factory`** needs no definition. The built-in one has the kit `daemoneye-factory`, 8 GiB, and the operator's proxy. A `[sandbox.profile.factory]` in the configuration stands for it whole.
2. **The kit `daemoneye-factory`** installs gcc, libc6-dev and Rust with clippy and rustfmt, and puts `cargo` on the `PATH`. Its argument `toolchain` is `stable` by default. While installing it allows the Debian and Rust hosts, and afterwards the registries of the four presets. It is daemon-owned: restored at each start, and neither `write_kit` nor `delete_kit` touches it.
3. **The build cache.** A local sandbox for checks has `<workspace_root>/.cache/<repository>-<hash>/checks` at `/cache`, writable, and the environment that brings cargo, Go, pip and npm there. A profile's own `env` goes before it. A cloud profile gets none, and neither does one with a mount of its own there.
4. **Its size.** `[factory.sandboxes] cache_max` (40 GiB) is looked at before a sandbox opens; a cache that holds more is emptied whole. `"0B"` means no cache.
5. **A problem with the cache never stops a run:** it is logged, and the build is a slow one.
6. **The code under review writes in the cache.** The host follows no link in it and runs nothing from it. The executor does not get it (05b4).

## Scope

- `src/config/sandbox_factory.rs` (new), `sandbox_chat.rs`, `factory.rs`, `kits.rs`, `seeds.rs`, `mod.rs`; `assets/kits/daemoneye-factory/kit.yaml` (new); the generated `config-reference.md`
- `src/daemon/factory/cache.rs` (new), `pool.rs`, `sandbox.rs`, `role_runner/gates.rs`, and their tests
- `src/skills/install/git_tests.rs`, `pool_tests.rs`: the tests that needed `target/` or `sbx`
- `tests/factory_sandbox_live.rs`, `CLAUDE.md`, `tests/doc_truth.rs` (the number of asset files it pins)

## Spec

1. **Profile and kit** — built in, seeded, daemon-owned.
2. **Cache** — place, size, mount, environment.
3. **Evidence** — tests, mutations, the live check, the four gates.

## Acceptance criteria

- [x] The four gates pass.
- [x] With no profile configured, the create has the kit, 8 GiB and the cache (`the_built_in_profile_needs_no_configuration`).
- [x] The live check passes on the installed `sbx`: the Rust preset's gates pass on a crate with a dependency, and a second sandbox does not build the dependency again.
- [x] Mutations, each red: the size check; following a link while emptying; the cloud profile's exception; the built-in fallback of `factory_profile`; the refusal to write the kit.
- [x] No test calls the real `sbx`.
- [x] bug-05b3-1 to 4: `grep -rhoE 'fn (the_cache_waits_for_the_startup_sweep|emptying_follows_no_link_that_appears_meanwhile|a_directory_that_cannot_be_read_does_not_hide_its_size|a_script_with_an_undefined_factory_profile_has_no_network|the_gates_bring_the_repositorys_cache|the_built_in_factory_profile_gives_no_warning)\b' src | sort -u | wc -l` prints 6 (0 at the bounce), and all six pass.
- [x] The Update Log pastes the red run that each bug file asks for.
- [x] The four gates pass again after the fixes.

## Out of scope

- The executor's sandbox and its own cache (05b4). A cloud profile for the factory: the person defines it, and can name the kit in its `mixins`.
- A `rust-toolchain.toml` for DaemonEye itself: for phase 12 and the PE.

## Update Log

### Update — 2026-12-29 (implementation, architect)

**Summary:** `SandboxConfig::factory_profile` gives the defined profile or the built-in one. `BuildCache` (`src/daemon/factory/cache.rs`) puts the mount and the environment into a copy of the `[sandbox]` section for the sandbox that opens. `FactorySandbox::open` has no new argument.

**Gates:** fmt, build and clippy clean. `cargo test --no-fail-fast`, library:

```
test result: ok. 5556 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 544.04s
```

In that run every other binary passed except `doc_truth`, which pins the number of files under `assets/` and found the new kit. The number is now 21 and `doc_truth` passes (14). The whole suite was not run again after that one-line change to a test.

**Mutations**, each red, then taken back:

| Mutation | Red test |
|---|---|
| no size check | `a_cache_over_its_limit_is_emptied_and_nothing_else` |
| a link is followed while emptying | the same; it was green until the test looked at the permissions behind the link |
| a cloud profile gets the cache | `a_profile_with_no_room_for_the_cache_stays_as_it_is` |
| no built-in fallback | `a_defined_factory_profile_stands_for_the_built_in_one`, `a_profile_gets_the_cache_and_keeps_its_own_words`, `the_built_in_profile_needs_no_configuration` |
| the kit can be written | `delete_kit_dir_removes_the_kit_and_names_its_files` |

**Known limits**
- A build can write a `cargo/config.toml` or a build output into the cache that the next commit's checks then use. The checks of a repository trust its earlier commits.
- The size is looked at only between sandboxes; one run of the checks can pass it.
- The cache of a repository that is no longer worked on stays. Its directory can be deleted by hand.
- Go, Python and TypeScript have their hosts and cache places in the kit and the environment, but only Rust was run.
- `scheduled_script_fails_closed_when_the_sandbox_is_unavailable` still needs `sbx` on the `PATH`, so DaemonEye's own suite has one test that fails inside a sandbox.

### Update — 2026-12-29 (end-to-end verification)

`DAEMONEYE_SBX_LIVE=1 cargo test --test factory_sandbox_live -- --ignored --nocapture` against sbx v0.57.0:

```
cold: open in 39.86138869s
warm: open in 34.800413151s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 97.70s
```

The Rust preset's gates passed in both sandboxes, and the second did not check the dependency again. The sandboxes were removed, and the sbx daemon was started for the check and stopped after it.

### Review verdict — 2026-12-29

- **Verdict:** bounced
- **Bugs:** bug-05b3-1, -2, -3 (major), bug-05b3-4 (minor)
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates, each run once (lib `5556 passed; 0 failed; 11 ignored`, every other binary ok, `doc_truth` with 14, in one `--no-fail-fast` run). No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree:** 15. Thirteen made a named test fail: the five of the table above, and the built-in fallback of `profile_or_default`, a `:` kept in the cache's name, a profile with its own mount at `/cache`, the refusal of a place in `~/.daemoneye`, a file with two names counted twice, the profile's own `env`, the seeding of the kit, and opening a read-only directory. Two did not: bug-05b3-4.
- **No real `sbx`:** 1,476 tests (`factory kit seed sandbox config:: sbx`) ran with a stand-in for `sbx` first on the `PATH` that logs each call. It was never called.
- **Read and found right:** the memory check and the create see the same profile, since the cache adds only a mount and environment to it, and both use the configuration that `wait_for_place` gave; a host with too little memory gets a park that says so, not a wait for ever; the repository's part of the path cannot leave `.cache` nor bring a `:`; a root inside `~/.daemoneye`, with `..` or not absolute is refused and logged; one repository has one unfinished run, by its canonical path; the sandbox can write in `checks` only, so it cannot replace that directory itself.
- **Scope deviations:** none.
- **Notes, none blocking:**
  1. The agent's texts name only `daemoneye` as the kit that cannot be written: `assets/prompts/base.md`, `write_kit` / `delete_kit` / `list_kits` / `read_kit` in `src/ai/tools/defs.rs`, `assets/memory/knowledge/agent-runtime-layout.md`, and the tool table of `CLAUDE.md`. A `write_kit` for `daemoneye-factory` is refused with a clear reason.
  2. The configuration reference says the cache is `.cache/<repository>`; it is `.cache/<repository>-<hash>/checks`. A person who deletes one by hand looks for the name.
  3. A profile's `env_file` is not looked at: a `CARGO_HOME` in it stands beside the cache's own `-e CARGO_HOME`. Which of them `sbx` takes was not measured. Behaviour 3 names `env` only.
  4. Doctor's kits row does not validate `daemoneye-factory` for the built-in profile, since it goes through the defined profiles.
  5. A Go, Python or TypeScript repository with nothing configured used to park and ask for a profile. Now it gets a sandbox that has the hosts but no Go or Node, and its gates fail as if the code were wrong.
  6. A path longer than the system allows makes `empty` fail each time: from then on the repository has no cache, its files stay, and only the log says so.
  7. `shell_for_owner_in_sandbox_creates_then_reuses` (`src/shell/session_tests.rs:1170`) failed in the scratch worktree in a run of the 1,476 tests above; an identical run before it failed as well, but its output was lost. It passed in the full run. The phase does not touch it, and the cause was not looked for.
- **Calibration:** none

### Update — 2026-12-29 (bug-05b3-1 to 4 fixed, architect)

**Summary:**
- **Bug 1:** the host now goes through the cache by descriptors (`O_NOFOLLOW`, each step from the directory it is in), and `remove_dir_all` follows no link either. `checkout` waits for the startup sweep before it looks at the cache.
- **Bug 2:** a directory that is shut is opened while it is measured, and a size that cannot be told is an error, so the sandbox opens without the cache.
- **Bug 3:** `profile_or_default` knows no built-in factory profile. `FactorySandbox::open` puts it in the configuration it creates from, and the memory check uses `factory_profile`.
- **Bug 4:** both rules have a test.
- New rule: a cache deeper than 200 directories is not used, since removing it needs stack and a descriptor for each.

**Red on the code of `7e2203a0`** (its `cache.rs`, `pool.rs` and `sandbox_chat.rs` with the new tests):

```
thread '…scheduled::tests::a_script_with_an_undefined_factory_profile_has_no_network' panicked at src/daemon/scheduled_tests.rs:1637:9:
  left: Proxy(ProxyRules { allow: [], deny: [] })
 right: None
thread '…cache::tests::a_directory_that_cannot_be_read_does_not_hide_its_size' panicked at src/daemon/factory/cache_tests.rs:127:5:
900 kB passed a limit of 200 kB
thread '…cache::tests::emptying_follows_no_link_that_appears_meanwhile' panicked at src/daemon/factory/cache_tests.rs:172:5:
assertion `left == right` failed: a directory outside the cache was changed
  left: 448
 right: 320
thread '…pool::tests::the_cache_waits_for_the_startup_sweep' panicked at src/daemon/factory/pool_tests.rs:451:5:
an old sandbox may still work in it
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 5571 filtered out; finished in 0.73s
```

**Mutations**, each red, then taken back:

| Mutation | Red test |
|---|---|
| the gates pass no cache on (bug 4) | `the_gates_bring_the_repositorys_cache`: 75 passed, 1 failed |
| the warning looks at the defined profiles only (bug 4) | `the_built_in_factory_profile_gives_no_warning`: 26 passed, 1 failed |
| no `O_NOFOLLOW` | `emptying_follows_no_link_that_appears_meanwhile` |
| no limit on the depth | `a_cache_that_goes_too_deep_is_not_used` |
| `open` leaves the profile out | `the_built_in_profile_is_whole_without_a_cache` |
| the memory check does not know the built-in profile | `the_built_in_profiles_memory_is_what_a_place_needs` (written after this one stayed green) |

**Gates:** fmt, build and clippy clean at `1265863c`. `cargo test --no-fail-fast` exited 0, library:

```
test result: ok. 5565 passed; 0 failed; 11 ignored; 0 measured; 0 filtered out; finished in 547.68s
```

That run was at `8f2367b0`. After it, one line of a test changed for clippy, and only the pool's tests ran again (16 passed).

**Known limits, added**
- A sandbox that neither `rm` nor `stop` could end can still write in the cache while the next one uses it. The host is safe from it; the builds may not be.
- A cache whose size cannot be told, or that cannot be removed, is not used and stays on the disk. The log says so.
- A Go, Python or TypeScript repository gets the built-in profile too, which has no toolchain for it. Its gates should fail, and its person has to name a profile of their own.
- A `CARGO_HOME` in a profile's `env_file` is not looked at when the cache adds its own.

### Update — 2026-12-29 (end-to-end verification, again)

The live check on sbx v0.57.0 at `8f2367b0`:

```
cold: open in 40.828340717s
warm: open in 34.878812555s
test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 98.57s
```

### Review verdict — 2026-12-29 (second round)

- **Verdict:** escalated
- **Bounces:** 1 (bug-05b3-1 to 3 major, bug-05b3-4 minor). The architect wrote the phase and fixed the bugs in `3ec45b16`. This second review filed none.
- **Executor:** Claude Code (direct); there was no executor run to inspect
- **Verified at review:** the four gates at `ad1b1d35`, each run once (lib `5565 passed; 0 failed; 11 ignored`, every other binary ok, in one `--no-fail-fast` run). So the suite has now run after the last change of a test. No test wrote to the real `~/.daemoneye`, and its `config.toml` is unchanged. The live check was not run again; its result is the architect's.
- **Mutations, in a scratch worktree:** 9, each with a named test red: `O_NOFOLLOW`, the wait for the sweep, the profile put in by `open`, the memory check's lookup, the opening of a shut directory, a size that cannot be told taken as 0, the gates' cache, a built-in factory profile in the general lookup, and the configuration warning. The same 63 tests pass on the code as it is.
- **The test that races:** 8 of 8 runs green on the code as it is, 15 of 15 red without `O_NOFOLLOW`. When green it always takes its 3 s.
- **Tried on the new `cache.rs`:** a tree whose path is about 8,000 bytes long, with a shut directory, a pipe and a link to `/etc` in it, is measured and emptied, so note 6 of the first review is settled for all but the depth. A tree of 200 directories is measured and removed with a stack of 512 KiB.
- **Read and found right:** the wait in `checkout` is the one `ensure_sandbox` made before, only earlier, and a wait that runs out gives the place back; `open` creates from the same profile that the memory check read; nothing but a factory's sandbox can get the built-in profile.
- **Scope deviations:** none new.
- **Notes, none blocking:**
  1. `emptying_follows_no_link_that_appears_meanwhile` leaves a directory in `/tmp` each time it passes: `other` keeps mode 0500 with a file in it, so the `TempDir` cannot remove it and says nothing. Seen after the full run (`/tmp/.tmpDJMeTH/other`), and three more from before it. Giving `other` its mode back at the end of the test would do.
  2. The measuring holds two descriptors for each level, not one: about 400 at the deepest, for a moment. Two repositories with such caches at once come near a limit of 1024 for the daemon. Real build trees are far from it.
  3. One commit whose tests make a directory deeper than 200 takes the cache from its repository until a person deletes it by hand. The Known limits say so; only the log tells the person.
  4. Notes 1, 4 and 7 of the first round stay open; 2 is fixed, and 3 and 5 are now Known limits.
- **Calibration:** none
