use anyhow::{Context, Result};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use super::load::*;
use super::prompt_seed::{SeedState, seed_state};
use super::schema::config_schema;
use super::types::Config;

/// Best-effort: set `path` to `mode`. Logs and continues on failure so an
/// unsupported filesystem never breaks startup. Never touches the target of a
/// symlink (callers only pass paths resolved by `file_type().is_dir()/is_file()`).
fn set_private_mode(path: &Path, mode: u32) {
    if let Err(e) = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)) {
        log::warn!("Failed to set {:o} on {}: {}", mode, path.display(), e);
    }
}

impl Config {
    /// Ensure the config directory tree and default files exist.
    pub fn ensure_dirs() -> Result<()> {
        let dir = config_dir();
        std::fs::create_dir_all(&dir)?;
        // Make everything under ~/.daemoneye private up front: dirs 0700,
        // files 0600.  This both fixes up trees created by older versions
        // (default umask 022 ⇒ world-readable config with API keys, session
        // transcripts, logs, and memory indexes) and protects files written
        // after this point by the restrictive umask in main().
        lockdown_permissions(&dir);
        // FHS-inspired subtree
        std::fs::create_dir_all(etc_dir())?;
        std::fs::create_dir_all(var_run_dir())?;
        std::fs::create_dir_all(var_log_dir())?;
        std::fs::create_dir_all(pipe_log_dir())?;
        std::fs::create_dir_all(pane_logs_dir())?;
        std::fs::create_dir_all(shells_dir())?;
        std::fs::create_dir_all(shell_logs_dir())?;
        std::fs::create_dir_all(ssh_dir())?;
        std::fs::create_dir_all(var_index_dir())?;
        std::fs::create_dir_all(bin_dir())?;
        // Daemon-managed persistent data
        let pd = prompts_dir();
        std::fs::create_dir_all(&pd)?;
        std::fs::create_dir_all(sessions_dir())?;
        std::fs::create_dir_all(runs_dir())?;
        // User-managed top-level directories
        std::fs::create_dir_all(scripts_dir())?;
        std::fs::create_dir_all(runbooks_dir())?;
        // The daemon's sbx kits dir. Its own mixins are written when missing
        // or stale, and a user customises a sandbox with a mixin kit of
        // their own alongside them.
        let kits = kits_dir();
        std::fs::create_dir_all(&kits)?;
        std::fs::create_dir_all(skills_dir())?;
        for (name, text) in [
            (super::DAEMON_KIT, DAEMONEYE_KIT_YAML),
            (super::FACTORY_KIT, FACTORY_KIT_YAML),
        ] {
            let kit_path = kits.join(name).join("kit.yaml");
            std::fs::create_dir_all(kits.join(name))?;
            if std::fs::read_to_string(&kit_path).unwrap_or_default() == text {
                continue;
            }
            let word = if kit_path.exists() {
                "restoring"
            } else {
                "seeding"
            };
            log::info!("{word} the daemon-owned sbx mixin {}", kit_path.display());
            std::fs::write(&kit_path, text)?;
        }

        let cfg_path = etc_dir().join("config.toml");
        if !cfg_path.exists() {
            std::fs::write(&cfg_path, include_str!("../../assets/etc/config.toml"))?;
        }

        // The schema file is daemon-owned and derived: a user edit is
        // overwritten, and an upgraded binary refreshes it at its next
        // start.
        let schema_path = config_schema_path();
        let schema = serde_json::to_string_pretty(config_schema())? + "\n";
        let seeded_schema = std::fs::read_to_string(&schema_path).unwrap_or_default();
        if seeded_schema != schema {
            if !schema_path.exists() {
                log::info!("seeding the config schema at {}", schema_path.display());
            } else {
                log::info!(
                    "restoring the daemon-owned config schema at {}",
                    schema_path.display()
                );
            }
            std::fs::write(&schema_path, schema)?;
        }

        // The built-in role files, upgraded when an unmodified copy is
        // stale and kept when the user edited it (see `sync_role_prompts`).
        sync_role_prompts()?;

        // Seed built-in knowledge memories if they don't already exist.
        // User edits are preserved — we only write on first run.
        seed_knowledge_memory("webhook-setup", WEBHOOK_SETUP_MEMORY)?;
        seed_knowledge_memory("runbook-format", RUNBOOK_FORMAT_MEMORY)?;
        seed_knowledge_memory("runbook-ghost-template", RUNBOOK_GHOST_TEMPLATE_MEMORY)?;
        seed_knowledge_memory("ghost-shell-guide", GHOST_SHELL_GUIDE_MEMORY)?;
        seed_knowledge_memory("scheduling-guide", SCHEDULING_GUIDE_MEMORY)?;
        seed_knowledge_memory("scripts-and-sudoers", SCRIPTS_AND_SUDOERS_MEMORY)?;
        seed_knowledge_memory("agent-runtime-layout", AGENT_RUNTIME_LAYOUT_MEMORY)?;
        seed_knowledge_memory("config-reference", CONFIG_REFERENCE_MEMORY)?;

        // Seed built-in session memories if they don't already exist.
        seed_session_memory("unicode-decoration-pref", UNICODE_DECORATION_PREF_MEMORY)?;

        // Seed example named agents if they don't already exist.
        seed_agent("architect", AGENT_ARCHITECT)?;
        seed_agent("reviewer", AGENT_REVIEWER)?;
        seed_agent("factory-architect", AGENT_FACTORY_ARCHITECT)?;
        seed_agent("factory-reviewer", AGENT_FACTORY_REVIEWER)?;
        seed_agent("factory-executor", AGENT_FACTORY_EXECUTOR)?;

        Ok(())
    }
}

