//! One config problem: [`Diagnostic`] with a key path, a location and a
//! severity. Every config-only check feeds a list of these (M46 §3.2).

use std::fmt;

/// How bad a config problem is. What refuses a load stays an `Error`;
/// what only annoys stays a `Warning`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Error => "error",
            Severity::Warning => "warning",
        })
    }
}

/// One segment of a [`KeyPath`]: a key or an array index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    Key(String),
    Index(usize),
}

/// A key path into the config, rendered TOML-style: `models.default`,
/// `hosts."web.01".ssh`, `notifications.route[2].sink`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct KeyPath(pub Vec<Segment>);

impl KeyPath {
    pub fn new() -> Self {
        KeyPath(Vec::new())
    }

    pub fn key(mut self, name: &str) -> Self {
        self.0.push(Segment::Key(name.to_string()));
        self
    }

    pub fn index(mut self, i: usize) -> Self {
        self.0.push(Segment::Index(i));
        self
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A bare key is `A–Z a–z 0–9 _ -`; anything else is quoted and escaped
/// the way TOML basic strings are.
fn render_key(name: &str) -> String {
    if !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        name.to_string()
    } else {
        let mut out = String::with_capacity(name.len() + 2);
        out.push('"');
        for c in name.chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\u{8}' => out.push_str("\\b"),
                '\u{9}' => out.push_str("\\t"),
                '\u{c}' => out.push_str("\\f"),
                '\u{d}' => out.push_str("\\r"),
                '\u{a}' => out.push_str("\\n"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
                c => out.push(c),
            }
        }
        out.push('"');
        out
    }
}

impl fmt::Display for KeyPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, segment) in self.0.iter().enumerate() {
            match segment {
                Segment::Key(name) => {
                    if i > 0 {
                        f.write_str(".")?;
                    }
                    f.write_str(&render_key(name))?;
                }
                Segment::Index(n) => write!(f, "[{n}]")?,
            }
        }
        Ok(())
    }
}

/// One config problem, at one place in the file.
#[derive(Debug, Clone)]
pub struct Diagnostic {
    pub severity: Severity,
    pub path: KeyPath,
    pub file: String,
    /// 1-based line and character column, when the key is in the file.
    pub location: Option<(usize, usize)>,
    pub message: String,
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn new(severity: Severity, path: KeyPath, file: &str, message: String) -> Self {
        Diagnostic {
            severity,
            path,
            file: file.to_string(),
            location: None,
            message,
            hint: None,
        }
    }

    pub fn at(mut self, line: usize, col: usize) -> Self {
        self.location = Some((line, col));
        self
    }

    pub fn hint(mut self, hint: &str) -> Self {
        self.hint = Some(hint.to_string());
        self
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file)?;
        if let Some((line, col)) = self.location {
            write!(f, ":{line}:{col}")?;
        }
        write!(f, ": {}", self.severity)?;
        if !self.path.is_empty() {
            write!(f, ": {}: {}", self.path, self.message)?;
        } else {
            write!(f, ": {}", self.message)?;
        }
        if let Some(hint) = &self.hint {
            write!(f, "\n  hint: {hint}")?;
        }
        Ok(())
    }
}

/// The 1-based line and character column of a byte offset in `text`.
pub fn line_col(text: &str, offset: usize) -> (usize, usize) {
    let offset = offset.min(text.len());
    let mut line = 1usize;
    let mut col = 1usize;
    for (i, c) in text.char_indices() {
        if i >= offset {
            break;
        }
        if c == '\n' {
            line += 1;
            col = 1;
        } else {
            col += 1;
        }
    }
    (line, col)
}

