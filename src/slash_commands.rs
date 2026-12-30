//! The one table of the chat's slash commands, and what the chat does with a
//! typed line: [`parse`] is the decision the dispatch runs, `/help` and the
//! usage lines read the rows. Data and pure functions only — no terminal code —
//! so the daemon can read the same table.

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
    Factory,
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
    /// What Tab completes at each argument position: position 0 is the first
    /// argument, and so on. Empty when nothing completes.
    pub completions: &'static [Complete],
}

/// Which set of candidates one argument position completes. The matching and
/// the sources live in `cli::completion`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Complete {
    /// No candidates at this position.
    Nothing,
    /// The command names of the table (not the aliases).
    Command,
    /// The configured model names.
    Model,
    /// The prompt file stems, plus `default`.
    Prompt,
    /// The `/prompt` verbs plus the role names (`list show create edit
    /// delete diff default none`, then the roles).
    PromptVerb,
    /// The installed skill names.
    Skill,
    /// The `/session` actions: `list save load delete rename`.
    SessionAction,
    /// The saved session names (after `load`, `delete`, `rename`).
    SessionName,
    /// The `/approvals` actions: `list revoke reset yolo`, and the gate names.
    ApprovalsAction,
    /// `on ask off` (a gate's mode).
    ApprovalsGateMode,
    /// The gate names and `all` (after `revoke`).
    ApprovalsRevoke,
    /// The second `/approvals` argument, which depends on the first:
    /// `cli::completion` turns it into `ApprovalsGateMode`, `ApprovalsRevoke`
    /// or `ApprovalsYolo`.
    ApprovalsSecond,
    /// `on off` (after `yolo`).
    ApprovalsYolo,
    /// The configured host names.
    Host,
    /// The configured sandbox profile names.
    Profile,
    /// The live shell ids the daemon reports.
    ShellId,
}

/// No argument completes anything.
pub const NONE_COMPLETIONS: &[Complete] = &[];

/// Every chat slash command, in `/help` order, which is the order of [`Command`].
pub static TABLE: [Row; 24] = [
    Row {
        id: Command::Help,
        name: "/help",
        aliases: &["/?", "help", "?"],
        args: "[command]",
        group: Group::Chat,
        summary: "show the commands, or one command's usage",
        see: None,
        forms: &[],
        completions: &[Complete::Command],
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
        completions: NONE_COMPLETIONS,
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
            ("/session list", "the saved sessions"),
            (
                "/session save <name> [description] [--force]",
                "save this session",
            ),
            (
                "/session load <name> [--force]",
                "switch to a saved session",
            ),
            ("/session delete <name>", "delete a saved session"),
            ("/session rename <old> <new>", "rename a saved session"),
        ],
        completions: &[Complete::SessionAction, Complete::SessionName],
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
        completions: NONE_COMPLETIONS,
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
        completions: &[Complete::Model],
    },
    Row {
        id: Command::Prompt,
        name: "/prompt",
        aliases: &[],
        args: "[name | action]",
        group: Group::Agent,
        summary: "list, show, edit, delete or diff the roles",
        see: None,
        forms: &[
            ("/prompt", "list the roles (● marks the active one)"),
            ("/prompt <name>", "switch this chat to that role"),
            ("/prompt show <name>", "the role's text"),
            ("/prompt create <name>", "a new role, opened in your editor"),
            ("/prompt edit <name>", "edit the role in your editor"),
            (
                "/prompt delete <name> [--yes]",
                "remove it; without --yes only the plan is shown",
            ),
            (
                "/prompt diff [name]",
                "the on-disk copy against the built-in (daemoneye)",
            ),
            ("/prompt default", "back to the configured role"),
        ],
        completions: &[Complete::PromptVerb, Complete::Prompt],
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
        completions: NONE_COMPLETIONS,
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
        completions: &[Complete::Skill],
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
            (
                "/approvals [list]",
                "the gates, their modes and what is granted",
            ),
            (
                "/approvals <gate> on|ask|off",
                "override one gate for this session",
            ),
            (
                "/approvals revoke <gate>",
                "forget one gate's grants and override",
            ),
            (
                "/approvals revoke all",
                "forget them all, and turn YOLO off",
            ),
            ("/approvals reset", "the same as revoke all"),
            ("/approvals yolo on|off", "turn YOLO on or off"),
        ],
        completions: &[Complete::ApprovalsAction, Complete::ApprovalsSecond],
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
        completions: NONE_COMPLETIONS,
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
        completions: NONE_COMPLETIONS,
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
        completions: NONE_COMPLETIONS,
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
        completions: &[Complete::Host],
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
        completions: &[Complete::Profile],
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
            (
                "ctrl-]",
                "leave the shell ([chat] attach_detach_key sets the key)",
            ),
            ("shift-pgup", "scroll back"),
        ],
        completions: &[Complete::ShellId],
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
        completions: NONE_COMPLETIONS,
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
        completions: &[Complete::ShellId],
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
        completions: NONE_COMPLETIONS,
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
            ("--since 2h", "not older than this (s, m, h or d)"),
        ],
        completions: &[Complete::Host],
    },
    Row {
        id: Command::Log,
        name: "/log",
        aliases: &[],
        args: "<log id>",
        group: Group::Shells,
        summary: "open one recording",
        see: Some("/logs"),
        forms: &[
            ("n / p", "step through the commands"),
            ("space", "replay the command"),
        ],
        completions: NONE_COMPLETIONS,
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
        completions: NONE_COMPLETIONS,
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
        completions: NONE_COMPLETIONS,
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
        completions: NONE_COMPLETIONS,
    },
    Row {
        id: Command::Factory,
        name: "/factory",
        aliases: &[],
        args: "[action] [args]",
        group: Group::Runs,
        summary: "factory: status, answer, stop, start, check",
        see: Some("/runs"),
        forms: &[
            ("/factory [project]", "every project, or one project's runs"),
            (
                "/factory answer <project> <word> [note]",
                "answer what a project waits for",
            ),
            ("/factory stop <project>", "stop a project's run"),
            (
                "/factory start <project> <milestone>",
                "start a run; a path to a repository does too",
            ),
            (
                "/factory start <project> --goal <text>",
                "have a milestone planned from a goal first",
            ),
            (
                "/factory check [project]",
                "try each role's model with a small call",
            ),
        ],
        completions: NONE_COMPLETIONS,
    },
];

