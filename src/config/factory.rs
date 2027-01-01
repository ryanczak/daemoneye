//! Config section: `[factory]`. The daemon-wide factory settings — where run
//! worktrees go, the run limits, the role agent names and the sandbox
//! placement.

use serde::{Deserialize, Serialize};

use super::Config;
use super::diagnostic::{Diagnostic, KeyPath, Severity};

/// Factory settings (`[factory]`). Daemon-wide: one factory per daemon, its
/// runs across all configured repos.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FactoryConfig {
    /// Where run worktrees go: `<workspace_root>/<repo>/<run>`. A leading
    /// `~/` is the user's home. Default: `"~/src/daemoneye-factory"`.
    #[serde(default = "default_workspace_root")]
    pub workspace_root: String,
    /// How many factory runs may execute at once; further starts wait.
    /// Default: 1.
    #[serde(default = "default_max_concurrent_runs")]
    pub max_concurrent_runs: usize,
    /// The spend cap per run, in USD: a run that reaches it parks for a
    /// person. 0 means no cap. Default: 5.
    #[serde(default = "default_cost_cap_usd")]
    pub cost_cap_usd: f64,
    /// Escalation round trips a phase may take before the run parks.
    /// Default: 3.
    #[serde(default = "default_max_assists")]
    pub max_assists: usize,
    /// Model turns one step of the architect or the reviewer may take before
    /// the run parks. Default: 200.
    #[serde(default = "default_max_step_turns")]
    pub max_step_turns: usize,
    /// The role agents (`[factory.roles]`).
    #[serde(default)]
    pub roles: FactoryRoles,
    /// The executor's step (`[factory.executor]`).
    #[serde(default)]
    pub executor: FactoryExecutor,
    /// The sandbox placement (`[factory.sandboxes]`).
    #[serde(default)]
    pub sandboxes: FactorySandboxes,
}

fn default_workspace_root() -> String {
    "~/src/daemoneye-factory".to_string()
}

fn default_max_concurrent_runs() -> usize {
    1
}

/// About ten times the dearest of the runs measured at M54's close.
fn default_cost_cap_usd() -> f64 {
    5.0
}

fn default_max_assists() -> usize {
    3
}

fn default_max_step_turns() -> usize {
    200
}

impl Default for FactoryConfig {
    fn default() -> Self {
        Self {
            workspace_root: default_workspace_root(),
            max_concurrent_runs: default_max_concurrent_runs(),
            cost_cap_usd: default_cost_cap_usd(),
            max_assists: default_max_assists(),
            max_step_turns: default_max_step_turns(),
            roles: FactoryRoles::default(),
            executor: FactoryExecutor::default(),
            sandboxes: FactorySandboxes::default(),
        }
    }
}

impl FactoryConfig {
    /// The cap a run has, or `None` for no cap.
    pub fn cost_cap(&self) -> Option<f64> {
        (self.cost_cap_usd > 0.0).then_some(self.cost_cap_usd)
    }

    /// `workspace_root` with a leading `~/` replaced by `home`. An absolute
    /// path is unchanged; anything else is taken as relative to `home`'s
    /// current directory convention is not applied — the path is returned
    /// as-is.
    pub fn workspace_root_against(&self, home: &std::path::Path) -> std::path::PathBuf {
        match self.workspace_root.strip_prefix("~/") {
            Some(rest) => home.join(rest),
            None => std::path::PathBuf::from(&self.workspace_root),
        }
    }
}

/// The executor's step (`[factory.executor]`).
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FactoryExecutor {
    /// Whether DaemonEye itself is the executor, as the agent that
    /// `factory.roles.executor` names. Off, rexyMCP is. Not finished yet, so
    /// leave it off. Default: false.
    #[serde(default)]
    pub native: bool,
    /// Model turns DaemonEye's executor may take for a phase before the
    /// architect looks at it. Default: 1200.
    #[serde(default = "default_executor_turns")]
    pub max_turns: usize,
    /// Replies in a row that change no file but the phase doc, until the step
    /// ends and the architect looks at it. The executor is told at half of
    /// them. Replies that only run the checks do not count: 45 of those end it
    /// too. 0 turns both off.
    /// Default: 100.
    #[serde(default = "default_stall_replies")]
    pub stall_replies: usize,
    /// Whether the executor, and an architect who takes a phase over, may work
    /// without a sandbox: on the daemon's host, as its user, with nobody asked
    /// before a command. Only read while `[sandbox] enabled` is off, when no
    /// run starts without it. Default: false.
    #[serde(default)]
    pub allow_host: bool,
}

