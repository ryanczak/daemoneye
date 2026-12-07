//! The configuration reference, rendered from the config schema (M46 § 3.4).
//! One function, [`config_reference`], turns `config_schema()` into the
//! whole `assets/memory/knowledge/config-reference.md` document; a test
//! regenerates it and fails on any difference, so the hand-written copy and
//! its hand-written doc_truth rules are gone.

use std::collections::BTreeSet;

use serde_json::Value;

use super::schema::{ReloadClass, config_schema, reload_class};

/// The YAML frontmatter, byte for byte as the memory-index and seeding
/// machinery have always seen it.
const FRONTMATTER: &str = "\
---
tags: [daemoneye, config, configuration, config.toml, keys, defaults, reload, restart]
summary: Every ~/.daemoneye/etc/config.toml key — type, range, default, and whether a change lands on reload or waits for a restart
relates_to: [agent-runtime-layout, webhook-setup, scripts-and-sudoers]
---
";

/// The title, what the file is, and how a change lands.
const PREAMBLE: &str = "\
# Config Reference

Every key `~/.daemoneye/etc/config.toml` can hold, with its type, range,
default, and when a change takes effect. An editor with a TOML schema
extension (Taplo) completes and validates those keys live: the seeded
starter's first line points at the copy seeded beside it,
`~/.daemoneye/etc/config.schema.json`, which is the same schema this
reference is generated from.

This file is generated from the config schema by `config_reference()` in
`src/config/reference.rs` — do not edit it by hand. Edit the schema's source
(the doc comments on the `Config` structs) and the test regenerates it.

**How a change lands.** Config changes go through the `config` group's
`set_config` / `unset_config` tools: the change is planned and validated
first — an invalid one is refused with the reason and the file is unchanged —
then always asked (never session-approved) with secrets masked, and after the
approval the value is written atomically and the daemon reloads the config,
reporting the keys that changed and the keys that wait for a restart. From the
command line, `daemoneye config set` / `daemoneye config unset` do the same
without the prompt. A hand edit of the file lands at `daemoneye reload` (or a
restart). Secrets — `models.<name>.api_key`, `webhook.secret` — show masked in
every read; they are never echoed back.

The `Takes effect` column is generated from the schema's reload classes
(`x-reload` in `src/config/schema.rs`): a key marked live swaps into the
running config on reload; everything else keeps its running value until a
daemon restart.
";

/// The whole configuration reference, markdown, from the config schema.
/// Pure and deterministic.
pub fn config_reference() -> String {
    let root = config_schema();
    let defs = &root["$defs"];
    let mut out = String::new();
    out.push_str(FRONTMATTER);
    out.push('\n');
    out.push_str(PREAMBLE);
    let mut used_types = BTreeSet::new();
    for (name, prop) in root["properties"].as_object().into_iter().flatten() {
        out.push_str("\n## `[");
        out.push_str(name);
        out.push_str("]`\n\n");
        let section = deref(defs, prop);
        let description = section
            .get("description")
            .or_else(|| prop.get("description"))
            .and_then(Value::as_str)
            .unwrap_or_default();
        out.push_str(description);
        out.push_str("\n\n");
        let mut rows = Vec::new();
        walk_section(defs, deref(defs, prop), name, &mut used_types, &mut rows);
        let rows: Vec<String> = rows.iter().map(ReferenceRow::markdown).collect();
        // A section whose prose already says "No keys." needs no second line.
        if rows.is_empty() && !description.contains("No keys.") {
            out.push_str("No keys.\n");
            continue;
        }
        if rows.is_empty() {
            continue;
        }
        out.push_str("| Key | Type | Default | Takes effect | Description |\n");
        out.push_str("|---|---|---|---|---|\n");
        for row in rows {
            out.push_str(&row);
            out.push('\n');
        }
    }

    out.push_str("\n## Value types\n\n");
    for name in &used_types {
        let def = &defs[name];
        out.push_str("### `");
        out.push_str(name);
        out.push_str("`\n\n");
        out.push_str(
            def.get("description")
                .and_then(Value::as_str)
                .unwrap_or_default(),
        );
        out.push_str("\n\n");
    }
    out
}

