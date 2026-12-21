//! Tab completion for the chat prompt: a pure decision over the line and the
//! candidates of one kind, plus the sources that read the config, the prompt
//! and skill directories, the session store and the daemon.

use crate::slash_commands::{Complete, TABLE, resolve};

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

/// The candidates one kind reads, at the moment Tab is pressed. Sources the
/// client cannot reach (a daemon request that fails or times out) give an
/// empty list, never an error.
pub(crate) async fn candidates(kind: Complete) -> Vec<String> {
    match kind {
        Complete::Nothing => Vec::new(),
        Complete::Command => command_names(),
        Complete::Model => config_candidates(|config| {
            let mut names: Vec<String> = config.models.keys().cloned().collect();
            names.sort();
            names
        }),
        Complete::Host => config_candidates(|config| {
            let mut names: Vec<String> = config.hosts.keys().cloned().collect();
            names.sort();
            names
        }),
        Complete::Profile => config_candidates(|config| {
            let mut names: Vec<String> = config.sandbox.profile.keys().cloned().collect();
            names.sort();
            names
        }),
        Complete::Prompt => prompt_names(),
        Complete::Skill => {
            let scan = crate::skills::store::scan(&crate::config::skills_dir());
            scan.entries.into_iter().map(|e| e.name).collect()
        }
        Complete::SessionName => crate::session_store::list_sessions()
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        Complete::SessionAction => ["list", "save", "load", "delete", "rename"]
            .into_iter()
            .map(String::from)
            .collect(),
        Complete::ApprovalsAction => {
            let mut names: Vec<String> = ["list", "revoke", "reset", "yolo"]
                .into_iter()
                .map(String::from)
                .collect();
            names.extend(
                crate::config::approvals::GATE_NAMES
                    .iter()
                    .map(|s| s.to_string()),
            );
            names
        }
        Complete::ApprovalsGateMode => ["on", "ask", "off"].into_iter().map(String::from).collect(),
        Complete::ApprovalsRevoke => {
            let mut names: Vec<String> = crate::config::approvals::GATE_NAMES
                .iter()
                .map(|s| s.to_string())
                .collect();
            names.push("all".to_string());
            names
        }
        Complete::ApprovalsYolo => ["on", "off"].into_iter().map(String::from).collect(),
        Complete::ShellId => shell_ids().await,
    }
}

fn config_candidates(read: impl FnOnce(&crate::config::Config) -> Vec<String>) -> Vec<String> {
    let config = crate::config::Config::load().unwrap_or_default();
    read(&config)
}

fn command_names() -> Vec<String> {
    TABLE.iter().map(|r| r.name.to_string()).collect()
}

fn prompt_names() -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(crate::config::prompts_dir()) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let p = e.path();
                if p.extension().and_then(|s| s.to_str()) == Some("toml") {
                    p.file_stem().and_then(|s| s.to_str()).map(String::from)
                } else {
                    None
                }
            })
            .collect(),
        Err(_) => Vec::new(),
    };
    names.push("default".to_string());
    names.sort();
    names
}

/// The live shell ids from the daemon, bounded to 500 ms: a timeout or an
/// error gives no candidates.
async fn shell_ids() -> Vec<String> {
    let request = super::commands::ipc_client::request_once(crate::ipc::Request::ShellList);
    match tokio::time::timeout(std::time::Duration::from_millis(500), request).await {
        Ok(Ok(crate::ipc::Response::ShellList { shells })) => {
            shells.into_iter().map(|s| s.id).collect()
        }
        _ => Vec::new(),
    }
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
