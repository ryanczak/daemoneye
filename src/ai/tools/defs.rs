//! The `TOOLS` data table. Intentionally a single flat array literal with no
//! internal seam — kept whole rather than split (see phase-07). It is data, not
//! logic; size here is expected.

use super::schema::{Category, ParamDef, ParamTy, ToolDef};

/// Tools that send the user an approval prompt and wait for a decision before
/// they do anything. Derived by reading every executor arm, not by copying a
/// list: each of these reaches a `Response::*Prompt` send followed by a
/// blocking read.
///
/// **Single source of truth, used for two things.** `README.md` marks these
/// tools with a `⚠` (held in sync by `tests/doc_truth.rs`), and
/// `daemon::stream` exempts them from the per-turn, per-session and per-tool
/// budget caps when a person answers the prompt — the person is the gate
/// instead. A call the approval gate allows on its own (`allow`, a session
/// grant, `safe`, YOLO) counts against the per-turn and per-session caps, and
/// past a cap only a person's answer runs it (M51 phase 06b).
/// `LimitsConfig::validate` reads the same list to warn about
/// `per_tool` entries that can have no effect.
///
/// Until 2026-08-08 the budget exemption was a hand-maintained copy that had
/// drifted from the prompting set in **both** directions: `spawn_ghost_shell`
/// and `delete_schedule` were exempt from every cap while prompting for
/// nothing, and `create_agent` / `delete_agent` prompted the user and were
/// capped anyway. Reconciling them is what made one list possible.
///
/// **Adding a tool here changes runtime behaviour**, not just documentation.
/// Add it only after confirming its executor arm really does send a
/// `Response::*Prompt` and block on the reply.
pub static APPROVAL_GATED_TOOLS: &[&str] = &[
    "apply_sandbox_fit",
    "cancel_schedule",
    "create_agent",
    "delete_agent",
    "delete_kit",
    "delete_runbook",
    "delete_schedule",
    "delete_script",
    "edit_file",
    "factory_setup",
    "factory_start",
    "install_skill",
    "remove_skill",
    "publish_port",
    "run_sandbox",
    "run_terminal_command",
    "stop_sandbox",
    "remove_sandbox",
    "save_template",
    "unpublish_port",
    "schedule_command",
    "send_input",
    "set_config",
    "set_config_secret",
    "restart_daemon",
    "spawn_ghost_shell",
    "trial_sandbox",
    "unset_config",
    "update_schedule",
    "update_skill",
    "write_kit",
    "write_runbook",
    "write_script",
    "write_skill",
    "write_role",
    "delete_role",
];