fn default_executor_turns() -> usize {
    1200
}

fn default_stall_replies() -> usize {
    100
}

impl Default for FactoryExecutor {
    fn default() -> Self {
        Self {
            native: false,
            max_turns: default_executor_turns(),
            stall_replies: default_stall_replies(),
            allow_host: false,
        }
    }
}

/// What a person is told when the code is written without a sandbox.
pub const WORKS_ON_HOST: &str = "the executor's commands run on this host as you, with no sandbox \
     ([factory.executor] allow_host)";

/// Whether the commands of those who write code run on this host. An error
/// says that they may not, and what a person can do.
pub fn code_is_written_on_host(cfg: &Config) -> Result<bool, String> {
    if cfg.sandbox.enabled {
        return Ok(false);
    }
    if cfg.factory.executor.allow_host {
        return Ok(true);
    }
    Err(
        "[sandbox] is off, and the executor's commands need one: turn it on with [sandbox] \
         enabled = true, or let them run on this host as you with [factory.executor] \
         allow_host = true"
            .to_string(),
    )
}

/// The factory's role agents (`[factory.roles]`). The default agents are
/// seeded; a start refuses a name that has none.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FactoryRoles {
    /// The agent name the architect role runs as. Default:
    /// `"factory-architect"`.
    #[serde(default = "default_architect")]
    pub architect: String,
    /// The agent name the reviewer role runs as. Default:
    /// `"factory-reviewer"`.
    #[serde(default = "default_reviewer")]
    pub reviewer: String,
    /// The agent name the executor role runs as. Default:
    /// `"factory-executor"`. Used while `factory.executor.native` is on.
    #[serde(default = "default_executor")]
    pub executor: String,
    /// The `[models.<name>]` entry the rexyMCP executor runs on. Unset: the
    /// repository's own `rexymcp.toml` names the model. Must name an OpenAI-compatible
    /// provider (`openai`, `ollama` or `lmstudio`).
    #[serde(default)]
    pub executor_model: Option<String>,
}

fn default_architect() -> String {
    "factory-architect".to_string()
}

fn default_reviewer() -> String {
    "factory-reviewer".to_string()
}

fn default_executor() -> String {
    "factory-executor".to_string()
}

impl Default for FactoryRoles {
    fn default() -> Self {
        Self {
            architect: default_architect(),
            reviewer: default_reviewer(),
            executor: default_executor(),
            executor_model: None,
        }
    }
}

/// Where factory runs place their sandboxes (`[factory.sandboxes]`). The
/// local and cloud limits are independent: zero local with many cloud is a
/// valid configuration.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct FactorySandboxes {
    /// The `[sandbox.profile.<name>]` a factory run's local sandbox is
    /// created from. Default: `"factory"`, which needs no definition: the
    /// built-in one has Rust, the package registries and 8 GiB. Used only while `[sandbox]
    /// enabled` is on and `local` is above zero.
    #[serde(default = "default_local_profile")]
    pub local_profile: String,
    /// How many local sandboxes factory runs may hold at once. Default: 2.
    #[serde(default = "default_local")]
    pub local: usize,
    /// The `[sandbox.profile.<name>]` a factory run's cloud sandbox is
    /// created from. A cloud profile is a profile with a `cloud` table.
    /// Required when `cloud` is above zero.
    #[serde(default)]
    pub cloud_profile: Option<String>,
    /// How many cloud sandboxes factory runs may hold at once. Default: 0.
    #[serde(default = "default_cloud")]
    pub cloud: usize,
    /// The most disk space of each of a repository's three build caches, such as
    /// `"40GiB"`. A local sandbox of a factory run has its cache at
    /// `/cache`, so that a build is not from the beginning each time. It
    /// is `.cache/<repository>-<hash>/checks` or
    /// `…/executor` or `…/architect` under `workspace_root`, and is emptied
    /// before a sandbox opens when it holds more. `"0B"` means no cache.
    /// Default: `"40GiB"`.
    #[serde(default = "default_cache_max")]
    pub cache_max: super::ByteSize,
}

fn default_local_profile() -> String {
    "factory".to_string()
}

fn default_local() -> usize {
    2
}

fn default_cloud() -> usize {
    0
}

