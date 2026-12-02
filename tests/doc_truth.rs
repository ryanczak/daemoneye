//! Repo-hygiene gates over the project's prose documentation. Three kinds:
//!
//! - **Retired claims** — strings that stopped being true and must not come
//!   back (originally the memory-index claims that FTS5 search invalidated).
//! - **Required claims** — facts that must stay documented, checked against the
//!   *durable* part of each doc so a mention surviving only in a transient
//!   milestone section does not count.
//! - **Structural** — `CLAUDE.md`'s AI-tools table is cross-referenced against
//!   the real `TOOLS` table, so it cannot silently fall behind the code.

use std::path::{Path, PathBuf};

/// (doc path relative to the repo root, forbidden substring, why it is wrong)
const RETIRED_CLAIMS: &[(&str, &str, &str)] = &[
    (
        "docs/architecture.md",
        "grep fallback",
        "there is no grep fallback for recall; src/search.rs backs search_repository",
    ),
    (
        "docs/architecture.md",
        "currently a **stub**",
        "src/memory/index.rs is a real FTS5 index",
    ),
    (
        "CLAUDE.md",
        "grep scan in `src/search.rs`. Un-stubbing",
        "the index is no longer a stub",
    ),
    (
        "CLAUDE.md",
        "returns an empty `Vec`",
        "fts5_search returns BM25-ranked hits",
    ),
    (
        "README.md",
        "grep fallback",
        "there is no grep fallback for recall; fts5_search returns BM25-ranked hits",
    ),
    (
        "README.md",
        "migrate.rs",
        "src/memory/migrate.rs does not exist; the module is index.rs / review.rs / tags.rs",
    ),
];

/// Tools removed from the tool surface in earlier M22 phases whose names must
/// not reappear in the seeded prompt assets — a prompt that names a tool that
/// dispatches to nothing teaches the model to make dead calls.
const RETIRED_TOOL_NAMES: &[&str] = &[
    "list_panes",
    "read_pane",
    "find_in_panes",
    "watch_pane",
    "tmux_control",
    "close_background_window",
    "get_terminal_context",
];

/// The prompt assets, read with `include_str!` so the gate sees the same bytes
/// that get seeded, not a file located at runtime.
const SRE_PROMPT_ASSET: &str = include_str!("../assets/prompts/sre.toml");
const GHOST_SHELL_ASSET: &str = include_str!("../assets/prompts/ghost-shell.txt");

#[test]
fn prompt_assets_name_no_retired_tools() {
    use daemoneye::ai::tools::TOOLS;

    for asset in [SRE_PROMPT_ASSET, GHOST_SHELL_ASSET] {
        for name in RETIRED_TOOL_NAMES {
            if asset.contains(name) {
                let asset_name = if std::ptr::eq(asset, SRE_PROMPT_ASSET) {
                    "assets/prompts/sre.toml"
                } else {
                    "assets/prompts/ghost-shell.txt"
                };
                panic!(
                    "{asset_name} names retired tool `{name}` — it was removed \
                     from `TOOLS`, so a model following that instruction makes a \
                     call that dispatches to nothing. Reword the prose to the \
                     surviving surface instead of restoring the name."
                );
            }
        }
    }

    // `### \`<name>\`` headings in sre.toml may name two tools separated by
    // ` / `; every named tool must still be live.
    let mut problems = Vec::new();
    for heading in SRE_PROMPT_ASSET
        .lines()
        .filter_map(|l| l.strip_prefix("### `"))
    {
        let Some(end) = heading.find('`') else {
            continue;
        };
        for name in heading[..end].split(" / ") {
            let name = name.trim();
            if !TOOLS.iter().any(|t| t.name == name) {
                problems.push(format!("`{name}` (heading {heading:?})"));
            }
        }
    }
    assert!(
        problems.is_empty(),
        "sre.toml documents tools that are not in TOOLS: {}",
        problems.join(", ")
    );
}

/// (doc path relative to the repo root, required substring, why it must be documented)
///
/// Checked against the **durable** part of each doc: for `docs/architecture.md`
/// everything before the milestone roadmap, because that section is rewritten
/// every milestone and a claim living only there disappears on the next close.
const REQUIRED_CLAIMS: &[(&str, &str, &str)] = &[
    (
        "CLAUDE.md",
        "daemoneye reindex",
        "the operator entry point to reconcile_index() must stay documented",
    ),
    (
        "docs/architecture.md",
        "daemoneye reindex",
        "the operator entry point to reconcile_index() must stay documented",
    ),
    (
        "README.md",
        "daemoneye reindex",
        "the operator entry point to reconcile_index() must stay documented",
    ),
    (
        "README.md",
        "daemoneye audit-prompts",
        "audit-prompts is a shipped subcommand and went undocumented for four milestones",
    ),
    (
        "README.md",
        "daemoneye reload",
        "reload is a shipped subcommand and the operator's path to applying a config edit without a restart",
    ),
];

/// The heading that opens the AI-tools table in `CLAUDE.md`.
const TOOLS_HEADING: &str = "### Current AI tools";

/// The heading that begins the transient part of `docs/architecture.md`.
const ROADMAP_HEADING: &str = "## 5. Milestone roadmap";

fn durable_part(doc: &str, text: &str) -> String {
    if doc == "docs/architecture.md" {
        match text.find(ROADMAP_HEADING) {
            Some(i) => text[..i].to_string(),
            None => panic!("{doc} no longer contains {ROADMAP_HEADING:?}"),
        }
    } else {
        text.to_string()
    }
}

#[test]
fn docs_document_the_reindex_command() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut missing = Vec::new();
    for (doc, phrase, why) in REQUIRED_CLAIMS {
        let path = root.join(doc);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
        if !durable_part(doc, &text).contains(phrase) {
            missing.push(format!("{doc}: missing {phrase:?} — {why}"));
        }
    }
    assert!(
        missing.is_empty(),
        "docs no longer document these:\n{}",
        missing.join("\n")
    );
}