pub static TOOLS: &[ToolDef] = &[
    ToolDef {
        name: "run_terminal_command",
        description: "Execute a bash command in one of two modes:\n\
             - wait=true (default): runs in this session's open shell and waits for the \
             command to finish, returning its captured output, exit status and shell id. \
             In a chat, a command still running at the hand-off point (15 s, or \
             timeout_secs when given) is handed off instead of interrupted: the call \
             returns 'still running in sN' with a run id, the command keeps running, and \
             its result arrives later as a [Background Task Completed] message. Do not \
             poll it or run it again. A program that switches to the full screen is \
             handed off at once, with its screen. \
             The directory, variables and sudo authorization carry over to the next \
             command; set -e, -u, -x and pipefail are switched off again. Only a \
             command that could end the shell (exit, exec, set -e, set -u) runs in a subshell \
             and keeps no cd or variables, and its result says so. Use for system diagnostics (ls, ps, df, curl, systemctl, etc.) \
             and commands that need shell features (pipes, loops, process control). For \
             reading files, prefer read_file instead. Supports sudo: the user will be \
             prompted for their password in the chat interface.\n\
             - wait=false: starts the command in a dedicated shell and returns its shell \
             id immediately, without waiting for the command to finish. Use for \
             long-running commands you want to keep going while you do something else. \
             Follow up with watch_shell to wait for a specific line of output or read_shell \
             to read what it has recorded so far. The command keeps running in that shell \
             after this call returns. A sudo command must come first in it: the user is \
             asked for the password only right after the start. For file edits prefer edit_file; for file reads \
             prefer read_file.",
        params: &[
            ParamDef {
                name: "command",
                ty: ParamTy::Str,
                required: true,
                description: "The bash command to execute.",
            },
            ParamDef {
                name: "wait",
                ty: ParamTy::Bool,
                required: false,
                description: "Whether to wait for the command to finish. Default true: the \
                              call blocks until the command completes and returns the full \
                              output. wait: false returns immediately with the shell id the \
                              command runs in — the output keeps accumulating there; follow \
                              it up with watch_shell (wait for a line) or read_shell (read \
                              what it has recorded so far).",
            },
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: false,
                description: "Optional shell id (\"s3\") from list_shells to run the command \
                              in. Leave it out unless you need one particular shell: the \
                              command then runs in this session's open shell, with the \
                              directory, variables and sudo authorization it already has. \
                              For a separate shell, open one with open_shell and pass its \
                              id. A shell owned by another session \
                              or a ghost job is refused, and a non-wait run's dedicated \
                              shell is not a target.",
            },
            ParamDef {
                name: "host",
                ty: ParamTy::Str,
                required: false,
                description: "Optional configured host (a [hosts.<name>] key, e.g. \"web01\") \
                              to run the command on. Omitted: the chat sandbox when it is on, \
                              else the daemon host. \"localhost\" or \"local\": the daemon \
                              host itself, outside any sandbox — with the chat sandbox on it \
                              is asked every time, so use it only for a command that needs \
                              the daemon host. With host and no shell the command reuses this session's \
                              lowest-numbered open shell on that host, or opens one there; \
                              a shell id naming a shell on a **different** host is refused \
                              (the refusal names both hosts) rather than relocated — a \
                              command runs only where you asked.",
            },
            ParamDef {
                name: "timeout_secs",
                ty: ParamTy::Int,
                required: false,
                description: "Optional maximum seconds to wait for the command. Default 45, \
                              capped at 3600; 0 means the default. In a chat the wait \
                              ends at the hand-off point ([shells] handoff_secs, 15 s) \
                              unless this is set, and then the command is handed off \
                              after this long instead of being interrupted. Without a \
                              chat (a ghost run, daemoneye ask) a command still running \
                              at the limit is interrupted with Ctrl-C.",
            },
            ParamDef {
                name: "interactive",
                ty: ParamTy::Bool,
                required: false,
                description: "For a program that does not exit (a TUI such as vim, top or \
                              claude, or a REPL): the command is typed into the shell, the \
                              call waits only for the screen to settle (up to 5 s) and \
                              returns the screen; nothing waits for the program to finish. \
                              Drive it with send_input and read it with read_shell_screen. \
                              ssh and mosh are launched this way automatically.",
            },
        ],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "schedule_command",
        description: "Schedule a task to run once at a specific UTC time or repeatedly on an \
                      interval. Two modes: (1) Script mode — set command to a script name and \
                      is_script=true to run a pre-vetted script from ~/.daemoneye/scripts/; \
                      optionally pair with runbook for watchdog AI analysis of output. \
                      (2) Ghost mode — set ghost_runbook to a runbook name to spawn an \
                      autonomous Ghost Shell session instead of running a command; the runbook \
                      governs what the ghost may do. ghost_runbook is mutually exclusive with \
                      command/is_script.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "Human-readable name for this scheduled job.",
            },
            ParamDef {
                name: "command",
                ty: ParamTy::Str,
                required: false,
                description: "Script name (when is_script=true) to execute. Omit when using ghost_runbook.",
            },
            ParamDef {
                name: "is_script",
                ty: ParamTy::Bool,
                required: false,
                description: "If true, 'command' is a script name in ~/.daemoneye/scripts/ to execute.",
            },
            ParamDef {
                name: "run_at",
                ty: ParamTy::Str,
                required: false,
                description: "ISO 8601 UTC datetime for a one-shot job, e.g. '2026-03-01T15:00:00Z'. Omit if using interval.",
            },
            ParamDef {
                name: "interval",
                ty: ParamTy::Str,
                required: false,
                description: "ISO 8601 duration for repeating jobs, e.g. PT30S (30 sec), PT1M (1 min), PT5M (5 min), PT1H (1 hour), P1D (1 day). Must be ISO 8601 — never a bare number or plain English string. Omit if using run_at.",
            },
            ParamDef {
                name: "runbook",
                ty: ParamTy::Str,
                required: false,
                description: "Watchdog runbook: name of a runbook for AI analysis of script \
                              output after the script finishes (script mode only). NOT for ghost \
                              jobs — use ghost_runbook for that.",
            },
            ParamDef {
                name: "ghost_runbook",
                ty: ParamTy::Str,
                required: false,
                description: "Ghost mode: name of a runbook that governs an autonomous Ghost \
                              Shell session. When set, the job spawns a Ghost Shell instead of \
                              running a command — do NOT also set command/is_script/runbook. \
                              The runbook frontmatter controls ghost policy (approved scripts, \
                              sudo, SSH target, turn budget). Mutually exclusive with \
                              command/is_script.",
            },
            ParamDef {
                name: "cron",
                ty: ParamTy::Str,
                required: false,
                description: "5-field cron expression for recurring jobs (e.g. '*/5 * * * *' for \
                              every 5 minutes, '0 9 * * 1-5' for weekdays at 09:00 UTC). \
                              Mutually exclusive with interval and run_at.",
            },
            ParamDef {
                name: "tz",
                ty: ParamTy::Str,
                required: false,
                description: "IANA time zone for the cron schedule (e.g. 'America/Los_Angeles'). \
                              Only valid alongside cron; the schedule is evaluated in that zone \
                              and fired in UTC. Omit to evaluate the cron in UTC.",
            },
            ParamDef {
                name: "sandbox",
                ty: ParamTy::Str,
                required: false,
                description: "Where a script job runs when the sandbox is enabled: \"inherit\" \
                              (default — the sandbox under [sandbox] script_profile, or the \
                              default sandbox with no network when that is unset), \"host\" \
                              (unsandboxed on the daemon host), or a configured \
                              [sandbox.profile.*] name. Ignored for ghost jobs and when the \
                              sandbox is disabled. Omit for inherit.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "list_schedules",
        description: "Return the current list of scheduled jobs with their status, schedule, and next run time.",
        params: &[],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "cancel_schedule",
        description: "Cancel a scheduled job by its UUID. The job will no longer fire but \
                      remains visible in list_schedules with status 'cancelled'.",
        params: &[ParamDef {
            name: "id",
            ty: ParamTy::Str,
            required: true,
            description: "UUID of the scheduled job to cancel.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "update_schedule",
        description: "Change where an existing scheduled script job runs when the sandbox is \
                      enabled: \"inherit\" (the daemon-wide decision), \"host\", or a configured \
                      [sandbox.profile.*] name. Changes the job's sandbox and nothing else — its \
                      schedule, action and history are kept. The user is always asked; refused \
                      to ghosts, for an unknown job id, a non-script job, an unknown profile, or \
                      a value equal to the job's current one.",
        params: &[
            ParamDef {
                name: "job_id",
                ty: ParamTy::Str,
                required: true,
                description: "UUID of the scheduled job to update.",
            },
            ParamDef {
                name: "sandbox",
                ty: ParamTy::Str,
                required: true,
                description: "Where the script runs when the sandbox is enabled: \"inherit\", \
                              \"host\", or a configured [sandbox.profile.*] profile name.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "delete_schedule",
        description: "Permanently delete a scheduled job by its UUID, removing it from \
                      the schedule store entirely. Unlike cancel_schedule, the job will \
                      no longer appear in list_schedules.",
        params: &[ParamDef {
            name: "id",
            ty: ParamTy::Str,
            required: true,
            description: "UUID of the scheduled job to delete.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "write_script",
        description: "Create or update a reusable script in ~/.daemoneye/scripts/. The user will \
                      be shown the full content and must approve before it is written. Scripts are \
                      saved with chmod 700. Always include a comment header block immediately after \
                      the shebang line so the script is discoverable by tags and search: \
                      `# --- daemoneye ---` / `# tags: [tag1, tag2]` / \
                      `# summary: one-line description` / `# relates_to: [runbook-name]` / \
                      `# --- /daemoneye ---`. Use `//` as the prefix for JS/TS/Rust/Go scripts. \
                      The same field names are used by memory frontmatter — one mental model for \
                      all artifact types. Extra fields (e.g. `run_with_sudo: true`) are also \
                      supported and captured in the header.",
        params: &[
            ParamDef {
                name: "script_name",
                ty: ParamTy::Str,
                required: true,
                description: "Filename for the script (e.g. 'check-disk.sh').",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: true,
                description: "Full content of the script, including the shebang line and \
                              the daemoneye comment header block.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "list_scripts",
        deferred_group: Some("scripts"),
        category: Category::Read,
        description: "Return the list of scripts in ~/.daemoneye/scripts/ with their sizes.",
        params: &[],
    },
    ToolDef {
        name: "read_script",
        deferred_group: Some("scripts"),
        category: Category::Read,
        description: "Read the content of a script from ~/.daemoneye/scripts/.",
        params: &[ParamDef {
            name: "script_name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the script to read.",
        }],
    },
    ToolDef {
        name: "delete_script",
        description: "Permanently delete a script from ~/.daemoneye/scripts/. The user must \
                      approve before the file is removed.",
        params: &[ParamDef {
            name: "script_name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the script to delete.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "read_file",
        description: "Preferred over cat/head/tail/grep for reading files. \
                      Read a file with line-range pagination and optional grep filtering. \
                      Sensitive data is masked. \
                      Without host: reads directly from the DAEMON HOST filesystem. \
                      With host: reads on that host through a shell there — use this \
                      when the file is on a remote SSH host.",
        params: &[
            ParamDef {
                name: "path",
                ty: ParamTy::Str,
                required: true,
                description: "Absolute path to the file to read.",
            },
            ParamDef {
                name: "offset",
                ty: ParamTy::Int,
                required: false,
                description: "Line number to start reading from (1-based). Omit to read from the beginning.",
            },
            ParamDef {
                name: "limit",
                ty: ParamTy::Int,
                required: false,
                description: "Maximum number of lines to return. Defaults to 200, capped at 500.",
            },
            ParamDef {
                name: "pattern",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex pattern. When set, only lines matching the \
                                     pattern are returned (like grep). Applied after offset/limit.",
            },
            ParamDef {
                name: "host",
                ty: ParamTy::Str,
                required: false,
                description: "Optional configured host (a [hosts.<name>] key, e.g. \"web01\") \
                              to read the file on. Omitted or \"local\": the daemon host. \
                              When set, the read runs in this session's lowest-numbered open \
                              shell on that host (or opens one there) and no approval is \
                              needed — a read changes nothing.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "edit_file",
        description: "Preferred over sed/awk/echo/tee for file modifications. \
                      Perform a file operation on the daemon-host filesystem (or on a \
                      configured remote host via host). Requires user approval before any \
                      change is committed. \
                      The approval prompt shows a colored unified diff. \
                      operation=\"edit\" (default): atomically replace old_string with new_string — \
                        old_string must appear exactly once. \
                      operation=\"create\": write a new file with the given content — \
                        fails if the file already exists. \
                      operation=\"delete\": permanently remove a file — \
                        shows the full file content as a deletion diff before prompting. \
                      operation=\"copy\": copy path to dest_path — \
                        fails if dest_path already exists.",
        params: &[
            ParamDef {
                name: "path",
                ty: ParamTy::Str,
                required: true,
                description: "Absolute path to the target file.",
            },
            ParamDef {
                name: "operation",
                ty: ParamTy::Str,
                required: false,
                description: "One of: \"edit\" (default), \"create\", \"delete\", \"copy\". \
                              Determines which other parameters are required.",
            },
            ParamDef {
                name: "old_string",
                ty: ParamTy::Str,
                required: false,
                description: "Required for operation=\"edit\". \
                              Exact text to find — must appear exactly once. \
                              Include enough surrounding context to be unique.",
            },
            ParamDef {
                name: "new_string",
                ty: ParamTy::Str,
                required: false,
                description: "Required for operation=\"edit\". \
                              Replacement text. Use empty string to delete old_string.",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: false,
                description: "Required for operation=\"create\". \
                              Full content to write to the new file.",
            },
            ParamDef {
                name: "dest_path",
                ty: ParamTy::Str,
                required: false,
                description: "Required for operation=\"copy\". \
                              Absolute destination path. Fails if the destination already exists.",
            },
            ParamDef {
                name: "host",
                ty: ParamTy::Str,
                required: false,
                description: "Optional configured host (a [hosts.<name>] key, e.g. \"web01\") \
                              to write the file on. Omitted or \"local\": the daemon host. \
                              When set, the operation runs in this session's lowest-numbered \
                              open shell on that host (or opens one there) after the same \
                              approval prompt — a write is gated on a remote exactly as it \
                              is locally.",
            },
            ParamDef {
                name: "sudo",
                ty: ParamTy::Bool,
                required: false,
                description: "Optional. true runs an operation=\"edit\" as root on the \
                              configured host named by host, answering the password prompt \
                              through the user. Only for operation=\"edit\" with a host; \
                              always asks for approval, never approved for the session.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "write_runbook",
        description: "Create or update a runbook in ~/.daemoneye/runbooks/. Must include \
                      '# Runbook:' heading and '## Alert Criteria' section. Optionally starts \
                      with YAML frontmatter (---) containing 'tags: [...]' and 'memories: [...]'. \
                      User approval required.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "Filename key for the runbook (no extension, e.g. 'disk-check').",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: true,
                description: "Full markdown content of the runbook, including optional YAML frontmatter.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "delete_runbook",
        description: "Delete a runbook from ~/.daemoneye/runbooks/. User approval required. \
                      Will warn if active scheduled jobs reference this runbook.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the runbook to delete (no extension).",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "read_runbook",
        deferred_group: Some("runbooks"),
        category: Category::Read,
        description: "Read the full content of a named runbook from ~/.daemoneye/runbooks/.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the runbook to read (no extension).",
        }],
    },
    ToolDef {
        name: "list_runbooks",
        deferred_group: Some("runbooks"),
        category: Category::Read,
        description: "List all runbooks in ~/.daemoneye/runbooks/ with their tags.",
        params: &[],
    },
    ToolDef {
        name: "read_kit",
        deferred_group: Some("kits"),
        category: Category::Read,
        description: "Read one sbx kit's kit.yaml (kit-spec v3) from ~/.daemoneye/kits/. \
                      A kit is a directory there whose name is the kit name; a sandbox \
                      profile names one with its `kit` or `mixins` setting. `daemoneye` \
                      is the daemon's own mixin.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the kit directory to read, as list_kits prints it.",
        }],
    },
    ToolDef {
        name: "list_kits",
        deferred_group: Some("kits"),
        category: Category::Read,
        description: "List the sbx kits installed in ~/.daemoneye/kits/. Each kit is a \
                      kit-spec v3 directory a sandbox profile can name with `kit` / \
                      `mixins`; `daemoneye` is the daemon's own mixin.",
        params: &[],
    },
    ToolDef {
        name: "write_kit",
        description: "Create or replace an sbx kit's kit.yaml (kit-spec v3) in \
                      ~/.daemoneye/kits/<name>/. sbx validates the content first: an invalid \
                      kit is refused without asking the user, and so is one sbx cannot check \
                      (its daemon must be running). A valid kit is shown to the user as a diff \
                      and approved one write at a time, never for the session. A kit runs its \
                      install hooks in every sandbox whose profile names it with `kit` or \
                      `mixins`. `daemoneye` is the daemon's own mixin and cannot be written.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "Kit name: 1-63 characters from [a-z0-9_-], starting with a \
                              letter or digit. It is the kit directory's name.",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: true,
                description: "The full kit.yaml, starting `# syntax=docker/sandbox-kit:3` \
                              with `schemaVersion: \"3\"`.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "delete_kit",
        description: "Delete an sbx kit directory from ~/.daemoneye/kits/. Approved one \
                      delete at a time, never for the session. `daemoneye` is the daemon's \
                      own mixin and cannot be deleted.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the kit to delete, as list_kits prints it.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "list_roles",
        deferred_group: Some("roles"),
        category: Category::Read,
        description: "List every role prompt: the built-ins (`daemoneye`, `sre`) and the \
                      files under ~/.daemoneye/etc/prompts/. Each line names the role, \
                      whether it is built-in or custom, whether a built-in's file is the \
                      shipped text or modified, which one the config uses, and the file's \
                      path. Read a role's text with read_file on that path.",
        params: &[],
    },
    ToolDef {
        name: "write_role",
        deferred_group: Some("roles"),
        category: Category::Write,
        description: "Create or replace a role prompt at \
                      ~/.daemoneye/etc/prompts/<name>.md. A role is text only — the system \
                      prompt's identity and priorities on top of the built-in base; it does \
                      not name tools or a model. Shown to the user as a diff and approved \
                      one write at a time, never for the session. Writing a built-in's file \
                      leaves it a modified copy the seed sync keeps.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "Role name: lowercase letters, digits, `-` and `_`, starting \
                              with a letter or digit, at most 64 characters. It is the \
                              file's stem.",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: true,
                description: "The role's full text (markdown), at most 16 KiB, not empty.",
            },
        ],
    },
    ToolDef {
        name: "delete_role",
        deferred_group: Some("roles"),
        category: Category::Write,
        description: "Delete a custom role's file from ~/.daemoneye/etc/prompts/, or reset \
                      a built-in role (`daemoneye`, `sre`) whose file was modified back to \
                      its shipped text — a built-in is never removed. Approved one delete \
                      at a time, never for the session. The configured [ai] role cannot be \
                      deleted.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the role to delete or reset, as list_roles prints it.",
        }],
    },
    ToolDef {
        name: "factory_status",
        deferred_group: Some("factory"),
        category: Category::Read,
        description: "Show the software factory's projects: each one's run, its milestone, phase, \
                      step, cost, and what it waits on. With `project`, that project's newest \
                      runs with the full question an open park asks and the phases so far. A \
                      parked run waits for a person, who answers with /factory answer <project> \
                      approve|reject|stop. You cannot answer it and must not try to: explain the \
                      question and let the user decide.",
        params: &[ParamDef {
            name: "project",
            ty: ParamTy::Str,
            required: false,
            description: "A project's name or a run's id. Omit it for every project.",
        }],
    },
    ToolDef {
        name: "factory_setup",
        deferred_group: Some("factory"),
        category: Category::Write,
        description: "Set up a factory project on the daemon host and commit what a run needs: \
                      .daemoneye/factory.toml with the toolchain's gates, and the workflow docs \
                      it lacks. With `new: true` it makes a new git repository in a directory \
                      that is not there or is empty; without it, it adds an existing repository \
                      and overwrites nothing. The user is asked every time and sees the whole \
                      plan.",
        params: &[
            ParamDef {
                name: "directory",
                ty: ParamTy::Str,
                required: true,
                description: "The project's directory on the daemon host, absolute or from ~/.",
            },
            ParamDef {
                name: "new",
                ty: ParamTy::Bool,
                required: false,
                description: "true makes a new repository there. Default false.",
            },
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: false,
                description: "The project's name. Default: the directory's.",
            },
            ParamDef {
                name: "preset",
                ty: ParamTy::Str,
                required: false,
                description: "The toolchain: rust, go, python or typescript. Default: rust for a \
                              new project, what is found for an existing one.",
            },
        ],
    },
    ToolDef {
        name: "factory_start",
        deferred_group: Some("factory"),
        category: Category::Run,
        description: "Start a factory run in a project: an architect, an executor and a reviewer \
                      agent work through a milestone on a branch of their own and stop for a \
                      person at each boundary. Give either `goal`, from which the architect plans \
                      a milestone that the user approves first, or `milestone`, one that is \
                      committed already. It spends money on model calls, so the user is asked \
                      every time. It returns once the run has started, and the chat is told when \
                      the run stops for the user, so do not poll.",
        params: &[
            ParamDef {
                name: "project",
                ty: ParamTy::Str,
                required: true,
                description: "The project's name, as factory_status shows it, or the absolute \
                              path of a repository.",
            },
            ParamDef {
                name: "goal",
                ty: ParamTy::Str,
                required: false,
                description: "What the user wants, in their words with the detail they gave. At \
                              most 4000 characters.",
            },
            ParamDef {
                name: "milestone",
                ty: ParamTy::Str,
                required: false,
                description: "A milestone in the repository, such as M2 or its path.",
            },
        ],
    },
    ToolDef {
        name: "run_log_tail",
        deferred_group: Some("runs"),
        category: Category::Read,
        description: "Read the last N records of a run's turn log (var/log/runs/<run_id>.jsonl), \
                      oldest first. Records are run_started / turn_started / note / run_finished \
                      events with timestamps. limit defaults to 50 and is capped at 200; the \
                      header of the result always says how many records exist and whether the \
                      request was capped. Use run_log_search to find specific text instead of \
                      paging through the whole log.",
        params: &[
            ParamDef {
                name: "run_id",
                ty: ParamTy::Str,
                required: true,
                description: "The 16-hex id of the run whose turn log to read.",
            },
            ParamDef {
                name: "limit",
                ty: ParamTy::Int,
                required: false,
                description: "How many of the most recent records to show. Default 50, \
                              maximum 200 (larger values are clamped and the result says so).",
            },
        ],
    },
    ToolDef {
        name: "run_log_search",
        deferred_group: Some("runs"),
        category: Category::Search,
        description: "Search one run's turn log for records whose text contains the query, \
                      case-insensitively. Returns matching events (notes, turn boundaries, \
                      finish states) oldest first. limit defaults to 50 and is capped at 200. \
                      Use this to find when something happened inside a long run without paging.",
        params: &[
            ParamDef {
                name: "run_id",
                ty: ParamTy::Str,
                required: true,
                description: "The 16-hex id of the run whose turn log to search.",
            },
            ParamDef {
                name: "query",
                ty: ParamTy::Str,
                required: true,
                description: "Substring to look for, case-insensitively.",
            },
            ParamDef {
                name: "limit",
                ty: ParamTy::Int,
                required: false,
                description: "Maximum number of matching records to show. Default 50, \
                              maximum 200 (larger values are clamped and the result says so).",
            },
        ],
    },
    ToolDef {
        name: "get_turn",
        deferred_group: Some("runs"),
        category: Category::Read,
        description: "Read every record one turn logged, in order — the uncapped form of \
                      run_log_tail for a caller that has already narrowed to a single turn. \
                      Returns the turn_started line, each note after it, and the next \
                      turn_started (exclusive). Errors as a result line when the run has no \
                      such turn; never an exception.",
        params: &[
            ParamDef {
                name: "run_id",
                ty: ParamTy::Str,
                required: true,
                description: "The 16-hex id of the run whose turn log to read.",
            },
            ParamDef {
                name: "turn",
                ty: ParamTy::Int,
                required: true,
                description: "Which turn to read (the turn numbers the run's own \
                              turn_started events carry).",
            },
        ],
    },
    ToolDef {
        name: "add_memory",
        description: "Store a persistent memory entry in ~/.daemoneye/memory/<category>/<key>.md. \
                      category: 'session' (loaded at every session start — keep brief), \
                      'knowledge' (loaded on-demand via runbook references or read_memory), \
                      'incident' (historical, searchable only).",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "Unique key for this memory entry (no path separators).",
            },
            ParamDef {
                name: "value",
                ty: ParamTy::Str,
                required: true,
                description: "Markdown content to store.",
            },
            ParamDef {
                name: "category",
                ty: ParamTy::Str,
                required: true,
                description: "'session', 'knowledge', or 'incident'.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "update_memory",
        description: "Update specific fields of an existing memory entry without rewriting the \
                      entire file. Only provided fields are changed; omitted fields are preserved. \
                      Creates the entry if it does not exist. Automatically sets the `updated` \
                      timestamp. Prefer this over read+delete+add_memory cycles for partial updates.",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "Key of the memory entry to update.",
            },
            ParamDef {
                name: "category",
                ty: ParamTy::Str,
                required: true,
                description: "'session', 'knowledge', or 'incident'.",
            },
            ParamDef {
                name: "body",
                ty: ParamTy::Str,
                required: false,
                description: "New body content. Replaces existing body unless append=true.",
            },
            ParamDef {
                name: "append",
                ty: ParamTy::Bool,
                required: false,
                description: "If true, append body to existing content instead of replacing. Default false.",
            },
            ParamDef {
                name: "tags",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of tags, e.g. [\"postgres\",\"database\"]. Replaces existing tags.",
            },
            ParamDef {
                name: "summary",
                ty: ParamTy::Str,
                required: false,
                description: "One-line description of this memory entry.",
            },
            ParamDef {
                name: "relates_to",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of related memory keys, runbook names, or script names.",
            },
            ParamDef {
                name: "expires",
                ty: ParamTy::Str,
                required: false,
                description: "ISO date when this memory expires, e.g. '2026-04-15'. For time-bounded facts.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "delete_memory",
        deferred_group: Some("memory"),
        category: Category::Write,
        description: "Remove a memory entry from ~/.daemoneye/memory/<category>/<key>.md.",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "Key of the memory entry to delete.",
            },
            ParamDef {
                name: "category",
                ty: ParamTy::Str,
                required: true,
                description: "'session', 'knowledge', or 'incident'.",
            },
        ],
    },
    ToolDef {
        name: "read_memory",
        description: "Read a specific memory entry by key and category.",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "Key of the memory entry to read.",
            },
            ParamDef {
                name: "category",
                ty: ParamTy::Str,
                required: true,
                description: "'session', 'knowledge', or 'incident'.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "list_memories",
        description: "List all memory keys, optionally filtered by category.",
        params: &[ParamDef {
            name: "category",
            ty: ParamTy::Str,
            required: false,
            description: "Optional: 'session', 'knowledge', or 'incident'. Omit to list all.",
        }],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "search_repository",
        description: "Search across runbooks, scripts, skills, memory, the event log, archived \
                      turns, or epoch narratives for a keyword. Matching uses stemming (e.g. \
                      'restarting' finds 'restart') and results are relevance-ranked. \
                      kind: 'runbooks' | 'scripts' | 'skills' | 'memory' | 'events' | 'turns' | 'epochs' | 'all'. \
                      Note: 'turns' and 'epochs' are opt-in and are NOT included in 'all'.",
        params: &[
            ParamDef {
                name: "query",
                ty: ParamTy::Str,
                required: true,
                description: "Search term (case-insensitive).",
            },
            ParamDef {
                name: "kind",
                ty: ParamTy::Str,
                required: true,
                description: "'runbooks', 'scripts', 'skills', 'memory', 'events', 'turns', 'epochs', \
                              or 'all'. 'turns' and 'epochs' are opt-in and not included in 'all'.",
            },
        ],
        deferred_group: None,
        category: Category::Search,
    },
    ToolDef {
        name: "recall_context",
        description: "Retrieve archived conversation turns from the current session that were \
                      compacted out of the live context. Search by substring query, by turn \
                      range (epoch summaries in [Session Context] give turn ranges), or both. \
                      Use when you need details an epoch summary or an \"[elided: …]\" \
                      placeholder refers to.",
        params: &[
            ParamDef {
                name: "query",
                ty: ParamTy::Str,
                required: false,
                description: "Optional: substring to search for (case-insensitive).",
            },
            ParamDef {
                name: "turn_start",
                ty: ParamTy::Int,
                required: false,
                description: "Optional: starting turn number (inclusive).",
            },
            ParamDef {
                name: "turn_end",
                ty: ParamTy::Int,
                required: false,
                description: "Optional: ending turn number (inclusive).",
            },
            ParamDef {
                name: "scope",
                ty: ParamTy::Str,
                required: false,
                description: "Optional: \"current\" (default) or \"all\" to search every session.",
            },
        ],
        deferred_group: None,
        category: Category::Search,
    },
    ToolDef {
        name: "get_shell_context",
        description: "Report the open PTY shells and which one commands land in \
                      by default. Call this when you need to know which shells \
                      exist or where output will land. The snapshot is NOT \
                      automatically included in every message — call this tool \
                      to get it on demand.",
        params: &[],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "list_shells",
        description: "List the PTY shells the daemon is running on the daemon host, with \
                      each shell's id (like \"s3\"), owner, age, and flags (`sudo` / \
                      `dedicated` / `exited`) plus what held the shell when last observed \
                      (`running <cmd>`, `running <cmd> (TUI)`, `paused <cmd>`; exited shells \
                      are omitted). An observability tool: use it to see which shells exist \
                      and what state they are in.",
        params: &[ParamDef {
            name: "scope",
            ty: ParamTy::Str,
            required: false,
            description: "Optional: \"mine\" (default — only the shells this session owns) \
                          or \"all\" (every shell the daemon is running). Any other value \
                          is rejected.",
        }],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "inspect_sandbox",
        description: "Report what a sandbox shell's live sandbox looks like from sbx's side: \
                      state, uptime, agent, size, kits, working directory, sessions and the \
                      ports published out of it. `shell` is a sandbox shell id (\"s3\") this \
                      session owns — one opened with open_shell's `sandbox` argument. \
                      Read-only; run it before publishing a port to see what is already \
                      bound.",
        params: &[ParamDef {
            name: "shell",
            ty: ParamTy::Str,
            required: true,
            description: "Sandbox shell id to inspect (e.g. \"s3\"). Get ids from \
                          list_shells; a shell that is not a sandbox shell is refused.",
        }],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "list_sandboxes",
        description: "List the sandboxes this daemon created, with each one's kind (ghost, \
                      chat, shell, run, fit, cloud), sbx's status word, and the live shells \
                      running in it. Sandboxes made outside DaemonEye never appear. \
                      Read-only; use it to answer \"which sandboxes are running?\".",
        params: &[],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "stop_sandbox",
        description: "Stop one of the sandboxes this daemon created (see list_sandboxes). \
                      Every live shell in it ends; the sandbox and its tracking stay — sbx \
                      starts it again on its next exec. The user is asked every time — \
                      never covered by a session grant. Refused to Ghost Shells.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Sandbox name to stop, as listed by list_sandboxes.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "remove_sandbox",
        description: "Remove one of the sandboxes this daemon created (see list_sandboxes) \
                      and delete its files for good. Every live shell in it ends. A removed \
                      sandbox cannot be started again. The user is asked every time — never \
                      covered by a session grant. Refused to Ghost Shells.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Sandbox name to remove, as listed by list_sandboxes.",
        }],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "publish_port",
        description: "Publish a port out of a sandbox shell's live sandbox so the user can \
                      reach it from this machine (127.0.0.1 only). `spec` is \
                      [[127.0.0.1:]HOST_PORT:]SANDBOX_PORT[/PROTOCOL] in sbx's syntax; with \
                      no host port sbx allocates one. The user is asked every time — never \
                      covered by a session grant. Run inspect_sandbox first to see what is \
                      already bound. Refused to Ghost Shells and to a shell that is not a \
                      sandbox shell this session owns.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Sandbox shell id to publish from (e.g. \"s3\"). Get ids from \
                              list_shells; a shell that is not a sandbox shell is refused.",
            },
            ParamDef {
                name: "spec",
                ty: ParamTy::Str,
                required: true,
                description: "The port spec, e.g. \"8080\" or \"127.0.0.1:18081:9090/tcp\". \
                              Only loopback is published.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "unpublish_port",
        description: "Take a published port away again from a sandbox shell's live sandbox. \
                      `spec` names the port as it was published. The user is asked every \
                      time — never covered by a session grant. Refused to Ghost Shells and \
                      to a shell that is not a sandbox shell this session owns.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Sandbox shell id to unpublish from (e.g. \"s3\"). Get ids from \
                              list_shells; a shell that is not a sandbox shell is refused.",
            },
            ParamDef {
                name: "spec",
                ty: ParamTy::Str,
                required: true,
                description: "The port spec to remove, e.g. \"8080\" or \"18081:9090\".",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "save_template",
        description: "Save a sandbox shell's live sandbox as an sbx template so a profile can \
                      build from it with `template = \"<tag>\"`. The sandbox is stopped first \
                      — every shell running in it ends — then `sbx template save` snapshots \
                      its image and the result names the saved image and its size. `tag` is \
                      an image tag, such as my-env:v1. The user is asked every time — never \
                      covered by a session grant. Refused to Ghost Shells and to a shell that \
                      is not a sandbox shell this session owns.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Sandbox shell id to save from (e.g. \"s3\"). Get ids from \
                              list_shells; a shell that is not a sandbox shell is refused.",
            },
            ParamDef {
                name: "tag",
                ty: ParamTy::Str,
                required: true,
                description: "The template tag to save under, e.g. \"my-env:v1\". Saving the \
                              same tag again overwrites it.",
            },
        ],
        deferred_group: None,
        category: Category::Write,
    },
    ToolDef {
        name: "read_shell",
        description: "Read the recorded output of a PTY shell's past commands — its command \
                      log, not the live screen. Each command the shell ran is recorded with \
                      its exit code; `since_command` selects from one command's index \
                      onward, `filter` matches lines of the recorded output, `lines` clamps \
                      the result to its last N lines. Use it after or during a background \
                      command's run to see what it printed. This does not change or drive a \
                      shell; it reads what the shell already recorded.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Shell id to read (e.g. \"s3\"). Get ids from list_shells.",
            },
            ParamDef {
                name: "lines",
                ty: ParamTy::Int,
                required: false,
                description: "How many lines of the tail to return. Defaults to 200, \
                              capped at 2000. Omit to get the whole selection clamped.",
            },
            ParamDef {
                name: "since_command",
                ty: ParamTy::Int,
                required: false,
                description: "Only commands from this command index onward — 0 is the \
                              shell's first recorded command. Omit to read everything. \
                              An index beyond the highest recorded one is an error.",
            },
            ParamDef {
                name: "filter",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex; only matching lines of the recorded output \
                              are returned. A syntactically invalid regex is an error, \
                              not a literal match.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "read_shell_screen",
        description: "Read a PTY shell's live screen — what a person looking at that \
                      terminal would see right now, as of this call. The header names \
                      what holds the terminal (`shell prompt`, `running <cmd>`, \
                      `running <cmd> (TUI)`, `paused <cmd>`), the size, the cursor and \
                      whether a full-screen app is up. Use it to see an interactive \
                      program such as an editor, a pager or Claude Code, or to check \
                      what a shell is doing before typing into it with send_input. \
                      Inverse-video runs (a menu's selected row) appear as \
                      `[SEL: …]`. This is the viewport, and it is lossy: output that \
                      scrolled away or was redrawn is gone. For what a command \
                      printed, the record is read_shell / read_shell_log. \
                      wait_for / settle_ms make it wait before reading: block until \
                      the screen shows a pattern or goes quiet (e.g. Claude Code \
                      finished its turn), then return the screen as it now stands.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Shell id to read (e.g. \"s3\"). Get ids from list_shells.",
            },
            ParamDef {
                name: "lines",
                ty: ParamTy::Int,
                required: false,
                description: "Return only the last N visible rows. Omit for the whole \
                              screen.",
            },
            ParamDef {
                name: "scrollback",
                ty: ParamTy::Int,
                required: false,
                description: "Also return up to N rows that scrolled off the top, in a \
                              section above the screen (not counted by `lines`). An \
                              inline TUI's earlier output lives there.",
            },
            ParamDef {
                name: "pattern",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex; only matching rows are returned. A \
                              syntactically invalid regex is an error.",
            },
            ParamDef {
                name: "annotated",
                ty: ParamTy::Bool,
                required: false,
                description: "Also wrap red / yellow / green runs as [ERROR: …] / \
                              [WARN: …] / [OK: …]. Default false: a TUI's colours are \
                              rarely those meanings.",
            },
            ParamDef {
                name: "wait_for",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex; block until the rendered screen shows it, \
                              then return the screen. Matching happens on the screen's \
                              **text** as rendered, not the byte stream, so it works on \
                              TUI output where watch_shell's match does not. A \
                              syntactically invalid regex is an error. Bounded by \
                              `timeout_secs`; running out is a result, not an error.",
            },
            ParamDef {
                name: "settle_ms",
                ty: ParamTy::Int,
                required: false,
                description: "Block until the screen goes quiet: two reads this many \
                              milliseconds apart show the same text. The primitive for \
                              \"the app finished drawing\" — after typing into Claude \
                              Code, settle_ms: 1500 returns the finished answer. A \
                              screen that never settles (top -d 0.2, a clock, a \
                              spinner) is a \
                              result, not an error: use wait_for there. Bounds: 50–5000, \
                              bounded by timeout_secs. Plain top redraws every 3 s, so a \
                              settle under that can pass between its redraws and report \
                              a settled top that is still redrawing.",
            },
            ParamDef {
                name: "timeout_secs",
                ty: ParamTy::Int,
                required: false,
                description: "Maximum seconds to wait for wait_for / settle_ms. Default \
                              30, clamped to 1–300. With neither wait parameter set this \
                              is ignored and the call returns immediately.",
            },
            ParamDef {
                name: "background",
                ty: ParamTy::Bool,
                required: false,
                description: "Return at once and run the wait (wait_for / settle_ms) in a \
                              background task: when the wait ends, its result arrives later \
                              in this conversation as a `[Background Watch Completed]` \
                              message. Requires wait_for or settle_ms — with neither there \
                              is nothing to wait for, so the call is refused. The result \
                              is not this call's return value.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "find_in_shells",
        description: "Search the recorded output of the PTY shells the daemon is \
                      running for a regular expression, in one call — the way \
                      to answer \"which shell printed the error?\" without \
                      reading each shell's log. Each match reports the shell \
                      id, its 1-indexed line number in the recording, and the \
                      line itself with one line of context either side. Like \
                      read_shell, this searches the per-command recorded log, \
                      not any live screen. The most recent 2000 lines of each \
                      shell's recording are searched and the result is capped \
                      at 50 matches across all shells; the output says when \
                      the cap was hit. A shell whose recording cannot be read \
                      is skipped and named, not fatal.",
        params: &[
            ParamDef {
                name: "pattern",
                ty: ParamTy::Str,
                required: true,
                description: "Regular expression matched against every line of \
                              every in-scope shell's recorded output.",
            },
            ParamDef {
                name: "scope",
                ty: ParamTy::Str,
                required: false,
                description: "Optional: \"mine\" (default — only the shells this \
                              session owns) or \"all\" (every shell the daemon is \
                              running). Any other value is rejected.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "open_shell",
        description: "Start a new PTY shell and return its id. Opens it on the daemon \
                      host by default, or on a configured host when you name one \
                      with `host`. With `sandbox` it opens in a fresh sandbox built \
                      from a named profile instead, after asking the user. A \
                      created shell is ordinary: list_shells lists it, read_shell and \
                      find_in_shells read its recorded output, and close_shell ends it. \
                      **Note:** commands keep running in this session's \
                      lowest-numbered open shell unless you say otherwise — pass \
                      `shell: \"<id>\"` to run_terminal_command to target a specific \
                      shell.",
        params: &[
            ParamDef {
                name: "host",
                ty: ParamTy::Str,
                required: false,
                description: "Optional configured host name to open the shell on (a \
                              [hosts.<name>] key, e.g. \"web01\"). Omitted or \
                              \"localhost\" (any case): the daemon host, outside \
                              any sandbox — \"localhost\" is how you reach it when \
                              the chat sandbox is on. A host naming the daemon's \
                              own machine — its hostname, or a configured entry \
                              whose ssh destination is this machine — opens a \
                              plain shell on the daemon host, not over ssh. The \
                              shell is ordinary once \
                              open — run commands in it \
                              by passing its id as run_terminal_command's `shell`.",
            },
            ParamDef {
                name: "rows",
                ty: ParamTy::Int,
                required: false,
                description: "Optional terminal height the shell opens with. Default: \
                              the configured [shells] rows (40 unless set). Clamped \
                              to 10..=200.",
            },
            ParamDef {
                name: "cols",
                ty: ParamTy::Int,
                required: false,
                description: "Optional terminal width the shell opens with, e.g. 200 \
                              for a wide TUI. Default: the configured [shells] cols \
                              (120 unless set). Clamped to 40..=500.",
            },
            ParamDef {
                name: "sandbox",
                ty: ParamTy::Str,
                required: false,
                description: "Optional sandbox profile name (a [sandbox.profile.<name>] \
                              key, or \"default\") to open the shell in a fresh sandbox \
                              built from it. The user is asked first; the sandbox is \
                              removed when the shell closes — a profile with \
                              `keep = true` keeps the sandbox instead, stopped, for \
                              the next shell of that profile. Cannot be combined with \
                              `host`.",
            },
            ParamDef {
                name: "agent",
                ty: ParamTy::Str,
                required: false,
                description: "Optional sbx built-in agent (e.g. \"claude\", \"codex\") \
                              to run as the sandbox's workload. Requires `sandbox`.",
            },
        ],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "run_sandbox",
        description: "Run one command now in a fresh sandbox built from a named profile \
                      (a [sandbox.profile.<name>] key, or \"default\"), and return the \
                      run's report: the exit code, the hosts sbx blocked, missing \
                      commands and paths, and the command's output. The user is asked \
                      every time — this tool is never covered by a session grant, and \
                      a grant for the profile's shell does not cover it. Nothing \
                      persists: the sandbox is removed when the command ends. Use it \
                      when you need an isolated, disposable run; for an interactive \
                      shell in a sandbox use open_shell with `sandbox`. Refused to \
                      Ghost Shells.",
        params: &[
            ParamDef {
                name: "profile",
                ty: ParamTy::Str,
                required: true,
                description: "The sandbox profile name (a [sandbox.profile.<name>] key, \
                              or \"default\") the fresh sandbox is built from.",
            },
            ParamDef {
                name: "command",
                ty: ParamTy::Str,
                required: true,
                description: "The command to run once in the sandbox, e.g. \"cargo \
                              test\". Empty or whitespace-only is refused.",
            },
            ParamDef {
                name: "timeout_secs",
                ty: ParamTy::Int,
                required: false,
                description: "Optional maximum seconds for the run. Default 120, \
                              capped at 3600.",
            },
        ],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "close_shell",
        description: "End one of your PTY shells by id: hang it up (SIGHUP, which also \
                      ends a command running in it) and report whether its host actually \
                      went away. Uses the shell id from list_shells (e.g. \"s3\"). Refuses \
                      a shell this session does not own — another session's or a ghost \
                      job's shell is not yours to end. A host that has not gone away \
                      within a moment is reported as still finishing. Use close_shell to \
                      free a per-owner shell slot or end a shell you no longer need.",
        params: &[ParamDef {
            name: "shell",
            ty: ParamTy::Str,
            required: true,
            description: "Shell id to close (e.g. \"s3\"). Must be one this session owns; \
                          get ids from list_shells.",
        }],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "watch_shell",
        description: "Block on a PTY shell's arriving output and return what it shows. \
                      With `pattern`: wait until a line of the output written **after \
                      this call** matches the regex, then return that line with one \
                      line of context either side — the way to wait for \"build \
                      finished\" or \"listening on port \\d+\" from a command still \
                      running in a dedicated shell. Without `pattern`: wait until the \
                      command running in the shell finishes, the shell is reported \
                      idle with nothing running, or it pauses, exits or dies. This \
                      tool sees only new output — it never searches what the shell \
                      already recorded; use read_shell for history. The shell to \
                      watch is the dedicated one a wait=false run_terminal_command \
                      creates; list_shells shows which shells exist and which are \
                      dedicated.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Shell id to watch (e.g. \"s3\"). Get ids from list_shells.",
            },
            ParamDef {
                name: "timeout_secs",
                ty: ParamTy::Int,
                required: false,
                description: "Maximum seconds to wait. Default 300, capped at 3600.",
            },
            ParamDef {
                name: "pattern",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex matched against the shell's output written \
                              after the call. A syntactically invalid regex is an error, \
                              not a literal match.",
            },
            ParamDef {
                name: "background",
                ty: ParamTy::Bool,
                required: false,
                description: "Return at once and run the watch in a background task: when \
                              the watch ends (match, timeout, or the shell's state \
                              ending it), its result arrives later in this conversation \
                              as a `[Background Watch Completed]` message. The result \
                              is not this call's return value.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "send_input",
        description: "Write text, named keys, or both into a live PTY shell's input as \
                      if typed — the way to answer a program's stdin prompt or \
                      drive an interactive process the daemon is already running \
                      (e.g. typing a command at a shell you opened, or responding \
                      to a `(y/n)` question, or pressing Escape to cancel a \
                      menu). It does **not** run the text through a command \
                      wrapper: there is no exit code, it does not wait for the \
                      program to react, and it returns **no output** — read the \
                      effect afterwards with read_shell, read_shell_screen or \
                      watch_shell. A shell sitting at its prompt will run the \
                      text as a command, without that command's approval, capture \
                      or exit code. Requires user approval; a ghost shell may not \
                      use it unless its agent ToolPolicy explicitly allows it.",
        params: &[
            ParamDef {
                name: "shell",
                ty: ParamTy::Str,
                required: true,
                description: "Shell id to type into (e.g. \"s3\"). Get ids from list_shells.",
            },
            ParamDef {
                name: "text",
                ty: ParamTy::Str,
                required: false,
                description: "The characters to write, exactly as if typed. Default \
                              empty, when the call only presses keys.",
            },
            ParamDef {
                name: "keys",
                ty: ParamTy::Str,
                required: false,
                description: "Named keys to press after the text, in order — tmux's key \
                              vocabulary: Enter, Escape, Tab, BTab, Up, Down, Right, Left, \
                              Home, End, PageUp, PageDown, Delete, BSpace, Space, F1 through \
                              F12, or one printable character, with the C-, M- and S- \
                              prefixes in any order (e.g. \"C-c\", \"M-b\", \"S-Enter\"). \
                              Pass a JSON array such as [\"Down\", \"Enter\"]; a single key \
                              name such as \"Escape\" also works. A combination with no \
                              legacy byte goes out as CSI u; the result names those keys. \
                              Unknown names are an error and nothing is sent.",
            },
            ParamDef {
                name: "paste",
                ty: ParamTy::Bool,
                required: false,
                description: "Send the text as one bracketed paste (wrapped in the shell's \
                              bracket markers) instead of typed characters — how a \
                              multi-line prompt reaches a program that submits per line. \
                              Default: brackets when the text contains a newline and the \
                              shell has bracketed paste mode on. `paste: true` while that \
                              mode is off is an error, not a silent downgrade.",
            },
            ParamDef {
                name: "enter",
                ty: ParamTy::Bool,
                required: false,
                description: "Press Enter after the text and keys: sends a carriage \
                              return (the byte the Enter key sends), which a shell's line \
                              discipline turns into a newline. Defaults to true when \
                              `keys` is empty and to false when keys are pressed — \
                              `send_input(shell, keys: [\"Escape\"])` does not also press \
                              Enter.",
            },
        ],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "list_shell_logs",
        description: "List the PTY shell recordings on disk — live sessions and finished \
                      ones alike, newest first. Each row carries the recording's \
                      **log id** (like \"s3-1788470000\", the shell id plus the session's \
                      start timestamp), its age, its command count, and the first \
                      command as a hint of what the session was. Recordings without a \
                      readable command index are listed with \"commands: unknown\" — \
                      never 0. This is the way to ask \"which shell sessions ran \
                      recently?\" and to find the log id read_shell_log takes.",
        params: &[
            ParamDef {
                name: "since",
                ty: ParamTy::Int,
                required: false,
                description: "Optional unix timestamp: keep only recordings started at or \
                              after it.",
            },
            ParamDef {
                name: "limit",
                ty: ParamTy::Int,
                required: false,
                description: "Optional: how many recordings to show. Default 50, \
                              capped at 500 (the result says when a request was clamped).",
            },
        ],
        deferred_group: Some("history"),
        category: Category::Read,
    },
    ToolDef {
        name: "read_shell_log",
        description: "Read one PTY shell **recording** by its log id — the id \
                      `list_shell_logs` prints, like \"s3-1788470000\" (the shell id plus \
                      the session's start timestamp; a bare shell id is refused, because \
                      ids are reused across daemon restarts). Reads finished sessions as \
                      well as live ones: each recorded command's output, masked, with its \
                      exit code in the header when a single command is selected. \
                      `command_index` selects one command, `lines` clamps the tail, \
                      `filter` regex-selects lines. For a live shell by plain id, use \
                      read_shell instead.",
        params: &[
            ParamDef {
                name: "log",
                ty: ParamTy::Str,
                required: true,
                description: "The log id to read, exactly as list_shell_logs prints it \
                              (e.g. \"s3-1788470000\") — not the bare shell id.",
            },
            ParamDef {
                name: "command_index",
                ty: ParamTy::Int,
                required: false,
                description: "Optional: read one command by its recorded index (0 is the \
                              first). An index past the highest recorded is an error \
                              naming the highest. Omit to read every recorded command \
                              in order.",
            },
            ParamDef {
                name: "lines",
                ty: ParamTy::Int,
                required: false,
                description: "How many lines of the tail to return. Defaults to 200, \
                              capped at 2000.",
            },
            ParamDef {
                name: "filter",
                ty: ParamTy::Str,
                required: false,
                description: "Optional regex; only matching lines are returned. A \
                              syntactically invalid regex is an error, not a literal \
                              match.",
            },
        ],
        deferred_group: Some("history"),
        category: Category::Read,
    },
    ToolDef {
        name: "load_tools",
        description: "Load an additional group of tools into your available tool set for the rest \
                      of this session. Some tools are not loaded by default to save context; call \
                      this to enable a group, then call the tools it contains. The groups below \
                      say when to load each. The config and sandbox tools are always available. \
                      Pass `groups` as an array of group names.",
        params: &[ParamDef {
            name: "groups",
            ty: ParamTy::Str,
            required: true,
            description: "Array of group names to load (e.g. [\"agents\"]). \
                          Accepts a real JSON array or a JSON-encoded string of an array.",
        }],
        deferred_group: None,
        category: Category::Meta,
    },
    ToolDef {
        name: "spawn_ghost_shell",
        description: "Spawn an autonomous Ghost Shell session that runs in the background \
                      without requiring your attention. The ghost follows the named runbook \
                      autonomously — running pre-approved scripts, reading logs, taking \
                      corrective actions — and injects lifecycle events into the session \
                      history when it starts, completes, or fails. Use this when you want \
                      to delegate an investigation or remediation task while continuing to \
                      assist the user. The ghost's policy (approved scripts, sudo access, \
                      SSH target, turn budget) is governed entirely by the runbook frontmatter. \
                      Optionally specify an `agent` to use a named agent profile for model, \
                      prompt, and memory namespace. Returns the ghost session ID, job_id, \
                      and agent name — use these with await_agent_result to collect the result.",
        params: &[
            ParamDef {
                name: "runbook",
                ty: ParamTy::Str,
                required: true,
                description: "Name of the runbook in ~/.daemoneye/runbooks/ that governs \
                              the ghost shell's behaviour and policy.",
            },
            ParamDef {
                name: "message",
                ty: ParamTy::Str,
                required: true,
                description: "Human-readable description of the problem or task to hand off \
                              to the ghost. This becomes the ghost's initial user turn.",
            },
            ParamDef {
                name: "agent",
                ty: ParamTy::Str,
                required: false,
                description: "Name of a named agent to use as the executor identity. \
                              Inherits prompt, model, and memory namespace from the agent config. \
                              Omit to use the default ghost shell identity.",
            },
            ParamDef {
                name: "host",
                ty: ParamTy::Str,
                required: false,
                description: "Run the specialist's commands on this configured \
                              [hosts.<name>] host instead of its runbook's ssh_target; \
                              \"local\" means the daemon host. Refused before the ghost \
                              starts unless the host is configured and the specialist's \
                              runbook hosts: list grants it — and, when you are a ghost, \
                              your own hosts: list too.",
            },
        ],
        deferred_group: None,
        category: Category::Run,
    },
    ToolDef {
        name: "create_agent",
        deferred_group: Some("agents"),
        category: Category::Write,
        description: "Create a named agent config in ~/.daemoneye/agents/<name>/config.toml, or \
                      update an existing agent's fields: on an existing agent an omitted field \
                      keeps its current value, \"\" clears `model` and `sandbox`, and `[]` clears \
                      a list. An agent defines *who* executes a ghost shell — the role, model, \
                      memory namespace, and trust boundaries — separate from *what* the runbook \
                      asks it to do. Creating an agent requires `description` and `prompt`. \
                      User approval required before the config is written.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "Unique slug for the agent (lowercase letters, digits, hyphens; 1-48 chars, no leading/trailing dash).",
            },
            ParamDef {
                name: "description",
                ty: ParamTy::Str,
                required: false,
                description: "Short human-readable description shown in listings. Required when creating a new agent; on an update an omitted description keeps the current one.",
            },
            ParamDef {
                name: "prompt",
                ty: ParamTy::Str,
                required: false,
                description: "The agent's role: the text placed before the built-in base in its ghosts' system prompt, in place of the configured `[ai]` role. Required when creating a new agent; on an update an omitted prompt keeps the current one.",
            },
            ParamDef {
                name: "model",
                ty: ParamTy::Str,
                required: false,
                description: "Model key from [models.*] in config.toml. Omit to keep the current model on an update; \"\" clears it back to the daemon default.",
            },
            ParamDef {
                name: "sandbox",
                ty: ParamTy::Str,
                required: false,
                description: "A [sandbox.profile.<name>] name; omitted = the current sandbox on an update (the default profile for a new agent). A name that is not configured refuses the run. \"\" clears it back to the default profile.",
            },
            ParamDef {
                name: "memory_namespace",
                ty: ParamTy::Str,
                required: false,
                description: "Memory namespace for this agent's scoped memories. Defaults to the agent name if empty or omitted.",
            },
            ParamDef {
                name: "max_turns",
                ty: ParamTy::Int,
                required: false,
                description: "Per-invocation turn budget. Omit to use daemon default.",
            },
            ParamDef {
                name: "auto_approve_read_only",
                ty: ParamTy::Bool,
                required: false,
                description: "Allow the agent to run non-sudo commands without listing them in auto_approve_scripts. Default false.",
            },
            ParamDef {
                name: "auto_approve_scripts",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of script names in ~/.daemoneye/scripts/ pre-approved for sudo execution. Accepts either a real array [\"check.sh\"] or a JSON-encoded string \"[\\\"check.sh\\\"]\". On an update an omitted list keeps the current one; [] clears it.",
            },
            ParamDef {
                name: "read_namespaces",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of memory namespaces this agent may read beyond its own. Same dual format as auto_approve_scripts; omitted keeps the current list, [] clears it.",
            },
            ParamDef {
                name: "skills",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of the skill names a ghost running as this agent may activate (added to its runbook's skills: list). Same dual format as auto_approve_scripts; omitted keeps the current list, [] clears it.",
            },
            ParamDef {
                name: "tools_allow",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of tool names the agent may use — replaces the whole [tools] policy. Give only one of tools_allow and tools_deny.",
            },
            ParamDef {
                name: "tools_deny",
                ty: ParamTy::Str,
                required: false,
                description: "JSON array of tool names the agent may NOT use — replaces the whole [tools] policy; [] removes the policy so the agent is unrestricted. Give only one of tools_allow and tools_deny.",
            },
        ],
    },
    ToolDef {
        name: "find_config_keys",
        deferred_group: None,
        category: Category::Search,
        description: "Find the daemon's config keys (config.toml) by what they do: the words of \
                      `query` are matched against every key's dotted path and description. \
                      Returns up to 20 keys, best first, as `path — type — summary`. A map key \
                      reads `<name>` (`models.<name>.api_key`), an array element `[]`.",
        params: &[ParamDef {
            name: "query",
            ty: ParamTy::Str,
            required: true,
            description: "Words describing the setting, e.g. \"webhook port\" or \"ghost turns\".",
        }],
    },
    ToolDef {
        name: "explain_config_key",
        deferred_group: None,
        category: Category::Read,
        description: "Explain one config key: its type, default, whether a change takes effect \
                      on reload or at the next daemon start, what it depends on, its \
                      documentation, and its current effective value (secrets masked).",
        params: &[ParamDef {
            name: "key",
            ty: ParamTy::Str,
            required: true,
            description: "The dotted key, e.g. `webhook.port`, `hosts.web01.ssh` or \
                          `notifications.route[0].sink`.",
        }],
    },
    ToolDef {
        name: "set_config",
        deferred_group: None,
        category: Category::Write,
        description: "Set one key in the daemon's config.toml, keeping its comments and order. \
                      The new file is checked first: a value or key that would make it invalid \
                      is refused with the reason and the user is not asked. Otherwise the user \
                      approves the change as a diff (always asked, never for the session), it \
                      is written, and the daemon reloads; the result says whether it took effect \
                      or waits for a restart. A secret (an api_key, a token) is never set as a \
                      literal: use `{ env = \"NAME\" }` or `{ file = \"PATH\" }`. Ghosts cannot \
                      call it.",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "The dotted key, e.g. `webhook.port`, `hosts.web01.ssh` or \
                      `notifications.route[2]` (the index equal to the array's length \
                      appends one element; for a `[[table]]` array the value is an \
                      inline table `{ key = value }`).",
            },
            ParamDef {
                name: "value",
                ty: ParamTy::Str,
                required: true,
                description: "The value as TOML (`9500`, `true`, `[\"a\"]`, `{ env = \"X\" }`); \
                              text that does not parse as TOML is taken as a plain string \
                              (`sre`, `1h`).",
            },
        ],
    },
    ToolDef {
        name: "set_config_secret",
        deferred_group: None,
        category: Category::Write,
        description: "Set a secret config key (a model's api_key, webhook.secret, an MCP \
                      server's bearer_token or header) without the value passing through you: \
                      the user approves the config change as a diff, then types the value into \
                      a hidden prompt. The daemon stores it in \
                      ~/.daemoneye/etc/secrets/<key> (mode 0600) and sets the key to \
                      `{ file = \"…\" }`; you see only that reference. Calling it again for \
                      the same key replaces the value. When the key already holds a literal, \
                      pass move_literal to move that value into the file — the user approves \
                      the diff and nothing is typed or asked; you never see the value. \
                      A key that is not a secret, or move_literal on a key with no literal, \
                      is refused — use set_config otherwise. Ghosts cannot call it.",
        params: &[
            ParamDef {
                name: "key",
                ty: ParamTy::Str,
                required: true,
                description: "The secret's dotted key, e.g. `models.default.api_key` or \
                          `webhook.secret`.",
            },
            ParamDef {
                name: "move_literal",
                ty: ParamTy::Bool,
                required: false,
                description: "Move the literal value the key already holds in config.toml into \
                          the secrets file, instead of asking for a value. Refused when \
                          the key holds no literal. Default false.",
            },
        ],
    },
    ToolDef {
        name: "unset_config",
        deferred_group: None,
        category: Category::Write,
        description: "Remove one key, table or array element from the daemon's config.toml, so \
                      it falls back to its default. Checked first, then approved by the user as \
                      a diff (always asked), written, and reloaded, as `set_config`. Ghosts \
                      cannot call it.",
        params: &[ParamDef {
            name: "key",
            ty: ParamTy::Str,
            required: true,
            description: "The dotted key, e.g. `webhook.port` or `notifications.route[1]`.",
        }],
    },
    ToolDef {
        name: "restart_daemon",
        deferred_group: None,
        category: Category::Write,
        description: "Restart the daemon to apply the config keys set_config reported as waiting \
                      for a restart (named in the approval panel). The user is always asked — yes \
                      or no, never approved for the session. On approval the restart begins after \
                      this answer finishes, and the chat reconnects by itself. Ghost runs in \
                      flight refuse the restart unless cancel_running is true. Refused to ghosts.",
        params: &[ParamDef {
            name: "cancel_running",
            ty: ParamTy::Bool,
            required: false,
            description: "Cancel in-flight ghost runs so the restart can proceed. Default false: \
                          a ghost run in flight refuses the restart and names the runs.",
        }],
    },
    ToolDef {
        name: "trial_sandbox",
        deferred_group: Some("fit"),
        category: Category::Run,
        description: "Run one trial of a sandbox fit for a scheduled script job or a runbook. \
                      Pass the whole draft each time: `kit_yaml` is a kit-spec v3 mixin granting \
                      what the workload needs (hosts through network-policy, secrets through \
                      credential@1), and `profile_toml` is the profile that names it (its \
                      `mixins` must include the draft's kit name `fit-job-<id>` for a job or \
                      `fit-rb-<name>` for a runbook; host directories go in `mounts`, read-only \
                      unless the workload writes there). The draft is checked first: problems \
                      come back with no trial. The first trial of a target in a session asks \
                      the user, naming the draft's grants; later trials of that target run \
                      without asking, up to 10 per session. A job's script runs once in a \
                      throwaway sandbox; a runbook's ghost runs in the trial sandbox and any \
                      call it makes outside it is refused and reported as needs. The sandbox \
                      is removed afterwards. The report gives the exit code, the hosts sbx \
                      blocked, missing commands and paths, and `fit: works` only when the \
                      trial exited 0 with nothing blocked or missing — revise the draft and \
                      trial again until it does. When sbx's create said a credential was \
                      never injected (`Note: no binding authorizes <service>`) and everything \
                      else was clean, the report says `fit: works once bound (<service>)`: \
                      only the credential is unproven. That verdict is applied like `fit: \
                      works` — apply_sandbox_fit accepts it — and the first run after the \
                      apply proves the credential. Tell the user to run the target once \
                      after applying, and read that run's result. Grant exact hosts. Never \
                      mount ~/.daemoneye, $HOME, / or sbx's own state: a target that needs \
                      one is answered `host`, with the reason, not fitted. A need the \
                      sandbox cannot grant (the `needs (refused in the trial):` line) means \
                      the runbook needs `profile: host` or a change, not a wider draft. A \
                      secret's value is never yours to handle: tell the user to store it \
                      with `sbx secret set <service>`.",
        params: &[
            ParamDef {
                name: "target",
                ty: ParamTy::Str,
                required: true,
                description: "What to fit: `job:<id>` (the full id from list_schedules) or \
                              `runbook:<name>` (a runbook in the runbooks directory).",
            },
            ParamDef {
                name: "kit_yaml",
                ty: ParamTy::Str,
                required: true,
                description: "The draft kit's kit.yaml text: kit-spec v3, `kind: mixin`, with \
                              no `metadata` or name field (the draft names the kit itself). \
                              Each grant is one capability. An example granting one host and \
                              one secret, injected by sbx's proxy:\n\
                              schemaVersion: \"3\"\n\
                              kind: mixin\n\
                              capabilities:\n\
                              \x20 - type: com.docker.sandbox/network-policy@2\n\
                              \x20   config:\n\
                              \x20     runtime:\n\
                              \x20       allow: [api.example.com]\n\
                              \x20 - type: com.docker.sandbox/credential@1\n\
                              \x20   config:\n\
                              \x20     service: example\n\
                              \x20     phase: runtime\n\
                              \x20     apiKey:\n\
                              \x20       name: EXAMPLE_KEY\n\
                              \x20       proxyManaged: true\n\
                              \x20       inject:\n\
                              \x20         - domain: api.example.com\n\
                              \x20           header: Authorization\n\
                              \x20           format: \"Bearer %s\"\n\
                              A credential's inject domain must also be in the runtime allow \
                              list; `service` is the name the user stores the secret under with \
                              `sbx secret set <service>`. A kit with no grants is \
                              `schemaVersion: \"3\"` and `kind: mixin` alone.",
            },
            ParamDef {
                name: "profile_toml",
                ty: ParamTy::Str,
                required: true,
                description: "The draft profile's TOML text. `mixins` must name the draft's \
                              kit (`fit-job-<id>` or `fit-rb-<name>`); `network` is \
                              `{ proxy = {} }` (the kit carries the allows); each host directory \
                              the target reads is one read-only mount, the same path inside: \
                              \nnetwork = { proxy = {} }\nmixins = [\"fit-job-<id>\"]\n\n\
                              [[mounts]]\nhost = \"/srv/data\"\npath = \"/srv/data\"\n\
                              Add `writable = true` to a mount only after a trial showed a write \
                              there.",
            },
        ],
    },
    ToolDef {
        name: "apply_sandbox_fit",
        deferred_group: Some("fit"),
        category: Category::Write,
        description: "Bind a sandbox fit once its trial has passed: after trial_sandbox \
                      reported fit: works (or fit: works once bound (<service>), where only \
                      the credential is unproven) for this target's current draft in this \
                      session, apply_sandbox_fit(target) writes the draft's kit to \
                      ~/.daemoneye/kits/<name>/, the profile <name> to config.toml, the job's \
                      sandbox (job:<id>) or the runbook's profile: key (runbook:<name>), and \
                      the sbx credential binding for each credential@1 the kit grants \
                      (~/.config/sbx/credentials.yaml) — all of it or none. The user is \
                      always asked, with a panel naming every write and grant. A draft that \
                      has not passed, or that changed since it passed, is refused with no \
                      prompt. After a `works once bound` trial the panel and the result say \
                      the credential is unproven: the first run after the apply proves it. \
                      Secret values are never written: the result names each service \
                      whose value the user stores with sbx secret set <service>.",
        params: &[ParamDef {
            name: "target",
            ty: ParamTy::Str,
            required: true,
            description: "The fit target: `job:<id>` or `runbook:<name>`, as given to \
                          trial_sandbox.",
        }],
    },
    ToolDef {
        name: "read_agent",
        deferred_group: Some("agents"),
        category: Category::Read,
        description: "Read the full config of a named agent from ~/.daemoneye/agents/<name>/config.toml.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the agent to read.",
        }],
    },
    ToolDef {
        name: "list_agents",
        deferred_group: Some("agents"),
        category: Category::Read,
        description: "List all named agents in ~/.daemoneye/agents/ with their descriptions and models.",
        params: &[],
    },
    ToolDef {
        name: "delete_agent",
        deferred_group: Some("agents"),
        category: Category::Write,
        description: "Delete a named agent from ~/.daemoneye/agents/<name>/. User approval required. \
                      Will warn if any runbooks reference this agent.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "Name of the agent to delete.",
        }],
    },
    ToolDef {
        name: "await_agent_result",
        description: "Wait for a spawned agent ghost shell to complete and return its result. \
                      Polls the specified agent's mailbox for a `job_id` returned by `spawn_ghost_shell`. \
                      Blocks until the result is available or the timeout expires. \
                      Use this after spawning specialist agents to collect their findings. \
                      The `agent_name` is the one the spawn result reported — use it exactly as returned, \
                      including `default` for a ghost spawned without an agent. \
                      If the daemon knows the job can never produce a result (the job ID names a live \
                      interactive session, not a ghost), it returns that error immediately instead of waiting.",
        params: &[
            ParamDef {
                name: "job_id",
                ty: ParamTy::Str,
                required: true,
                description: "Job ID of the spawned ghost shell (returned by spawn_ghost_shell).",
            },
            ParamDef {
                name: "agent_name",
                ty: ParamTy::Str,
                required: true,
                description: "Name of the agent to wait on: the agent the spawn result reported, \
                              including `default` for a ghost spawned without an agent. \
                              The child writes its result to this agent's mailbox directory.",
            },
            ParamDef {
                name: "timeout_secs",
                ty: ParamTy::Int,
                required: false,
                description: "Maximum seconds to wait before timing out. Default 300, capped at 3600.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
    ToolDef {
        name: "list_skills",
        description: "List every installed Agent Skill with its lock status (tracked, \
                      modified, untracked or missing), validity, readiness on this host, \
                      origin (installed, authored or untracked), ignored frontmatter fields \
                      and a short description. Run this when a skill you need is not in the \
                      Available Skills block — the catalog can drop skills to fit its byte \
                      budget. Load a skill's instructions with activate_skill.",
        params: &[],
        deferred_group: Some("skills"),
        category: Category::Read,
    },
    ToolDef {
        name: "install_skill",
        description: "Install an Agent Skill into ~/.daemoneye/skills/ from a source: \
                      a local directory; a .zip / .skill / .tar.gz / .tgz file; an https \
                      archive or SKILL.md URL; the GitHub shorthand \
                      owner/repo[/path…][@ref]; or a git URL. The same sources \
                      `daemoneye skill install --help` takes. The skill is fetched, \
                      validated and statically audited before anything is written; a \
                      refusal (an invalid or dangerous skill, a name already installed, \
                      a bad source) comes back with no prompt. Otherwise the user is \
                      always asked — never session-approved — and the approval panel \
                      shows the install plan (source, file list, audit findings, \
                      readiness) and the skill's SKILL.md. On approval the skill is \
                      installed and can be loaded with activate_skill. A source holding \
                      several skills needs `name` to pick one.",
        params: &[
            ParamDef {
                name: "source",
                ty: ParamTy::Str,
                required: true,
                description: "The skill source: a local directory, a .zip / .skill / \
                              .tar.gz / .tgz file, an https archive or SKILL.md URL, \
                              the GitHub shorthand owner/repo[/path…][@ref], or a git \
                              URL (https/ssh/git, or the scp form user@host:path).",
            },
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: false,
                description: "Install the skill with this name when the source holds \
                              several. Required for a multi-skill source; omitted, a \
                              single-skill source installs that one skill.",
            },
        ],
        deferred_group: Some("skills"),
        category: Category::Write,
    },
    ToolDef {
        name: "update_skill",
        description: "Bring an installed Agent Skill up to date with the source it was \
                      installed from. The fetched update is validated and audited before \
                      anything is written; a refusal (an untracked or authored skill, a \
                      locally modified skill without force, a renamed skill, a fetch \
                      failure) comes back with no prompt. If the source is unchanged, \
                      the result says so with no prompt. Otherwise the user is always \
                      asked — never session-approved — and the approval panel shows the \
                      update plan (old and new commit or hash, file list, audit \
                      findings) and the new SKILL.md. On approval the installed skill is \
                      replaced.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "The installed skill's name (its directory under \
                              ~/.daemoneye/skills/).",
            },
            ParamDef {
                name: "ref",
                ty: ParamTy::Str,
                required: false,
                description: "Follow this git ref instead of the recorded one (git \
                              sources only).",
            },
            ParamDef {
                name: "force",
                ty: ParamTy::Bool,
                required: false,
                description: "Replace local modifications to the installed skill \
                              without asking. Default false: a modified skill is \
                              refused with no prompt.",
            },
        ],
        deferred_group: Some("skills"),
        category: Category::Write,
    },
    ToolDef {
        name: "remove_skill",
        description: "Remove an installed Agent Skill: its directory under \
                      ~/.daemoneye/skills/ and its lock entry. The user is always asked \
                      — never session-approved — and the approval panel shows the \
                      skill's SKILL.md before anything is deleted. A name that is not \
                      installed comes back with no prompt.",
        params: &[ParamDef {
            name: "name",
            ty: ParamTy::Str,
            required: true,
            description: "The skill's name (its directory under ~/.daemoneye/skills/).",
        }],
        deferred_group: Some("skills"),
        category: Category::Write,
    },
    ToolDef {
        name: "write_skill",
        description: "Author a skill for the user, one file per call: write_skill(name, \
                      path?, content) creates or replaces one file under \
                      ~/.daemoneye/skills/<name>/ (path is relative to the skill directory \
                      and defaults to SKILL.md). A new skill starts with SKILL.md, whose \
                      frontmatter needs name (equal to the directory) and description. \
                      The user is always asked — never session-approved — and the panel \
                      shows the diff before anything is written. The result carries the \
                      validation warnings and the static audit's findings; remove_skill \
                      removes an authored skill.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "The skill's name (its directory under ~/.daemoneye/skills/).",
            },
            ParamDef {
                name: "path",
                ty: ParamTy::Str,
                required: false,
                description: "The file to write, relative to the skill directory \
                              (defaults to SKILL.md). No `..`, no absolute paths.",
            },
            ParamDef {
                name: "content",
                ty: ParamTy::Str,
                required: true,
                description: "The file's full content.",
            },
        ],
        deferred_group: Some("skills"),
        category: Category::Write,
    },
    ToolDef {
        name: "activate_skill",
        description: "Load an installed Agent Skill's instructions into this conversation. \
                      Returns the skill's body with its placeholders filled in (from the \
                      optional arguments string), the skill's directory, its readiness on \
                      this host, and a list of the skill's other files (read them with \
                      read_file; run its scripts with run_terminal_command, approved as \
                      usual). Skills live in ~/.daemoneye/skills/<name>/. Activating the \
                      same skill twice in one session returns a short note instead of the \
                      body again.",
        params: &[
            ParamDef {
                name: "name",
                ty: ParamTy::Str,
                required: true,
                description: "The skill's name (its directory under ~/.daemoneye/skills/, \
                              or the name its SKILL.md frontmatter declares).",
            },
            ParamDef {
                name: "arguments",
                ty: ParamTy::Str,
                required: false,
                description: "Optional argument string, as typed. Passed to the skill's \
                              $ARGUMENTS, $ARGUMENTS[N], $N and named-argument \
                              placeholders; indexed arguments split with shell-style \
                              quoting.",
            },
        ],
        deferred_group: None,
        category: Category::Read,
    },
];