fn default_cache_max() -> super::ByteSize {
    super::ByteSize::from_bytes(40 << 30)
}

impl Default for FactorySandboxes {
    fn default() -> Self {
        Self {
            local_profile: default_local_profile(),
            local: default_local(),
            cloud_profile: None,
            cloud: default_cloud(),
            cache_max: default_cache_max(),
        }
    }
}

/// Every `[factory]` diagnostic: the impossible limits, the executor model
/// that names no OpenAI-compatible entry, the cloud placement with no cloud
/// profile, and the dangling local profile (a warning). Each names its
/// dotted key, as the other load diagnostics do.
pub fn factory_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let factory = &cfg.factory;
    let mut out = Vec::new();
    if factory.max_concurrent_runs == 0 {
        out.push(pathed(
            Severity::Error,
            KeyPath::new().key("factory").key("max_concurrent_runs"),
            file,
            text,
            "max_concurrent_runs = 0 — a factory needs at least one run at a time".to_string(),
        ));
    }
    let cap = factory.cost_cap_usd;
    if !cap.is_finite() || cap < 0.0 {
        out.push(pathed(
            Severity::Error,
            KeyPath::new().key("factory").key("cost_cap_usd"),
            file,
            text,
            format!("cost_cap_usd = {cap} — set one above 0, or 0 for no cap"),
        ));
    }
    if factory.max_step_turns == 0 {
        out.push(pathed(
            Severity::Error,
            KeyPath::new().key("factory").key("max_step_turns"),
            file,
            text,
            "max_step_turns = 0 — a role step needs at least one model turn".to_string(),
        ));
    }
    if factory.executor.max_turns == 0 {
        out.push(pathed(
            Severity::Error,
            KeyPath::new()
                .key("factory")
                .key("executor")
                .key("max_turns"),
            file,
            text,
            "max_turns = 0 — the executor needs at least one model turn".to_string(),
        ));
    }
    out.extend(executor_model_diagnostics(cfg, file, text));
    out.extend(sandbox_diagnostics(cfg, file, text));
    out
}

/// The `factory.roles.executor_model` diagnostics: the name must resolve to
/// a `[models.*]` entry whose provider speaks the OpenAI-compatible API.
fn executor_model_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let Some(name) = &cfg.factory.roles.executor_model else {
        return Vec::new();
    };
    let path = KeyPath::new()
        .key("factory")
        .key("roles")
        .key("executor_model");
    let Some(entry) = cfg.models.get(name) else {
        return vec![pathed(
            Severity::Error,
            path,
            file,
            text,
            format!("executor_model `{name}` names no [models.{name}] entry"),
        )];
    };
    if matches!(
        entry.provider,
        crate::config::ModelProvider::Anthropic | crate::config::ModelProvider::Gemini
    ) {
        return vec![pathed(
            Severity::Error,
            path,
            file,
            text,
            format!(
                "executor_model `{name}` uses provider {}, which rexyMCP cannot \
                 speak — use an OpenAI-compatible one (openai, ollama or lmstudio)",
                entry.provider.name()
            ),
        )];
    }
    Vec::new()
}

/// The `factory.sandboxes` diagnostics: a cloud count with no usable cloud
/// profile is an `Error`; a local count against a profile that does not
/// exist (while sandboxing is on) is a `Warning`.
fn sandbox_diagnostics(cfg: &Config, file: &str, text: &str) -> Vec<Diagnostic> {
    let sandboxes = &cfg.factory.sandboxes;
    let mut out = Vec::new();
    let cloud_path = KeyPath::new()
        .key("factory")
        .key("sandboxes")
        .key("cloud_profile");
    if sandboxes.cloud > 0 {
        let Some(profile_name) = &sandboxes.cloud_profile else {
            out.push(pathed(
                Severity::Error,
                cloud_path,
                file,
                text,
                format!(
                    "cloud = {} with no cloud_profile — set cloud_profile to a \
                     [sandbox.profile.<name>] with a cloud table",
                    sandboxes.cloud
                ),
            ));
            return out.extend_with_local(cfg, file, text);
        };
        match cfg.sandbox.profile.get(profile_name) {
            None => out.push(pathed(
                Severity::Error,
                cloud_path,
                file,
                text,
                format!("cloud_profile `{profile_name}` names no [sandbox.profile.{profile_name}]"),
            )),
            Some(profile) if profile.cloud.is_none() => out.push(pathed(
                Severity::Error,
                cloud_path,
                file,
                text,
                format!(
                    "cloud_profile `{profile_name}` names a profile with no cloud table — \
                     a cloud profile is a profile with a cloud table"
                ),
            )),
            Some(_) => {}
        }
    }
    out.extend_with_local(cfg, file, text)
}

