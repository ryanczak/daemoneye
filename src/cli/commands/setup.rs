//! `daemoneye setup` — initialize the `~/.daemoneye/` directory layout, copy the
//! binary into `bin/`, write the systemd user service file, and print the
//! tmux bind-key / shell-integration snippets.

use anyhow::Result;
use std::path::{Path, PathBuf};

use super::prompts::overwrite_notice;

fn print_directory_layout(dir: &Path) {
    println!("Initialised ~/.daemoneye/ layout:");
    println!(
        "  {}/etc/config.toml       ← the settings: ask DaemonEye in chat, or `daemoneye config`",
        dir.display()
    );
    println!(
        "  {}/etc/prompts/           ← system prompt files (.toml)",
        dir.display()
    );
    println!(
        "  {}/var/run/               ← socket, schedules, pane prefs",
        dir.display()
    );
    println!(
        "  {}/var/log/               ← daemon.log and per-pane capture logs",
        dir.display()
    );
    println!(
        "  {}/bin/                   ← place symlinks/wrappers here",
        dir.display()
    );
    println!(
        "  {}/scripts/               ← automation scripts",
        dir.display()
    );
    println!(
        "  {}/runbooks/              ← procedure runbooks",
        dir.display()
    );
    println!(
        "  {}/memory/                ← persistent AI memory",
        dir.display()
    );
    println!(
        "  {}/agents/               ← named agent configs",
        dir.display()
    );
    println!();
}

fn report_seeded_memories_and_agents(dir: &Path, overwrite_memory: bool) {
    let memory_dir = dir.join("memory");
    let seeded_knowledge = [
        "webhook-setup",
        "runbook-format",
        "runbook-ghost-template",
        "ghost-shell-guide",
        "scheduling-guide",
        "scripts-and-sudoers",
        "agent-runtime-layout",
        "config-reference",
    ];
    let seeded_session = ["unicode-decoration-pref"];
    if overwrite_memory {
        println!("Overwriting built-in memories:");
        match crate::config::overwrite_knowledge_memories() {
            Ok(()) => {
                for key in &seeded_knowledge {
                    println!("  knowledge/{}  ✓ (overwritten)", key);
                }
                for key in &seeded_session {
                    println!("  session/{}  ✓ (overwritten)", key);
                }
            }
            Err(e) => eprintln!("Warning: could not overwrite memories: {}", e),
        }
    } else {
        println!("Seeded memories (written once, preserved on upgrade):");
        for key in &seeded_knowledge {
            let exists = memory_dir
                .join("knowledge")
                .join(format!("{}.md", key))
                .exists();
            println!(
                "  knowledge/{}  {}",
                key,
                if exists { "✓" } else { "(missing)" }
            );
        }
        for key in &seeded_session {
            let exists = memory_dir
                .join("session")
                .join(format!("{}.md", key))
                .exists();
            println!(
                "  session/{}  {}",
                key,
                if exists { "✓" } else { "(missing)" }
            );
        }
    }
    println!();

    // Show seeded agent status.
    let seeded_agents = [
        (
            "architect",
            "opus",
            "Anthropic Opus — design reviews and planning",
        ),
        (
            "reviewer",
            "opus",
            "Anthropic Opus — independent review against the spec and the gates",
        ),
        (
            "factory-architect",
            "opus",
            "Anthropic Opus — factory role: drafts the next phase doc of a milestone",
        ),
        (
            "factory-reviewer",
            "openai",
            "OpenAI — factory role: reviews a factory commit against its phase doc",
        ),
        (
            "factory-executor",
            "executor",
            "Factory role: writes the code, the tests and the docs that a phase doc asks for",
        ),
    ];
    println!("Seeded agents (written once, preserved on upgrade):");
    for (name, model_key, description) in &seeded_agents {
        let exists = crate::agents::config_path(name).exists();
        println!(
            "  agents/{}  {}  [model: {}]",
            name,
            if exists { "✓" } else { "(missing)" },
            model_key,
        );
        if !exists {
            println!("    {}", description);
        }
    }
    println!();
    println!("  The seeded agents name models that have no [models.*] entry yet; each of");
    println!("  them runs on the default model until you add one. `daemoneye config check`");
    println!("  names the agents concerned. Ask DaemonEye in `daemoneye chat` to add a");
    println!("  model (it sets the key and reloads), or run");
    println!("  `daemoneye config set models.<name>.provider …` yourself.");
    println!();
}

