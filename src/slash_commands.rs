//! The one table of the chat's slash commands. Every command the chat knows
//! is a row here: the dispatch matches on the row's id, `/help` renders from
//! the table, and `/help <command>` and the usage lines read a row's fields.
//! Data and pure functions only — no terminal code — so the daemon can read
//! the same table.

/// One chat slash command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Help,
    Clear,
    Session,
    Exit,
    Model,
    Prompt,
    Skills,
    Skill,
    Approvals,
    Limits,
    Refresh,
    Shells,
    Shell,
    Sandbox,
    Attach,
    Agents,
    Tail,
    Hosts,
    Logs,
    Log,
    Runs,
    Run,
    Stop,
}

/// The `/help` group a command sits under.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Chat,
    Agent,
    Shells,
    Runs,
}

impl Group {
    /// The groups in `/help` order.
    pub const ALL: [Group; 4] = [Group::Chat, Group::Agent, Group::Shells, Group::Runs];

    pub fn name(self) -> &'static str {
        match self {
            Group::Chat => "Chat",
            Group::Agent => "Agent",
            Group::Shells => "Shells",
            Group::Runs => "Runs",
        }
    }
}

/// One row of the table: what the command is called, what it takes, and how
/// `/help` describes it.
pub struct Row {
    pub id: Command,
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    /// The argument column: `""` when the command takes nothing, otherwise
    /// the shape shown after the name (`[command]`, `<shell id>`, …).
    pub args: &'static str,
    pub group: Group,
    pub summary: &'static str,
    /// A related command named after the usage line: `(see /shells)`.
    pub see: Option<&'static str>,
    /// Known forms or keys: the form and what it does.
    pub forms: &'static [(&'static str, &'static str)],
}

/// Every chat slash command, in `/help` order.
pub const TABLE: &[Row] = &[
    Row {
        id: Command::Help,
        name: "/help",
        aliases: &["/?", "help", "?"],
        args: "[command]",
        group: Group::Chat,
        summary: "show the commands, or one command's usage",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Clear,
        name: "/clear",
        aliases: &["/new"],
        args: "",
        group: Group::Chat,
        summary: "start a new session",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Session,
        name: "/session",
        aliases: &["/sessions"],
        args: "[action]",
        group: Group::Chat,
        summary: "save, load, list, rename or delete sessions",
        see: None,
        forms: &[
            ("list", "the saved sessions"),
            ("save <name> [description] [--force]", "save this session"),
            ("load <name> [--force]", "switch to a saved session"),
            ("delete <name>", "forget a saved session"),
            ("rename <old> <new>", "rename a saved session"),
        ],
    },
    Row {
        id: Command::Exit,
        name: "/exit",
        aliases: &["/quit", "exit", "quit"],
        args: "",
        group: Group::Chat,
        summary: "quit the chat",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Model,
        name: "/model",
        aliases: &["/models"],
        args: "[name]",
        group: Group::Agent,
        summary: "list the models, or switch",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Prompt,
        name: "/prompt",
        aliases: &[],
        args: "[name]",
        group: Group::Agent,
        summary: "list the system prompts, or switch",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Skills,
        name: "/skills",
        aliases: &[],
        args: "",
        group: Group::Agent,
        summary: "list the installed skills",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Skill,
        name: "/skill",
        aliases: &[],
        args: "<name> [args]",
        group: Group::Agent,
        summary: "run one skill for this turn",
        see: Some("/skills"),
        forms: &[],
    },
    Row {
        id: Command::Approvals,
        name: "/approvals",
        aliases: &["/approval"],
        args: "[action]",
        group: Group::Agent,
        summary: "what the agent may do without asking",
        see: None,
        forms: &[
            ("[list]", "the gates, their modes and this session's grants"),
            ("<gate> on|ask|off", "override one gate for this session"),
            ("revoke <gate>", "forget one gate's grant and override"),
            ("revoke all", "forget every grant and override"),
            ("reset", "same as revoke all"),
            ("yolo on|off", "turn YOLO on or off"),
        ],
    },
    Row {
        id: Command::Limits,
        name: "/limits",
        aliases: &[],
        args: "",
        group: Group::Agent,
        summary: "tool and turn limits, and how much is used",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Refresh,
        name: "/refresh",
        aliases: &[],
        args: "",
        group: Group::Agent,
        summary: "read this host's context again",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Shells,
        name: "/shells",
        aliases: &[],
        args: "",
        group: Group::Shells,
        summary: "list the shells DaemonEye runs",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Shell,
        name: "/shell",
        aliases: &[],
        args: "[host]",
        group: Group::Shells,
        summary: "open a shell of your own",
        see: Some("/hosts"),
        forms: &[],
    },
    Row {
        id: Command::Sandbox,
        name: "/sandbox",
        aliases: &[],
        args: "[profile] [agent]",
        group: Group::Shells,
        summary: "open a shell in a fresh sandbox, or list them",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Attach,
        name: "/attach",
        aliases: &[],
        args: "[shell id]",
        group: Group::Shells,
        summary: "type into a live shell",
        see: Some("/shells"),
        forms: &[
            ("ctrl-]", "leaves (set by [chat] attach_detach_key)"),
            ("shift-pgup", "scrolls back"),
        ],
    },
    Row {
        id: Command::Agents,
        name: "/agents",
        aliases: &[],
        args: "",
        group: Group::Shells,
        summary: "pick a live shell to attach to",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Tail,
        name: "/tail",
        aliases: &["/watch"],
        args: "<shell id>",
        group: Group::Shells,
        summary: "watch a live shell, read-only",
        see: Some("/shells"),
        forms: &[],
    },
    Row {
        id: Command::Hosts,
        name: "/hosts",
        aliases: &[],
        args: "",
        group: Group::Shells,
        summary: "configured hosts and their ssh state",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Logs,
        name: "/logs",
        aliases: &[],
        args: "[host] [filters]",
        group: Group::Shells,
        summary: "list past shell recordings",
        see: None,
        forms: &[
            ("[host]", "one host's recordings"),
            ("--owner chat|ghost|adopted", "whose shells"),
            ("--since 2h", "an age window"),
        ],
    },
    Row {
        id: Command::Log,
        name: "/log",
        aliases: &[],
        args: "<log id>",
        group: Group::Shells,
        summary: "open one recording",
        see: Some("/logs"),
        forms: &[("n / p", "step through the commands"), ("space", "replays")],
    },
    Row {
        id: Command::Runs,
        name: "/runs",
        aliases: &[],
        args: "",
        group: Group::Runs,
        summary: "recent chat turns and ghost runs",
        see: None,
        forms: &[],
    },
    Row {
        id: Command::Run,
        name: "/run",
        aliases: &[],
        args: "<run id>",
        group: Group::Runs,
        summary: "the end of one run's log",
        see: Some("/runs"),
        forms: &[],
    },
    Row {
        id: Command::Stop,
        name: "/stop",
        aliases: &[],
        args: "<run id>",
        group: Group::Runs,
        summary: "ask a run to stop",
        see: Some("/runs"),
        forms: &[],
    },
];

