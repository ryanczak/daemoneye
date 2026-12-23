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
    // The words before the one being completed: the command, then its
    // arguments so far.
    let mut before = line[1..word_start - 1].split(' ');
    let row = resolve(before.next().unwrap_or(""))?;
    let first_arg = before.next();
    let position_index = usize::from(first_arg.is_some()) + before.count();
    let kind = row
        .completions
        .get(position_index)
        .copied()
        .unwrap_or(Complete::Nothing);
    Some((word_start, refine(first_arg.unwrap_or(""), kind)))
}

/// A second argument whose candidates depend on the first: `/approvals`
/// after a gate takes the modes, after `revoke` the gates and `all`, after
/// `yolo` the on/off pair; `/session` takes session names only after
/// `load`, `delete` and `rename` (and their aliases).
fn refine(first_arg: &str, kind: Complete) -> Complete {
    match kind {
        Complete::SessionName => {
            if matches!(
                first_arg,
                "load" | "resume" | "delete" | "rm" | "rename" | "mv"
            ) {
                Complete::SessionName
            } else {
                Complete::Nothing
            }
        }
        Complete::ApprovalsSecond => {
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
        Complete::Prompt => {
            if matches!(first_arg, "show" | "edit" | "delete" | "diff") {
                Complete::Prompt
            } else {
                Complete::Nothing
            }
        }
        other => other,
    }
}

/// The pure decision: what Tab does with the line, its cursor and the
/// candidates for the kind the position asks for, on a pane `width` columns
/// wide. Command-name candidates carry their `/`, which an argument position
/// (`/help <command>`) leaves off.
pub fn complete(line: &str, cursor: usize, candidates: &[String], width: usize) -> Answer {
    if cursor != line.chars().count() {
        return Answer::Nothing;
    }
    let Some((start, _)) = position(line) else {
        return Answer::Nothing;
    };
    let word = &line[start..];
    let mut matches: Vec<&str> = candidates
        .iter()
        .map(|c| {
            if start == 0 {
                c.as_str()
            } else {
                c.trim_start_matches('/')
            }
        })
        .filter(|c| c.starts_with(word))
        .collect();
    matches.sort_unstable();
    matches.dedup();
    match matches.as_slice() {
        [] => Answer::Nothing,
        [one] => {
            let mut head = line[..start].to_string();
            head.push_str(one);
            if need_space(one, start) {
                head.push(' ');
            }
            Answer::Replace(head)
        }
        many => {
            let shared = common_prefix(many);
            if shared.len() > word.len() {
                Answer::Replace(format!("{}{shared}", &line[..start]))
            } else {
                Answer::List(list_lines(many, width))
            }
        }
    }
}

/// Whether a completed word takes a space after it: a first word that names
/// a command does only when the command takes arguments; any later word does.
fn need_space(completed: &str, start: usize) -> bool {
    start > 0 || resolve(completed).is_none_or(|row| !row.args.is_empty())
}

/// The longest prefix every word shares, cut on a character boundary.
fn common_prefix<'a>(words: &[&'a str]) -> &'a str {
    let first = words[0];
    let mut end = first.len();
    for w in &words[1..] {
        let shared = first
            .char_indices()
            .zip(w.chars())
            .take_while(|((_, a), b)| a == b)
            .last()
            .map_or(0, |((i, a), _)| i + a.len_utf8());
        end = end.min(shared);
    }
    &first[..end]
}

const LIST_INDENT: &str = "  ";
const LIST_GAP: &str = "  ";
const MAX_LIST_LINES: usize = 3;

