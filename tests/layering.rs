//! The M43 layering gate: production code may point down the layer table in
//! `docs/design/m43-module-layering.md`, never up; within a layer, cycles are
//! violations except inside the knowledge unit (`memory`, `runbook`,
//! `scripts` — D4). Today's back edges are listed in
//! `tests/layering_allowlist.txt`. An entry may never grow, and an entry
//! whose edge is no longer a violation fails with "remove it", so the list
//! only shrinks.
//!
//! The parsing and allowlist plumbing is a deliberate copy of
//! `tests/hygiene.rs`: integration tests are separate binaries and cannot
//! share code without a `tests/common/` module, which is out of scope here.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use proc_macro2::TokenTree;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::visit::Visit;
use syn::{Attribute, Expr, Item, Meta, Token, UseTree};

/// `(name, layer, modules)`, bottom up (D1 in the design note).
const LAYERS: &[(&str, usize, &[&str])] = &[
    (
        "foundation",
        0,
        &[
            "util",
            "header",
            "host",
            "instance",
            "process",
            "paths",
            "slash_commands",
        ],
    ),
    ("services", 1, &["ai", "events"]),
    ("transport", 2, &["bus", "ipc"]),
    ("config", 3, &["config", "metrics"]),
    (
        "domain",
        4,
        &[
            "agents",
            "memory",
            "runbook",
            "scripts",
            "scheduler",
            "search",
            "session_store",
            "cost",
            "shell",
            "mcp",
            "manifest",
            "skills",
            "sys_context",
            "factory",
        ],
    ),
    ("runtime", 5, &["daemon"]),
    ("client and roots", 6, &["cli", "main", "lib"]),
];

/// The knowledge unit (D4): edges among these are never violations.
const KNOWLEDGE_UNIT: &[&str] = &["memory", "runbook", "scripts", "skills"];

/// Root files that are `#[path]` children of `src/ipc.rs`.
const PATH_CHILDREN: &[(&str, &str)] = &[
    ("ipc_types", "ipc"),
    ("ipc_bounded", "ipc"),
    ("ipc_tests", "ipc"),
];

const ALLOWLIST: &str = "tests/layering_allowlist.txt";

// ---------------------------------------------------------------------------
// Test-only item skipping (copied from tests/hygiene.rs)
// ---------------------------------------------------------------------------

fn meta_is_test(m: &Meta) -> bool {
    match m {
        Meta::Path(p) => p.is_ident("test"),
        Meta::List(l) if l.path.is_ident("all") || l.path.is_ident("any") => l
            .parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated)
            .map(|ms| ms.iter().any(meta_is_test))
            .unwrap_or(false),
        _ => false,
    }
}

fn is_test_only(attrs: &[Attribute]) -> bool {
    attrs.iter().any(|a| {
        let p = a.path();
        if p.segments.last().is_some_and(|s| s.ident == "test") {
            return true;
        }
        p.is_ident("cfg") && a.parse_args::<Meta>().is_ok_and(|m| meta_is_test(&m))
    })
}

/// `Expr` carries its attributes per-variant and exposes no accessor; the
/// macro, block and group forms are the ones that reach a statement.
fn expr_is_test_only(e: &Expr) -> bool {
    match e {
        Expr::Macro(m) => is_test_only(&m.attrs),
        Expr::Block(b) => is_test_only(&b.attrs),
        Expr::Group(g) => is_test_only(&g.attrs),
        Expr::Call(c) => is_test_only(&c.attrs),
        Expr::MethodCall(c) => is_test_only(&c.attrs),
        Expr::Assign(a) => is_test_only(&a.attrs),
        Expr::If(i) => is_test_only(&i.attrs),
        _ => false,
    }
}

