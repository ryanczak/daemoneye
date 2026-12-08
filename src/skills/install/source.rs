//! The install source: local directories and git repositories. Archives
//! and file URLs (phase 05) extend from here. `Source::parse` is the one
//! API the pipeline is written against; a lock entry reparses through
//! `Source::from_lock`, by its recorded kind only — never through the
//! full rules, so a directory named `owner/repo` under the cwd cannot
//! turn an installed git skill local at update time.

use std::path::{Path, PathBuf};

use super::Outcome;
use super::extract::ArchiveKind;
use crate::skills::lock::LockSourceKind;

/// Where a skill comes from. The local variant carries the canonicalised
/// absolute path; the lock records that path as the `spec`, so `update`
/// re-fetches from the same place regardless of the cwd or `HOME` it runs
/// under. The git variant carries the clone URL, an optional subpath and
/// an optional ref; the lock records the trimmed text the user gave.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    Local {
        /// The canonicalised absolute path — what the lock records.
        spec: String,
        /// The canonicalised absolute path.
        path: PathBuf,
    },
    Git {
        /// The trimmed text the user gave — what the lock records.
        spec: String,
        /// The clone URL.
        url: String,
        /// A directory inside the clone to install from. URLs take none.
        subpath: Option<String>,
        /// The ref to fetch; `None` fetches HEAD.
        r#ref: Option<String>,
    },
    /// A local `.zip` / `.skill` / `.tar.gz` / `.tgz` file. Phase 05b adds
    /// the URL form.
    Archive {
        /// The canonicalised absolute path — what the lock records.
        spec: String,
        /// The canonicalised absolute path.
        path: PathBuf,
        /// The format its suffix names.
        kind: ArchiveKind,
    },
    /// An `https://` URL naming an archive or a `SKILL.md`, downloaded
    /// over `https` only. Phase 05b.
    Download {
        /// The URL as the user gave it — what the lock records.
        spec: String,
        /// The URL to fetch.
        url: String,
        /// What the URL's path names: an archive of this kind, or a
        /// bare `SKILL.md`.
        file: DownloadFile,
    },
}

/// What a download URL's path names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadFile {
    /// An archive of the kind its suffix names.
    Archive(ArchiveKind),
    /// A direct `SKILL.md`.
    SkillMd,
}

impl Source {
    /// Parse a source spec. Accepted, in order:
    /// - an absolute path, a path starting `./`, `../` or `~/`, or any
    ///   other string naming an existing directory — local, or an archive
    ///   when it names a `.zip` / `.skill` / `.tar.gz` / `.tgz` file;
    /// - the shorthand `owner/repo[/path…][@ref]` — GitHub;
    /// - a URL starting `https://`, `http://`, `ssh://` or `git://`, or
    ///   the scp form `user@host:path` — git.
    ///
    /// Anything else is refused, with a reason and no `git` run.
    pub fn parse(spec: &str) -> Outcome<Source> {
        let trimmed = spec.trim();
        if trimmed.is_empty() {
            return Err(super::Refusal("the source is empty".to_string()));
        }
        if trimmed.starts_with('-') {
            return Err(super::Refusal(format!(
                "{trimmed:?} starts with '-'; a source may not look like a git option"
            )));
        }
        if is_local_spec(trimmed) {
            return parse_local(trimmed);
        }
        parse_git(trimmed)
    }

