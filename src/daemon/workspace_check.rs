//! The workspace check (M46 05b): the files outside `config.toml` that name
//! its entities — agents (`model`, `sandbox`), runbook frontmatter (`agent:`,
//! `hosts:`) and the role `[ai] role` names — checked against the loaded
//! config. A dangling reference the run time refuses (an agent's sandbox
//! profile, a runbook host, the model of a factory role) is an `Error`; one it
//! silently falls back from (another agent's model, a runbook's agent, the
//! prompt) is a `Warning` naming the fallback, as is a sandbox profile nothing
//! names. The report is logged at
//! start, carried in the reload reply and shown by `doctor`; it gates
//! nothing.

use crate::config::{Config, Diagnostic, KeyPath, SandboxNetwork, Severity};
use crate::daemon::executor::sbx_lifecycle::profile_for;
use crate::daemon::scheduled::{ScriptPlacement, script_job_placement};
use crate::scheduler::{ActionOn, JobStatus};

/// Every workspace diagnostic for `cfg`, agents first, then runbooks, the
/// prompt and the `host` profile. Reads the files under the current HOME;
/// a file that does not load is one `Error` and the walk carries on.
pub fn check_workspace(cfg: &Config) -> Vec<Diagnostic> {
    let mut out = Vec::new();
    let agents = agent_diagnostics(cfg, &mut out);
    runbook_diagnostics(cfg, &agents, &mut out);
    prompt_diagnostics(cfg, &mut out);
    host_profile_diagnostics(cfg, &mut out);
    no_network_job_diagnostics(cfg, &mut out);
    out
}

/// One loaded agent: its name.
struct AgentRefs {
    name: String,
}

fn error(file: &str, path: KeyPath, message: String) -> Diagnostic {
    Diagnostic::new(Severity::Error, path, file, message)
}

fn warning(file: &str, path: KeyPath, message: String) -> Diagnostic {
    Diagnostic::new(Severity::Warning, path, file, message)
}

/// The agents' `model` and `sandbox` references; returns every agent that
/// loaded, for the runbook rules.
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
            // A factory run takes no other model in its place.
            let roles = &cfg.factory.roles;
            let in_factory = [&roles.architect, &roles.reviewer].contains(&&info.name)
                || (cfg.factory.executor.native && roles.executor == info.name);
            let configured = cfg.factory != crate::config::FactoryConfig::default();
            let (report, effect): (fn(&str, KeyPath, String) -> Diagnostic, _) = match (
                in_factory, configured,
            ) {
                (true, true) => (error, "no factory run starts without it"),
                (true, false) => (
                    warning,
                    "no factory run starts without it, and its ghost runs use the default model",
                ),
                (false, _) => (warning, "its runs use the default model"),
            };
            out.push(report(
                &file,
                KeyPath::new().key("model"),
                format!(
                    "agent {} names model {model}, which has no [models.{model}]; {effect}",
                    agent.name
                ),
            ));
        }
        if let Some(profile) = &agent.sandbox
            && profile != super::executor::ghost_sandbox::HOST_PROFILE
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
        agents.push(AgentRefs { name: agent.name });
    }
    agents
}

