# Phase 09a — apply-plan: plan a fit's kit, profile, target binding and credential binding

**Milestone:** M49 — Sandbox fitting
**Status:** in-progress
**Drafted:** 2026-12-14
**Depends on:** phase 06 (fit drafts), phase 07b1 (`draft_grants`), phase 05 (the runbook `profile:` key)
**Estimated diff:** about +550 lines: one new pure config module (about half tests) and one `mod` line
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).

## Goal

A fit is bound by one always-asked tool, `apply_sandbox_fit`. It writes four things, all-or-nothing:
1. the draft's kit into `~/.daemoneye/kits/<name>/kit.yaml`;
2. a profile `[sandbox.profile.<name>]` in `config.toml` from the draft's `profile.toml`;
3. the target's binding to that profile: a job's `sandbox` field, or a runbook's `profile:` frontmatter key;
4. the sbx credential binding in `~/.config/sbx/credentials.yaml`, for each `credential@1` the kit grants.

Here `<name>` is the draft name.

This phase builds the **plan**: pure functions that turn a draft and the current file texts into every new text, plus the plain-language lines the panel shows. Nothing is written. Phase 09b adds the tool, the panel, the all-or-nothing commit and the docs.

## Architecture references (facts, so you need not re-read the tree)

- **Drafts** (`src/config/fit_drafts.rs`):
  - `pub struct FitDraft { pub target: FitTarget, pub name: String, pub dir: PathBuf, pub kit_yaml: String, pub profile_toml: String }` is at line 103.
  - `FitTarget::{Job(String), Runbook(String)}` is at line 18, and `draft_name()` at line 68.
  - The test helpers write drafts with `write_draft(root, &target, kit_yaml, profile_toml)` (line 156).
- **Grants** (`src/config/fit_grants.rs`).
  - `pub fn draft_grants(draft: &FitDraft) -> Vec<String>` (line 15) gives the panel's plain-language lines.
  - It reads the kit with `serde_saphyr::from_str::<serde_json::Value>(&draft.kit_yaml)`. A `credential@1` capability's `config.service` is a string, and `config.apiKey.inject[].domain` holds its domains (lines 88–110).
  - `serde-saphyr` is built with `deserialize` only, and there is **no YAML serializer** in the crate. Write YAML by hand (Required behaviour 3). Adding a dependency or a feature is out of scope.
- **The config edit core** (`src/config/edit.rs`).
  - `pub enum Edit { Set { key, value }, Unset { key } }` (line 21). `value` is parsed as one TOML value: `["a"]`, `{ proxy = {} }` and `[{ host = "/x", path = "/y" }]` all work.
  - `pub fn plan_edit(path, current_text, &Edit) -> Result<EditPlan, EditError>` (line 92). `EditPlan { candidate, diff, reload, warnings }` holds the masked diff. `EditError` is `Display`.
  - `Set` creates missing parent tables (line 235). `Unset` removes a whole table. Keys use `explain`'s syntax, so `sandbox.profile.fit-job-a1.mixins` is a valid key: `-` is a bare-key character.
  - Chain edits by planning each one on the previous `candidate`.
  - Diff the original text against the final candidate yourself, with the same diff helper `plan_edit` uses. If that helper is private, keep the last plan's `diff` per edit and join them, and log which you used.
- **The profile type** (`src/config/sandbox.rs`) is `SandboxProfile`. `toml::from_str::<SandboxProfile>(&draft.profile_toml)` parses a draft profile, as `fit_grants.rs:26` does. For the per-key edits, read the profile as a `toml::Table` and render each value with `toml::Value`'s `Display`.
- **The sbx binding file** is `~/.config/sbx/credentials.yaml`, measured at the phase 01 review (`tests/fixtures/sbx/v0.56.0/README.md:109–135`). sbx writes it `0600` in a `0700` directory, with 4-space indents, and it holds no value:
  ```yaml
  bindings:
      m49probe:
          apiKey:
              domains:
                  - httpbin.org
  ```
  The binding is per service and lists the domains the key may be sent to. A hand-edited or malformed file was not measured.
