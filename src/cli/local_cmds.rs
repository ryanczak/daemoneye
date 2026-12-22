use anyhow::Result;

/// The `daemoneye schedule` subcommands.
#[derive(clap::Subcommand)]
pub enum SchedCommands {
    /// List all scheduled jobs
    List,
    /// Cancel a scheduled job by UUID
    Cancel { id: String },
    /// Permanently delete a scheduled job by UUID
    Delete { id: String },
    /// Change one script job's sandbox (`inherit`, `host` or a profile name)
    Set {
        /// Job id (or a unique prefix of it)
        id: String,
        /// New sandbox: `inherit`, `host` or a profile name
        #[arg(long)]
        sandbox: String,
    },
}

/// List all available roles from ~/.daemoneye/etc/prompts/ over the shared
/// `role_rows`: one line per role, its first non-empty line cut to 60
/// characters, the configured role marked.
pub fn run_prompts() -> Result<()> {
    use crate::config::prompts_dir;

    let dir = prompts_dir();
    let configured = crate::config::current().ai.role.clone();
    let rows = crate::config::role_rows(&configured);
    let entries: Vec<(String, String, String, String)> = rows
        .iter()
        .map(|r| {
            let preview: String = crate::config::role_text(&r.name)
                .unwrap_or_default()
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect();
            let kind = if r.built_in { "built-in" } else { "custom" };
            let mut marks = String::new();
            if let Some(state) = r.state {
                marks.push_str(&format!(" ({state})"));
            }
            if r.configured {
                marks.push_str(" (configured)");
            }
            (r.name.clone(), kind.to_string(), marks, preview)
        })
        .collect();

    if entries.is_empty() {
        println!("No prompts found in {}", dir.display());
        println!("Create a role file: {}/my-role.md", dir.display());
        return Ok(());
    }

    let name_width = entries
        .iter()
        .map(|(n, _, _, _)| n.len())
        .max()
        .unwrap_or(4)
        .max(4);
    println!("\x1b[1mAvailable prompts\x1b[0m  ({})", dir.display());
    println!();
    for (name, kind, marks, preview) in &entries {
        println!(
            "  \x1b[1m\x1b[96m{:<width$}\x1b[0m  {}{}  {}",
            name,
            kind,
            marks,
            preview,
            width = name_width
        );
    }
    println!();
    println!(
        "  Use \x1b[1m/prompt <name>\x1b[0m in chat to switch, or ask DaemonEye to set \
         ai.role for you."
    );
    Ok(())
}

/// List scripts in ~/.daemoneye/scripts/ (read directly, no daemon needed).
pub fn run_scripts() -> Result<()> {
    let scripts = crate::scripts::list_scripts()?;
    if scripts.is_empty() {
        let dir = crate::scripts::scripts_dir();
        println!("No scripts found in {}", dir.display());
        println!("Ask the AI to write a script, or place one there manually.");
        return Ok(());
    }
    let name_w = scripts
        .iter()
        .map(|s| s.name.len())
        .max()
        .unwrap_or(4)
        .max(4);
    println!(
        "\x1b[1mScripts\x1b[0m  ({})",
        crate::scripts::scripts_dir().display()
    );
    println!();
    for s in &scripts {
        println!(
            "  \x1b[1m\x1b[96m{:<width$}\x1b[0m  {} bytes",
            s.name,
            s.size,
            width = name_w
        );
    }
    println!();
    Ok(())
}

/// List scheduled jobs (reads schedules.json directly, no daemon needed).
pub fn run_sched_list() -> Result<()> {
    let path = crate::config::Config::schedules_path();
    let store = crate::scheduler::ScheduleStore::load_or_create(path)?;
    let jobs = store.list();
    if jobs.is_empty() {
        println!("No scheduled jobs.");
        return Ok(());
    }
    let name_w = jobs.iter().map(|j| j.name.len()).max().unwrap_or(4).max(4);
    println!("\x1b[1mScheduled Jobs\x1b[0m");
    println!();
    println!(
        "  {:<8}  {:<name_w$}  {:<16}  {:<12}  Next Run",
        "ID",
        "Name",
        "Schedule",
        "Status",
        name_w = name_w
    );
    println!(
        "  {}  {}  {}  {}  {}",
        "─".repeat(8),
        "─".repeat(name_w),
        "─".repeat(16),
        "─".repeat(12),
        "─".repeat(24)
    );
    for job in &jobs {
        let id_short = &job.id[..job.id.len().min(8)];
        let next = job
            .kind
            .next_run()
            .map(|t| t.format("%Y-%m-%d %H:%M").to_string())
            .unwrap_or_else(|| "—".to_string());
        println!(
            "  \x1b[96m{:<8}\x1b[0m  {:<name_w$}  {:<16}  {:<12}  {}",
            id_short,
            job.name,
            job.kind.describe(),
            job.status.describe(),
            next,
            name_w = name_w
        );
    }
    println!();
    Ok(())
}

