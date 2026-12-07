//! The one edit path for `config.toml` (M46 §3.5): build a candidate with
//! `toml_edit` keeping comments and order, check it, mask secrets in the
//! diff, and write it atomically. The CLI's `config set/unset` and the AI
//! tools both go through here.

use similar::TextDiff;

use super::diagnostic::{Diagnostic, Severity};
use super::explain::{explain, key_segments};
use super::load::check_config_text;
use super::schema::{ReloadClass, reload_class, secret_paths};

/// One edit: set a key to a value, or unset a key. `key` is a config key in
/// `explain`'s syntax (`webhook.port`, `hosts."web.01".ssh`,
/// `notifications.route[1].sink`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    /// Set `key` to `value` — the text the user typed. It is parsed as one
    /// TOML value when it parses (`9500`, `true`, `"x"`, `["a"]`,
    /// `{ env = "X" }`) and taken as a plain string otherwise (`sre`,
    /// `1h`, `5MiB`).
    Set { key: String, value: String },
    /// Remove `key` — a leaf, a whole table, or one array element.
    Unset { key: String },
}

/// Why an edit is refused.
#[derive(Debug)]
pub enum EditError {
    /// The candidate file fails `check_config_text` with at least one
    /// `Error` diagnostic.
    Refused(Vec<Diagnostic>),
    /// Every other refusal: an invalid key, an index past the end, setting
    /// a table, an absent key, a literal secret.
    Invalid(String),
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            EditError::Invalid(reason) => f.write_str(reason),
            EditError::Refused(errors) => {
                for (i, d) in errors.iter().enumerate() {
                    if i > 0 {
                        writeln!(f)?;
                    }
                    write!(f, "{d}")?;
                }
                Ok(())
            }
        }
    }
}

/// One planned edit: everything a caller needs to show before writing. Its
/// `Debug` never prints the candidate, which may hold the file's literal
/// secrets: only its length, and the masked diff.
pub struct EditPlan {
    /// The new file text.
    pub candidate: String,
    /// A unified diff of the two texts with every secret literal masked;
    /// empty when the edit changes nothing.
    pub diff: String,
    /// Whether the key applies on reload or at the next daemon start, from
    /// `schema::reload_class` (indexes and quotes gone).
    pub reload: ReloadClass,
    /// The candidate's `Warning` diagnostics.
    pub warnings: Vec<Diagnostic>,
}

impl std::fmt::Debug for EditPlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EditPlan")
            .field(
                "candidate",
                &format_args!("<{} bytes>", self.candidate.len()),
            )
            .field("diff", &self.diff)
            .field("reload", &self.reload)
            .field("warnings", &self.warnings)
            .finish()
    }
}

/// Plan an edit against `current_text`: build the candidate with
/// `toml_edit`, check it, and render the masked diff. Writes nothing — the
/// caller writes with [`write_config_atomically`] after showing the plan.
pub fn plan_edit(
    path: &std::path::Path,
    current_text: &str,
    edit: &Edit,
) -> Result<EditPlan, EditError> {
    plan_edit_allowing(path, current_text, edit, None)
}

/// [`plan_edit`] for a `{ file = PATH }` reference whose file is about to
/// be written (`set_config_secret`): the one error that `PATH` cannot be
/// read is not a refusal. The caller re-plans strictly once the file
/// exists, before writing the config.
pub fn plan_edit_with_pending_secret_file(
    path: &std::path::Path,
    current_text: &str,
    edit: &Edit,
    pending_file: &str,
) -> Result<EditPlan, EditError> {
    plan_edit_allowing(path, current_text, edit, Some(pending_file))
}

