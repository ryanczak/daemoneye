//! The acceptance criteria of a phase doc, and the check that each names. The
//! architect writes them, the driver looks at them before the executor's step
//! ends, and what no check covers is the reviewer's.

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use crate::factory::checkout_file::read_checkout_file;
use crate::factory::escalation::is_log_entry;
use crate::factory::tasks::lines_under;

#[cfg(test)]
#[path = "criteria_tests.rs"]
mod tests;

/// How a phase doc says it, for the architect.
pub const HOW_TO_WRITE: &str = "\
- [ ] <what must be true>. Check: test `<name>`
- [ ] <what must be true>. Check: run `<command that ends with 0 only when it is true>`
- [ ] <what must be true>. Check: gates
- [ ] <what only a reader can judge>. Check: reviewer
";

/// What shows that a criterion holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// These tests are there and pass.
    Tests(Vec<String>),
    /// The command ends with 0.
    Command(String),
    /// The gates pass, as they always have to.
    Gates,
    /// A person or a reviewer has to look.
    Reviewer,
}

/// One acceptance criterion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Criterion {
    pub text: String,
    /// `None` when the doc names no check.
    pub proof: Option<Proof>,
}

/// What a list item says, of a list of any kind.
fn item_of(line: &str) -> Option<&str> {
    let marked = ["- ", "* ", "+ "]
        .iter()
        .find_map(|mark| line.strip_prefix(mark));
    let numbered = || {
        let rest = line.trim_start_matches(|c: char| c.is_ascii_digit());
        let rest = rest.strip_prefix(". ").or(rest.strip_prefix(") "))?;
        line.starts_with(|c: char| c.is_ascii_digit())
            .then_some(rest)
    };
    marked.or_else(numbered)
}

/// The items of the doc's `## Acceptance criteria`. What is indented under an
/// item belongs to it, and other text that names a check is an item as well, so
/// that no check is passed over. The factory's own entries come after them.
pub fn criteria_of(doc: &str) -> Vec<Criterion> {
    let mut items: Vec<String> = Vec::new();
    // Text beside the items, up to the next one.
    let mut beside = String::new();
    let mut in_item = false;
    let mut after_blank = false;
    for line in lines_under(doc, "## Acceptance criteria") {
        if is_log_entry(line) {
            break;
        }
        let was_blank = std::mem::replace(&mut after_blank, line.trim().is_empty());
        let item = item_of(line);
        if item.is_some() || line.starts_with('#') {
            items.extend(naming_a_check(&mut beside));
            in_item = item.is_some();
            items.extend(item.map(|item| item.trim().to_string()));
            continue;
        }
        // A paragraph of its own.
        in_item &= !was_blank || after_blank || line.starts_with([' ', '\t']);
        let text = match items.last_mut() {
            Some(last) if in_item => last,
            _ => &mut beside,
        };
        if !after_blank {
            text.push(' ');
            text.push_str(line.trim());
        }
    }
    items.extend(naming_a_check(&mut beside));
    let boxed = |item: &str| {
        ["[ ]", "[x]", "[X]"]
            .iter()
            .find_map(|mark| item.strip_prefix(mark))
            .map_or_else(|| item.to_string(), |rest| rest.trim_start().to_string())
    };
    items
        .iter()
        .map(|item| boxed(item))
        .filter(|item| !item.is_empty())
        .map(|text| Criterion {
            proof: proof_of(&text),
            text,
        })
        .collect()
}

fn naming_a_check(beside: &mut String) -> Option<String> {
    let text = std::mem::take(beside).trim().to_string();
    text.contains("Check:").then_some(text)
}

/// The check that a criterion names after its one `Check:`. What does not say it
/// in exactly one of the forms names none: a part that was passed over would
/// count as looked at.
fn proof_of(text: &str) -> Option<Proof> {
    let (words, mut codes) = apart(text);
    let mut parts = words.split("Check:");
    let (Some(before), Some(check), None) = (parts.next(), parts.next(), parts.next()) else {
        return None;
    };
    codes.drain(..before.matches(CODE).count());
    let words = check.replace(CODE, " ").to_lowercase();
    let words: Vec<&str> = words
        .split(|c: char| !(c.is_alphanumeric() || c == '`'))
        .filter(|word| !word.is_empty())
        .collect();
    match (words.as_slice(), codes.len()) {
        (["test" | "tests", rest @ ..], 1..) if rest.iter().all(|word| *word == "and") => {
            let names = codes
                .iter()
                .map(|name| name.trim_end_matches("()").to_string());
            Some(Proof::Tests(names.collect()))
        }
        (["run" | "command"], 1) => codes.pop().map(Proof::Command),
        (["gate" | "gates"], 0) => Some(Proof::Gates),
        (["reviewer", ..], _) => Some(Proof::Reviewer),
        _ => None,
    }
}

