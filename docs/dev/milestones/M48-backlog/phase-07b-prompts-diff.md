# Phase 07b — prompts-diff: see what a seeded prompt holds, before it goes

**Milestone:** M48 — Issue backlog
**Status:** in-progress
**Drafted:** 2026-12-12
**Depends on:** phase 07a (done)
**Estimated diff:** about +230 / −10 lines (half of it tests)
**Tags:** language=rust, kind=feature, size=s

## Status history

- 2026-12-12 — drafted (todo). This is the second half of phase 07. Phase
  07a records the seed and flags a modified copy. This phase adds the
  commands that flag points at.

## Goal

GitHub issue #20 (M48 decision 5). Phase 07a's workspace warning tells a
user whose `sre.toml` differs from the built-in prompt to run
`daemoneye prompts diff` or `daemoneye setup --overwrite-all`. This phase
makes the first command exist. It also makes the second one show what it
is about to discard, and it adds `prompts export`, which prints the
built-in text.

## Architecture references

- `src/config/prompt_seed.rs` (phase 07a): `SeedState` and
  `seed_state(on_disk, record, builtin)`.
- `src/config/seeds.rs`: `SRE_PROMPT_TOML`, `sre_seed_path()` and
  `overwrite_sre_prompt()`.
- `src/cli/local_cmds.rs`: `run_prompts`, today's `daemoneye prompts`
  listing.
- `src/cli/commands/setup.rs`: `run_setup`, whose `overwrite_prompt`
  branch calls `overwrite_sre_prompt`.

## Required behaviour

1. **The commands.** `daemoneye prompts` takes an optional subcommand:
   - none, or `list`: today's listing, unchanged.
   - `diff`: compares `etc/prompts/sre.toml` with the built-in prompt.
     - If they are equal, it prints `sre.toml matches the built-in prompt`
       and exits 0.
     - If they differ, it prints a unified diff and exits 1. The diff
       runs from the user's copy to the built-in, with 3 lines of
       context, and its headers are `sre.toml (yours)` and `built-in`.
       After the diff comes one line naming the state:
       - `Stale`: the copy is unmodified and upgrades at the next start;
       - `Modified` or `Unrecorded`: the copy is kept, and
         `daemoneye setup --overwrite-all` replaces it.
     - If the file is missing, it says so and exits 1.
   - `export`: writes the built-in prompt to stdout, byte for byte, with
     nothing added.
2. **`setup --overwrite-all`.** Before it overwrites a copy whose state
   is `Modified` or `Unrecorded`, it prints one line saying the user's
   copy is being replaced, then the same diff. A `Current`, `Stale` or
   missing copy is replaced with no diff.
3. **One testable core.** Put the diff and the report in plain
   functions, in a new file `src/cli/commands/prompts.rs`:
   - one that diffs two texts and returns `None` when they are equal;
   - one that builds `diff`'s whole output and exit code from the files
     on disk.

   The `clap` enum and `run_prompts_cmd`, the thin wrapper that prints
   and exits, live there too. `setup.rs` calls the same diff function.

## Scope

**Closed file list.** Log a reason in the Update Log before touching any
other file.
- New: `src/cli/commands/prompts.rs`, with its tests in `mod tests`.
- `src/cli/commands/mod.rs`: `mod prompts;` and a `pub use`.
- `src/cli/commands/setup.rs`: the `overwrite_prompt` branch only.
- `src/main.rs`: the `Prompts` variant takes the optional subcommand, and
  its one arm. **`main.rs` is about 9 lines under its 800-line production cap**, so add no
  more than 4 lines there; the enum lives in `prompts.rs`.
- `README.md`: rows for `prompts diff` and `prompts export` in the CLI
  table, beside `daemoneye prompts`.
- This phase doc, and its row in the milestone README.

**Edit order. Your first file edit is step 1, by turn 10.** Every fact
you need is below. Do **not** read the daemon, the workspace check or
the executor: they are not this phase's.
1. `prompts.rs` with the diff function returning `None` for everything,
   and the test `prompt_diff_shows_an_edited_line`. Run it, and paste its
   red `test result:` line **as your own tool output printed it**. Then
   the real function and the other tests.
2. The report function, `run_prompts_cmd`, `mod.rs`, and `main.rs`.
3. `setup.rs`, then the README rows.

