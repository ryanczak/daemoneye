//! The pure `Foreground` classifier: what holds a shell's terminal, decided
//! from the host's `Status` reply (local shells) or from the daemon's own
//! bookkeeping (transport shells).
//!
//! Design: `docs/design/interactive-shells.md` D3; the row matrix in § 5 is
//! what [`classify_matches_the_design_matrix`] and
//! [`classify_transport_matches_the_design_matrix`] pin.

use crate::shell::proto::{ShellResponse, ShellState};
use crate::shell::registry::ShellRecord;

/// What holds a shell's terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Foreground {
    /// `ShellState::Idle`: the shell owns its own terminal.
    Prompt,
    /// `ShellState::Running` with a named (or unknown) command in the
    /// foreground; `tui` is the raw-mode / alt-screen bit.
    Program { cmd: String, tui: bool },
    /// A stopped job holds the terminal.
    Paused { cmd: String },
    /// The shell child has exited.
    Exited,
    /// The status is unreadable, or the host predates the foreground facts
    /// and cannot answer. Treated as busy everywhere a decision is made.
    Unknown,
}

impl std::fmt::Display for Foreground {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Foreground::Prompt => write!(f, "shell prompt"),
            Foreground::Program { cmd, tui: true } => write!(f, "running {cmd} (TUI)"),
            Foreground::Program { cmd, tui: false } => write!(f, "running {cmd}"),
            Foreground::Paused { cmd } => write!(f, "paused {cmd}"),
            Foreground::Exited => write!(f, "exited"),
            Foreground::Unknown => write!(f, "unknown"),
        }
    }
}

/// Classify a shell from its host's `Status` reply.
///
/// `None` — the host did not answer — and a reply that is not a `Status`
/// frame classify `Unknown`. A `Status` without `raw_mode` (a host from
/// before this milestone) classifies `Unknown` in **every** state, never
/// `Prompt`: the cost of a false "busy" is a fresh shell, the cost of a
/// false "prompt" is a poisoned program. `alt_screen` and `foreground` ride
/// on the same build as `raw_mode`, so a host that answers one answers all;
/// a `None` foreground means the group is the shell's own, which is `"?"`
/// as a command name, not an absence.
pub fn classify(status: Option<&ShellResponse>) -> Foreground {
    let Some(ShellResponse::Status {
        state,
        raw_mode,
        alt_screen,
        foreground,
        ..
    }) = status
    else {
        return Foreground::Unknown;
    };
    if *state == ShellState::Exited {
        return Foreground::Exited;
    }
    let Some(raw_mode) = raw_mode else {
        return Foreground::Unknown;
    };
    let cmd = foreground.clone().unwrap_or_else(|| "?".to_string());
    match state {
        ShellState::Idle => Foreground::Prompt,
        ShellState::Paused => Foreground::Paused { cmd },
        ShellState::Running => Foreground::Program {
            cmd,
            tui: *raw_mode || *alt_screen == Some(true),
        },
        // The early return above already answered `Exited`; this arm is real
        // code, not a proof the match is exhaustive.
        ShellState::Exited => Foreground::Exited,
    }
}

/// A record's one routing rule: transport records (`host` named or a
/// `sandbox` set) go through [`classify_transport`] — the daemon's own
/// bookkeeping, since the local terminal cannot say anything over ssh or
/// sbx — and every other record goes through [`classify`], the host's
/// `Status` reply. `status` is the reply to a `Status` probe (a missing
/// probe answers `None`, which a transport record classifies from
/// `in_flight`/`last_line` alone and a local record reads `Unknown`); the
/// last non-blank rendered row of a `Screen` read is what a transport
/// record's prompt test reads.
///
/// Pure, so both the classification and its tests are.
pub fn classify_record(
    record: &ShellRecord,
    status: Option<&ShellResponse>,
    last_line: Option<&str>,
) -> Foreground {
    let transport =
        record.sandbox.is_some() || matches!(record.host, crate::host::HostId::Named(_));
    let state = match status {
        Some(ShellResponse::Status { state, .. }) => Some(*state),
        // Not a `Status` reply at all: the terminal says nothing either way.
        Some(_) => None,
        None => None,
    };
    if transport {
        let in_flight = record.in_flight.as_ref().map(|f| f.cmd.as_str());
        let sandbox = record
            .sandbox
            .as_ref()
            .map(|name| record.profile.clone().unwrap_or_else(|| name.clone()));
        match state {
            Some(state) => classify_transport(state, in_flight, last_line, sandbox.as_deref()),
            None => Foreground::Unknown,
        }
    } else {
        classify(status)
    }
}

