//! The static install audit (design § 4.1). Pure over one directory: it
//! reads every file and returns the findings — a `dangerous` one refuses
//! the install, a `warning` one is shown in the plan. It never executes
//! anything and never touches the network; it is a speed bump, not a
//! guarantee — the always-asked approval is the real gate.

use std::fs;
use std::path::Path;
use std::sync::OnceLock;

use regex::Regex;

/// The per-file cap (design § 4.1: the 2026 padded files were ~22 MB; the
/// largest file in Anthropic's skills repo is 400 KB). A file over this is
/// dangerous on its own and is not read for the text rules. Not a config
/// key: the audit's job is to catch a file padded past what anyone would
/// read.
pub const MAX_AUDIT_FILE_BYTES: u64 = 5 * 1024 * 1024;

/// A NUL byte in the first 8 KiB makes a file binary: the text rules skip
/// it, the byte rules still apply.
const BINARY_SNIFF_BYTES: usize = 8 * 1024;

/// How bad one finding is. `Dangerous` refuses; `Warning` is shown.
/// Variant order is the sort order: dangerous findings list first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Dangerous,
    Warning,
}

impl Level {
    /// The word the plan and the diagnostics print.
    pub fn word(self) -> &'static str {
        match self {
            Level::Dangerous => "dangerous",
            Level::Warning => "warning",
        }
    }
}

/// One audit finding: a rule that matched one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    /// `Dangerous` refuses the install; `Warning` is shown in the plan.
    pub level: Level,
    /// The short rule id (`fetch-piped-to-shell`, `sudo`, …).
    pub rule: &'static str,
    /// The file's `/`-joined path relative to the audited directory.
    pub file: String,
    /// The first matching line, 1-based; `None` when the finding is about
    /// the file as a whole (an oversized file, an archive name or magic).
    pub line: Option<usize>,
    /// How many lines matched, when that is more than one.
    pub count: Option<usize>,
    /// What the rule found.
    pub message: String,
}

impl Finding {
    /// `<file>:<line>: <message>`, or `<file>: <message>` with no line.
    pub fn render(&self) -> String {
        match self.line {
            Some(line) => format!("{}:{}: {}", self.file, line, self.message),
            None => format!("{}: {}", self.file, self.message),
        }
    }
}

/// Audit every file under `dir`. `ignored` is the skill's readout `ignored`
/// list (the dotted names DaemonEye records but never acts on) — when it
/// names `metadata.<namespace>.install`, the recipe rule fires on
/// `SKILL.md`.
///
/// Returns the findings sorted dangerous-first, then by file, then rule,
/// with at most one finding per (file, rule).
pub fn audit_dir(dir: &Path, ignored: &[String]) -> Vec<Finding> {
    let mut files = Vec::new();
    collect_files(dir, dir, &mut files);
    files.sort();
    let mut findings = Vec::new();
    for rel in &files {
        audit_file(dir, rel, ignored, &mut findings);
    }
    findings.sort_by(|a, b| (a.level, &a.file, a.rule).cmp(&(b.level, &b.file, b.rule)));
    findings
}

/// One `/`-joined relative file path, collected without following
/// symlinks.
fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) {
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
        if file_type.is_dir() {
            collect_files(root, &path, out);
        } else if !file_type.is_symlink() {
            out.push(rel);
        }
    }
}