**Facts (verified at 71b6fac9).**
- **The unified diff.** `similar = "3.2.1"` is already a dependency:
  ```
  similar::TextDiff::from_lines(old, new)
      .unified_diff()
      .context_radius(3)
      .header("sre.toml (yours)", "built-in")
      .to_string()
  ```
  `UnifiedDiff` implements `Display`; `context_radius` and `header` take
  `&mut self` and return `&mut Self`. Check equality first: the diff of
  equal texts is not an empty string to rely on.
- **The 07a names**, all reachable as `crate::config::…`: `SeedState`
  (`Missing`, `Current`, `Stale`, `Modified`, `Unrecorded`), `seed_state`,
  `sre_seed_path()`, `prompts_dir()`, `SRE_PROMPT_TOML` and
  `overwrite_sre_prompt()`.
- **The CLI.** In `src/main.rs`, `enum Commands` has a unit variant
  `Prompts,` documented "List available prompts in ~/.daemoneye/prompts/",
  matched as `Commands::Prompts => cli::run_prompts()?,`. Make it
  `Prompts { #[command(subcommand)] cmd: Option<cli::PromptsCommands> }`.
  Model the enum on `ConfigCommands` in `src/cli/commands/config_cmd.rs`
  (`#[derive(Subcommand)] pub enum …`, re-exported from
  `commands/mod.rs`, so `cli::` reaches it). `run_prompts` is
  `pub fn run_prompts() -> Result<()>` in `src/cli/local_cmds.rs`; call it
  for `None` and `List`, and leave it where it is.
- **`run_setup`** in `setup.rs`: `if overwrite_prompt { match
  crate::config::overwrite_sre_prompt() { … } }`. The diff goes before
  that call.
- **Test setup.** `crate::test_home()` returns `(guard, dir)`; take it
  once per test. Its `ensure_dirs` seeds `sre.toml` as the built-in, with
  its record. Write over `crate::config::prompts_dir().join("sre.toml")`
  to make a modified copy.

**Gotchas.**
- **No `std::process::exit` in the core**, only in `run_prompts_cmd`,
  so the tests can call the core.
- **Never write the real HOME.** Every test that touches a prompt file
  takes `crate::test_home()` first.
- **A red line must come from your own tool output.** Earlier phases
  pasted red lines that no tool run printed.
- **The `clippy --fix` hook** deletes imports that only tests use. Put
  test-only imports inside `mod tests`.
- **Editing.** Do not use `sed -i`; the executor refuses it. Add no new
  `#[allow]`.

## Acceptance criteria