- **Runbook frontmatter** is `---\n…\n---\n` at the top of `<runbooks>/<name>.md`. `profile:` is read by `parse_string_field(frontmatter, "profile")` (`src/runbook.rs:98`). `src/header.rs:319` `inject_yaml_session_origin` shows the frontmatter split this crate uses.
- **Layering:** `config` sits below the domain modules, so this module must not reference `crate::runbook`, `crate::scheduler` or `crate::daemon`. It takes texts and returns texts.

## Required behaviour

New module `src/config/fit_apply.rs`, with `pub mod fit_apply;` in `src/config/mod.rs`, in order. Everything is pure: it reads no file and no `HOME`, writes nothing and never panics. Its module comment names M49 09a.

1. **The kit's credentials.**
   - `#[derive(Debug, Clone, PartialEq, Eq)] pub struct CredentialGrant { pub service: String, pub domains: Vec<String> }`.
   - `pub fn kit_credentials(kit_yaml: &str) -> Result<Vec<CredentialGrant>, String>`:
     - one entry for each capability whose `type` ends in `credential@1`, in capability order;
     - its `domains` are `config.apiKey.inject[].domain`, in order, with duplicates dropped;
     - a kit that does not parse is `Err("kit.yaml: <e>")`;
     - a credential capability with no `service` string, or with no domain, is `Err`, and the sentence names the capability's index.
   - **Name rules.** A service is `[A-Za-z0-9_.-]+`. A domain is `[A-Za-z0-9.*-]+` and holds a `.`. Anything else is `Err` naming it. The YAML writer relies on these rules.

2. **The binding merge.**
   - `pub fn merge_bindings(existing: Option<&str>, grants: &[CredentialGrant]) -> Result<Option<String>, String>`.
   - `existing` is the file's text, or `None` when there is no file. A text that is empty or whitespace counts as no bindings.
   - Parse it with `serde_saphyr` into private structs with `#[serde(deny_unknown_fields)]`:
     - the file: `bindings: BTreeMap<String, Binding>`;
     - a `Binding`: `#[serde(rename = "apiKey")] api_key: ApiKeyBinding`;
     - an `ApiKeyBinding`: `domains: Vec<String>`.

     A file that does not parse into that shape is **refused, never rewritten**: `Err("~/.config/sbx/credentials.yaml holds what DaemonEye does not understand, so it was left alone: <e>")`.
   - Union each grant's domains into its service's list. Keep the existing order, and append new domains in grant order.
   - Return `Ok(None)` when nothing changes, else `Ok(Some(render_bindings(…)))`.
   - **`render_bindings`** is private. It writes `bindings:\n` and then, for each service in `BTreeMap` order:
     ```
         "<service>":
             apiKey:
                 domains:
                     - "<domain>"
     ```
     The indents are 4, 8, 12 and 16 spaces. Every service and domain is in JSON-style double quotes: YAML reads a double-quoted scalar the same way, and `*.example.com` must be quoted.
   - With no bindings at all, it writes `bindings: {}\n`.
   - A rendered text parses back through the same structs into the same map.

3. **The runbook's `profile:` key.**
   - `pub fn set_runbook_profile(runbook: &str, profile: &str) -> String`.
   - With frontmatter (`---\n` … `\n---\n`), it replaces the first frontmatter line that starts with `profile:` with `profile: <profile>`, or appends that line as the frontmatter's last line. The body is untouched, byte for byte.
   - With no frontmatter, it prepends `---\nprofile: <profile>\n---\n`.
   - Setting the same profile twice gives the same text.

4. **The profile edits.**
   - `pub fn profile_edits(config_text: &str, name: &str, profile_toml: &str) -> Result<Vec<Edit>, String>`.
   - When `config_text` already has a `sandbox.profile.<name>` table, the first edit is `Unset` of `sandbox.profile.<name>`. Find it with `toml_edit`; a config that does not parse is `Err`.
   - Then add one `Set { key: "sandbox.profile.<name>.<k>", value }` for each top-level key of `profile_toml`, read as a `toml::Table`, in the table's order. `value` is that value's TOML text.
   - A profile that does not parse is `Err("profile.toml: <e>")`.

