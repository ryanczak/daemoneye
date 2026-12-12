//! The merge path for `create_agent` on an existing agent (M48 phase 02,
//! GitHub #24): the current file text plus the given fields in, the
//! candidate text plus the names of the fields that changed out. The
//! candidate is built with `toml_edit`, so keys the call does not give —
//! and every comment and the key order — survive byte-for-byte.

use anyhow::{Context, Result, bail};
use toml_edit::{DocumentMut, Item, Table, value};

use super::ToolPolicy;

/// The fields `create_agent` can set, all optional. `None` = not given:
/// on an existing agent the field keeps its current value.
///
/// Distinguish omitted from given:
/// - `description` / `prompt` / `memory_namespace` are `Option<String>`;
/// - `model` / `sandbox` are `Option<Option<String>>` — the inner `Some("")`
///   clears the key, `None` keeps it;
/// - the lists are `Option<Vec<String>>` — `Some([])` writes an empty list;
/// - `tools_allow` / `tools_deny` set the `[tools]` policy; giving both is
///   refused, `tools_deny = []` removes the policy.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MergeFields {
    pub description: Option<String>,
    pub prompt: Option<String>,
    pub model: Option<Option<String>>,
    pub sandbox: Option<Option<String>>,
    pub memory_namespace: Option<String>,
    pub max_turns: Option<u32>,
    pub auto_approve_read_only: Option<bool>,
    pub auto_approve_scripts: Option<Vec<String>>,
    pub read_namespaces: Option<Vec<String>>,
    pub skills: Option<Vec<String>>,
    pub tools_allow: Option<Vec<String>>,
    pub tools_deny: Option<Vec<String>>,
}

impl MergeFields {
    /// Is any field given? A call that gives nothing on an existing agent
    /// is a no-op ("nothing changed"), not a rewrite.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// The `[tools]` refusals a create and an update share: giving both
/// `tools_allow` and `tools_deny`, or `tools_allow = []` (it would permit no
/// tool).
pub fn check_tools(given: &MergeFields) -> Result<()> {
    if given.tools_allow.is_some() && given.tools_deny.is_some() {
        bail!(
            "give only one of tools_allow and tools_deny: the [tools] policy is either \
             an allow list or a deny list, not both"
        );
    }
    if given.tools_allow.as_ref().is_some_and(|a| a.is_empty()) {
        bail!("tools_allow = [] would permit no tool; omit it or use tools_deny");
    }
    Ok(())
}

/// The `[tools]` policy a new agent gets from the given lists: an allow list,
/// a non-empty deny list, or none (`tools_deny = []` is unrestricted).
pub fn tools_policy(given: &MergeFields) -> Option<ToolPolicy> {
    if let Some(allow) = &given.tools_allow {
        return Some(ToolPolicy {
            allow: Some(allow.clone()),
            deny: None,
        });
    }
    match &given.tools_deny {
        Some(deny) if !deny.is_empty() => Some(ToolPolicy {
            allow: None,
            deny: Some(deny.clone()),
        }),
        _ => None,
    }
}

/// Merge `given` into the current agent file text `current`.
///
/// Returns the candidate text and the names of the fields whose value
/// changed, in the struct's field order. The candidate is *not* validated
/// here beyond parsing — the caller validates it as an `AgentConfig` and
/// applies the same name and namespace checks `save_agent` applies.
pub fn merge(current: &str, given: &MergeFields) -> Result<(String, Vec<&'static str>)> {
    check_tools(given)?;

    let mut doc: DocumentMut = current
        .parse()
        .with_context(|| "the agent's config.toml does not parse".to_string())?;
    let table = doc.as_table_mut();

    let mut changed = Vec::new();
    let set_scalar = |key: &'static str,
                      field: &mut Table,
                      given: Option<String>,
                      blank_clears: bool,
                      changed: &mut Vec<&'static str>| {
        let Some(v) = given else { return };
        if blank_clears && v.is_empty() {
            if field.remove(key).is_some() {
                changed.push(key);
            }
            return;
        }
        let existing = field.get(key).and_then(|i| i.as_str()).unwrap_or("");
        if existing != v {
            replace_or_insert(field, key, v.as_str());
            changed.push(key);
        }
    };

    set_scalar(
        "description",
        table,
        given.description.clone(),
        false,
        &mut changed,
    );
    set_scalar("prompt", table, given.prompt.clone(), false, &mut changed);
    if let Some(m) = &given.model {
        set_scalar("model", table, m.clone(), true, &mut changed);
    }
    if let Some(s) = &given.sandbox {
        set_scalar("sandbox", table, s.clone(), true, &mut changed);
    }
    set_scalar(
        "memory_namespace",
        table,
        given.memory_namespace.clone(),
        false,
        &mut changed,
    );