1. `cargo test --lib` passes, and this loop prints nothing:
   `for t in prompt_diff_shows_an_edited_line prompt_diff_is_none_for_equal_texts prompts_diff_report_passes_on_the_builtin prompts_diff_report_fails_on_a_modified_copy prompts_diff_report_names_an_unrecorded_copy; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
   - The edited-line test asserts the output holds both headers, a `-`
     line with the user's text and a `+` line with the built-in's.
   - The report tests assert the exit code: 0 for the built-in, 1 for a
     modified copy. They also assert the text: "matches" for the
     built-in, and for an unrecorded copy (no record) a state line naming
     `setup --overwrite-all`.
2. **Mutation check.** Make the report function return exit code 0 when
   the texts differ. `prompts_diff_report_fails_on_a_modified_copy` then
   fails. Restore it, and paste both `test result:` lines as your tool
   output printed them.
3. **The commands run:**
   - `cargo run --quiet -- prompts export | cmp - assets/prompts/sre.toml`
     exits 0.
   - `cargo run --quiet -- prompts --help` names `diff` and `export`.
4. **Preservation:**
   - `git diff --stat 71b6fac9 -- Cargo.toml Cargo.lock tests/ src/ai/ src/daemon/ src/config/ assets/`
     prints nothing.
   - `cargo test --test hygiene --test layering --test doc_truth`
     passes, which proves `main.rs` is within its cap.
5. **Evidence:** paste into the Update Log:
   - the red line from step 1 of the edit order;
   - the lines from criterion 2;
   - the green lines for criteria 1 and 4;
   - criterion 3's two results.

## Test plan

- The diff and report functions' tests, in `prompts.rs`, on a test HOME.
- `setup`'s diff is the same function; `run_setup` itself has no test
  today, and this phase adds none.

## Authorizations

- New CLI subcommands, `prompts list`, `prompts diff` and `prompts export`.
- A new file, `src/cli/commands/prompts.rs`.
- No new dependency, no config key, no IPC change, no AI tool change.

## Out of scope

- The seed record and the upgrade (phase 07a, done).
- The prompt's wording (phase 08).
- Prompts other than `sre.toml`.
- A backup of the replaced copy.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–3, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance
   criteria 1–4 hold.
4. **Evidence** — criterion 5: paste the outputs into the Update Log,
   then set Status to `review` here and in the milestone README.

You have up to 1200 turns, so use them efficiently.

## Update Log
### Update — 2026-12-13 04:50 (started)

Tasks:
1. `src/cli/commands/prompts.rs`: stub `prompt_diff` returning `Some(String::new())` for everything, with the red test `prompt_diff_shows_an_edited_line`; run it red, then the real `similar`-based diff and the remaining tests.
2. The report core (`prompts_diff_report` over the on-disk file + built-in), `run_prompts_cmd` (the only `process::exit`), the `PromptsCommands` enum, `mod.rs` re-export, and the `main.rs` `Prompts { cmd }` variant + its arm.
3. `setup.rs`'s `overwrite_prompt` branch prints the same diff for a `Modified`/`Unrecorded` copy; README rows for `prompts diff` / `prompts export`.
4. Gates, mutation check, preservation checks; paste the evidence.

### Update — 2026-12-13 05:07 (evidence)

**Step 1 red line** (stub `prompt_diff` returning `Some(String::new())` for
everything, before the real `similar`-based diff):

```
test result: FAILED. 24 passed; 1 failed; 0 ignored; 0 measured; 4271 filtered out; finished in 0.37s
```

(`cli::commands::prompts::tests::prompt_diff_shows_an_edited_line` panicked —
the stub's empty string held neither header nor any `-`/`+` line.)

**Criterion 2 — mutation check.** Made `prompts_diff_report` return exit
code 0 when the texts differ:

```
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4299 filtered out; finished in 0.01s
```

(`prompts_diff_report_fails_on_a_modified_copy` asserted `code == 1`.) Restored:

```
test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 4297 filtered out; finished in 0.02s
```

**Criterion 1 — green lines.** The missing-name loop printed nothing.
`cargo test --lib`:

```
test result: ok. 4290 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 163.86s
```

**Criterion 3 — the commands run.**

`cargo run --quiet -- prompts export | cmp - assets/prompts/sre.toml`
(equivalent `cmp` of the captured stdout): exit 0, `EXPORT-MATCHES`,
stderr empty.

`cargo run --quiet -- prompts --help`:

```
Work with the seeded prompts (list, diff against the built-in, export)

Usage: daemoneye prompts [COMMAND]

Commands:
  list    List available prompts in ~/.daemoneye/prompts/
  diff    Compare etc/prompts/sre.toml with the built-in prompt. Prints a unified diff and exits 1 when they differ; says so and exits 0 when they match
  export  Print the built-in SRE prompt to stdout, byte for byte
  help    Print this message or the help of the given subcommand(s)

Options:
  -h, --help  Print help
```

**Criterion 4 — preservation.** `git diff --stat 71b6fac9 -- Cargo.toml
Cargo.lock tests/ src/ai/ src/daemon/ src/config/ assets/` printed nothing.
`cargo test --test hygiene --test layering --test doc_truth`:

```
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.19s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.15s
```

**Gates.** `cargo fmt --all` clean; `cargo build` zero warnings;
`cargo clippy --all-targets --all-features -- -D warnings` clean;
full `cargo test` green (lib 4290 passed; every integration suite `ok.`,
no failures).

**End-to-end verification** against the real binary and this host's real
`~/.daemoneye/etc/prompts/sre.toml`, which genuinely diverges from the
current built-in (phase 06c's `update_schedule` text is missing from the
user's copy) — a positive control: the report *must* flag a file known to
differ, and it did:

```
$ cargo run --quiet -- prompts diff; echo "exit=$?"
exit=1
--- sre.toml (yours)
+++ built-in
@@ -410,7 +410,10 @@
   (`ghost_runbook`), or plain commands. `command` and `ghost_runbook` are \
   mutually exclusive.
 - `list_schedules` / `cancel_schedule` (keeps history) / `delete_schedule` \
-  (permanent removal).
+  (permanent removal) / `update_schedule(job_id, sandbox)` — change an existing \
+  script job's sandbox to `inherit`, `host` or a profile name; nothing else \
+  changes. Approval-gated; refused to ghosts, for a non-script job, an unknown \
+  profile, or a value equal to the current one.
 - `interval`: ISO 8601 duration (`PT30S`, `PT5M`, `PT1H`, `P1D`).
 - `cron`: 5-field expression (`0 9 * * 1-5`). Mutually exclusive with `interval` \
   / `run_at`.
Kept: daemoneye setup --overwrite-all replaces your copy with the built-in.
```

