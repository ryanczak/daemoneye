//! The unknown-key diagnostic: when serde refuses a key `config.toml` sets,
//! name its path, its line and column, and either the closest valid key or
//! the list of valid keys (M46 § 3.1, first bullet).

use super::diagnostic::{Diagnostic, KeyPath, Segment, Severity};

/// Levenshtein distance over chars, hand-written because no dependency
/// besides `toml_edit` and `schemars` is approved.
pub fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let diag = prev;
            prev = row[j + 1];
            row[j + 1] = (diag + usize::from(ca != *cb))
                .min(row[j] + 1)
                .min(prev + 1);
        }
    }
    row[b.len()]
}

/// serde's unknown-field message, split: the refused key and the expected
/// names in serde's order. `None` for any other deserialize error.
pub fn parse_unknown_field(message: &str) -> Option<(String, Vec<String>)> {
    let rest = message.strip_prefix("unknown field `")?;
    let (name, rest) = rest.split_once('`')?;
    let expected = if let Some(list) = rest.strip_prefix(", expected one of ") {
        extract_names(list)
    } else if let Some(list) = rest.strip_prefix(", expected ") {
        extract_names(list)
    } else if rest == ", there are no fields" {
        Vec::new()
    } else {
        return None;
    };
    Some((name.to_string(), expected))
}

/// `` `a`, `b`, `c` `` (or `` `a` or `b` ``) → `["a", "b", "c"]`. Anything
/// else in the tail means the message is not today's serde shape.
fn extract_names(tail: &str) -> Vec<String> {
    let mut parts: Vec<&str> = tail.split(", ").collect();
    if parts.len() == 1
        && let Some((first, second)) = parts[0].split_once(" or ")
    {
        parts = vec![first, second];
    }
    let mut names = Vec::new();
    let mut iter = parts.iter().peekable();
    while let Some(part) = iter.next() {
        let token = if iter.peek().is_none() {
            match part.strip_prefix("or ") {
                Some(last) => last,
                None => *part,
            }
        } else {
            *part
        };
        let Some(name) = token.strip_prefix('`').and_then(|n| n.strip_suffix('`')) else {
            return Vec::new();
        };
        names.push(name.to_string());
    }
    names
}

/// The closest expected name at edit distance ≤ 2, first on a tie.
/// `pub(crate)`: `config explain` reuses it for its did-you-mean.
pub(crate) fn closest_match<'a>(name: &str, expected: &'a [String]) -> Option<&'a str> {
    let mut best: Option<(usize, &str)> = None;
    for candidate in expected {
        let d = edit_distance(name, candidate);
        if d > 2 {
            continue;
        }
        let better = match best {
            None => true,
            Some((bd, _)) => d < bd,
        };
        if better {
            best = Some((d, candidate));
        }
    }
    best.map(|(_, c)| c)
}