fn write_systemd_service_and_print_hints(bin_dest: &Path) {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let systemd_dir = PathBuf::from(&home).join(".config/systemd/user");
    let service_path = systemd_dir.join("daemoneye.service");

    let service_content = "\
[Unit]
Description=DaemonEye Tmux Daemon
After=network.target

[Service]
Type=simple
# --console: don't fork; write logs to stdout so systemd/journald captures them.
ExecStart=%h/.daemoneye/bin/daemoneye daemon --console
ExecStop=%h/.daemoneye/bin/daemoneye stop
Restart=on-failure
RestartSec=5
Environment=\"PATH=%h/.daemoneye/bin:/usr/local/bin:/usr/bin:/bin\"

[Install]
WantedBy=default.target
";

    match std::fs::create_dir_all(&systemd_dir)
        .and_then(|_| std::fs::write(&service_path, service_content))
    {
        Ok(()) => {
            println!("Wrote {}", service_path.display());
            println!();
            println!("# Enable and start the daemon:");
            println!("systemctl --user daemon-reload");
            println!("systemctl --user enable --now daemoneye");
            println!();
            println!("# Check status and view logs:");
            println!("systemctl --user status daemoneye");
            println!("daemoneye logs");
        }
        Err(e) => {
            eprintln!("Warning: could not write service file: {}", e);
            eprintln!("You can install it manually:");
            eprintln!("  mkdir -p ~/.config/systemd/user");
            eprintln!("  cp daemoneye.service ~/.config/systemd/user/");
        }
    }

    let split_flag = "-v";
    let daemon_bin = bin_dest.to_string_lossy().into_owned();

    println!();
    println!("# Add this to your ~/.tmux.conf:");
    println!(
        "bind-key T split-window {} '{} chat'",
        split_flag, daemon_bin
    );
    println!();
    println!("# Then reload tmux config:");
    println!("tmux source-file ~/.tmux.conf");
    println!();
    println!("# If you already have a bind-key that uses the bare name 'daemoneye',");
    println!("# replace it with the full path above — the tmux session may not");
    println!("# inherit ~/.cargo/bin in its PATH.");
}

/// Run `daemoneye setup`.
///
/// - `overwrite_bin`    — copy the current executable to `~/.daemoneye/bin/daemoneye`
///   even if a copy already exists there.
/// - `overwrite_memory` — overwrite the built-in knowledge and session memory files with the
///   versions bundled in this binary.
/// - `overwrite_prompt` — overwrite the built-in role files
///   (`~/.daemoneye/etc/prompts/{daemoneye,sre}.md`) with the versions
///   bundled in this binary (implied by `--overwrite-all`).
pub fn run_setup(
    overwrite_bin: bool,
    overwrite_memory: bool,
    overwrite_prompt: bool,
) -> Result<()> {
    crate::config::Config::ensure_dirs()
        .map_err(|e| anyhow::anyhow!("Failed to initialise config directory: {}", e))?;

    let dir = crate::config::config_dir();
    print_directory_layout(&dir);
    report_seeded_memories_and_agents(&dir, overwrite_memory);

    let bin_dest = crate::config::bin_dir().join("daemoneye");
    let current_exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("daemoneye"));
    let bin_exists = bin_dest.exists();
    if !bin_exists || overwrite_bin {
        match std::fs::copy(&current_exe, &bin_dest) {
            Ok(_) => {
                if bin_exists {
                    println!("Updated binary → {}", bin_dest.display());
                } else {
                    println!("Copied binary → {}", bin_dest.display());
                }
            }
            Err(e) => eprintln!(
                "Warning: could not copy binary to {}: {}",
                bin_dest.display(),
                e
            ),
        }
    } else {
        println!(
            "Binary already installed at {} (use --overwrite-bin to update)",
            bin_dest.display()
        );
    }
    println!();

    if overwrite_prompt {
        for name in crate::config::roles::BUILTIN_ROLES {
            let path = crate::config::prompts_dir().join(format!("{name}.md"));
            if let Ok(user_copy) = std::fs::read_to_string(&path) {
                let record = std::fs::read_to_string(crate::config::role_seed_path(name)).ok();
                if let Some(notice) = overwrite_notice(
                    &path,
                    &user_copy,
                    crate::config::roles::builtin_role_of(name).unwrap_or_default(),
                    record.as_deref(),
                ) {
                    print!("{notice}");
                }
            }
        }
        match crate::config::overwrite_sre_prompt() {
            Ok(()) => println!(
                "Refreshed built-in roles → {}/etc/prompts/{{daemoneye,sre}}.md",
                dir.display()
            ),
            Err(e) => eprintln!("Warning: could not overwrite role prompts: {}", e),
        }
        println!();
    }

    write_systemd_service_and_print_hints(&bin_dest);
    Ok(())
}