fn item_attrs(item: &Item) -> &[Attribute] {
    match item {
        Item::Const(i) => &i.attrs,
        Item::Enum(i) => &i.attrs,
        Item::ExternCrate(i) => &i.attrs,
        Item::Fn(i) => &i.attrs,
        Item::ForeignMod(i) => &i.attrs,
        Item::Impl(i) => &i.attrs,
        Item::Macro(i) => &i.attrs,
        Item::Mod(i) => &i.attrs,
        Item::Static(i) => &i.attrs,
        Item::Struct(i) => &i.attrs,
        Item::Trait(i) => &i.attrs,
        Item::TraitAlias(i) => &i.attrs,
        Item::Type(i) => &i.attrs,
        Item::Union(i) => &i.attrs,
        Item::Use(i) => &i.attrs,
        _ => &[],
    }
}

// ---------------------------------------------------------------------------
// The extractor
// ---------------------------------------------------------------------------

/// Target module -> the lines that reference it, for one source text.
type Refs = BTreeMap<String, BTreeSet<usize>>;

/// A file is a test file when it is named `*_tests.rs` or `tests.rs`.
fn is_test_file(rel: &str) -> bool {
    let name = rel.rsplit('/').next().unwrap_or(rel);
    name == "tests.rs" || name.ends_with("_tests.rs")
}

/// A file's top-level module: the first path component under `src/`, with
/// `.rs` stripped. Root-level `#[path]` children of `src/ipc.rs` belong to
/// `ipc`; a root `<parent>_tests.rs` file belongs to `parent`.
fn top_module(rel: &str) -> Option<String> {
    let rest = rel.strip_prefix("src/")?;
    let first = rest.split('/').next()?;
    if let Some(stem) = first.strip_suffix(".rs") {
        if let Some((_, parent)) = PATH_CHILDREN.iter().find(|(s, _)| *s == stem) {
            return Some(parent.to_string());
        }
        return Some(stem.strip_suffix("_tests").unwrap_or(stem).to_string());
    }
    Some(first.to_string())
}

/// The module a `crate::X` path points at, when there is one.
fn crate_target(path: &syn::Path) -> Option<&syn::Ident> {
    if path.leading_colon.is_none() && path.segments.len() >= 2 && path.segments[0].ident == "crate"
    {
        Some(&path.segments[1].ident)
    } else {
        None
    }
}

/// Delimited token groups are flattened into a linear stream so macro
/// bodies can be scanned with a fixed window.
fn flatten(input: &[TokenTree], out: &mut Vec<TokenTree>) {
    for t in input {
        match t {
            TokenTree::Group(g) => flatten(&g.stream().into_iter().collect::<Vec<_>>(), out),
            other => out.push(other.clone()),
        }
    }
}

#[derive(Default)]
struct Collector {
    refs: Refs,
}

impl Collector {
    fn record(&mut self, ident: &syn::Ident, line: usize) {
        self.refs.entry(ident.to_string()).or_default().insert(line);
    }

    /// The first segments of a `use` tree. `after_crate` is set once the
    /// tree is known to sit under `crate`, so `use crate::{a::X, b}`
    /// records both `a` and `b`, and `use std::foo` records nothing.
    fn use_tree(&mut self, t: &UseTree, line: usize, after_crate: bool) {
        match t {
            UseTree::Path(p) => {
                if after_crate {
                    self.record(&p.ident, line);
                    self.use_tree(&p.tree, line, false);
                } else if p.ident == "crate" {
                    self.use_tree(&p.tree, line, true);
                } else {
                    self.use_tree(&p.tree, line, false);
                }
            }
            UseTree::Name(n) if after_crate => self.record(&n.ident, line),
            UseTree::Rename(r) if after_crate => self.record(&r.ident, line),
            UseTree::Group(g) => {
                for t in &g.items {
                    self.use_tree(t, line, after_crate);
                }
            }
            _ => {}
        }
    }

    /// Macro bodies carry tokens `syn` does not parse as paths; scan the
    /// token stream for the sequence `crate`, `::`, `<ident>`. A string
    /// literal naming a path is one token, not three, and never matches.
    /// Delimited groups are flattened, so an argument nested in braces or
    /// brackets is still scanned.
    fn scan_macro(&mut self, m: &syn::Macro) {
        let mut toks = Vec::new();
        flatten(&m.tokens.clone().into_iter().collect::<Vec<_>>(), &mut toks);
        for w in toks.windows(4) {
            let (
                TokenTree::Ident(cr),
                TokenTree::Punct(a),
                TokenTree::Punct(b),
                TokenTree::Ident(target),
            ) = (&w[0], &w[1], &w[2], &w[3])
            else {
                continue;
            };
            if *cr == "crate"
                && a.as_char() == ':'
                && a.spacing() == proc_macro2::Spacing::Joint
                && b.as_char() == ':'
            {
                let line = w[0].span().start().line;
                self.record(target, line);
            }
        }
    }
}

