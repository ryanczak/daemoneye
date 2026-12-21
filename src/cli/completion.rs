//! Tab completion for the chat prompt: a pure decision over the line and the
//! candidates of one kind, plus the sources that read the config, the prompt
//! and skill directories, the session store and the daemon.

use crate::slash_commands::{Complete, resolve};

/// What Tab does with one press.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer {
    /// Nothing: the input stays as it is and no list is drawn.
    Nothing,
    /// Replace the word after the last space with this text (which includes
    /// the leading words of the line and any trailing space).
    Replace(String),
    /// The input does not change; the screen shows these lines above the
    /// prompt (already sorted and cut to three rows).
    List(Vec<String>),
}

/// Which candidates the position needs: the kind from the command's table
/// row, and where the word to complete starts. `None` when Tab does nothing
/// here — prose, a multi-line input, or a position the table does not
/// complete.
pub fn position(line: &str) -> Option<(usize, Complete)> {
    if line.is_empty() || !line.starts_with('/') || line.contains('\n') {
        return None;
    }
    let word_start = line.rfind(' ').map_or(0, |i| i + 1);
    let word = &line[word_start..];
    if word_start > 0 && word.contains('/') {
        return None;
    }
    if word_start == 0 {
        return Some((0, Complete::Command));
    }
    let first = line[1..word_start - 1].split(' ').next().unwrap_or("");
    let row = resolve(first)?;
    let position_index = line[..word_start].split(' ').count() - 1;
    let kind = row
        .completions
        .get(position_index.saturating_sub(1))
        .copied()
        .unwrap_or(Complete::Nothing);
    Some((word_start, kind))
}

/// The pure decision: what Tab does with `line` and the candidates for the
/// kind the position asks for. The command-name candidates carry their `/`.
pub fn complete(line: &str, candidates: &[String]) -> Answer {
    let Some((start, _)) = position(line) else {
        return Answer::Nothing;
    };
    let word = &line[start..];
    let mut matches: Vec<&str> = candidates
        .iter()
        .map(|s| s.as_str())
        .filter(|c| c.starts_with(word))
        .collect();
    matches.sort_unstable();
    match matches.as_slice() {
        [] => Answer::Nothing,
        [one] => {
            let mut head = line[..start].to_string();
            head.push_str(one);
            if need_space(line, one, start) {
                head.push(' ');
            }
            Answer::Replace(head)
        }
        many => {
            let shared = common_prefix(many);
            if shared.len() > word.len() {
                let mut head = line[..start].to_string();
                head.push_str(shared);
                Answer::Replace(head)
            } else {
                Answer::List(list_lines(many))
            }
        }
    }
}

/// Whether a completed word takes a space after it: a first word that names
/// a command does only when the command takes arguments; any later word does.
fn need_space(_line: &str, completed: &str, start: usize) -> bool {
    if start > 0 {
        return true;
    }
    let name = format!("/{completed}");
    resolve(&name).is_none_or(|row| !row.args.is_empty())
}

fn common_prefix<'a>(words: &[&'a str]) -> &'a str {
    let mut prefix = words[0];
    for w in words[1..].iter() {
        while !w.starts_with(prefix) {
            prefix = &prefix[..prefix.len() - 1];
        }
    }
    prefix
}

/// The screen lines a several-candidate press shows: one dim row listing
/// them sorted, separated by two spaces, at most three rows, a longer list
/// ending with `… N more`. Command-name candidates already carry their `/`.
fn list_lines(sorted: &[&str]) -> Vec<String> {
    const MAX_LINES: usize = 3;
    let count = sorted.len();
    let row = |items: &[&str]| format!("  {}", items.join("  "));
    if count <= MAX_LINES {
        return vec![row(sorted)];
    }
    vec![
        row(&sorted[..MAX_LINES]),
        format!("  … {} more", count - MAX_LINES),
    ]
}