#[test]
fn docs_do_not_carry_retired_index_claims() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut findings = Vec::new();
    for (doc, phrase, why) in RETIRED_CLAIMS {
        let path = root.join(doc);
        let text = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("reading {}: {e}", path.display()));
        if text.contains(phrase) {
            findings.push(format!("{doc}: retired claim {phrase:?} — {why}"));
        }
    }
    assert!(
        findings.is_empty(),
        "retired index claims are back in the docs:\n{}",
        findings.join("\n")
    );
}

// ---------------------------------------------------------------------------
// CLAUDE.md § "Current AI tools" must mirror the real `TOOLS` table
// ---------------------------------------------------------------------------
//
// This drifted twice: the table sat nine tools behind the code, and it grouped
// `write_script / read_script / …` into one row when the write side is core and
// the read side is deferred — a shape that cannot express the truth.
//
// The check links against `daemoneye::ai::tools::TOOLS` rather than parsing
// `defs.rs`, so the code side of the comparison cannot itself go stale.

/// The section of `CLAUDE.md` between the tools heading and the next `## `.
fn tools_section(text: &str) -> &str {
    let start = text
        .find(TOOLS_HEADING)
        .unwrap_or_else(|| panic!("CLAUDE.md no longer contains {TOOLS_HEADING:?}"));
    let rest = &text[start + TOOLS_HEADING.len()..];
    match rest.find("\n## ") {
        Some(i) => &rest[..i],
        None => rest,
    }
}

/// `(tool name, Loaded cell)` for every table row. The Loaded cell is unwrapped
/// from any `**bold**` emphasis so `**agents**` and `core` compare alike.
fn documented_tools(section: &str) -> Vec<(String, String)> {
    section
        .lines()
        .filter(|l| l.starts_with("| `"))
        .filter_map(|l| {
            let cells: Vec<&str> = l.split('|').collect();
            // ["", " `name` ", " loaded ", " description ", ""]
            if cells.len() < 4 {
                return None;
            }
            let name = cells[1].trim().trim_matches('`').to_string();
            let loaded = cells[2].trim().trim_matches('*').trim().to_string();
            Some((name, loaded))
        })
        .collect()
}

#[test]
fn claude_md_tools_table_matches_the_code() {
    use daemoneye::ai::tools::TOOLS;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("CLAUDE.md")).expect("reading CLAUDE.md");
    let section = tools_section(&text);
    let documented = documented_tools(section);

    let mut problems = Vec::new();

    // Duplicate rows would let a wrong row hide behind a right one.
    let mut seen = std::collections::BTreeSet::new();
    for (name, _) in &documented {
        if !seen.insert(name.clone()) {
            problems.push(format!("{name}: listed more than once"));
        }
    }

    let documented: std::collections::BTreeMap<_, _> = documented.into_iter().collect();
    let actual: std::collections::BTreeMap<String, String> = TOOLS
        .iter()
        .map(|t| {
            (
                t.name.to_string(),
                t.deferred_group.unwrap_or("core").to_string(),
            )
        })
        .collect();

    for (name, group) in &actual {
        match documented.get(name) {
            None => problems.push(format!(
                "{name}: in TOOLS but missing from the CLAUDE.md table (Loaded = {group})"
            )),
            Some(doc_group) if doc_group != group => problems.push(format!(
                "{name}: table says Loaded = {doc_group:?}, code says {group:?}"
            )),
            Some(_) => {}
        }
    }
    for name in documented.keys() {
        if !actual.contains_key(name) {
            problems.push(format!(
                "{name}: in the CLAUDE.md table but not in TOOLS — renamed or removed?"
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "CLAUDE.md § \"Current AI tools\" is out of sync with src/ai/tools/defs.rs:\n{}\n\
         \nThe table must list every tool with a Loaded value matching \
         ToolDef.deferred_group (`core` for None, else the group name).",
        problems.join("\n")
    );
}

#[test]
fn claude_md_tools_table_counts_are_accurate() {
    use daemoneye::ai::tools::TOOLS;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("CLAUDE.md")).expect("reading CLAUDE.md");
    let section = tools_section(&text);

    let total = TOOLS.len();
    let core = TOOLS.iter().filter(|t| t.deferred_group.is_none()).count();
    let deferred = total - core;

    // The prose above the table states these three numbers. A stale count is
    // the exact defect that put "six built-in knowledge memory files" in the
    // README while seven were seeded.
    let expected = format!("**{total} tools: {core} core + {deferred} deferred.**");
    assert!(
        section.contains(&expected),
        "CLAUDE.md § \"Current AI tools\" must state the real counts.\n\
         expected to find: {expected}\n\
         TOOLS currently holds {total} tools ({core} core, {deferred} deferred)."
    );
}

// ---------------------------------------------------------------------------
// README.md § "AI tools" must mirror the real `TOOLS` table too
// ---------------------------------------------------------------------------
//
// `CLAUDE.md`'s table has been gated since M11; the README's has not, and it
// drifted three tools and a whole milestone behind (33/24 while the code held
// 36/27) before anyone noticed. Same comparison, different table shape: the
// README splits Core and Deferred into two tables, puts the deferred tools
// inside a group row, and marks approval-gated tools with a `⚠`.

/// The heading that opens the AI-tools tables in `README.md`.
const README_TOOLS_HEADING: &str = "## AI tools";

/// The section of `README.md` between the AI-tools heading and the next `## `.
fn readme_tools_section(text: &str) -> &str {
    let start = text
        .find(README_TOOLS_HEADING)
        .unwrap_or_else(|| panic!("README.md no longer contains {README_TOOLS_HEADING:?}"));
    let rest = &text[start + README_TOOLS_HEADING.len()..];
    match rest.find("\n## ") {
        Some(i) => &rest[..i],
        None => rest,
    }
}

/// Every `` `backticked` `` identifier in a string, in order.
fn backticked(s: &str) -> Vec<String> {
    s.split('`')
        .skip(1)
        .step_by(2)
        .map(|t| t.trim().to_string())
        .collect()
}

/// `(tool name, group)` for every tool the README documents. `group` is `core`
/// for rows in the Core table, else the deferred group's name — the same shape
/// `documented_tools` returns for `CLAUDE.md`, so the two can be compared to
/// `TOOLS` the same way.
fn readme_documented_tools(section: &str) -> Vec<(String, String)> {
    let (core_part, deferred_part) = match section.find("### Deferred") {
        Some(i) => (&section[..i], &section[i..]),
        None => panic!("README.md § \"AI tools\" no longer has a \"### Deferred\" table"),
    };

    let mut out: Vec<(String, String)> = core_part
        .lines()
        .filter(|l| l.starts_with("| `"))
        .filter_map(|l| Some((backticked(l).first()?.clone(), "core".to_string())))
        .collect();

    // Deferred rows are `| `group` | `tool` ⚠, `tool`, … |` — the first
    // backticked token is the group, the rest are its tools.
    for line in deferred_part.lines().filter(|l| l.starts_with("| `")) {
        let names = backticked(line);
        let Some((group, tools)) = names.split_first() else {
            continue;
        };
        for tool in tools {
            out.push((tool.clone(), group.clone()));
        }
    }
    out
}

#[test]
fn readme_tools_tables_match_the_code() {
    use daemoneye::ai::tools::TOOLS;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("README.md")).expect("reading README.md");
    let documented: std::collections::BTreeMap<String, String> =
        readme_documented_tools(readme_tools_section(&text))
            .into_iter()
            .collect();

    let actual: std::collections::BTreeMap<String, String> = TOOLS
        .iter()
        .map(|t| {
            (
                t.name.to_string(),
                t.deferred_group.unwrap_or("core").to_string(),
            )
        })
        .collect();

    let mut problems = Vec::new();
    for (name, group) in &actual {
        match documented.get(name) {
            None => problems.push(format!(
                "{name}: in TOOLS but missing from the README tables (belongs in {group})"
            )),
            Some(doc_group) if doc_group != group => problems.push(format!(
                "{name}: README lists it under {doc_group}, TOOLS says {group}"
            )),
            Some(_) => {}
        }
    }
    for name in documented.keys() {
        if !actual.contains_key(name) {
            problems.push(format!(
                "{name}: in the README tables but not in TOOLS — renamed or removed?"
            ));
        }
    }

    assert!(
        problems.is_empty(),
        "README.md § \"AI tools\" no longer mirrors `TOOLS`:\n{}\n\n\
         Core-table rows are core; a tool listed in a Deferred group row must \
         match that tool's ToolDef.deferred_group.",
        problems.join("\n")
    );
}

