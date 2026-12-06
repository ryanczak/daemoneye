//! `config explain KEY` — one key's documentation, read from the config
//! schema (M46 §3.5). The walk mirrors `walk_reload`: `properties`, then
//! `additionalProperties` for a map entry, then `items` for an array,
//! following `$ref` and entering `anyOf`/`oneOf`/`allOf` branches with the
//! step not yet taken. It reads only the schema, never the config, so it can
//! never print a secret's value.

use std::fmt;

use serde_json::Value;

use super::reference::default_cell;
use super::schema::{ReloadClass, config_schema, deref_schema, reload_class_in};
use super::unknown_key::closest_match;

/// One explained key: as given, its type and default in the generated
/// reference's words, its reload class, whether it is a secret, its
/// description, and — for a section or table — the names of its keys.
#[derive(Debug)]
pub struct KeyDoc {
    /// The key as the caller spelled it.
    pub key: String,
    /// The type words of the generated reference (`webhook.port`: `integer`).
    pub type_words: String,
    /// The default words of the generated reference (`\`9393\``).
    pub default_words: String,
    /// `live`: applies on `daemoneye reload`; `restart`: at the next daemon
    /// start.
    pub reload: ReloadClass,
    /// The key carries `x-secret`.
    pub secret: bool,
    /// The property node's description, falling back to the dereferenced
    /// definition's — the row's `owner` in `reference.rs`.
    pub description: String,
    /// The child keys of a section or table, in schema order; empty for a
    /// leaf.
    pub keys: Vec<String>,
    /// The keys this key depends on, from its `x-depends-on` mark
    /// (`<name>` for any map key).
    pub depends_on: Vec<String>,
    /// The keys whose `x-depends-on` names this key.
    pub depended_on_by: Vec<String>,
}

impl fmt::Display for KeyDoc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.key)?;
        writeln!(f, "  type: {}", self.type_words)?;
        writeln!(f, "  default: {}", self.default_words)?;
        writeln!(
            f,
            "  takes effect: {}",
            match self.reload {
                ReloadClass::Live => "live (applies on `daemoneye reload`)",
                ReloadClass::Restart => "restart (applies at the next daemon start)",
            }
        )?;
        if self.secret {
            writeln!(f, "  secret: yes (never printed)")?;
        }
        if !self.description.is_empty() {
            for line in self.description.lines() {
                writeln!(f, "  {line}")?;
            }
        }
        if !self.depends_on.is_empty() {
            writeln!(f, "  depends on: {}", self.depends_on.join(", "))?;
        }
        if !self.depended_on_by.is_empty() {
            writeln!(f, "  depended on by: {}", self.depended_on_by.join(", "))?;
        }
        if !self.keys.is_empty() {
            writeln!(f, "  keys:")?;
            for k in &self.keys {
                writeln!(f, "    {k}")?;
            }
        }
        Ok(())
    }
}

/// One step of a parsed key: a name, or an array element (index or none).
#[derive(Debug, PartialEq, Eq)]
enum Step {
    /// One dotted segment: a name (possibly quoted), optionally carrying an
    /// array index — `route` and `route[2]` both name the `route` array; the
    /// index selects the element the rest of the path steps into.
    Name(String, Option<usize>),
}

/// Split a dotted key into steps. A segment is a name, or a name with an
/// array index: `route`, `route[2]`. A name containing a dot (or quote
/// characters) is TOML-quoted: `"web.01"`, `"x\"y"`. An empty key or an
/// empty segment is refused.
/// The key's segments as `(name, index)` pairs, parsed as `explain` parses
/// them: `notifications.route[2].sink` → `route` with `Some(2)`.
pub(crate) fn key_segments(key: &str) -> Result<Vec<(String, Option<usize>)>, String> {
    Ok(parse_key(key.trim())?
        .into_iter()
        .map(|Step::Name(name, index)| (name, index))
        .collect())
}

fn parse_key(key: &str) -> Result<Vec<Step>, String> {
    if key.is_empty() {
        return Err("no key given — name a config key, e.g. `webhook.port`".to_string());
    }
    let mut steps = Vec::new();
    let mut chars = key.chars().peekable();
    while chars.peek().is_some() {
        let step = parse_step(key, &mut chars)?;
        steps.push(step);
        match chars.peek() {
            Some('.') => {
                chars.next();
            }
            Some('[') => {
                return Err(format!("unexpected `[` in `{key}`"));
            }
            _ => {}
        }
    }
    Ok(steps)
}

