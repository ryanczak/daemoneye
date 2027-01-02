use anyhow::Context;
use clap::{Parser, Subcommand};
use daemoneye::{agents, ai, cli, config, daemon, scripts, session_store, shell};
use std::path::PathBuf;

#[derive(Parser)]
#[command(author, version, about, long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start the background daemon
    Daemon {
        /// Redirect daemon output to FILE instead of stdout (default: ~/.daemoneye/var/log/daemon.log)
        #[arg(long, value_name = "FILE")]
        log_file: Option<PathBuf>,
        /// Log to the console instead of a file (useful for troubleshooting)
        #[arg(long)]
        console: bool,
        /// Ignored (deprecated): the daemon no longer observes tmux
        #[arg(long, value_name = "NAME")]
        session: Option<String>,
        /// Internal: this daemon is the successor of a restart. It waits,
        /// with a bound, for the old daemon's instance lock before starting,
        /// and records any start failure where `daemoneye status` shows it.
        #[arg(long, hide = true)]
        successor: bool,
    },
    /// Tail the daemon log
    Logs {
        /// Log file to tail (default: ~/.daemoneye/var/log/daemon.log)
        #[arg(long, value_name = "FILE")]
        log_file: Option<PathBuf>,
    },
    /// Chat with the AI agent
    Chat {
        /// Resume an existing session by id (the 16-hex id shown in the status bar)
        /// instead of starting a fresh one.
        #[arg(long, value_name = "ID")]
        resume: Option<String>,
        /// Turn YOLO on for this chat's session (the daemon keeps the setting).
        #[arg(long)]
        yolo: bool,
    },
    /// Ask the AI agent a question
    Ask {
        query: String,
        /// Output only the agent's response text and exit, with no decorations,
        /// spinner, or interactive prompts. Tool calls are auto-denied. Useful
        /// for scripting and piping.
        #[arg(long)]
        raw: bool,
    },
    /// Check whether the daemon is running
    Ping,
    /// Run a shell host for one PTY-backed shell (internal; normally spawned by the daemon)
    ShellHost {
        /// Shell id, e.g. s1
        #[arg(long, value_name = "ID")]
        id: String,
        /// Shell to run (default: $SHELL, else bash)
        #[arg(long, value_name = "SHELL")]
        shell: Option<String>,
        #[arg(long, default_value_t = 24)]
        rows: u16,
        #[arg(long, default_value_t = 80)]
        cols: u16,
        /// Arguments for the shell program, after `--`.
        /// Empty for a local login shell; an SSH host passes its flags and
        /// destination here.
        #[arg(last = true, num_args = 0.., allow_hyphen_values = true)]
        args: Vec<String>,
    },
    /// Show daemon status (uptime, sessions, provider, circuit breaker)
    Status {
        #[arg(long, help = "Show the lifetime counters too")]
        all: bool,
    },
    /// Report whether this host can run DaemonEye (config, api key, shell, daemon, sandbox, hosts, tmux)
    Doctor,
    /// Stop the background daemon, or cancel one run by id
    Stop {
        /// Run id to cancel. Omit to stop the daemon.
        run: Option<String>,
    },
    /// Initialise ~/.daemoneye/ and print tmux/systemd configuration
    Setup {
        /// Overwrite ~/.daemoneye/bin/daemoneye with the binary currently running this command.
        /// Use this after building a new release to update the installed copy.
        #[arg(long)]
        overwrite_bin: bool,
        /// Overwrite the built-in knowledge memory files in ~/.daemoneye/memory/knowledge/
        /// with the versions bundled in this binary.  User-created memories are not affected.
        #[arg(long)]
        overwrite_memory: bool,
        /// Overwrite all seeded files: binary, knowledge memories, and the built-in
        /// role files (etc/prompts/{daemoneye,sre}.md).  User configuration
        /// (config.toml) is never touched.
        #[arg(long)]
        overwrite_all: bool,
    },
    /// Work with the seeded prompts (list, diff against the built-in, export)
    Prompts {
        #[command(subcommand)]
        cmd: Option<cli::PromptsCommands>,
    },
    /// List scripts in ~/.daemoneye/scripts/
    Scripts,
    /// Manage scheduled jobs
    Schedule {
        #[command(subcommand)]
        cmd: cli::SchedCommands,
    },
    /// Show the Docker Sandboxes (sbx) runtime and the daemon's sandboxes
    Sandbox {
        #[command(subcommand)]
        cmd: SandboxCommands,
    },
    /// Show the configured MCP servers and their state (M44 04b)
    Mcp {
        #[command(subcommand)]
        cmd: McpCommands,
    },
    /// Check, print or explain the configuration
    Config {
        #[command(subcommand)]
        cmd: cli::ConfigCommands,
    },
    /// List, inspect, install and remove Agent Skills (~/.daemoneye/skills/)
    Skill {
        #[command(subcommand)]
        cmd: cli::SkillCommands,
    },
    /// The software factory: set a project up, start a run, see what it asks,
    /// and answer it.
    Factory {
        #[command(subcommand)]
        cmd: cli::FactoryCommands,
    },
    /// Install a NOPASSWD sudoers rule for a script in ~/.daemoneye/scripts/.
    ///
    /// Copies the script to a root-owned path,
    /// /usr/local/libexec/daemoneye/<uid>/<name> (root:root, 0755), and grants
    /// the current user passwordless sudo for that copy only, so ghost shells
    /// and scheduled jobs can run it with elevated privileges. Writes the rule
    /// to /etc/sudoers.d/daemoneye-<name>, with `.` written as `_d` and `_` as
    /// `__`, because sudo skips drop-in files whose names contain a dot
    /// (requires sudo).
    ///
    /// The rule never names your own writable script. Editing
    /// ~/.daemoneye/scripts/<name> changes nothing that runs as root until you
    /// run install-sudoers again.
    ///
    /// Example: daemoneye install-sudoers check-disk.sh
    InstallSudoers {
        /// Name of the script in ~/.daemoneye/scripts/ (e.g. check-disk.sh)
        script_name: String,
    },
    /// Manage named sessions
    Session {
        #[command(subcommand)]
        cmd: SessionCommands,
    },
    /// Manage named agents
    Agent {
        #[command(subcommand)]
        cmd: AgentCommands,
    },
    /// Manage finished runs
    Run {
        #[command(subcommand)]
        cmd: RunCommands,
    },
    /// Show AI cost summary from events log
    Costs {
        /// Start date (YYYY-MM-DD, inclusive)
        #[arg(long, value_name = "DATE")]
        since: Option<String>,
        /// End date (YYYY-MM-DD, inclusive)
        #[arg(long, value_name = "DATE")]
        until: Option<String>,
        /// Group results by this dimension
        #[arg(long, value_enum, default_value = "day")]
        by: cli::GroupBy,
        /// Filter to a specific agent name
        #[arg(long, value_name = "NAME")]
        agent: Option<String>,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Aggregate finished-run records from the events log (no daemon required)
    Scorecard {
        /// Start date (YYYY-MM-DD, inclusive); omitted = every retained segment
        #[arg(long, value_name = "DATE")]
        since: Option<String>,
        /// End date (YYYY-MM-DD, inclusive); omitted = now
        #[arg(long, value_name = "DATE")]
        until: Option<String>,
        /// Bucket runs by this dimension
        #[arg(long, value_enum, default_value_t)]
        by: daemon::run::ScorecardBy,
        /// Drop rows with fewer than N runs (0 = no minimum)
        #[arg(long, value_name = "N", default_value_t = 0)]
        min_runs: usize,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// Profile one model: its scorecard rows and its failure classes, ranked
    Profile {
        /// The model to profile, exactly as the scorecard's MODEL column spells it
        model: String,
        /// Start date (YYYY-MM-DD, inclusive); omitted = every retained segment
        #[arg(long, value_name = "DATE")]
        since: Option<String>,
        /// End date (YYYY-MM-DD, inclusive); omitted = now
        #[arg(long, value_name = "DATE")]
        until: Option<String>,
        /// Bucket the strengths by this dimension
        #[arg(long, value_enum, default_value_t)]
        by: daemon::run::ScorecardBy,
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },
    /// One dashboard frame over what is on disk: runs, today's budget and
    /// today's activity. No daemon required.
    Top {
        /// Print one text frame and exit. Without it, run the live full-screen
        /// view on a terminal (polls every 500 ms; `q` quits)
        #[arg(long)]
        once: bool,
        /// Keep only the activity events whose name contains this
        #[arg(long, value_name = "NAME")]
        filter: Option<String>,
        /// Open the live view (or the `--once` frame) on this run's detail.
        /// The id's turn log must be on disk, or the command exits 1.
        #[arg(long, value_name = "ID")]
        run: Option<String>,
    },
    /// Audit installed prompt and knowledge memory files for stale path references.
    ///
    /// Reads the files directly from ~/.daemoneye/ and checks every path literal
    /// against the known inventory. Exits non-zero if any path is superseded or
    /// unknown. Never writes or modifies any file.
    AuditPrompts,
    /// Re-read the daemon's config.toml, swapping what is safe to swap at
    /// runtime (a restart-only section keeps its running values). Exits
    /// non-zero when the daemon refuses an invalid file.
    Reload,
    /// Restart the daemon: it spawns its own successor, which picks up the
    /// installed binary and the config file on disk. Refuses when the config
    /// file has errors, when a ghost run is in flight (unless
    /// `--cancel-running`), or when a chat turn is still running after the
    /// 30 s wait.
    Restart {
        /// Cancel in-flight ghost runs first, each recorded `Cancelled`,
        /// before the handover.
        #[arg(long, help = "cancel in-flight ghost runs first")]
        cancel_running: bool,
    },
    /// Rebuild the memory search index from the memory files on disk.
    ///
    /// The index at ~/.daemoneye/var/index/memory.db is a derived cache; this
    /// discards it and rebuilds from every memory file, reporting the row count
    /// before and after. Safe to run while the daemon is up — the rebuild is a
    /// single transaction, so a concurrent search sees the old index or the new
    /// one, never a partial one. Needs no daemon and never modifies a memory file.
    Reindex,
    /// Print past notices from the event journal (no daemon required). With
    /// `--follow`, print the backlog then stream live notices until Ctrl-C
    /// (needs the daemon).
    Notices {
        /// Minimum severity (inclusive): debug, info, warning, error or critical
        #[arg(long, value_name = "SEV")]
        min_severity: Option<String>,
        /// Only notices from this source; repeatable (webhook, scheduler,
        /// watchdog, ghost, background, shell, daemon)
        #[arg(long, value_name = "SRC")]
        source: Vec<String>,
        /// Only notices with this exact name; repeatable
        #[arg(long, value_name = "NAME")]
        name: Vec<String>,
        /// Print at most this many notices, oldest first
        #[arg(long, value_name = "N", default_value_t = 50)]
        limit: usize,
        /// Print the backlog, then stream live notices until Ctrl-C.
        /// Needs the daemon.
        #[arg(long)]
        follow: bool,
    },
}

#[derive(Subcommand)]
enum SessionCommands {
    /// Import an orphaned ephemeral session log into the named session store.
    ///
    /// Reads `~/.daemoneye/var/log/sessions/<id>.jsonl` and saves it as a
    /// named session so it can be loaded with `/session load <name>`.
    ///
    /// Example: daemoneye session import abc123def456 --name postgres-incident
    Import {
        /// Ephemeral session ID (the hex string visible in var/log/sessions/)
        id: String,
        /// Name to give the imported session
        #[arg(long, short = 'n')]
        name: String,
        /// Optional description
        #[arg(long, short = 'd')]
        desc: Option<String>,
        /// Overwrite an existing saved session with the same name
        #[arg(long)]
        force: bool,
    },
}

#[derive(Subcommand)]
enum AgentCommands {
    /// List all named agents
    List,
    /// Show full config for a named agent
    Show { name: String },
    /// Create a new agent (opens $EDITOR with a starter config)
    Create { name: String },
    /// Delete a named agent
    Delete { name: String },
    /// Show or clear an agent's briefing
    Briefing {
        name: String,
        /// Clear the briefing file
        #[arg(long)]
        clear: bool,
    },
}

#[derive(Subcommand)]
enum RunCommands {
    /// List every run log in ~/.daemoneye/var/log/runs/, newest first
    ///
    /// Reads the files directly, like `daemoneye stop <run>` — no daemon
    /// required. Shows each run's kind, last recorded state, and the
    /// furthest turn it reached.
    List,
    /// Resume a finished ghost run from its briefing plus a new directive
    Resume {
        /// The finished run's id
        run: String,
        /// What the resumed run should do differently
        directive: String,
    },
}

#[derive(Subcommand)]
enum SandboxCommands {
    /// Show sandbox runtime health and the daemon's sandboxes
    Status,
}

#[derive(Subcommand)]
enum McpCommands {
    /// List every configured MCP server with its state, transport and tools
    List,
}

// main() is a plain synchronous function so we can fork() before the tokio
// runtime starts.  Forking inside a live multi-threaded runtime is unsafe
// (only the calling thread survives in the child but mutex state from other
// threads may be inconsistent).
fn main() -> anyhow::Result<()> {
    daemoneye::events::install_index_sink(cli::index_event_sink);

    // Ensure everything this daemon/CLI creates from here on is private:
    // 0600 files, 0700 dirs, even with a permissive shell umask (022).
    // The forked daemon inherits this umask, so logs, session transcripts,
    // db indexes, pane logs, the pid file, and the IPC socket all default
    // to owner-only access (H1).
    unsafe { libc::umask(0o077) };

    config::Config::ensure_dirs()
        .map_err(|e| anyhow::anyhow!("Failed to initialise config directory: {}", e))?;

    let cli = Cli::parse();

    // For `daemon` without `--console`, fork into the background before
    // starting the async runtime so the calling shell is released immediately.
    if let Commands::Daemon { console: false, .. } = &cli.command {
        let (read_end, write_end) =
            daemon::ready::create_pipe().context("failed to create the daemon readiness pipe")?;

        // SAFETY: This runs before the tokio runtime starts, so only the main
        // thread exists. Forking a live multi-threaded runtime is unsound because
        // only the calling thread survives in the child.
        let pid = unsafe { libc::fork() };
        if pid < 0 {
            anyhow::bail!("fork() failed: {}", std::io::Error::last_os_error());
        }
        if pid > 0 {
            // Parent: drop our copy of the write end so the child's is the only
            // one left — otherwise the read below never sees EOF.
            drop(write_end);
            return match daemon::ready::await_child_report(read_end) {
                daemon::ready::ChildReport::Ready => {
                    println!("daemoneye daemon started (PID {})", pid);
                    Ok(())
                }
                daemon::ready::ChildReport::Failed(msg) => {
                    eprintln!("daemoneye: daemon failed to start: {msg}");
                    std::process::exit(1);
                }
                daemon::ready::ChildReport::Died => {
                    eprintln!(
                        "daemoneye: daemon exited during startup without reporting — \
                         see ~/.daemoneye/var/log/daemon.log"
                    );
                    std::process::exit(1);
                }
            };
        }
        // Child: drop the read end, keep the write end as our reporter.
        drop(read_end);
        daemon::ready::set_reporter(write_end);

        // SAFETY: setsid/dup2 operate on raw file descriptors that we control.
        unsafe {
            if libc::setsid() < 0 {
                eprintln!(
                    "daemoneye: setsid() failed: {} — daemon may not be fully detached from terminal",
                    std::io::Error::last_os_error()
                );
            }
            let devnull = libc::open(c"/dev/null".as_ptr(), libc::O_RDONLY);
            if devnull < 0 {
                eprintln!(
                    "daemoneye: warning: failed to open /dev/null: {} — stdin not redirected",
                    std::io::Error::last_os_error()
                );
            } else {
                if libc::dup2(devnull, libc::STDIN_FILENO) < 0 {
                    eprintln!(
                        "daemoneye: warning: failed to redirect stdin from /dev/null: {}",
                        std::io::Error::last_os_error()
                    );
                }
                libc::close(devnull);
            }
        }
    }

    // Build the tokio runtime and run async work in the child (or directly
    // for --console / all other subcommands).
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async_main(cli))
}

