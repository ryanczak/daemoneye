//! The workspace check (M46 05b): the files outside `config.toml` that name
//! its entities — agents (`model`, `sandbox`), runbook frontmatter (`agent:`,
//! `hosts:`) and the prompt `[ai] prompt` names — checked against the loaded
//! config. A dangling reference the run time refuses (an agent's sandbox
//! profile, a runbook host) is an `Error`; one it silently falls back from
//! (a model, a runbook's agent, the prompt) is a `Warning` naming the
//! fallback, as is a sandbox profile nothing names. The report is logged at
//! start, carried in the reload reply and shown by `doctor`; it gates
//! nothing.

use crate::config::{Config, Diagnostic, KeyPath, Severity};

/// Every workspace diagnostic for `cfg`, agents first, then runbooks, the
/// prompt and the unused profiles. Reads the files under the current HOME;
/// a file that does not load is one `Error` and the walk carries on.
pub fn check_workspace(cfg: &Config) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let agents = agent_diagnostics(cfg, &mut out);
    runbook_diagnostics(cfg, &agents, &mut out);
    prompt_diagnostics(cfg, &mut out);
    unused_profile_diagnostics(cfg, &agents, &mut out);
    out
}

/// One loaded agent: its name and the profile it names.
struct AgentRefs {
    name: String,
    sandbox: Option<String>,
}

fn error(file: &str, path: KeyPath, message: String) -> Diagnostic {
    Diagnostic::new(Severity::Error, path, file, message)
}

fn warning(file: &str, path: KeyPath, message: String) -> Diagnostic {
    Diagnostic::new(Severity::Warning, path, file, message)
}

/// The agents' `model` and `sandbox` references; returns every agent that
/// loaded, for the runbook and unused-profile rules.
fn agent_diagnostics(cfg: &Config, out: &mut Vec<Diagnostic>) -> Vec<AgentRefs> {
    let infos = match crate::agents::list_agents() {
        Ok(infos) => infos,
        Err(e) => {
            out.push(error(
                &crate::agents::agents_dir().display().to_string(),
                KeyPath::new(),
                format!("the agents could not be listed: {e:#}"),
            ));
            return Vec::new();
        }
    };
    let mut agents = Vec::new();
    for info in infos {
        let file = crate::agents::agents_dir()
            .join(&info.name)
            .join("config.toml")
            .display()
            .to_string();
        let agent = match crate::agents::load_agent(&info.name) {
            Ok(agent) => agent,
            Err(e) => {
                out.push(error(
                    &file,
                    KeyPath::new(),
                    format!("agent {} does not load: {e:#}", info.name),
                ));
                continue;
            }
        };
        if let Some(model) = &agent.model
            && !cfg.models.contains_key(model)
        {
            out.push(warning(
                &file,
                KeyPath::new().key("model"),
                format!(
                    "agent {} names model {model}, which has no [models.{model}]; \
                     its runs use the default model",
                    agent.name
                ),
            ));
        }
        if let Some(profile) = &agent.sandbox
            && !cfg.sandbox.profile.contains_key(profile)
        {
            out.push(error(
                &file,
                KeyPath::new().key("sandbox"),
                format!(
                    "agent {} names sandbox profile {profile}, which has no \
                     [sandbox.profile.{profile}]; its ghost runs are refused",
                    agent.name
                ),
            ));
        }
        for skill in &agent.skills {
            skill_diagnostics(cfg, &[(file.clone(), skill.clone())], out, |file, skill| {
                format!(
                    "agent {} names skill {skill}, which is not installed or is \
                     invalid; the run time refuses the ghost that skill",
                    file.rsplit('/').next().unwrap_or(file)
                )
            });
        }
        agents.push(AgentRefs {
            name: agent.name,
            sandbox: agent.sandbox,
        });
    }
    agents
}

