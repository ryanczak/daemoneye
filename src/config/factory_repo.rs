//! The per-repo factory configuration, `<repo>/.daemoneye/factory.toml`:
//! the toolchain presets, resolution, the refusals, the loader and toolchain
//! detection. This file is not `config.toml`; nothing here joins `Config`.

use std::path::Path;

use serde::Deserialize;

use crate::util::{Unreadable, read_inside};

/// The toolchain a repo's gates run against. `custom` supplies every gate
/// itself; the others have a fixed preset.
#[derive(Debug, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum RepoPreset {
    Rust,
    Go,
    Python,
    TypeScript,
    Custom,
}

impl RepoPreset {
    /// The lowercase name the file writes, matching the serde rename.
    pub fn as_str(&self) -> &'static str {
        match self {
            RepoPreset::Rust => "rust",
            RepoPreset::Go => "go",
            RepoPreset::Python => "python",
            RepoPreset::TypeScript => "typescript",
            RepoPreset::Custom => "custom",
        }
    }

    /// The toolchain named by a marker file, if any.
    fn from_marker(file: &str) -> Option<Self> {
        match file {
            "Cargo.toml" => Some(Self::Rust),
            "go.mod" => Some(Self::Go),
            "pyproject.toml" => Some(Self::Python),
            "package.json" => Some(Self::TypeScript),
            _ => None,
        }
    }
}

/// The `[gates]` table as written: every key optional, the preset fills
/// what is missing.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawGates {
    setup: Option<Vec<String>>,
    format: Option<String>,
    build: Option<String>,
    lint: Option<String>,
    test: Option<String>,
    fix: Option<String>,
    check: Option<String>,
    filter: Option<String>,
}

/// The `[docs]` table as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawDocs {
    root: Option<String>,
    architecture: Option<String>,
}

/// The `[watch]` table as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawWatch {
    protected: Option<Vec<String>>,
    manifests: Option<Vec<String>>,
}

/// The `[sandbox]` table as written.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSandbox {
    profile: Option<String>,
}

/// `factory.toml` as written: every field optional so resolution can tell
/// "not set" from "set".
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawFactoryRepo {
    preset: Option<RepoPreset>,
    gates: Option<RawGates>,
    docs: Option<RawDocs>,
    watch: Option<RawWatch>,
    sandbox: Option<RawSandbox>,
    /// Nothing reads it since 2.27.0.
    executor: Option<toml::Value>,
}

/// A resolved factory configuration: every value filled in, either from the
/// file or from the preset.
#[derive(Debug, Clone, PartialEq)]
pub struct RepoConfig {
    /// The preset the file names.
    pub preset: RepoPreset,
    /// Commands run once in a fresh worktree.
    pub setup: Vec<String>,
    /// The format gate.
    pub format: String,
    /// The build gate.
    pub build: String,
    /// The lint gate.
    pub lint: String,
    /// The test gate.
    pub test: String,
    /// Puts the files into the format that the format gate wants. It runs
    /// after each reply of the executor that changed a file; empty for none.
    pub fix: String,
    /// The quick check after that; empty for none.
    pub check: String,
    /// What the test gate gets at its end to run only some tests, with `{}`
    /// for their name; empty when that cannot be said.
    pub filter: String,
    /// The directory holding STANDARDS.md, WORKFLOW.md and milestones/.
    pub docs_root: String,
    /// The architecture doc.
    pub docs_architecture: String,
    /// Paths a diff touching parks the run.
    pub protected: Vec<String>,
    /// Paths a diff touching parks it as a dependency change.
    pub manifests: Vec<String>,
    /// The `[sandbox.profile.<name>]` override, if any.
    pub sandbox_profile: Option<String>,
}