async fn async_main(cli: Cli) -> anyhow::Result<()> {
    match cli.command {
        Commands::Daemon {
            log_file,
            console,
            session,
            successor,
        } => {
            let log_file = if console {
                None
            } else {
                Some(log_file.unwrap_or_else(config::default_log_path))
            };
            if session.is_some() {
                eprintln!(
                    "daemoneye: --session is ignored (deprecated): the daemon no longer observes tmux"
                );
            }
            let result = if successor {
                daemon::run_successor_daemon(log_file).await
            } else {
                daemon::run_daemon(log_file).await
            };
            if let Err(e) = result {
                daemon::ready::report_failure(&e.to_string());
                return Err(e);
            }
        }
        Commands::Logs { log_file } => {
            cli::run_logs(log_file.unwrap_or_else(config::default_log_path))?;
        }
        Commands::Chat { resume, yolo } => cli::run_chat(resume, yolo).await?,
        Commands::Ask { query, raw } => cli::run_ask(query, raw).await?,
        Commands::Reload => cli::run_reload().await?,
        Commands::Restart { cancel_running } => cli::run_restart(cancel_running).await?,
        Commands::Ping => cli::run_ping().await?,
        Commands::ShellHost {
            id,
            shell,
            rows,
            cols,
            args,
        } => {
            let shell = shell
                .or_else(|| std::env::var("SHELL").ok())
                .unwrap_or_else(|| "bash".to_string());
            shell::run_host(&id, &shell, &args, rows, cols).await?;
        }
        Commands::Status { all } => cli::run_status(all).await?,
        Commands::Doctor => cli::run_doctor().await?,
        Commands::Stop { run: Some(id) } => cli::run_stop_run(&id)?,
        Commands::Stop { run: None } => cli::run_stop().await?,
        Commands::Setup {
            overwrite_bin,
            overwrite_memory,
            overwrite_all,
        } => {
            cli::run_setup(
                overwrite_bin || overwrite_all,
                overwrite_memory || overwrite_all,
                overwrite_all,
            )?;
        }
        Commands::Prompts { cmd } => cli::run_prompts_cmd(cmd)?,
        Commands::Scripts => cli::run_scripts()?,
        other => dispatch_subcommand_group(other).await?,
    }

    Ok(())
}