impl<'ast> Visit<'ast> for Collector {
    fn visit_item(&mut self, i: &'ast Item) {
        if is_test_only(item_attrs(i)) {
            return;
        }
        syn::visit::visit_item(self, i);
    }

    fn visit_impl_item_fn(&mut self, i: &'ast syn::ImplItemFn) {
        if is_test_only(&i.attrs) {
            return;
        }
        syn::visit::visit_impl_item_fn(self, i);
    }

    fn visit_trait_item_fn(&mut self, i: &'ast syn::TraitItemFn) {
        if is_test_only(&i.attrs) {
            return;
        }
        syn::visit::visit_trait_item_fn(self, i);
    }

    fn visit_item_use(&mut self, u: &'ast syn::ItemUse) {
        if is_test_only(&u.attrs) {
            return;
        }
        self.use_tree(&u.tree, u.span().start().line, false);
        syn::visit::visit_item_use(self, u);
    }

    fn visit_stmt(&mut self, s: &'ast syn::Stmt) {
        let skip = match s {
            syn::Stmt::Local(l) => {
                is_test_only(&l.attrs)
                    || l.init.as_ref().is_some_and(|i| expr_is_test_only(&i.expr))
            }
            syn::Stmt::Expr(e, _) => expr_is_test_only(e),
            syn::Stmt::Macro(m) => is_test_only(&m.attrs),
            syn::Stmt::Item(_) => false,
        };
        if skip {
            return;
        }
        syn::visit::visit_stmt(self, s);
    }

    fn visit_path(&mut self, p: &'ast syn::Path) {
        if let Some(target) = crate_target(p) {
            let line = p.span().start().line;
            self.record(target, line);
        }
        syn::visit::visit_path(self, p);
    }

    fn visit_macro(&mut self, m: &'ast syn::Macro) {
        self.scan_macro(m);
        syn::visit::visit_macro(self, m);
    }
}

/// Every `crate::<module>` reference in one source text.
fn refs_in(src: &str) -> Refs {
    let file = syn::parse_file(src).expect("test source parses");
    let mut c = Collector::default();
    c.visit_file(&file);
    c.refs
}

// ---------------------------------------------------------------------------
// The tree
// ---------------------------------------------------------------------------

struct Tree {
    /// Every top-level module found under `src/`.
    modules: BTreeSet<String>,
    /// (from, to) -> the production sites, as `file:line`.
    edges: BTreeMap<(String, String), BTreeSet<String>>,
    /// Production `crate::X` references that resolve to no module, alias or
    /// `lib.rs` root item, as `"<target> <- <file>:<line>"`.
    unresolved: Vec<String>,
}

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