/// The screen lines a several-candidate press shows: the candidates sorted,
/// two spaces apart, packed into rows that fit `width` columns, at most
/// three rows; a list that does not fit ends its third row with `… N more`.
fn list_lines(sorted: &[&str], width: usize) -> Vec<String> {
    let width = width.max(20);
    let row = |items: &[&str]| format!("{LIST_INDENT}{}", items.join(LIST_GAP));
    let rows = pack_rows(sorted, width);
    if rows.len() <= MAX_LIST_LINES {
        return rows.iter().map(|r| row(r)).collect();
    }
    let mut lines: Vec<String> = rows[..MAX_LIST_LINES - 1].iter().map(|r| row(r)).collect();
    let shown: usize = rows[..MAX_LIST_LINES - 1].iter().map(Vec::len).sum();
    let rest = &sorted[shown..];
    let mut last: Vec<&str> = Vec::new();
    for (k, item) in rest.iter().enumerate() {
        let mut trial = last.clone();
        trial.push(item);
        let hidden = rest.len() - k - 1;
        let text = format!("{}{LIST_GAP}… {hidden} more", row(&trial));
        if text.chars().count() > width {
            break;
        }
        last = trial;
    }
    let more = format!("… {} more", rest.len() - last.len());
    lines.push(if last.is_empty() {
        format!("{LIST_INDENT}{more}")
    } else {
        format!("{}{LIST_GAP}{more}", row(&last))
    });
    lines
}

/// The candidates in order, packed greedily into rows of at most `width`
/// columns (a candidate wider than the row gets a row of its own).
fn pack_rows<'a>(items: &[&'a str], width: usize) -> Vec<Vec<&'a str>> {
    let mut rows: Vec<Vec<&'a str>> = Vec::new();
    let mut used = 0;
    for item in items {
        let len = item.chars().count();
        match rows.last_mut() {
            Some(r) if used + LIST_GAP.len() + len <= width => {
                r.push(item);
                used += LIST_GAP.len() + len;
            }
            _ => {
                rows.push(vec![item]);
                used = LIST_INDENT.len() + len;
            }
        }
    }
    rows
}