#[test]
fn readme_tools_counts_are_accurate() {
    use daemoneye::ai::tools::TOOLS;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("README.md")).expect("reading README.md");
    let section = readme_tools_section(&text);

    let total = TOOLS.len();
    let core = TOOLS.iter().filter(|t| t.deferred_group.is_none()).count();
    let deferred = total - core;

    // The README states the three numbers in prose rather than in one bolded
    // run, so each is checked separately — a partially-updated sentence is the
    // realistic drift, not a wholly-rewritten one.
    for expected in [
        format!("**{total} tools**"),
        format!("The {core} **core** tools"),
        format!("the {deferred} **deferred** tools"),
    ] {
        assert!(
            section.contains(&expected),
            "README.md § \"AI tools\" must state the real counts.\n\
             expected to find: {expected}\n\
             TOOLS currently holds {total} tools ({core} core, {deferred} deferred)."
        );
    }
}

// ---------------------------------------------------------------------------
// README.md's `⚠` markers must match the tools that actually prompt
// ---------------------------------------------------------------------------
//
// The marker means "requires explicit user approval before it executes", and
// nothing checked it. Building this gate found two defects: `schedule_command`
// prompts and was unmarked, and `daemon::stream`'s `APPROVAL_GATED` — the
// obvious oracle — turned out to be a *budget-exemption* list that disagrees
// with the prompting set in both directions. The oracle is therefore
// `APPROVAL_GATED_TOOLS`, derived by reading the executor arms.

/// Tool names carrying a `⚠` marker in README.md's AI-tools tables.
fn readme_approval_marked(section: &str) -> std::collections::BTreeSet<String> {
    let deferred_at = section.find("### Deferred").unwrap_or(section.len());
    let mut marked = std::collections::BTreeSet::new();

    for (offset, line) in section
        .match_indices('\n')
        .map(|(i, _)| i + 1)
        .filter_map(|i| section[i..].lines().next().map(|l| (i, l)))
    {
        if !line.starts_with("| `") {
            continue;
        }
        if offset < deferred_at {
            // Core row: `| `name` **⚠** | description |` — the marker, when
            // present, sits in the first cell beside the name.
            let Some(first_cell) = line.split('|').nth(1) else {
                continue;
            };
            if first_cell.contains('⚠')
                && let Some(name) = backticked(first_cell).first()
            {
                marked.insert(name.clone());
            }
        } else {
            // Deferred row: `| `group` | `a` **⚠**, `b` |` — each tool carries
            // its own marker, so split the cell on commas.
            let Some(tools_cell) = line.split('|').nth(2) else {
                continue;
            };
            for entry in tools_cell.split(',') {
                if entry.contains('⚠')
                    && let Some(name) = backticked(entry).first()
                {
                    marked.insert(name.clone());
                }
            }
        }
    }
    marked
}

