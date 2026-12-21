//! Tab completion for the chat prompt: a pure decision over the line, the
//! cursor and the candidates of one kind, plus the sources that read the
//! config, the prompt and skill directories, the session store and the
//! daemon.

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
    let words = &line[1..word_start - 1];
    let first_arg = words.split(' ').next().unwrap_or("");
    let row = resolve(first_arg)?;
    let position_index = line[..word_start].split(' ').count() - 1;
    let kind = row
        .completions
        .get(position_index.saturating_sub(1))
        .copied()
        .unwrap_or(Complete::Nothing);
    Some((word_start, refine(first_arg, kind)))
}

/// A second argument whose candidates depend on the first word: `/approvals`
/// after a gate takes the modes, after `yolo` the on/off pair, and `/session`
/// takes session names only after `load`, `delete` and `rename`.
fn refine(first_arg: &str, kind: Complete) -> Complete {
    match kind {
        Complete::SessionName => {
            let takes_names = matches!(
                first_arg,
                "load" | "resume" | "delete" | "rm" | "rename" | "mv"
            );
            if takes_names {
                Complete::SessionName
            } else {
                Complete::Nothing
            }
        }
        Complete::ApprovalsRevoke => {
            if first_arg == "revoke" {
                Complete::ApprovalsRevoke
            } else if first_arg == "yolo" {
                Complete::ApprovalsYolo
            } else if crate::config::approvals::GATE_NAMES.contains(&first_arg) {
                Complete::ApprovalsGateMode
            } else {
                Complete::Nothing
            }
        }
        other => other,
    }
}

/// The pure decision: what Tab does with the line, its cursor and the
/// candidates for the kind the position asks for. Command-name candidates
/// carry their `/`; argument candidates do not.
pub fn complete(line: &str, cursor: usize, candidates: &[String]) -> Answer {
    if cursor != line.chars().count() {
        return Answer::Nothing;
    }
    let Some((start, _)) = position(line) else {
        return Answer::Nothing;
    };
    let word = &line[start..];
    let first_word = start == 0;
    let mut matches: Vec<&str> = candidates
        .iter()
        .map(|s| s.as_str())
        .filter(|c| matches_word(word, c, first_word))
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
            if !word.is_empty() && shared.len() > word.len() {
                let mut head = line[..start].to_string();
                head.push_str(shared);
                Answer::Replace(head)
            } else {
                Answer::List(list_lines(many))
            }
        }
    }
}