    if let Some(t) = given.max_turns {
        let existing = table
            .get("max_turns")
            .and_then(|i| i.as_integer())
            .unwrap_or(0);
        if existing != i64::from(t) {
            replace_or_insert(table, "max_turns", i64::from(t));
            changed.push("max_turns");
        }
    }
    if let Some(b) = given.auto_approve_read_only {
        let existing = table
            .get("auto_approve_read_only")
            .and_then(|i| i.as_bool())
            .unwrap_or(false);
        if existing != b {
            replace_or_insert(table, "auto_approve_read_only", b);
            changed.push("auto_approve_read_only");
        }
    }

    for (key, list) in [
        ("auto_approve_scripts", &given.auto_approve_scripts),
        ("read_namespaces", &given.read_namespaces),
        ("skills", &given.skills),
    ] {
        let Some(names) = list else {
            continue;
        };
        let existing: Vec<String> = table
            .get(key)
            .and_then(|i| i.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|v| v.as_str().map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        if existing != *names {
            let mut array = toml_edit::Array::new();
            for name in names {
                array.push(name.as_str());
            }
            replace_or_insert(table, key, array);
            changed.push(key);
        }
    }

    if let Some(allow) = &given.tools_allow {
        if existing_tools_policy_differs(table, Some((allow, true))) {
            replace_tools_table(table, Some((allow, true)));
            changed.push("tools_allow");
        }
    } else if let Some(deny) = &given.tools_deny
        && existing_tools_policy_differs(table, Some((deny, false)))
    {
        replace_tools_table(table, Some((deny, false)));
        changed.push("tools_deny");
    }

    Ok((doc.to_string(), changed))
}

/// Replace the value at `key` in `table`, keeping the old item's decor so a
/// trailing `# comment` survives; insert the key when absent. A list value
/// renders as a TOML array.
fn replace_or_insert<T: Into<toml_edit::Value>>(
    table: &mut Table,
    key: &'static str,
    new_value: T,
) {
    let new_value = new_value.into();
    match table.get_mut(key) {
        Some(item) => match item {
            Item::Value(old) => {
                let mut replacement = new_value;
                *replacement.decor_mut() = old.decor().clone();
                *old = replacement;
            }
            other => *other = Item::Value(new_value),
        },
        None => {
            table.insert(key, Item::Value(new_value));
        }
    }
}

/// Does the file's `[tools]` table differ from the policy `(list, is_allow)`?
/// An absent table counts as unrestricted, i.e. different from any policy.
fn existing_tools_policy_differs(table: &Table, policy: Option<(&[String], bool)>) -> bool {
    let Some((list, is_allow)) = policy else {
        return false;
    };
    let existing = table.get("tools").and_then(|i| i.as_table());
    match existing {
        None => true,
        Some(t) => {
            let field = if is_allow { "allow" } else { "deny" };
            let other_field = if is_allow { "deny" } else { "allow" };
            if t.get(other_field).is_some() {
                return true;
            }
            let existing_list: Vec<String> = t
                .get(field)
                .and_then(|i| i.as_array())
                .map(|a| {
                    a.iter()
                        .filter_map(|v| v.as_str().map(String::from))
                        .collect()
                })
                .unwrap_or_default();
            existing_list != list
        }
    }
}

/// Write the whole `[tools]` table: `(Some((allow, true)))` sets
/// `allow = [...]`, `(Some((deny, false)))` sets `deny = [...]`. An empty
/// deny list removes the table (the agent is unrestricted again); an empty
/// allow list is refused by `merge` before this runs.
fn replace_tools_table(table: &mut Table, policy: Option<(&[String], bool)>) {
    let Some((list, is_allow)) = policy else {
        return;
    };
    let existing_decor = table
        .get("tools")
        .and_then(|i| i.as_table())
        .map(|t| t.decor().clone());
    if !is_allow && list.is_empty() {
        table.remove("tools");
        return;
    }
    let mut new_table = Table::new();
    let field = if is_allow { "allow" } else { "deny" };
    let mut array = toml_edit::Array::new();
    for name in list {
        array.push(name.as_str());
    }
    new_table.insert(field, value(array));
    if let Some(decor) = existing_decor {
        *new_table.decor_mut() = decor;
    }
    table.insert("tools", Item::Table(new_table));
}

#[cfg(test)]
#[path = "edit_tests.rs"]
mod tests;