/// The `KeyPath` of the key whose span is `span`: the path to the table the
/// key sits in, plus the key itself. Found by walking the parsed table the
/// way `diagnostic::locate` does. `None` when the span matches no key.
fn key_at_path(text: &str, span: std::ops::Range<usize>) -> Option<KeyPath> {
    let parsed = toml::de::DeTable::parse(text).ok()?;
    let mut path = KeyPath::new();
    let mut stack: Vec<(&toml::de::DeTable<'_>, Vec<Segment>)> =
        vec![(parsed.get_ref(), Vec::new())];
    while let Some((table, prefix)) = stack.pop() {
        for (key, value) in table.iter() {
            if key.span() == span {
                path.0 = prefix;
                path.0
                    .push(Segment::Key(key.get_ref().as_ref().to_string()));
                return Some(path);
            }
            let child = match value.get_ref() {
                toml::de::DeValue::Table(t) => t,
                toml::de::DeValue::Array(items) => {
                    for (i, element) in items.iter().enumerate() {
                        if let toml::de::DeValue::Table(t) = element.get_ref() {
                            let mut child_path = prefix.clone();
                            child_path.push(Segment::Key(key.get_ref().as_ref().to_string()));
                            child_path.push(Segment::Index(i));
                            stack.push((t, child_path));
                        }
                    }
                    continue;
                }
                _ => continue,
            };
            let mut child_path = prefix.clone();
            child_path.push(Segment::Key(key.get_ref().as_ref().to_string()));
            stack.push((child, child_path));
        }
    }
    None
}

/// The diagnostic for a deserialize error serde reports as an unknown
/// field: ``unknown key `X` `` at the key's span, with a did-you-mean hint
/// when a valid key is at edit distance ≤ 2, otherwise the valid keys. When
/// the refused key is one phase 01a already reports as removed, `None` —
/// the removed-key diagnostic stands alone.
pub fn unknown_key_diagnostic(
    message: &str,
    span: Option<std::ops::Range<usize>>,
    file: &str,
    text: &str,
) -> Option<Diagnostic> {
    let (name, expected) = parse_unknown_field(message)?;
    let path = span
        .as_ref()
        .and_then(|s| key_at_path(text, s.clone()))
        .unwrap_or_default();
    let mut diagnostic = Diagnostic::new(
        Severity::Error,
        path.clone(),
        file,
        format!("unknown key `{name}`"),
    );
    if let Some(s) = &span {
        let (line, col) = super::diagnostic::line_col(text, s.start);
        diagnostic = diagnostic.at(line, col);
    }
    if let Some(matched) = closest_match(&name, &expected) {
        diagnostic = diagnostic.hint(&format!("did you mean `{matched}`?"));
    } else if !expected.is_empty() {
        let list = expected
            .iter()
            .map(|k| format!("`{k}`"))
            .collect::<Vec<_>>()
            .join(", ");
        diagnostic = diagnostic.hint(&format!("valid keys: {list}"));
    }
    Some(diagnostic)
}

/// The `KeyPath` of the key whose **value**'s span is `span` — the key that
/// holds the bad value serde refused. Walks the parsed table the way
/// `key_at_path` walks it for key spans. `None` when no value's span matches.
fn value_at_path(text: &str, span: std::ops::Range<usize>) -> Option<KeyPath> {
    let parsed = toml::de::DeTable::parse(text).ok()?;
    let mut stack: Vec<(&toml::de::DeTable<'_>, Vec<Segment>)> =
        vec![(parsed.get_ref(), Vec::new())];
    while let Some((table, prefix)) = stack.pop() {
        for (key, value) in table.iter() {
            let mut child_path = prefix.clone();
            child_path.push(Segment::Key(key.get_ref().as_ref().to_string()));
            if value.span() == span {
                // An array-of-tables element's span can equal the
                // array's own span — prefer the element, so a `missing
                // field` inside it names the element.
                if let toml::de::DeValue::Array(items) = value.get_ref()
                    && let Some(i) = items.iter().position(|element| {
                        element.span() == span
                            && matches!(element.get_ref(), toml::de::DeValue::Table(_))
                    })
                {
                    child_path.push(Segment::Index(i));
                }
                let mut path = KeyPath::new();
                path.0 = child_path;
                return Some(path);
            }
            match value.get_ref() {
                toml::de::DeValue::Table(t) => stack.push((t, child_path)),
                toml::de::DeValue::Array(items) => {
                    for (i, element) in items.iter().enumerate() {
                        if let toml::de::DeValue::Table(t) = element.get_ref() {
                            let mut element_path = child_path.clone();
                            element_path.push(Segment::Index(i));
                            if element.span() == span {
                                let mut path = KeyPath::new();
                                path.0 = element_path;
                                return Some(path);
                            }
                            stack.push((t, element_path));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// serde's unknown-variant message, split: the refused value and the valid
/// ones in serde's order. `None` for any other deserialize error.
pub fn parse_unknown_variant(message: &str) -> Option<(String, Vec<String>)> {
    let rest = message.strip_prefix("unknown variant `")?;
    let (name, rest) = rest.split_once('`')?;
    let expected = if let Some(list) = rest.strip_prefix(", expected one of ") {
        extract_names(list)
    } else {
        let list = rest.strip_prefix(", expected ")?;
        extract_names(list)
    };
    if expected.is_empty() {
        return None;
    }
    Some((name.to_string(), expected))
}

/// The diagnostic for a deserialize error at a **value** (a bad enum choice,
/// a wrong type): the key that holds the value names the path, and the
/// line and column are the value's. For an unknown variant the message
/// becomes ``unknown value `X` `` with a did-you-mean hint at edit distance
/// ≤ 2, otherwise the valid values; any other message stays serde's, with
/// no hint. `None` when the span matches no value.
pub fn unknown_value_diagnostic(
    message: &str,
    span: Option<std::ops::Range<usize>>,
    file: &str,
    text: &str,
) -> Option<Diagnostic> {
    let span = span?;
    let path = value_at_path(text, span.clone())?;
    let mut diagnostic = match parse_unknown_variant(message) {
        Some((name, expected)) => {
            let mut d = Diagnostic::new(
                Severity::Error,
                path,
                file,
                format!("unknown value `{name}`"),
            );
            if let Some(matched) = closest_match(&name, &expected) {
                d = d.hint(&format!("did you mean `{matched}`?"));
            } else {
                let list = expected
                    .iter()
                    .map(|k| format!("`{k}`"))
                    .collect::<Vec<_>>()
                    .join(", ");
                d = d.hint(&format!("valid values: {list}"));
            }
            d
        }
        None => Diagnostic::new(Severity::Error, path, file, message.to_string()),
    };
    let (line, col) = super::diagnostic::line_col(text, span.start);
    diagnostic = diagnostic.at(line, col);
    Some(diagnostic)
}

/// `true` when `d` reports the same key a removed-key diagnostic does —
/// removed or renamed: either way the loader already produced the one
/// report for that path, and serde's unknown-field copy must not join it.
pub fn removed_key_covers(d: &Diagnostic, removed: &[Diagnostic]) -> bool {
    !d.path.is_empty()
        && removed.iter().any(|r| {
            r.path == d.path
                && (r.message.contains("was removed in") || r.message.contains("was renamed in"))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_counts_edits() {
        assert_eq!(edit_distance("usr", "user"), 1);
        assert_eq!(edit_distance("per_tun", "per_turn"), 1);
        assert_eq!(edit_distance("abc", "abc"), 0);
        assert_eq!(edit_distance("", "ab"), 2);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
    }

    const BASE: &str = "[models.default]\nprovider = \"anthropic\"\n";

    /// Tables keyed by a user's name: the map itself takes any key, its
    /// entries are strict.
    const NAME_MAPS: &[&[&str]] = &[
        &["models"],
        &["hosts"],
        &["sandbox", "profile"],
        &["mcp", "servers"],
        &["limits", "per_tool"],
    ];

    /// Every table path in `table`, depth first: tables and the elements of
    /// arrays of tables, never a name map's own key level.
    fn table_paths(table: &toml::Table, prefix: &[String], out: &mut Vec<Vec<String>>) {
        for (key, value) in table {
            let mut path = prefix.to_vec();
            path.push(key.clone());
            match value {
                toml::Value::Table(t) => {
                    let is_map = NAME_MAPS
                        .iter()
                        .any(|m| m.iter().map(|s| s.to_string()).eq(path.iter().cloned()));
                    if !is_map {
                        out.push(path.clone());
                    }
                    table_paths(t, &path, out);
                }
                toml::Value::Array(items) => {
                    for (i, item) in items.iter().enumerate() {
                        if let toml::Value::Table(t) = item {
                            let mut element = path.clone();
                            element.push(format!("#{i}"));
                            out.push(element.clone());
                            table_paths(t, &element, out);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn table_at<'a>(table: &'a mut toml::Table, path: &[String]) -> &'a mut toml::Table {
        let mut cur = table;
        let mut i = 0;
        while i < path.len() {
            let value = cur.get_mut(&path[i]).expect("path exists");
            cur = match value {
                toml::Value::Array(items) => {
                    i += 1;
                    let n: usize = path[i].trim_start_matches('#').parse().expect("index");
                    items[n].as_table_mut().expect("array of tables")
                }
                other => other.as_table_mut().expect("table"),
            };
            i += 1;
        }
        cur
    }

    #[test]
    fn every_config_table_refuses_an_unknown_key() {
        let defaults = toml::to_string(&crate::config::Config::default()).expect("serialize");
        let mut fixture: toml::Table = defaults.parse().expect("defaults parse");
        let extra: toml::Table = r#"
            [models.default]
            provider = "anthropic"
            model = "m"

            [hosts.web]
            ssh = "ops@web"

            [sandbox.profile.p]
            network = { proxy = {} }
            cloud = {}

            [mcp.servers.s]
            stdio = { command = "true" }

            [[notifications.route]]
            sink = "history"
        "#
        .parse()
        .expect("extra parses");
        for (key, value) in extra {
            match (fixture.get_mut(&key), value) {
                (Some(toml::Value::Table(have)), toml::Value::Table(add)) => {
                    for (k, v) in add {
                        match (have.get_mut(&k), v) {
                            (Some(toml::Value::Table(h)), toml::Value::Table(a)) => h.extend(a),
                            (_, v) => {
                                have.insert(k, v);
                            }
                        }
                    }
                }
                (_, value) => {
                    fixture.insert(key, value);
                }
            }
        }
        let clean = check(&toml::to_string(&fixture).expect("fixture serializes"));
        let errors: Vec<String> = clean
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.to_string())
            .collect();
        assert!(errors.is_empty(), "the sweep fixture is clean: {errors:?}");

        let mut paths = Vec::new();
        table_paths(&fixture, &[], &mut paths);
        // The sandbox network enum's inner table is not a struct field, so the
        // walk over `fixture` tables cannot reach it — probe it explicitly.
        paths.push(vec![
            "sandbox".to_string(),
            "profile".to_string(),
            "p".to_string(),
            "network".to_string(),
            "proxy".to_string(),
        ]);
        assert!(paths.len() >= 10, "the sweep reaches the tables: {paths:?}");
        let mut accepted = Vec::new();
        for path in &paths {
            let mut probe = fixture.clone();
            table_at(&mut probe, path).insert("zz_unknown_key".into(), toml::Value::Integer(1));
            let out = check(&toml::to_string(&probe).expect("probe serializes"));
            let refused = out.diagnostics.iter().any(|d| {
                d.severity == Severity::Error
                    && (d.path.to_string().ends_with("zz_unknown_key")
                        || d.path.to_string().ends_with("network"))
            });
            if !refused {
                accepted.push(path.join("."));
            }
        }
        assert!(
            accepted.is_empty(),
            "these tables accepted an unknown key: {accepted:?}"
        );
    }

    fn check(text: &str) -> super::super::ConfigCheck {
        super::super::check_config_text(std::path::Path::new("config.toml"), text)
    }

    fn first_error(out: &super::super::ConfigCheck) -> &Diagnostic {
        out.diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .expect("an error diagnostic")
    }

    #[test]
    fn unknown_value_names_its_path_and_closest_value() {
        let text = BASE.to_string() + "[chat]\nglyphs = \"emojii\"\n";
        let out = check(&text);
        let d = first_error(&out);
        assert_eq!(d.path.to_string(), "chat.glyphs", "{:?}", out.diagnostics);
        assert_eq!(d.location, Some((4, 10)), "the value's line and column");
        assert_eq!(d.message, "unknown value `emojii`");
        assert_eq!(d.hint.as_deref(), Some("did you mean `emoji`?"));
        assert!(out.config.is_none());
    }

    #[test]
    fn unknown_value_without_a_close_match_lists_the_valid_values() {
        let text = BASE.to_string() + "[context]\nenvironment = \"qa\"\n";
        let out = check(&text);
        let d = first_error(&out);
        assert_eq!(
            d.path.to_string(),
            "context.environment",
            "{:?}",
            out.diagnostics
        );
        let hint = d.hint.as_deref().expect("a hint");
        assert!(
            hint.starts_with("valid values: "),
            "the hint lists the valid values, got: {hint}"
        );
        for word in ["personal", "development", "staging", "production"] {
            assert!(hint.contains(&format!("`{word}`")), "{word} named: {hint}");
        }
    }

    #[test]
    fn unknown_value_in_a_name_map_entry() {
        let text = BASE.to_string() + "[sandbox.profile.ci]\ncloud = { size = \"huge\" }\n";
        let out = check(&text);
        let d = first_error(&out);
        assert_eq!(
            d.path.to_string(),
            "sandbox.profile.ci.cloud.size",
            "{:?}",
            out.diagnostics
        );
        assert_eq!(d.message, "unknown value `huge`");
    }

    #[test]
    fn a_wrong_type_gets_its_key_path() {
        let text = BASE.to_string() + "[chat]\nglyphs = 3\n";
        let out = check(&text);
        let d = first_error(&out);
        assert_eq!(d.path.to_string(), "chat.glyphs", "{:?}", out.diagnostics);
        assert_eq!(
            d.message, "wanted string or table",
            "serde's message, unchanged"
        );
        assert!(d.hint.is_none(), "no hint for a wrong type");
    }

    #[test]
    fn unknown_key_names_its_path_line_and_closest_key() {
        let text = BASE.to_string() + "[hosts.\"web.01\"]\nssh = \"a\"\nusr = \"b\"\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", out.diagnostics);
        let d = errors[0];
        assert_eq!(d.path.to_string(), "hosts.\"web.01\".usr");
        assert_eq!(d.location, Some((5, 1)), "the line of `usr`");
        assert_eq!(d.message, "unknown key `usr`");
        assert_eq!(d.hint.as_deref(), Some("did you mean `ssh`?"));
    }

    #[test]
    fn unknown_key_without_a_close_match_lists_the_valid_keys() {
        let text = BASE.to_string() + "[limits]\nzzzzzz = 1\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", out.diagnostics);
        let d = errors[0];
        assert_eq!(d.path.to_string(), "limits.zzzzzz");
        let hint = d.hint.as_deref().expect("a hint");
        assert!(
            hint.starts_with("valid keys: "),
            "the hint lists the valid keys, got: {hint}"
        );
        assert!(
            hint.contains("`per_tool_batch`") || hint.contains("`tool_result_chars`"),
            "at least two [limits] fields are named: {hint}"
        );
    }

    #[test]
    fn unknown_top_level_table_is_refused() {
        let text = BASE.to_string() + "[limitz]\nx = 1\n";
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", out.diagnostics);
        let d = errors[0];
        assert_eq!(d.path.to_string(), "limitz");
        assert_eq!(d.hint.as_deref(), Some("did you mean `limits`?"));
        assert!(out.config.is_none());
    }

    #[test]
    fn unknown_key_in_an_inline_table_is_located() {
        let text = "limits = { per_sesion = 3 }\n".to_string() + BASE;
        let out = check(&text);
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", out.diagnostics);
        let d = errors[0];
        assert_eq!(d.path.to_string(), "limits.per_sesion");
        assert_eq!(d.location, Some((1, 12)), "the inline form's position");
    }

    #[test]
    fn a_missing_field_names_its_array_element() {
        let route = "[[notifications.route]]\nsink = \"history\"\n";
        let missing = "[[notifications.route]]\nnames = [\"x\"]\n";
        for (routes, expected) in [
            (format!("{missing}{route}"), "notifications.route[0]"),
            (format!("{route}{missing}"), "notifications.route[1]"),
        ] {
            let out = check(&(BASE.to_string() + &routes));
            let d = first_error(&out);
            assert!(d.message.contains("missing field"), "{:?}", out.diagnostics);
            assert!(
                d.path.to_string().starts_with(expected),
                "expected a path under {expected}: {:?}",
                out.diagnostics
            );
        }
    }

    #[test]
    fn removed_key_is_reported_once() {
        let text = BASE.to_string() + "[webhook]\nseverity_threshold = \"warning\"\n";
        let out = check(&text);
        let hits: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.path.to_string().ends_with("severity_threshold"))
            .collect();
        assert_eq!(hits.len(), 1, "reported once: {:?}", out.diagnostics);
        assert!(hits[0].message.contains("was removed in"));
        let errors = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count();
        assert_eq!(
            errors, 1,
            "one Error in total, no unknown-field copy: {:?}",
            out.diagnostics
        );
        let err = super::super::parse_config_text(std::path::Path::new("config.toml"), &text);
        assert!(
            err.is_err(),
            "parse_config_text still returns the removed-keys error: {out:?}"
        );
    }

    #[test]
    fn parse_unknown_field_reads_serdes_three_shapes() {
        let (name, expected) =
            parse_unknown_field("unknown field `usr`, expected `ssh` or `user`").expect("two");
        assert_eq!(name, "usr");
        assert_eq!(expected, vec!["ssh".to_string(), "user".to_string()]);

        let (name, expected) = parse_unknown_field(
            "unknown field `per_tun`, expected one of `total`, `per_turn`, `per_session`",
        )
        .expect("three");
        assert_eq!(name, "per_tun");
        assert_eq!(
            expected,
            vec![
                "total".to_string(),
                "per_turn".to_string(),
                "per_session".to_string()
            ]
        );

        let (name, expected) =
            parse_unknown_field("unknown field `x`, there are no fields").expect("none");
        assert_eq!(name, "x");
        assert!(expected.is_empty());

        assert!(parse_unknown_field("missing field `sink`").is_none());
    }

    #[test]
    fn parse_unknown_field_refuses_a_malformed_tail() {
        assert!(parse_unknown_field("unknown field `x`, invalid type").is_none());
        assert!(parse_unknown_field("unknown field `x`").is_none());
    }
}