/// Classify a transport shell (a record with a named `host` or a `sandbox`)
/// from the daemon's own bookkeeping, never from the local terminal: over
/// ssh or sbx the local pty slave sits in raw mode for the life of the
/// session, so the terminal says nothing about the remote side.
///
/// - `state == Exited` → `Exited`;
/// - `in_flight` set — the daemon has a marker-wrapped command outstanding
///   on this shell — → `Program { cmd: <that command>, tui: false }`;
/// - otherwise, when the last non-blank rendered row ends in a prompt
///   character (`$`, `#`, `%`, `>` not preceded by a digit) → `Prompt`;
/// - otherwise → `Program { cmd: "<remote>", tui: true }`: something the
///   daemon did not start holds the remote terminal. A sandbox shell names
///   what the probe cannot see through instead: `cmd: "in sandbox <name>"`
///   (issue #40) — the local child is `sbx exec`, so `<remote>` would name
///   nothing. `sandbox` is `None` for an ssh transport shell, which keeps
///   `<remote>`.
pub fn classify_transport(
    state: ShellState,
    in_flight: Option<&str>,
    last_line: Option<&str>,
    sandbox: Option<&str>,
) -> Foreground {
    match state {
        ShellState::Exited => Foreground::Exited,
        _ => match in_flight {
            Some(cmd) => Foreground::Program {
                cmd: cmd.to_string(),
                tui: false,
            },
            None => match last_line.filter(|l| is_prompt_line(l)) {
                Some(_) => Foreground::Prompt,
                None => {
                    let cmd = match sandbox {
                        Some(name) => format!("in sandbox {name}"),
                        None => "<remote>".to_string(),
                    };
                    Foreground::Program { cmd, tui: true }
                }
            },
        },
    }
}