async fn dispatch_subcommand_group(command: Commands) -> anyhow::Result<()> {
    match command {
        Commands::Schedule { cmd } => match cmd {
            cli::SchedCommands::List => cli::run_sched_list()?,
            cli::SchedCommands::Cancel { id } => cli::run_sched_cancel(id)?,
            cli::SchedCommands::Delete { id } => cli::run_sched_delete(id)?,
            cli::SchedCommands::Set { id, sandbox } => cli::run_sched_set(id, sandbox).await?,
        },
        Commands::Sandbox { cmd } => match cmd {
            SandboxCommands::Status => cli::run_sandbox_status().await?,
        },
        Commands::Mcp { cmd } => match cmd {
            McpCommands::List => cli::run_mcp_list().await?,
        },
        Commands::Config { cmd } => cli::run_config(cmd).await?,
        Commands::Skill { cmd } => cli::run_skill(cmd)?,
        Commands::Factory { cmd } => cli::run_factory(cmd).await?,
        Commands::InstallSudoers { script_name } => scripts::install_sudoers(&script_name)?,
        Commands::Session { cmd } => match cmd {
            SessionCommands::Import {
                id,
                name,
                desc,
                force,
            } => run_session_import(&id, &name, desc.as_deref(), force)?,
        },
        Commands::Agent { cmd } => match cmd {
            AgentCommands::List => run_agent_list()?,
            AgentCommands::Show { name } => run_agent_show(&name)?,
            AgentCommands::Create { name } => run_agent_create(&name)?,
            AgentCommands::Delete { name } => run_agent_delete(&name)?,
            AgentCommands::Briefing { name, clear } => run_agent_briefing(&name, clear)?,
        },
        Commands::Run { cmd } => match cmd {
            RunCommands::List => print!(
                "{}",
                crate::daemon::run::render_runs_table(&crate::daemon::run::list_runs())
            ),
            RunCommands::Resume { run, directive } => cli::run_resume(&run, &directive).await?,
        },
        Commands::Costs {
            since,
            until,
            by,
            agent,
            json,
        } => cli::run_costs(since, until, by, agent, json)?,
        Commands::Scorecard {
            since,
            until,
            by,
            min_runs,
            json,
        } => cli::run_scorecard(since, until, by, min_runs, json)?,
        Commands::Profile {
            model,
            since,
            until,
            by,
            json,
        } => cli::run_profile(&model, since, until, by, json)?,
        Commands::AuditPrompts => cli::run_audit_prompts(),
        Commands::Top { once, filter, run } => cli::run_top(once, filter, run).await?,
        Commands::Reindex => cli::run_reindex(),
        Commands::Notices {
            min_severity,
            source,
            name,
            limit,
            follow,
        } => {
            if follow {
                cli::run_notices_follow(min_severity.as_deref(), &source, &name, limit).await?;
            } else {
                cli::run_notices(min_severity.as_deref(), &source, &name, limit)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn run_session_import(id: &str, name: &str, desc: Option<&str>, force: bool) -> anyhow::Result<()> {
    let path = daemon::session::session_file(id);
    if !path.exists() {
        anyhow::bail!(
            "session log not found: {}\n  \
             Check available sessions with: ls ~/.daemoneye/var/log/sessions/",
            path.display()
        );
    }
    let text = std::fs::read_to_string(&path)?;
    let messages: Vec<ai::Message> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    let turn_count = messages.iter().filter(|m| m.role == "user").count();
    session_store::save_session(session_store::SaveSessionArgs {
        name,
        current_saved_name: None,
        description: desc.unwrap_or(""),
        messages: &messages,
        turn_count,
        model: "default",
        artifacts: &[],
        force,
    })?;
    println!(
        "Imported {} message(s) ({} turns) from session '{}' → saved as '{}'",
        messages.len(),
        turn_count,
        id,
        name
    );
    Ok(())
}

fn run_agent_list() -> anyhow::Result<()> {
    let agents = agents::list_agents()?;
    if agents.is_empty() {
        println!("No agents defined. Use `daemoneye agent create <name>` to create one.");
        return Ok(());
    }
    let name_w = agents
        .iter()
        .map(|a| a.name.len())
        .max()
        .unwrap_or(4)
        .max(4);
    let model_w = agents
        .iter()
        .map(|a| a.model.as_deref().unwrap_or("(default)").len())
        .max()
        .unwrap_or(8)
        .max(8);
    println!(
        "  \x1b[2m{:<name_w$}  {:<model_w$}  description\x1b[0m",
        "name",
        "model",
        name_w = name_w,
        model_w = model_w
    );
    for a in &agents {
        let model = a.model.as_deref().unwrap_or("(default)");
        println!(
            "  \x1b[96m{:<name_w$}\x1b[0m  {:<model_w$}  \x1b[2m{}\x1b[0m",
            a.name,
            model,
            a.description,
            name_w = name_w,
            model_w = model_w
        );
    }
    Ok(())
}

fn run_agent_show(name: &str) -> anyhow::Result<()> {
    let cfg = agents::load_agent(name)?;
    println!("\x1b[1mAgent: {}\x1b[0m", cfg.name);
    println!("  description:          {}", cfg.description);
    println!(
        "  model:                {}",
        cfg.model.as_deref().unwrap_or("(default)")
    );
    println!("  memory_namespace:     {}", cfg.memory_namespace);
    println!(
        "  max_turns:            {}",
        cfg.max_turns
            .map_or("(default)".to_string(), |v| v.to_string())
    );
    println!("  auto_approve_read_only: {}", cfg.auto_approve_read_only);
    if !cfg.auto_approve_scripts.is_empty() {
        println!("  auto_approve_scripts:");
        for s in &cfg.auto_approve_scripts {
            println!("    - {}", s);
        }
    }
    if !cfg.prompt.is_empty() {
        println!("\n  prompt:");
        for line in cfg.prompt.lines() {
            println!("    {}", line);
        }
    }
    Ok(())
}

fn run_agent_create(name: &str) -> anyhow::Result<()> {
    agents::validate_agent_name(name)?;
    let dir = agents::agent_dir(name);
    // A directory alone can be the mailbox of ghosts without an agent.
    if agents::config_path(name).exists() {
        anyhow::bail!(
            "Agent '{}' already exists. Use `daemoneye agent show {}` to view it.",
            name,
            name
        );
    }
    let starter = format!(
        r#"# Agent config: {name}
# Edit this file and save to apply changes.

name = "{name}"
description = ""
prompt = ""
# model = "haiku"
# memory_namespace = "{name}"
# max_turns = 10
# auto_approve_read_only = false
# auto_approve_scripts = []
"#
    );
    agents::ensure_agents_dir()?;
    std::fs::create_dir_all(&dir)?;
    let path = agents::config_path(name);
    std::fs::write(&path, &starter)?;
    println!("Created starter config for agent '{}'.", name);
    println!("Edit the file at: {}", path.display());

    // Try to open $EDITOR
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vi".to_string());
    let status = std::process::Command::new(&editor).arg(&path).status();
    match status {
        Ok(s) if s.success() => {
            // Validate the edited config
            match agents::load_agent(name) {
                Ok(_) => println!("Agent '{}' saved successfully.", name),
                Err(e) => eprintln!("Warning: config may be invalid: {}", e),
            }
        }
        Ok(s) => eprintln!("Editor exited with status: {}", s),
        Err(e) => eprintln!("Failed to launch editor ({}): {}", editor, e),
    }
    Ok(())
}

fn run_agent_delete(name: &str) -> anyhow::Result<()> {
    if !agents::config_path(name).exists() {
        anyhow::bail!("Agent '{}' does not exist.", name);
    }
    print!("Delete agent '{}'? [y/N] ", name);
    use std::io::Write;
    std::io::stdout().flush()?;
    let mut input = String::new();
    std::io::stdin().read_line(&mut input)?;
    if input.trim().to_lowercase() == "y" {
        agents::delete_agent(name)?;
        println!("Agent '{}' deleted.", name);
    } else {
        println!("Cancelled.");
    }
    Ok(())
}

fn run_agent_briefing(name: &str, clear: bool) -> anyhow::Result<()> {
    if clear {
        if daemon::briefing::read_briefing(name).is_some() {
            daemon::briefing::clear_briefing(name);
            println!("Briefing for agent '{}' cleared.", name);
        } else {
            println!("No briefing found for agent '{}'.", name);
        }
        return Ok(());
    }
    match daemon::briefing::read_briefing(name) {
        Some(content) => {
            println!("\x1b[1mBriefing for {}\x1b[0m\n", name);
            println!("{}", content);
        }
        None => {
            println!("No briefing found for agent '{}'.", name);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{Cli, Commands};
    use clap::Parser;

    #[test]
    fn notify_subcommand_is_gone() {
        let err = match Cli::try_parse_from(["daemoneye", "notify", "activity", "%3", "0", "dev"]) {
            Ok(_) => panic!("notify must no longer parse"),
            Err(err) => err,
        };
        assert!(
            err.to_string().contains("unrecognized subcommand"),
            "expected a clap usage error, got: {}",
            err
        );
    }

    #[test]
    fn status_subcommand_still_parses() {
        let cli = Cli::try_parse_from(["daemoneye", "status"]).expect("status must still parse");
        assert!(
            matches!(cli.command, Commands::Status { all: false }),
            "plain status sets no --all"
        );
    }

    #[test]
    fn status_all_parses() {
        let cli =
            Cli::try_parse_from(["daemoneye", "status", "--all"]).expect("status --all must parse");
        let Commands::Status { all } = cli.command else {
            panic!("status --all is a Status command");
        };
        assert!(all, "--all sets the flag");
    }

    #[test]
    fn chat_takes_a_yolo_flag() {
        let cli = Cli::try_parse_from(["daemoneye", "chat", "--yolo"]).expect("--yolo parses");
        let Commands::Chat { resume, yolo } = cli.command else {
            panic!("chat --yolo is a Chat command");
        };
        assert!(yolo, "--yolo sets the flag");
        assert!(resume.is_none(), "--yolo alone does not resume");

        let cli = Cli::try_parse_from(["daemoneye", "chat"]).expect("plain chat parses");
        let Commands::Chat { resume, yolo } = cli.command else {
            panic!("chat is a Chat command");
        };
        assert!(!yolo, "the flag defaults off");
        assert!(resume.is_none(), "plain chat does not resume");

        let cli = Cli::try_parse_from(["daemoneye", "chat", "--yolo", "--resume", "abc123"])
            .expect("--yolo combines with --resume");
        let Commands::Chat { resume, yolo } = cli.command else {
            panic!("chat --yolo --resume is a Chat command");
        };
        assert!(yolo, "the flag survives --resume");
        assert_eq!(resume.as_deref(), Some("abc123"));
    }
}