/// Cancel a scheduled job by UUID prefix (reads/writes schedules.json directly).
pub fn run_sched_cancel(id: String) -> Result<()> {
    let path = crate::config::Config::schedules_path();
    let store = crate::scheduler::ScheduleStore::load_or_create(path)?;
    // Support prefix matching
    let jobs = store.list();
    let matched: Vec<&crate::scheduler::ScheduledJob> =
        jobs.iter().filter(|j| j.id.starts_with(&id)).collect();
    match matched.len() {
        0 => {
            eprintln!("No job found with ID starting with '{}'", id);
            std::process::exit(1);
        }
        1 => {
            let full_id = matched[0].id.clone();
            store.cancel(&full_id)?;
            println!("Cancelled job {} ({})", full_id, matched[0].name);
        }
        _ => {
            eprintln!(
                "Ambiguous ID prefix '{}' — matches {} jobs. Use more characters.",
                id,
                matched.len()
            );
            std::process::exit(1);
        }
    }
    Ok(())
}

/// Permanently delete a scheduled job by UUID prefix (reads/writes schedules.json directly).
pub fn run_sched_delete(id: String) -> Result<()> {
    let path = crate::config::Config::schedules_path();
    let store = crate::scheduler::ScheduleStore::load_or_create(path)?;
    // Support prefix matching
    let jobs = store.list();
    let matched: Vec<&crate::scheduler::ScheduledJob> =
        jobs.iter().filter(|j| j.id.starts_with(&id)).collect();
    match matched.len() {
        0 => {
            eprintln!("No job found with ID starting with '{}'", id);
            std::process::exit(1);
        }
        1 => {
            let full_id = matched[0].id.clone();
            store.delete(&full_id)?;
            println!("Permanently deleted job {} ({})", full_id, matched[0].name);
        }
        _ => {
            eprintln!(
                "Ambiguous ID prefix '{}' — matches {} jobs. Use more characters.",
                id,
                matched.len()
            );
            std::process::exit(1);
        }
    }
    Ok(())
}

/// Resolve a job-id prefix to the single scheduled job it names.
/// `Err` carries the same message `schedule cancel` prints: no match, or
/// more than one.
fn resolve_sched_prefix<'a>(
    jobs: &'a [crate::scheduler::ScheduledJob],
    id: &str,
) -> Result<&'a crate::scheduler::ScheduledJob, String> {
    let matched: Vec<&crate::scheduler::ScheduledJob> =
        jobs.iter().filter(|j| j.id.starts_with(id)).collect();
    match matched.len() {
        0 => Err(format!("No job found with ID starting with '{}'", id)),
        1 => Ok(matched[0]),
        _ => Err(format!(
            "Ambiguous ID prefix '{}' — matches {} jobs. Use more characters.",
            id,
            matched.len()
        )),
    }
}

/// The line `schedule set` prints on success, for either route. The short
/// id is cut by characters: an id from a hand-edited `schedules.json` may
/// be multibyte.
fn sched_set_line(job: &crate::scheduler::ScheduledJob, sandbox: &str) -> String {
    format!(
        "Job {} ({}): sandbox {} → {}",
        job.name,
        job.id.chars().take(8).collect::<String>(),
        job.sandbox.as_str(),
        sandbox
    )
}

/// The no-daemon path for `schedule set`: load `schedules.json`, resolve
/// the prefix, and apply the same sandbox rule the daemon uses via
/// `set_sandbox_reply`. Returns the success line, or the refusal text.
fn sched_set_without_daemon(id: &str, sandbox: &str) -> Result<String, String> {
    let path = crate::config::Config::schedules_path();
    let store = crate::scheduler::ScheduleStore::load_or_create(path)
        .map_err(|e| format!("Failed to load schedules: {}", e))?;
    let jobs = store.list();
    let job = resolve_sched_prefix(&jobs, id)?;
    let config = crate::config::current();
    let reply =
        crate::daemon::server::schedules::set_sandbox_reply(&store, &job.id, sandbox, &config);
    match reply {
        crate::ipc::Response::Ok => Ok(sched_set_line(job, sandbox)),
        crate::ipc::Response::Error(text) => Err(text),
        other => Err(format!("Unexpected daemon response: {:?}", other)),
    }
}