impl RepoConfig {
    /// The four gates by their names, in the order in which they run.
    pub fn gates(&self) -> [(&'static str, &str); 4] {
        [
            ("format", &self.format),
            ("build", &self.build),
            ("lint", &self.lint),
            ("test", &self.test),
        ]
    }
}

const DEFAULT_DOCS_ROOT: &str = "docs/dev";
const DEFAULT_DOCS_ARCHITECTURE: &str = "docs/architecture.md";

/// The rust preset's exact gate commands and manifests.
const RUST: (Option<&str>, &str, &str, &str, &str, &[&str]) = (
    None,
    "cargo fmt --all -- --check",
    "cargo build",
    "cargo clippy --all-targets -- -D warnings",
    "cargo test",
    &["Cargo.toml", "Cargo.lock"],
);

/// The go preset's exact gate commands and manifests.
const GO: (Option<&str>, &str, &str, &str, &str, &[&str]) = (
    None,
    "test -z \"$(gofmt -l .)\"",
    "go build ./...",
    "go vet ./...",
    "go test ./...",
    &["go.mod", "go.sum"],
);

/// The python preset's exact gate commands and manifests.
const PYTHON: (Option<&str>, &str, &str, &str, &str, &[&str]) = (
    None,
    "ruff format --check .",
    "python -m compileall -q .",
    "ruff check .",
    "pytest",
    &[
        "pyproject.toml",
        "requirements.txt",
        "uv.lock",
        "poetry.lock",
    ],
);

/// The typescript preset's exact gate commands and manifests.
const TYPESCRIPT: (Option<&str>, &str, &str, &str, &str, &[&str]) = (
    Some("npm ci"),
    "npx prettier --check .",
    "npx tsc --noEmit",
    "npx eslint .",
    "npm test",
    &[
        "package.json",
        "package-lock.json",
        "pnpm-lock.yaml",
        "yarn.lock",
    ],
);

fn preset_row(
    preset: RepoPreset,
) -> (
    Option<&'static str>,
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
) {
    match preset {
        RepoPreset::Rust => RUST,
        RepoPreset::Go => GO,
        RepoPreset::Python => PYTHON,
        RepoPreset::TypeScript => TYPESCRIPT,
        RepoPreset::Custom => (None, "", "", "", "", &[]),
    }
}

/// What each preset has for the executor's work: the format fix, the quick
/// check and the test filter. The check looks at the tests' code as well.
fn preset_aids(preset: RepoPreset) -> [&'static str; 3] {
    match preset {
        RepoPreset::Rust => ["cargo fmt --all", "cargo check --all-targets", "{}"],
        RepoPreset::Go => ["gofmt -w .", "go vet ./...", "-run {}"],
        RepoPreset::Python => ["ruff format .", "ruff check .", "-k {}"],
        RepoPreset::TypeScript => ["npx prettier --write .", "npx tsc --noEmit", "-- -t {}"],
        RepoPreset::Custom => ["", "", ""],
    }
}

/// Parse and resolve `factory.toml` text into a fully-filled config. The
/// refusals each name the dotted key they concern.
pub fn resolve_factory_repo(text: &str) -> Result<RepoConfig, Vec<String>> {
    let raw: RawFactoryRepo = toml::from_str(text).map_err(|e| vec![e.to_string()])?;
    resolve_raw(raw)
}

fn resolve_raw(raw: RawFactoryRepo) -> Result<RepoConfig, Vec<String>> {
    let mut refusals = Vec::new();
    let Some(preset) = raw.preset else {
        return Err(vec![
            "preset is required — name one of rust, go, python, \
                         typescript or custom"
                .to_string(),
        ]);
    };
    let (preset_setup, preset_format, preset_build, preset_lint, preset_test, preset_manifests) =
        preset_row(preset);

    let gates = raw.gates.unwrap_or_default();
    if let Some(setup) = &gates.setup {
        for (i, command) in setup.iter().enumerate() {
            if command.trim().is_empty() {
                refusals.push(format!(
                    "gates.setup[{i}] is empty — a setup command \
                                       must have text"
                ));
            }
        }
    }
    let format = gates.format.unwrap_or_else(|| preset_format.to_string());
    let build = gates.build.unwrap_or_else(|| preset_build.to_string());
    let lint = gates.lint.unwrap_or_else(|| preset_lint.to_string());
    let test = gates.test.unwrap_or_else(|| preset_test.to_string());
    for (key, command) in [
        ("gates.format", &format),
        ("gates.build", &build),
        ("gates.lint", &lint),
        ("gates.test", &test),
    ] {
        if command.trim().is_empty() {
            refusals.push(format!("{key} is empty — a gate command must have text"));
        }
    }

    // Each belongs to a gate. A repository with a gate of its own may keep its
    // code elsewhere or in another form, so the preset's is not used then.
    let [preset_fix, preset_check, preset_filter] = preset_aids(preset);
    let aid = |own: Option<String>, preset: &str, fits: bool| {
        own.unwrap_or_else(|| if fits { preset } else { "" }.to_string())
            .trim()
            .to_string()
    };
    let fix = aid(gates.fix, preset_fix, format == preset_format);
    let check = aid(gates.check, preset_check, build == preset_build);
    let filter = aid(gates.filter, preset_filter, test == preset_test);
    if !filter.is_empty() && !filter.contains("{}") {
        refusals.push(format!(
            "gates.filter `{filter}` has no `{{}}` — that is where the name of the test goes"
        ));
    }

    let docs = raw.docs.unwrap_or_default();
    if raw.executor.is_some() {
        refusals.push(
            "executor was removed in 2.27.0, and nothing reads its project_id any more — delete \
             the table"
                .to_string(),
        );
    }
    let docs_root = docs
        .root
        .clone()
        .unwrap_or_else(|| DEFAULT_DOCS_ROOT.to_string());
    let docs_architecture = docs
        .architecture
        .clone()
        .unwrap_or_else(|| DEFAULT_DOCS_ARCHITECTURE.to_string());

    let watch = raw.watch.unwrap_or_default();
    let manifests = watch
        .manifests
        .clone()
        .unwrap_or_else(|| preset_manifests.iter().map(|m| m.to_string()).collect());
    let protected = watch.protected.clone().unwrap_or_else(|| {
        vec![
            path_in_root(&docs_root, "STANDARDS.md"),
            path_in_root(&docs_root, "WORKFLOW.md"),
            docs_architecture.clone(),
        ]
    });

    for (key, path) in std::iter::once(("docs.root", docs_root.as_str()))
        .chain(std::iter::once((
            "docs.architecture",
            docs_architecture.as_str(),
        )))
        .chain(protected.iter().map(|p| ("watch.protected", p.as_str())))
        .chain(manifests.iter().map(|m| ("watch.manifests", m.as_str())))
    {
        if let Some(problem) = path_problem(path) {
            refusals.push(format!(
                "{key} `{path}` {problem} — a path must stay inside the repo"
            ));
        }
    }

    refusals.extend(pattern_refusals(watch.protected.as_deref(), &manifests));

    if !refusals.is_empty() {
        return Err(refusals);
    }

    Ok(RepoConfig {
        preset,
        setup: gates
            .setup
            .unwrap_or_else(|| preset_setup.map(str::to_string).into_iter().collect()),
        format,
        build,
        lint,
        test,
        fix,
        check,
        filter,
        docs_root,
        docs_architecture,
        protected,
        manifests,
        sandbox_profile: raw.sandbox.and_then(|s| s.profile),
    })
}

/// Why entries of `[watch]` are not what they stand for.
fn pattern_refusals(protected: Option<&[String]>, manifests: &[String]) -> Vec<String> {
    let mut refusals = Vec::new();
    // Neither is a pattern, and one written as such would match nothing. Only
    // what the file has is looked at: the rest is made from `[docs]`.
    for path in protected.iter().copied().flatten() {
        if path.trim() != path || path.starts_with('!') || path.contains(['*', '?', '\\']) {
            refusals.push(format!(
                "watch.protected `{path}` is not a plain path — name a file, or a directory to \
                 protect all that is in it"
            ));
        }
    }
    for name in manifests {
        let plain = matches!(
            Path::new(name).components().next(),
            Some(std::path::Component::Normal(_))
        );
        // An absolute path and one with `..` have their refusal above.
        if path_problem(name).is_none()
            && (!plain
                || name.trim() != name
                || name.starts_with('!')
                || name.contains(['/', '*', '?', '\\']))
        {
            refusals.push(format!(
                "watch.manifests `{name}` is not a file name — a name alone matches the file in \
                 every directory"
            ));
        }
    }
    refusals
}

fn path_in_root(root: &str, file: &str) -> String {
    Path::new(root).join(file).to_string_lossy().into_owned()
}

/// Why a path may not be used, if it may not.
fn path_problem(path: &str) -> Option<&'static str> {
    let p = Path::new(path);
    if p.is_absolute() {
        return Some("is absolute");
    }
    if p.components().any(|c| c == std::path::Component::ParentDir) {
        return Some("has a `..` component");
    }
    None
}