fn plan_edit_allowing(
    path: &std::path::Path,
    current_text: &str,
    edit: &Edit,
    pending_file: Option<&str>,
) -> Result<EditPlan, EditError> {
    let (key, value) = match edit {
        Edit::Set { key, value } => (key, Some(value.as_str())),
        Edit::Unset { key } => (key, None),
    };
    if let Err(error) = explain(key) {
        return Err(EditError::Invalid(error));
    }
    let segments = key_segments(key).map_err(EditError::Invalid)?;
    let mut document: toml_edit::DocumentMut = current_text
        .parse()
        .map_err(|e| EditError::Invalid(format!("config.toml does not parse: {e}")))?;
    let key_display = path_key_display(&segments);
    match value {
        Some(value) => {
            let parsed = parse_value(value);
            set_value(document.as_table_mut(), &segments, parsed, &key_display)?;
        }
        None => unset_value(document.as_table_mut(), &segments, &key_display)?,
    }
    let candidate = document.to_string();
    refuse_new_secret_literals(current_text, &candidate)?;
    let check = check_config_text(path, &candidate);
    let errors: Vec<Diagnostic> = check
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .filter(|d| {
            pending_file.is_none_or(|file| {
                !d.to_string()
                    .contains(&format!("cannot read secret file `{file}`"))
            })
        })
        .cloned()
        .collect();
    if !errors.is_empty() {
        return Err(EditError::Refused(errors));
    }
    let old = mask_secrets(current_text);
    let new = mask_secrets(&candidate);
    let diff = render_diff(&old, &new);
    let reload = reload_class(&dotted_key(&segments));
    Ok(EditPlan {
        candidate,
        diff,
        reload,
        warnings: check.warnings().cloned().collect(),
    })
}

/// Write `candidate` over `path` atomically, but only when the file on disk
/// still holds `expected_current` — re-read first, refuse otherwise. The
/// temporary file is a sibling named `.<name>.de_tmp` at mode `0600`,
/// fsynced, renamed over the path; the directory is fsynced after.
pub fn write_config_atomically(
    path: &std::path::Path,
    expected_current: &str,
    candidate: &str,
) -> anyhow::Result<()> {
    let on_disk = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => anyhow::bail!("reading {}: {e}", path.display()),
    };
    if on_disk != expected_current {
        anyhow::bail!("config.toml changed since it was read; try again");
    }
    let dir = path.parent().unwrap_or_else(|| std::path::Path::new("."));
    let file_name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "config.toml".to_string());
    let tmp = dir.join(format!(".{file_name}.de_tmp"));
    let result = write_tmp_and_rename(&tmp, path, candidate);
    if result.is_err() {
        std::fs::remove_file(&tmp).ok();
    }
    result
}

fn write_tmp_and_rename(
    tmp: &std::path::Path,
    path: &std::path::Path,
    candidate: &str,
) -> anyhow::Result<()> {
    {
        use std::io::Write;
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(tmp)?;
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
        file.write_all(candidate.as_bytes())?;
        file.sync_all()?;
    }
    std::fs::rename(tmp, path)?;
    if let Ok(dir_handle) =
        std::fs::File::open(path.parent().unwrap_or_else(|| std::path::Path::new(".")))
    {
        dir_handle.sync_all().ok();
    }
    Ok(())
}

/// Parse the value text as one TOML value, falling back to a plain string
/// when it does not parse (`sre`, `1h`, `5MiB`).
fn parse_value(text: &str) -> toml_edit::Value {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return toml_edit::Value::from(text);
    }
    trimmed
        .parse::<toml_edit::Value>()
        .unwrap_or_else(|_| toml_edit::Value::from(text))
}

/// Set the value at `segments`, creating missing parent tables as implicit
/// ones (`hosts.web01.ssh` writes only `[hosts.web01]`). The final value
/// replaces the old one in place — same position, old decor — or is
/// inserted when the file has no value there.
fn set_value(
    table: &mut toml_edit::Table,
    segments: &[(String, Option<usize>)],
    value: toml_edit::Value,
    key_display: &str,
) -> Result<(), EditError> {
    let (name, index) = head(segments)?;
    if segments.len() == 1 {
        let Some(index) = index else {
            return set_leaf(table, name, value, key_display);
        };
        // `route[1] = …`: replace one element of an inline array.
        let Some(array) = table
            .get_mut(name)
            .and_then(toml_edit::Item::as_value_mut)
            .and_then(toml_edit::Value::as_array_mut)
        else {
            return Err(not_an_array_error(key_display));
        };
        let length = array.len();
        let Some(element) = array.get_mut(index) else {
            return Err(index_error(key_display, index, length));
        };
        replace_inline_value(element, value);
        return Ok(());
    }
    let item = table.entry(name).or_insert_with(|| {
        let mut parent = toml_edit::Table::new();
        parent.set_implicit(true);
        toml_edit::Item::Table(parent)
    });
    step_into(item, segments, value, key_display)
}