/// The row for one command id.
pub fn row(id: Command) -> &'static Row {
    TABLE
        .iter()
        .find(|r| r.id == id)
        .unwrap_or_else(|| unreachable_row(id))
}

#[cold]
#[inline(never)]
fn unreachable_row(id: Command) -> ! {
    panic!("no table row for {id:?}")
}

/// Which command a typed line is, and the rest of the line after the name or
/// alias, trimmed. `None` when the line is prose.
///
/// The first word decides, by name or alias: `/shellsx` is not `/shells`. The
/// bare words `help`, `?`, `exit` and `quit` are commands only when they are
/// the whole line — `help me debug this` is prose.
pub fn lookup(line: &str) -> Option<(&'static Row, &str)> {
    let trimmed = line.trim();
    let (first, rest) = match trimmed.split_once(char::is_whitespace) {
        Some((f, r)) => (f, r.trim()),
        None => (trimmed, ""),
    };
    for r in TABLE {
        if r.name == first {
            return Some((r, rest));
        }
        if r.aliases.contains(&first) {
            // A bare word is an alias only of the whole line.
            if !first.starts_with('/') && !rest.is_empty() {
                continue;
            }
            return Some((r, rest));
        }
    }
    None
}

/// The row a `/help <command>` token names: with or without the slash, or an
/// alias. Only the first word counts.
pub fn resolve(token: &str) -> Option<&'static Row> {
    let word = token.split_whitespace().next()?;
    if word.is_empty() {
        return None;
    }
    let line = if word.starts_with('/') {
        word.to_string()
    } else {
        format!("/{word}")
    };
    lookup(&line).map(|(r, _)| r)
}

/// The usage line for one command:
/// `usage: /tail <shell id>  (see /shells)`.
pub fn usage(r: &Row) -> String {
    let mut s = format!("usage: {}", r.name);
    if !r.args.is_empty() {
        s.push(' ');
        s.push_str(r.args);
    }
    if let Some(see) = r.see {
        s.push_str(&format!("  (see {see})"));
    }
    s
}

/// The width of the `/help` command column: the widest name-with-arguments.
pub fn cell_width() -> usize {
    TABLE
        .iter()
        .map(|r| r.name.chars().count() + args_width(r))
        .max()
        .unwrap_or(0)
}

fn args_width(r: &Row) -> usize {
    if r.args.is_empty() {
        0
    } else {
        r.args.chars().count() + 1
    }
}

/// Whether a command that takes no arguments was given some
/// (`/clear all`, `/limits reset`): the dispatch shows the usage line and
/// does nothing.
pub fn refuses_args(r: &Row, rest: &str) -> bool {
    r.args.is_empty() && !rest.is_empty()
}