fn tree() -> &'static Tree {
    static TREE: OnceLock<Tree> = OnceLock::new();
    TREE.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut files = Vec::new();
        rust_files(&root.join("src"), &mut files);

        let mut modules = BTreeSet::new();
        let mut parsed: Vec<(String, String, Refs)> = Vec::new();
        let mut unparsed = Vec::new();
        for path in &files {
            let rel = path
                .strip_prefix(root)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");
            if is_test_file(&rel) {
                continue;
            }
            let Some(module) = top_module(&rel) else {
                continue;
            };
            modules.insert(module.clone());
            let src = std::fs::read_to_string(path).unwrap_or_default();
            match syn::parse_file(&src) {
                Ok(f) => {
                    let mut c = Collector::default();
                    c.visit_file(&f);
                    parsed.push((rel, module, c.refs));
                }
                Err(e) => unparsed.push(format!("{rel}: {e}")),
            }
        }
        assert!(
            unparsed.is_empty(),
            "files the layering gate could not parse:\n{}",
            unparsed.join("\n")
        );

        let lib_src = std::fs::read_to_string(root.join("src/lib.rs")).expect("read src/lib.rs");
        let lib_roots = lib_roots(&syn::parse_file(&lib_src).expect("parse src/lib.rs"));

        let mut edges: BTreeMap<(String, String), BTreeSet<String>> = BTreeMap::new();
        let mut unresolved: Vec<String> = Vec::new();
        for (rel, from, refs) in &parsed {
            for (target, lines) in refs {
                if *target == *from {
                    continue;
                }
                let Some(resolved) = resolve_target(target, &modules, &lib_roots) else {
                    for line in lines {
                        unresolved.push(format!("{target} <- {rel}:{line}"));
                    }
                    continue;
                };
                if resolved == *from {
                    continue;
                }
                let sites = edges.entry((from.clone(), resolved.clone())).or_default();
                for line in lines {
                    sites.insert(format!("{rel}:{line}"));
                }
            }
        }
        Tree {
            modules,
            edges,
            unresolved,
        }
    })
}

fn edge_set(tree: &Tree) -> BTreeSet<(String, String)> {
    tree.edges.keys().cloned().collect()
}

// ---------------------------------------------------------------------------
// The classifier
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Upward,
    Cycle,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Kind::Upward => "upward",
            Kind::Cycle => "cycle",
        }
    }
}

fn layer_of(m: &str) -> Option<usize> {
    LAYERS
        .iter()
        .find_map(|(_, l, ms)| ms.contains(&m).then_some(*l))
}

fn in_unit(m: &str) -> bool {
    KNOWLEDGE_UNIT.contains(&m)
}

/// Whether `to` is reachable from `from` over the full edge set.
fn reaches(edges: &BTreeSet<(String, String)>, from: &str, to: &str) -> bool {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut frontier: Vec<&str> = vec![from];
    while let Some(m) = frontier.pop() {
        if m == to {
            return true;
        }
        if !seen.insert(m) {
            continue;
        }
        for (a, b) in edges {
            if a.as_str() == m && !seen.contains(b.as_str()) {
                frontier.push(b.as_str());
            }
        }
    }
    false
}

/// `A → B` is a violation when it points up a layer, or when `A` and `B`
/// share a layer, are not both in the knowledge unit, and `B` reaches `A`.
/// Reachability runs over the full graph, so a cycle that passes through
/// another layer or through the unit is caught.
fn classify(edges: &BTreeSet<(String, String)>) -> BTreeMap<(String, String), Kind> {
    let mut out = BTreeMap::new();
    for (a, b) in edges {
        let kind = match (layer_of(a), layer_of(b)) {
            (Some(la), Some(lb)) if la < lb => Some(Kind::Upward),
            (Some(la), Some(lb))
                if la == lb && !(in_unit(a) && in_unit(b)) && reaches(edges, b, a) =>
            {
                Some(Kind::Cycle)
            }
            _ => None,
        };
        if let Some(k) = kind {
            out.insert((a.clone(), b.clone()), k);
        }
    }
    out
}

// ---------------------------------------------------------------------------
// The allowlist
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Allowlist {
    edges: BTreeSet<(String, String)>,
    malformed: Vec<String>,
}

fn parse_allowlist(text: &str) -> Allowlist {
    let mut a = Allowlist::default();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        match line.split_whitespace().collect::<Vec<_>>().as_slice() {
            ["edge", from, to] => {
                a.edges.insert((from.to_string(), to.to_string()));
            }
            _ => a.malformed.push(line.to_string()),
        }
    }
    a
}

fn allowlist() -> &'static Allowlist {
    static LIST: OnceLock<Allowlist> = OnceLock::new();
    LIST.get_or_init(|| {
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(ALLOWLIST);
        parse_allowlist(&std::fs::read_to_string(path).unwrap_or_default())
    })
}

fn check(violations: Vec<String>, what: &str) {
    assert!(
        violations.is_empty(),
        "{} {what}:\n{}",
        violations.len(),
        violations.join("\n")
    );
}