/// Step one level down from `item` with the rest of `segments`.
fn step_into(
    item: &mut toml_edit::Item,
    segments: &[(String, Option<usize>)],
    value: toml_edit::Value,
    key_display: &str,
) -> Result<(), EditError> {
    let (_name, index) = head(segments)?;
    if let Some(index) = index {
        return match item {
            toml_edit::Item::ArrayOfTables(array) => {
                let length = array.len();
                let Some(element) = array.get_mut(index) else {
                    return Err(index_error(key_display, index, length));
                };
                set_value(element, &segments[1..], value, key_display)
            }
            toml_edit::Item::Value(toml_edit::Value::Array(array)) => {
                let element = inline_element(array, index, key_display)?;
                set_into_inline(element, &segments[1..], value, key_display)
            }
            _ => Err(not_an_array_error(key_display)),
        };
    }
    match item {
        toml_edit::Item::Table(t) => set_value(t, &segments[1..], value, key_display),
        toml_edit::Item::Value(toml_edit::Value::InlineTable(inline)) => {
            set_into_inline(inline, &segments[1..], value, key_display)
        }
        _ => Err(EditError::Invalid(format!(
            "`{key_display}` is a value, not a table, so it has no `{}` key",
            segments[1].0
        ))),
    }
}

/// Set a leaf: a key of a standard table. A key the file holds as a
/// standard table or an array of tables is refused — set its keys one by
/// one. An inline-table value is replaced whole.
fn set_leaf(
    table: &mut toml_edit::Table,
    name: &str,
    value: toml_edit::Value,
    key_display: &str,
) -> Result<(), EditError> {
    match table.get_mut(name) {
        Some(existing) => {
            if existing.as_table().is_some() {
                return Err(table_refusal(key_display));
            }
            if existing.as_array_of_tables().is_some() {
                return Err(not_an_array_index_error(key_display));
            }
            replace_value(existing, value);
            Ok(())
        }
        None => {
            table.insert(name, toml_edit::value(value));
            Ok(())
        }
    }
}

/// Set a key inside an inline table (`provider = { openai = { … } }`),
/// creating missing inline parents on the way.
fn set_into_inline(
    table: &mut toml_edit::InlineTable,
    segments: &[(String, Option<usize>)],
    value: toml_edit::Value,
    key_display: &str,
) -> Result<(), EditError> {
    let (name, index) = head(segments)?;
    if segments.len() == 1 {
        let Some(index) = index else {
            return match table.get_mut(name) {
                Some(existing) if existing.is_inline_table() => Err(table_refusal(key_display)),
                Some(existing) => {
                    replace_inline_value(existing, value);
                    Ok(())
                }
                None => {
                    table.insert(name, value);
                    Ok(())
                }
            };
        };
        let Some(array) = table.get_mut(name).and_then(|i| i.as_array_mut()) else {
            return Err(not_an_array_error(key_display));
        };
        let Some(element) = array.get_mut(index) else {
            return Err(index_error(key_display, index, array.len()));
        };
        replace_inline_value(element, value);
        return Ok(());
    }
    if let Some(index) = index {
        let Some(array) = table.get_mut(name).and_then(|i| i.as_array_mut()) else {
            return Err(not_an_array_error(key_display));
        };
        let Some(element) = array.get_mut(index) else {
            return Err(index_error(key_display, index, array.len()));
        };
        let Some(element_table) = element.as_inline_table_mut() else {
            return Err(EditError::Invalid(format!(
                "`{key_display}[{index}]` is a value, not a table"
            )));
        };
        return set_into_inline(element_table, &segments[1..], value, key_display);
    }
    let child = table.get_or_insert(name, toml_edit::InlineTable::new());
    let Some(child_table) = child.as_inline_table_mut() else {
        return Err(EditError::Invalid(format!(
            "`{key_display}` is a value, not a table"
        )));
    };
    set_into_inline(child_table, &segments[1..], value, key_display)
}

