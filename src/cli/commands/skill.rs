//! `daemoneye skill list | info <name> | check` — read-only views over the
//! scan of `~/.daemoneye/skills/` (design § 8). Nothing here installs,
//! updates or removes; no daemon is needed, the disk is read directly.

use std::process;

use clap::Subcommand;

use crate::config::diagnostic::Diagnostic;
use crate::config::skills_dir;
use crate::skills::readiness::RealHost;
use crate::skills::store::{Entry, Scan, scan};

/// The `daemoneye skill` subcommands.
#[derive(Subcommand)]
pub enum SkillCommands {
    /// List every installed skill: name, status, validity, readiness and a
    /// cut-down description.
    List,
    /// Show every readout field, diagnostic and lock entry for one skill.
    Info {
        /// The skill's directory name
        name: String,
    },
    /// Print every diagnostic of every skill and of the lock file, then a
    /// count. Exits 1 when any diagnostic is an error.
    Check,
    /// Install a skill from a local directory, a .zip / .skill / .tar.gz /
    /// .tgz file, an https archive or SKILL.md URL, or a git repository
    /// (owner/repo[/path…][@ref], or any git URL) into
    /// ~/.daemoneye/skills/.
    Install {
        /// The source: a local directory, a .zip / .skill / .tar.gz / .tgz
        /// file, an https archive URL (.zip/.skill/.tar.gz/.tgz) or a
        /// direct SKILL.md URL, the GitHub shorthand
        /// owner/repo[/path…][@ref], or a git URL (https/ssh/git, or the
        /// scp form user@host:path)
        source: String,
        /// Install the skill with this name from a source holding several
        #[arg(long, value_name = "N")]
        name: Option<String>,
        /// Skip the confirmation question
        #[arg(long)]
        yes: bool,
    },
    /// Bring an installed skill up to date with its source.
    Update {
        /// The skill's directory name
        name: String,
        /// Fetch this ref instead of the recorded one (git sources only)
        #[arg(long, value_name = "R")]
        r#ref: Option<String>,
        /// Replace local modifications without asking
        #[arg(long)]
        force: bool,
        /// Skip the confirmation question
        #[arg(long)]
        yes: bool,
    },
    /// Remove an installed skill: its directory and its lock entry.
    Remove {
        /// The skill's directory name
        name: String,
        /// Skip the confirmation question
        #[arg(long)]
        yes: bool,
    },
}