/// `daemoneye schedule set <id> --sandbox <value>`: change one script job's
/// sandbox. With a running daemon, via its `ScheduleSetSandbox` request; with
/// no daemon, by editing `schedules.json` directly. Under a live daemon the
/// file is never edited — the daemon holds the store in memory and would
/// overwrite the write.
pub async fn run_sched_set(id: String, sandbox: String) -> Result<()> {
    match crate::daemon::daemon_liveness().await {
        crate::daemon::DaemonLiveness::Running => {
            let store = crate::scheduler::ScheduleStore::load_or_create(
                crate::config::Config::schedules_path(),
            )?;
            let jobs = store.list();
            let job = match resolve_sched_prefix(&jobs, &id) {
                Ok(j) => j.clone(),
                Err(text) => {
                    eprintln!("{}", text);
                    std::process::exit(1);
                }
            };
            let reply = crate::cli::commands::ipc_client::request_once(
                crate::ipc::Request::ScheduleSetSandbox {
                    job_id: job.id.clone(),
                    sandbox: sandbox.clone(),
                },
            )
            .await?;
            match reply {
                crate::ipc::Response::Ok => {
                    println!("{}", sched_set_line(&job, &sandbox));
                    Ok(())
                }
                crate::ipc::Response::Error(text) => {
                    eprintln!("{}", text);
                    std::process::exit(1);
                }
                other => anyhow::bail!("Unexpected daemon response: {:?}", other),
            }
        }
        crate::daemon::DaemonLiveness::NotRunning => {
            match sched_set_without_daemon(&id, &sandbox) {
                Ok(line) => {
                    println!("{}", line);
                    Ok(())
                }
                Err(text) => {
                    eprintln!("{}", text);
                    std::process::exit(1);
                }
            }
        }
        state => anyhow::bail!(
            "The daemon is not answering ({state:?}); refusing to edit schedules.json \
             while it may be running. Stop the daemon, or retry once it answers."
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{ActionOn, ScheduleKind, ScheduledJob};

    fn script_job(name: &str) -> ScheduledJob {
        ScheduledJob::new(
            name.to_string(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("backup.sh".to_string()),
            None,
        )
    }

    #[test]
    fn sched_set_without_a_daemon_edits_the_store() {
        let (_guard, _dir) = crate::test_home();
        let store = crate::scheduler::ScheduleStore::load_or_create(
            crate::config::Config::schedules_path(),
        )
        .expect("load store");
        let id = store.add(script_job("nightly")).expect("add");
        let line = sched_set_without_daemon(&id[..8], "host").expect("set should succeed");
        assert!(
            line.contains("inherit → host"),
            "the success line names old and new sandbox: {line}"
        );
        let reloaded = crate::scheduler::ScheduleStore::load_or_create(
            crate::config::Config::schedules_path(),
        )
        .expect("reload store");
        let job = reloaded
            .list()
            .into_iter()
            .find(|j| j.id == id)
            .expect("job still present");
        assert_eq!(
            job.sandbox,
            crate::scheduler::JobSandbox::Host,
            "the reloaded store's job is Host"
        );
    }

    fn reload_store() -> crate::scheduler::ScheduleStore {
        crate::scheduler::ScheduleStore::load_or_create(crate::config::Config::schedules_path())
            .expect("reload store")
    }

    #[test]
    fn sched_set_refuses_an_ambiguous_prefix() {
        let (_guard, _dir) = crate::test_home();
        let store = reload_store();
        let first = store.add(script_job("nightly")).expect("add first");
        let mut second_job = script_job("nightly-two");
        second_job.id = first.chars().take(4).collect::<String>() + "-suffix";
        store.add(second_job).expect("add second");
        let prefix = first.chars().take(4).collect::<String>();
        let err = sched_set_without_daemon(&prefix, "host").expect_err("set should refuse");
        assert!(
            err.contains("Ambiguous"),
            "the refusal says the prefix is ambiguous: {err}"
        );
        let reloaded = reload_store();
        for j in reloaded.list() {
            assert_eq!(
                j.sandbox,
                crate::scheduler::JobSandbox::Inherit,
                "every job's sandbox is unchanged"
            );
        }
    }

    #[test]
    fn sched_set_refuses_an_unknown_prefix() {
        let (_guard, _dir) = crate::test_home();
        let store = reload_store();
        store.add(script_job("nightly")).expect("add");
        let err = sched_set_without_daemon("zzzzzzzz", "host").expect_err("set should refuse");
        assert!(
            err.contains("No job found"),
            "the refusal says no job matched: {err}"
        );
        let reloaded = reload_store();
        for j in reloaded.list() {
            assert_eq!(
                j.sandbox,
                crate::scheduler::JobSandbox::Inherit,
                "every job's sandbox is unchanged"
            );
        }
    }

    #[test]
    fn sched_set_refuses_a_ghost_job() {
        let (_guard, _dir) = crate::test_home();
        let store = reload_store();
        let mut job = script_job("watchdog");
        job.action = ActionOn::Ghost {
            runbook: "nightwatch".to_string(),
        };
        let id = store.add(job).expect("add");
        let err = sched_set_without_daemon(&id[..8], "host").expect_err("set should refuse");
        assert!(
            err.contains("not a script job"),
            "the refusal says the job is not a script: {err}"
        );
        let reloaded = reload_store();
        for j in reloaded.list() {
            assert_eq!(
                j.sandbox,
                crate::scheduler::JobSandbox::Inherit,
                "every job's sandbox is unchanged"
            );
        }
    }
}