/// Each runbook's `agent:` and `hosts:` references.
fn runbook_diagnostics(cfg: &Config, agents: &[AgentRefs], out: &mut Vec<Diagnostic>) {
    let infos = match crate::runbook::list_runbooks() {
        Ok(infos) => infos,
        Err(e) => {
            out.push(error(
                &crate::runbook::runbooks_dir().display().to_string(),
                KeyPath::new(),
                format!("the runbooks could not be listed: {e:#}"),
            ));
            return;
        }
    };
    for info in infos {
        let file = crate::runbook::runbooks_dir()
            .join(format!("{}.md", info.name))
            .display()
            .to_string();
        let runbook = match crate::runbook::load_runbook(&info.name) {
            Ok(runbook) => runbook,
            Err(e) => {
                out.push(error(
                    &file,
                    KeyPath::new(),
                    format!("runbook {} does not load: {e:#}", info.name),
                ));
                continue;
            }
        };
        for skill in &runbook.ghost_config.skills {
            skill_diagnostics(cfg, &[(file.clone(), skill.clone())], out, |file, skill| {
                format!(
                    "runbook {} names skill {skill}, which is not installed or is \
                     invalid; the run time refuses the ghost that skill",
                    file.rsplit('/').next().unwrap_or(file)
                )
            });
        }
        if let Some(agent) = &runbook.ghost_config.agent
            && !agents.iter().any(|a| &a.name == agent)
        {
            out.push(warning(
                &file,
                KeyPath::new().key("agent"),
                format!(
                    "runbook {} names agent {agent}, which does not exist; its \
                     ghost runs use the runbook's own settings",
                    info.name
                ),
            ));
        }
        for host in &runbook.ghost_config.hosts {
            // The ghost host gate's names: `local` (any case) or a
            // configured `[hosts.<name>]`.
            if host.eq_ignore_ascii_case("local") || cfg.hosts.contains_key(host) {
                continue;
            }
            out.push(error(
                &file,
                KeyPath::new().key("hosts"),
                format!(
                    "runbook {} names host {host}, which has no [hosts.{host}]; \
                     its ghost is refused that host",
                    info.name
                ),
            ));
        }
    }
}

/// The skills' workspace diagnostics: every name in `named` that resolves to
/// no installed **valid** skill is an `Error`, because the run time refuses
/// it. Nothing is reported when skills are disabled.
fn skill_diagnostics(
    cfg: &Config,
    named: &[(String, String)],
    out: &mut Vec<Diagnostic>,
    describe: impl Fn(&str, &str) -> String,
) {
    if !cfg.skills.enabled {
        return;
    }
    let installed: std::collections::HashSet<String> =
        crate::skills::store::scan(&crate::config::skills_dir())
            .entries
            .iter()
            .filter(|e| e.is_valid())
            .map(|e| e.name.clone())
            .collect();
    for (file, skill) in named {
        if installed.contains(skill) {
            continue;
        }
        out.push(error(
            file,
            KeyPath::new().key("skills"),
            describe(file, skill),
        ));
    }
}

/// `[ai] prompt` must name a readable prompt file; a missing one falls back
/// to the built-in minimal prompt.
fn prompt_diagnostics(cfg: &Config, out: &mut Vec<Diagnostic>) {
    let name = &cfg.ai.prompt;
    let path = crate::config::prompts_dir().join(format!("{name}.toml"));
    let parses = std::fs::read_to_string(&path)
        .ok()
        .is_some_and(|text| toml::from_str::<crate::config::PromptDef>(&text).is_ok());
    if !parses {
        out.push(warning(
            "config.toml",
            KeyPath::new().key("ai").key("prompt"),
            format!(
                "[ai] prompt names {name}, but {} is missing or not a prompt \
                 file; the daemon falls back to the built-in minimal prompt",
                path.display()
            ),
        ));
    }
}