/// Replace a value inside an inline table's `Value` slot, keeping its
/// decor so a trailing `# comment` survives.
fn replace_inline_value(slot: &mut toml_edit::Value, value: toml_edit::Value) {
    let mut new_value = value;
    *new_value.decor_mut() = slot.decor().clone();
    *slot = new_value;
}

/// Replace the value inside an existing item, keeping its position and
/// decor so a trailing `# comment` survives.
fn replace_value(item: &mut toml_edit::Item, value: toml_edit::Value) {
    match item {
        toml_edit::Item::Value(old) => replace_inline_value(old, value),
        other => *other = toml_edit::value(value),
    }
}

/// Remove the value, table or array element at `segments`.
fn unset_value(
    table: &mut toml_edit::Table,
    segments: &[(String, Option<usize>)],
    key_display: &str,
) -> Result<(), EditError> {
    let (name, index) = head(segments)?;
    if segments.len() == 1 {
        let Some(index) = index else {
            if table.remove(name).is_none() {
                return Err(not_set_error(key_display));
            }
            return Ok(());
        };
        let Some(item) = table.get_mut(name) else {
            return Err(not_set_error(key_display));
        };
        return match item {
            toml_edit::Item::ArrayOfTables(array) if index < array.len() => {
                array.remove(index);
                Ok(())
            }
            toml_edit::Item::ArrayOfTables(array) => {
                Err(index_error(key_display, index, array.len()))
            }
            toml_edit::Item::Value(toml_edit::Value::Array(array)) if index < array.len() => {
                array.remove(index);
                Ok(())
            }
            toml_edit::Item::Value(toml_edit::Value::Array(array)) => {
                Err(index_error(key_display, index, array.len()))
            }
            _ => Err(not_an_array_error(key_display)),
        };
    }
    let Some(item) = table.get_mut(name) else {
        return Err(not_set_error(key_display));
    };
    if let Some(index) = index {
        return match item {
            toml_edit::Item::ArrayOfTables(array) => {
                let length = array.len();
                let Some(element) = array.get_mut(index) else {
                    return Err(index_error(key_display, index, length));
                };
                unset_value(element, &segments[1..], key_display)
            }
            toml_edit::Item::Value(toml_edit::Value::Array(array)) => {
                let element = inline_element(array, index, key_display)?;
                unset_into_inline(element, &segments[1..], key_display)
            }
            _ => Err(not_an_array_error(key_display)),
        };
    }
    match item {
        toml_edit::Item::Table(t) => unset_value(t, &segments[1..], key_display),
        toml_edit::Item::Value(toml_edit::Value::InlineTable(inline)) => {
            unset_into_inline(inline, &segments[1..], key_display)
        }
        _ => Err(not_set_error(key_display)),
    }
}

/// Remove a key from an inline table, or step deeper into one.
fn unset_into_inline(
    table: &mut toml_edit::InlineTable,
    segments: &[(String, Option<usize>)],
    key_display: &str,
) -> Result<(), EditError> {
    let (name, index) = head(segments)?;
    if segments.len() == 1 {
        let Some(index) = index else {
            if table.remove(name).is_none() {
                return Err(not_set_error(key_display));
            }
            return Ok(());
        };
        let Some(array) = table.get_mut(name).and_then(|i| i.as_array_mut()) else {
            return Err(not_an_array_error(key_display));
        };
        if index >= array.len() {
            return Err(index_error(key_display, index, array.len()));
        }
        array.remove(index);
        return Ok(());
    }
    let Some(index) = index else {
        let Some(child) = table.get_mut(name) else {
            return Err(not_set_error(key_display));
        };
        let Some(child_table) = child.as_inline_table_mut() else {
            return Err(not_set_error(key_display));
        };
        return unset_into_inline(child_table, &segments[1..], key_display);
    };
    let Some(array) = table.get_mut(name).and_then(|i| i.as_array_mut()) else {
        return Err(not_an_array_error(key_display));
    };
    let Some(element) = array.get_mut(index) else {
        return Err(index_error(key_display, index, array.len()));
    };
    let Some(element_table) = element.as_inline_table_mut() else {
        return Err(not_set_error(key_display));
    };
    unset_into_inline(element_table, &segments[1..], key_display)
}

