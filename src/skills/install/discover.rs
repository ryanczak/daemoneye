//! Discovery: every directory in the fetched tree holding `SKILL.md` (or
//! `skill.md`), down to depth 4 (the root is depth 0), skipping `.git` and
//! `node_modules`. A `.claude-plugin/marketplace.json` whose `plugins[].skills[]`
//! entries name relative paths holding a `SKILL.md` narrows the candidates;
//! one that yields nothing falls back to the walk.

use std::fs;
use std::path::Path;

/// One discoverable skill: its directory name, its path relative to the
/// quarantine root, the name of the `SKILL.md` file found, and the
/// frontmatter `name` when the file has one (read leniently — the strict
/// parse happens later).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// The candidate's directory name (the last path component).
    pub dir_name: String,
    /// The directory's path relative to the quarantine root, `/`-joined.
    pub rel_dir: String,
    /// `SKILL.md` or `skill.md`, whichever the directory holds.
    pub skill_md_name: String,
    /// The frontmatter `name`, when the file carries one. Read leniently.
    pub frontmatter_name: Option<String>,
    /// Relative paths (within the candidate's directory) of entries that
    /// were not copied: symlinks, hard links, device, FIFO, socket files.
    pub offenders: Vec<String>,
}

/// The walk depth: the root is depth 0; a `SKILL.md` at depth 4 is found,
/// one at depth 5 is not.
const MAX_DEPTH: usize = 4;

/// The directory names never descended into.
const SKIPPED_DIRS: &[&str] = &[".git", "node_modules"];

/// Find every candidate under `root`. Sorted by relative directory path.
pub fn discover(root: &Path) -> Vec<Candidate> {
    let from_marketplace = marketplace_candidates(root);
    let walked = walk(root, root, 0);
    if from_marketplace.is_empty() {
        return walked;
    }
    // Keep only marketplace entries; they are the author's declared set.
    // They are already validated to hold a SKILL.md.
    from_marketplace
}

/// Read `.claude-plugin/marketplace.json` at the root. Entries that are
/// absolute, use `..`, or hold no `SKILL.md` are ignored. A marketplace
/// file that yields no candidate falls back to the walk (the caller sees
/// an empty vec).
fn marketplace_candidates(root: &Path) -> Vec<Candidate> {
    let path = root.join(".claude-plugin").join("marketplace.json");
    let Ok(text) = fs::read_to_string(&path) else {
        return Vec::new();
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(plugins) = value.get("plugins").and_then(|p| p.as_array()) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for plugin in plugins {
        let Some(skills) = plugin.get("skills").and_then(|s| s.as_array()) else {
            continue;
        };
        for skill in skills {
            let Some(raw) = skill.as_str() else {
                continue;
            };
            let rel = normalise_marketplace_path(raw);
            let Some(rel) = rel else {
                continue;
            };
            let dir = root.join(&rel);
            let skill_md_name = skill_md_in(&dir);
            let Some(skill_md_name) = skill_md_name else {
                continue;
            };
            let dir_name = rel
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            let frontmatter_name = frontmatter_name_of(&dir.join(&skill_md_name));
            let offenders = scan_offenders(root, &dir);
            out.push(Candidate {
                dir_name,
                rel_dir: rel.to_string_lossy().into_owned(),
                skill_md_name,
                frontmatter_name,
                offenders,
            });
        }
    }
    out.sort_by(|a, b| a.rel_dir.cmp(&b.rel_dir));
    out
}

/// A marketplace entry: `./skills/foo` and `skills/foo` are relative and
/// kept; an absolute path or one using `..` is refused (returns `None`).
fn normalise_marketplace_path(raw: &str) -> Option<std::path::PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    let stripped = trimmed.strip_prefix("./").unwrap_or(trimmed);
    let path = std::path::Path::new(stripped);
    if path.is_absolute() {
        return None;
    }
    if path
        .components()
        .any(|c| c == std::path::Component::ParentDir)
    {
        return None;
    }
    Some(path.to_path_buf())
}