    /// Re-parse a lock entry's source by its recorded kind. A git spec is
    /// parsed by the git rules only, so a directory that happens to sit
    /// at the spec's path cannot make the skill local. A spec naming an
    /// absolute path that is not a URL form is taken as the recorded
    /// clone path itself — the lock's spec is the trimmed text the user
    /// gave, which for a fixture or bare-path remote is that path.
    pub fn from_lock(kind: LockSourceKind, spec: &str) -> Outcome<Source> {
        let trimmed = spec.trim();
        match kind {
            LockSourceKind::Local => Ok(Source::Local {
                spec: trimmed.to_string(),
                path: PathBuf::from(trimmed),
            }),
            LockSourceKind::Git => {
                if trimmed.is_empty() {
                    return Err(super::Refusal(
                        "the recorded source spec is empty".to_string(),
                    ));
                }
                if Path::new(trimmed).is_absolute() && !starts_with_scheme(trimmed) {
                    let (url, ref_part) = split_last_segment_ref(trimmed);
                    let r#ref = match ref_part {
                        Some(r) => {
                            validate_ref(&r)?;
                            Some(r)
                        }
                        None => None,
                    };
                    return Ok(Source::Git {
                        spec: trimmed.to_string(),
                        url,
                        subpath: None,
                        r#ref,
                    });
                }
                parse_git(trimmed)
            }
            LockSourceKind::Archive => {
                if starts_with_scheme(trimmed) {
                    return parse_url(trimmed);
                }
                let path = PathBuf::from(trimmed);
                let kind = ArchiveKind::from_name(trimmed).ok_or_else(|| {
                    super::Refusal(format!(
                        "the recorded archive {trimmed:?} has no .zip / .skill / .tar.gz / .tgz suffix"
                    ))
                })?;
                if !path.is_file() {
                    return Err(super::Refusal(format!(
                        "the recorded archive {trimmed:?} is no longer a file"
                    )));
                }
                Ok(Source::Archive {
                    spec: trimmed.to_string(),
                    path,
                    kind,
                })
            }
            LockSourceKind::Url => parse_url(trimmed),
            LockSourceKind::Authored => Err(super::Refusal(
                "an authored skill has no source to update from".to_string(),
            )),
        }
    }

    /// The lock source kind.
    pub fn kind(&self) -> LockSourceKind {
        match self {
            Source::Local { .. } => LockSourceKind::Local,
            Source::Git { .. } => LockSourceKind::Git,
            Source::Archive { .. } => LockSourceKind::Archive,
            Source::Download { file, .. } => match file {
                DownloadFile::Archive(_) => LockSourceKind::Archive,
                DownloadFile::SkillMd => LockSourceKind::Url,
            },
        }
    }

    /// The spec string the lock records.
    pub fn spec(&self) -> &str {
        match self {
            Source::Local { spec, .. } => spec,
            Source::Git { spec, .. } => spec,
            Source::Archive { spec, .. } => spec,
            Source::Download { spec, .. } => spec,
        }
    }

    /// The path to fetch from, for a local directory or archive file;
    /// `None` for git and download, whose fetches resolve their own
    /// locations.
    pub fn spec_path(&self) -> Option<&Path> {
        match self {
            Source::Local { path, .. } | Source::Archive { path, .. } => Some(path),
            Source::Git { .. } | Source::Download { .. } => None,
        }
    }
}

/// A spec is local when it is absolute, starts `./`, `../` or `~/`, or
/// names an existing directory or archive file. The existing-path rule
/// runs before the shorthand rule, so `owner/repo` under the cwd stays
/// local.
fn is_local_spec(spec: &str) -> bool {
    let expanded = expand_home(spec);
    let path = Path::new(&expanded);
    if path.is_absolute() {
        return true;
    }
    if looks_like_relative_path(spec) || spec == "~" {
        return true;
    }
    path.is_dir() || (path.is_file() && ArchiveKind::from_name(spec).is_some())
}

fn parse_local(spec: &str) -> Outcome<Source> {
    let expanded = expand_home(spec);
    let path = Path::new(&expanded);
    let candidate = if path.is_absolute() {
        path.to_path_buf()
    } else if looks_like_relative_path(spec) {
        std::env::current_dir()
            .map_err(|e| super::Refusal(format!("the current directory could not be read: {e}")))?
            .join(path)
    } else {
        path.to_path_buf()
    };
    let not_a_source = || {
        super::Refusal(format!(
            "{spec:?} is not an existing directory or a .zip / .skill / .tar.gz / .tgz file"
        ))
    };
    if !candidate.is_dir() && !candidate.is_file() {
        return Err(not_a_source());
    }
    let canonical = candidate
        .canonicalize()
        .map_err(|e| super::Refusal(format!("{spec:?} could not be resolved: {e}")))?;
    if canonical.is_file() {
        let name = canonical
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let kind = ArchiveKind::from_name(&name).ok_or_else(not_a_source)?;
        return Ok(Source::Archive {
            spec: canonical.to_string_lossy().into_owned(),
            path: canonical,
            kind,
        });
    }
    Ok(Source::Local {
        spec: canonical.to_string_lossy().into_owned(),
        path: canonical,
    })
}

/// The git rules, pure: no `git` runs here. `spec` is already trimmed.
fn parse_git(spec: &str) -> Outcome<Source> {
    if spec.starts_with('-') {
        return Err(super::Refusal(format!(
            "{spec:?} starts with '-'; a source may not look like a git option"
        )));
    }
    if let Some(rest) = spec.strip_prefix("file://") {
        return Err(super::Refusal(format!(
            "file:// URLs are not supported; use the local path {rest:?} instead"
        )));
    }
    if is_transport_form(spec) {
        return Err(super::Refusal(format!(
            "{spec:?} uses a <transport>:: remote-helper form; DaemonEye runs only git's own transports"
        )));
    }
    if starts_with_scheme(spec) {
        return parse_url(spec);
    }
    if is_scp_form(spec) {
        return parse_url(spec);
    }
    parse_shorthand(spec)
}