/// Make every directory under `root` 0700 and every file 0600 (owner-execute
/// preserved for files that were already owner-executable, i.e. scripts which
/// must remain runnable via `execve`). Symlinks are skipped so we never chmod
/// through them, and neither the group nor other bit survives.
pub fn lockdown_permissions(root: &Path) {
    fn private_file_mode(path: &Path) -> u32 {
        // 0o100 == S_IXUSR (owner-execute). Keep it if already set so scripts
        // stay runnable; drop group/other entirely.
        0o600
            | (std::fs::metadata(path)
                .map(|m| m.permissions().mode() & 0o100)
                .unwrap_or(0))
    }
    fn walk(dir: &Path) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in rd.flatten() {
            let Ok(ft) = entry.file_type() else { continue };
            let path = entry.path();
            if ft.is_symlink() {
                // Never traverse nor chmod through a symlink.
                continue;
            }
            if ft.is_dir() {
                set_private_mode(&path, 0o700);
                walk(&path);
            } else if ft.is_file() {
                set_private_mode(&path, private_file_mode(&path));
            }
            // Other types (sockets, fifos) are left alone — the socket's mode
            // is managed by the daemon (and peer-auth now guards it).
        }
    }
    set_private_mode(root, 0o700);
    walk(root);
}

/// Write a knowledge memory file only if it does not already exist.
fn seed_knowledge_memory(key: &str, content: &str) -> Result<()> {
    seed_memory_inner("knowledge", key, content, false)
}

/// Write a session memory file only if it does not already exist.
fn seed_session_memory(key: &str, content: &str) -> Result<()> {
    seed_memory_inner("session", key, content, false)
}

/// Write a memory file into the given subdirectory, optionally overwriting.
fn seed_memory_inner(subdir: &str, key: &str, content: &str, force: bool) -> Result<()> {
    let dir = config_dir().join("memory").join(subdir);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("{}.md", key));
    if force || !path.exists() {
        std::fs::write(&path, content)
            .with_context(|| format!("seeding {} memory '{}'", subdir, key))?;
    }
    Ok(())
}

/// Write a named agent config only if it does not already exist.
///
/// The agent directory is created if absent. An existing config is never overwritten
/// so user edits are preserved across upgrades.
pub fn seed_agent(name: &str, content: &str) -> Result<()> {
    let dir = super::agent_dir(name);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating agent dir for '{}'", name))?;
    let path = dir.join("config.toml");
    if !path.exists() {
        std::fs::write(&path, content)
            .with_context(|| format!("seeding agent config '{}'", name))?;
    }
    Ok(())
}