/// Whether the line reaches the model and is therefore echoed: only a
/// `/skill` line and prose are.
pub fn echoes(line: &str) -> bool {
    match lookup(line) {
        None => true,
        Some((r, _)) => r.id == Command::Skill,
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Command, Group, TABLE, cell_width, echoes, lookup, refuses_args, resolve, row, usage,
    };

    #[test]
    fn every_name_and_alias_is_unique() {
        let mut seen: Vec<&str> = Vec::new();
        for r in TABLE {
            assert!(r.name.starts_with('/'), "{} must start with '/'", r.name);
            seen.push(r.name);
            for alias in r.aliases {
                seen.push(alias);
            }
            if let Some(see) = r.see {
                assert!(
                    TABLE.iter().any(|t| t.name == see),
                    "{see} must name a command"
                );
            }
        }
        let len = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), len, "names and aliases must be unique");
        for id in [
            Command::Help,
            Command::Clear,
            Command::Session,
            Command::Exit,
            Command::Model,
            Command::Prompt,
            Command::Skills,
            Command::Skill,
            Command::Approvals,
            Command::Limits,
            Command::Refresh,
            Command::Shells,
            Command::Shell,
            Command::Sandbox,
            Command::Attach,
            Command::Agents,
            Command::Tail,
            Command::Hosts,
            Command::Logs,
            Command::Log,
            Command::Runs,
            Command::Run,
            Command::Stop,
        ] {
            row(id);
        }
    }

    #[test]
    fn a_line_finds_its_command() {
        for r in TABLE {
            let (found, rest) = lookup(r.name).expect("every name looks up");
            assert_eq!(found.id, r.id);
            assert_eq!(rest, "", "a bare name has no rest");
            if r.name.starts_with('/') {
                let line = format!("{}   word", r.name);
                let (found, rest) = lookup(&line).expect("name with a word after it");
                assert_eq!(found.id, r.id);
                assert_eq!(rest, "word", "the rest comes back trimmed");
            }
            for alias in r.aliases {
                let (found, rest) = lookup(alias).expect("every alias looks up");
                assert_eq!(found.id, r.id);
                assert_eq!(rest, "");
                // A bare-word alias (`help`, `?`, `exit`, `quit`) is a
                // command only when it is the whole line; a `/` alias takes
                // words after it.
                if alias.starts_with('/') {
                    let line = format!("{alias} tail words");
                    let (found, rest) = lookup(&line).expect("alias with words after it");
                    assert_eq!(found.id, r.id);
                    assert_eq!(rest, "tail words");
                }
            }
        }
    }

    #[test]
    fn prose_is_not_a_command() {
        for line in [
            "help me debug this",
            "exit code 3?",
            "/etc/hosts is missing",
            "/shellsx",
            "/logs-x",
            "shell pinky",
            "",
            "   ",
        ] {
            assert!(
                lookup(line).is_none(),
                "{line:?} must not look up as a command"
            );
        }
    }

    #[test]
    fn a_command_without_arguments_refuses_them() {
        assert!(
            refuses_args(row(Command::Clear), "all"),
            "/clear all refused"
        );
        assert!(
            refuses_args(row(Command::Limits), "reset"),
            "/limits reset refused"
        );
        assert!(!refuses_args(row(Command::Clear), ""), "/clear runs");
        assert!(
            !refuses_args(row(Command::Model), "deepseek"),
            "/model takes a name"
        );
        let (r, rest) = lookup("/clear all").expect("still the clear command");
        assert_eq!(r.id, Command::Clear);
        assert_eq!(rest, "all");
    }

    #[test]
    fn only_model_turns_are_echoed() {
        for r in TABLE {
            if r.id == Command::Skill {
                continue;
            }
            assert!(
                !echoes(r.name),
                "{} is handled locally and must not be echoed",
                r.name
            );
        }
        assert!(
            echoes("/skill probe hello"),
            "a /skill line is a model turn"
        );
        assert!(echoes("help me debug this"), "prose is echoed");
        assert!(echoes("/etc/hosts is missing"), "a path is prose");
    }

    #[test]
    fn resolve_takes_the_slash_or_the_bare_name_or_an_alias() {
        assert_eq!(resolve("shells").map(|r| r.id), Some(Command::Shells));
        assert_eq!(resolve("/shells").map(|r| r.id), Some(Command::Shells));
        assert_eq!(resolve("watch").map(|r| r.id), Some(Command::Tail));
        assert_eq!(resolve("/watch  ").map(|r| r.id), Some(Command::Tail));
        assert!(resolve("nope").is_none(), "unknown names do not resolve");
        assert!(resolve("").is_none());
    }

    #[test]
    fn usage_names_the_command_its_arguments_and_its_see() {
        assert_eq!(
            usage(row(Command::Tail)),
            "usage: /tail <shell id>  (see /shells)"
        );
        assert_eq!(usage(row(Command::Clear)), "usage: /clear");
        assert_eq!(
            usage(row(Command::Skill)),
            "usage: /skill <name> [args]  (see /skills)"
        );
    }

    #[test]
    fn the_column_is_as_wide_as_the_wideest_arguments() {
        assert_eq!(cell_width(), "/sandbox [profile] [agent]".len());
    }

    #[test]
    fn every_group_holds_its_commands() {
        for group in Group::ALL {
            assert!(
                TABLE.iter().any(|r| r.group == group),
                "group {} must not be empty",
                group.name()
            );
        }
    }
}