/// Whether a rendered row reads as a shell prompt: trimmed, it ends in `$`,
/// `#`, `%` or `>` — with the digit exclusion applying to `%` **only**.
/// A digit before `%` is a progress counter (`Progress 50%`); before `$`, `#`
/// or `>` it is a shell version, which bash and sh print in their default
/// prompts on a host with no rc file (`bash-5.2$ `, `sh-5.2# `).
fn is_prompt_line(line: &str) -> bool {
    let trimmed = line.trim_end();
    let mut chars = trimmed.chars();
    let Some(last) = chars.next_back() else {
        return false;
    };
    if !matches!(last, '$' | '#' | '%' | '>') {
        return false;
    }
    !(last == '%' && matches!(chars.next_back(), Some(c) if c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::HostId;
    use crate::shell::ShellRecord;
    use crate::shell::registry::{Owner, ShellId};

    fn status(
        state: ShellState,
        raw: Option<bool>,
        alt: Option<bool>,
        fg: Option<&str>,
    ) -> ShellResponse {
        ShellResponse::Status {
            state,
            rows: 24,
            cols: 80,
            pid: 1,
            raw_mode: raw,
            alt_screen: alt,
            foreground: fg.map(str::to_string),
            programs: Vec::new(),
        }
    }

    #[test]
    fn classify_matches_the_design_matrix() {
        let cases: Vec<(ShellResponse, Foreground)> = vec![
            // Idle: the shell owns its own terminal.
            (
                status(ShellState::Idle, Some(false), Some(false), None),
                Foreground::Prompt,
            ),
            // Running, cooked, a plain command.
            (
                status(ShellState::Running, Some(false), Some(false), Some("sleep")),
                Foreground::Program {
                    cmd: "sleep".into(),
                    tui: false,
                },
            ),
            // Running, raw mode only.
            (
                status(ShellState::Running, Some(true), Some(false), Some("claude")),
                Foreground::Program {
                    cmd: "claude".into(),
                    tui: true,
                },
            ),
            // Running, raw mode and alt screen.
            (
                status(ShellState::Running, Some(true), Some(true), Some("vim")),
                Foreground::Program {
                    cmd: "vim".into(),
                    tui: true,
                },
            ),
            // Running, alt screen only.
            (
                status(ShellState::Running, Some(false), Some(true), Some("less")),
                Foreground::Program {
                    cmd: "less".into(),
                    tui: true,
                },
            ),
            // Paused, facts whatever they are.
            (
                status(ShellState::Paused, Some(false), Some(false), Some("sleep")),
                Foreground::Paused {
                    cmd: "sleep".into(),
                },
            ),
            // Exited, facts whatever they are.
            (
                status(ShellState::Exited, None, None, None),
                Foreground::Exited,
            ),
        ];
        for (i, (reply, want)) in cases.into_iter().enumerate() {
            assert_eq!(
                classify(Some(&reply)),
                want,
                "row {i} of the design matrix, reply {reply:?}"
            );
        }
        assert_eq!(classify(None), Foreground::Unknown, "no answer");
        assert_eq!(
            classify(Some(&ShellResponse::Ok)),
            Foreground::Unknown,
            "a non-Status reply"
        );
    }

    #[test]
    fn classify_never_calls_a_pre_phase_host_a_prompt() {
        // Every field `None`: a host from before this milestone. The facts
        // are absent, so the classification is `Unknown` in every state —
        // never `Prompt`, which would let a command be typed into whatever
        // really holds the terminal.
        for state in [ShellState::Idle, ShellState::Running, ShellState::Paused] {
            assert_eq!(
                classify(Some(&status(state, None, None, None))),
                Foreground::Unknown,
                "state {state:?} with no foreground facts"
            );
        }
    }

    #[test]
    fn classify_transport_matches_the_design_matrix() {
        // in_flight set: the daemon's own command is outstanding.
        assert_eq!(
            classify_transport(
                ShellState::Running,
                Some("cargo build"),
                Some("Compiling 3 crates"),
                None,
            ),
            Foreground::Program {
                cmd: "cargo build".into(),
                tui: false
            },
            "in_flight wins over whatever the last row shows"
        );
        // No in_flight, last row a prompt: reusable.
        assert_eq!(
            classify_transport(ShellState::Running, None, Some("matt@zoidberg:~$ "), None),
            Foreground::Prompt,
            "a remote prompt row"
        );
        // No in_flight, last row not a prompt: something daemon-unknown holds
        // the remote terminal.
        assert_eq!(
            classify_transport(ShellState::Running, None, Some("claude> thinking"), None),
            Foreground::Program {
                cmd: "<remote>".into(),
                tui: true
            },
            "a non-prompt last row"
        );
        // Exited wins over everything.
        assert_eq!(
            classify_transport(ShellState::Exited, Some("cargo build"), None, None),
            Foreground::Exited,
            "exited"
        );
    }

    /// Issue #40: a sandbox transport shell's local child is `sbx exec`, so
    /// the fallback cannot name `<remote>` — it names the sandbox instead,
    /// `in sandbox <profile>` when the record carries a profile, else
    /// `in sandbox <name>`. An ssh transport shell (no sandbox) keeps
    /// `<remote>`.
    #[test]
    fn a_sandbox_shell_foreground_names_its_sandbox() {
        use crate::shell::InFlight;
        let record = |sandbox: Option<&str>, profile: Option<&str>| ShellRecord {
            id: ShellId::from_index(0),
            owner: Owner::Chat("r".into()),
            host: HostId::Local,
            sandbox: sandbox.map(str::to_string),
            profile: profile.map(str::to_string),
            started_unix: 1000,
            dedicated: false,
            exited_unix: None,
            last_foreground: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
        };
        let reply = status(ShellState::Running, Some(true), Some(false), None);
        let tui_row = Some("claude> thinking");

        // Profile wins over the sandbox name.
        assert_eq!(
            classify_record(
                &record(Some("de-shell-1"), Some("dev")),
                Some(&reply),
                tui_row
            ),
            Foreground::Program {
                cmd: "in sandbox dev".into(),
                tui: true
            },
            "the record's profile names the sandbox when there is one"
        );
        // No profile: the sandbox's own name.
        assert_eq!(
            classify_record(&record(Some("de-shell-1"), None), Some(&reply), tui_row),
            Foreground::Program {
                cmd: "in sandbox de-shell-1".into(),
                tui: true
            },
            "with no profile the sandbox's name is shown"
        );
        // Prompt and in_flight rules unchanged by the sandbox naming.
        assert_eq!(
            classify_record(
                &record(Some("de-shell-1"), None),
                Some(&reply),
                Some("matt@sbx:~$ ")
            ),
            Foreground::Prompt,
            "a sandbox shell at a prompt is still Prompt"
        );
        let mut busy = record(Some("de-shell-1"), None);
        busy.in_flight = Some(InFlight {
            cmd: "cargo build".into(),
            started_unix: 1000,
            handed_off: false,
        });
        assert_eq!(
            classify_record(&busy, Some(&reply), tui_row),
            Foreground::Program {
                cmd: "cargo build".into(),
                tui: false
            },
            "in_flight still wins inside a sandbox"
        );
        // An ssh transport shell (no sandbox) keeps `<remote>`.
        let mut ssh = record(None, None);
        ssh.host = HostId::Named("zoidberg".into());
        assert_eq!(
            classify_record(&ssh, Some(&reply), tui_row),
            Foreground::Program {
                cmd: "<remote>".into(),
                tui: true
            },
            "a no-sandbox transport shell keeps <remote>"
        );
    }

    #[test]
    fn classify_transport_prompt_rule() {
        for line in [
            "matt@zoidberg:~$ ",
            "root@box:/# ",
            "zoidberg% ",
            "PS C:\\> ",
            "bash-5.2$ ",
            "sh-5.2# ",
        ] {
            assert!(is_prompt_line(line), "must match: {line:?}");
        }
        for line in [
            "Progress 50%",
            "100%",
            "Password:",
            "Continue? (y/n)",
            "",
            "   ",
        ] {
            assert!(!is_prompt_line(line), "must NOT match: {line:?}");
        }
    }

    /// The record's placement decides the rule: a transport record (a named
    /// host or a sandbox) classifies from `in_flight` / the last row, a
    /// local record from the terminal's `Status` reply — with the same
    /// reply, the same last row and the same `in_flight`.
    #[test]
    fn classify_record_routes_transport_records_to_the_transport_rule() {
        let named_host = ShellRecord {
            id: ShellId::from_index(0),
            owner: Owner::Chat("r".into()),
            host: HostId::Named("zoidberg".into()),
            sandbox: None,
            profile: None,
            started_unix: 1000,
            dedicated: false,
            exited_unix: None,
            last_foreground: None,
            in_flight: Some(crate::shell::InFlight {
                cmd: "ssh zoidberg".into(),
                started_unix: 1000,
                handed_off: false,
            }),
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
        };
        let sandboxed = ShellRecord {
            host: HostId::Local,
            sandbox: Some("sbx1".into()),
            profile: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
            id: named_host.id.clone(),
            owner: named_host.owner.clone(),
            started_unix: named_host.started_unix,
            dedicated: named_host.dedicated,
            exited_unix: named_host.exited_unix,
            last_foreground: named_host.last_foreground.clone(),
        };
        let local = ShellRecord {
            host: HostId::Local,
            sandbox: None,
            profile: None,
            in_flight: None,
            last_programs: Vec::new(),
            sudo_ok_unix: None,
            last_launch: None,
            id: named_host.id.clone(),
            owner: named_host.owner.clone(),
            started_unix: named_host.started_unix,
            dedicated: named_host.dedicated,
            exited_unix: named_host.exited_unix,
            last_foreground: named_host.last_foreground.clone(),
        };

        let reply = status(ShellState::Running, Some(true), Some(false), Some("ssh"));
        let last_line = Some("claude> thinking");

        // Transport: the terminal's facts are ignored; `in_flight` names the
        // daemon's own command, `tui: false` even though the local terminal
        // reports raw mode.
        assert_eq!(
            classify_record(&named_host, Some(&reply), last_line,),
            Foreground::Program {
                cmd: "ssh zoidberg".into(),
                tui: false
            },
            "a named-host record with in_flight classifies by in_flight"
        );
        assert_eq!(
            classify_record(&sandboxed, Some(&reply), Some("matt@sbx:~$ ")),
            Foreground::Prompt,
            "a sandbox record at a remote prompt classifies Prompt"
        );
        // A transport record with no `Status` answer at all cannot say
        // anything: `Unknown`, never a guess.
        assert_eq!(
            classify_record(&named_host, None, last_line),
            Foreground::Unknown,
            "a missing Status reply is Unknown for a transport record"
        );

        // Local: the same reply classifies from the terminal — the record's
        // `in_flight` and the last row play no part in the rule.
        assert_eq!(
            classify_record(&local, Some(&reply), last_line),
            classify(Some(&reply)),
            "a local record classifies from the terminal, not its in_flight"
        );
        assert_eq!(
            classify_record(&local, Some(&reply), last_line),
            Foreground::Program {
                cmd: "ssh".into(),
                tui: true
            },
            "raw mode on the local terminal is tui: true"
        );
        assert_eq!(
            classify_record(&local, None, last_line),
            Foreground::Unknown,
            "a missing Status reply is Unknown for a local record too"
        );
    }
}
