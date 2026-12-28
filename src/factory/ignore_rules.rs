//! A `.gitignore` read as if it stood at the top of the repository, so that
//! the ignore files of one commit can be used whatever the worktree holds.

/// The lines of the `.gitignore` in `dir` (empty, or ending in a slash) as
/// they read in an ignore file at the top. Each line is first cut as git cuts
/// it, since a line that is then empty means nothing.
pub fn rules_from_top(dir: &[u8], text: &[u8]) -> Vec<u8> {
    let mut base = vec![b'/'];
    for byte in dir {
        match byte {
            // No line can hold a line break, so a class of three control
            // characters with it in the middle stands for one.
            b'\n' => base.extend(b"[\t-\x0b]"),
            b'\\' | b'*' | b'?' | b'[' => base.extend([b'\\', *byte]),
            _ => base.push(*byte),
        }
    }
    let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(text);
    let mut rules = Vec::new();
    for line in text.split(|b| *b == b'\n') {
        if line.starts_with(b"#") {
            continue;
        }
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        let line = without_end_spaces(line.split(|b| *b == 0).next().unwrap_or(line));
        let (not, rule) = match line.strip_prefix(b"!") {
            Some(rule) => (&b"!"[..], rule),
            None => (&b""[..], line),
        };
        // A slash before the end ties a rule to its own directory; without
        // one it holds at any depth below.
        let name = rule.strip_suffix(b"/").unwrap_or(rule);
        if name.is_empty() {
            continue;
        }
        let tied = name.contains(&b'/');
        let depth = if tied { &b""[..] } else { &b"**/"[..] };
        let rule = rule.strip_prefix(b"/").unwrap_or(rule);
        // Git takes one `\r` off the end, so one of the rule's own is safe.
        rules.extend([not, &base, depth, rule, b"\r\n"].concat());
    }
    rules
}

/// `line` up to the spaces at its end. One after a backslash counts, and a
/// line that ends in a lone backslash is left as it is.
fn without_end_spaces(line: &[u8]) -> &[u8] {
    let mut end = 0;
    let mut bytes = line.iter().enumerate();
    while let Some((at, byte)) = bytes.next() {
        match byte {
            b' ' => {}
            b'\\' if bytes.next().is_none() => return line,
            b'\\' => end = at + 2,
            _ => end = at + 1,
        }
    }
    &line[..end]
}

#[cfg(test)]
#[path = "ignore_rules_tests.rs"]
mod tests;
