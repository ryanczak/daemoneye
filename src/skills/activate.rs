//! Substitution: a skill body's placeholders filled in and its shell
//! injection neutralised (design §§ 2.3, 5). Pure — one pass over the
//! original body; substituted text is never re-scanned.

/// The result of one substitution: the filled-in body, and whether any shell
/// command was neutralised (the caller appends the run-it-yourself note).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Substituted {
    pub body: String,
    pub commands_neutralised: bool,
}

/// Substitute into `body`. `arguments` is the argument string as typed (may
/// be empty); `named` is the skill's `arguments` frontmatter list;
/// `skill_dir` is the skill's absolute directory; `session_id` may be `None`.
/// The frontmatter is already stripped.
pub fn substitute(
    body: &str,
    skill_dir: &std::path::Path,
    arguments: &str,
    named: &[String],
    session_id: Option<&str>,
) -> Substituted {
    let indexed = split_arguments(arguments);
    let mut out = String::with_capacity(body.len());
    let mut commands_neutralised = false;
    let mut took = false;
    let mut fenced: Option<Vec<String>> = None;
    for line in body.split_inclusive('\n') {
        if let Some(cmd_lines) = &mut fenced {
            if line.trim_end() == "```" {
                let cmd = cmd_lines.join("; ");
                out.push_str(&format!("[not run: {cmd}]\n"));
                commands_neutralised = true;
                fenced = None;
            } else {
                let trimmed = line.trim();
                if !trimmed.is_empty() {
                    cmd_lines.push(trimmed.to_string());
                }
            }
            continue;
        }
        let trimmed = line.trim_start();
        if let Some(rest) = trimmed.strip_prefix("```!") {
            if let Some(end) = rest.find("```") {
                let cmd = rest[..end].trim();
                out.push_str(&format!("[not run: {cmd}]\n"));
                commands_neutralised = true;
            } else {
                fenced = Some(Vec::new());
            }
            continue;
        }
        let ctx = LineCtx {
            skill_dir,
            arguments,
            indexed: &indexed,
            named,
            session_id,
        };
        let substituted = substitute_line(line, &ctx, &mut took, &mut commands_neutralised);
        out.push_str(&substituted);
    }
    if let Some(cmd_lines) = fenced {
        let cmd = cmd_lines.join("; ");
        out.push_str(&format!("[not run: {cmd}]\n"));
        commands_neutralised = true;
    }
    if !arguments.trim().is_empty() && !took {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str(&format!("ARGUMENTS: {}\n", arguments.trim()));
    }
    Substituted {
        body: out,
        commands_neutralised,
    }
}

/// One line's substitutions, preserving its trailing newline.
struct LineCtx<'a> {
    skill_dir: &'a std::path::Path,
    arguments: &'a str,
    indexed: &'a [String],
    named: &'a [String],
    session_id: Option<&'a str>,
}

fn substitute_line(
    line: &str,
    ctx: &LineCtx<'_>,
    took: &mut bool,
    commands_neutralised: &mut bool,
) -> String {
    let content = line.strip_suffix('\n').unwrap_or(line);
    let newline = if line.ends_with('\n') { "\n" } else { "" };
    let bytes = content.as_bytes();
    let mut out = String::with_capacity(content.len());
    let mut i = 0;
    while i < bytes.len() {
        let rest = &content[i..];
        let at_word_start = i == 0 || bytes[i - 1].is_ascii_whitespace();
        if at_word_start && rest.starts_with("!`") {
            let inner = &rest[2..];
            match inner.find('`') {
                Some(end) => {
                    out.push_str(&format!("[not run: {}]", &inner[..end]));
                    *commands_neutralised = true;
                    i += 2 + end + 1;
                }
                None => {
                    out.push_str(&format!("[not run: {inner}]"));
                    *commands_neutralised = true;
                    i = bytes.len();
                }
            }
            continue;
        }
        match bytes[i] {
            b'\\' if i + 1 < bytes.len() && (bytes[i + 1] == b'$' || bytes[i + 1] == b'{') => {
                out.push(bytes[i + 1] as char);
                i += 2;
            }
            b'{' if content[i + 1..].starts_with("baseDir}") => {
                out.push_str(&ctx.skill_dir.display().to_string());
                i += "{baseDir}".len();
            }
            b'$' => match placeholder(
                rest,
                ctx.skill_dir,
                ctx.arguments,
                ctx.indexed,
                ctx.named,
                ctx.session_id,
            ) {
                Some((value, consumed, took_arg)) => {
                    if let Some(value) = value {
                        out.push_str(&value);
                    }
                    if took_arg {
                        *took = true;
                    }
                    i += consumed;
                }
                None => {
                    out.push('$');
                    i += 1;
                }
            },
            _ => {
                let ch = content[i..].chars().next().unwrap_or('\u{fffd}');
                out.push(ch);
                i += ch.len_utf8();
            }
        }
    }
    out.push_str(newline);
    out
}

/// The placeholder starting at `$` in `rest` (which begins with `$`).
/// Returns the replacement (`None` when it expands to nothing), the number
/// of bytes consumed, and whether the placeholder took an argument.
fn placeholder(
    rest: &str,
    skill_dir: &std::path::Path,
    arguments: &str,
    indexed: &[String],
    named: &[String],
    session_id: Option<&str>,
) -> Option<(Option<String>, usize, bool)> {
    let body = &rest[1..];
    if let Some(braced) = body.strip_prefix('{') {
        let end = braced.find('}')?;
        let consumed = 1 + 1 + end + 1;
        return match &braced[..end] {
            "CLAUDE_SKILL_DIR" => Some((Some(skill_dir.display().to_string()), consumed, false)),
            "CLAUDE_SESSION_ID" => {
                let id = session_id.unwrap_or("").to_string();
                let took = !id.is_empty();
                Some((Some(id), consumed, took))
            }
            _ => None,
        };
    }
    if let Some(indexed_part) = body.strip_prefix("ARGUMENTS[") {
        let end = indexed_part.find(']')?;
        let index: usize = indexed_part[..end].trim().parse().ok()?;
        let consumed = 1 + "ARGUMENTS[".len() + end + 1;
        return indexed
            .get(index)
            .map(|value| (Some(value.clone()), consumed, true));
    }
    if body.starts_with("ARGUMENTS") {
        return Some((Some(arguments.to_string()), 1 + "ARGUMENTS".len(), true));
    }
    let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    if digits > 0 {
        let index: usize = body[..digits].parse().unwrap_or(usize::MAX);
        return indexed
            .get(index)
            .map(|value| (Some(value.clone()), 1 + digits, true));
    }
    let name_len = body.len()
        - body
            .trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
            .len();
    if name_len > 0 {
        let name = &body[..name_len];
        if let Some(pos) = named.iter().position(|n| n == name) {
            return match indexed.get(pos) {
                Some(value) => Some((Some(value.clone()), 1 + name_len, true)),
                None => Some((None, 1 + name_len, false)),
            };
        }
    }
    None
}

/// Split the argument string the way a shell would: on whitespace, with
/// single and double quotes grouping. An unclosed quote runs to the end.
pub fn split_arguments(arguments: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut in_single = false;
    let mut in_double = false;
    let mut any = false;
    for c in arguments.chars() {
        match c {
            '\'' if !in_double => {
                in_single = !in_single;
                any = true;
            }
            '"' if !in_single => {
                in_double = !in_double;
                any = true;
            }
            c if c.is_whitespace() && !in_single && !in_double => {
                if any {
                    out.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(current);
    }
    out
}