fn starts_with_scheme(spec: &str) -> bool {
    ["https://", "http://", "ssh://", "git://"]
        .iter()
        .any(|s| spec.starts_with(s))
}

/// `ext::…` and any other `<transport>::` form: the text before the first
/// `::` holds no `/`, so `https://host/a::b` is not one.
fn is_transport_form(spec: &str) -> bool {
    match spec.find("::") {
        Some(i) => !spec[..i].contains('/'),
        None => false,
    }
}

/// `[user@]host:path` with no scheme: the `:` sits before any `/`.
fn is_scp_form(spec: &str) -> bool {
    let Some(at) = spec.find('@') else {
        return false;
    };
    let Some(colon) = spec.find(':') else {
        return false;
    };
    colon > at && !spec[..colon].contains('/')
}

/// A scheme URL or scp form. The ref, when present, follows an `@` on the
/// last `/`-segment; the `user@` of the scp form never does. A URL or its
/// ref may not start with `-`.
fn parse_url(spec: &str) -> Outcome<Source> {
    if spec.starts_with('-') {
        return Err(super::Refusal(format!(
            "{spec:?} starts with '-'; a source may not look like a git option"
        )));
    }
    // An http(s) URL naming a download is fetched exactly as written: its
    // `@` (a signed query, say) is never a git ref.
    if let Some(file) = http_download_file_of(spec) {
        return parse_download(spec, file);
    }
    let (url, ref_part) = split_last_segment_ref(spec);
    if http_download_file_of(&url).is_some() {
        return Err(super::Refusal(format!(
            "{spec:?} names a download with an '@' after its file name; a download URL takes no @ref"
        )));
    }
    let r#ref = match ref_part {
        Some(r) => {
            validate_ref(&r)?;
            Some(r)
        }
        None => None,
    };
    // The URL's authority (after the scheme) may not start with '-' either:
    // `https://-x/y` puts the dash in the host, which git would still read
    // as an option-bearing argument.
    let authority = url.split_once("://").map(|(_, rest)| rest).unwrap_or(&url);
    if url.starts_with('-') || authority.starts_with('-') {
        return Err(super::Refusal(format!(
            "{spec:?} names a URL starting '-'; a source may not look like a git option"
        )));
    }
    Ok(Source::Git {
        spec: spec.to_string(),
        url,
        subpath: None,
        r#ref,
    })
}

/// What an `http://` or `https://` URL downloads, if it names a download;
/// `None` for any other scheme (an `ssh://…/x.zip` is git).
fn http_download_file_of(url: &str) -> Option<DownloadFile> {
    let lower = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    if lower.starts_with("https://") || lower.starts_with("http://") {
        download_file_of(url)
    } else {
        None
    }
}

/// A download spec, already known to name `file`: refused when it holds
/// credentials or, outside the tests' loopback fixtures, is not `https`.
fn parse_download(spec: &str, file: DownloadFile) -> Outcome<Source> {
    if url_holds_credentials(spec) {
        return Err(super::Refusal(format!(
            "{spec:?} holds credentials in the URL; DaemonEye downloads without embedding them"
        )));
    }
    let https = spec
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("https://"));
    // A loopback `http` URL parses only in the tests, whose fixtures are
    // served from a loopback server the download policy lets through;
    // production refuses every `http` download.
    #[cfg(test)]
    let https = https || is_loopback_http(spec);
    if !https {
        return Err(super::Refusal(format!(
            "{spec:?} is an http:// download; DaemonEye downloads over https only"
        )));
    }
    Ok(Source::Download {
        spec: spec.to_string(),
        url: spec.to_string(),
        file,
    })
}

/// What the URL's path names: an archive of the kind its suffix names, or
/// a bare `SKILL.md`. The path is the part before any `?` or `#`; suffix
/// and segment checks ignore case.
fn download_file_of(url: &str) -> Option<DownloadFile> {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let lower = path.to_ascii_lowercase();
    if let Some(kind) = ArchiveKind::from_name(&lower) {
        return Some(DownloadFile::Archive(kind));
    }
    let last = lower.rsplit('/').next().unwrap_or(&lower);
    if last == "skill.md" {
        return Some(DownloadFile::SkillMd);
    }
    None
}

#[cfg(test)]
fn is_loopback_http(url: &str) -> bool {
    url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:")
}

/// A URL holds credentials when a `user@` (or `user:pass@`) sits before
/// the host: text between `://` and the first `/` holding an `@`.
fn url_holds_credentials(url: &str) -> bool {
    let Some((_, rest)) = url.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let host_side = authority
        .rsplit_once('@')
        .map(|(_, h)| h)
        .unwrap_or(authority);
    host_side != authority
}