/// `daemoneye skill <cmd>` — dispatch. The read-only verbs render over a
/// scan; install and remove run the pipeline, which reads `skills_dir()`
/// and `skills_quarantine_dir()` itself.
pub fn run_skill(cmd: SkillCommands) -> anyhow::Result<()> {
    match cmd {
        // The pipeline has returned (and its quarantine dropped) before
        // the exit: a refusal exits 1.
        SkillCommands::Install { source, name, yes } => {
            let code = run_install(&source, name.as_deref(), yes)?;
            if code != 0 {
                process::exit(code);
            }
        }
        SkillCommands::Update {
            name,
            r#ref,
            force,
            yes,
        } => {
            let code = run_update(&name, r#ref.as_deref(), force, yes)?;
            if code != 0 {
                process::exit(code);
            }
        }
        SkillCommands::Remove { name, yes } => {
            let code = run_remove(&name, yes)?;
            if code != 0 {
                process::exit(code);
            }
        }
        _ => {
            let root = skills_dir();
            let scan = scan(&root);
            match cmd {
                SkillCommands::List => print!("{}", render_list(&scan, &root)),
                SkillCommands::Info { name } => match render_info(&scan, &name) {
                    Some(text) => print!("{text}"),
                    None => {
                        eprint!(
                            "{render_info_unknown}",
                            render_info_unknown = render_unknown(&scan, &name)
                        );
                        process::exit(1);
                    }
                },
                SkillCommands::Check => {
                    print!("{}", render_check(&scan));
                    let code = check_exit_code(&scan);
                    if code != 0 {
                        process::exit(code);
                    }
                }
                SkillCommands::Install { .. }
                | SkillCommands::Update { .. }
                | SkillCommands::Remove { .. } => {}
            }
        }
    }
    Ok(())
}

/// The `y`/`N` question: reads one line from stdin. Off a terminal without
/// `--yes` the caller refuses instead of asking.
fn confirm(question: &str) -> bool {
    print!("{question} ");
    use std::io::Write as _;
    let _ = std::io::stdout().flush();
    let mut input = String::new();
    if std::io::stdin().read_line(&mut input).is_err() {
        return false;
    }
    input.trim().eq_ignore_ascii_case("y")
}

/// The stdin terminal check: without `--yes`, install and remove refuse off
/// a terminal rather than reading a piped answer.
fn stdin_is_terminal() -> bool {
    use std::io::IsTerminal as _;
    std::io::stdin().is_terminal()
}

/// The off-terminal refusal: a message and the exit code the caller
/// returns, without `process::exit` — the caller's `Ok`/`Err` return lets
/// the `Prepared` (and the quarantine) drop normally.
fn off_terminal_refusal(verb: &str) -> anyhow::Result<i32> {
    eprintln!("refusing to {verb} off a terminal without --yes; pass --yes to skip the question");
    Ok(1)
}

/// `daemoneye skill install <source> [--name n] [--yes]`.
fn run_install(source: &str, name: Option<&str>, yes: bool) -> anyhow::Result<i32> {
    let skills_dir = skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    let prepared = match crate::skills::install::prepare_install(
        source,
        name,
        &skills_dir,
        &quarantine_root,
    ) {
        Ok(prepared) => prepared,
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(1);
        }
    };
    print!("{}", prepared.render_plan());
    let selected = prepared.plan.name.clone();
    let spec = prepared.plan.source_spec.clone();
    let file_count = prepared.plan.files.len();
    // The pinned identity the success line ends with: a git commit, or
    // an archive's sha256.
    let pinned = match (&prepared.commit, &prepared.plan.sha256) {
        (Some(commit), _) => Some(format!(" at {}", &commit[..commit.len().min(7)])),
        (None, Some(sha256)) => Some(format!(" (sha256 {})", &sha256[..sha256.len().min(12)])),
        (None, None) => None,
    };
    if let Some(skill_md) = read_selected_skill_md(prepared.quarantine_path(), &prepared.selected) {
        print!("{skill_md}");
    }
    if !yes {
        if !stdin_is_terminal() {
            return off_terminal_refusal("install");
        }
        if !confirm(&format!("Install {selected}? [y/N]")) {
            println!("Cancelled.");
            return Ok(0);
        }
    }
    match crate::skills::install::commit_install(prepared, &skills_dir) {
        Ok(()) => {
            let plural = if file_count == 1 { "file" } else { "files" };
            let pinned = pinned.unwrap_or_default();
            println!("installed {selected} ({file_count} {plural}) from {spec}{pinned}");
        }
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(1);
        }
    }
    Ok(0)
}

/// `daemoneye skill update <name> [--ref R] [--force] [--yes]`.
fn run_update(name: &str, new_ref: Option<&str>, force: bool, yes: bool) -> anyhow::Result<i32> {
    let skills_dir = skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    let outcome = match crate::skills::install::prepare_update(
        name,
        new_ref,
        force,
        &skills_dir,
        &quarantine_root,
    ) {
        Ok(outcome) => outcome,
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(1);
        }
    };
    let prepared_update = match outcome {
        crate::skills::install::UpdateOutcome::UpToDate(u) => {
            println!("{} is up to date ({})", u.name, u.current);
            return Ok(0);
        }
        crate::skills::install::UpdateOutcome::Prepared(p) => p,
    };
    print!("{}", prepared_update.render());
    if let Some(skill_md) =
        read_selected_skill_md(prepared_update.quarantine_path(), &prepared_update.selected)
    {
        print!("{skill_md}");
    }
    if !yes {
        if !stdin_is_terminal() {
            return off_terminal_refusal("update");
        }
        if !confirm(&format!("Update {name}? [y/N]")) {
            println!("Cancelled.");
            return Ok(0);
        }
    }
    let update = &prepared_update.update;
    let old = update
        .old_commit
        .clone()
        .unwrap_or_else(|| update.old_hash.clone());
    let new = update
        .new_commit
        .clone()
        .unwrap_or_else(|| update.plan.content_hash.clone());
    match crate::skills::install::commit_update(*prepared_update, &skills_dir) {
        Ok(()) if old == new => match new_ref {
            Some(r) => println!("updated {name}: now follows {r} ({new})"),
            None => println!("updated {name}: local changes replaced ({new})"),
        },
        Ok(()) => println!("updated {name}: {old} → {new}"),
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(1);
        }
    }
    Ok(0)
}