/// Re-seed all built-in memory files (knowledge + session), overwriting existing ones.
/// Called by `daemoneye setup --overwrite-memory`.
pub fn overwrite_knowledge_memories() -> Result<()> {
    seed_memory_inner("knowledge", "webhook-setup", WEBHOOK_SETUP_MEMORY, true)?;
    seed_memory_inner("knowledge", "runbook-format", RUNBOOK_FORMAT_MEMORY, true)?;
    seed_memory_inner(
        "knowledge",
        "runbook-ghost-template",
        RUNBOOK_GHOST_TEMPLATE_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "knowledge",
        "ghost-shell-guide",
        GHOST_SHELL_GUIDE_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "knowledge",
        "scheduling-guide",
        SCHEDULING_GUIDE_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "knowledge",
        "scripts-and-sudoers",
        SCRIPTS_AND_SUDOERS_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "knowledge",
        "agent-runtime-layout",
        AGENT_RUNTIME_LAYOUT_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "knowledge",
        "config-reference",
        CONFIG_REFERENCE_MEMORY,
        true,
    )?;
    seed_memory_inner(
        "session",
        "unicode-decoration-pref",
        UNICODE_DECORATION_PREF_MEMORY,
        true,
    )?;
    Ok(())
}

/// Overwrite the built-in role files regardless of whether they already
/// exist. Called by `daemoneye setup --overwrite-all`.
pub fn overwrite_sre_prompt() -> Result<()> {
    for name in crate::config::roles::BUILTIN_ROLES {
        overwrite_role(name)?;
    }
    Ok(())
}

fn role_path(name: &str) -> PathBuf {
    prompts_dir().join(format!("{name}.md"))
}

/// `~/.daemoneye/etc/prompts/.<name>.md.seed` — the lowercase hex SHA-256
/// of the built-in text the role file was written from.
pub fn role_seed_path(name: &str) -> PathBuf {
    prompts_dir().join(format!(".{name}.md.seed"))
}

/// Write the seed record for the role file at `path`, hashing the
/// built-in text (not the file — they are the same by every caller's
/// invariant).
fn write_role_seed_record(name: &str, path: &Path) -> Result<()> {
    let builtin = builtin_text(name)?;
    let record = crate::config::prompt_seed::sha256_hex(builtin.as_bytes());
    std::fs::write(role_seed_path(name), record)
        .with_context(|| format!("writing the seed record for {}", path.display()))
}

/// The compiled-in text of a role in `BUILTIN_ROLES`; an error, never a
/// panic, for a name that has none (`every_builtin_role_has_text` pins it).
fn builtin_text(name: &str) -> Result<&'static str> {
    crate::config::roles::builtin_role_of(name)
        .ok_or_else(|| anyhow::anyhow!("the built-in role '{name}' has no text"))
}

fn overwrite_role(name: &str) -> Result<()> {
    let builtin = builtin_text(name)?;
    let path = role_path(name);
    std::fs::write(&path, builtin)
        .with_context(|| format!("overwriting the '{name}' role at {}", path.display()))?;
    write_role_seed_record(name, &path)
}

/// Put a built-in role's file back to its shipped text and renew its seed
/// record, through the same path the seeding uses (`delete_role` on a
/// modified built-in). An error for a name that is not a built-in.
pub fn restore_builtin_role(name: &str) -> Result<()> {
    overwrite_role(name)
}

/// Bring the on-disk role files in line with the built-ins, the way a
/// package manager treats a config file: a missing copy is written with its
/// seed record, an identical copy is adopted (its record written if
/// missing), an unmodified stale copy is upgraded, and a modified or
/// unrecorded copy is left alone (`daemoneye prompts diff` names it).
fn sync_role_prompts() -> Result<()> {
    for name in crate::config::roles::BUILTIN_ROLES {
        sync_role(name)?;
    }
    Ok(())
}