/// With the sandbox enabled, a profile no agent, no host and no
/// `script_profile` names is a `Warning`.
fn unused_profile_diagnostics(cfg: &Config, agents: &[AgentRefs], out: &mut Vec<Diagnostic>) {
    if !cfg.sandbox.enabled {
        return;
    }
    for profile in cfg.sandbox.profile.keys() {
        let named = agents.iter().any(|a| a.sandbox.as_ref() == Some(profile))
            || cfg
                .hosts
                .values()
                .any(|h| h.sandbox_profile.as_ref() == Some(profile))
            || cfg.sandbox.script_profile.as_ref() == Some(profile);
        if !named {
            out.push(Diagnostic::new(
                Severity::Warning,
                KeyPath::new().key("sandbox").key("profile").key(profile),
                "config.toml",
                format!(
                    "[sandbox.profile.{profile}] is named by no agent (`sandbox = \
                     \"{profile}\"`), no host and not script_profile, so nothing \
                     uses it"
                ),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(path: std::path::PathBuf, text: &str) {
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("mkdir");
        std::fs::write(path, text).expect("write");
    }

    /// A fresh test HOME with no agents: the seeded agents name models the
    /// test configs do not define.
    fn no_agents() {
        let dir = crate::agents::agents_dir();
        if dir.exists() {
            std::fs::remove_dir_all(&dir).expect("remove the seeded agents");
        }
    }

    fn agent(name: &str, extra: &str) {
        write(
            crate::agents::agents_dir().join(name).join("config.toml"),
            &format!("name = \"{name}\"\n{extra}"),
        );
    }

    fn runbook(name: &str, frontmatter: &str) {
        write(
            crate::runbook::runbooks_dir().join(format!("{name}.md")),
            &format!("---\n{frontmatter}---\n# Runbook: {name}\n\n## Alert Criteria\n- x\n"),
        );
    }

    fn config(text: &str) -> Config {
        toml::from_str(text).expect("the test config parses")
    }

    fn of(diags: &[Diagnostic], severity: Severity) -> Vec<&Diagnostic> {
        diags.iter().filter(|d| d.severity == severity).collect()
    }

    const BASE: &str = "[models.default]\nprovider = \"anthropic\"\n";

    #[test]
    fn workspace_check_agent_dangling_model_and_profile() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("lost", "model = \"nope\"\nsandbox = \"gone\"\n");
        agent("fine", "model = \"default\"\nsandbox = \"web\"\n");
        let cfg = config(&format!("{BASE}[sandbox.profile.web]\n"));

        let diags = check_workspace(&cfg);
        assert_eq!(diags.len(), 2, "two dangling references: {diags:#?}");
        let errs = of(&diags, Severity::Error);
        assert_eq!(
            errs.len(),
            1,
            "the profile is refused at run time: {diags:#?}"
        );
        assert_eq!(errs[0].path.to_string(), "sandbox");
        assert!(errs[0].message.contains("lost") && errs[0].message.contains("gone"));
        let warns = of(&diags, Severity::Warning);
        assert_eq!(warns[0].path.to_string(), "model");
        assert!(warns[0].message.contains("lost") && warns[0].message.contains("nope"));
        assert!(
            warns[0].message.contains("default model"),
            "names the fallback"
        );
    }

    #[test]
    fn workspace_check_runbook_dangling_agent_and_host() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("real", "");
        runbook("broken", "agent: ghost-agent\nhosts: [web01]\n");
        runbook("sound", "agent: real\nhosts: [db01, local]\n");
        let cfg = config(&format!("{BASE}[hosts.db01]\nssh = \"me@db01\"\n"));

        let diags = check_workspace(&cfg);
        assert_eq!(diags.len(), 2, "one per dangling reference: {diags:#?}");
        assert!(diags.iter().all(|d| d.message.contains("broken")));
        let errs = of(&diags, Severity::Error);
        assert_eq!(errs.len(), 1, "the host is refused at run time: {diags:#?}");
        assert_eq!(errs[0].path.to_string(), "hosts");
        assert!(errs[0].message.contains("web01"));
        let warns = of(&diags, Severity::Warning);
        assert_eq!(warns[0].path.to_string(), "agent");
        assert!(warns[0].message.contains("ghost-agent"));
    }

    #[test]
    fn workspace_check_missing_prompt() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let diags = check_workspace(&config(&format!("{BASE}[ai]\nprompt = \"nope\"\n")));
        assert_eq!(diags.len(), 1, "{diags:#?}");
        assert_eq!(
            diags[0].severity,
            Severity::Warning,
            "the prompt falls back"
        );
        assert_eq!(diags[0].path.to_string(), "ai.prompt");
        assert!(diags[0].message.contains("nope") && diags[0].message.contains("built-in"));

        // The seeded `sre` prompt resolves.
        let diags = check_workspace(&config(BASE));
        assert!(diags.is_empty(), "{diags:#?}");
    }

    #[test]
    fn workspace_check_unused_profile_warns() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let enabled = format!("{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\n");
        let warnings = |cfg: &Config| -> Vec<String> {
            of(&check_workspace(cfg), Severity::Warning)
                .iter()
                .map(|d| d.path.to_string())
                .collect()
        };
        assert_eq!(warnings(&config(&enabled)), ["sandbox.profile.web"]);

        agent("researcher", "sandbox = \"web\"\n");
        assert!(warnings(&config(&enabled)).is_empty(), "an agent names it");

        no_agents();
        let disabled = format!("{BASE}[sandbox.profile.web]\n");
        assert!(
            warnings(&config(&disabled)).is_empty(),
            "no warning with the sandbox disabled"
        );
    }

    #[test]
    fn workspace_check_clean_workspace_is_silent() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("researcher", "model = \"default\"\nsandbox = \"web\"\n");
        runbook("check", "agent: researcher\nhosts: [db01]\n");
        let cfg = config(&format!(
            "{BASE}[hosts.db01]\nssh = \"me@db01\"\n\
             [sandbox]\nenabled = true\n[sandbox.profile.web]\n"
        ));
        let diags = check_workspace(&cfg);
        assert!(diags.is_empty(), "every reference resolves: {diags:#?}");
    }

    /// Install a valid skill named `name` under the test HOME's skills dir.
    fn install_skill(name: &str) {
        write(
            crate::config::skills_dir().join(name).join("SKILL.md"),
            &format!("---\nname: {name}\ndescription: The {name} skill.\n---\n\nBody.\n"),
        );
    }

    #[test]
    fn workspace_check_flags_a_runbook_skill_that_is_not_installed() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        install_skill("real");
        runbook("good-skills", "skills: [real]\n");
        runbook("bad-skills", "skills: [ghost-skill, real]\n");
        let cfg = config(BASE);

        let diags = check_workspace(&cfg);
        assert_eq!(diags.len(), 1, "{diags:#?}");
        assert_eq!(diags[0].severity, Severity::Error, "a run time refusal");
        assert_eq!(diags[0].path.to_string(), "skills");
        assert!(
            diags[0].message.contains("bad-skills"),
            "names the runbook: {diags:#?}"
        );
        assert!(
            diags[0].message.contains("ghost-skill"),
            "names the skill: {diags:#?}"
        );
        assert!(
            diags[0].message.contains("refuses"),
            "says the run time refuses it: {diags:#?}"
        );
    }

    #[test]
    fn workspace_check_flags_an_agent_skill_that_is_not_installed() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        install_skill("real");
        agent("planner", "skills = [\"agent-skill\", \"real\"]\n");
        let cfg = config(BASE);

        let diags = check_workspace(&cfg);
        assert_eq!(diags.len(), 1, "{diags:#?}");
        assert_eq!(diags[0].severity, Severity::Error);
        assert_eq!(diags[0].path.to_string(), "skills");
        assert!(
            diags[0].file.contains("planner"),
            "names the agent: {diags:#?}"
        );
        assert!(
            diags[0].message.contains("agent-skill"),
            "names the missing skill: {diags:#?}"
        );

        // An installed skill resolves: no diagnostic.
        no_agents();
        agent("planner", "skills = [\"real\"]\n");
        let diags = check_workspace(&cfg);
        assert!(diags.is_empty(), "{diags:#?}");
    }

    #[test]
    fn workspace_check_skills_report_nothing_when_skills_are_disabled() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("planner", "skills = [\"missing-one\"]\n");
        runbook("bad-skills", "skills: [missing-too]\n");
        let disabled = format!("{BASE}[skills]\nenabled = false\n");
        let diags = check_workspace(&config(&disabled));
        assert!(diags.is_empty(), "{diags:#?}");
    }
}