/// The selected `SKILL.md`'s text, for the approval prompt.
fn read_selected_skill_md(
    quarantine: &std::path::Path,
    selected: &crate::skills::install::Candidate,
) -> Option<String> {
    let path = quarantine
        .join(&selected.rel_dir)
        .join(&selected.skill_md_name);
    std::fs::read_to_string(path).ok()
}

/// `daemoneye skill remove <name> [--yes]`.
fn run_remove(name: &str, yes: bool) -> anyhow::Result<i32> {
    if !yes {
        if !stdin_is_terminal() {
            return off_terminal_refusal("remove");
        }
        if !confirm(&format!("Remove {name}? [y/N]")) {
            println!("Cancelled.");
            return Ok(0);
        }
    }
    let skills_dir = skills_dir();
    let quarantine_root = crate::config::skills_quarantine_dir();
    match crate::skills::install::remove(&skills_dir, &quarantine_root, name) {
        Ok(note) => {
            if note.is_empty() {
                println!("removed {name}");
            } else {
                println!("removed {name} ({note})");
            }
        }
        Err(refusal) => {
            eprintln!("{refusal}");
            return Ok(1);
        }
    }
    Ok(0)
}

/// `skill check`'s exit code: 1 when any diagnostic of any skill or of the
/// lock file is an `Error`, otherwise 0.
pub(crate) fn check_exit_code(scan: &Scan) -> i32 {
    let has_error = scan
        .entries
        .iter()
        .flat_map(|e| e.diagnostics.iter())
        .chain(scan.lock_diagnostics.iter())
        .any(|d| d.severity == crate::config::diagnostic::Severity::Error)
        || scan.entries.iter().any(|entry| {
            let ignored = entry
                .skill
                .as_ref()
                .map(|s| s.ignored.clone())
                .unwrap_or_default();
            crate::skills::audit::audit_dir(&entry.path, &ignored)
                .iter()
                .any(|f| f.level == crate::skills::audit::Level::Dangerous)
        });
    i32::from(has_error)
}

/// `skill list` — one line per entry, or `no skills installed in <path>`.
pub fn render_list(scan: &Scan, root: &std::path::Path) -> String {
    if scan.entries.is_empty() && scan.missing.is_empty() {
        return format!("no skills installed in {}\n", root.display());
    }
    let mut out = String::new();
    for entry in &scan.entries {
        out.push_str(&list_line(entry));
    }
    for (name, _entry) in &scan.missing {
        out.push_str(&format!("{name}  missing  invalid\n"));
    }
    out
}