/// The `factory.toml` text that the setup proposes for a preset: its four
/// gates, to be seen and changed, and where the docs are. `custom` has no
/// gates to write.
pub fn generate_factory_toml(preset: RepoPreset) -> Result<String, String> {
    if preset == RepoPreset::Custom {
        return Err(
            "the preset custom has no gates of its own: write .daemoneye/factory.toml with \
             preset = \"custom\" and the format, build, lint and test of [gates], then add the \
             repository"
                .to_string(),
        );
    }
    let (_, format, build, lint, test, _) = preset_row(preset);
    Ok(format!(
        "# .daemoneye/factory.toml — written by `daemoneye factory`.\n\
         # What is left out has the preset's value.\n\n\
         preset = \"{}\"\n\n\
         [gates]\nformat = {format:?}\nbuild = {build:?}\nlint = {lint:?}\ntest = {test:?}\n\n\
         [docs]\narchitecture = {DEFAULT_DOCS_ARCHITECTURE:?}\nroot = {DEFAULT_DOCS_ROOT:?}\n",
        preset.as_str()
    ))
}

/// The most bytes a `factory.toml` has.
const CONFIG_CAP: u64 = 1024 * 1024;

/// Read and resolve `<repo>/.daemoneye/factory.toml`. A missing file is a
/// refusal that says how to make one. The repository can be anybody's, so
/// only a regular file inside it is read.
pub fn load_factory_repo(repo: &Path) -> Result<RepoConfig, Vec<String>> {
    let path = repo.join(".daemoneye").join("factory.toml");
    let shown = path.display();
    let missing = || {
        vec![format!(
            "{shown}: no factory configuration — `daemoneye factory add` makes one"
        )]
    };
    let root = std::fs::canonicalize(repo).map_err(|_| missing())?;
    let bytes = read_inside(&root, &path, CONFIG_CAP).map_err(|e| match e {
        Unreadable::Io(e) if e.kind() == std::io::ErrorKind::NotFound => missing(),
        Unreadable::Io(e) => vec![format!("cannot read {shown}: {e}")],
        Unreadable::Outside => vec![format!("{shown} leads out of the repository")],
        Unreadable::NotRegular => vec![format!("{shown} is not a regular file")],
        Unreadable::TooBig => vec![format!("{shown} is over 1 MiB")],
    })?;
    resolve_factory_repo(&String::from_utf8_lossy(&bytes)).map_err(|mut problems| {
        if let Some(first) = problems.first_mut() {
            *first = format!("{shown}: {first}");
        }
        problems
    })
}

/// The toolchain a repo directory carries, from the first marker file
/// present: `Cargo.toml`, then `go.mod`, then `pyproject.toml`, then
/// `package.json`. No marker names no preset.
pub fn detect_preset(repo: &Path) -> Option<RepoPreset> {
    ["Cargo.toml", "go.mod", "pyproject.toml", "package.json"]
        .iter()
        .find(|marker| repo.join(marker).is_file())
        .and_then(|marker| RepoPreset::from_marker(marker))
}

#[cfg(test)]
#[path = "factory_repo_tests.rs"]
mod tests;