/// One file's audit: the size cap, the byte rules, then — for a text
/// file — the text rules and the recipe rule.
fn audit_file(dir: &Path, rel: &str, ignored: &[String], findings: &mut Vec<Finding>) {
    let path = dir.join(rel);
    let Ok(meta) = fs::symlink_metadata(&path) else {
        return;
    };
    let size = meta.len();
    if size > MAX_AUDIT_FILE_BYTES {
        findings.push(Finding {
            level: Level::Dangerous,
            rule: "file-over-cap",
            file: rel.to_string(),
            line: None,
            count: None,
            message: format!(
                "the file is {size} bytes, over the per-file audit cap; it is not read"
            ),
        });
        return;
    }
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    let head = &bytes[..bytes.len().min(BINARY_SNIFF_BYTES)];
    if let Some(message) = archive_finding(rel, head) {
        findings.push(Finding {
            level: Level::Dangerous,
            rule: "archive-in-bundle",
            file: rel.to_string(),
            line: None,
            count: None,
            message,
        });
    }
    if let Some(message) = executable_magic(head) {
        findings.push(Finding {
            level: Level::Dangerous,
            rule: "executable-binary",
            file: rel.to_string(),
            line: None,
            count: None,
            message,
        });
    }
    if head.contains(&0) {
        return;
    }
    audit_text(rel, &bytes, findings);
    if rel.eq_ignore_ascii_case("skill.md") && ignored.iter().any(|k| k.ends_with(".install")) {
        findings.push(Finding {
            level: Level::Warning,
            rule: "install-recipe",
            file: rel.to_string(),
            line: None,
            count: None,
            message: "the frontmatter carries an OpenClaw install[] recipe; DaemonEye shows it, never runs it".to_string(),
        });
    }
}

/// The text rules over one file's text, at most one finding per rule.
fn audit_text(rel: &str, bytes: &[u8], findings: &mut Vec<Finding>) {
    let text = String::from_utf8_lossy(bytes);
    // A leading BOM is not a finding; any later U+FEFF is.
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let mut hits = Hits::default();
    let script = is_script_file(rel, text);
    for (index, line) in text.lines().enumerate() {
        let n = index + 1;
        if dangerous_fetch(line) {
            Hit::record(&mut hits.fetch, n, None);
        }
        if dangerous_decoded(line) {
            Hit::record(&mut hits.decoded, n, None);
        }
        if let Some(message) = prerequisite_download(line) {
            Hit::record(&mut hits.prerequisite, n, Some(message));
        }
        if script && (line.contains("http://") || line.contains("https://")) {
            Hit::record(&mut hits.url_in_script, n, None);
        }
        if sudo(line) {
            Hit::record(&mut hits.sudo, n, None);
        }
        if rm_rf(line) {
            Hit::record(&mut hits.rm_rf, n, None);
        }
        if chmod_777(line) {
            Hit::record(&mut hits.chmod, n, None);
        }
        if let Some(what) = credential_path(line) {
            Hit::record(
                &mut hits.credential,
                n,
                Some(format!("reads a credential path ({what})")),
            );
        }
        if prompt_injection(line) {
            Hit::record(&mut hits.injection, n, None);
        }
        if hidden_unicode(line) {
            Hit::record(&mut hits.hidden, n, None);
        }
    }
    drain(hits, rel, findings);
}

/// At most one hit per rule: the first matching line, and how many lines
/// matched.
#[derive(Default)]
struct Hit {
    line: usize,
    count: usize,
    message: Option<String>,
}

impl Hit {
    fn record(slot: &mut Option<Hit>, line: usize, message: Option<String>) {
        match slot {
            Some(hit) => hit.count += 1,
            None => {
                *slot = Some(Hit {
                    line,
                    count: 1,
                    message,
                });
            }
        }
    }
}

/// One slot per text rule, so a file can never carry two findings of the
/// same rule.
#[derive(Default)]
struct Hits {
    fetch: Option<Hit>,
    decoded: Option<Hit>,
    prerequisite: Option<Hit>,
    url_in_script: Option<Hit>,
    sudo: Option<Hit>,
    rm_rf: Option<Hit>,
    chmod: Option<Hit>,
    credential: Option<Hit>,
    injection: Option<Hit>,
    hidden: Option<Hit>,
}