fn sync_role(name: &str) -> Result<()> {
    let builtin = builtin_text(name)?;
    let path = role_path(name);
    let on_disk = std::fs::read_to_string(&path).ok();
    let record = std::fs::read_to_string(role_seed_path(name)).ok();
    match seed_state(on_disk.as_deref(), record.as_deref(), builtin) {
        SeedState::Missing => {
            std::fs::write(&path, builtin)
                .with_context(|| format!("seeding the '{name}' role at {}", path.display()))?;
            write_role_seed_record(name, &path)
        }
        SeedState::Current => {
            let expected = crate::config::prompt_seed::sha256_hex(builtin.as_bytes());
            if record.as_deref().map(str::trim) != Some(expected.as_str()) {
                write_role_seed_record(name, &path)?;
            }
            Ok(())
        }
        SeedState::Stale => {
            log::info!("upgraded the unmodified seeded role at {}", path.display());
            std::fs::write(&path, builtin)
                .with_context(|| format!("upgrading the '{name}' role at {}", path.display()))?;
            write_role_seed_record(name, &path)
        }
        SeedState::Modified | SeedState::Unrecorded => Ok(()),
    }
}

// ---------------------------------------------------------------------------
// Seeded sbx kit (written to ~/.daemoneye/kits/daemoneye/kit.yaml by ensure_dirs)
// ---------------------------------------------------------------------------

/// The daemon's sbx mixin, verbatim from `assets/kits/daemoneye/kit.yaml`.
pub const DAEMONEYE_KIT_YAML: &str = include_str!("../../assets/kits/daemoneye/kit.yaml");

/// The factory's sbx mixin, verbatim from `assets/kits/daemoneye-factory/kit.yaml`.
pub const FACTORY_KIT_YAML: &str = include_str!("../../assets/kits/daemoneye-factory/kit.yaml");

// ---------------------------------------------------------------------------
// Seeded knowledge memories (written to ~/.daemoneye/memory/knowledge/ on first run)
// ---------------------------------------------------------------------------

pub(crate) const WEBHOOK_SETUP_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/webhook-setup.md");
pub(crate) const RUNBOOK_FORMAT_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/runbook-format.md");
pub(crate) const RUNBOOK_GHOST_TEMPLATE_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/runbook-ghost-template.md");
pub(crate) const GHOST_SHELL_GUIDE_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/ghost-shell-guide.md");
pub(crate) const SCHEDULING_GUIDE_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/scheduling-guide.md");
pub(crate) const SCRIPTS_AND_SUDOERS_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/scripts-and-sudoers.md");
pub(crate) const AGENT_RUNTIME_LAYOUT_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/agent-runtime-layout.md");
pub(crate) const CONFIG_REFERENCE_MEMORY: &str =
    include_str!("../../assets/memory/knowledge/config-reference.md");

// ---------------------------------------------------------------------------
// Seeded session memories (written to ~/.daemoneye/memory/session/ on first run)
// ---------------------------------------------------------------------------

const UNICODE_DECORATION_PREF_MEMORY: &str =
    include_str!("../../assets/memory/session/unicode-decoration-pref.md");

// ---------------------------------------------------------------------------
// Seeded named agents (written to ~/.daemoneye/agents/<name>/config.toml on first run)
// ---------------------------------------------------------------------------

const AGENT_ARCHITECT: &str = include_str!("../../assets/agents/architect/config.toml");
const AGENT_REVIEWER: &str = include_str!("../../assets/agents/reviewer/config.toml");
const AGENT_FACTORY_ARCHITECT: &str =
    include_str!("../../assets/agents/factory-architect/config.toml");
const AGENT_FACTORY_REVIEWER: &str =
    include_str!("../../assets/agents/factory-reviewer/config.toml");