#[test]
fn readme_approval_markers_match_the_gated_tools() {
    use daemoneye::ai::tools::APPROVAL_GATED_TOOLS;

    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read_to_string(root.join("README.md")).expect("reading README.md");
    let marked = readme_approval_marked(readme_tools_section(&text));
    let expected: std::collections::BTreeSet<String> = APPROVAL_GATED_TOOLS
        .iter()
        .map(|s| (*s).to_string())
        .collect();

    let missing: Vec<&String> = expected.difference(&marked).collect();
    let extra: Vec<&String> = marked.difference(&expected).collect();

    assert!(
        missing.is_empty() && extra.is_empty(),
        "README.md's ⚠ markers no longer match `APPROVAL_GATED_TOOLS`.\n\
         gated but unmarked in the README: {missing:?}\n\
         marked in the README but not gated: {extra:?}\n\n\
         The marker means the tool prompts the user before it executes. If a \
         tool's gating really changed, update APPROVAL_GATED_TOOLS in \
         src/ai/tools/defs.rs — after checking its executor arm actually sends \
         a Response::*Prompt and waits."
    );
}

#[test]
fn approval_gated_tools_all_exist() {
    use daemoneye::ai::tools::{APPROVAL_GATED_TOOLS, TOOLS};

    let known: std::collections::BTreeSet<&str> = TOOLS.iter().map(|t| t.name).collect();
    let unknown: Vec<&&str> = APPROVAL_GATED_TOOLS
        .iter()
        .filter(|n| !known.contains(*n))
        .collect();

    assert!(
        unknown.is_empty(),
        "APPROVAL_GATED_TOOLS names tools that are not in TOOLS: {unknown:?} — \
         renamed or removed?"
    );
}

// ── Seeded config template ───────────────────────────────────────────────────
//
// `assets/etc/config.toml` is what `daemoneye setup` writes to
// `~/.daemoneye/etc/config.toml`, and it is the surface users actually edit —
// so a knob missing there is effectively undiscoverable, and a knob documented
// there that no longer exists is worse than silence: `Config` sets no
// `deny_unknown_fields`, so setting it fails quiet. Both directions are gated.

/// The files that declare the config section structs, read as one text.
const CONFIG_TYPES: &[&str] = &[
    "src/config/types.rs",
    "src/config/sandbox.rs",
    "src/config/shells.rs",
    "src/config/models.rs",
    "src/config/mcp.rs",
    "src/host.rs",
];

fn config_types_src() -> String {
    CONFIG_TYPES
        .iter()
        .map(|p| std::fs::read_to_string(p).unwrap_or_else(|e| panic!("read {p}: {e}")))
        .collect::<Vec<_>>()
        .join("\n")
}
const CONFIG_TEMPLATE: &str = "assets/etc/config.toml";

/// Body of `pub struct <name> { ... }` in the config type sources.
fn struct_body<'a>(src: &'a str, name: &str) -> Option<&'a str> {
    let start = src.find(&format!("pub struct {name} {{"))?;
    let open = src[start..].find('{')? + start + 1;
    let close = src[open..].find("\n}")? + open;
    Some(&src[open..close])
}

/// `pub <field>:` names declared directly in a struct body.
fn struct_fields(body: &str) -> Vec<String> {
    body.lines()
        .filter_map(|l| l.trim().strip_prefix("pub "))
        .filter_map(|rest| rest.split(':').next())
        .map(|n| {
            n.trim()
                .trim_end_matches('{')
                .trim_start_matches("struct ")
                .trim()
                .to_string()
        })
        .filter(|n| {
            !n.is_empty() && !n.contains('{') && !n.contains('}') && !n.ends_with("Entry {")
        })
        .collect()
}

/// `(toml section, struct name)` for each field of the top-level `Config`,
/// derived from the struct itself so new sections are picked up automatically.
fn config_sections(src: &str) -> Vec<(String, String)> {
    let body = struct_body(src, "Config").expect("Config struct");
    let mut out = Vec::new();
    for line in body.lines() {
        let Some(rest) = line.trim().strip_prefix("pub ") else {
            continue;
        };
        let Some((name, ty)) = rest.split_once(':') else {
            continue;
        };
        let ty = ty.trim().trim_end_matches(',');
        // `models` is a map of named tables; its value type is the struct.
        let ty = ty
            .rsplit_once('<')
            .map_or(ty, |(_, inner)| inner.trim_end_matches('>'))
            .rsplit(',')
            .next()
            .unwrap_or(ty)
            .trim();
        if ty == "McpConfig" {
            out.push((format!("{name}.servers"), "McpServerEntry".to_string()));
            continue;
        }
        if ty.ends_with("Config") || ty.ends_with("Entry") {
            out.push((name.trim().to_string(), ty.to_string()));
        }
    }
    out
}

/// Every `key =` in the template, with the `[section]` it sits under.
/// Commented lines count — they are examples, which is the point.
fn template_keys(template: &str) -> Vec<(String, String)> {
    let mut section = String::new();
    let mut out = Vec::new();
    for raw in template.lines() {
        let line = raw.trim_start().trim_start_matches('#').trim();
        if let Some(name) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = name.to_string();
            continue;
        }
        let Some((key, _)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        {
            out.push((section.clone(), key.to_string()));
        }
    }
    out
}

#[test]
fn seeded_config_template_documents_every_config_field() {
    let src = config_types_src();
    let template = std::fs::read_to_string(CONFIG_TEMPLATE).expect("read config template");
    let present: std::collections::BTreeSet<String> = template_keys(&template)
        .into_iter()
        .map(|(_, k)| k)
        .collect();
    // Free-form maps are rendered as their own `[section.key]` table, and
    // arrays of tables as repeated `[[section.key]]` headers.
    let subtables: std::collections::BTreeSet<String> = template
        .lines()
        .filter_map(|l| {
            let t = l.trim_start().trim_start_matches('#').trim();
            let t = t.strip_prefix('[')?.strip_suffix(']')?;
            let t = t
                .strip_prefix('[')
                .and_then(|t| t.strip_suffix(']'))
                .unwrap_or(t);
            t.rsplit('.').next()
        })
        .map(str::to_string)
        .collect();

    let mut missing = Vec::new();
    for (section, ty) in config_sections(&src) {
        let body = struct_body(&src, &ty).unwrap_or_else(|| panic!("struct {ty} not found"));
        for field in struct_fields(body) {
            if !present.contains(&field) && !subtables.contains(&field) {
                missing.push(format!("[{section}] {field}"));
            }
        }
    }

    assert!(
        missing.is_empty(),
        "config fields with no example in {CONFIG_TEMPLATE}: {missing:#?}\n\
         Every knob a user can set must appear there — commented is fine — or it \
         is undiscoverable in the file they actually edit."
    );
}