// ---------------------------------------------------------------------------
// The gate
// ---------------------------------------------------------------------------

#[test]
fn no_layer_violation_beyond_the_allowlist() {
    let tree = tree();
    let allow = allowlist();
    let kinds = classify(&edge_set(tree));
    let mut violations = Vec::new();
    for ((from, to), kind) in &kinds {
        if allow.edges.contains(&(from.clone(), to.clone())) {
            continue;
        }
        let sites = &tree.edges[&(from.clone(), to.clone())];
        let examples: Vec<&String> = sites.iter().take(3).collect();
        violations.push(format!(
            "edge {from} {to}    # {}: {}",
            kind.as_str(),
            examples
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    check(
        violations,
        "module edges that violate the layer table (fix them or allowlist them; never grow the list)",
    );
}

#[test]
fn every_allowlisted_edge_is_still_a_violation() {
    let tree = tree();
    let allow = allowlist();
    let kinds = classify(&edge_set(tree));
    let mut stale: Vec<String> = allow
        .malformed
        .iter()
        .map(|l| format!("{l}    # not an entry: `edge <from> <to>`: remove it"))
        .collect();
    for (from, to) in &allow.edges {
        let live = tree.edges.contains_key(&(from.clone(), to.clone()))
            && kinds.contains_key(&(from.clone(), to.clone()));
        if !live {
            stale.push(format!(
                "edge {from} {to}    # not a violation today: remove it"
            ));
        }
    }
    check(
        stale,
        "stale allowlist entries (shrink them; never add a line)",
    );
}

#[test]
fn every_crate_reference_resolves_to_a_module() {
    let unresolved = &tree().unresolved;
    assert!(
        unresolved.is_empty(),
        "production `crate::X` references that resolve to no module, crate-root \
         alias or lib.rs item (add a layer for the module, or fix the path):\n{}",
        unresolved.join("\n")
    );
}

#[test]
fn every_top_level_module_has_a_layer() {
    let missing: Vec<&String> = tree()
        .modules
        .iter()
        .filter(|m| layer_of(m).is_none())
        .collect();
    assert!(
        missing.is_empty(),
        "modules under src/ with no layer in tests/layering.rs: {missing:?}"
    );
}

// ---------------------------------------------------------------------------
// Self-tests: the extractor and the classifier, on in-memory sources and
// synthetic graphs. No tree is read.
// ---------------------------------------------------------------------------

#[test]
fn extracts_paths_use_groups_and_macro_bodies() {
    let src = r#"
use crate::config::Settings;
use crate::{memory::Index, cli::run};
fn f() -> crate::daemon::Handle {
    let s = format!("{} {}", crate::cost::rate());
    let j = json!({"a": crate::bus::NAME});
    let lit = "crate::webhook::x";
    (s, j)
}
"#;
    let refs = refs_in(src);
    let modules: BTreeSet<&str> = refs.keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ["bus", "cli", "config", "cost", "daemon", "memory"]
        .into_iter()
        .collect();
    assert_eq!(modules, expected, "extracted modules differ");
    assert!(
        !refs.contains_key("webhook"),
        "a string literal naming a path is not a reference"
    );
    assert!(
        refs["config"].iter().all(|&l| l >= 2),
        "line numbers should be 1-based and point into the source"
    );
}

#[test]
fn skips_cfg_test_items() {
    let src = r#"
use crate::config::Settings;
#[cfg(test)]
mod tests {
    use crate::cli::run;
    fn t() {
        let _ = crate::daemon::x;
        let _ = format!("{}", crate::cost::y);
    }
}
"#;
    let refs = refs_in(src);
    let modules: BTreeSet<&str> = refs.keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ["config"].into_iter().collect();
    assert_eq!(modules, expected, "test-only references must be skipped");
}

#[test]
fn skips_cfg_test_statements() {
    let src = r#"
fn f() {
    crate::ai::z();
    #[cfg(test)]
    assert!(crate::daemon::x());
    #[cfg(test)]
    let _ = crate::bus::y();
}
"#;
    let refs = refs_in(src);
    let modules: BTreeSet<&str> = refs.keys().map(String::as_str).collect();
    let expected: BTreeSet<&str> = ["ai"].into_iter().collect();
    assert_eq!(
        modules, expected,
        "test-only statements must be skipped, production ones kept"
    );
}

#[test]
fn resolves_crate_root_aliases_and_items() {
    let src = r#"
pub use daemon::webhook;
pub use crate::shell::sbx as sandbox;
pub use crate::{ai::Client, shell::launch as starter};
pub fn test_home_guard() {}
pub mod ai;
"#;
    let file = syn::parse_file(src).expect("test source parses");
    let roots = lib_roots(&file);
    let modules: BTreeSet<String> = ["daemon", "shell", "ai"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(
        resolve_target("webhook", &modules, &roots).as_deref(),
        Some("daemon"),
        "a crate-root re-export resolves to the module it re-exports"
    );
    assert_eq!(
        resolve_target("sandbox", &modules, &roots).as_deref(),
        Some("shell"),
        "a renamed crate-root re-export resolves to its module"
    );
    assert_eq!(
        resolve_target("Client", &modules, &roots).as_deref(),
        Some("ai"),
        "each name in a use group resolves to its own path's module"
    );
    assert_eq!(
        resolve_target("starter", &modules, &roots).as_deref(),
        Some("shell"),
        "a rename inside a use group resolves to its own path's module"
    );
    assert_eq!(
        resolve_target("test_home_guard", &modules, &roots).as_deref(),
        Some("lib"),
        "a lib.rs root item resolves to lib"
    );
    assert_eq!(
        resolve_target("ai", &modules, &roots).as_deref(),
        Some("ai"),
        "a module name resolves to itself"
    );
    assert_eq!(
        resolve_target("nope", &modules, &roots),
        None,
        "a name that is no module, alias or root item is unresolved"
    );
}

fn es(pairs: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    pairs
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

#[test]
fn an_upward_edge_is_a_violation() {
    let out = classify(&es(&[("config", "daemon")]));
    assert_eq!(
        out.get(&("config".to_string(), "daemon".to_string())),
        Some(&Kind::Upward)
    );
}

#[test]
fn a_cycle_in_one_layer_is_a_violation() {
    let out = classify(&es(&[("cli", "main"), ("main", "cli")]));
    assert_eq!(out.len(), 2, "both edges of the cycle are reported");
    assert_eq!(
        out.get(&("cli".to_string(), "main".to_string())),
        Some(&Kind::Cycle)
    );
    assert_eq!(
        out.get(&("main".to_string(), "cli".to_string())),
        Some(&Kind::Cycle)
    );
}

#[test]
fn a_cycle_through_another_module_is_a_violation() {
    let out = classify(&es(&[
        ("agents", "runbook"),
        ("runbook", "memory"),
        ("memory", "agents"),
    ]));
    assert_eq!(
        out.get(&("agents".to_string(), "runbook".to_string())),
        Some(&Kind::Cycle)
    );
    assert_eq!(
        out.get(&("memory".to_string(), "agents".to_string())),
        Some(&Kind::Cycle)
    );
    assert!(
        !out.contains_key(&("runbook".to_string(), "memory".to_string())),
        "the edge inside the knowledge unit is allowed"
    );
}

#[test]
fn a_cycle_inside_the_knowledge_unit_is_allowed() {
    let out = classify(&es(&[("memory", "runbook"), ("runbook", "memory")]));
    assert!(out.is_empty(), "knowledge-unit edges are never violations");
}

#[test]
fn a_downward_edge_is_fine() {
    let out = classify(&es(&[
        ("daemon", "config"),
        ("daemon", "util"),
        ("cli", "memory"),
    ]));
    assert!(out.is_empty(), "downward edges are never violations");
}

// ---------------------------------------------------------------------------
// Crate-root resolution: aliases and `lib.rs` root items (phase 01)
// ---------------------------------------------------------------------------

/// One crate-root name and what it resolves to: a top-level module (the
/// path's first real segment), or `lib` for a non-`mod`, non-`use` item.
#[derive(Debug, PartialEq, Eq)]
enum LibRoot {
    Module(String),
    Lib,
}

/// Every name `src/lib.rs` exports at the crate root. `use` items resolve by
/// the path's first real segment (`pub use daemon::webhook;` ->
/// `webhook: Module("daemon")`; `pub use crate::shell::sbx as sandbox;` ->
/// `sandbox: Module("shell")`); a use group repeats the prefix for every
/// name. Any other top-level item (`fn`, `static`, `struct`, `thread_local!`,
/// …) resolves to `lib`. Test-only items are skipped.
fn lib_roots(file: &syn::File) -> BTreeMap<String, LibRoot> {
    let mut roots = BTreeMap::new();
    for item in &file.items {
        if is_test_only(item_attrs(item)) {
            continue;
        }
        match item {
            Item::Use(u) => {
                let mut bindings = Vec::new();
                use_bindings(&u.tree, None, &mut bindings);
                for (name, module) in bindings {
                    roots.insert(name, LibRoot::Module(module));
                }
            }
            Item::Mod(m) => {
                roots.insert(m.ident.to_string(), LibRoot::Module(m.ident.to_string()));
            }
            _ => {
                let name = top_item_name(item);
                if let Some(name) = name {
                    roots.insert(name, LibRoot::Lib);
                }
            }
        }
    }
    roots
}

/// The `(name, module)` pairs a crate-root `use` tree binds. The module is
/// the path's first segment after an optional `crate::` or `self::`, taken
/// per binding, so `use crate::{a::x, b::y as z};` binds `x` to `a` and `z`
/// to `b`. A rename binds its new name. A glob binds nothing.
fn use_bindings(tree: &UseTree, module: Option<&str>, out: &mut Vec<(String, String)>) {
    match tree {
        UseTree::Path(p) => {
            let seg = p.ident.to_string();
            match module {
                None if seg == "crate" || seg == "self" => use_bindings(&p.tree, None, out),
                None => use_bindings(&p.tree, Some(&seg), out),
                Some(m) => use_bindings(&p.tree, Some(m), out),
            }
        }
        UseTree::Name(n) => {
            if let Some(m) = module {
                out.push((n.ident.to_string(), m.to_string()));
            }
        }
        UseTree::Rename(r) => {
            if let Some(m) = module {
                out.push((r.rename.to_string(), m.to_string()));
            }
        }
        UseTree::Glob(_) => {}
        UseTree::Group(g) => {
            for t in &g.items {
                use_bindings(t, module, out);
            }
        }
    }
}

/// The name a non-`use`, non-`mod` top-level item binds: the ident of an
/// item that carries one, `impl`-nothing for an inherent impl block.
fn top_item_name(item: &Item) -> Option<String> {
    match item {
        Item::Fn(i) => Some(i.sig.ident.to_string()),
        Item::Static(i) => Some(i.ident.to_string()),
        Item::Const(i) => Some(i.ident.to_string()),
        Item::Struct(i) => Some(i.ident.to_string()),
        Item::Enum(i) => Some(i.ident.to_string()),
        Item::Union(i) => Some(i.ident.to_string()),
        Item::Type(i) => Some(i.ident.to_string()),
        Item::Trait(i) => Some(i.ident.to_string()),
        Item::TraitAlias(i) => Some(i.ident.to_string()),
        Item::Macro(i) => i.ident.as_ref().map(|id| id.to_string()),
        _ => None,
    }
}

/// Where a `crate::T` reference lands, in order: a source module; a
/// crate-root alias (the module its path names); a `lib.rs` root item
/// (`lib`); otherwise unresolved.
fn resolve_target(
    target: &str,
    modules: &BTreeSet<String>,
    roots: &BTreeMap<String, LibRoot>,
) -> Option<String> {
    if modules.contains(target) {
        return Some(target.to_string());
    }
    match roots.get(target) {
        Some(LibRoot::Module(m)) if modules.contains(m) => Some(m.clone()),
        Some(LibRoot::Module(_)) => None,
        Some(LibRoot::Lib) => Some("lib".to_string()),
        None => None,
    }
}