5. **The plan.**
   - `pub struct ApplyInputs<'a> { pub draft: &'a FitDraft, pub config_path: &'a Path, pub config_text: &'a str, pub kits_dir: &'a Path, pub existing_kit: Option<&'a str>, pub credentials_text: Option<&'a str>, pub runbook_text: Option<&'a str> }`.
   - `pub struct ApplyPlan`, with `pub` fields:
     - `profile: String`, the draft name;
     - `kit_path: PathBuf`, which is `kits_dir/<name>/kit.yaml`;
     - `kit_text: String`;
     - `kit_replaces: bool`, true when `existing_kit` is `Some` and differs;
     - `config_candidate: String`;
     - `config_diff: String`;
     - `credentials: Option<String>`, the new binding text, or `None` when nothing changes;
     - `bindings: Vec<CredentialGrant>`;
     - `runbook_text: Option<String>`;
     - `lines: Vec<String>`.

     Its `Debug` prints the lengths of `config_candidate` and `credentials`, never their text, as `EditPlan`'s does.
   - `pub fn plan_apply(inputs: &ApplyInputs) -> Result<ApplyPlan, String>`, in this order:
     1. `kit_credentials`;
     2. `merge_bindings`;
     3. `profile_edits`, then plan them in turn with `plan_edit(config_path, …)`. Any `EditError` is `Err("config.toml: <e>")`;
     4. the runbook text, built only for a `Runbook` target. A runbook target with `runbook_text: None` is `Err("runbook <name> not found")`;
     5. the lines.
   - **The lines** are the panel's plain-language account, in this order:
     1. `"profile <name>: written to config.toml"`, with `" (replacing the one there)"` when step 3 unset one;
     2. `"kit <name>: written to <kit_path>"`, with `" (replacing the one there)"` when `kit_replaces`;
     3. a job: `"job <id>: runs in sandbox profile <name>"`. A runbook: `"runbook <name>: profile: <profile>"`;
     4. every `draft_grants(draft)` line, prefixed with `"grant: "`;
     5. for each binding: `"sbx credential binding: <service> may be sent to <d1>, <d2>"`, with `" (in ~/.config/sbx/credentials.yaml)"`;
     6. when `credentials` is `Some`: `"note: store each secret's value with `sbx secret set <service>`; DaemonEye never sees it"`, one line per service.