/// One `skill list` line: name, status, valid/invalid, readiness, description.
fn list_line(entry: &Entry) -> String {
    let host = RealHost;
    let readiness = match &entry.skill {
        Some(skill) => {
            let missing = skill.requirements.missing(&host);
            if missing.is_empty() {
                "ready".to_string()
            } else {
                format!(
                    "needs: {}",
                    missing
                        .iter()
                        .map(|m| m.to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            }
        }
        None => "needs: unknown (invalid)".to_string(),
    };
    let description = entry
        .skill
        .as_ref()
        .map(|s| s.description.as_str())
        .unwrap_or("");
    format!(
        "{}  {}  {}  {}  {}\n",
        entry.name,
        entry.status.render(),
        entry.valid_word(),
        readiness,
        cut(description, 60)
    )
}

/// Cut `text` to at most `max` characters, appending `…` when cut.
fn cut(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let cut: String = text.chars().take(max).collect();
    format!("{cut}…")
}

/// `skill info <name>` — the full readout, or `None` for an unknown name.
pub fn render_info(scan: &Scan, name: &str) -> Option<String> {
    let entry = scan.entry(name)?;
    let mut out = String::new();
    out.push_str(&format!("{}  {}\n", entry.name, entry.path.display()));
    out.push_str(&format!("status: {}\n", entry.status.render()));
    out.push_str(&format!(
        "valid: {} ({})\n",
        entry.is_valid(),
        entry.valid_word()
    ));
    if let Some(skill) = &entry.skill {
        out.push_str(&format!("name: {}\n", skill.name));
        out.push_str(&format!("description: {}\n", skill.description));
        if let Some(w) = &skill.when_to_use {
            out.push_str(&format!("when_to_use: {w}\n"));
        }
        for (label, field) in [
            ("license", &skill.license),
            ("compatibility", &skill.compatibility),
            ("version", &skill.version),
            ("homepage", &skill.homepage),
        ] {
            if let Some(v) = field {
                out.push_str(&format!("{label}: {v}\n"));
            }
        }
        out.push_str(&format!("model_invocable: {}\n", skill.model_invocable));
        out.push_str(&format!("user_invocable: {}\n", skill.user_invocable));
        if let Some(hint) = &skill.argument_hint {
            out.push_str(&format!("argument-hint: {hint}\n"));
        }
        if !skill.tags.is_empty() {
            out.push_str(&format!("tags: {}\n", skill.tags.join(", ")));
        }
        out.push_str(&format!("body_bytes: {}\n", skill.body.len()));
        out.push_str(&format!(
            "requirements: {}\n",
            render_requirements(&skill.requirements)
        ));
        let host = RealHost;
        let missing = skill.requirements.missing(&host);
        if missing.is_empty() {
            out.push_str("ready: yes\n");
        } else {
            out.push_str(&format!(
                "ready: no — needs: {}\n",
                missing
                    .iter()
                    .map(|m| m.to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        out.push_str(&format!(
            "ignored: {}\n",
            if skill.ignored.is_empty() {
                "(none)".to_string()
            } else {
                skill.ignored.join(", ")
            }
        ));
    }
    if entry.diagnostics.is_empty() {
        out.push_str("diagnostics: none\n");
    } else {
        out.push_str("diagnostics:\n");
        for d in &entry.diagnostics {
            out.push_str(&format!("  {d}\n"));
        }
    }
    match &entry.lock_entry {
        Some(lock) => out.push_str(&format!("lock: {}\n", render_lock_entry(lock))),
        None => out.push_str("lock: (none — untracked)\n"),
    }
    Some(out)
}

/// The requirements, rendered readably for `skill info`.
fn render_requirements(r: &crate::skills::readiness::Requirements) -> String {
    let mut parts = Vec::new();
    if !r.os.is_empty() {
        parts.push(format!("os: {}", r.os.join(", ")));
    }
    if !r.bins.is_empty() {
        parts.push(format!("bins: {}", r.bins.join(", ")));
    }
    for group in &r.any_bins {
        parts.push(format!("any of: {}", group.join(", ")));
    }
    if !r.env.is_empty() {
        parts.push(format!("env: {}", r.env.join(", ")));
    }
    if parts.is_empty() {
        "(none)".to_string()
    } else {
        parts.join("; ")
    }
}

/// One lock entry, rendered for `skill info`.
fn render_lock_entry(lock: &crate::skills::lock::LockEntry) -> String {
    let mut out = format!(
        "content_hash {} installed_at {} origin {}",
        lock.content_hash,
        lock.installed_at,
        match lock.origin {
            crate::skills::lock::Origin::Installed => "installed",
            crate::skills::lock::Origin::Authored => "authored",
        }
    );
    if let Some(source) = &lock.source {
        let kind = match source.kind {
            crate::skills::lock::LockSourceKind::Git => "git",
            crate::skills::lock::LockSourceKind::Local => "local",
            crate::skills::lock::LockSourceKind::Archive => "archive",
            crate::skills::lock::LockSourceKind::Url => "url",
            crate::skills::lock::LockSourceKind::Authored => "authored",
        };
        out.push_str(&format!(" source {kind}:{}", source.spec));
    } else {
        out.push_str(" source (none)");
    }
    if let Some(commit) = &lock.commit {
        out.push_str(&format!(" commit {commit}"));
    }
    if let Some(sha) = &lock.sha256 {
        out.push_str(&format!(" sha256 {sha}"));
    }
    if !lock.audit_warnings.is_empty() {
        out.push_str(&format!(
            " audit_warnings: {}",
            lock.audit_warnings.join(", ")
        ));
    }
    out
}

/// The `skill info nope` refusal, naming the installed names.
pub fn render_unknown(scan: &Scan, name: &str) -> String {
    let names: Vec<&str> = scan.entries.iter().map(|e| e.name.as_str()).collect();
    format!(
        "no skill named '{name}'. installed: {}\n",
        if names.is_empty() {
            "(none)".to_string()
        } else {
            names.join(", ")
        }
    )
}

/// `skill check` — every diagnostic of every skill and of the lock file, as
/// `<severity> <file> <key path>: <message>`, then a count line. Each
/// installed skill is also audited: its findings join the diagnostics as
/// `error` (dangerous) and `warning`, on `<skill>/<file>`.
pub fn render_check(scan: &Scan) -> String {
    let mut all: Vec<(String, Diagnostic)> = scan
        .entries
        .iter()
        .flat_map(|e| e.diagnostics.iter().cloned())
        .chain(scan.lock_diagnostics.iter().cloned())
        .map(|d| (check_line(&d), d))
        .collect();
    for entry in &scan.entries {
        let ignored = entry
            .skill
            .as_ref()
            .map(|s| s.ignored.clone())
            .unwrap_or_default();
        for finding in crate::skills::audit::audit_dir(&entry.path, &ignored) {
            let diagnostic = audit_diagnostic(&entry.name, &finding);
            all.push((check_line(&diagnostic), diagnostic));
        }
    }
    if all.is_empty() {
        return "no problems found\n".to_string();
    }
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = String::new();
    for (line, _) in &all {
        out.push_str(line);
        out.push('\n');
    }
    let errors = all
        .iter()
        .filter(|(_, d)| d.severity == crate::config::diagnostic::Severity::Error)
        .count();
    let warnings = all.len() - errors;
    out.push_str(&format!(
        "{} diagnostic{}: {} error{}, {} warning{}\n",
        all.len(),
        plural(all.len()),
        errors,
        plural(errors),
        warnings,
        plural(warnings)
    ));
    out
}

/// One check line: `<severity> <file> <key path>: <message>`.
fn check_line(d: &Diagnostic) -> String {
    let key = if d.path.is_empty() {
        "-".to_string()
    } else {
        d.path.to_string()
    };
    format!("{} {} {}: {}", d.severity, d.file, key, d.message)
}

/// One audit finding as a check diagnostic: `dangerous` is an `error`,
/// `warning` a `warning`; the file is `<skill>/<relative path>` and the
/// message carries the rule and the line.
fn audit_diagnostic(skill: &str, finding: &crate::skills::audit::Finding) -> Diagnostic {
    let severity = match finding.level {
        crate::skills::audit::Level::Dangerous => crate::config::diagnostic::Severity::Error,
        crate::skills::audit::Level::Warning => crate::config::diagnostic::Severity::Warning,
    };
    let line = match finding.line {
        Some(line) => format!(" at line {line}"),
        None => String::new(),
    };
    let count = match finding.count {
        Some(n) => format!(" ({n} lines match)"),
        None => String::new(),
    };
    Diagnostic::new(
        severity,
        crate::config::diagnostic::KeyPath::new().key(finding.rule),
        &format!("{skill}/{}", finding.file),
        format!(
            "[{}] {}{}{}",
            finding.level.word(),
            finding.message,
            line,
            count
        ),
    )
}

fn plural(n: usize) -> &'static str {
    if n == 1 { "" } else { "s" }
}

#[cfg(test)]
#[path = "skill_tests.rs"]
mod tests;
