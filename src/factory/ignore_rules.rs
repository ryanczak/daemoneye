//! A `.gitignore` read as if it stood at the top of the repository, so that
//! the ignore files of one commit can be used whatever the worktree holds.

/// The lines of the `.gitignore` in `dir` (empty, or ending in a slash) as
/// they read in an ignore file at the top.
pub fn rules_from_top(dir: &[u8], text: &[u8]) -> Vec<u8> {
    let mut base = vec![b'/'];
    for byte in dir {
        if b"\\*?[".contains(byte) {
            base.push(b'\\');
        }
        base.push(*byte);
    }
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let mut rules = Vec::new();
    for line in text.split(|b| *b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() || line.starts_with(b"#") {
            continue;
        }
        let (not, rule) = match line.strip_prefix(b"!") {
            Some(rule) => (&b"!"[..], rule),
            None => (&b""[..], line),
        };
        // A slash before the end ties a rule to its own directory; without
        // one it holds at any depth below.
        let tied = rule.strip_suffix(b"/").unwrap_or(rule).contains(&b'/');
        let depth = if tied { &b""[..] } else { &b"**/"[..] };
        let rule = rule.strip_prefix(b"/").unwrap_or(rule);
        rules.extend([not, &base, depth, rule, b"\n"].concat());
    }
    rules
}

#[cfg(test)]
#[path = "ignore_rules_tests.rs"]
mod tests;