#[test]
fn seeded_config_template_has_no_phantom_keys() {
    let src = config_types_src();
    let template = std::fs::read_to_string(CONFIG_TEMPLATE).expect("read config template");

    let sections = config_sections(&src);
    let mut known: std::collections::BTreeMap<String, std::collections::BTreeSet<String>> =
        std::collections::BTreeMap::new();
    for (section, ty) in &sections {
        let body = struct_body(&src, ty).unwrap_or_else(|| panic!("struct {ty} not found"));
        known.insert(section.clone(), struct_fields(body).into_iter().collect());
    }
    assert!(
        known.iter().any(|(_, f)| f.contains("ssh")),
        "config_sections(ssh) must find HostEntry so [hosts.*] keys are checked",
    );
    assert!(
        known.keys().any(|s| s == "hosts"),
        "config_sections must register the hosts section for the phantom check",
    );
    assert!(
        known
            .iter()
            .any(|(_, f)| f.contains("transport") && f.contains("timeout_secs")),
        "config_sections(transport) must find McpServerEntry so [mcp.servers.*] keys are checked",
    );

    let mut phantom = Vec::new();
    for (section, key) in template_keys(&template) {
        // `[models.<name>]` and `[hosts.<name>]` fields belong to their entry
        // struct; other `[x.y]` free-form maps (e.g. `[limits.per_tool]` or
        // the template's commented models blocks) have entry- or user-chosen
        // keys and are skipped.  Mutation B (phase 02): when the `hosts`
        // branch disappears a stray key under [hosts.<name>] must still be
        // reported as a phantom of [hosts.*], not skipped by the '.' rule.
        let base = section.split('.').next().unwrap_or("").to_string();
        let lookup = if section.starts_with("models") {
            "models"
        } else if section.starts_with("hosts") {
            "hosts"
        } else if section.starts_with("mcp.servers") {
            "mcp.servers"
        } else if section.contains('.') {
            continue;
        } else {
            base.as_str()
        };
        let Some(fields) = known.get(lookup) else {
            continue;
        };
        if !fields.contains(&key) {
            phantom.push(format!("[{section}] {key}"));
        }
    }

    assert!(
        phantom.is_empty(),
        "{CONFIG_TEMPLATE} documents keys that do not exist in Config: {phantom:#?}\n\
         Config has no deny_unknown_fields, so a user who copies these gets silence, \
         not an error. Remove them or add the field."
    );
}

/// One line naming each gate this phase adds, asserted to match the pinned
/// values, so the tail of a `--nocapture` run is itself the evidence.
const PASTE_MATCH_SENTINEL: &str = "tool=watch_shell retired_in_prompts=0 headings_live=11";

/// The repo root the tests walk, so the same tree is gated on any host.
const REPO_ROOT: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/");
const ASSETS_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/assets");

/// Retired names `docs/REQUIREMENTS.md` is allowed to keep mentioning, because
/// Task 4's superseded notes name them deliberately — they say the tool was
/// removed and what replaced it. Every other retired name still counts there,
/// and every file under `assets/` is checked against the full list.
const REQUIREMENTS_SUPERSEDED_EXEMPT: &[&str] = &["list_panes", "close_background_window"];