/// One step of a key: a name, optionally carrying an array index (`route[2]`
/// or the index-less bare `route`). `chars` sits at the start of the step and
/// is left at its end.
fn parse_step(
    key: &str,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Result<Step, String> {
    let mut name = String::new();
    if chars.peek() == Some(&'"') {
        chars.next();
        loop {
            match chars.next() {
                None => return Err(format!("unterminated quoted name in `{key}`")),
                Some('"') => break,
                Some('\\') => match chars.next() {
                    Some(c @ ('"' | '\\')) => name.push(c),
                    Some(other) => {
                        return Err(format!(
                            "unsupported escape `\\{other}` in `{key}` — only \\\" and \\\\ are allowed"
                        ));
                    }
                    None => return Err(format!("unterminated quoted name in `{key}`")),
                },
                Some(c) => name.push(c),
            }
        }
    } else {
        let mut bracket = false;
        for c in chars.by_ref() {
            if c == '.' || c == '[' {
                bracket = c == '[';
                break;
            }
            name.push(c);
        }
        if name.is_empty() {
            return Err(format!("empty name in `{key}`"));
        }
        if bracket {
            return Ok(Step::Name(name, parse_index(key, chars)?));
        }
    }
    if chars.peek() == Some(&'[') {
        chars.next();
        return Ok(Step::Name(name, parse_index(key, chars)?));
    }
    Ok(Step::Name(name, None))
}

/// The `[n]` after a name, with `chars` just past the `[`: read to the `]`.
/// Empty brackets are the index-less array step.
fn parse_index(
    key: &str,
    chars: &mut std::iter::Peekable<std::str::Chars<'_>>,
) -> Result<Option<usize>, String> {
    let mut digits = String::new();
    for c in chars.by_ref() {
        if c == ']' {
            break;
        }
        digits.push(c);
    }
    if digits.is_empty() {
        return Ok(None);
    }
    digits
        .parse()
        .map(Some)
        .map_err(|_| format!("bad array index `[{digits}]` in `{key}`"))
}

/// Explain `key` — a dotted config path like `webhook.port`,
/// `hosts."web.01".ssh`, `notifications.route[2].sink` or the section
/// `models.default`. Reads only the schema.
pub fn explain(key: &str) -> Result<KeyDoc, String> {
    let trimmed = key.trim();
    if trimmed.is_empty() {
        return Err("no key given — name a config key, e.g. `webhook.port`".to_string());
    }
    let steps = parse_key(trimmed)?;
    let root = config_schema();
    let mut used_types = std::collections::BTreeSet::new();
    let mut doc = walk(root, root, &steps, "", trimmed, &mut used_types)?;
    let names: Vec<&str> = steps
        .iter()
        .map(|Step::Name(name, _)| name.as_str())
        .collect();
    for (owner, target) in super::schema::dependency_edges() {
        if pattern_matches(&owner, &names) {
            doc.depends_on.push(target.clone());
        }
        if pattern_matches(&target, &names) {
            doc.depended_on_by.push(owner);
        }
    }
    doc.depends_on.dedup();
    doc.depended_on_by.dedup();
    Ok(doc)
}

/// Whether a dependency pattern (`sandbox.profile.<name>`) names the key
/// whose segments are `names`: segment by segment, `<name>` matching any
/// one. Indexes and quoting are already gone from `names`.
fn pattern_matches(pattern: &str, names: &[&str]) -> bool {
    let segments: Vec<&str> = pattern.split('.').collect();
    segments.len() == names.len()
        && segments
            .iter()
            .zip(names)
            .all(|(seg, name)| *seg == "<name>" || seg == name)
}

/// Walk one step down. `node` is the current schema node; a step looks for
/// its name in the node's `properties`, then its `additionalProperties` (a
/// map entry), then inside each `anyOf`/`oneOf`/`allOf` branch with the
/// step not yet taken, as `schema::walk_reload` does — so a key behind an
/// optional table (`sandbox.profile.<p>.cloud.ttl`) or a transport
/// (`mcp.servers.<n>.stdio.command`) is reached.
fn walk(
    root: &Value,
    node: &Value,
    steps: &[Step],
    walked: &str,
    key: &str,
    used: &mut std::collections::BTreeSet<String>,
) -> Result<KeyDoc, String> {
    let Some((step, rest)) = steps.split_first() else {
        return Ok(leaf_doc(root, node, node, key, used));
    };
    let Step::Name(name, index) = step;
    let Some((shape, owner)) = find_child(root, node, name) else {
        return Err(unknown(root, node, name, key));
    };
    let kind = child_kind(root, shape);
    let segment = if name.contains('.') || name.is_empty() {
        format!("\"{name}\"")
    } else {
        name.clone()
    };
    let here = match (walked.is_empty(), index) {
        (true, None) => segment,
        (true, Some(i)) => format!("{segment}[{i}]"),
        (false, None) => format!("{walked}.{segment}"),
        (false, Some(i)) => format!("{walked}.{segment}[{i}]"),
    };
    if index.is_some() && !matches!(kind, ChildKind::Array) {
        return Err(format!(
            "`{name}` in `{key}` is not an array, so it takes no `[n]` index"
        ));
    }
    if rest.is_empty() {
        return Ok(match kind {
            ChildKind::Array if index.is_some() => {
                let items = array_items(root, shape);
                leaf_doc(root, items, items, key, used)
            }
            _ => leaf_doc(root, shape, owner, key, used),
        });
    }
    match kind {
        ChildKind::Object => walk(root, shape, rest, &here, key, used),
        ChildKind::Array => walk(root, array_items(root, shape), rest, &here, key, used),
        ChildKind::Other => {
            let Step::Name(next, _) = &rest[0];
            let words = type_words(root, shape, used);
            Err(format!(
                "unknown config key `{key}`: `{here}` is a value ({words}), not a table, so it has no `{next}`"
            ))
        }
    }
}

/// The child `name` of `node`, as `(shape, owner)`: the owner is the
/// property node whose description and default the row keeps. Searches the
/// combinator branches when the node itself has no such child.
fn find_child<'a>(root: &'a Value, node: &'a Value, name: &str) -> Option<(&'a Value, &'a Value)> {
    let node = deref_schema(root, node);
    if let Some(child) = node.get("properties").and_then(|p| p.get(name)) {
        return Some((child, child));
    }
    if let Some(ap) = node.get("additionalProperties").filter(|ap| ap.is_object()) {
        return Some((deref_schema(root, ap), ap));
    }
    for combinator in ["anyOf", "oneOf", "allOf"] {
        for branch in node
            .get(combinator)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(found) = find_child(root, branch, name) {
                return Some(found);
            }
        }
    }
    None
}