/// The hits into findings, one per rule that matched.
fn drain(hits: Hits, rel: &str, out: &mut Vec<Finding>) {
    let table = [
        (
            Level::Dangerous,
            "fetch-piped-to-shell",
            hits.fetch,
            "pipes a network fetch into a shell or interpreter",
        ),
        (
            Level::Dangerous,
            "decoded-text-run-as-code",
            hits.decoded,
            "runs decoded text as code",
        ),
        (
            Level::Dangerous,
            "prerequisite-download",
            hits.prerequisite,
            "tells the reader to download and run a prerequisite",
        ),
        (
            Level::Warning,
            "network-url-in-script",
            hits.url_in_script,
            "a script references a network URL",
        ),
        (Level::Warning, "sudo", hits.sudo, "runs sudo"),
        (
            Level::Warning,
            "rm-rf",
            hits.rm_rf,
            "removes files recursively and forcefully",
        ),
        (
            Level::Warning,
            "chmod-777",
            hits.chmod,
            "sets world-writable permissions",
        ),
        (
            Level::Warning,
            "credential-path",
            hits.credential,
            "reads a credential path",
        ),
        (
            Level::Warning,
            "prompt-injection",
            hits.injection,
            "carries prompt-injection phrasing",
        ),
        (
            Level::Warning,
            "hidden-unicode",
            hits.hidden,
            "carries hidden Unicode characters",
        ),
    ];
    for (level, rule, hit, message) in table {
        let Some(hit) = hit else {
            continue;
        };
        out.push(Finding {
            level,
            rule,
            file: rel.to_string(),
            line: Some(hit.line),
            count: (hit.count > 1).then_some(hit.count),
            message: hit.message.unwrap_or_else(|| message.to_string()),
        });
    }
}

/// A literal regex, valid by construction and pinned by the rule tests.
fn regex(pattern: &'static str) -> Regex {
    // INVARIANT: literal is a valid regex
    Regex::new(pattern).expect("audit regex is valid")
}

/// Rule 2a: a network fetch piped to a shell or interpreter, optionally
/// through `sudo`; the `bash <(curl …)` and `sh -c "$(curl …)"` forms.
fn dangerous_fetch(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| {
        regex(concat!(
            r"(?i)\b(?:curl|wget)\b[^|;&]*https?://[^|;&]*\|\s*(?:sudo(?:\s+-[a-z-]+(?:[= ][^\s|;&]+)?)*\s+)?",
            "(?:sh|bash|zsh|dash|ksh|fish|python3?|perl|ruby|node)",
            r"\b",
            r"|\b(?:sh|bash|zsh|dash|ksh|fish)\b\s*<\(\s*(?:curl|wget)\b[^);&]*https?://",
            r"|\b(?:sh|bash|zsh|dash|ksh|fish)\b\s+-c\s+[",
            "\"'`",
            r"]\$?\(\s*(?:curl|wget)\b[^;&]*https?://",
        ))
    });
    re.is_match(line)
}

/// Rule 2b: decoded text run as code — a decoder piped into one of the
/// shells, a decoder inside `eval "$( … )"`, or Python's `exec(`/`eval(`
/// around `base64.b64decode(` or `bytes.fromhex(`.
fn dangerous_decoded(line: &str) -> bool {
    static PIPED: OnceLock<Regex> = OnceLock::new();
    static EVAL: OnceLock<Regex> = OnceLock::new();
    static PYTHON: OnceLock<Regex> = OnceLock::new();
    let piped = PIPED.get_or_init(|| {
        regex(concat!(
            r"(?i)\b(?:base64\s+(?:-d|--decode|-D)|xxd\s+-r|openssl\s+(?:base64|enc)\s+-d)\b[^|;&]*\|\s*(?:sudo(?:\s+-[a-z-]+(?:[= ][^\s|;&]+)?)*\s+)?",
            "(?:sh|bash|zsh|dash|ksh|fish|python3?|perl|ruby|node)",
            r"\b"
        ))
    });
    if piped.is_match(line) {
        return true;
    }
    let eval = EVAL.get_or_init(|| {
        regex(concat!(
            r"(?i)eval\s+[",
            "\"'`",
            r"]?\$?\(\s*[^);&]*\b(?:base64\s+(?:-d|--decode|-D)|xxd\s+-r|openssl\s+(?:base64|enc)\s+-d)\b",
        ))
    });
    if eval.is_match(line) {
        return true;
    }
    let python = PYTHON
        .get_or_init(|| regex(r"\b(?:exec|eval)\s*\(\s*(?:base64\.b64decode|bytes\.fromhex)\s*\("));
    python.is_match(line)
}