/// The local-profile warning: `[sandbox] enabled = true`, `local` above
/// zero, and a `local_profile` no configured profile answers to.
trait ExtendWithLocal {
    fn extend_with_local(self, cfg: &Config, file: &str, text: &str) -> Self;
}

impl ExtendWithLocal for Vec<Diagnostic> {
    fn extend_with_local(mut self, cfg: &Config, file: &str, text: &str) -> Self {
        let sandboxes = &cfg.factory.sandboxes;
        if cfg.sandbox.enabled
            && sandboxes.local > 0
            && cfg
                .sandbox
                .factory_profile(&sandboxes.local_profile)
                .is_none()
        {
            self.push(pathed(
                Severity::Warning,
                KeyPath::new()
                    .key("factory")
                    .key("sandboxes")
                    .key("local_profile"),
                file,
                text,
                format!(
                    "local_profile `{}` names no configured [sandbox.profile.{}] — \
                     a factory run stops when it needs a local sandbox",
                    sandboxes.local_profile, sandboxes.local_profile
                ),
            ));
        }
        self
    }
}

/// One diagnostic, located at its key's position in `text` when it is there.
fn pathed(
    severity: Severity,
    path: KeyPath,
    file: &str,
    text: &str,
    message: String,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(severity, path.clone(), file, message);
    if let Some((line, col)) = super::diagnostic::locate(text, &path) {
        diagnostic = diagnostic.at(line, col);
    }
    diagnostic
}

#[cfg(test)]
mod tests {
    use super::super::schema::{ReloadClass, reload_class};
    use super::super::{Config, Severity};
    use super::*;

    fn check(text: &str) -> crate::config::load::ConfigCheck {
        crate::config::load::check_config_text(std::path::Path::new("config.toml"), text)
    }