/// Split a trailing `@ref` off the URL's last `/`-segment:
/// `https://h/o/r.git@v1` → (`https://h/o/r.git`, `v1`).
fn split_last_segment_ref(spec: &str) -> (String, Option<String>) {
    let Some(slash) = spec.rfind('/') else {
        return (spec.to_string(), None);
    };
    let last = &spec[slash + 1..];
    match last.find('@') {
        Some(at) => (
            format!("{}{}", &spec[..slash + 1], &last[..at]),
            Some(last[at + 1..].to_string()),
        ),
        None => (spec.to_string(), None),
    }
}

/// `owner/repo[/path…][@ref]` → `https://github.com/owner/repo.git`.
fn parse_shorthand(spec: &str) -> Outcome<Source> {
    let (repo_part, ref_part) = match spec.find('@') {
        Some(i) => (&spec[..i], Some(&spec[i + 1..])),
        None => (spec, None),
    };
    let segments: Vec<&str> = repo_part.split('/').collect();
    if segments.len() < 2 {
        return Err(no_rule(spec));
    }
    for segment in [segments[0], segments[1]] {
        if !is_owner_segment(segment) {
            return Err(no_rule(spec));
        }
    }
    for segment in &segments[2..] {
        if segment.is_empty() || *segment == "." || *segment == ".." {
            return Err(no_rule(spec));
        }
    }
    let r#ref = match ref_part {
        Some(r) => {
            validate_ref(r)?;
            Some(r.to_string())
        }
        None => None,
    };
    Ok(Source::Git {
        spec: spec.to_string(),
        url: format!("https://github.com/{}/{}.git", segments[0], segments[1]),
        subpath: if segments.len() > 2 {
            Some(segments[2..].join("/"))
        } else {
            None
        },
        r#ref,
    })
}

/// `owner` and `repo`: one segment of `[A-Za-z0-9_.-]`, not starting
/// with `.` or `-`.
fn is_owner_segment(segment: &str) -> bool {
    !segment.is_empty()
        && !segment.starts_with('.')
        && !segment.starts_with('-')
        && segment
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '.' || c == '-')
}

/// A ref may not start with `-` and may not hold whitespace, `..`, `~`,
/// `^`, `:`, `?`, `*`, `[` or `\`.
pub(crate) fn validate_ref(r: &str) -> Outcome<()> {
    if r.is_empty() {
        return Err(super::Refusal("the ref is empty".to_string()));
    }
    if r.starts_with('-') {
        return Err(super::Refusal(format!(
            "the ref {r:?} starts with '-'; it may not look like a git option"
        )));
    }
    let forbidden = r.chars().any(char::is_whitespace)
        || r.contains("..")
        || ["~", "^", ":", "?", "*", "[", "\\"]
            .iter()
            .any(|c| r.contains(c));
    if forbidden {
        return Err(super::Refusal(format!(
            "the ref {r:?} holds a character a git ref may not: whitespace, .., ~, ^, :, ?, *, [ or \\"
        )));
    }
    Ok(())
}

/// Rewrite a spec's ref for `skill update --ref`, replacing the recorded
/// one or appending one. A URL (or a recorded clone path) carries its ref
/// after an `@` on the last `/`-segment; the shorthand after its first
/// `@`, since a ref may itself hold a `/`. The result is re-parsed, so a
/// bad ref is refused there.
pub(crate) fn rewrite_spec_ref(spec: &str, new_ref: &str) -> String {
    if starts_with_scheme(spec) || is_scp_form(spec) || Path::new(spec).is_absolute() {
        let (url, _) = split_last_segment_ref(spec);
        return format!("{url}@{new_ref}");
    }
    let repo = spec.split_once('@').map_or(spec, |(repo, _)| repo);
    format!("{repo}@{new_ref}")
}

fn no_rule(spec: &str) -> super::Refusal {
    super::Refusal(format!(
        "{spec:?} does not name a source: use owner/repo[/path…][@ref], a git URL, or a local directory"
    ))
}

/// `~/…` expands from `HOME`. A bare `~` is the home itself. Anything else
/// is returned unchanged.
fn expand_home(spec: &str) -> String {
    if let Some(rest) = spec.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        let home = PathBuf::from(home);
        return home.join(rest).to_string_lossy().into_owned();
    }
    if spec == "~"
        && let Some(home) = std::env::var_os("HOME")
        && !home.is_empty()
    {
        return home.to_string_lossy().into_owned();
    }
    spec.to_string()
}

/// A spec that names a cwd-relative path (`./x`, `../x`) rather than a
/// bare shorthand to try from the current directory.
fn looks_like_relative_path(spec: &str) -> bool {
    spec.starts_with("./") || spec.starts_with("../")
}

#[cfg(test)]
#[path = "source_tests.rs"]
mod tests;
