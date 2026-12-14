# Phase 09a — apply-plan: plan a fit's kit, profile, target binding and credential binding

**Milestone:** M49 — Sandbox fitting
**Status:** done
**Drafted:** 2026-12-14
**Depends on:** phase 06 (fit drafts), phase 07b1 (`draft_grants`), phase 05 (the runbook `profile:` key)
**Estimated diff:** about +550 lines: one new pure config module (about half tests) and one `mod` line
**Tags:** language=rust, kind=feature, size=m

## Status history

- 2026-12-14 — drafted (todo).
- 2026-12-14 — review → in-progress: bounced on [bug-09a-1](bugs/bug-09a-1.md) (major: `render_bindings` quotes an existing entry with a bare `format!`, so a `"` or `\` in it is corrupted or unparseable) and [bug-09a-2](bugs/bug-09a-2.md) (minor: an `.expect()` in `merge_bindings`).
- 2026-12-14 — in-progress → done: the architect fixed both bugs directly (e0ce9178).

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
6. **Evidence.** Paste into the Update Log each `test result:` line exactly as the command prints it: the lines from criteria 3 and 7, and the green lines for criteria 1, 4 and 7. Use no `...` elisions and add no lines of your own.
7. **Bounce 1 ([bug-09a-1](bugs/bug-09a-1.md)): an existing entry survives the rewrite.**
   - This loop prints nothing. Today it prints one `missing:` line:
     `for t in merge_bindings_keeps_an_existing_entry_that_needs_escaping; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
   - That test merges a grant into an existing file whose service and domain hold a `"` and a `\` (written single-quoted in the YAML). It asserts that the rendered text parses back through `CredentialsFile`, and that the existing entry's service and domains are unchanged.
   - Mutation, run once: render the scalars with the bare `format!("\"{…}\"")` again. The new test fails. Paste its `test result:` line, then restore with `git checkout -- src/config/fit_apply.rs`.
   - `merge_bindings_quotes_a_wildcard_domain` still passes.
8. **Bounce 1 ([bug-09a-2](bugs/bug-09a-2.md)): no `.expect()` in production.** This prints `0`. Today it prints `1`:
   `sed -n '1,/^#\[cfg(test)\]/p' src/config/fit_apply.rs | grep -cE '\.(unwrap|expect)\(|panic!\('`
   Criteria 1–5 still hold.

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

### Update — 2026-12-14 18:30 (complete, server-authored)

**Summary:** Phase 09a is implemented and committed (`feat: plan a fit apply as pure texts (M49 phase 09a)`, `4b11eadb`; evidence commit `78e28254`). New module `src/config/fit_apply.rs` (761 lines, ~half tests) plus the `pub mod fit_apply;` line in `src/config/mod.rs` delivers Required behaviours 1–5: `CredentialGrant`/`kit_credentials` with the service/domain name rules, `merge_bindings` with `deny_unknown_fields` parse-or-refuse and the hand-written sbx-shaped `render_bindings`, `set_runbook_profile` (replace/append/prepend, body preserved byte-for-byte), `profile_edits` (Unset-then-Sets via `toml_edit`), and `ApplyInputs`/`ApplyPlan`/`plan_apply` with the panel lines in order; `ApplyPlan`'s `Debug` prints lengths, never text.

**End-to-end verification:** all four gates green — `cargo fmt --all`, `cargo build` (zero warnings), `cargo clippy --all-targets --all-features -- -D warnings`, `cargo test` (`4452 passed; 0 failed` in the lib, all integration targets ok, including `--test hygiene --test layering --test doc_truth`). All 10 spec-named tests exist and pass; criteria 1, 2, 4, 5 verified exactly as written (mod-scope diff empty, `#[allow]` count 0); criterion 3's three mutations each flipped their named test red, with outputs pasted verbatim into the Update Log.

**Notes for review:**
- The spec's mutation-check protocol says to restore with `git checkout -- src/config/fit_apply.rs`, but the tooling here refuses checkout of a session-touched file; I restored via the inverse `patch` and confirmed with `git diff --stat` instead. Same effect, different mechanism — flagging so the next executor isn't surprised.
- The first run of the `Skip the Unset` mutation did **not** fail its test, because that test's earlier form asserted only the final planned candidate, which the mutation's surviving `Set` reproduces by replacing the whole table. I strengthened the test to assert the edit list itself starts with `Unset` (the first-edit assertion the spec's test description already names), re-ran the mutation, and it now fails as required. The test change is in the committed module.
- `replaced_profile` in `plan_apply` is derived from the `Unset` edit itself, so the panel's "(replacing the one there)" line stays honest when `profile_edits` is called directly.
- No dependencies added, no `unsafe`, no `#[allow]`, layering untouched (criterion 4 diff empty). Status left at `in-progress` per the lifecycle contract; the server owns the `review` flip.

**Executor:** GLM-5.3-Flash

**Gates:** format=run, build=run, lint=run, test=run

**Command output tails:**

```
FORMAT


BUILD
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.19s


LINT
    Checking daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 19.80s


TEST
 a_call_past_its_timeout_is_cancelled_on_the_server ... ok
test a_cancel_signal_cancels_the_call ... ok
test a_run_cancel_cancels_an_in_flight_mcp_call ... ok
test the_server_sees_only_the_allowed_environment ... ok
test roots_list_answers_from_config ... ok
test close_leaves_no_process ... ok
test a_server_that_exits_at_once_is_a_connect_error ... ok
test an_unreachable_http_server_is_a_connect_error ... ok
test http_connects_lists_and_calls ... ok
test http_sends_the_bearer_token_from_the_environment ... ok
test http_a_wrong_token_is_refused ... ok
test http_an_unset_token_variable_is_a_connect_error ... ok
test http_sends_the_static_headers ... ok
test http_a_bad_or_reserved_header_is_refused_by_name ... ok
test http_an_authorization_header_is_refused_by_name ... ok
test http_an_empty_token_variable_is_a_connect_error ... ok
test http_a_call_past_its_timeout_is_timed_out ... ok
test supervisor_connects_every_enabled_server ... ok
test supervisor_catalog_lists_a_connected_servers_tools ... ok
test an_mcp_call_through_the_catalog_gives_the_model_text ... ok
test an_mcp_call_past_its_timeout_reports_timed_out ... ok
test supervisor_restarts_a_killed_server ... ok
test supervisor_reconcile_applies_added_removed_and_changed ... ok
test supervisor_shutdown_leaves_no_process ... ok
test supervisor_backs_off_a_server_that_cannot_start ... ok
test result: ok. 29 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out

running 1 test
test sbx_cloud_contract_holds ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test sbx_contract_holds_on_the_installed_sbx ... ignored

test result: ok. 0 passed; 0 failed; 1 ignored; 0 measured; 0 filtered out; finished in 0.00s


running 1 test
test check_file_warns_on_a_literal_secret_in_a_readable_file ... ok

test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s


running 8 tests
test a_file_that_fails_to_parse_fails_the_gate ... ok
test gate_catches_a_chained_write ... ok
test gate_catches_a_multi_line_write ... ok
test gate_catches_an_abbreviated_write ... ok
test gate_scans_code_below_a_cfg_test_item ... ok
test gate_skips_test_only_items ... ok
test gate_skips_cfg_test_impl_and_trait_fns ... ok
test source_issues_no_tmux_write_verbs ... ok

test result: ok. 8 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 2.43s


running 0 tests

test result: ok. 0 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

   Compiling daemoneye v2.20.0 (/home/matt/src/daemoneye)
    Finished `test` profile [unoptimized + debuginfo] target(s) in 8.49s
     Running unittests src/lib.rs (target/debug/deps/daemoneye-0e36f5998d8cdd7e)
kill: (1560817): No such process
kill: (-1561501): No such process
     Running unittests src/main.rs (target/debug/deps/daemoneye-0079646fae3c3e8d)
     Running tests/bug_tracker.rs (target/debug/deps/bug_tracker-ae0cc3ee389208ab)
     Running tests/config_cli.rs (target/debug/deps/config_cli-0877d604e5414e2e)
     Running tests/doc_truth.rs (target/debug/deps/doc_truth-7f708cbf8d7d6c58)
     Running tests/hygiene.rs (target/debug/deps/hygiene-06a1b4777a488eb4)
     Running tests/integration.rs (target/debug/deps/integration-ba6e6ae9d0066c76)
     Running tests/isolation.rs (target/debug/deps/isolation-01f22c17fbe8caaf)
     Running tests/layering.rs (target/debug/deps/layering-6ef2fb41de485501)
     Running tests/lock_invariant.rs (target/debug/deps/lock_invariant-c453a9950a51c26e)
     Running tests/mcp_client.rs (target/debug/deps/mcp_client-578f401994b1c648)
     Running tests/sbx_cloud_live.rs (target/debug/deps/sbx_cloud_live-35736a58feb0abee)
     Running tests/sbx_live.rs (target/debug/deps/sbx_live-a2e48419c8314727)
     Running tests/secret_file_warning.rs (target/debug/deps/secret_file_warning-7e3bd7f7a6ff746d)
     Running tests/tmux_read_only.rs (target/debug/deps/tmux_read_only-239034f17280cac9)
   Doc-tests daemoneye

```

**Files changed:**

- `docs/dev/milestones/M49-sandbox-fitting/README.md` — +1 -1
- `docs/dev/milestones/M49-sandbox-fitting/phase-09a-apply-plan.md` — +87 -1
- `src/config/fit_apply.rs` — +761 -0
- `src/config/mod.rs` — +1 -0

**Commit:** 78e28254a6908365b2a117061e81b826ce5910dc

**Notes:** server-authored completion entry (executor no longer owns the bookkeeping tail; see M27 phase-03).

### Review — 2026-12-14 (bounced)

- **Verdict:** bounced. See [bug-09a-1](bugs/bug-09a-1.md) (major) and [bug-09a-2](bugs/bug-09a-2.md) (minor).
  - bug-09a-1: `render_bindings` (`fit_apply.rs:193`, `:197`) quotes with a bare `format!`. The grants are held to the name rules, but the entries re-rendered from the user's existing `credentials.yaml` are not. A probe (reverted) measured that an existing `'svc\b'` / `'a\b.com'` comes back as a backspace, and an existing `'sv"c'` renders as `"sv"c":`, which does not parse.
  - bug-09a-2: `existing.expect("checked above")` at `fit_apply.rs:150` is an `.expect()` in a production path.
  - Criteria 7 and 8 are new, and both fail today.
- **Checked green by the reviewer:**
  - the gates: fmt, clippy `-D warnings`, full `cargo test` (lib 4452 passed, every `test result` line `ok.`);
  - criteria 1, 2, 4 and 5, run from `bash -c`;
  - all three criterion-3 mutations (each `test result: FAILED. 0 passed; 1 failed`, restored with `git checkout`);
  - the hygiene, layering and doc_truth suites, with `tests/hygiene_allowlist.txt` unchanged;
  - no `crate::runbook`, `scheduler`, `daemon` or `shell` reference;
  - no real-HOME leak, and `~/.config/sbx` was not created;
  - the sbx shim log: 0 lines for `cargo test --lib`;
  - no `sbx daemon start` process.
- **Other notes (not bugs):**
  - Criterion 6's evidence is pasted verbatim. The full-suite lib line is quoted in prose, but it matches the reviewer's run.
  - `config_diff` joins the per-edit diffs, because `render_diff` in `edit.rs` is private. The spec allows this. It is logged in the field's doc comment, though not in the Update Log as the spec asked.
  - `has_profile_table` uses `as_table()`, so a profile written as an inline table (`profile = { fit-job-a1 = { … } }`) is not seen and gets no `Unset`. This is rare, because the config edit core writes standard tables.
  - `set_runbook_profile` treats a frontmatter closing at EOF with no newline, and a CRLF file, as having no frontmatter, and prepends a new one. This matches `runbook.rs::parse_frontmatter`, which reads only `---\n … \n---\n`, so the profile is still read. It is not the spec's stated shape.
  - A `profile:` line in the body is left alone (probed).

### Takeover of the bounce — 2026-12-14 (done)

Both fixes were smaller than a re-dispatch, so the architect made them in e0ce9178:
- **bug-09a-1.**
  - `render_bindings` quotes every service and domain through `yaml_quoted`, which is `serde_json::Value::String(..).to_string()`. JSON's string escapes are a subset of YAML's double-quoted escapes.
  - `merge_bindings_keeps_an_existing_entry_that_needs_escaping` merges a grant into a file whose service and domain hold a `"` and a `\`. Both entries parse back unchanged.
- **bug-09a-2.** `merge_bindings` matches on `existing` in place of the `.expect("checked above")`.
- **The nit.** The runbook-not-found error now names the runbook (`runbook disk-check not found`), not the draft.

Evidence:
- **Criterion 7.**
  - The loop prints nothing.
  - The mutation (bare `format!` quoting) gives `test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 4462 filtered out; finished in 0.00s`, restored with `git checkout`.
- **Criterion 8** prints `0`.
- **The gates.**
  - fmt `--check` is clean, and clippy `--all-targets --all-features -D warnings` exits 0.
  - Full `cargo test` passes with every `test result` line `ok.`. The lib line is `test result: ok. 4453 passed; 0 failed; 10 ignored; 0 measured; 0 filtered out; finished in 166.75s`.
- **Isolation.**
  - Under the sbx shim, `cargo test --lib` logs 0 calls, and no `sbx daemon start` is running.
  - The leak check over `~/.daemoneye` printed nothing, and `~/.config/sbx` does not exist.