/// Whether one candidate matches the word: a plain prefix for arguments, and
/// for the command name an in-order match that anchors the first letter —
/// `/se` reaches `/session`, `/shell` and `/shells`, `/he` only `/help`.
fn matches_word(word: &str, candidate: &str, first_word: bool) -> bool {
    if !first_word {
        return candidate.starts_with(word);
    }
    let word = word.trim_start_matches('/');
    let candidate = candidate.trim_start_matches('/');
    let mut letters = candidate.chars();
    let Some(first) = letters.next() else {
        return word.is_empty();
    };
    let Some(leading) = word.chars().next() else {
        return true;
    };
    if leading != first {
        return false;
    }
    word.chars().skip(1).all(|w| letters.any(|c| c == w))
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
    // Two rows of candidates, then one row naming the rest.
    let per_row = count.div_ceil(MAX_LINES);
    let shown = per_row * (MAX_LINES - 1);
    let mut lines: Vec<String> = sorted
        .chunks(per_row)
        .take(MAX_LINES - 1)
        .map(row)
        .collect();
    lines.push(format!("  … {} more", count - shown));
    lines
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

#[cfg(test)]
mod tests {
    use super::*;

    fn names(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    fn at_end(line: &str, candidates: &[String]) -> Answer {
        complete(line, line.chars().count(), candidates)
    }

    #[test]
    fn tab_completes_a_command_name() {
        let commands = command_names();
        // One candidate that takes arguments: the word becomes it, with a space.
        assert_eq!(
            at_end("/he", &names(&["/help", "/hosts"])),
            Answer::Replace("/help ".to_string()),
            "/he reaches only /help, which takes arguments"
        );
        // One candidate that takes no arguments: no trailing space.
        assert_eq!(
            at_end("/limi", &commands),
            Answer::Replace("/limits".to_string()),
            "/limits takes no arguments, so no space follows"
        );
        // Several candidates sharing a longer prefix: the word grows to it.
        assert_eq!(
            at_end("/sh", &commands),
            Answer::Replace("/shell".to_string()),
            "/shell and /shells share the prefix /shell"
        );
        // Several candidates and nothing to add: the list.
        assert_eq!(
            at_end("/se", &commands),
            Answer::List(vec!["  /session  /shell  /shells".to_string()]),
            "/se reaches three commands, which share no longer prefix"
        );
        // No candidate: nothing.
        assert_eq!(
            at_end("/zz", &commands),
            Answer::Nothing,
            "/zz names no command"
        );
    }

    #[test]
    fn tab_completes_each_argument() {
        let gates: Vec<String> = crate::config::approvals::GATE_NAMES
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut gates_and_all = gates.clone();
        gates_and_all.push("all".to_string());
        let mut actions_and_gates: Vec<String> = ["list", "revoke", "reset", "yolo"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        actions_and_gates.extend(gates.iter().cloned());
        let cases: Vec<(&str, Complete, &str, Vec<String>, Answer)> = vec![
            (
                "/help ",
                Complete::Command,
                "command names",
                command_names(),
                Answer::List(vec![
                    "  /agents  /approvals  /attach  /clear  /exit  /help  /hosts  /limits".to_string(),
                    "  /log  /logs  /model  /prompt  /refresh  /run  /runs  /sandbox".to_string(),
                    "  … 7 more".to_string(),
                ]),
            ),
            (
                "/model ",
                Complete::Model,
                "model names",
                names(&["default", "sonnet"]),
                Answer::List(vec!["  default  sonnet".to_string()]),
            ),
            (
                "/prompt ",
                Complete::Prompt,
                "prompt names",
                names(&["default", "sre"]),
                Answer::List(vec!["  default  sre".to_string()]),
            ),
            (
                "/skill ",
                Complete::Skill,
                "skill names",
                names(&["triage"]),
                Answer::Replace("/skill triage ".to_string()),
            ),
            (
                "/session ",
                Complete::SessionAction,
                "session actions",
                names(&["list", "save", "load", "delete", "rename"]),
                Answer::List(vec![
                    "  delete  list".to_string(),
                    "  load  rename".to_string(),
                    "  … 1 more".to_string(),
                ]),
            ),
            (
                "/session load i",
                Complete::SessionName,
                "session names",
                names(&["incident-42", "nightly"]),
                Answer::Replace("/session load incident-42 ".to_string()),
            ),
            (
                "/approvals ",
                Complete::ApprovalsAction,
                "approvals actions and gates",
                actions_and_gates.clone(),
                Answer::List(vec![
                    "  agents  commands  config  deletes  file_edits  fit  ghost_spawn  kits  list  mcp".to_string(),
                    "  new_hosts  remote_commands  remote_sudo  reset  restart  revoke  runbooks  sandbox_changes  sandbox_escape  sandbox_runs".to_string(),
                    "  … 8 more".to_string(),
                ]),
            ),
            (
                "/approvals commands ",
                Complete::ApprovalsGateMode,
                "gate modes",
                names(&["on", "ask", "off"]),
                Answer::List(vec!["  ask  off  on".to_string()]),
            ),
            (
                "/approvals revoke ",
                Complete::ApprovalsRevoke,
                "gates and all",
                gates_and_all.clone(),
                Answer::List(vec![
                    "  agents  all  commands  config  deletes  file_edits  fit  ghost_spawn  kits".to_string(),
                    "  mcp  new_hosts  remote_commands  remote_sudo  restart  runbooks  sandbox_changes  sandbox_escape  sandbox_runs".to_string(),
                    "  … 7 more".to_string(),
                ]),
            ),
            (
                "/approvals yolo ",
                Complete::ApprovalsYolo,
                "yolo on off",
                names(&["on", "off"]),
                Answer::List(vec!["  off  on".to_string()]),
            ),
            (
                "/shell ",
                Complete::Host,
                "host names",
                names(&["pinky"]),
                Answer::Replace("/shell pinky ".to_string()),
            ),
            (
                "/logs ",
                Complete::Host,
                "host names",
                names(&["pinky"]),
                Answer::Replace("/logs pinky ".to_string()),
            ),
            (
                "/sandbox ",
                Complete::Profile,
                "profile names",
                names(&["tight"]),
                Answer::Replace("/sandbox tight ".to_string()),
            ),
            (
                "/attach s",
                Complete::ShellId,
                "shell ids",
                names(&["s1", "s12"]),
                Answer::Replace("/attach s1".to_string()),
            ),
            (
                "/tail s",
                Complete::ShellId,
                "shell ids",
                names(&["s1", "s12"]),
                Answer::Replace("/tail s1".to_string()),
            ),
            (
                "/watch s",
                Complete::ShellId,
                "shell ids by the alias",
                names(&["s1", "s12"]),
                Answer::Replace("/watch s1".to_string()),
            ),
        ];
        for (line, _kind, what, candidates, want) in cases {
            assert_eq!(at_end(line, &candidates), want, "{what}: {line:?}");
        }
        // A position past the table's kinds completes nothing.
        assert_eq!(
            at_end("/session save nightly ", &[]),
            Answer::Nothing,
            "the description argument of /session save completes nothing"
        );
        assert_eq!(
            at_end("/approvals reset ", &[]),
            Answer::Nothing,
            "/approvals reset takes no argument"
        );
    }

    #[test]
    fn tab_lists_at_most_three_lines() {
        // Forty candidates: three rows, the last ending with the hidden count.
        let candidates: Vec<String> = (0..40).map(|i| format!("candidate-{i:02}")).collect();
        let answer = at_end("/model ", &candidates);
        let Answer::List(lines) = answer else {
            panic!("forty candidates should list, got {answer:?}");
        };
        assert_eq!(lines.len(), 3, "at most three list lines: {lines:?}");
        assert!(
            lines[2].ends_with("… 12 more"),
            "the last line names the 12 hidden: {:?}",
            lines[2]
        );
        assert_eq!(
            lines[0],
            format!("  {}", candidates[..14].join("  ")),
            "the first row lists its share, sorted, two spaces apart"
        );
    }

    #[test]
    fn tab_does_nothing_on_prose_or_mid_line() {
        let commands = command_names();
        // Prose: not a slash command.
        assert_eq!(
            at_end("help me", &commands),
            Answer::Nothing,
            "prose never completes"
        );
        // The cursor is before the end of the line.
        assert_eq!(
            complete("/help", 1, &commands),
            Answer::Nothing,
            "a cursor before the end never completes"
        );
        // A two-line input.
        assert_eq!(
            at_end("/help\n/he", &commands),
            Answer::Nothing,
            "a multi-line input never completes"
        );
        // A slash command mid-prose.
        assert_eq!(
            at_end("hello /he", &commands),
            Answer::Nothing,
            "a slash command mid-prose completes nothing"
        );
        // Positions the table does not complete.
        assert_eq!(
            at_end("/limits ", &[]),
            Answer::Nothing,
            "/limits takes no arguments"
        );
        assert_eq!(
            at_end("/run ", &[]),
            Answer::Nothing,
            "/run ids are out of scope"
        );
        assert_eq!(
            at_end("/skills ", &[]),
            Answer::Nothing,
            "/skills takes no arguments"
        );
    }

    #[tokio::test]
    async fn a_shell_id_needs_the_daemon() {
        let (_guard, _home) = crate::test_home();
        let started = std::time::Instant::now();
        let ids = candidates(Complete::ShellId).await;
        assert!(
            started.elapsed() < std::time::Duration::from_secs(1),
            "the shell-id source returns within one second, took {:?}",
            started.elapsed()
        );
        assert!(
            ids.is_empty(),
            "no daemon answers on a plain test socket: {ids:?}"
        );
    }
}