/// The row for one command id.
pub fn row(id: Command) -> &'static Row {
    &TABLE[id as usize]
}

/// What the chat does with one typed line.
pub enum Parsed<'a> {
    /// Text for the model.
    Prose,
    /// Shaped like a command, but none: its first word.
    Unknown(&'a str),
    /// A command that got arguments it does not take, or none where it needs
    /// one: show its usage and do nothing.
    Usage(&'static Row),
    /// A command and its arguments, trimmed.
    Run(Command, &'a str),
}

/// The chat's decision for a typed line, before anything acts on it.
///
/// `/tail`, `/log`, `/attach` and `/shell` take one word; what follows it is
/// ignored.
pub fn parse(line: &str) -> Parsed<'_> {
    let Some((row, rest)) = lookup(line) else {
        let first = line.split_whitespace().next().unwrap_or("");
        return if is_command_shaped(first) {
            Parsed::Unknown(first)
        } else {
            Parsed::Prose
        };
    };
    let takes_none = row.args.is_empty();
    let needs_one = row.args.starts_with('<');
    if (takes_none && !rest.is_empty()) || (needs_one && rest.is_empty()) {
        return Parsed::Usage(row);
    }
    let one_word = matches!(
        row.id,
        Command::Tail | Command::Log | Command::Attach | Command::Shell
    );
    let rest = if one_word {
        rest.split_whitespace().next().unwrap_or("")
    } else {
        rest
    };
    Parsed::Run(row.id, rest)
}

/// Whether `word` looks like a command (`/word`) rather than a path or prose
/// that merely starts with a slash (`/etc/passwd`).
fn is_command_shaped(word: &str) -> bool {
    word.strip_prefix('/').is_some_and(|name| {
        !name.is_empty()
            && name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    })
}

/// Which command a line is, by its first word, and the rest of the line,
/// trimmed. The bare words `help`, `?`, `exit` and `quit` are commands only
/// when they are the whole line: `help me debug this` is prose.
fn lookup(line: &str) -> Option<(&'static Row, &str)> {
    let line = line.trim();
    let (first, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
    let rest = rest.trim();
    let row = TABLE
        .iter()
        .find(|r| r.name == first || r.aliases.contains(&first))?;
    (first.starts_with('/') || rest.is_empty()).then_some((row, rest))
}

/// The command `/help <word>` names: by name or alias, with or without the
/// slash.
pub fn resolve(word: &str) -> Option<&'static Row> {
    let name = word.trim_start_matches('/');
    TABLE.iter().find(|r| {
        std::iter::once(&r.name)
            .chain(r.aliases)
            .any(|n| n.trim_start_matches('/') == name)
    })
}

/// The usage line for one command:
/// `usage: /tail <shell id>  (see /shells)`.
pub fn usage(r: &Row) -> String {
    let see = r.see.map_or(String::new(), |s| format!("  (see {s})"));
    format!("usage: {}{see}", synopsis(r))
}

/// The name and its arguments: `/tail <shell id>`.
pub fn synopsis(r: &Row) -> String {
    if r.args.is_empty() {
        r.name.to_string()
    } else {
        format!("{} {}", r.name, r.args)
    }
}

/// Whether a line is echoed into the chat as the user's turn: only what
/// reaches the model is, prose and a `/skill` line.
pub fn echoes(line: &str) -> bool {
    matches!(parse(line), Parsed::Prose | Parsed::Run(Command::Skill, _))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `parse` says, in one comparable word.
    fn said(line: &str) -> String {
        match parse(line) {
            Parsed::Prose => "prose".to_string(),
            Parsed::Unknown(word) => format!("unknown {word}"),
            Parsed::Usage(r) => usage(r),
            Parsed::Run(id, rest) => format!("{id:?}({rest})"),
        }
    }

    #[test]
    fn every_name_and_alias_is_unique() {
        let mut seen: Vec<&str> = Vec::new();
        for (i, r) in TABLE.iter().enumerate() {
            assert_eq!(r.id as usize, i, "{} is not in its place", r.name);
            assert!(r.name.starts_with('/'), "{} must start with '/'", r.name);
            seen.push(r.name);
            seen.extend(r.aliases);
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
    }

    #[test]
    fn a_line_finds_its_command() {
        for r in &TABLE {
            for name in std::iter::once(&r.name).chain(r.aliases) {
                let (found, rest) = lookup(name).expect("every name looks up");
                assert_eq!((found.id, rest), (r.id, ""), "{name}");
                if name.starts_with('/') {
                    let line = format!("  {name}   two  words ");
                    let (found, rest) = lookup(&line).expect("a name with words after it");
                    assert_eq!((found.id, rest), (r.id, "two  words"), "{line:?}");
                }
            }
        }
    }

    #[test]
    fn prose_is_not_a_command() {
        for line in [
            "help me debug this",
            "exit code 3?",
            "? what",
            "quit now",
            "/etc/hosts is missing",
            "/",
            "shell pinky",
            "log",
            "",
            "   ",
        ] {
            assert_eq!(said(line), "prose", "{line:?}");
        }
        for word in [
            "/shellsx",
            "/logs-x",
            "/HELP",
            "/sandboxes",
            "/skillset",
            "/a_b",
        ] {
            assert_eq!(said(word), format!("unknown {word}"));
            assert_eq!(said(&format!("{word} x")), format!("unknown {word}"));
        }
    }

    #[test]
    fn a_command_without_arguments_refuses_them() {
        for r in TABLE.iter().filter(|r| r.args.is_empty()) {
            assert_eq!(said(&format!("{} x", r.name)), usage(r));
            assert_eq!(said(r.name), format!("{:?}()", r.id));
        }
        assert_eq!(said("/clear all"), "usage: /clear");
        assert_eq!(said("/new x"), "usage: /clear");
        assert_eq!(said("/exit now"), "usage: /exit");
        assert_eq!(said("/agents s3"), "usage: /agents");
        assert_eq!(said("/limits reset"), "usage: /limits");
        assert_eq!(said("/clear"), "Clear()");
        assert_eq!(said("/model deepseek"), "Model(deepseek)");
    }

    #[test]
    fn a_command_that_needs_an_argument_shows_its_usage_without_one() {
        assert_eq!(said("/tail"), "usage: /tail <shell id>  (see /shells)");
        assert_eq!(said("/watch  "), "usage: /tail <shell id>  (see /shells)");
        assert_eq!(said("/log"), "usage: /log <log id>  (see /logs)");
        assert_eq!(said("/run"), "usage: /run <run id>  (see /runs)");
        assert_eq!(said("/stop"), "usage: /stop <run id>  (see /runs)");
        assert_eq!(said("/skill"), "usage: /skill <name> [args]  (see /skills)");
        assert_eq!(said("/attach"), "Attach()", "a bare /attach is the picker");
        assert_eq!(said("/sandbox"), "Sandbox()", "a bare /sandbox lists");
    }

    #[test]
    fn a_shell_or_log_id_is_one_word() {
        assert_eq!(said("/tail s3 x"), "Tail(s3)");
        assert_eq!(said("/log s3-17 x"), "Log(s3-17)");
        assert_eq!(said("/attach s3 x"), "Attach(s3)");
        assert_eq!(said("/shell pinky x"), "Shell(pinky)");
        assert_eq!(said("/skill pdf a b"), "Skill(pdf a b)");
        assert_eq!(said("/sandbox dev claude x"), "Sandbox(dev claude x)");
    }

    #[test]
    fn only_model_turns_are_echoed() {
        for r in TABLE.iter().filter(|r| r.id != Command::Skill) {
            for name in std::iter::once(&r.name).chain(r.aliases) {
                assert!(!echoes(name), "{name} is handled in the chat");
            }
        }
        assert!(echoes("/skill probe hello"));
        assert!(!echoes("/skill"), "a bare /skill shows its usage");
        assert!(echoes("help me debug this"));
        assert!(echoes("/etc/hosts is missing"));
    }

    #[test]
    fn resolve_takes_a_name_or_an_alias_with_or_without_the_slash() {
        for word in ["/tail", "tail", "/watch", "watch"] {
            assert_eq!(resolve(word).map(|r| r.id), Some(Command::Tail), "{word}");
        }
        assert_eq!(resolve("?").map(|r| r.id), Some(Command::Help));
        assert!(resolve("nope").is_none());
        assert!(resolve("").is_none());
    }

    #[test]
    fn command_shaped_accepts_plain_commands() {
        assert!(is_command_shaped("/pane"));
        assert!(is_command_shaped("/session"));
        assert!(is_command_shaped("/model"));
        assert!(is_command_shaped("/a-b_c"));
    }

    #[test]
    fn command_shaped_rejects_paths_and_prose() {
        assert!(!is_command_shaped("/etc/passwd"));
        assert!(!is_command_shaped("/"));
        assert!(!is_command_shaped("/path/to/file"));
        assert!(!is_command_shaped("not a command"));
    }
}
