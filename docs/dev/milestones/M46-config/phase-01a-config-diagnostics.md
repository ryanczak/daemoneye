# Phase 01a — config-diagnostics: one report of every config problem

**Milestone:** M46 — Configuration management
**Status:** todo
**Drafted:** 2026-12-04
**Depends on:** none
**Estimated diff:** about +450 / −120 lines
**Tags:** language=rust, kind=refactor, size=m

## Goal

Today a config problem is reported in one of three ways, depending on
which validator finds it:
- a `log::warn!` line;
- a `Vec<String>`;
- the first error from `parse_config_text`.

After this phase, every config-only check feeds **one report**: a list
of `Diagnostic`s. Each one names its key path, its line and column in
the file, and its severity.
- `parse_config_text` and `Config::load` are built on the report, and
  **log nothing**.
- Daemon startup logs the report's warnings once.

Every severity stays as it is today: what refuses a load still refuses,
and what warns still warns. Phase 01b moves reload, doctor and
`edit_file` onto the report, and phase 02 adds strictness.

Design: `docs/design/m46-config.md` § 3.2.

## Required behaviour

1. **`src/config/diagnostic.rs`** (a new child module of `src/config/`,
   re-exported from it) holds the following.
   - `Severity`: `Error` or `Warning`.
   - `KeyPath`: a list of segments. A segment is a key or an array index.
     Its `Display` is TOML-style:
     - a key made only of `A–Z a–z 0–9 _ -` is printed bare; any other
       key is printed in double quotes, escaped as TOML escapes it;
     - an index is printed as `[n]`, 0-based;
     - examples: `models.default`, `hosts."web.01".ssh`,
       `notifications.route[2].sink`.
     - An empty path prints nothing.
   - `Diagnostic`. It holds:
     - a severity;
     - a path;
     - the file;
     - an optional 1-based line and column (the column counts
       characters, not bytes);
     - a message;
     - an optional hint.

     Its `Display` is one line,
     `<file>:<line>:<col>: <severity>: <path>: <message>`. When there is
     no location, the line and column are left out; when the path is
     empty, the path and its `: ` are left out. A hint goes on a second
     line, `  hint: <hint>`. The severity prints as `error` or
     `warning`.
   - `locate(text, &KeyPath) -> Option<(line, col)>`. It finds the key in
     the source using `toml::de::DeTable::parse` (see "toml 1.2 API"
     below), and returns the start of the deepest segment of the path
     that exists. It returns `None` when the first segment is absent or
     the text does not parse.