/// One key of the reference: its dotted path (`<name>` for a map key, `[]`
/// for an array element), the Type, Default and Takes effect cells, and the
/// description on one line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReferenceRow {
    pub path: String,
    pub type_words: String,
    pub default: String,
    pub takes_effect: &'static str,
    pub description: String,
}

impl ReferenceRow {
    /// The `| Key | Type | Default | Takes effect | Description |` row.
    fn markdown(&self) -> String {
        format!(
            "| `{}` | {} | {} | {} | {} |",
            self.path,
            self.type_words,
            self.default,
            self.takes_effect,
            escape_cell(&self.description),
        )
    }
}

/// Every key the reference lists, section by section, in its order — what
/// `find_config_keys` searches.
pub(crate) fn reference_rows() -> Vec<ReferenceRow> {
    let root = config_schema();
    let defs = &root["$defs"];
    let mut used = BTreeSet::new();
    let mut rows = Vec::new();
    for (name, prop) in root["properties"].as_object().into_iter().flatten() {
        walk_section(defs, deref(defs, prop), name, &mut used, &mut rows);
    }
    rows
}

/// Follow every `$ref` (`#/$defs/Name`) at this node, within `defs`.
fn deref<'a>(defs: &'a Value, mut node: &'a Value) -> &'a Value {
    while let Some(name) = node
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        match defs.get(name) {
            Some(next) => node = next,
            None => break,
        }
    }
    node
}

/// Is this `$defs` entry a plain struct — an object schema with fields —
/// rather than a named value type a Type column can name?
fn is_plain_struct(def: &Value) -> bool {
    def.get("properties").is_some() || def.get("type").and_then(Value::as_str) == Some("object")
}

/// A section's rows: a map of tables recurses into its entry type's fields
/// with a `<name>` segment; a plain struct recurses into its own fields.
fn walk_section(
    defs: &Value,
    section: &Value,
    name: &str,
    used: &mut BTreeSet<String>,
    out: &mut Vec<ReferenceRow>,
) {
    if let Some(value) = section
        .get("additionalProperties")
        .filter(|ap| ap.is_object())
    {
        let value = deref(defs, value);
        if let Some(props) = value.get("properties").and_then(Value::as_object) {
            for (field, child) in props {
                walk_leaf(
                    defs,
                    child,
                    child,
                    &format!("{name}.<name>.{field}"),
                    used,
                    out,
                );
            }
        }
        return;
    }
    if let Some(props) = section.get("properties").and_then(Value::as_object) {
        for (field, child) in props {
            walk_leaf(defs, child, child, &format!("{name}.{field}"), used, out);
        }
    }
}

/// Emit a row for `node` at `path`, or recurse into its sub-shapes. `owner`
/// is the property node the key names: its `description` and `default` are
/// the row's, even when `node` is a `$ref` or an `Option` branch inside it.
fn walk_leaf(
    defs: &Value,
    owner: &Value,
    node: &Value,
    path: &str,
    used: &mut BTreeSet<String>,
    out: &mut Vec<ReferenceRow>,
) {
    // An `Option<T>` field: the null branch is not a shape of its own.
    if let Some(branch) = optional_branch(node) {
        walk_leaf(defs, owner, branch, path, used, out);
        return;
    }
    // A leaf that names a value type (`Secret`): it goes under
    // `## Value types` even though its shape is a `oneOf` of forms.
    if let Some(name) = node
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
        && defs.get(name).is_some_and(|def| !is_plain_struct(def))
    {
        used.insert(name.to_string());
    }
    let leaf = node;
    let node = deref(defs, node);

    // A map: of tables, recurse with the entry name spelled `<name>`;
    // of scalars, one leaf row whose key carries `<name>`.
    if let Some(value) = node.get("additionalProperties").filter(|ap| ap.is_object()) {
        let value = deref(defs, value);
        if let Some(props) = value.get("properties").and_then(Value::as_object) {
            for (field, child) in props {
                walk_leaf(
                    defs,
                    child,
                    child,
                    &format!("{path}.<name>.{field}"),
                    used,
                    out,
                );
            }
            return;
        }
        emit_row(defs, value, &format!("{path}.<name>"), owner, used, out);
        return;
    }

    // An array of tables (`notifications.route[]`): recurse into the item's
    // fields with a `[]` suffix on the key. An array of scalars is a leaf.
    if let Some(items) = node.get("items") {
        let items = deref(defs, items);
        if let Some(props) = items.get("properties").and_then(Value::as_object) {
            for (field, child) in props {
                walk_leaf(defs, child, child, &format!("{path}[].{field}"), used, out);
            }
            return;
        }
    }

    // A nested struct (`sandbox.limits`, the transport tables): recurse
    // into its fields. A nested struct reached through a ref that is a
    // plain struct recurses too; anything else is a leaf row.
    if let Some(props) = node.get("properties").and_then(Value::as_object) {
        for (field, child) in props {
            walk_leaf(defs, child, child, &format!("{path}.{field}"), used, out);
        }
        return;
    }

    emit_row(defs, leaf, path, owner, used, out);
}

