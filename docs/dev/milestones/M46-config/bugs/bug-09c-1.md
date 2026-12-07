# Bug 1 on phase-09c: a list inside an inline table lost its unset and never got the append; three messages still say to edit config.toml

**Severity:** major
**Status:** fixed
**Filed:** 2026-12-07

## What's wrong

### 1. Unsetting one element of a list inside an inline table now fails (major, regression)

The sandbox profile's host lists only ever live inside an inline table:
`network = { proxy = { allow = [...] } }` (`src/config/sandbox.rs:48`).
`unset_into_inline` (`src/config/edit.rs:615-619`) now refuses to remove an
element that is not itself an inline table:

```rust
let element = inline_element_of(table, name, index, key_display)?;
if element.as_inline_table_mut().is_none() {
    return Err(not_set_error(key_display));
}
return array_remove_at(table, name, index, key_display);
```

At 753cb7d6 the same branch removed any element (`array.remove(index)`), so
this is a regression the phase introduced. Behaviour 5 says "Unset is
unchanged". Reproduced at review with the built binary against a throwaway
HOME, after `setup` and appending
`[sandbox.profile.web]` / `network = { proxy = { allow = ["a.example", "b.example"] } }`
(`config check`: 0 errors):

```
$ daemoneye config unset 'sandbox.profile.web.network.proxy.allow[0]'
`sandbox.profile.web.network.proxy.allow[0]` is not set in config.toml
unset=1
```

### 2. Appending to that same list is refused (major)

Required behaviour 2 names a plain list such as the proxy allow list:
"`N` == the length appends the value". The append was added only to
`set_value`'s standard-table branch (`edit.rs:258-263`, through
`indexed_inline_element`). `set_into_inline`'s indexed leaf
(`edit.rs:465-472`) still does `array.get_mut(index)` and refuses an index
equal to the length. Every proxy allow or deny list is reached through that
function:

```
$ daemoneye config set 'sandbox.profile.web.network.proxy.allow[2]' '"c.example"'
`sandbox.profile.web.network.proxy.allow[2][2]` is past the end — the array holds 2
append=1
```

(The doubled `[2][2]` comes from `index_error` appending the index to a
`key_display` that already ends with it. It was there before this phase, but it
is in the path being fixed.)

### 3. The phase's goal is not met: three messages still tell the user to edit config.toml (major)

The Goal says: "No message DaemonEye prints tells the user to edit
`config.toml` by hand." Behaviour 6 says the same. Criterion 3's grep listed
only four strings, which the draft missed. These remain:

- `src/cli/commands/setup.rs:11`: `setup` prints the config path with
  `← edit this to configure the daemon`. This is the first thing a new user
  reads, and it is in a file this phase edited.
- `src/cli/commands/slash.rs:428`: "no remote hosts configured — add
  [hosts.<name>] with ssh = \"user@host\" to config.toml".
- `src/shell/session.rs:475`: "no hosts are configured — add a
  [hosts.<name>] section with an ssh = \"user@hostname\" entry to
  config.toml". The AI reads this one in a tool result, and it cannot edit
  that file (`edit_file` is blocked from `~/.daemoneye/`).

### 4. An array-of-tables element converted from an inline table leaves trailing whitespace (minor)

`inline_table_as_table` (`edit.rs:371-379`) copies each inline value with its
decor. The last key's decor holds the space before `}`, so the new table's
last line ends in a space. This was seen at review in the throwaway HOME's
config after `config set 'notifications.route[1]' '{ sink = "chat_notice", min_severity = "warning" }'`
(`cat -A`):

```
[[notifications.route]]$
sink = "chat_notice"$
min_severity = "warning" $
```

The `config set` diff shows the same: `+min_severity = "warning" `.

### 5. Files outside the closed list were changed with no logged reason (minor)

The Update Log logs the `secret_mask.rs` move and a hygiene trim of
`doctor.rs`. It gives no reason for the following:
- the message rewrites in `src/cli/doctor.rs` (api-key and mcp fixes),
  `src/cli/local_cmds.rs`, `src/daemon/startup_tasks.rs` and
  `src/daemon/webhook/server.rs`;
- `src/config/show.rs` (`render_name` made `pub(crate)`, and the copy in
  `edit.rs` deleted);
- `src/config/mod.rs`.

The changes themselves are in the phase's spirit and are fine. The Scope
section requires the reasons.

## What should happen

- Behaviour 2 holds wherever the list sits, including inside an inline
  table: `N` < length replaces the element, `N` == length appends, and
  `N` > length is refused, naming the length once (`…allow[3]`, not
  `…allow[3][3]`).
- Behaviour 5: `unset KEY[i]` removes element `i` of any list, whatever the
  element's type, as it did before the phase.
- The Goal: no message DaemonEye prints (CLI output, a slash command, a tool
  result the AI reads) tells anyone to edit `config.toml` by hand. Each one
  says to ask DaemonEye in `daemoneye chat`, run `daemoneye config set`, or
  (for a tool result) call `set_config`. It names the real key, such as
  `hosts.<name>.ssh`. The setup layout may still print the file's path.
- A table converted from an inline table has no line ending in whitespace.

## Root cause

- 1, 2: the phase gave only `set_value`'s top-level indexed branch the new
  length logic. The inline-table walkers (`set_into_inline`,
  `unset_into_inline`) were refactored but not given the same behaviour, and
  the unset refactor added a type check the old code did not have.
- 3: the draft's Current state listed four messages, and criterion 3 grepped
  for those four alone.
- 4: `inline_table_as_table` keeps each value's inline decor, which only makes
  sense inside `{ … }`.

## Definition of done

- [ ] A new test in `src/config/edit_tests.rs`,
      `a_list_inside_an_inline_table_takes_an_append_and_an_unset`, on
      `[sandbox.profile.web]` /
      `network = { proxy = { allow = ["a.example", "b.example"] } }`:
      setting `sandbox.profile.web.network.proxy.allow[2]` to `"c.example"`
      is `ok` and the candidate holds all three hosts in order. Unsetting
      `sandbox.profile.web.network.proxy.allow[0]` is `ok` and the candidate
      holds `b.example` but not `a.example`. Setting `…allow[3]` on the
      original text is `Invalid`, its reason contains `holds 2`, and it does
      not contain `[3][3]`. It fails on the current tree (both CLI calls
      above exit 1).
- [ ] `an_array_of_tables_element_is_appended_after_the_last` also asserts
      that no line of the candidate ends in a space
      (`!candidate.lines().any(|l| l.ends_with(' '))`). It fails on the
      current tree.
- [ ] `grep -rn 'edit this to configure\|to config\.toml"' src` prints
      nothing. Today it prints 3 lines (`setup.rs:11`, `slash.rs:428`,
      `session.rs:475`).
- [ ] The re-run of criterion 5's CLI walk against a throwaway HOME
      (`config show notifications.route`, since `config get` refuses a table)
      also runs the two proxy-list commands above, in this order: first the
      append `…allow[2]` = `"c.example"`, then the unset `…allow[0]`. Both exit 0, and
      `grep allow` on that HOME's config shows `["b.example", "c.example"]`.
- [ ] The Update Log names each out-of-list file in item 5 with its reason.
- [ ] The four gates pass, and the real-HOME `find -newer` check prints
      nothing.