/// Each runbook's `agent:`, `hosts:` and `profile:` references.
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
            // The ghost host gate's names: a local spelling (any case) or a
            // configured `[hosts.<name>]`.
            if crate::host::HostId::is_local_spelling(host) || cfg.hosts.contains_key(host) {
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
        if let Some(profile) = &runbook.ghost_config.sandbox_profile
            && profile != super::executor::ghost_sandbox::HOST_PROFILE
            && !cfg.sandbox.profile.contains_key(profile)
        {
            out.push(error(
                &file,
                KeyPath::new().key("profile"),
                format!(
                    "runbook {} names sandbox profile {profile}, which has no \
                     [sandbox.profile.{profile}]; its ghost runs are refused",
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

/// `[ai] role` must name a role with text; one without falls back to the
/// `daemoneye` role (see `config::roles::system_prompt`).
fn prompt_diagnostics(cfg: &Config, out: &mut Vec<Diagnostic>) {
    let name = &cfg.ai.role;
    if crate::config::role_text(name).is_none() {
        out.push(warning(
            "config.toml",
            KeyPath::new().key("ai").key("role"),
            format!(
                "[ai] role names '{name}', which has no role text (no \
                 etc/prompts/{name}.md and no built-in); the daemon falls \
                 back to the daemoneye role"
            ),
        ));
    }
}

/// With the sandbox enabled, a profile named `host` is always a `Warning`:
/// `host` means an unsandboxed ghost on the daemon host, never a configured
/// profile. Any other profile is usable by `open_shell(sandbox)`,
/// `run_sandbox` and `/sandbox` even when nothing else names it, so it is
/// not reported.
fn host_profile_diagnostics(cfg: &Config, out: &mut Vec<Diagnostic>) {
    use super::executor::ghost_sandbox::HOST_PROFILE;
    if !cfg.sandbox.enabled {
        return;
    }
    for profile in cfg.sandbox.profile.keys() {
        if profile == HOST_PROFILE {
            out.push(Diagnostic::new(
                Severity::Warning,
                KeyPath::new().key("sandbox").key("profile").key(profile),
                "config.toml",
                format!(
                    "[sandbox.profile.{profile}] is never used: `host` means a \
                     ghost runs unsandboxed on the daemon host, for a runbook's \
                     `profile:`, an agent's `sandbox` and a job's `sandbox`, so \
                     no sandbox is created from it"
                ),
            ));
            continue;
        }
    }
}
/// With the sandbox enabled, every non-cancelled script job whose sandbox
/// profile has no network is a `Warning` naming the fix. A missing
/// `schedules.json` says nothing; one that does not parse gets a single
/// `Warning` and the rest of the check carries on.
fn no_network_job_diagnostics(cfg: &Config, out: &mut Vec<Diagnostic>) {
    if !cfg.sandbox.enabled {
        return;
    }
    let path = Config::schedules_path();
    let file = path.display().to_string();
    if !path.exists() {
        return;
    }
    let jobs = match std::fs::read_to_string(&path)
        .map_err(|e| e.to_string())
        .and_then(|text| {
            serde_json::from_str::<Vec<crate::scheduler::ScheduledJob>>(&text)
                .map_err(|e| e.to_string())
        }) {
        Ok(jobs) => jobs,
        Err(e) => {
            out.push(Diagnostic::new(
                Severity::Warning,
                KeyPath::new(),
                &file,
                format!("{file} does not parse as a schedules store: {e}"),
            ));
            return;
        }
    };
    for job in jobs {
        if !matches!(job.action, ActionOn::Script(_)) || job.status == JobStatus::Cancelled {
            continue;
        }
        let ScriptPlacement::Sandbox(name) = script_job_placement(&job.sandbox, cfg) else {
            continue;
        };
        // The lookup takes the job's own profile name (`None` = the
        // default); the display string is only for the message.
        if profile_for(&cfg.sandbox, name.as_deref()).network != SandboxNetwork::None {
            continue;
        }
        let (profile_name, configured) = match name {
            Some(name) => {
                let configured = cfg.sandbox.profile.contains_key(&name);
                (name, configured)
            }
            None => ("the default sandbox".to_string(), true),
        };
        // `schedules.json` is user-editable: an id is not known to be ASCII,
        // so it is cut by characters, never by bytes.
        let id8: String = job.id.chars().take(8).collect();
        let configured_note = if configured {
            String::new()
        } else {
            format!(" (not configured; {profile_name} falls back to the default)")
        };
        out.push(
            Diagnostic::new(
                Severity::Warning,
                KeyPath::new(),
                &file,
                format!(
                    "script job \"{}\" ({id8}) runs in {profile_name}{configured_note}, \
                     which has no network, so it fails if it needs egress",
                    job.name
                ),
            )
            .hint(&format!(
                "run `daemoneye schedule set {id8} --sandbox host`, or give \
                 {profile_name} a network (`network = {{ proxy = {{ allow = [...] }} }}`)"
            )),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::{JobSandbox, ScheduleKind, ScheduleStore, ScheduledJob};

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
    fn a_host_profile_is_not_a_dangling_reference() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("keeper", "model = \"default\"\nsandbox = \"host\"\n");
        runbook("host-runbook", "agent: keeper\nprofile: host\n");
        let cfg = config(&format!("{BASE}[sandbox]\nenabled = true\n"));

        let diags = check_workspace(&cfg);
        assert!(
            of(&diags, Severity::Error).is_empty(),
            "host is a keyword, not a dangling profile: {diags:#?}"
        );
    }

    #[test]
    fn a_profile_named_host_is_never_used() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        runbook("host-runbook", "profile: host\n");
        let cfg = config(&format!(
            "{BASE}[sandbox]\nenabled = true\n[sandbox.profile.host]\n"
        ));

        let diags = check_workspace(&cfg);
        let warns = of(&diags, Severity::Warning);
        assert_eq!(
            warns.len(),
            1,
            "a configured host profile is warned even though the runbook names it: {diags:#?}"
        );
        assert!(
            warns[0].path.to_string().ends_with("host"),
            "the path names the profile: {}",
            warns[0].path
        );
        assert!(
            warns[0].message.contains("never used") && warns[0].message.contains("unsandboxed"),
            "the message says host means unsandboxed and the profile is never used: {}",
            warns[0].message
        );
    }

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
    fn a_factory_role_without_its_model_has_no_default() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        agent("factory-architect", "model = \"nope\"\n");
        agent("mine", "model = \"nope\"\n");
        for (factory, severity) in [
            ("", Severity::Warning),
            ("[factory]\nmax_assists = 2\n", Severity::Error),
            ("[factory.roles]\nreviewer = \"mine\"\n", Severity::Error),
            (
                "[factory.roles]\nexecutor = \"mine\"\n[factory.executor]\nnative = true\n",
                Severity::Error,
            ),
        ] {
            let diags = check_workspace(&config(&format!("{BASE}{factory}")));
            let about = |name: &str| {
                let named = |d: &&Diagnostic| d.message.contains(&format!("agent {name} "));
                diags.iter().find(named).expect("a diagnostic")
            };
            let role = about("factory-architect");
            assert_eq!(role.severity, severity, "{factory}");
            assert!(role.message.contains("no factory run starts"), "{role:?}");
            let mine = about("mine");
            let as_role = factory.contains("mine");
            assert_eq!(mine.severity == Severity::Error, as_role, "{mine:?}");
            assert_eq!(mine.message.contains("no factory run starts"), as_role);
        }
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
        let diags = check_workspace(&config(&format!("{BASE}[ai]\nrole = \"nope\"\n")));
        assert_eq!(diags.len(), 1, "{diags:#?}");
        assert_eq!(
            diags[0].severity,
            Severity::Warning,
            "the prompt falls back"
        );
        assert_eq!(diags[0].path.to_string(), "ai.role");
        assert!(diags[0].message.contains("nope") && diags[0].message.contains("built-in"));

        // The seeded `sre` prompt resolves.
        let diags = check_workspace(&config(BASE));
        assert!(diags.is_empty(), "{diags:#?}");
    }

    #[test]
    fn a_profile_named_by_nothing_is_not_reported() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let enabled = format!("{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\n");
        assert!(
            of(&check_workspace(&config(&enabled)), Severity::Warning).is_empty(),
            "any configured profile is usable by open_shell(sandbox), run_sandbox \
             and /sandbox, so nothing reports it"
        );
    }

    #[test]
    fn runbook_profile_naming_no_profile_is_an_error() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        runbook("fitted", "profile: nope\n");
        let cfg = config(BASE);

        let diags = check_workspace(&cfg);
        let errs = of(&diags, Severity::Error);
        assert_eq!(errs.len(), 1, "the dangling profile is refused: {diags:#?}");
        assert!(
            errs[0].path.to_string().ends_with("profile"),
            "the key path ends in profile: {}",
            errs[0].path
        );
        assert!(
            errs[0].message.contains("nope"),
            "the message names the profile: {}",
            errs[0].message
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

    /// Add a scheduled job with the given name and sandbox to the store.
    fn add_job(name: &str, sandbox: JobSandbox) -> String {
        let store =
            ScheduleStore::load_or_create(Config::schedules_path()).expect("the store loads");
        let mut job = ScheduledJob::new(
            name.into(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("backup.sh".into()),
            None,
        );
        job.sandbox = sandbox;
        store.add(job).expect("the job is added")
    }

    fn sandbox_cfg() -> Config {
        config(&format!(
            "{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\nnetwork = \
             {{ proxy = {{ allow = [\"example.com\"] }} }}\n"
        ))
    }

    fn schedule_warnings(diags: &[Diagnostic]) -> Vec<&Diagnostic> {
        of(diags, Severity::Warning)
            .into_iter()
            .filter(|d| d.file.contains("schedules.json"))
            .collect()
    }

    #[test]
    fn workspace_warns_on_a_no_network_job() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let cfg = sandbox_cfg();
        let id = add_job("nightly", JobSandbox::Inherit);

        let diags = check_workspace(&cfg);
        let warns = schedule_warnings(&diags);
        assert_eq!(warns.len(), 1, "exactly one schedules warning: {diags:#?}");
        assert!(warns[0].message.contains("nightly"), "{:#?}", warns[0]);
        assert!(
            warns[0].message.contains(&id[..8]),
            "names the job's id: {:#?}",
            warns[0]
        );
        assert!(
            warns[0].message.contains("the default sandbox"),
            "the job inherits, so it lands on the default profile: {:#?}",
            warns[0]
        );
        assert!(warns[0].message.contains("no network"), "{:#?}", warns[0]);
        assert!(
            warns[0]
                .hint
                .as_deref()
                .is_some_and(|h| h.contains("schedule set")),
            "names the fix: {:#?}",
            warns[0]
        );
    }

    #[test]
    fn workspace_is_quiet_for_a_host_job() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        add_job("nightly", JobSandbox::Host);

        let diags = check_workspace(&sandbox_cfg());
        assert!(
            schedule_warnings(&diags).is_empty(),
            "a host job needs no egress: {diags:#?}"
        );
    }

    #[test]
    fn workspace_is_quiet_with_the_sandbox_disabled() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        add_job("nightly", JobSandbox::Inherit);

        let diags = check_workspace(&config(BASE));
        assert!(
            schedule_warnings(&diags).is_empty(),
            "jobs run on the host with the sandbox disabled: {diags:#?}"
        );
    }

    #[test]
    fn workspace_is_quiet_for_a_proxy_profile() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        add_job("nightly", JobSandbox::Profile("web".into()));

        let diags = check_workspace(&sandbox_cfg());
        assert!(
            schedule_warnings(&diags).is_empty(),
            "a profile with network has egress: {diags:#?}"
        );
    }

    #[test]
    fn workspace_skips_a_cancelled_job() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let id = add_job("nightly", JobSandbox::Inherit);
        let store =
            ScheduleStore::load_or_create(Config::schedules_path()).expect("the store loads");
        store.cancel(&id).expect("the job is cancelled");

        let diags = check_workspace(&sandbox_cfg());
        assert!(
            schedule_warnings(&diags).is_empty(),
            "a cancelled job never runs: {diags:#?}"
        );
    }

    #[test]
    fn workspace_names_an_unconfigured_job_profile() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        add_job("nightly", JobSandbox::Profile("ghost".into()));

        let diags = check_workspace(&sandbox_cfg());
        let warns = schedule_warnings(&diags);
        assert_eq!(warns.len(), 1, "the job still has no egress: {diags:#?}");
        assert!(
            warns[0].message.contains("ghost") && warns[0].message.contains("not configured"),
            "{:#?}",
            warns[0]
        );
    }

    #[test]
    fn workspace_counts_a_job_profile_as_used() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        add_job("nightly", JobSandbox::Profile("web".into()));

        let cfg = config(&format!(
            "{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\n"
        ));
        let diags = check_workspace(&cfg);
        assert!(
            !of(&diags, Severity::Warning)
                .iter()
                .any(|d| d.message.contains("unused")),
            "a scheduled job uses the profile, and no unused-profile rule fires: {diags:#?}"
        );
    }

    #[test]
    fn workspace_survives_a_multibyte_job_id() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        // A hand-edited store: the id is not ASCII, so a byte cut at 8 would
        // land inside a character and panic the check (and the daemon's start).
        let mut job = ScheduledJob::new(
            "uni".into(),
            ScheduleKind::Once {
                at: chrono::Utc::now(),
            },
            ActionOn::Script("u.sh".into()),
            None,
        );
        job.id = "aéééé".to_string();
        write(
            Config::schedules_path(),
            &serde_json::to_string(&vec![job]).expect("the job serialises"),
        );

        let diags = check_workspace(&sandbox_cfg());
        let warned = schedule_warnings(&diags);
        assert_eq!(warned.len(), 1, "{diags:#?}");
        assert!(
            warned[0].message.contains("aéééé"),
            "the short id is the whole id, cut by characters: {diags:#?}"
        );
    }

    #[test]
    fn workspace_warns_once_on_an_unparseable_schedules_file() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        write(Config::schedules_path(), "this is not json");

        let cfg = config(&format!(
            "{BASE}[sandbox]\nenabled = true\n[sandbox.profile.web]\nnetwork = \
             {{ proxy = {{ allow = [\"example.com\"] }} }}\n[sandbox.profile.host]\n"
        ));
        let diags = check_workspace(&cfg);
        assert_eq!(schedule_warnings(&diags).len(), 1, "{diags:#?}");
        assert!(
            of(&diags, Severity::Warning)
                .iter()
                .any(|d| d.message.contains("never used")),
            "the other rules still report: {diags:#?}"
        );
    }

    #[test]
    fn workspace_check_leaves_a_missing_schedules_file_absent() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        assert!(!Config::schedules_path().exists());

        let diags = check_workspace(&sandbox_cfg());
        assert!(
            schedule_warnings(&diags).is_empty(),
            "no jobs, no warning: {diags:#?}"
        );
        assert!(
            !Config::schedules_path().exists(),
            "the check must not create the store"
        );
    }

    #[test]
    fn workspace_stays_quiet_for_a_modified_prompt() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let path = crate::config::prompts_dir().join("sre.md");
        std::fs::write(&path, "the user's edits\n").expect("write an edited copy");
        let cfg = config(&format!("{BASE}[ai]\nrole = \"sre\"\n"));

        let diags = check_workspace(&cfg);
        let warns = of(&diags, Severity::Warning);
        assert_eq!(
            warns.len(),
            0,
            "the sre.toml seed warning is gone; a modified role file is kept silently: {diags:#?}"
        );
    }

    #[test]
    fn workspace_is_quiet_for_an_unmodified_prompt() {
        let (_home, _dir) = crate::test_home();
        no_agents();
        let cfg = config(BASE);
        assert_eq!(cfg.ai.role, "daemoneye");
        assert!(
            check_workspace(&cfg).is_empty(),
            "the default role has text: no warning"
        );

        // A name with neither a file nor a built-in warns that the daemon
        // falls back to the daemoneye role.
        let cfg = config(&format!("{BASE}[ai]\nrole = \"no-such-role\"\n"));
        let diags = check_workspace(&cfg);
        assert!(
            diags.iter().any(|d| {
                d.severity == Severity::Warning
                    && d.message.contains("no-such-role")
                    && d.message.contains("daemoneye")
            }),
            "an unknown role warns with the fallback: {diags:#?}"
        );
    }
}