/// The non-null branch of an `Option<T>` schema (`anyOf`/`oneOf` holding
/// exactly one `{"type": "null"}` branch), if this is one.
fn optional_branch(node: &Value) -> Option<&Value> {
    for key in ["anyOf", "oneOf"] {
        let branches = node.get(key)?.as_array()?;
        let non_null: Vec<&Value> = branches.iter().filter(|b| !is_null_branch(b)).collect();
        let has_null = branches.iter().any(is_null_branch);
        if has_null && non_null.len() == 1 {
            return Some(non_null[0]);
        }
    }
    None
}

fn is_null_branch(branch: &Value) -> bool {
    branch.get("type").and_then(Value::as_str) == Some("null")
}

/// One `| Key | Type | Default | Takes effect | Description |` row. The
/// description and default come from `owner` (the schema node the row's key
/// names); the type from `node` (the leaf's own shape).
fn emit_row(
    defs: &Value,
    node: &Value,
    path: &str,
    owner: &Value,
    used: &mut BTreeSet<String>,
    out: &mut Vec<ReferenceRow>,
) {
    let takes_effect = match reload_class(&path_with_concrete_keys(path)) {
        ReloadClass::Live => "reload",
        ReloadClass::Restart => "restart",
    };
    let description = owner
        .get("description")
        .or_else(|| node.get("description"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .replace('\n', " ");
    out.push(ReferenceRow {
        path: path.to_string(),
        type_words: type_cell(defs, node, used),
        default: default_cell(owner),
        takes_effect,
        description,
    });
}

/// `reload_class` follows concrete map keys; a rendered row spells the entry
/// name `<name>`, so hand it a concrete stand-in key before asking.
fn path_with_concrete_keys(path: &str) -> String {
    path.replace("<name>", "any").replace("[]", "any")
}

/// The Type cell: the named type in backticks when the leaf is a `$ref` to a
/// non-struct `$defs` entry; otherwise the JSON type, followed by its range
/// when the schema gives one, or "one of `a`, `b`" for an `enum`.
/// `pub(crate)`: `config explain` prints the same words.
pub(crate) fn type_cell(defs: &Value, node: &Value, used: &mut BTreeSet<String>) -> String {
    if let Some(name) = node
        .get("$ref")
        .and_then(Value::as_str)
        .and_then(|r| r.strip_prefix("#/$defs/"))
    {
        let def = defs.get(name).unwrap_or(&Value::Null);
        if !is_plain_struct(def) {
            used.insert(name.to_string());
            return format!("`{name}`");
        }
    }
    let node = deref(defs, node);
    // A branch shape (`SandboxNetwork`, `ModelProvider`, `Secret`): the
    // named types its branches point at are the Type cell's words, and are
    // documented under `## Value types`.
    for key in ["oneOf", "anyOf"] {
        if let Some(branches) = node.get(key).and_then(Value::as_array) {
            let mut words: Vec<String> = Vec::new();
            let mut seen: Vec<String> = Vec::new();
            for branch in branches.iter().filter(|b| !is_null_branch(b)) {
                let word = type_cell(defs, branch, used);
                if !seen.contains(&word) {
                    seen.push(word.clone());
                    words.push(word);
                }
            }
            if !words.is_empty() {
                return words.join(" or ");
            }
        }
    }
    let node = deref(defs, node);
    let json_type = match node.get("type") {
        Some(Value::String(t)) => Some(t.clone()),
        // schemars spells `Option<String>` as `type: ["string", "null"]`.
        Some(Value::Array(types)) => {
            let words: Vec<&str> = types
                .iter()
                .filter_map(Value::as_str)
                .filter(|t| *t != "null")
                .collect();
            match words.len() {
                1 => Some(words[0].to_string()),
                _ => Some(words.join(" or ")),
            }
        }
        _ => None,
    };
    let Some(json_type) = json_type else {
        // A leaf with no `type` of its own: its branches are the shapes.
        for key in ["oneOf", "anyOf"] {
            if let Some(branches) = node.get(key).and_then(Value::as_array) {
                let words: Vec<String> = branches
                    .iter()
                    .filter(|b| !is_null_branch(b))
                    .map(|b| branch_type_words(defs, b, used))
                    .collect();
                return words.join(" or ");
            }
        }
        return "value".to_string();
    };
    match json_type.as_str() {
        "array" => {
            let items = deref(defs, node.get("items").unwrap_or(&Value::Null));
            format!("array of {}", type_cell(defs, items, used))
        }
        "object" => match node.get("additionalProperties").filter(|ap| ap.is_object()) {
            Some(value) => format!("table of {}", type_cell(defs, value, used)),
            None => "table".to_string(),
        },
        _ => {
            let mut cell = json_type;
            if let Some(enumeration) = node.get("enum").and_then(Value::as_array) {
                let words: Vec<String> = enumeration
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|w| format!("`{w}`"))
                    .collect();
                cell = format!("one of {}", words.join(", "));
            } else if let Some(range) = range_suffix(node) {
                cell = format!("{cell} {range}");
            }
            cell
        }
    }
}

/// The type words for one branch of a combinator leaf.
fn branch_type_words(defs: &Value, branch: &Value, used: &mut BTreeSet<String>) -> String {
    match branch.get("type").and_then(Value::as_str) {
        Some("object") => "table".to_string(),
        Some(other) => other.to_string(),
        None => type_cell(defs, branch, used),
    }
}

/// The range words for an integer or number leaf, when the schema gives one.
fn range_suffix(node: &Value) -> Option<String> {
    let minimum = node.get("minimum").and_then(Value::as_u64);
    let maximum = node.get("maximum").and_then(Value::as_u64);
    match (minimum, maximum) {
        (Some(min), Some(max)) => Some(format!("{min}–{max}")),
        (Some(min), None) => Some(format!("≥ {min}")),
        (None, Some(max)) => Some(format!("≤ {max}")),
        (None, None) => None,
    }
}

/// The Default cell: the schema's default inline in backticks, `none` when
/// there is no default or it is `null`.
/// `pub(crate)`: `config explain` prints the same words.
pub(crate) fn default_cell(node: &Value) -> String {
    match node.get("default") {
        None | Some(Value::Null) => "none".to_string(),
        Some(default) => format!("`{}`", escape_cell(&inline_default(default))),
    }
}

/// A default rendered the way the config file would spell it.
fn inline_default(default: &Value) -> String {
    match default {
        Value::String(s) if s.is_empty() => "\"\"".to_string(),
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        Value::Array(items) => {
            let words: Vec<String> = items.iter().map(inline_default).collect();
            format!("[{}]", words.join(", "))
        }
        Value::Object(map) => {
            let words: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{k} = {}", inline_default(v)))
                .collect();
            format!("{{{}}}", words.join(", "))
        }
        Value::Null => "none".to_string(),
    }
}

/// A `|` inside a cell is written `\|`; nothing else is escaped.
fn escape_cell(text: &str) -> String {
    text.replace('|', "\\|")
}

#[cfg(test)]
mod tests {
    use super::config_reference;

    /// The committed asset, read at compile time so the test sees the same
    /// bytes that get seeded.
    const COMMITTED: &str = include_str!("../../assets/memory/knowledge/config-reference.md");

    #[test]
    fn config_reference_is_generated() {
        let generated = config_reference();
        if generated == COMMITTED {
            return;
        }
        if std::env::var("DAEMONEYE_BLESS_REFERENCE").is_ok_and(|v| v == "1") {
            let path = concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/memory/knowledge/config-reference.md"
            );
            std::fs::write(path, &generated).expect("blessing the reference asset");
            return;
        }
        panic!(
            "assets/memory/knowledge/config-reference.md does not match \
             config_reference(); run\n    \
             DAEMONEYE_BLESS_REFERENCE=1 cargo test --lib -- config::reference::\n\
             to regenerate it, then run the test once more ordinarily."
        );
    }

    /// Every `| Key | … |` row in the rendered reference, split on ` | `.
    fn rows(reference: &str) -> Vec<Vec<&str>> {
        reference
            .lines()
            .filter(|l| l.starts_with("| `"))
            .map(|l| l.split(" | ").collect())
            .collect()
    }

    /// The row whose Key cell is exactly `key_cell`, if rendered.
    fn row<'a>(reference: &'a str, key_cell: &str) -> Vec<&'a str> {
        rows(reference)
            .into_iter()
            .find(|cells| cells[0] == key_cell)
            .unwrap_or_else(|| panic!("no row for {key_cell}"))
    }

    #[test]
    fn config_reference_rows_reload_class() {
        let reference = config_reference();
        assert_eq!(row(&reference, "| `webhook.port`")[3], "restart");
        let daemon_rows: Vec<_> = rows(&reference)
            .into_iter()
            .filter(|cells| cells[0].starts_with("| `daemon."))
            .collect();
        for cells in daemon_rows {
            assert_eq!(cells[3], "restart", "{}", cells[0]);
        }
        for key in [
            "| `webhook.secret`",
            "| `sandbox.profile.<name>.network`",
            "| `ai.prompt`",
        ] {
            assert_eq!(row(&reference, key)[3], "reload", "{key}");
        }
    }

    #[test]
    fn config_reference_rows_cover_the_schema() {
        let reference = config_reference();
        for key in [
            "models.<name>.api_key",
            "mcp.servers.<name>.http.url",
            "notifications.route[].sink",
            "sandbox.profile.<name>.cloud",
            "limits.per_tool.<name>",
        ] {
            let stem = key
                .strip_suffix(".<name>")
                .or_else(|| key.strip_suffix(".cloud"))
                .unwrap_or(key);
            let hit = rows(&reference).iter().any(|cells| {
                cells[0] == format!("| `{key}`") || cells[0].starts_with(&format!("| `{stem}"))
            });
            assert!(hit, "no row covering `{key}`");
        }
        for bad in ["anyOf", "oneOf", "$ref", "null"] {
            assert!(
                !reference.contains(&format!("| `{bad}")),
                "a row's key contains {bad:?}"
            );
        }
    }

    #[test]
    fn config_reference_documents_value_types() {
        let reference = config_reference();
        let start = reference
            .find("## Value types")
            .expect("the reference holds a `## Value types` section");
        for (name, fragment) in [
            ("ConfigDuration", "A duration such as"),
            ("ByteSize", "A byte size such as"),
            ("Secret", "A secret value"),
        ] {
            let heading = format!("### `{name}`");
            let at = reference[start..]
                .find(&heading)
                .unwrap_or_else(|| panic!("{heading} is not under `## Value types`"));
            let after = &reference[start + at + heading.len()..];
            assert!(
                after.contains(fragment),
                "`{name}`'s entry must carry its schema description ({fragment:?})"
            );
        }
    }

    #[test]
    fn config_reference_keeps_the_frontmatter() {
        let reference = config_reference();
        assert!(reference.starts_with("---\n"));
        let frontmatter: Vec<&str> = reference.lines().take(5).collect();
        let committed: Vec<&str> = COMMITTED.lines().take(5).collect();
        assert_eq!(
            frontmatter, committed,
            "the frontmatter drifted from the committed asset"
        );
        for field in ["tags:", "summary:", "relates_to:"] {
            assert!(
                frontmatter.iter().any(|l| l.starts_with(field)),
                "the frontmatter lost `{field}`"
            );
        }
    }
}
