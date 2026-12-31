//! What the executor is shown of a check's output.

use std::sync::LazyLock;

use regex::Regex;

/// An output of at most so many lines and bytes is shown whole. Of a longer
/// one, so many lines from its first error and from its end.
const WHOLE_LINES: usize = 120;
const WHOLE_BYTES: usize = 8_000;
const FIRST_LINES: usize = 60;
const LAST_LINES: usize = 40;
/// The most lines of a passed test gate.
pub(super) const COUNT_LINES: usize = 20;
/// The most characters of a line.
pub(super) const LINE_CHARS: usize = 400;

/// A line that tells of a failure, in the words of the usual tools.
pub(super) static FAILURE: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i:\b(errors?|fail|failed|failures?|panicked|fatal|undefined|traceback)\b)|\b[A-Z]\w*(Error|Exception)\b",
    )
    .ok()
});

/// A line that tells of something that went well: a test that passed, a
/// package that was built. A long output is mostly these.
pub(super) static WELL: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(\.\.\. (ok|ignored)|\bPASSED( +\[ *\d+%\])?)$|^\s*(--- PASS|=== RUN|ok  \t|Compiling |Checking |Downloaded |Downloading |Fresh )|\b(0 failed|0 errors|0 failures|no errors)\b",
    )
    .ok()
});

pub(super) fn is_like(line: &str, pattern: &LazyLock<Option<Regex>>) -> bool {
    pattern.as_ref().is_some_and(|p| p.is_match(line))
}

pub(super) fn failures(output: &str) -> usize {
    let tells = |line: &&str| is_like(line, &FAILURE) && !is_like(line, &WELL);
    output.lines().filter(tells).count()
}

/// A line that says how many tests ran.
static COUNT: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b\d+ (passed|passing|tests?)\b").ok());

/// The last lines in which passed tests are counted, or else the end of what
/// they said. A filter that no test has is seen in it.
pub(super) fn counts(output: &str) -> String {
    let lines = || output.lines().rev().filter(|line| !line.trim().is_empty());
    let mut told: Vec<&str> = lines().filter(|line| is_like(line, &COUNT)).collect();
    told.truncate(COUNT_LINES);
    if told.is_empty() {
        told = lines().take(3).collect();
    }
    told.iter()
        .rev()
        .map(|line| format!("  {}\n", line.chars().take(LINE_CHARS).collect::<String>()))
        .collect()
}

pub(super) struct Excerpt {
    pub(super) text: String,
    pub(super) is_cut: bool,
}

/// What is shown of a failed check: all of a short output. Of a long one what
/// went well is left out, and when it is still long, what follows its first
/// failure and its end are shown.
pub(super) fn excerpt(output: &str) -> Excerpt {
    let lines: Vec<&str> = output.lines().collect();
    if lines.len() <= WHOLE_LINES && output.len() <= WHOLE_BYTES {
        return Excerpt {
            text: output.to_string(),
            is_cut: false,
        };
    }
    let telling: Vec<String> = lines
        .iter()
        .filter(|line| !is_like(line, &WELL))
        .map(|line| match line.char_indices().nth(LINE_CHARS) {
            Some((end, _)) => format!("{}…", &line[..end]),
            None => line.to_string(),
        })
        .collect();
    let last = telling.len().saturating_sub(LAST_LINES);
    let first = telling.iter().position(|line| is_like(line, &FAILURE));
    let first = first.unwrap_or(last).min(last);
    let until = (first + FIRST_LINES).min(last);
    let mut parts = Vec::new();
    if telling.len() < lines.len() {
        let well = lines.len() - telling.len();
        parts.push(format!("[{well} lines of what went well are left out]"));
    }
    if first > 0 {
        parts.push(format!("[… {first} lines …]"));
    }
    parts.extend_from_slice(&telling[first..until]);
    if until < last {
        parts.push(format!("[… {} lines …]", last - until));
    }
    parts.extend_from_slice(&telling[last..]);
    Excerpt {
        text: parts.join("\n"),
        is_cut: true,
    }
}