/// Stands for a piece of code among the words.
const CODE: char = '\u{1}';

/// The words of a line, with [`CODE`] for each piece of code, and those pieces.
fn apart(text: &str) -> (String, Vec<String>) {
    let (mut words, mut codes) = (String::new(), Vec::new());
    let mut rest = text;
    while let Some(at) = rest.find('`') {
        let from = &rest[at..];
        let ticks = from.len() - from.trim_start_matches('`').len();
        let inside = &from[ticks..];
        let Some(end) = closing(inside, ticks) else {
            break;
        };
        words.push_str(&rest[..at]);
        let code = inside[..end].trim();
        if !code.is_empty() {
            words.push(CODE);
            codes.push(code.to_string());
        }
        rest = &inside[end + ticks..];
    }
    words.push_str(rest);
    (words, codes)
}

/// Where the first run of exactly `ticks` backticks begins.
fn closing(text: &str, ticks: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(next) = text[at..].find('`') {
        let start = at + next;
        let run = text[start..].len() - text[start..].trim_start_matches('`').len();
        if run == ticks {
            return Some(start);
        }
        at = start + run;
    }
    None
}

/// Why the phase doc at `path` of `checkout` cannot go to the executor as it
/// is.
pub fn problem_with_draft(checkout: &Path, path: &str) -> Option<String> {
    let doc = match read_checkout_file(checkout, Path::new(path)) {
        Ok(doc) => doc,
        Err(e) => return Some(format!("the phase doc `{path}`: {e}")),
    };
    let criteria = criteria_of(&doc);
    if criteria.is_empty() {
        return Some(format!(
            "`{path}` has no list under `## Acceptance criteria`. Each item says what must be \
             true and names its check:\n{HOW_TO_WRITE}"
        ));
    }
    let open: Vec<String> = criteria
        .iter()
        .filter(|c| c.proof.is_none())
        .map(|c| format!("- {}\n", c.text))
        .collect();
    (!open.is_empty()).then(|| {
        format!(
            "these acceptance criteria of `{path}` do not say how they are checked:\n{}\nEach has \
             one check, at its end, and nothing else after `Check:` than in one of these ways. \
             Make several items of one that needs several checks:\n{HOW_TO_WRITE}",
            open.concat()
        )
    })
}

/// How a test that a criterion names came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Passed,
    /// The gate passed over it.
    Skipped,
    Missing,
}

/// A line of a test tool that names a test which passed, or was passed over.
static PASSED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\.\.\. ok$|\bPASSED\b|--- PASS\b|^\s*[✓√] ").ok());
static SKIPPED: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\.\.\. ignored\b|\bSKIPPED\b|--- SKIP\b").ok());

/// The same for `grep -E`, of the tools that name each test which passed when
/// they name one: `cargo test`, `go test -v`, `pytest -v`. Vitest names files
/// in the same way as tests, a quiet pytest only those it passed over, and many
/// a tool says `PASSED` of them all.
pub(crate) const NAMES_A_TEST: &str = r"^test .+ \.\.\. |--- PASS|::.+ PASSED|PASSED .+::";

/// How the code has the test `name`: without its module, file and class, and
/// without the case after `TestX/`.
pub(crate) fn name_in_code(name: &str) -> &str {
    let name = name.rsplit("::").next().unwrap_or(name);
    let name = name.split('[').next().unwrap_or(name);
    match name.split_once('/') {
        Some((test, _)) if test.starts_with("Test") && !test.contains(' ') => test,
        _ => name,
    }
}

/// What the lines of the test gate's log say of the test `name`.
pub fn named_in(log: &str, name: &str) -> Named {
    let is = |line: &str, kind: &LazyLock<Option<Regex>>| {
        kind.as_ref().is_some_and(|kind| kind.is_match(line))
    };
    let mut found = Named::Missing;
    for line in log.lines().filter(|line| is_about(line, name)) {
        if is(line, &PASSED) {
            return Named::Passed;
        }
        if is(line, &SKIPPED) {
            found = Named::Skipped;
        }
    }
    found
}

/// Whether the line's test is `name`: the whole of its path, or its end.
fn is_about(line: &str, name: &str) -> bool {
    if name.contains(' ') {
        return line.contains(name);
    }
    line.split_whitespace().any(|word| {
        // `test_a[case]` is a case of `test_a`.
        let word = word.split('[').next().unwrap_or(word);
        let word = word.trim_end_matches("()");
        word == name
            || word
                .strip_suffix(name)
                .is_some_and(|before| before.ends_with("::") || before.ends_with('/'))
    })
}