/// The candidates one kind reads, at the moment Tab is pressed. Sources the
/// client cannot reach (a daemon request that fails or times out) give an
/// empty list, never an error.
pub(crate) async fn candidates(kind: Complete) -> Vec<String> {
    match kind {
        Complete::Nothing | Complete::ApprovalsSecond => Vec::new(),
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
        Complete::PromptVerb => {
            let mut names: Vec<String> = [
                "list", "show", "create", "edit", "delete", "diff", "default", "none",
            ]
            .into_iter()
            .map(String::from)
            .collect();
            names.extend(prompt_names());
            names.sort();
            names
        }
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
    let mut names = crate::config::role_names();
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
        complete(line, line.chars().count(), candidates, 80)
    }

    fn list(lines: &[&str]) -> Answer {
        Answer::List(names(lines))
    }

    #[test]
    fn tab_completes_a_command_name() {
        let commands = command_names();
        // One candidate that takes arguments: the word becomes it, with a space.
        assert_eq!(at_end("/he", &commands), Answer::Replace("/help ".into()));
        assert_eq!(
            at_end("/se", &commands),
            Answer::Replace("/session ".into())
        );
        // One candidate that takes no arguments: no trailing space.
        assert_eq!(
            at_end("/limi", &commands),
            Answer::Replace("/limits".into())
        );
        assert_eq!(
            at_end("/limits", &commands),
            Answer::Replace("/limits".into())
        );
        // Several candidates sharing a longer prefix: the word grows to it.
        assert_eq!(at_end("/sh", &commands), Answer::Replace("/shell".into()));
        // Several candidates and nothing to add: the list, sorted.
        assert_eq!(at_end("/shell", &commands), list(&["  /shell  /shells"]));
        // Matching is by prefix and case-sensitive: letters in order are not
        // a prefix, and aliases are not offered.
        for word in ["/sl", "/ss", "/hs", "/lg", "/zz", "/HE", "/q"] {
            assert_eq!(at_end(word, &commands), Answer::Nothing, "{word}");
        }
    }

    #[test]
    fn tab_completes_each_argument() {
        let gates: Vec<String> = crate::config::approvals::GATE_NAMES
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut gates_and_all = gates.clone();
        gates_and_all.push("all".to_string());
        let sessions = names(&["incident-42", "nightly"]);
        // (line, the kind its position asks for, candidates of that kind, answer)
        let cases: Vec<(&str, Complete, Vec<String>, Answer)> = vec![
            (
                "/help ap",
                Complete::Command,
                command_names(),
                Answer::Replace("/help approvals ".into()),
            ),
            (
                "/model ",
                Complete::Model,
                names(&["default", "sonnet"]),
                list(&["  default  sonnet"]),
            ),
            (
                "/model s",
                Complete::Model,
                names(&["default", "sonnet"]),
                Answer::Replace("/model sonnet ".into()),
            ),
            (
                "/prompt ",
                Complete::PromptVerb,
                names(&["create", "default", "sre", "show"]),
                list(&["  create  default  show  sre"]),
            ),
            (
                "/prompt edit ",
                Complete::Prompt,
                names(&["default", "sre"]),
                list(&["  default  sre"]),
            ),
            (
                "/prompt sre ",
                Complete::Nothing,
                names(&[]),
                Answer::Nothing,
            ),
            (
                "/skill ",
                Complete::Skill,
                names(&["triage"]),
                Answer::Replace("/skill triage ".into()),
            ),
            (
                "/session ",
                Complete::SessionAction,
                names(&["list", "save", "load", "delete", "rename"]),
                list(&["  delete  list  load  rename  save"]),
            ),
            (
                "/session l",
                Complete::SessionAction,
                names(&["list", "load"]),
                list(&["  list  load"]),
            ),
            (
                "/session load i",
                Complete::SessionName,
                sessions.clone(),
                Answer::Replace("/session load incident-42 ".into()),
            ),
            (
                "/session delete n",
                Complete::SessionName,
                sessions.clone(),
                Answer::Replace("/session delete nightly ".into()),
            ),
            (
                "/session rename ",
                Complete::SessionName,
                sessions.clone(),
                list(&["  incident-42  nightly"]),
            ),
            (
                "/approvals rev",
                Complete::ApprovalsAction,
                names(&["list", "revoke", "reset", "yolo"]),
                Answer::Replace("/approvals revoke ".into()),
            ),
            (
                "/approvals revoke com",
                Complete::ApprovalsRevoke,
                gates_and_all.clone(),
                Answer::Replace("/approvals revoke commands ".into()),
            ),
            (
                "/approvals revoke a",
                Complete::ApprovalsRevoke,
                gates_and_all.clone(),
                list(&["  agents  all"]),
            ),
            (
                "/approvals commands ",
                Complete::ApprovalsGateMode,
                names(&["on", "ask", "off"]),
                list(&["  ask  off  on"]),
            ),
            (
                "/approvals yolo ",
                Complete::ApprovalsYolo,
                names(&["on", "off"]),
                Answer::Replace("/approvals yolo o".into()),
            ),
            (
                "/approvals yolo o",
                Complete::ApprovalsYolo,
                names(&["on", "off"]),
                list(&["  off  on"]),
            ),
            (
                "/shell ",
                Complete::Host,
                names(&["pinky"]),
                Answer::Replace("/shell pinky ".into()),
            ),
            (
                "/logs ",
                Complete::Host,
                names(&["pinky"]),
                Answer::Replace("/logs pinky ".into()),
            ),
            (
                "/sandbox ",
                Complete::Profile,
                names(&["tight"]),
                Answer::Replace("/sandbox tight ".into()),
            ),
            (
                "/attach ",
                Complete::ShellId,
                names(&["s1", "s12"]),
                Answer::Replace("/attach s1".into()),
            ),
            (
                "/tail s1",
                Complete::ShellId,
                names(&["s1", "s12"]),
                list(&["  s1  s12"]),
            ),
            (
                "/watch s",
                Complete::ShellId,
                names(&["s1", "s12"]),
                Answer::Replace("/watch s1".into()),
            ),
        ];
        for (line, kind, candidates, want) in cases {
            assert_eq!(
                position(line).map(|p| p.1),
                Some(kind),
                "the kind at {line:?}"
            );
            assert_eq!(at_end(line, &candidates), want, "{line:?}");
        }
        // Positions that complete nothing: the second word after an action
        // that takes no names, a third word, an unknown first argument.
        for line in [
            "/session save ",
            "/session list ",
            "/session save nightly ",
            "/session rename a ",
            "/approvals reset ",
            "/approvals list ",
            "/approvals nope ",
            "/approvals yolo on ",
            "/model default ",
            "/limits ",
            "/run ",
        ] {
            assert_eq!(
                position(line).map(|p| p.1),
                Some(Complete::Nothing),
                "{line:?}"
            );
        }
        // The sources give nothing for a kind that must be refined first.
        assert_eq!(
            position("/nope "),
            None,
            "an unknown command completes nothing"
        );
    }

    #[test]
    fn tab_lists_at_most_three_lines() {
        // Forty twelve-column candidates at width 40: two to a row, and the
        // third row holds what fits beside the hidden count.
        let candidates: Vec<String> = (0..40).map(|i| format!("candidate-{i:02}")).collect();
        let answer = complete("/model candidate-", 17, &candidates, 40);
        assert_eq!(
            answer,
            list(&[
                "  candidate-00  candidate-01",
                "  candidate-02  candidate-03",
                "  candidate-04  candidate-05  … 34 more",
            ])
        );
        // What fits in three rows is shown whole, with no count.
        let four = names(&["/shell", "/shells", "/skill", "/skills"]);
        let Answer::List(lines) = complete("/model s", 8, &four, 20) else {
            panic!("four candidates list");
        };
        assert!(lines.iter().all(|l| !l.contains("more")), "{lines:?}");
        // Every command at 80 columns: three rows, each within the width.
        let Answer::List(lines) = complete("/help ", 6, &command_names(), 80) else {
            panic!("every command lists");
        };
        assert!(lines.len() <= 3, "{lines:?}");
        assert!(lines.iter().all(|l| l.chars().count() <= 80), "{lines:?}");
        // A candidate wider than the pane gets a row of its own.
        let wide = names(&["a-very-long-profile-name-indeed", "b"]);
        assert_eq!(
            complete("/sandbox ", 9, &wide, 20),
            list(&["  a-very-long-profile-name-indeed", "  b"])
        );
    }

    #[test]
    fn tab_handles_text_beyond_ascii() {
        // Two candidates that differ in their second character, a multi-byte
        // one: no shared prefix past the first letter, and no panic.
        assert_eq!(
            at_end("/model ", &names(&["aé", "aè"])),
            Answer::Replace("/model a".into())
        );
        assert_eq!(
            at_end("/model a", &names(&["aé", "aè"])),
            list(&["  aè  aé"])
        );
        assert_eq!(
            at_end("/model c", &names(&["café-a", "café-b"])),
            Answer::Replace("/model café-".into())
        );
        assert_eq!(
            at_end("/model é", &names(&["étape"])),
            Answer::Replace("/model étape ".into())
        );
    }

    #[test]
    fn tab_does_nothing_on_prose_or_mid_line() {
        let commands = command_names();
        assert_eq!(at_end("help me", &commands), Answer::Nothing, "prose");
        assert_eq!(at_end("", &commands), Answer::Nothing, "an empty line");
        assert_eq!(
            complete("/help", 1, &commands, 80),
            Answer::Nothing,
            "a cursor before the end"
        );
        assert_eq!(
            at_end("/help\n/he", &commands),
            Answer::Nothing,
            "a multi-line input"
        );
        assert_eq!(
            at_end("hello /he", &commands),
            Answer::Nothing,
            "a command mid-prose"
        );
        assert_eq!(
            at_end("/help /he", &commands),
            Answer::Nothing,
            "a slash in an argument"
        );
    }

    #[tokio::test]
    async fn a_shell_id_needs_the_daemon() {
        let (_guard, _home) = crate::test_home();
        // No daemon: the connect fails at once.
        let started = std::time::Instant::now();
        assert!(candidates(Complete::ShellId).await.is_empty());
        assert!(started.elapsed() < std::time::Duration::from_millis(500));
        // A daemon that accepts and never answers: the 500 ms bound ends it.
        let socket = crate::config::default_socket_path();
        if let Some(dir) = socket.parent() {
            std::fs::create_dir_all(dir).expect("socket dir");
        }
        let listener = tokio::net::UnixListener::bind(&socket).expect("bind");
        let held = tokio::spawn(async move {
            let mut kept = Vec::new();
            while let Ok((stream, _)) = listener.accept().await {
                kept.push(stream);
            }
        });
        let started = std::time::Instant::now();
        let ids = candidates(Complete::ShellId).await;
        let took = started.elapsed();
        held.abort();
        assert!(ids.is_empty(), "a silent daemon gives no ids: {ids:?}");
        assert!(
            took >= std::time::Duration::from_millis(450)
                && took < std::time::Duration::from_millis(1500),
            "the wait is bounded at 500 ms, took {took:?}"
        );
    }
}
