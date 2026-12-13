# Bug 1 on phase-07b: `setup --overwrite-all` says "Kept:" while it replaces the copy

**Severity:** major
**Status:** fixed (architect takeover, 2026-12-12)
**Filed:** 2026-12-12

## What's wrong

`setup --overwrite-all` on a modified `sre.toml` prints a state line that
says the copy is kept. It prints this just before it replaces the copy.
Captured in a temp HOME (a seeded copy with `# my edit` appended, then
`setup --overwrite-all`), from `grep -nE 'Replacing|^---|^\+\+\+|^-# my|Stale|Kept|Refreshed'`:

```
36:Replacing your edited …/home07b/.daemoneye/etc/prompts/sre.toml:
37:--- sre.toml (yours)
38:+++ built-in
43:-# my edit
44:Kept: daemoneye setup --overwrite-all replaces your copy with the built-in.
45:Refreshed built-in SRE prompt → …/home07b/.daemoneye/etc/prompts/sre.toml
```

The code is `src/cli/commands/setup.rs:254-274`. After the diff, it
matches on the seed state and prints `prompts diff`'s state lines:

```rust
            match state {
                crate::config::SeedState::Stale => println!(
                    "Stale: the unmodified copy upgrades to the built-in at the next start."
                ),
                _ => println!(
                    "Kept: daemoneye setup --overwrite-all replaces your copy with the built-in."
                ),
            }
```

The same block prints the "Replacing your edited …" line and the diff for
**any** copy that differs from the built-in. That includes a `Stale` copy,
with a `Stale:` line after it. Today the startup `ensure_dirs`
(`src/main.rs:371`) upgrades a `Stale` copy before `run_setup` runs, so
the CLI never reaches that case. The branch still contradicts the spec.
The text has no test, because it is built inline in `run_setup`.

## What should happen

Phase 07b, Required behaviour 2: "Before it overwrites a copy whose
state is `Modified` or `Unrecorded`, it prints one line saying the
user's copy is being replaced, then the same diff. A `Current`, `Stale`
or missing copy is replaced with no diff."

So the output is the replace line and then the diff. It has no state
line: `Kept:` is false at that point, and a `Stale` copy gets nothing.

## Root cause

`setup.rs` copies `prompts_diff_report`'s state-line `match`
(`src/cli/commands/prompts.rs:62-69`) into its own context. It gates the
block on `prompt_diff(..).is_some()` and never checks the seed state.
Required behaviour 3 asks for one testable core. Instead, the setup text
is assembled inside `run_setup`, which has no test, so nothing caught
this.

## Definition of done

- [x] In a temp HOME, `setup --overwrite-all` on a modified copy prints the
      replace line and the diff headers, and no `Kept:` or `Stale:` line.
      The command below prints `state-lines=0 headers=1 replacing=1`. It
      prints `state-lines=1 headers=1 replacing=1` against the current tree:
      `cd /home/matt/src/daemoneye && cargo build -q && H=$(mktemp -d -p target) && HOME=$PWD/$H ./target/debug/daemoneye setup >/dev/null 2>&1 && echo '# my edit' >> $H/.daemoneye/etc/prompts/sre.toml && HOME=$PWD/$H ./target/debug/daemoneye setup --overwrite-all > $H/out.txt 2>&1; echo "state-lines=$(grep -cE '^(Kept|Stale):' $H/out.txt) headers=$(grep -c '^--- sre.toml (yours)' $H/out.txt) replacing=$(grep -c '^Replacing' $H/out.txt)"; rm -rf $H`
- [x] `grep -nE 'Kept:|Stale:' src/cli/commands/setup.rs` prints nothing.
      It prints lines 268 and 271 today.
- [x] `run_setup` gets the text it prints before the overwrite from a plain
      function in `src/cli/commands/prompts.rs`. The function returns `None`
      for a `Current`, `Stale` or missing copy. Tests in that file's
      `mod tests` call it, and this loop prints nothing. It prints three
      `missing:` lines today:
      `for t in overwrite_notice_shows_the_diff_for_a_modified_copy overwrite_notice_shows_the_diff_for_an_unrecorded_copy overwrite_notice_is_none_for_a_stale_copy; do grep -rqE "fn $t\\b" src || echo "missing: $t"; done`
- [x] The four gates pass, and the phase's original criteria 1–4 still hold.