/// `node` dereferenced, and through an `Option<T>` wrapper — an
/// `anyOf`/`oneOf` of one schema and `null` — to the one schema it wraps.
fn optional_inner<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
    let node = deref_schema(root, node);
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = node.get(key).and_then(Value::as_array) {
            let non_null: Vec<&Value> = branches
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) != Some("null"))
                .collect();
            if non_null.len() == 1 && branches.len() != non_null.len() {
                return optional_inner(root, non_null[0]);
            }
        }
    }
    node
}

/// The child's kind: a table the walk can step into, an array whose items
/// it steps into, or a value that ends the key.
enum ChildKind {
    Object,
    Array,
    Other,
}

/// A combinator is a table when any of its forms is one (the walk then
/// finds the step in that form), else an array when any form is one.
fn child_kind(root: &Value, node: &Value) -> ChildKind {
    let node = deref_schema(root, node);
    if node.get("properties").is_some()
        || node
            .get("additionalProperties")
            .is_some_and(Value::is_object)
        || node.get("type").and_then(Value::as_str) == Some("object")
    {
        return ChildKind::Object;
    }
    if node.get("items").is_some() {
        return ChildKind::Array;
    }
    let kinds: Vec<ChildKind> = ["anyOf", "oneOf", "allOf"]
        .iter()
        .filter_map(|key| node.get(*key).and_then(Value::as_array))
        .flatten()
        .filter(|b| b.get("type").and_then(Value::as_str) != Some("null"))
        .map(|b| child_kind(root, b))
        .collect();
    if kinds.iter().any(|k| matches!(k, ChildKind::Object)) {
        ChildKind::Object
    } else if kinds.iter().any(|k| matches!(k, ChildKind::Array)) {
        ChildKind::Array
    } else {
        ChildKind::Other
    }
}