    fn errors(text: &str) -> Vec<String> {
        check(text)
            .diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.to_string())
            .collect()
    }

    fn warnings(text: &str) -> Vec<String> {
        check(text)
            .diagnostics
            .iter()
            .filter(|d| {
                d.severity == Severity::Warning && d.path.to_string().starts_with("factory.")
            })
            .map(|d| d.to_string())
            .collect()
    }

    const BASE: &str = "[models.default]\nprovider = \"anthropic\"\n\
                        model = \"claude-sonnet-4-6\"\napi_key = \"k\"\n";

    #[test]
    fn factory_defaults_match_the_milestone() {
        let factory = Config::default().factory;
        assert_eq!(factory.workspace_root, "~/src/daemoneye-factory");
        assert_eq!(factory.max_concurrent_runs, 1);
        assert_eq!(factory.cost_cap(), Some(5.0));
        assert_eq!(factory.max_assists, 3);
        assert_eq!(factory.max_step_turns, 200);
        assert_eq!(factory.roles.architect, "factory-architect");
        assert_eq!(factory.roles.reviewer, "factory-reviewer");
        assert_eq!(factory.roles.executor, "factory-executor");
        assert_eq!(factory.roles.executor_model, None);
        assert_eq!(factory.executor.max_turns, 1200);
        assert_eq!(factory.executor.stall_replies, 100);
        assert!(!factory.executor.native && !factory.executor.allow_host);
        assert_eq!(factory.sandboxes.local_profile, "factory");
        assert_eq!(factory.sandboxes.local, 2);
        assert_eq!(factory.sandboxes.cloud_profile, None);
        assert_eq!(factory.sandboxes.cloud, 0);
    }

    #[test]
    fn a_factory_section_parses_every_key() {
        let text = BASE.to_string()
            + "[factory]\n\
               workspace_root = \"/srv/factory\"\n\
               max_concurrent_runs = 4\n\
               cost_cap_usd = 12.5\n\
               max_assists = 5\n\
               max_step_turns = 90\n\
               [factory.roles]\n\
               architect = \"a1\"\n\
               reviewer = \"r1\"\n\
               executor = \"e1\"\n\
               executor_model = \"m1\"\n\
               [factory.executor]\n\
               native = true\n\
               max_turns = 7\n\
               stall_replies = 8\n\
               allow_host = true\n\
               [factory.sandboxes]\n\
               local_profile = \"ci\"\n\
               local = 7\n\
               cloud_profile = \"cloudy\"\n\
               cloud = 3\n\
               [models.m1]\n\
               provider = { openai = { base_url = \"http://x/v1\" } }\n\
               model = \"m\"\n";
        let cfg: Config = toml::from_str(&text).expect("every key parses");
        let factory = &cfg.factory;
        assert_eq!(factory.workspace_root, "/srv/factory");
        assert_eq!(factory.max_concurrent_runs, 4);
        assert_eq!(factory.cost_cap(), Some(12.5));
        assert_eq!(factory.max_assists, 5);
        assert_eq!(factory.max_step_turns, 90);
        assert_eq!(factory.roles.architect, "a1");
        assert_eq!(factory.roles.reviewer, "r1");
        assert_eq!(factory.roles.executor, "e1");
        let executor = &factory.executor;
        assert!(executor.native && executor.allow_host && executor.max_turns == 7);
        assert_eq!(executor.stall_replies, 8);
        assert_eq!(factory.roles.executor_model.as_deref(), Some("m1"));
        assert_eq!(factory.sandboxes.local_profile, "ci");
        assert_eq!(factory.sandboxes.local, 7);
        assert_eq!(factory.sandboxes.cloud_profile.as_deref(), Some("cloudy"));
        assert_eq!(factory.sandboxes.cloud, 3);
    }

    #[test]
    fn an_unknown_factory_key_is_refused() {
        let out = check(&format!("{}[factory]\nmax_runs = 2\n", BASE));
        let error = out
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .expect("the unknown key is refused");
        assert_eq!(error.path.to_string(), "factory.max_runs", "{:?}", error);

        let out = check(&format!("{}[factory.sandboxes]\nlocales = 2\n", BASE));
        let error = out
            .diagnostics
            .iter()
            .find(|d| d.severity == Severity::Error)
            .expect("the unknown sandboxes key is refused");
        assert_eq!(
            error.path.to_string(),
            "factory.sandboxes.locales",
            "{:?}",
            error
        );
    }

    #[test]
    fn the_workspace_root_expands_home() {
        let home = std::path::Path::new("/h");
        let mut factory = FactoryConfig {
            workspace_root: "~/src/x".to_string(),
            ..FactoryConfig::default()
        };
        assert_eq!(
            factory.workspace_root_against(home),
            std::path::PathBuf::from("/h/src/x")
        );
        factory.workspace_root = "/abs/x".to_string();
        assert_eq!(
            factory.workspace_root_against(home),
            std::path::PathBuf::from("/abs/x")
        );
    }

    #[test]
    fn factory_diagnostics_refuse_impossible_limits() {
        for (key, table) in [
            (
                "factory.max_concurrent_runs",
                "[factory]\nmax_concurrent_runs = 0\n",
            ),
            ("factory.max_step_turns", "[factory]\nmax_step_turns = 0\n"),
            ("factory.cost_cap_usd", "[factory]\ncost_cap_usd = -1.0\n"),
            (
                "factory.executor.max_turns",
                "[factory.executor]\nmax_turns = 0\n",
            ),
        ] {
            let text = format!("{BASE}{table}");
            let found = errors(&text);
            assert_eq!(found.len(), 1, "{key}: {found:?}");
            assert!(
                found[0].contains(key),
                "the error names {key}: {:?}",
                found[0]
            );
        }
        let clean = errors(&format!("{BASE}[factory]\nmax_concurrent_runs = 2\n"));
        assert!(clean.is_empty(), "an over-limit value is fine: {clean:?}");
        assert!(
            errors(BASE).is_empty(),
            "the default section gives no diagnostic"
        );
    }

    #[test]
    fn the_executor_model_must_be_openai_compatible() {
        let unknown = errors(&format!(
            "{BASE}[factory.roles]\nexecutor_model = \"no-such\"\n"
        ));
        assert_eq!(unknown.len(), 1, "{unknown:?}");
        assert!(
            unknown[0].contains("factory.roles.executor_model") && unknown[0].contains("no-such"),
            "{unknown:?}"
        );

        let anthropic = errors(&format!(
            "{BASE}[factory.roles]\nexecutor_model = \"default\"\n"
        ));
        assert_eq!(anthropic.len(), 1, "{anthropic:?}");
        assert!(
            anthropic[0].contains("anthropic"),
            "the error names the refused provider: {anthropic:?}"
        );

        let text = BASE.to_string()
            + "[models.local]\n\
               provider = { lmstudio = { base_url = \"http://localhost:1234/v1\" } }\n\
               model = \"m\"\n\
               [factory.roles]\n\
               executor_model = \"local\"\n";
        assert!(
            errors(&text).is_empty(),
            "an lmstudio executor model is fine: {:?}",
            errors(&text)
        );
    }

    #[test]
    fn cloud_sandboxes_need_a_cloud_profile() {
        let no_profile = errors(&format!("{BASE}[factory.sandboxes]\ncloud = 2\n"));
        assert_eq!(no_profile.len(), 1, "{no_profile:?}");
        assert!(
            no_profile[0].contains("factory.sandboxes.cloud_profile"),
            "{no_profile:?}"
        );

        let unconfigured = errors(&format!(
            "{BASE}[factory.sandboxes]\ncloud_profile = \"nope\"\ncloud = 1\n"
        ));
        assert_eq!(unconfigured.len(), 1, "{unconfigured:?}");
        assert!(
            unconfigured[0].contains("no [sandbox.profile.nope]"),
            "{unconfigured:?}"
        );

        let not_cloud = errors(&format!(
            "{BASE}[sandbox.profile.plain]\n\n\
             [factory.sandboxes]\ncloud_profile = \"plain\"\ncloud = 1\n"
        ));
        assert_eq!(not_cloud.len(), 1, "{not_cloud:?}");
        assert!(not_cloud[0].contains("no cloud table"), "{not_cloud:?}");

        let text = BASE.to_string()
            + "[sandbox.profile.cloudy]\ncloud = {}\n\n\
               [factory.sandboxes]\nlocal = 0\ncloud_profile = \"cloudy\"\ncloud = 3\n";
        let found = errors(&text);
        assert!(
            found.is_empty(),
            "zero local with a valid cloud profile is valid: {found:?}"
        );
    }

    #[test]
    fn the_built_in_factory_profile_gives_no_warning() {
        let on = format!("{BASE}[sandbox]\nenabled = true\n\n[factory.sandboxes]\n");
        for (name, expected) in [("factory", 0), ("other", 1)] {
            let found = warnings(&format!("{on}local_profile = \"{name}\"\n"));
            assert_eq!(found.len(), expected, "{name}: {found:?}");
        }
    }

    #[test]
    fn a_local_profile_no_profile_configured_warns_when_sandboxing_is_on() {
        let text = BASE.to_string()
            + "[sandbox]\nenabled = true\n\n\
               [factory.sandboxes]\nlocal_profile = \"missing\"\n";
        let found = warnings(&text);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].contains("factory.sandboxes.local_profile") && found[0].contains("missing"),
            "{found:?}"
        );

        let off = warnings(&format!(
            "{BASE}[factory.sandboxes]\nlocal_profile = \"missing\"\n"
        ));
        assert!(
            off.is_empty(),
            "sandboxing off means no local-profile warning: {off:?}"
        );

        let configured = warnings(&format!(
            "{BASE}[sandbox]\nenabled = true\n\n\
             [sandbox.profile.factory]\n\n\
             [factory.sandboxes]\n"
        ));
        assert!(
            configured.is_empty(),
            "a configured profile is fine: {configured:?}"
        );
    }

    #[test]
    fn code_is_written_in_a_sandbox_or_where_a_person_said() {
        let mut cfg = Config::default();
        for (sandbox, allowed, expected) in [
            (true, false, Some(false)),
            (true, true, Some(false)),
            (false, true, Some(true)),
            (false, false, None),
        ] {
            cfg.sandbox.enabled = sandbox;
            cfg.factory.executor.allow_host = allowed;
            let found = code_is_written_on_host(&cfg);
            assert_eq!(found.clone().ok(), expected, "{sandbox} {allowed}");
            if let Err(e) = found {
                assert!(e.contains("[sandbox] enabled = true"), "{e}");
                assert!(e.contains("[factory.executor] allow_host = true"), "{e}");
            }
        }
    }

    #[test]
    fn factory_is_live_reloaded() {
        assert_eq!(
            reload_class("factory.max_concurrent_runs"),
            ReloadClass::Live
        );
        assert_eq!(reload_class("factory.sandboxes.cloud"), ReloadClass::Live);
    }
}