/// The deepest segment of `path` that exists in `text`, as a 1-based line
/// and character column. `None` when the first segment is absent or the
/// text does not parse.
pub fn locate(text: &str, path: &KeyPath) -> Option<(usize, usize)> {
    let Some(Segment::Key(_first)) = path.0.first() else {
        return None;
    };
    let parsed = toml::de::DeTable::parse(text).ok()?;
    let mut cur_table: Option<&toml::de::DeTable<'_>> = Some(parsed.get_ref());
    let mut last_value: Option<&toml::Spanned<toml::de::DeValue<'_>>> = None;
    let mut located: Option<std::ops::Range<usize>> = None;
    for segment in &path.0 {
        match segment {
            Segment::Key(name) => {
                let table = cur_table?;
                let Some((key, value)) = table
                    .iter()
                    .find(|(k, _)| k.get_ref().as_ref() == name.as_str())
                else {
                    return located.map(|s| line_col(text, s.start));
                };
                located = Some(key.span());
                last_value = Some(value);
                cur_table = match value.get_ref() {
                    toml::de::DeValue::Table(t) => Some(t),
                    _ => None,
                };
            }
            Segment::Index(i) => {
                let value = last_value?;
                let toml::de::DeValue::Array(array) = value.get_ref() else {
                    break;
                };
                let Some(element) = array.get(*i) else {
                    break;
                };
                located = Some(element.span());
                last_value = Some(element);
                cur_table = match element.get_ref() {
                    toml::de::DeValue::Table(t) => Some(t),
                    _ => None,
                };
            }
        }
    }
    located.map(|s| line_col(text, s.start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_path_renders_toml_style() {
        assert_eq!(
            KeyPath::new().key("models").key("default").to_string(),
            "models.default"
        );
        assert_eq!(
            KeyPath::new()
                .key("hosts")
                .key("web.01")
                .key("ssh")
                .to_string(),
            "hosts.\"web.01\".ssh"
        );
        assert_eq!(
            KeyPath::new()
                .key("notifications")
                .key("route")
                .index(2)
                .key("sink")
                .to_string(),
            "notifications.route[2].sink"
        );
        assert_eq!(
            KeyPath::new().key("a b").key("x\"y").to_string(),
            "\"a b\".\"x\\\"y\""
        );
    }

    #[test]
    fn key_path_is_empty_without_segments() {
        assert!(KeyPath::new().is_empty());
        assert_eq!(KeyPath::new().to_string(), "");
    }

    #[test]
    fn diagnostic_display_names_file_line_and_path() {
        let d = Diagnostic::new(
            Severity::Warning,
            KeyPath::new().key("chat").key("glyphs"),
            "config.toml",
            "bad dialect".to_string(),
        )
        .at(4, 10);
        assert_eq!(
            d.to_string(),
            "config.toml:4:10: warning: chat.glyphs: bad dialect"
        );

        let d = Diagnostic::new(
            Severity::Error,
            KeyPath::new().key("models"),
            "config.toml",
            "empty".to_string(),
        );
        assert_eq!(d.to_string(), "config.toml: error: models: empty");

        let d = Diagnostic::new(
            Severity::Error,
            KeyPath::new(),
            "config.toml",
            "syntax".to_string(),
        )
        .at(3, 1);
        assert_eq!(d.to_string(), "config.toml:3:1: error: syntax");

        let d = Diagnostic::new(
            Severity::Warning,
            KeyPath::new().key("daemon").key("tmux_session"),
            "config.toml",
            "ignored".to_string(),
        )
        .hint("delete the line");
        assert_eq!(
            d.to_string(),
            "config.toml: warning: daemon.tmux_session: ignored\n  hint: delete the line"
        );
    }

    #[test]
    fn locate_finds_the_key_line() {
        let text = "[models.default]\nprovider = \"anthropic\"\n";
        assert_eq!(
            locate(text, &KeyPath::new().key("models").key("default")),
            Some((1, 9))
        );

        let under_header = "top = 1\n[a]\nb = 2\n";
        assert_eq!(
            locate(under_header, &KeyPath::new().key("a").key("b")),
            Some((3, 1))
        );

        let dotted_key = "limits.per_tool = 3\n";
        assert_eq!(
            locate(dotted_key, &KeyPath::new().key("limits").key("per_tool")),
            Some((1, 8))
        );

        let inline = "a = { b = 1 }\n";
        assert_eq!(
            locate(inline, &KeyPath::new().key("a").key("b")),
            Some((1, 7))
        );

        let array = "[[notifications.route]]\nsink = \"history\"\n\n[[notifications.route]]\nsink = \"command\"\ncommand = \"x\"\n";
        assert_eq!(
            locate(
                array,
                &KeyPath::new()
                    .key("notifications")
                    .key("route")
                    .index(1)
                    .key("command")
            ),
            Some((6, 1))
        );

        let both = "[hosts.web]\nssh = \"a\"\n\n[hosts.\"web.01\"]\nssh = \"b\"\n";
        assert_eq!(
            locate(both, &KeyPath::new().key("hosts").key("web.01").key("ssh")),
            Some((5, 1))
        );

        assert_eq!(
            locate(text, &KeyPath::new().key("models").key("missing")),
            Some((1, 2))
        );
        assert_eq!(
            locate(
                "[models.default]\nprovider = 3\n[other]\nx = 1",
                &KeyPath::new().key("webhook")
            ),
            None
        );
        assert_eq!(locate("x = [", &KeyPath::new().key("x")), None);
    }
}