/// The items schema of an array node, and the node whose description names
/// the element.
fn array_items<'a>(root: &'a Value, node: &'a Value) -> &'a Value {
    let node = deref_schema(root, node);
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = node.get(key).and_then(Value::as_array) {
            let non_null: Vec<&Value> = branches
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) != Some("null"))
                .collect();
            if non_null.len() == 1 && branches.len() != non_null.len() {
                return array_items(root, non_null[0]);
            }
        }
    }
    match node.get("items") {
        Some(items) => items,
        None => node,
    }
}

/// Suggest the closest sibling when there is one.
fn unknown(root: &Value, node: &Value, name: &str, key: &str) -> String {
    let node = optional_inner(root, node);
    let mut siblings: Vec<String> = node
        .get("properties")
        .and_then(Value::as_object)
        .into_iter()
        .flat_map(|p| p.keys().cloned())
        .collect();
    siblings.sort();
    let hint = closest_match(name, &siblings)
        .map(|c| format!(" — did you mean `{c}`?"))
        .unwrap_or_default();
    format!("unknown config key `{key}`{hint}")
}

/// The doc of the key's end: type and default in the reference's words, the
/// reload class with the indexes stripped, the secret mark, the description
/// and — for a section or table — its keys.
fn leaf_doc(
    root: &Value,
    shape: &Value,
    owner: &Value,
    key: &str,
    used: &mut std::collections::BTreeSet<String>,
) -> KeyDoc {
    let derefed = optional_inner(root, shape);
    let type_words = type_words(root, shape, used);
    let default_words = default_cell(owner);
    let dotted = concrete_dotted(key);
    let reload = reload_class_in(root, &dotted);
    let secret = is_secret(root, shape);
    let description = owner
        .get("description")
        .or_else(|| derefed.get("description"))
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string();
    let mut keys = Vec::new();
    let table = if derefed.get("properties").is_some() {
        Some(derefed)
    } else {
        derefed
            .get("additionalProperties")
            .filter(|ap| ap.is_object())
            .map(|ap| deref_schema(root, ap))
            .filter(|ap| ap.get("properties").is_some())
    };
    if let Some(table) = table
        && let Some(props) = table.get("properties").and_then(Value::as_object)
    {
        keys = props.keys().cloned().collect();
    }
    KeyDoc {
        key: key.to_string(),
        type_words,
        default_words,
        reload,
        secret,
        description,
        keys,
        depends_on: Vec::new(),
        depended_on_by: Vec::new(),
    }
}

/// Whether the node resolves to a schema marked `x-secret` — through a
/// `$ref`, or a combinator branch, the way `schema::secret_paths` finds them.
fn is_secret(root: &Value, node: &Value) -> bool {
    let node = deref_schema(root, node);
    if node
        .get("x-secret")
        .is_some_and(|v| v == &Value::Bool(true))
    {
        return true;
    }
    for key in ["anyOf", "oneOf", "allOf"] {
        if let Some(branches) = node.get(key).and_then(Value::as_array)
            && branches.iter().any(|b| {
                b.get("type").and_then(Value::as_str) != Some("null") && is_secret(root, b)
            })
        {
            return true;
        }
    }
    false
}

/// The type words, going through an optional wrapper the way `walk_leaf`
/// does: an `Option<T>` field's null branch is not a shape of its own.
fn type_words(
    root: &Value,
    shape: &Value,
    used: &mut std::collections::BTreeSet<String>,
) -> String {
    let node = deref_schema(root, shape);
    for key in ["anyOf", "oneOf"] {
        if let Some(branches) = node.get(key).and_then(Value::as_array) {
            let non_null: Vec<&Value> = branches
                .iter()
                .filter(|b| b.get("type").and_then(Value::as_str) != Some("null"))
                .collect();
            let has_null = branches.len() != non_null.len();
            if has_null && non_null.len() == 1 {
                return type_words(root, non_null[0], used);
            }
        }
    }
    super::reference::type_cell(&config_schema()["$defs"], shape, used)
}

