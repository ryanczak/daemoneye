//! `config show [KEY] [--defaults]` — the effective config, one line per
//! leaf, each marked `file` (the config file sets it) or `default` (M46
//! §3.5). A secret literal is printed as `"<secret>"`, never its value or
//! digest; an `{ env = … }` or `{ file = … }` source prints as written.

use std::fmt;

use toml::Value;

use super::Config;
use super::explain::{explain, key_segments};
use super::schema::secret_paths;

/// One segment of a leaf's path: a table key, or an array element.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Seg {
    Name(String),
    Index(usize),
}

/// One effective value: its path in `Diagnostic`'s rendering
/// (`hosts."web.01".ssh`, `notifications.route[0].sink`), its inline TOML
/// value, and whether the config file sets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShowLine {
    pub path: String,
    pub value: String,
    pub from_file: bool,
}

impl fmt::Display for ShowLine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mark = if self.from_file { "file" } else { "default" };
        write!(f, "{} = {}  # {mark}", self.path, self.value)
    }
}

/// The lines `config show` prints for `cfg`, the effective config checked
/// from `file_text`:
/// - with `key`, every leaf at or under it, defaults included (an unknown
///   key is `explain`'s error; a known key with no value gives no lines);
/// - without `key`, the leaves the file sets — or, with `defaults`, every
///   leaf.
pub fn show_lines(
    cfg: &Config,
    file_text: &str,
    key: Option<&str>,
    defaults: bool,
) -> Result<Vec<ShowLine>, String> {
    let wanted = match key {
        Some(k) => {
            explain(k)?;
            Some(key_segments(k)?)
        }
        None => None,
    };
    let effective =
        Value::try_from(cfg).map_err(|e| format!("rendering the effective config: {e}"))?;
    let file: toml::Table = toml::from_str(file_text).unwrap_or_default();
    let secrets: Vec<Vec<String>> = secret_paths()
        .iter()
        .map(|p| p.split('.').map(str::to_string).collect())
        .collect();
    let mut leaves = Vec::new();
    collect(&effective, &mut Vec::new(), &secrets, &mut leaves);
    Ok(leaves
        .into_iter()
        .filter_map(|(segs, value)| {
            let from_file = in_file(&file, &segs);
            let selected = match &wanted {
                Some(w) => under(&segs, w),
                None => defaults || from_file,
            };
            selected.then(|| ShowLine {
                path: render_path(&segs),
                value,
                from_file,
            })
        })
        .collect())
}