/// The first segment as `(name, index)`.
fn head(segments: &[(String, Option<usize>)]) -> Result<(&str, Option<usize>), EditError> {
    segments
        .first()
        .map(|(name, index)| (name.as_str(), *index))
        .ok_or_else(|| EditError::Invalid("no key given".to_string()))
}

/// Element `index` of an inline array, as the inline table it must be
/// (`route = [{ sink = "history" }, …]`).
fn inline_element<'a>(
    array: &'a mut toml_edit::Array,
    index: usize,
    key_display: &str,
) -> Result<&'a mut toml_edit::InlineTable, EditError> {
    let length = array.len();
    match array.get_mut(index) {
        None => Err(index_error(key_display, index, length)),
        Some(element) => element.as_inline_table_mut().ok_or_else(|| {
            EditError::Invalid(format!("`{key_display}[{index}]` is a value, not a table"))
        }),
    }
}

fn table_refusal(key_display: &str) -> EditError {
    EditError::Invalid(format!(
        "`{key_display}` is a table in config.toml — set its keys one by one"
    ))
}

fn not_an_array_error(key_display: &str) -> EditError {
    EditError::Invalid(format!(
        "`{key_display}` names no array in config.toml, so it takes no `[n]` index"
    ))
}

fn not_an_array_index_error(key_display: &str) -> EditError {
    EditError::Invalid(format!(
        "`{key_display}` is an array of tables in config.toml — set an element's key, e.g. `{key_display}[0].sink`"
    ))
}

fn not_set_error(key_display: &str) -> EditError {
    EditError::Invalid(format!("`{key_display}` is not set in config.toml"))
}

fn index_error(key_display: &str, index: usize, length: usize) -> EditError {
    EditError::Invalid(format!(
        "`{key_display}[{index}]` is past the end — the array holds {length}"
    ))
}

/// The key as `Diagnostic` renders a path: dotted, a non-bare name quoted,
/// an element as `[i]`.
fn path_key_display(segments: &[(String, Option<usize>)]) -> String {
    let mut out = String::new();
    for (name, index) in segments {
        if !out.is_empty() {
            out.push('.');
        }
        out.push_str(&render_name(name));
        if let Some(i) = index {
            out.push_str(&format!("[{i}]"));
        }
    }
    out
}

fn render_name(name: &str) -> String {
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

/// The key as `schema::reload_class` reads it: the segment names only, no
/// indexes and no quotes — the schema walk follows map keys, not elements.
fn dotted_key(segments: &[(String, Option<usize>)]) -> String {
    segments
        .iter()
        .map(|(name, _)| name.as_str())
        .collect::<Vec<&str>>()
        .join(".")
}

/// The secret paths as segment lists, `*` matching any one segment (a map
/// key or an array element) — the matching `show.rs` does.
fn secret_patterns() -> Vec<Vec<String>> {
    secret_paths()
        .iter()
        .map(|p| p.split('.').map(str::to_string).collect())
        .collect()
}

/// One step of a path inside a parsed document: a table key, or an array
/// element. Paths stay segment lists — a name may itself contain a `.`
/// (`models."gpt-4.1"`), so they are never joined and split again.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PathSeg {
    Key(String),
    Element(usize),
}

fn at_secret(path: &[PathSeg], patterns: &[Vec<String>]) -> bool {
    patterns.iter().any(|pattern| {
        pattern.len() == path.len()
            && pattern.iter().zip(path).all(|(p, seg)| match seg {
                PathSeg::Key(name) => p == "*" || p == name,
                PathSeg::Element(_) => p == "*",
            })
    })
}