**Tests** (in the module's own `#[cfg(test)] mod tests`, from temp dirs only):
- `kit_credentials_reads_each_credential_capability`: two credential capabilities and one network policy. Two grants in order, and a duplicate domain dropped.
- `kit_credentials_refuses_a_bad_service_or_domain`: a service `a b`, a domain `x;y`, and a credential with no inject. Each is `Err`, and the text names the bad value or the index.
- `merge_bindings_adds_to_the_file_sbx_wrote`: the fixture text above with `m49probe`/`httpbin.org`, plus a grant `github` → `api.github.com`. The result keeps `m49probe` and adds `github`, and parses back. A second merge of the result with the same grant is `Ok(None)`.
- `merge_bindings_refuses_a_file_it_does_not_understand`: a file with an extra top-level key `version: 2`, and a file `bindings: [1, 2]`. Both are `Err` containing `left alone`.
- `merge_bindings_quotes_a_wildcard_domain`: a grant with `*.example.com`. The rendered text contains `- "*.example.com"`, and it parses back.
- `set_runbook_profile_replaces_appends_or_prepends`: the three shapes, the body byte for byte, and setting it twice.
- `profile_edits_unset_a_profile_already_there`: a config holding `[sandbox.profile.fit-job-a1]` with `kit = "old"`. The first edit is `Unset`. Planning all the edits gives a candidate that parses, with `sandbox.profile.fit-job-a1.mixins == ["fit-job-a1"]` and no `kit = "old"`.
- `plan_apply_for_a_job_names_every_write_and_grant`:
  - a draft for `job:a1` whose kit has one credential `github` → `api.github.com` and one network allow;
  - an empty config text, `credentials_text: None` and no existing kit.
  - Assert:
    - `kit_path` ends in `kits/fit-job-a1/kit.yaml`;
    - the candidate has the profile;
    - `credentials` is `Some`;
    - the lines contain, in order, the profile, kit and job lines, a `grant: ` line and the `sbx credential binding: github may be sent to api.github.com` line;
    - `format!("{plan:?}")` does not contain the candidate's text.
- `plan_apply_for_a_runbook_sets_its_profile`: a `runbook:disk-check` draft with no credential, and `runbook_text` with frontmatter. `runbook_text` holds `profile: fit-rb-disk-check`, `credentials` is `None`, and no `sbx credential binding` line appears.
- `plan_apply_refuses_a_runbook_it_cannot_read`: `runbook_text: None` for a runbook target gives `Err` containing `not found`.

**Gotchas.**
- **Caps.** `fit_apply.rs` is new. If production passes 800 lines or tests pass 2000, the phase is too big, so stop and log it. Never squeeze blank lines.
- **Layering.** No `crate::runbook`, `crate::scheduler`, `crate::daemon` or `crate::shell` reference. `tests/layering.rs` fails on one.
- **No secret value** appears anywhere. A kit holds none, and the binding file holds none.
- **No `#[allow]`.** Every item is `pub` in a `pub mod`, so there is no dead-code lint.
- **The `clippy --fix` hook** deletes imports only tests use, so put test-only imports inside the test module. Do not use `sed -i`.

## Acceptance criteria

Today criterion 1 prints ten `missing:` lines and criterion 2 prints `0`.

1. **The tests exist.** `cargo test` passes, and this loop prints nothing:
   `for t in kit_credentials_reads_each_credential_capability kit_credentials_refuses_a_bad_service_or_domain merge_bindings_adds_to_the_file_sbx_wrote merge_bindings_refuses_a_file_it_does_not_understand merge_bindings_quotes_a_wildcard_domain set_runbook_profile_replaces_appends_or_prepends profile_edits_unset_a_profile_already_there plan_apply_for_a_job_names_every_write_and_grant plan_apply_for_a_runbook_sets_its_profile plan_apply_refuses_a_runbook_it_cannot_read; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
2. **The module.** `grep -c '^pub mod fit_apply;' src/config/mod.rs` prints `1`.
3. **Mutation checks, run once each.** Paste the `test result:` lines. Restore each file with `git checkout -- src/config/fit_apply.rs`, never from a backup copy, so commit your work first.
   - Drop `deny_unknown_fields` from the file struct. `merge_bindings_refuses_a_file_it_does_not_understand` fails.
   - Render domains unquoted. `merge_bindings_quotes_a_wildcard_domain` fails.
   - Skip the `Unset` in `profile_edits`. `profile_edits_unset_a_profile_already_there` fails.
4. **Preservation.** `git diff --stat 7fe1c724 -- src/ ':!src/config/fit_apply.rs' ':!src/config/mod.rs'` prints nothing. `cargo test --test hygiene --test layering --test doc_truth` passes.
5. **No silencer.** `git diff 7fe1c724 -- src/ | grep -c '^+.*#\[allow'` prints `0`.
6. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criterion 3, and the green lines for criteria 1 and 4. Use no `...` elisions and add no lines of your own.

## Scope

In scope:
- `src/config/fit_apply.rs` and its `mod` line.

Out of scope:
- the tool, the panel, any write, `HOME` and the docs. Those are phase 09b.

## Instructions

Read the scoping hints above first, and widen your reading only if a hint proves wrong; log why in the Update Log. The closed file list is:
- `src/config/fit_apply.rs` (new);
- `src/config/mod.rs`;
- this doc and the milestone README's row.

**Edit order.** Make your first edit by turn 10.
1. Create the module with `CredentialGrant`, `kit_credentials` and its two tests. Add the `mod` line, then run `cargo test --lib fit_apply`.
2. Add `merge_bindings`, `render_bindings` and their three tests.
3. Add `set_runbook_profile` and its test.
4. Add `profile_edits` and its test.
5. Add `ApplyInputs`, `ApplyPlan`, `plan_apply` and their three tests.
6. Run the four gates, then criterion 3.

You have up to 1200 turns, so use them efficiently.

## Spec

1. **Break down** — record a short task list in the Update Log.
2. **Implement** — Required behaviours 1–5, in the edit order above.
3. **Definition of done** — the four gates pass, and acceptance criteria 1–5 hold.
4. **Evidence** — criterion 6: paste the outputs into the Update Log, then set Status to `review` here and in the milestone README.

## Update Log

### Update — 2026-12-14 17:58 (started)

Work on phase 09a has begun. Task breakdown:

1. Create `src/config/fit_apply.rs` with `CredentialGrant`, `kit_credentials` and its two tests; add the `mod` line; `cargo test --lib fit_apply`.
2. Add `merge_bindings`, `render_bindings` and their three tests.
3. Add `set_runbook_profile` and its test.
4. Add `profile_edits` and its test.
5. Add `ApplyInputs`, `ApplyPlan`, `plan_apply` and their three tests.
6. Run the four gates and the mutation checks (criterion 3), then commit.

### Update — 2026-12-14 (end-to-end verification)

All evidence below is pasted verbatim from this session's command runs.

**Criterion 1** — the tests-exist loop prints nothing, and `cargo test` passes:

```
$ for t in kit_credentials_reads_each_credential_capability kit_credentials_refuses_a_bad_service_or_domain merge_bindings_adds_to_the_file_sbx_wrote merge_bindings_refuses_a_file_it_does_not_understand merge_bindings_quotes_a_wildcard_domain set_runbook_profile_replaces_appends_or_prepends profile_edits_unset_a_profile_already_there plan_apply_for_a_job_names_every_write_and_grant plan_apply_for_a_runbook_sets_its_profile plan_apply_refuses_a_runbook_it_cannot_read; do grep -rqE "fn $t\b" src/ || echo "missing: $t"; done
(no output)
```

```
test result: ok. 10 passed; 0 failed; 0 ignored; 0 measured; 4452 filtered out; finished in 0.01s
```

(full `cargo test`: `test result: ok. 4452 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.52s`, plus every integration target green.)

**Criterion 2**:

```
$ grep -c '^pub mod fit_apply;' src/config/mod.rs
1
```

**Criterion 3** — mutation checks, run once each, then restored by patching the
exact lines back (the checkout tool refused `git checkout --` on a session-touched
file, so each restore was the inverse `patch`, verified with `git diff --stat`):

- Drop `deny_unknown_fields` from the file struct (changed to `#[serde()]`):
  ```
  test config::fit_apply::tests::merge_bindings_refuses_a_file_it_does_not_understand ... FAILED
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4461 filtered out; finished in 0.00s
  ```
- Render domains unquoted:
  ```
  test config::fit_apply::tests::merge_bindings_quotes_a_wildcard_domain ... FAILED
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4461 filtered out; finished in 0.00s
  ```
- Skip the `Unset` in `profile_edits` (the `edits.push(Edit::Unset { … })` block
  replaced with a comment):
  ```
  test config::fit_apply::tests::profile_edits_unset_a_profile_already_there ... FAILED
  thread '…' panicked at src/config/fit_apply.rs:616:9:
  assertion `left == right` failed
  test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4461 filtered out; finished in 0.00s
  ```
  The failing assertion is the test's first one: the edit list no longer starts
  with `Unset`. (An earlier form of the test asserted only the final planned
  candidate, which the mutation's surviving `Set` of `mixins` reproduces by
  replacing the whole table; the first-edit assertion is what pins the mutation.)
- After each mutation the exact original lines were patched back; `git diff --stat`
  confirmed only this phase doc differed before the gates were re-run.

**Criterion 4**:

```
$ git diff --stat 7fe1c724 -- src/ ':!src/config/fit_apply.rs' ':!src/config/mod.rs'
(no output)
$ cargo test --test hygiene --test layering --test doc_truth
test result: ok. 14 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.05s
test result: ok. 16 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.35s
test result: ok. 13 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.28s
```

**Criterion 5**:

```
$ git diff 7fe1c724 -- src/ | grep -c '^+.*#\[allow'
0
```

**Gates** (all green): `cargo fmt --all`, `cargo build` (no warnings),
`cargo clippy --all-targets --all-features -- -D warnings`,
`cargo test` (4452 lib tests + all integration targets, 0 failed).