/// The dotted path `reload_class_in` walks: it steps through `properties`
/// and `additionalProperties` only, so strip the `[n]` indexes and the
/// quoting a rendered key carries.
fn concrete_dotted(key: &str) -> String {
    let mut out = String::new();
    let mut chars = key.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            '"' => {
                chars.next();
                while let Some(c) = chars.next() {
                    match c {
                        '"' => break,
                        '\\' if chars.next().is_none() => {
                            break;
                        }
                        _ => {}
                    }
                }
            }
            '[' => {
                for c in chars.by_ref() {
                    if c == ']' {
                        break;
                    }
                }
            }
            _ => {
                out.push(c);
                chars.next();
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_a_plain_key() {
        let doc = explain("webhook.port").expect("webhook.port exists");
        assert_eq!(doc.key, "webhook.port");
        assert_eq!(doc.type_words, "integer 0–65535");
        assert_eq!(doc.default_words, "`9393`");
        assert_eq!(doc.reload, ReloadClass::Restart);
        assert!(!doc.secret);
        assert!(doc.keys.is_empty(), "a leaf lists no keys");
        assert!(doc.description.contains("port"), "{}", doc.description);
    }

    #[test]
    fn explains_a_map_step() {
        let doc = explain("models.default.api_key").expect("map entry");
        assert_eq!(doc.key, "models.default.api_key");
        assert!(doc.secret, "api_key is a secret");
        assert!(doc.keys.is_empty());
    }

    #[test]
    fn explains_a_quoted_map_key() {
        let unquoted = explain("models.default.model").expect("plain map step");
        let quoted = explain("models.\"default\".model").expect("quoted map step");
        assert_eq!(unquoted.type_words, quoted.type_words);
        assert_eq!(unquoted.reload, quoted.reload);
        assert_eq!(unquoted.description, quoted.description);
    }

    #[test]
    fn explains_an_array_step_with_and_without_an_index() {
        let with = explain("notifications.route[2].sink").expect("indexed route");
        let without = explain("notifications.route.sink").expect("bare route");
        assert_eq!(
            with.type_words, without.type_words,
            "both reach the route's sink: {with}\n---\n{without}"
        );
        assert_eq!(with.reload, without.reload);
        assert_eq!(with.description, without.description);
        assert!(!with.type_words.is_empty(), "{}", with.type_words);
    }

    #[test]
    fn an_indexed_element_steps_into_the_table() {
        let element = explain("notifications.route[2]").expect("indexed route table");
        assert_eq!(element.type_words, "table", "{element}");
        assert!(
            element.keys.contains(&"sink".to_string()),
            "{:?}",
            element.keys
        );
    }

    #[test]
    fn explains_a_section_listing_its_keys() {
        let doc = explain("webhook").expect("the section");
        assert!(doc.keys.contains(&"port".to_string()), "{:?}", doc.keys);
        assert!(doc.keys.contains(&"enabled".to_string()), "{:?}", doc.keys);
        assert!(!doc.description.is_empty());
        assert_eq!(doc.reload, ReloadClass::Restart);
    }

    #[test]
    fn explains_a_map_table_listing_its_keys() {
        let doc = explain("models.default").expect("the table");
        assert!(doc.keys.contains(&"api_key".to_string()), "{:?}", doc.keys);
        assert!(doc.keys.contains(&"provider".to_string()), "{:?}", doc.keys);
    }

    #[test]
    fn explains_a_live_key_and_a_restart_key() {
        let live = explain("notifications.default_routes").expect("live key");
        assert_eq!(live.reload, ReloadClass::Live, "{}", live);
        let restart = explain("webhook.port").expect("restart key");
        assert_eq!(restart.reload, ReloadClass::Restart);
    }

    #[test]
    fn explains_a_secret_key_marked_secret() {
        let doc = explain("webhook.secret").expect("webhook.secret");
        assert!(doc.secret, "{}", doc);
        let plain = explain("webhook.port").expect("webhook.port");
        assert!(!plain.secret);
    }

    #[test]
    fn unknown_key_suggests_the_closest_sibling() {
        let err = explain("webhook.prot").expect_err("prot is a typo of port");
        assert!(
            err.contains("webhook.prot") && err.contains("port"),
            "{err}"
        );
    }

    #[test]
    fn a_step_past_a_leaf_is_unknown() {
        let err = explain("webhook.port.extra").expect_err("port is a leaf");
        assert!(err.contains("`webhook.port`"), "names the leaf: {err}");
        assert!(err.contains("`extra`"), "names the missing step: {err}");
        assert!(!err.contains("has no `port`"), "{err}");
    }

    #[test]
    fn an_empty_key_is_refused() {
        assert!(explain("").is_err());
        assert!(explain("   ").is_err());
        let err = explain("").expect_err("empty refused with a message");
        assert!(!err.is_empty(), "{err}");
    }

    #[test]
    fn a_key_the_walk_cannot_follow_is_unknown() {
        assert!(explain("no.such.key").is_err(), "no such section");
        assert!(explain("webhook.nope").is_err(), "no such key");
    }

    #[test]
    fn explains_a_key_behind_an_optional_table() {
        let doc = explain("sandbox.profile.foo.cloud.ttl").expect("cloud is Option<CloudProfile>");
        assert!(doc.type_words.contains("ConfigDuration"), "{doc}");
        assert!(doc.default_words.contains("1h"), "{doc}");
        let table = explain("sandbox.profile.foo.cloud").expect("the optional table itself");
        assert!(table.keys.iter().any(|k| k == "ttl"), "{table}");
        assert!(
            !table.description.is_empty(),
            "the definition's description: {table}"
        );
    }

    #[test]
    fn explains_the_keys_of_each_mcp_transport() {
        for key in ["mcp.servers.x.stdio.command", "mcp.servers.x.http.url"] {
            let doc = explain(key).unwrap_or_else(|e| panic!("{key}: {e}"));
            assert!(doc.type_words.contains("string"), "{key}: {doc}");
        }
        let stdio = explain("mcp.servers.x.stdio").expect("the transport table");
        assert!(stdio.keys.iter().any(|k| k == "command"), "{stdio}");
        assert!(stdio.description.contains("stdio server"), "{stdio}");
    }

    #[test]
    fn an_index_on_a_table_is_refused() {
        let err = explain("webhook[2].port").expect_err("webhook is not an array");
        assert!(err.contains("not an array"), "{err}");
    }

    #[test]
    fn dependency_edges_list_the_marked_keys() {
        let owners: Vec<String> = crate::config::schema::dependency_edges()
            .into_iter()
            .map(|(owner, _)| owner)
            .collect();
        for owner in [
            "webhook.secret",
            "sandbox.script_profile",
            "sandbox.profile",
            "compaction.target_pct",
            "notifications.route",
        ] {
            assert!(owners.iter().any(|o| o == owner), "{owner}: {owners:?}");
        }
    }

    #[test]
    fn every_dependency_edge_names_keys_explain_accepts() {
        for (owner, target) in crate::config::schema::dependency_edges() {
            for key in [&owner, &target] {
                let concrete = key.replace("<name>", "x");
                assert!(explain(&concrete).is_ok(), "{key} does not resolve");
            }
        }
    }

    #[test]
    fn explain_reads_dependencies_both_ways() {
        let secret = explain("webhook.secret").expect("secret");
        assert!(
            secret.depends_on.iter().any(|k| k == "webhook.bind_addr"),
            "{secret}"
        );
        let bind = explain("webhook.bind_addr").expect("bind_addr");
        assert!(
            bind.depended_on_by.iter().any(|k| k == "webhook.secret"),
            "{bind}"
        );
        assert!(
            bind.to_string().contains("depended on by: webhook.secret"),
            "{bind}"
        );
        let profile = explain("sandbox.profile.foo").expect("a profile");
        assert!(
            profile
                .depended_on_by
                .iter()
                .any(|k| k == "sandbox.script_profile"),
            "{profile}"
        );
        let port = explain("webhook.port").expect("port");
        assert!(port.depends_on.is_empty() && port.depended_on_by.is_empty());
        assert!(!port.to_string().contains("depend"), "{port}");
    }
}
