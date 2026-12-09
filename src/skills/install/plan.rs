//! The install plan: what an install (or an update) would do, shown
//! before approval, and its rendering for the CLI and the chat panel.
//! Pure.

/// The plan: what an install would do, shown before approval.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    /// The installed name — the skill's frontmatter `name`.
    pub name: String,
    /// The source kind (`local` here) and the spec as the user gave it.
    pub source_kind: &'static str,
    pub source_spec: String,
    /// `sha256:…` over the selected directory.
    pub content_hash: String,
    /// The archive's own sha256 (lowercase hex), for an archive source.
    pub sha256: Option<String>,
    /// The selected directory's files, as sorted `/`-joined relative paths.
    pub files: Vec<String>,
    /// The total size of those files, in bytes.
    pub total_bytes: u64,
    /// The frontmatter fields DaemonEye ignores, sorted dotted names.
    pub ignored: Vec<String>,
    /// The audit's `warning` findings — a `dangerous` one refused the
    /// install before a plan existed. Empty when the audit found nothing.
    pub audit: Vec<crate::skills::audit::Finding>,
    /// `Ready.` or `needs: …`.
    pub readiness: String,
    /// Whether this install replaces an already-installed skill of the
    /// same name. Always false in this phase; `update` (04b) sets it.
    pub replaces: bool,
}

/// The `audit:` block of a plan: `audit: no findings`, `audit: N
/// warning(s)`, then one indented line per finding. Shared by the install
/// and the update plan renders.
pub fn render_audit_lines(audit: &[crate::skills::audit::Finding]) -> String {
    let mut out = if audit.is_empty() {
        "audit: no findings\n".to_string()
    } else {
        format!("audit: {} warning(s)\n", audit.len())
    };
    for finding in audit {
        out.push_str(&format!("  {}\n", finding.render()));
    }
    out
}

/// Render the plan for the CLI and the chat panel. Pure.
pub fn render_plan(plan: &Plan) -> String {
    let mut out = String::new();
    out.push_str(&format!("install {}\n", plan.name));
    out.push_str(&format!(
        "source: {} {}\n",
        plan.source_kind, plan.source_spec
    ));
    if let Some(sha256) = &plan.sha256 {
        out.push_str(&format!("sha256: {sha256}\n"));
    }
    out.push_str(&format!("content_hash: {}\n", plan.content_hash));
    out.push_str(&format!(
        "files: {} file{}, {} bytes\n",
        plan.files.len(),
        if plan.files.len() == 1 { "" } else { "s" },
        plan.total_bytes
    ));
    for file in &plan.files {
        out.push_str(&format!("  {file}\n"));
    }
    out.push_str(&format!(
        "ignored: {}\n",
        if plan.ignored.is_empty() {
            "(none)".to_string()
        } else {
            plan.ignored.join(", ")
        }
    ));
    out.push_str(&render_audit_lines(&plan.audit));
    out.push_str(&format!("readiness: {}\n", plan.readiness));
    out.push_str(&format!(
        "replaces: {}\n",
        if plan.replaces { "yes" } else { "no" }
    ));
    out
}