2. **`check_config_text(path, text) -> ConfigCheck`** (in
   `src/config/load.rs`). `ConfigCheck` holds `diagnostics:
   Vec<Diagnostic>` and `config: Option<Config>`. The config is `Some`
   exactly when no diagnostic is an `Error`. **It collects every
   diagnostic, not only the first.** The sources, and their severities
   (which are today's):
   - **Error:**
     - a TOML or deserialize error, with its location from
       `toml::de::Error::span()` and an empty path;
     - each removed key (the 2.10.0 and 2.17.0 lists in today's
       `parse_config_text`), **one diagnostic per key**, with its path,
       for example `webhook.severity_threshold`, `sandbox.limits.pids` or
       `sandbox.ghost_defaults`;
     - an empty `[models]` (path `models`);
     - each `validate_routes` failure (path `notifications.route[i]`).
   - **Warning:**
     - `validate_pricing` (`models.<name>`);
     - `validate_compaction` and `validate_budget`. These **still
       correct the value** as today, and also report it;
     - `validate_hosts` (`hosts.<name>…`);
     - `validate_mcp` (`mcp.servers.<name>…`);
     - `SandboxConfig::warnings` (`sandbox.…`);
     - the `[limits] per_tool` check (`limits.per_tool.<tool>`);
     - the `[execution] backend` check (`execution.backend`);
     - `ChatConfig::warnings` (`chat.glyphs`);
     - `tmux_session_warning` (`daemon.tmux_session`).

   Every diagnostic with a non-empty path gets its location from
   `locate`.

   When the removed-key check finds anything, deserialization still
   runs, so any other errors are reported too.

   A message **keeps today's wording**. The tests that assert on it stay
   as they are; the path is added beside the message. Phase 02 rewrites
   the messages.
3. **The warning sources keep their pure forms.**
   - Pure functions that return text today (`validate_hosts`,
     `validate_mcp`, `SandboxConfig::warnings`, `ChatConfig::warnings`,
     `tmux_session_warning`) keep their signatures. Each one's text is
     derived from a new diagnostic-returning form, so their existing
     tests keep passing untouched.
   - The log-only methods (`LimitsConfig::validate`,
     `ExecutionConfig::validate`, `ChatConfig::validate`,
     `DaemonConfig::validate`, `SandboxConfig::validate`) and the
     `log::warn!` in `validate_pricing`, `validate_compaction` and
     `validate_budget` are replaced by diagnostic forms. **Nothing in
     `src/config/` logs a config problem any more.** `seeds.rs` keeps
     its chmod warning.
4. **The load path.**
   - `parse_config_text` keeps its signature and is built on
     `check_config_text`.
     - Its `Err` text names the path and every `Error` diagnostic, one
       per line.
     - It stays the typed `RemovedKeysError` whenever any removed key is
       present. `src/daemon/startup.rs` downcasts to it, and the existing
       `RemovedKeysError` tests in `src/config/tests.rs` must pass
       unchanged.
   - `Config::check_file() -> ConfigCheck` reads
     `etc_dir()/config.toml`. A missing file is `Config::default()` with
     no diagnostics.
   - `Config::load()` keeps its signature and is built on `check_file`.
5. **Startup** (`src/daemon/startup.rs`):
   - loads through `Config::check_file`, logging each `Warning`
     diagnostic once at warn level, in its `Display` form;
   - removes `validate_and_init_config`'s calls to the five removed
     `validate()` methods, and `warn_host_problems`'s calls to
     `validate_hosts` and `validate_mcp`. Those warnings now come from
     the report.

   `self_host_problems` and `retention_warnings` need the environment,
   so they stay where they are. A start that refuses still refuses with
   the same text, including the removed-keys downcast.

### toml 1.2 API (from the `toml` 1.2.3 source; no new dependency)

```rust
// toml::de
pub type DeTable<'i> = toml::map::Map<Spanned<DeString<'i>>, Spanned<DeValue<'i>>>;
pub type DeString<'i> = std::borrow::Cow<'i, str>;
impl<'i> DeTable<'i> {
    pub fn parse(input: &'i str) -> Result<Spanned<Self>, toml::de::Error>;
}
pub enum DeValue<'i> { String(..), Integer(..), Float(..), Boolean(bool),
                       Datetime(..), Array(DeArray<'i>), Table(DeTable<'i>) }
// DeArray<'i>: Deref<Target = [Spanned<DeValue<'i>>]>
// toml::map::Map::get<Q>(&self, key: &Q) where K: Borrow<Q> —
//   Spanned<Cow<str>> implements Borrow<str>, so `table.get("hosts")` works.
// serde_spanned::Spanned<T> (re-exported as toml::Spanned):
//   span() -> Range<usize> (byte offsets), get_ref() -> &T, into_inner() -> T
// toml::de::Error: span() -> Option<Range<usize>>, message() -> &str
```

`[[notifications.route]]` comes back as a `DeValue::Array` of tables.
`[hosts."web.01"]` comes back as the key `web.01` under `hosts`. Spans
are byte offsets, so convert them to a 1-based line and a character
column.

## Tests (names; you write the bodies)

Put the new tests in `src/config/diagnostic.rs`'s and
`src/config/load.rs`'s own `#[cfg(test)]` modules. Gotcha:
`src/config/tests.rs` is near the 2000-line test cap in
`tests/hygiene.rs`, and the allowlist may never grow. Any test that
reads `etc_dir()` holds the crate's HOME test guard; never touch the
real `~/.daemoneye`.

- `key_path_renders_toml_style`: a bare path, the quoted `web.01`, an
  index, and a key that needs an escape.
- `diagnostic_display_names_file_line_and_path`: with and without a
  location, with an empty path, and with a hint.
- `locate_finds_the_key_line`:
  - a nested table key, a dotted key, an inline-table key and an
    `[[array]]` index;
  - **negative:** with both `[hosts.web]` and `[hosts."web.01"]` in the
    text, `hosts."web.01".ssh` resolves to the line under the second;
  - an absent path gives `None`.
- `check_collects_every_problem`: one text holding an unknown-pricing
  model, a dangling `script_profile` and a bad route gives all three
  (two warnings and one error), and `config` is `None`.
- `check_parse_error_has_a_location`: a syntax error on line 3 is one
  `Error` at line 3.
- `check_keeps_todays_severities`: one text per source. Each warning
  source gives a `Warning` and `Some` config; each refusal source gives
  an `Error` and `None`.
- `check_still_corrects_budget_and_compaction`: the corrected values
  are in the config, and each correction is a `Warning`.
- `removed_keys_are_one_diagnostic_each_with_a_path`: two removed keys
  give two `Error`s with their paths, and `parse_config_text` is still
  a `RemovedKeysError`.
- `check_file_without_a_file_is_clean`.

## Acceptance

- The four gates pass:
  - `cargo fmt --all -- --check`
  - `cargo build`
  - `cargo clippy --all-targets --all-features -- -D warnings`
  - `cargo test`

  Paste their `test result:` lines into an `(evidence)` entry. Never
  paste per-test `… ok` lines.
- `grep -n "log::warn" src/config/load.rs src/config/shells.rs src/config/types.rs src/config/sandbox.rs`
  prints nothing. Run it once.
- `grep -nE "\.validate\(\)|validate_hosts|validate_mcp" src/daemon/startup.rs`
  prints nothing. Run it once.
- `git diff --stat -- tests/hygiene_allowlist.txt tests/layering_allowlist.txt`
  prints nothing.
- **Closed file list:**
  - `src/config/diagnostic.rs` (new);
  - `src/config/mod.rs`, `load.rs`, `types.rs`, `sandbox.rs`,
    `shells.rs`, `models.rs` and `mcp.rs`;
  - `src/daemon/startup.rs`;
  - this doc.

  If the compiler names another file, edit it and say why in the
  Update Log.
- **Budget:** 1200 turns (`max_turns`); use them efficiently.
  - First edit by turn 5: create `src/config/diagnostic.rs` with
    `Severity`, `KeyPath` and `Diagnostic`.
  - Edit order: `diagnostic.rs` (with `locate`), then
    `check_config_text`, then the warning sources one file at a time
    (`cargo build` after each), then `startup.rs`.
  - Then an edit at least every 8 turns.
  - Never use `sed -i`; use the edit tools.
  - The post-write lint hook strips imports that only tests use, so
    gate test-only imports with `#[cfg(test)]`.

## Spec

1. **Break down.** Write a numbered task list into one Update Log entry.
2. **Implement.** Required behaviour 1–5 and the tests, in that order.
   Done when `cargo build` and `cargo test --lib config` pass.
3. **Meet the acceptance criteria.** Run each command **once**, on the
   final tree.
4. **Capture the evidence.** Done when the `(evidence)` entry is
   written.

## Authorizations

- Removing the log-only `validate()` methods listed above, and changing
  `src/daemon/startup.rs` to log from the report. The PE approved the
  M46 design on 2026-12-04.

## Out of scope

- Reload, `doctor`, `edit_file` and the `Reloaded` IPC reply (phase
  01b).
- `deny_unknown_fields`, did-you-mean, and rewording messages
  (phase 02).
- Any change to a severity, or to what loads.
- `self_host_problems` and `retention_warnings`.
- New dependencies.

## Update Log

<!-- entries appended below this line -->