const AGENT_FACTORY_EXECUTOR: &str =
    include_str!("../../assets/agents/factory-executor/config.toml");

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Severity;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    /// The starter config's first line is the editor schema pointer, it
    /// parses with no diagnostic at all, and it carries only the
    /// `[models.default]` block.
    #[test]
    fn starter_config_is_clean() {
        let starter = include_str!("../../assets/etc/config.toml");
        assert_eq!(
            starter.lines().next(),
            Some("#:schema ./config.schema.json"),
            "the first line must be the editor's schema pointer"
        );

        let check = crate::config::check_config_text(Path::new("config.toml"), starter);
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .collect();
        let warnings: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .collect();
        assert!(errors.is_empty(), "errors: {errors:#?}");
        assert!(warnings.is_empty(), "warnings: {warnings:#?}");

        let cfg = check.config.expect("a clean starter parses to a Config");
        assert_eq!(
            cfg.models.len(),
            1,
            "the starter configures exactly one model: {:?}",
            cfg.models
        );
        assert!(
            cfg.models.contains_key("default"),
            "the model table is named `default`: {:?}",
            cfg.models
        );
    }

    /// `ensure_dirs` seeds exactly the five example agents, `architect`,
    /// `reviewer`, `factory-architect`, `factory-reviewer` and
    /// `factory-executor`, each of which parses as an agent config.
    #[test]
    fn ensure_dirs_seeds_the_agents() {
        let (guard, dir) = crate::test_home();
        let _keep = (guard, dir);
        let agents = crate::config::config_dir().join("agents");
        let mut names: Vec<String> = std::fs::read_dir(&agents)
            .expect("read the agents directory")
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        assert_eq!(
            names,
            [
                "architect",
                "factory-architect",
                "factory-executor",
                "factory-reviewer",
                "reviewer"
            ],
            "the seeded agents"
        );
        for name in &names {
            let text = std::fs::read_to_string(agents.join(name).join("config.toml"))
                .expect("read a seeded agent");
            let cfg: crate::agents::AgentConfig =
                toml::from_str(&text).expect("a seeded agent parses");
            assert_eq!(&cfg.name, name, "the agent names itself");
            crate::agents::validate_agent_name(&cfg.name).expect("a valid agent name");
        }
    }

    /// `ensure_dirs` writes `etc/config.schema.json` when absent or stale,
    /// restores it after an overwrite, and never touches `etc/config.toml`.
    #[test]
    fn ensure_dirs_writes_the_config_schema() {
        let (guard, dir) = crate::test_home();
        let _keep = (guard, dir);
        let schema_path = crate::config::config_schema_path();
        let config_path = crate::config::config_dir().join("etc/config.toml");

        assert!(
            schema_path.exists(),
            "test_home() ran ensure_dirs, which seeds the schema"
        );
        let seeded = std::fs::read_to_string(&schema_path).expect("read the seeded schema");
        let expected = serde_json::to_string_pretty(crate::config::config_schema())
            .expect("schema renders")
            + "\n";
        assert_eq!(
            seeded, expected,
            "the seeded schema is config_schema(), pretty-printed"
        );

        let config_before = std::fs::read_to_string(&config_path).expect("read the seeded config");

        std::fs::write(&schema_path, "{}").expect("clobber the schema");
        crate::config::Config::ensure_dirs().expect("ensure_dirs restores the schema");
        let restored = std::fs::read_to_string(&schema_path).expect("read the restored schema");
        assert_eq!(
            restored, expected,
            "a user edit to the daemon-owned schema is overwritten"
        );

        assert_eq!(
            std::fs::read_to_string(&config_path).expect("read the config again"),
            config_before,
            "the user's config.toml is byte-for-byte unchanged"
        );
    }

    /// `config-reference` seeds like the other knowledge memories and is
    /// rewritten by `--overwrite-memory`: `ensure_dirs` writes it when it is
    /// absent, never touching user edits; `overwrite_knowledge_memories`
    /// replaces it with the version bundled in the binary.
    #[test]
    fn config_reference_is_seeded_and_overwritten() {
        let (guard, dir) = crate::test_home();
        let _keep = (guard, dir);
        let path = crate::config::config_dir().join("memory/knowledge/config-reference.md");

        std::fs::remove_file(&path).expect("ensure_dirs seeded the memory");
        assert!(
            !path.exists(),
            "the pre-existence check needs the memory gone, not just unread"
        );

        crate::config::Config::ensure_dirs().expect("ensure_dirs seeds the missing memory");
        let seeded = std::fs::read_to_string(&path).expect("read the seeded memory");
        assert_eq!(
            seeded, CONFIG_REFERENCE_MEMORY,
            "the seeded copy is the compiled-in asset"
        );
        std::fs::write(&path, "stale\n").expect("mark the seeded copy stale");

        // A user edit survives: ensure_dirs is a first-run write.
        crate::config::Config::ensure_dirs().expect("ensure_dirs again");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read after the second ensure_dirs"),
            "stale\n",
            "ensure_dirs must never clobber an existing memory, seeded or not"
        );

        crate::config::overwrite_knowledge_memories().expect("overwrite includes config-reference");
        assert_eq!(
            std::fs::read_to_string(&path).expect("read the overwritten memory"),
            CONFIG_REFERENCE_MEMORY,
            "--overwrite-memory must replace the memory with the bundled asset"
        );
    }

    fn temp_root(tag: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("de-lock-{}-{}", std::process::id(), tag));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        p
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode()
    }

    #[test]
    fn lockdown_private_tree() {
        let root = temp_root("tree");
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("file.txt"), "x").unwrap();
        std::fs::write(root.join("script.sh"), "#!/bin/bash\necho hi").unwrap();
        std::fs::set_permissions(
            root.join("script.sh"),
            std::fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        std::fs::write(root.join("sub").join("nested.txt"), "y").unwrap();
        std::os::unix::fs::symlink(root.join("file.txt"), root.join("link.txt")).unwrap();

        lockdown_permissions(&root);

        assert_eq!(mode(&root) & 0o777, 0o700);
        assert_eq!(mode(&root.join("sub")) & 0o777, 0o700);
        assert_eq!(mode(&root.join("file.txt")) & 0o777, 0o600);
        assert_eq!(mode(&root.join("sub/nested.txt")) & 0o777, 0o600);
        // owner-exec preserved for scripts, group/other stripped
        assert_eq!(mode(&root.join("script.sh")) & 0o777, 0o700);
        // plain file unaffected by the owner-exec preservation
        assert_eq!(mode(&root.join("file.txt")) & 0o777, 0o600);
        // symlink was skipped: it still links to file.txt and the target was
        // not modified by traversal
        assert!(
            std::fs::symlink_metadata(root.join("link.txt"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(mode(&root.join("link.txt")) & 0o777, 0o600); // target mode

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
mod kit_seed_tests {
    use super::*;

    #[test]
    fn ensure_dirs_keeps_the_factory_kit() {
        let (_guard, home) = crate::test_home();
        let path = home
            .path()
            .join(".daemoneye/kits/daemoneye-factory/kit.yaml");
        assert_eq!(
            std::fs::read_to_string(&path).expect("seeded"),
            FACTORY_KIT_YAML
        );
        std::fs::write(&path, "edited").expect("write");
        Config::ensure_dirs().expect("ensure_dirs");
        assert_eq!(
            std::fs::read_to_string(&path).expect("restored"),
            FACTORY_KIT_YAML
        );
    }

    #[test]
    fn ensure_dirs_writes_the_daemoneye_kit() {
        // test_home holds the HOME lock and seeds the tree; hold both for
        // the whole body.
        let (_guard, home) = crate::test_home();
        let path = home.path().join(".daemoneye/kits/daemoneye/kit.yaml");
        std::fs::remove_file(&path).expect("test_home's ensure_dirs seeded the kit");

        Config::ensure_dirs().expect("ensure_dirs seeds the kit");

        let got = std::fs::read_to_string(&path).expect("the seeded kit.yaml");
        assert_eq!(got, DAEMONEYE_KIT_YAML, "the file is the built-in mixin");
    }

    #[test]
    fn ensure_dirs_restores_an_edited_daemoneye_kit() {
        let (_guard, home) = crate::test_home();
        let path = home.path().join(".daemoneye/kits/daemoneye/kit.yaml");
        std::fs::write(&path, "displayName: tampered\n").expect("user edit");

        Config::ensure_dirs().expect("ensure_dirs restores it");

        let got = std::fs::read_to_string(&path).expect("the restored kit.yaml");
        assert_eq!(
            got, DAEMONEYE_KIT_YAML,
            "the daemon-owned file is rewritten"
        );
    }
}