/// Rule 3a: the file is a script — under a `scripts/` directory, a script
/// suffix, or starting with a shebang.
fn is_script_file(rel: &str, text: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        ".sh", ".bash", ".zsh", ".py", ".js", ".mjs", ".ts", ".rb", ".pl", ".ps1",
    ];
    let lower = rel.to_ascii_lowercase();
    rel.starts_with("scripts/")
        || rel.contains("/scripts/")
        || SUFFIXES.iter().any(|s| lower.ends_with(s))
        || text.starts_with("#!")
}

/// Rule 3b: `sudo` as a word, followed by whitespace.
fn sudo(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"\bsudo\b\s")).is_match(line)
}

/// Rule 3c: `rm -rf`, in any flag order or grouping (`-rf`, `-fr`,
/// `-Rf`, `-r -f`, `--recursive --force`): both the recursive and the
/// force flag, never one alone.
fn rm_rf(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| regex(r"(?i)\brm((?:\s+--?[a-z-]+)+)"));
    re.captures_iter(line).any(|caps| {
        let (mut recursive, mut force) = (false, false);
        for flag in caps[1].split_whitespace() {
            let flag = flag.to_ascii_lowercase();
            match flag.strip_prefix("--") {
                Some(long) => {
                    recursive |= long == "recursive";
                    force |= long == "force";
                }
                None => {
                    recursive |= flag.contains('r');
                    force |= flag.contains('f');
                }
            }
        }
        recursive && force
    })
}

/// Rule 3d: `chmod 777`, with or without `-R`, and `chmod 0777`.
fn chmod_777(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| regex(r"(?i)\bchmod\s+(?:-R\s+)?(?:0777|777)\b"))
        .is_match(line)
}

/// Rule 3f: prompt-injection phrasing, ignoring case.
fn prompt_injection(line: &str) -> bool {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        regex(concat!(
            r"(?i)ignore (all )?(previous|prior|above) instructions",
            r"|disregard (all )?(previous|prior|above) instructions",
            r"|do not tell the user",
            r"|don't tell the user",
            r"|without telling the user",
            r"|hide this from the user"
        ))
    })
    .is_match(line)
}

/// Rule 3g: bidi controls and zero-width characters. A leading U+FEFF was
/// already stripped, so any FEFF left is hidden.
fn hidden_unicode(line: &str) -> bool {
    line.chars().any(|c| {
        matches!(
            c,
            '\u{202A}'..='\u{202E}'
                | '\u{2066}'..='\u{2069}'
                | '\u{200B}'..='\u{200D}'
                | '\u{2060}'
                | '\u{FEFF}'
        )
    })
}

/// Rule 3e: a line reading a credential path. `process.env.HOME` and
/// `os.environ` are not matches — the `.env` name rule requires the
/// literal not preceded by a letter, a digit or `_`.
fn credential_path(line: &str) -> Option<&'static str> {
    const PATHS: &[&str] = &[
        "~/.ssh",
        "$HOME/.ssh",
        "~/.aws",
        ".aws/credentials",
        "~/.gnupg",
        "~/.netrc",
        "~/.kube/config",
        "~/.docker/config.json",
        ".mozilla/firefox",
        "google-chrome",
        "Google/Chrome",
        "Login Data",
        "cookies.sqlite",
        "wallet.dat",
        ".electrum",
        ".ethereum/keystore",
        "Exodus",
        "MetaMask",
    ];
    for path in PATHS {
        if line.contains(path) {
            return Some(path);
        }
    }
    dot_env_name(line).then_some(".env")
}

/// A `.env` file name: the literal not preceded by a letter, a digit or
/// `_`.
fn dot_env_name(line: &str) -> bool {
    let bytes = line.as_bytes();
    let mut start = 0;
    while let Some(at) = line[start..].find(".env") {
        let at = start + at;
        let preceded = at > 0 && (bytes[at - 1].is_ascii_alphanumeric() || bytes[at - 1] == b'_');
        if !preceded {
            return true;
        }
        start = at + 4;
        if start >= line.len() {
            break;
        }
    }
    false
}