/// A display name for the quarantine root itself, when the root *is* the
/// skill directory: its last path component.
fn root_name(root: &Path) -> String {
    root.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// `SKILL.md` or `skill.md`, whichever the directory holds.
fn skill_md_in(dir: &Path) -> Option<String> {
    for name in ["SKILL.md", "skill.md"] {
        if dir.join(name).is_file() {
            return Some(name.to_string());
        }
    }
    None
}

/// The frontmatter `name`, read leniently: the first `name:` line between
/// the `---` fences. A malformed file yields `None` — the strict parse
/// reports it later.
fn frontmatter_name_of(skill_md: &Path) -> Option<String> {
    let text = fs::read_to_string(skill_md).ok()?;
    let mut in_frontmatter = false;
    let mut seen_opener = false;
    for line in text.lines() {
        let bare = line.trim_end_matches(['\r']);
        if !seen_opener {
            if bare == "---" {
                seen_opener = true;
                in_frontmatter = true;
            }
            continue;
        }
        if bare == "---" {
            return None;
        }
        if let Some(rest) = bare.strip_prefix("name:")
            && let Some(value) = rest.trim().strip_prefix('"')
            && let Some(end) = value.find('"')
        {
            return Some(value[..end].to_string());
        } else if let Some(rest) = bare.strip_prefix("name:") {
            let value = rest.trim();
            if !value.is_empty() {
                return Some(value.to_string());
            }
        }
    }
    let _ = in_frontmatter;
    None
}

/// The recursive walk. `root` is the quarantine; `dir` the directory being
/// walked; `depth` its depth (root = 0).
fn walk(root: &Path, dir: &Path, depth: usize) -> Vec<Candidate> {
    let mut out = Vec::new();
    if depth > MAX_DEPTH {
        return out;
    }
    if dir == root
        && let Some(candidate) = candidate_at(root, root, &root_name(root))
    {
        out.push(candidate);
    }
    let Ok(read) = fs::read_dir(dir) else {
        return out;
    };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().to_string_lossy().into_owned();
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if SKIPPED_DIRS.contains(&name.as_str()) {
                continue;
            }
            if let Some(candidate) = candidate_at(root, &path, &name) {
                out.push(candidate);
            }
            out.extend(walk(root, &path, depth + 1));
        }
    }
    out
}

/// A candidate at `dir` when it holds a `SKILL.md`. `name` is the
/// directory's own name.
fn candidate_at(root: &Path, dir: &Path, name: &str) -> Option<Candidate> {
    let skill_md_name = skill_md_in(dir)?;
    let rel_dir = dir.strip_prefix(root).ok()?.to_string_lossy().into_owned();
    let frontmatter_name = frontmatter_name_of(&dir.join(&skill_md_name));
    let offenders = scan_offenders(root, dir);
    Some(Candidate {
        dir_name: name.to_string(),
        rel_dir,
        skill_md_name,
        frontmatter_name,
        offenders,
    })
}

/// Relative paths (to `root`) of entries in `base`'s tree that are not
/// regular files or directories: symlinks, FIFOs, sockets, devices. Hard
/// links (`nlink > 1`) are recorded by the fetch, not here — the fetch
/// knows which files it copied; this scan only sees the copied tree.
fn scan_offenders(root: &Path, base: &Path) -> Vec<String> {
    let mut out = Vec::new();
    collect_offenders(root, base, &mut out);
    out.sort();
    out
}

fn collect_offenders(root: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(read) = fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let rel = match path.strip_prefix(root) {
            Ok(rel) => rel.to_string_lossy().into_owned(),
            Err(_) => continue,
        };
        if file_type.is_symlink() {
            out.push(rel);
            continue;
        }
        if file_type.is_dir() {
            collect_offenders(root, &path, out);
        } else if is_special(&path) {
            out.push(rel);
        }
    }
}

/// FIFO, socket or device: a `stat` mode whose file type is none of file,
/// directory or symlink.
fn is_special(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt;
    match fs::symlink_metadata(path) {
        Ok(m) => {
            let t = m.file_type();
            t.is_fifo() || t.is_socket() || t.is_char_device() || t.is_block_device()
        }
        Err(_) => false,
    }
}