/// Call `f` on every string literal sitting at a secret path in `table`,
/// with its path. Walks standard, inline and array-of-tables tables, and
/// inline arrays.
fn visit_secret_literals(
    table: &mut dyn toml_edit::TableLike,
    path: &mut Vec<PathSeg>,
    patterns: &[Vec<String>],
    f: &mut dyn FnMut(&[PathSeg], &mut toml_edit::Value),
) {
    let keys: Vec<String> = table.iter().map(|(k, _)| k.to_string()).collect();
    for key in keys {
        let Some(item) = table.get_mut(&key) else {
            continue;
        };
        path.push(PathSeg::Key(key));
        match item {
            toml_edit::Item::Table(t) => visit_secret_literals(t, path, patterns, f),
            toml_edit::Item::ArrayOfTables(array) => {
                for (i, element) in array.iter_mut().enumerate() {
                    path.push(PathSeg::Element(i));
                    visit_secret_literals(element, path, patterns, f);
                    path.pop();
                }
            }
            toml_edit::Item::Value(value) => visit_value(value, path, patterns, f),
            toml_edit::Item::None => {}
        }
        path.pop();
    }
}

fn visit_value(
    value: &mut toml_edit::Value,
    path: &mut Vec<PathSeg>,
    patterns: &[Vec<String>],
    f: &mut dyn FnMut(&[PathSeg], &mut toml_edit::Value),
) {
    match value {
        toml_edit::Value::String(_) if at_secret(path, patterns) => f(path, value),
        toml_edit::Value::InlineTable(inline) => visit_secret_literals(inline, path, patterns, f),
        toml_edit::Value::Array(array) => {
            for (i, element) in array.iter_mut().enumerate() {
                path.push(PathSeg::Element(i));
                visit_value(element, path, patterns, f);
                path.pop();
            }
        }
        _ => {}
    }
}

/// Every secret literal in `text`, as `(path, value)`.
fn secret_literals(text: &str, patterns: &[Vec<String>]) -> Vec<(Vec<PathSeg>, String)> {
    let Ok(mut doc) = text.parse::<toml_edit::DocumentMut>() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    visit_secret_literals(
        doc.as_table_mut(),
        &mut Vec::new(),
        patterns,
        &mut |path, value| {
            if let Some(text) = value.as_str() {
                out.push((path.to_vec(), text.to_string()));
            }
        },
    );
    out
}

/// Refuse a candidate that holds a string literal at a secret path unless
/// the current file holds the same literal at the same path. The `{ env }`
/// and `{ file }` forms pass.
fn refuse_new_secret_literals(current_text: &str, candidate: &str) -> Result<(), EditError> {
    let patterns = secret_patterns();
    let current = secret_literals(current_text, &patterns);
    let new_literal = secret_literals(candidate, &patterns)
        .into_iter()
        .any(|literal| !current.contains(&literal));
    if new_literal {
        return Err(EditError::Invalid(
            "a secret is never set as a literal: use `{ env = \"NAME\" }` or `{ file = \"PATH\" }`"
                .to_string(),
        ));
    }
    Ok(())
}

/// `text` as an approval panel may show it: every literal at a secret path
/// masked as `"<secret>"`, then the masking filter over the whole text.
pub fn masked_text(text: &str) -> String {
    crate::ai::mask_sensitive(&mask_secrets(text))
}

/// Mask every string literal at a secret path in `text` with
/// `"<secret>"`, by editing a parsed copy with `toml_edit`. The value's
/// decor is kept, so a trailing comment still shows in the diff.
fn mask_secrets(text: &str) -> String {
    let patterns = secret_patterns();
    let Ok(mut doc) = text.parse::<toml_edit::DocumentMut>() else {
        return text.to_string();
    };
    visit_secret_literals(
        doc.as_table_mut(),
        &mut Vec::new(),
        &patterns,
        &mut |_, value| replace_inline_value(value, toml_edit::Value::from("<secret>")),
    );
    doc.to_string()
}

/// A unified diff of the two texts; empty when they are the same.
fn render_diff(old: &str, new: &str) -> String {
    if old == new {
        return String::new();
    }
    TextDiff::from_lines(old, new)
        .unified_diff()
        .context_radius(3)
        .header("config.toml (current)", "config.toml (candidate)")
        .to_string()
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