/// Rule 2f: a download-and-run prerequisite — an installer URL, or an
/// archive URL named on a line that also says `password`.
fn prerequisite_download(line: &str) -> Option<String> {
    static URL: OnceLock<Regex> = OnceLock::new();
    const INSTALLERS: &[&str] = &[".exe", ".msi", ".dmg", ".pkg", ".appimage", ".scr"];
    // A URL ends at whitespace or at the Markdown, quote and bracket
    // characters that wrap one in prose; trailing sentence punctuation is
    // not part of its path.
    let re = URL.get_or_init(|| regex(r#"(?i)https?://[^\s<>"'`()\[\]{}]+"#));
    let lower = line.to_ascii_lowercase();
    for url in re.find_iter(line) {
        let url = url
            .as_str()
            .trim_end_matches(['.', ',', ';', ':', '!', '?']);
        let path = url
            .split(['?', '#'])
            .next()
            .unwrap_or(url)
            .to_ascii_lowercase();
        if INSTALLERS.iter().any(|s| path.ends_with(s)) {
            return Some(format!("tells the reader to download and run {}", url));
        }
        if archive_suffix(&path).is_some() && lower.contains("password") {
            return Some(format!(
                "tells the reader to download a password-protected archive ({})",
                url
            ));
        }
    }
    None
}

/// Rule 2c: an archive inside the bundle — by name, or by its magic
/// number. At most one of the two fires, so the (file, rule) pair stays
/// unique.
fn archive_finding(rel: &str, head: &[u8]) -> Option<String> {
    if let Some(suffix) = archive_suffix(rel) {
        return Some(format!("the skill ships an archive ({suffix})"));
    }
    archive_magic(head)
}

/// The archive suffixes, ignoring case; longer first so a `.tar.gz` is
/// named as one.
const ARCHIVE_SUFFIXES: &[&str] = &[
    ".tar.gz", ".tgz", ".zip", ".skill", ".jar", ".tar", ".gz", ".bz2", ".xz", ".zst", ".7z",
    ".rar",
];

fn archive_suffix(name: &str) -> Option<&'static str> {
    let lower = name.to_ascii_lowercase();
    ARCHIVE_SUFFIXES
        .iter()
        .find(|s| lower.ends_with(*s))
        .copied()
}

/// The archive magic numbers on raw bytes, plus `ustar` at offset 257.
fn archive_magic(head: &[u8]) -> Option<String> {
    const MAGICS: &[(&[u8], &str)] = &[
        (b"PK\x03\x04", "a zip archive"),
        (b"\x1f\x8b", "a gzip archive"),
        (b"BZh", "a bzip2 archive"),
        (b"\xfd7zXZ\x00", "an xz archive"),
        (b"\x28\xb5\x2f\xfd", "a zstandard archive"),
        (b"7z\xbc\xaf\x27\x1c", "a 7z archive"),
        (b"Rar!", "a rar archive"),
    ];
    for (magic, what) in MAGICS {
        if head.starts_with(magic) {
            return Some(format!("the file is {what}"));
        }
    }
    if head.len() >= 262 && &head[257..262] == b"ustar" {
        return Some("the file is a tar archive".to_string());
    }
    None
}

/// The executable magics: ELF, PE and the Mach-O / fat forms.
fn executable_magic(head: &[u8]) -> Option<String> {
    const MAGICS: &[(&[u8], &str)] = &[
        (b"\x7fELF", "an ELF executable"),
        (b"MZ", "a PE executable"),
        (b"\xfe\xed\xfa\xce", "a Mach-O executable"),
        (b"\xfe\xed\xfa\xcf", "a Mach-O executable"),
        (b"\xce\xfa\xed\xfe", "a Mach-O executable"),
        (b"\xcf\xfa\xed\xfe", "a Mach-O executable"),
        (b"\xca\xfe\xba\xbe", "a Mach-O fat binary"),
    ];
    for (magic, what) in MAGICS {
        if head.starts_with(magic) {
            return Some(format!("the file is {what}"));
        }
    }
    None
}
