# Bug 1 on phase-09a: `render_bindings` quotes with a bare `format!`, so an existing entry holding `"` or `\` is corrupted or unparseable

**Severity:** major
**Status:** fixed (e0ce9178, architect)
**Filed:** 2026-12-14

## What's wrong

`src/config/fit_apply.rs:193` and `:197` wrap each service and domain in quotes without
escaping anything:
```rust
        out.push_str(&format!("    \"{service}\":\n"));
…
            out.push_str(&format!("                - \"{domain}\"\n"));
```
The grant side is safe, because `kit_credentials` holds services and domains to the name
rules. But `merge_bindings` also re-renders **every entry already in the user's
`~/.config/sbx/credentials.yaml`**, and those names are never checked: they are whatever
the file's YAML parsed to.

Measured with a temporary probe test (reverted), merging the grant `github` →
`api.github.com` into an existing file:

- An existing file holding `'svc\b':` with domain `'a\b.com'` (single-quoted YAML, so a
  literal backslash) is rendered as `"svc\b"` / `"a\b.com"`. YAML reads `\b` in a
  double-quoted scalar as a backspace, so the rewritten file's entry changed:
  ```
  left: [("svc\u{8}", ["a\u{8}.com"])]
  right: [("svc\\b", ["a\\b.com"])]
  ```
- An existing file holding the service `'sv"c'` is rendered as `"sv"c":`, which does not
  parse back:
  ```
  invalid trailing content after double-quoted scalar
  6 |     "sv"c":
  ```

In 09b this text is written over the user's sbx credential bindings, so the apply would
silently change another binding's domains or leave sbx a file it cannot read.

## What should happen

Required behaviour 2: "Every service and domain is in JSON-style double quotes", and "A
rendered text parses back through the same structs into the same map". That holds for
every map `merge_bindings` accepted from an existing file, not only for names that pass
the grant rules. An entry DaemonEye did not add must come out of the rewrite unchanged.

## Root cause

`render_bindings` builds the quoted scalar with `format!("\"{…}\"")`, which is JSON-style
quoting only for strings with no `"`, `\` or control character. The name rules that make
that safe are applied to the grants, not to the entries parsed from the existing file.

## Definition of done

- [x] A new test `merge_bindings_keeps_an_existing_entry_that_needs_escaping` exists and
      passes. It merges a grant into an existing file whose service and domain hold a `"`
      and a `\` (written single-quoted in the YAML), and asserts that the rendered text
      parses back through `CredentialsFile` and that the existing entry's service and
      domains are unchanged.
      Today this prints a `missing:` line:
      `for t in merge_bindings_keeps_an_existing_entry_that_needs_escaping; do grep -rqE "fn $t\\b" src/ || echo "missing: $t"; done`
- [x] Mutation, run once: render the scalars with the bare `format!("\"{…}\"")` again.
      The new test fails. Paste its `test result:` line, then restore with
      `git checkout -- src/config/fit_apply.rs` after committing.
- [x] `merge_bindings_quotes_a_wildcard_domain` still passes: `- "*.example.com"` is still
      in the rendered text.