/// Walk `dir` recursively, returning every regular file's absolute path.
fn walk_files(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let path = entry?.path();
        if path.is_dir() {
            walk_files(&path, out)?;
        } else if path.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

/// Wording from the tmux-execution design phases 01–06 removed. Runtime docs
/// that still use one describe a system that no longer exists: commands run in
/// PTY shells, tmux is an optional read-only observer, and there is no daemon
/// hook, background window or notify path to document. The generic `de-*`
/// (the legacy-window filter, still live) is deliberately NOT on this list.
const RETIRED_TMUX_EXECUTION_TERMS: &[&str] = &[
    "send-keys",
    "send_keys",
    "de-bg-",
    "de-gs-",
    "de-sj-",
    "de-incident",
    "pipe-pane",
    "set-hook",
    "pane-died",
    "FOREGROUND TARGET",
    "Pane target changed",
    "background=false",
    "daemoneye notify",
    "hook.rs",
    "notify.rs",
    "daemon/background",
    "BG_DONE_TX",
    "FG_HOOK_COUNTER",
    "into `tmux`",
    "into tmux",
];

#[test]
fn runtime_docs_describe_no_tmux_execution() {
    let mut files = Vec::new();
    walk_files(ASSETS_DIR.as_ref(), &mut files).expect("walk assets/");
    assert!(
        !files.is_empty(),
        "the asset walk found nothing — `{ASSETS_DIR}` is missing or empty"
    );
    files.sort();

    let mut violations: Vec<String> = Vec::new();
    for path in &files {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("read asset {}: {e}", path.display()));
        let rel = path
            .strip_prefix(ASSETS_DIR)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| path.display().to_string());
        for term in RETIRED_TMUX_EXECUTION_TERMS {
            for (i, line) in text.lines().enumerate() {
                if line.contains(term) {
                    violations.push(format!("assets/{rel}:{}: {term}", i + 1));
                }
            }
        }
    }

    for doc in [
        "CLAUDE.md",
        "README.md",
        "docs/architecture.md",
        "docs/PRODUCT_DEFINITION.md",
        "docs/REQUIREMENTS.md",
        "docs/security.md",
    ] {
        let text = std::fs::read_to_string(format!("{REPO_ROOT}{doc}")).expect("read runtime doc");
        for term in RETIRED_TMUX_EXECUTION_TERMS {
            for (i, line) in text.lines().enumerate() {
                if line.contains(term) {
                    violations.push(format!("{doc}:{}: {term}", i + 1));
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "runtime docs still describe tmux execution ({} hits):\n{}\n\
         Commands run in PTY shells; tmux is an optional read-only observer. \
         Rewrite these passages to what runs now instead of naming the removed \
         machinery.",
        violations.len(),
        violations.join("\n")
    );
}

#[test]
fn seeded_assets_name_no_retired_tools() {
    let mut files = Vec::new();
    walk_files(ASSETS_DIR.as_ref(), &mut files).expect("walk assets/");
    assert!(
        !files.is_empty(),
        "the asset walk found nothing — `{ASSETS_DIR}` is missing or empty"
    );
    files.sort();

    let mut violations: Vec<String> = Vec::new();
    let mut hits: std::collections::BTreeMap<&str, usize> = Default::default();
    for path in &files {
        let text = std::fs::read_to_string(path).unwrap_or_else(|e| {
            panic!("read asset {}: {e}", path.display());
        });
        let rel = path
            .strip_prefix(ASSETS_DIR)
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| path.display().to_string());
        for name in RETIRED_TOOL_NAMES {
            let n = text.matches(name).count();
            if n > 0 {
                hits.entry(name).and_modify(|c| *c += n).or_insert(n);
                violations.push(format!("assets/{rel}: {n} occurrence of `{name}`"));
            }
        }
    }

    // The requirements doc is not an asset, but it is the requirements the
    // seeded assets implement, so it belongs to the same gate — with the two
    // retirement notes this phase added exempted above.
    let req = std::fs::read_to_string(format!("{REPO_ROOT}docs/REQUIREMENTS.md"))
        .expect("read docs/REQUIREMENTS.md");
    for name in RETIRED_TOOL_NAMES {
        if REQUIREMENTS_SUPERSEDED_EXEMPT.contains(name) {
            continue;
        }
        let n = req.matches(name).count();
        if n > 0 {
            violations.push(format!("docs/REQUIREMENTS.md: {n} occurrence of `{name}`"));
        }
    }

    assert!(
        violations.is_empty(),
        "retired tool names appear in seeded assets / requirements: {violations:#?}\n\
         A seeded asset naming a tool that dispatches to nothing teaches the model \
         to make dead calls. Reword to the surviving surface (e.g. the PTY shells) \
         instead of restoring the name."
    );
    assert!(hits.is_empty(), "unexpected count bookkeeping: {hits:#?}");
}

#[test]
fn e2e_seeded_asset_tool_hygiene() {
    let mut files = Vec::new();
    walk_files(ASSETS_DIR.as_ref(), &mut files).expect("walk assets/");
    files.sort();
    let scanned = files.len();

    let mut retired_in_assets = 0_usize;
    for path in &files {
        let text = std::fs::read_to_string(path)
            .unwrap_or_else(|e| panic!("read asset {}: {e}", path.display()));
        for name in RETIRED_TOOL_NAMES {
            retired_in_assets += text.matches(name).count();
        }
    }
    let toolkit_memory_gone = !Path::new(&format!(
        "{ASSETS_DIR}/memory/knowledge/tmux-pane-toolkit.md"
    ))
    .exists();
    let sysadmin_config =
        std::fs::read_to_string(format!("{ASSETS_DIR}/agents/sysadmin/config.toml"))
            .expect("read sysadmin agent config");
    let sysadmin_watch_pane = sysadmin_config.matches("watch_pane").count();

    println!(
        "PASTE MATCH >>>\nretired_in_assets={retired_in_assets} asset_files_scanned={scanned} \
         toolkit_memory_gone={toolkit_memory_gone} sysadmin_watch_pane={sysadmin_watch_pane}\n<<<"
    );

    assert_eq!(
        retired_in_assets, 0,
        "retired tool names still occur under assets/ — see \
         seeded_assets_name_no_retired_tools for the file-by-file list"
    );
    assert_eq!(
        scanned, 15,
        "the asset walk saw a different file count than pinned; if this is a new \
         asset, update the assertion deliberately — do not let a silently-skipped \
         directory change it"
    );
    assert!(
        toolkit_memory_gone,
        "the pane-toolkit memory was retired and must not come back as an asset"
    );
    assert_eq!(
        sysadmin_watch_pane, 0,
        "sysadmin config still tells its agent to call watch_pane"
    );

    let printed = format!(
        "retired_in_assets={retired_in_assets} asset_files_scanned={scanned} \
         toolkit_memory_gone={toolkit_memory_gone} sysadmin_watch_pane={sysadmin_watch_pane}"
    );
    assert_eq!(
        printed,
        "retired_in_assets=0 asset_files_scanned=15 toolkit_memory_gone=true sysadmin_watch_pane=0",
        "capture drifted from the pinned line"
    );
}

#[test]
fn e2e_prompt_asset_tool_hygiene() {
    use daemoneye::ai::tools::TOOLS;

    let retired_hits = RETIRED_TOOL_NAMES
        .iter()
        .map(|name| {
            let in_sre = SRE_PROMPT_ASSET.matches(name).count();
            let in_ghost = GHOST_SHELL_ASSET.matches(name).count();
            (name, in_sre + in_ghost)
        })
        .collect::<Vec<_>>();
    let retired_in_prompts: usize = retired_hits.iter().map(|(_, n)| n).sum();

    let headings: Vec<&str> = SRE_PROMPT_ASSET
        .lines()
        .filter_map(|l| l.strip_prefix("### `"))
        .collect();
    let dead_heads: Vec<String> = headings
        .iter()
        .filter_map(|h| {
            let end = h.find('`')?;
            let alive = h[..end]
                .split(" / ")
                .all(|n| TOOLS.iter().any(|t| t.name == n.trim()));
            if alive { None } else { Some((*h).to_string()) }
        })
        .collect();
    let headings_live = headings.len() - dead_heads.len();

    println!(
        "PASTE MATCH >>>\ntool=watch_shell retired_in_prompts={retired_in_prompts} \
         headings_live={headings_live}\n<<<"
    );

    assert!(
        retired_in_prompts == 0,
        "retired tool names still appear in the prompt assets: {retired_hits:#?}"
    );
    assert!(
        dead_heads.is_empty(),
        "sre.toml headings naming tools that are not in TOOLS: {dead_heads:#?}"
    );
    assert_eq!(
        headings.len(),
        11,
        "expected 11 `###` tool headings in sre.toml"
    );

    let printed = format!(
        "tool=watch_shell retired_in_prompts={retired_in_prompts} \
         headings_live={headings_live}"
    );
    assert_eq!(
        printed, PASTE_MATCH_SENTINEL,
        "capture drifted from the pinned line"
    );
}

/// The slash commands chat knows: every `/word` in `HELP_TEXT`
/// (`src/cli/commands/chat.rs`) and every `"/word"` arm of `handle_slash`
/// (`src/cli/commands/slash.rs`), aliases included.
fn chat_slash_commands(root: &Path) -> std::collections::BTreeSet<String> {
    // A command starts a word: `list/on/off` and `n/p` in the help text are
    // argument lists and keys, not commands.
    let word = regex::Regex::new(r"(?:^|[\s(])(/[a-z]+)").expect("valid regex");
    let mut commands = std::collections::BTreeSet::new();

    let chat = std::fs::read_to_string(root.join("src/cli/commands/chat.rs"))
        .expect("reading src/cli/commands/chat.rs");
    let start = chat
        .find("const HELP_TEXT: &str = \"")
        .expect("HELP_TEXT is defined in chat.rs");
    let help = &chat[start..];
    let help = &help[..help.find("\n\";").expect("HELP_TEXT ends")];
    for line in help.lines() {
        let line = line.trim_start();
        if line.starts_with('/') || line.starts_with("Aliases:") {
            commands.extend(word.captures_iter(line).map(|c| c[1].to_string()));
        }
    }

    let slash = std::fs::read_to_string(root.join("src/cli/commands/slash.rs"))
        .expect("reading src/cli/commands/slash.rs");
    let start = slash
        .find("match cmd {")
        .expect("handle_slash matches on cmd");
    let arms = &slash[start..];
    let arms = &arms[..arms
        .find("_ => return SlashOutcome::NotACommand")
        .expect("handle_slash's fallback arm")];
    let quoted = regex::Regex::new(r#""(/[a-z]+)""#).expect("valid regex");
    commands.extend(quoted.captures_iter(arms).map(|c| c[1].to_string()));
    commands
}

/// README.md's "In-chat slash commands" section: every command chat knows is
/// documented there, backticked (`` `/log` `` or `` `/log <id>` ``). The M23
/// shell commands sat undocumented until the milestone close — this keeps the
/// table from falling behind `/help` again.
#[test]
fn readme_documents_every_chat_slash_command() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let readme = std::fs::read_to_string(root.join("README.md")).expect("reading README.md");
    let start = readme
        .find("### In-chat slash commands")
        .expect("README has an In-chat slash commands section");
    let section = &readme[start..];
    let section = &section[..section[4..].find("\n### ").map_or(section.len(), |i| i + 4)];
    let commands = chat_slash_commands(root);
    assert!(
        commands.len() >= 20,
        "the command scan found too few commands to be reading the sources: {commands:?}"
    );
    let missing: Vec<&String> = commands
        .iter()
        .filter(|c| !section.contains(&format!("`{c}`")) && !section.contains(&format!("`{c} ")))
        .collect();
    assert!(
        missing.is_empty(),
        "README.md's In-chat slash commands section does not document: {missing:?}"
    );
}

// ---------------------------------------------------------------------------
// The `config-reference` knowledge memory (M36 phase 20b)
// ---------------------------------------------------------------------------
//
// `assets/memory/knowledge/config-reference.md` documents every `config.toml`
// key: type, range, default, and whether a change takes effect on reload or
// waits for a restart. The template gates (`seeded_config_template_*`) hold
// `assets/etc/config.toml` to the `Config` structs; the gates below hold the
// memory to them the same way, so a key the structs gain is a key the memory
// must gain.

/// The memory asset, read with `include_str!` so the gate sees the same bytes
/// that get seeded, not a file located at runtime.
const CONFIG_REFERENCE: &str = include_str!("../assets/memory/knowledge/config-reference.md");

/// Every `| \`dotted.key\` | … |` row in the memory, with the `Takes effect`
/// cell's exact text.
fn reference_rows(mem: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for raw in mem.lines() {
        let line = raw.trim();
        if !line.starts_with("| `") {
            continue;
        }
        let cells: Vec<&str> = line.split('|').collect();
        // ["", " `key` ", " type ", " range ", " default ", " effect ", ""]
        if cells.len() < 6 {
            continue;
        }
        let key = cells[1].trim().trim_matches('`').to_string();
        let effect = cells[5].trim().to_string();
        out.push((key, effect));
    }
    out
}

/// The `(section, field)` pairs the memory must document, derived from the
/// `Config` structs exactly as the template gates derive them. Map-valued
/// tables (`models`, `hosts`) spell the entry name as `<name>`, the way both
/// the template and the memory do it; `limits.per_tool` (a map of scalars)
/// is one `<tool>` row; the `sandbox` subsections are flattened into
/// `sandbox.<sub>.<field>` keys.
fn expected_reference_keys(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for (section, ty) in config_sections(src) {
        let body = struct_body(src, &ty).unwrap_or_else(|| panic!("struct {ty} not found"));
        let fields = struct_fields(body);

        for field in &fields {
            // Classify the field the way it is documented: a map of tables
            // (`models`, `hosts`) gets `<name>` rows; a map whose value is
            // itself a struct (`sandbox.profile`) is expanded into
            // `sandbox.profile.<name>.<field>` rows; a scalar map gets one
            // `<tool>`-style row; everything else is one plain dotted key.
            let is_map_of_tables = matches!(
                (section.as_str(), field.as_str()),
                ("models", _) | ("hosts", _) | ("mcp", "servers")
            );
            let is_scalar_map = section == "limits" && field == "per_tool";
            if section == "mcp.servers" {
                // `mcp.servers` is a map of `McpServerEntry` tables; the
                // memory spells it `[mcp.servers.<name>]`, so the rows are
                // `mcp.servers.<name>.<field>`.
                for entry_field in &fields {
                    out.push(format!("mcp.servers.<name>.{entry_field}"));
                }
            } else if is_map_of_tables {
                out.push(format!("{section}.<name>.{field}"));
            } else if is_scalar_map {
                out.push(format!("{section}.{field}.<tool>"));
            } else if section == "sandbox" {
                // `sandbox.limits`, `sandbox.profile` and
                // `sandbox.ghost_defaults` are their own structs.
                let sub = match field.as_str() {
                    "limits" => Some(("limits", "SandboxLimits")),
                    "profile" => Some(("profile", "SandboxProfile")),
                    "ghost_defaults" => Some(("ghost_defaults", "SandboxGhostDefaults")),
                    _ => None,
                };
                match sub {
                    Some((sub_name, sub_ty)) => {
                        let sub_body = struct_body(src, sub_ty)
                            .unwrap_or_else(|| panic!("struct {sub_ty} not found"));
                        for sub_field in struct_fields(sub_body) {
                            if sub_name == "profile" {
                                out.push(format!("sandbox.{sub_name}.<name>.{sub_field}"));
                            } else {
                                out.push(format!("sandbox.{sub_name}.{sub_field}"));
                            }
                        }
                    }
                    None => out.push(format!("{section}.{field}")),
                }
            } else {
                out.push(format!("{section}.{field}"));
            }
        }
    }
    out
}

#[test]
fn config_reference_documents_every_config_field() {
    let src = config_types_src();
    let rows: std::collections::BTreeSet<String> = reference_rows(CONFIG_REFERENCE)
        .into_iter()
        .map(|(k, _)| k)
        .collect();

    let missing: Vec<String> = expected_reference_keys(&src)
        .into_iter()
        .filter(|k| !rows.contains(k))
        .collect();

    assert!(
        missing.is_empty(),
        "config-reference is missing rows for: {missing:#?}\n\
         Every key the `Config` structs can parse must have a row — a knob the \
         model cannot look up is one it edits blind."
    );
}

#[test]
fn config_reference_has_no_phantom_keys() {
    let src = config_types_src();
    let known: Vec<String> = expected_reference_keys(&src);

    let phantom: Vec<String> = reference_rows(CONFIG_REFERENCE)
        .into_iter()
        .map(|(k, _)| k)
        .filter(|k| !known.contains(k))
        .collect();

    assert!(
        phantom.is_empty(),
        "config-reference documents keys that do not resolve to a `Config` \
         field: {phantom:#?}\n\
         A row for a key that is not in the structs is advice to set something \
         the daemon silently ignores. Remove it or add the field."
    );
}

#[test]
fn config_reference_effect_matches_the_restart_only_sections() {
    let src = config_types_src();
    // Read the restart-only set straight out of `src/config/handle.rs` — do
    // not copy the list here. A section the reload learns to swap changes
    // this test's expected values without any edit to the memory.
    let handle_src = std::fs::read_to_string("src/config/handle.rs")
        .unwrap_or_else(|e| panic!("read src/config/handle.rs: {e}"));
    let start = handle_src
        .find("const RESTART_ONLY_SECTIONS")
        .unwrap_or_else(|| panic!("handle.rs no longer declares RESTART_ONLY_SECTIONS"));
    // The declaration is `const RESTART_ONLY_SECTIONS: [&str; 4] = ["a", …]`
    // — the value slice starts after `= [` (the `[&str; 4]` type bracket
    // comes first and must not be matched).
    let open = handle_src[start..]
        .find("= [")
        .map(|i| i + 3 + start)
        .unwrap_or_else(|| panic!("handle.rs RESTART_ONLY_SECTIONS is no longer an array"));
    let close = handle_src[open..]
        .find(']')
        .unwrap_or_else(|| panic!("handle.rs RESTART_ONLY_SECTIONS is no longer an array"))
        + open;
    let restart_only: Vec<String> = handle_src[open..close]
        .split(',')
        .map(|s| s.trim().trim_matches('"').trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();
    let _ = &src;

    let known: std::collections::BTreeSet<String> =
        expected_reference_keys(&src).into_iter().collect();

    let mut wrong = Vec::new();
    for (key, effect) in reference_rows(CONFIG_REFERENCE) {
        if effect != "reload" && effect != "restart" {
            wrong.push(format!(
                "{key}: takes-effect is {effect:?}, not `reload`/`restart`"
            ));
            continue;
        }
        if !known.contains(&key) {
            continue;
        }
        let section = key.split('.').next().unwrap_or("");
        let expected = if restart_only.iter().any(|s| s == section) {
            "restart"
        } else {
            "reload"
        };
        if effect != expected {
            wrong.push(format!(
                "{key}: says {effect:?}, the reload says {expected:?}"
            ));
        }
    }

    assert!(
        wrong.is_empty(),
        "config-reference's `Takes effect` column disagrees with the reload:\n{}\n\
         A key under a restart-only section must say `restart`; everything else \
         must say `reload`. The restart-only set is RESTART_ONLY_SECTIONS in \
         src/config/handle.rs.",
        wrong.join("\n")
    );
}