/// What `running` holds for each key waiting for a restart
/// (`config::pending_restart_keys`): every leaf at or under the key as
/// `(path, Some(value))`, the path in `ShowLine` form and a secret masked;
/// a key `running` does not set is `(key, None)`. `running` is the daemon's
/// config, never one re-read from `file_text`.
pub fn running_values(
    running: &Config,
    file_text: &str,
    pending: &[String],
) -> Vec<(String, Option<String>)> {
    let mut out: Vec<(String, Option<String>)> = Vec::new();
    for key in pending {
        match show_lines(running, file_text, Some(key), false) {
            Ok(lines) if lines.is_empty() => out.push((key.clone(), None)),
            Ok(lines) => out.extend(lines.into_iter().map(|l| (l.path, Some(l.value)))),
            // A key the schema cannot address is left out rather than
            // reported as unset.
            Err(_) => {}
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Walk `value` to its leaves. A table steps into each key; an array of
/// tables into each element; a secret path stops the walk (its table is a
/// source, printed whole) and masks a literal.
fn collect(
    value: &Value,
    segs: &mut Vec<Seg>,
    secrets: &[Vec<String>],
    out: &mut Vec<(Vec<Seg>, String)>,
) {
    if !segs.is_empty() && is_secret(segs, secrets) {
        let text = match value {
            Value::String(_) => "\"<secret>\"".to_string(),
            other => inline(other),
        };
        out.push((segs.clone(), text));
        return;
    }
    match value {
        Value::Table(table) => {
            for (k, v) in table {
                segs.push(Seg::Name(k.clone()));
                collect(v, segs, secrets, out);
                segs.pop();
            }
        }
        Value::Array(items) if !items.is_empty() && items.iter().all(Value::is_table) => {
            for (i, v) in items.iter().enumerate() {
                segs.push(Seg::Index(i));
                collect(v, segs, secrets, out);
                segs.pop();
            }
        }
        other => out.push((segs.clone(), inline(other))),
    }
}

/// A value as inline TOML: `9393`, `"60s"`, `["a", "b"]`, `{ env = "X" }`.
fn inline(value: &Value) -> String {
    match value {
        Value::Table(table) => {
            let parts: Vec<String> = table
                .iter()
                .map(|(k, v)| format!("{} = {}", render_name(k), inline(v)))
                .collect();
            if parts.is_empty() {
                "{}".to_string()
            } else {
                format!("{{ {} }}", parts.join(", "))
            }
        }
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(inline).collect();
            format!("[{}]", parts.join(", "))
        }
        other => other.to_string(),
    }
}

/// Whether the leaf's path matches a `secret_paths()` pattern, `*` matching
/// any one segment (a map key or an array element).
fn is_secret(segs: &[Seg], secrets: &[Vec<String>]) -> bool {
    secrets.iter().any(|pattern| {
        pattern.len() == segs.len()
            && pattern.iter().zip(segs).all(|(p, s)| match s {
                Seg::Name(name) => p == "*" || p == name,
                Seg::Index(_) => p == "*",
            })
    })
}

/// Whether the config file itself holds this path.
fn in_file(file: &toml::Table, segs: &[Seg]) -> bool {
    let mut node: Option<&Value> = None;
    for seg in segs {
        node = match (node, seg) {
            (None, Seg::Name(name)) => file.get(name),
            (Some(Value::Table(t)), Seg::Name(name)) => t.get(name),
            (Some(Value::Array(a)), Seg::Index(i)) => a.get(*i),
            _ => None,
        };
        if node.is_none() {
            return false;
        }
    }
    node.is_some()
}

/// Whether the leaf is at or under the wanted key: each wanted segment
/// names the leaf's next name, and an index on it, when given, must equal
/// the leaf's element index (none matches every element).
fn under(segs: &[Seg], wanted: &[(String, Option<usize>)]) -> bool {
    let mut i = 0;
    for (name, index) in wanted {
        match segs.get(i) {
            Some(Seg::Name(n)) if n == name => i += 1,
            _ => return false,
        }
        if let Some(Seg::Index(at)) = segs.get(i) {
            if index.is_some_and(|want| want != *at) {
                return false;
            }
            i += 1;
        } else if index.is_some() {
            return false;
        }
    }
    true
}

/// The path as `Diagnostic` renders a key: dotted, a name that is not a
/// bare TOML key quoted, an element as `[i]`.
fn render_path(segs: &[Seg]) -> String {
    let mut out = String::new();
    for seg in segs {
        match seg {
            Seg::Name(name) => {
                if !out.is_empty() {
                    out.push('.');
                }
                out.push_str(&render_name(name));
            }
            Seg::Index(i) => out.push_str(&format!("[{i}]")),
        }
    }
    out
}

pub(crate) fn render_name(name: &str) -> String {
    let bare = !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if bare {
        name.to_string()
    } else {
        format!("{:?}", name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::check_config_text;

    const BASE: &str =
        "[models.default]\nprovider = \"anthropic\"\nmodel = \"claude-sonnet-4-6\"\n";

    fn lines(text: &str, key: Option<&str>, defaults: bool) -> Vec<ShowLine> {
        let check = check_config_text(std::path::Path::new("config.toml"), text);
        let cfg = check.config.expect("the fixture config has no error");
        show_lines(&cfg, text, key, defaults).expect("show")
    }

    fn line<'a>(lines: &'a [ShowLine], path: &str) -> &'a ShowLine {
        lines
            .iter()
            .find(|l| l.path == path)
            .unwrap_or_else(|| panic!("no line for {path}: {lines:?}"))
    }

    #[test]
    fn marks_file_and_default_leaves() {
        let text = format!("{BASE}[webhook]\nport = 9500\n");
        let all = lines(&text, None, true);
        assert!(line(&all, "webhook.port").from_file);
        assert_eq!(line(&all, "webhook.port").value, "9500");
        assert!(!line(&all, "webhook.bind_addr").from_file);
        let file_only = lines(&text, None, false);
        assert!(file_only.iter().all(|l| l.from_file), "{file_only:?}");
        assert!(file_only.iter().any(|l| l.path == "webhook.port"));
    }

    #[test]
    fn running_values_name_what_the_daemon_runs_for_each_pending_key() {
        let running_text = format!("{BASE}[webhook]\ndedup_window = \"10m\"\n");
        let check = check_config_text(std::path::Path::new("config.toml"), &running_text);
        let running = check.config.expect("the running fixture has no error");
        let file_text = format!("{BASE}[webhook]\ndedup_window = \"60s\"\n");
        let pending = vec!["webhook.dedup_window".to_string()];
        let values = running_values(&running, &file_text, &pending);
        assert_eq!(values.len(), 1, "{values:?}");
        assert_eq!(values[0].0, "webhook.dedup_window");
        let value = values[0].1.as_deref().expect("the running config sets it");
        assert!(
            value.contains("10m"),
            "the running value, not the file's: {value}"
        );
        assert!(running_values(&running, &file_text, &[]).is_empty());
    }

    #[test]
    fn a_duration_in_another_spelling_is_still_from_the_file() {
        let text = format!("{BASE}[webhook]\ndedup_window = \"60s\"\n");
        let all = lines(&text, None, true);
        assert!(line(&all, "webhook.dedup_window").from_file, "{all:?}");
    }

    #[test]
    fn a_literal_secret_is_masked_and_an_env_source_printed() {
        let text = "[models.default]\nprovider = \"anthropic\"\nmodel = \"m\"\napi_key = \"sk-test-literal-XYZ\"\n\
                    [models.other]\nprovider = \"openai\"\nmodel = \"m\"\napi_key = { env = \"OPENAI_API_KEY\" }\n";
        let all = lines(text, None, true);
        for l in &all {
            assert!(!l.value.contains("sk-test-literal-XYZ"), "{l}");
            assert!(!l.value.contains("<secret:"), "{l}");
        }
        assert_eq!(line(&all, "models.default.api_key").value, "\"<secret>\"");
        assert_eq!(
            line(&all, "models.other.api_key").value,
            "{ env = \"OPENAI_API_KEY\" }"
        );
    }

    #[test]
    fn an_array_of_tables_is_indexed_and_selected_by_element() {
        let text = format!(
            "{BASE}[[notifications.route]]\nsink = \"history\"\n[[notifications.route]]\nsink = \"chat_notice\"\n"
        );
        let all = lines(&text, None, false);
        assert_eq!(
            line(&all, "notifications.route[1].sink").value,
            "\"chat_notice\""
        );
        let one = lines(&text, Some("notifications.route[1]"), false);
        assert!(!one.is_empty());
        assert!(
            one.iter()
                .all(|l| l.path.starts_with("notifications.route[1].")),
            "{one:?}"
        );
        let every = lines(&text, Some("notifications.route.sink"), false);
        assert_eq!(every.len(), 2, "{every:?}");
    }

    #[test]
    fn a_key_selects_a_section_or_a_leaf_with_defaults() {
        let section = lines(BASE, Some("webhook"), false);
        assert!(
            section
                .iter()
                .any(|l| l.path == "webhook.port" && !l.from_file)
        );
        assert!(section.iter().all(|l| l.path.starts_with("webhook.")));
        let leaf = lines(BASE, Some("webhook.port"), false);
        assert_eq!(leaf.len(), 1, "{leaf:?}");
        assert_eq!(leaf[0].to_string(), "webhook.port = 9393  # default");
    }

    #[test]
    fn an_unset_option_has_no_line_and_an_unknown_key_is_refused() {
        assert!(lines(BASE, Some("sandbox.script_profile"), false).is_empty());
        let check = check_config_text(std::path::Path::new("config.toml"), BASE);
        let cfg = check.config.expect("config");
        let err = show_lines(&cfg, BASE, Some("webhook.prot"), false).expect_err("unknown");
        assert!(err.contains("port"), "{err}");
    }

    #[test]
    fn a_name_with_a_dot_is_quoted() {
        let text = format!("{BASE}[hosts.\"web.01\"]\nssh = \"me@web01\"\n");
        let all = lines(&text, None, false);
        assert_eq!(line(&all, "hosts.\"web.01\".ssh").value, "\"me@web01\"");
        let selected = lines(&text, Some("hosts.\"web.01\".ssh"), false);
        assert_eq!(selected.len(), 1, "{selected:?}");
    }
}
