//! Config sections: [sandbox] and [execution].

use super::*;
use serde::{Deserialize, Serialize};

/// Per-container resource ceilings (`[sandbox.limits]`).
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SandboxLimits {
    /// Container memory ceiling, in Docker's `--memory` syntax. Default: "1g".
    #[serde(default = "default_sandbox_limits_memory")]
    pub memory: String,
    /// Maximum process IDs inside the container (`--pids-limit`), which is what
    /// bounds a fork bomb. Default: 256.
    #[serde(default = "default_sandbox_limits_pids")]
    pub pids: u32,
    /// CPU quota (`--cpus`). Default: 2.0.
    #[serde(default = "default_sandbox_limits_cpus")]
    pub cpus: f64,
    /// Size of the `/de/work` scratch tmpfs. Default: "2g".
    #[serde(default = "default_sandbox_limits_scratch")]
    pub scratch: String,
}

fn default_sandbox_limits_memory() -> String {
    "1g".to_string()
}

fn default_sandbox_limits_pids() -> u32 {
    256
}

fn default_sandbox_limits_cpus() -> f64 {
    2.0
}

fn default_sandbox_limits_scratch() -> String {
    "2g".to_string()
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self {
            memory: default_sandbox_limits_memory(),
            pids: default_sandbox_limits_pids(),
            cpus: default_sandbox_limits_cpus(),
            scratch: default_sandbox_limits_scratch(),
        }
    }
}

/// Per-profile overrides (`[sandbox.profile.<name>]`), keyed by agent/profile name.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SandboxProfile {
    /// "none" (default, no route out) or "proxy" (egress via the containerized
    /// proxy on a shared user-defined network).
    #[serde(default = "default_sandbox_profile_network")]
    pub network: String,
    /// Hostnames this profile may reach when `network = "proxy"`. Ignored for
    /// "none". Default: empty.
    #[serde(default)]
    pub proxy_allow: Vec<String>,
    /// Hostnames this profile may never reach, even when an allow rule would
    /// cover them. Deny always beats allow. Default: empty.
    #[serde(default)]
    pub proxy_deny: Vec<String>,
    /// The sbx workload: an agent name such as "shell", or a kit reference.
    /// Default: "shell".
    #[serde(default = "default_sandbox_profile_kit")]
    pub kit: String,
    /// Extra mixin kit references this profile composes on top of the
    /// daemon's `daemoneye` mixin. Default: empty.
    #[serde(default)]
    pub mixins: Vec<String>,
    /// Kit arguments, as kit name → argument → value. In TOML:
    /// `[sandbox.profile.<name>.kit_args.<kit>]`. Default: empty.
    #[serde(default)]
    pub kit_args: std::collections::BTreeMap<String, std::collections::BTreeMap<String, String>>,
    /// Secrets this profile's sandbox gets, each set with `--sandbox <name>`
    /// before `create`. In TOML: `[[sandbox.profile.<name>.secrets]]`.
    /// Default: empty.
    #[serde(default)]
    pub secrets: Vec<SandboxSecret>,
    /// `"local"` (default) or `"cloud"` — where the profile's sandbox runs.
    /// Cloud is a sbx `--cloud` sandbox with a TTL; local is a container on
    /// this host. Restart-only.
    #[serde(default = "default_sandbox_profile_location")]
    pub location: String,
    /// The cloud sandbox's TTL, in sbx's `30m` / `2h` / `1h30m` shape. Used
    /// only when `location = "cloud"`; the create sends `--ttl <ttl>
    /// --on-timeout delete`, so a sandbox never outlives its daemon by
    /// accident. Default: "1h".
    #[serde(default = "default_sandbox_profile_ttl")]
    pub ttl: String,
    /// The billable cloud shape: one of micro, small, medium, large, xl.
    /// Used only when `location = "cloud"`. Default: "small".
    #[serde(default = "default_sandbox_profile_cloud_size")]
    pub cloud_size: String,
}

fn default_sandbox_profile_location() -> String {
    "local".to_string()
}

fn default_sandbox_profile_ttl() -> String {
    "1h".to_string()
}

fn default_sandbox_profile_cloud_size() -> String {
    "small".to_string()
}

fn default_sandbox_profile_network() -> String {
    "none".to_string()
}

fn default_sandbox_profile_kit() -> String {
    "shell".to_string()
}

impl Default for SandboxProfile {
    fn default() -> Self {
        Self {
            network: default_sandbox_profile_network(),
            proxy_allow: Vec::new(),
            proxy_deny: Vec::new(),
            kit: default_sandbox_profile_kit(),
            mixins: Vec::new(),
            kit_args: std::collections::BTreeMap::new(),
            secrets: Vec::new(),
            location: default_sandbox_profile_location(),
            ttl: default_sandbox_profile_ttl(),
            cloud_size: default_sandbox_profile_cloud_size(),
        }
    }
}

/// One declared sandbox secret (`[[sandbox.profile.<name>.secrets]]`). Its
/// shape — exactly one of service / custom, exactly one source — is checked
/// by [`SandboxSecret::check`], so a half-declared secret warns at load and
/// the apply path refuses before any `sbx` call.
#[derive(Debug, Deserialize, Serialize, Clone, Default)]
#[serde(deny_unknown_fields)]
pub struct SandboxSecret {
    /// A service secret's name (`github`, `anthropic`, …). Present iff the
    /// secret is a service secret.
    #[serde(default)]
    pub service: Option<String>,
    /// A custom secret's bound hosts. Present iff the secret is custom.
    #[serde(default)]
    pub host: Vec<String>,
    /// A custom secret's environment variable name. Required for custom.
    #[serde(default)]
    pub env: Option<String>,
    /// A custom secret's bound HTTP headers.
    #[serde(default)]
    pub header: Vec<String>,
    /// Source: the daemon environment variable holding the value, sent to
    /// sbx on stdin.
    #[serde(default)]
    pub from_env: Option<String>,
    /// Source: a host command printing the value; must be an absolute path.
    #[serde(default)]
    pub command: Option<String>,
    /// Source: a 1Password / AWS reference sbx resolves itself.
    #[serde(rename = "ref", default)]
    pub reference: Option<String>,
}

impl SandboxSecret {
    /// The name a log line or an error may use: the service name, or the
    /// custom secret's env var. Never a value.
    pub fn label(&self) -> String {
        if let Some(service) = &self.service {
            service.clone()
        } else {
            self.env.clone().unwrap_or_else(|| "<unnamed>".to_string())
        }
    }

    /// Is this a custom (host/env/header) secret? `false` means service.
    fn is_custom(&self) -> bool {
        !self.host.is_empty() || !self.header.is_empty() || self.env.is_some()
    }

    /// How many sources are declared.
    fn source_count(&self) -> usize {
        [&self.from_env, &self.command, &self.reference]
            .iter()
            .filter(|s| s.is_some())
            .count()
    }

    /// Refuse a secret whose declared shape sbx could not honour, naming the
    /// secret by [`label`](Self::label) in every message.
    pub fn check(&self) -> Result<(), String> {
        let label = self.label();
        if self.service.is_some() {
            if self.env.is_some() {
                return Err(format!(
                    "secret {label}: `env` applies only to a custom secret"
                ));
            }
            if !self.header.is_empty() {
                return Err(format!(
                    "secret {label}: `header` applies only to a custom secret"
                ));
            }
        }
        let is_custom = self.is_custom();
        if is_custom == self.service.is_some() {
            return Err(format!(
                "secret {label}: declare exactly one of `service` or `host`/`env`"
            ));
        }
        if is_custom && self.env.is_none() {
            return Err(format!(
                "secret {label}: a custom secret needs an `env` variable name"
            ));
        }
        if is_custom && self.host.is_empty() {
            return Err(format!(
                "secret {label}: a custom secret needs at least one `host`"
            ));
        }
        if self.source_count() != 1 {
            return Err(format!(
                "secret {label}: declare exactly one source — `from_env`, `command` or `ref`"
            ));
        }
        if let Some(command) = &self.command
            && !command.starts_with('/')
        {
            return Err(format!(
                "secret {label}: `command` must be an absolute path starting with `/` \
                 (sbx runs it from a fresh temp dir)"
            ));
        }
        for name in [self.env.as_deref(), self.from_env.as_deref()]
            .into_iter()
            .flatten()
        {
            if !env_name_is_valid(name) {
                return Err(format!(
                    "secret {label}: `{name}` is not a valid environment variable name"
                ));
            }
        }
        Ok(())
    }
}

/// `[A-Za-z_][A-Za-z0-9_]*` — the shape both sbx and every shell need.
fn env_name_is_valid(name: &str) -> bool {
    let mut chars = name.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Defaults applied to ghost-shell containers (`[sandbox.ghost_defaults]`).
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SandboxGhostDefaults {
    /// Destroy the container on ghost exit, on every path including failure.
    /// Default: true.
    #[serde(default = "default_true")]
    pub destroy_on_exit: bool,
    /// Mount mode for the staged script volume. Default: "ro".
    #[serde(default = "default_sandbox_ghost_mount_scripts")]
    pub mount_scripts: String,
}

fn default_sandbox_ghost_mount_scripts() -> String {
    "ro".to_string()
}

impl Default for SandboxGhostDefaults {
    fn default() -> Self {
        Self {
            destroy_on_exit: default_true(),
            mount_scripts: default_sandbox_ghost_mount_scripts(),
        }
    }
}

/// Container sandboxing for agent command execution (`[sandbox]`).
/// Nothing here takes effect while `enabled = false`; later M18 phases consume
/// these values. The defaults describe the safe, disabled state.
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct SandboxConfig {
    /// Master feature flag. Default: false — behaviour is unchanged until set.
    #[serde(default)]
    pub enabled: bool,
    /// Ignored: an enabled sandbox always runs on sbx. Kept so an old config
    /// still parses; a value other than "sbx" warns.
    #[serde(default = "default_sandbox_runtime")]
    pub runtime: String,
    /// Image the agent containers run. Default: "daemoneye-agent-base".
    #[serde(default = "default_sandbox_image")]
    pub image: String,
    /// Image the egress proxy container runs. Default: "daemoneye-egress-proxy".
    #[serde(default = "default_sandbox_proxy_image")]
    pub proxy_image: String,
    /// Working directory / scratch mount point inside the container.
    /// Default: "/de/work".
    #[serde(default = "default_sandbox_workdir")]
    pub workdir: String,
    /// `--user` value for every sandboxed process, as "uid:gid".
    /// Default: "1000:1000". Under rootless Docker container root maps to the
    /// daemon's own host uid, so running as root would return execution to the
    /// exact identity the sandbox exists to contain.
    #[serde(default = "default_sandbox_run_as")]
    pub run_as: String,
    /// Docker API endpoint. Default: "unix:///run/user/1000/docker.sock"
    /// (the rootless per-user socket, not the rootful /var/run one).
    #[serde(default = "default_sandbox_docker_host")]
    pub docker_host: String,
    #[serde(default)]
    pub limits: SandboxLimits,
    #[serde(default)]
    pub profile: std::collections::HashMap<String, SandboxProfile>,
    #[serde(default)]
    pub ghost_defaults: SandboxGhostDefaults,
    /// The `[sandbox.profile.<name>]` a scheduled script job's sandbox is
    /// created from. Unset: the default (local, mountless) profile. A
    /// `location = "cloud"` profile runs scheduled scripts in a cloud
    /// sandbox. Restart-only.
    #[serde(default)]
    pub script_profile: Option<String>,
}

fn default_sandbox_runtime() -> String {
    "sbx".to_string()
}

fn default_sandbox_image() -> String {
    "daemoneye-agent-base".to_string()
}

fn default_sandbox_proxy_image() -> String {
    "daemoneye-egress-proxy".to_string()
}

fn default_sandbox_workdir() -> String {
    "/de/work".to_string()
}

fn default_sandbox_run_as() -> String {
    "1000:1000".to_string()
}

fn default_sandbox_docker_host() -> String {
    "unix:///run/user/1000/docker.sock".to_string()
}

impl Default for SandboxConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            runtime: default_sandbox_runtime(),
            image: default_sandbox_image(),
            proxy_image: default_sandbox_proxy_image(),
            workdir: default_sandbox_workdir(),
            run_as: default_sandbox_run_as(),
            docker_host: default_sandbox_docker_host(),
            limits: SandboxLimits::default(),
            profile: std::collections::HashMap::new(),
            ghost_defaults: SandboxGhostDefaults::default(),
            script_profile: None,
        }
    }
}

impl SandboxConfig {
    /// True when `run_as` would put the process at container uid 0 — which
    /// under rootless Docker is the daemon's own host uid. An empty value
    /// counts as root, because Docker's own default is root when `--user` is
    /// omitted.
    pub fn runs_as_container_root(&self) -> bool {
        let uid_field = self.run_as.split(':').next().unwrap_or("").trim();
        uid_field.is_empty() || uid_field == "0" || uid_field == "root"
    }

    /// Emit warnings for sandbox configuration that would silently defeat the
    /// sandbox. Call once at daemon startup after the config is loaded.
    pub fn validate(&self) {
        for w in self.warnings() {
            log::warn!("{w}");
        }
    }

    /// Every warning about this `[sandbox]` section, in a stable order. Pure:
    /// `validate()` is the caller that logs them.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if let Some(name) = &self.script_profile
            && !self.profile.contains_key(name)
        {
            out.push(format!(
                "[sandbox] script_profile = {name:?} names no [sandbox.profile.{name}] — \
                 scheduled scripts run on the default (local) profile"
            ));
        }
        if self.runtime != "sbx" {
            out.push(format!(
                "[sandbox] runtime = {:?} is ignored — the docker runtime was removed, and \
                 an enabled sandbox always runs on sbx",
                self.runtime
            ));
        }
        let docker_only: Vec<(&str, String)> = vec![
            ("image", self.image.clone()),
            ("proxy_image", self.proxy_image.clone()),
            ("workdir", self.workdir.clone()),
            ("run_as", self.run_as.clone()),
            ("docker_host", self.docker_host.clone()),
            ("limits.pids", self.limits.pids.to_string()),
            ("limits.scratch", self.limits.scratch.clone()),
            (
                "ghost_defaults.mount_scripts",
                self.ghost_defaults.mount_scripts.clone(),
            ),
        ];
        let defaults = SandboxConfig::default();
        let default_values: Vec<(&str, String)> = vec![
            ("image", defaults.image),
            ("proxy_image", defaults.proxy_image),
            ("workdir", defaults.workdir),
            ("run_as", defaults.run_as),
            ("docker_host", defaults.docker_host),
            ("limits.pids", defaults.limits.pids.to_string()),
            ("limits.scratch", defaults.limits.scratch),
            (
                "ghost_defaults.mount_scripts",
                defaults.ghost_defaults.mount_scripts,
            ),
        ];
        for ((key, value), (_, default)) in docker_only.into_iter().zip(default_values) {
            if value != default {
                out.push(format!(
                    "[sandbox] {key} = {value:?} has no effect — it applied only to the \
                     removed docker runtime"
                ));
            }
        }
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            let profile = &self.profile[name];
            let network = profile.network.as_str();
            if network != "none" && network != "proxy" {
                out.push(format!(
                    "[sandbox] profile.{name} network = {network:?} is invalid — only \
                     \"none\" or \"proxy\" are supported"
                ));
            } else if network == "proxy" {
                out.push(format!(
                    "[sandbox] profile.{name} network = \"proxy\" inherits the operator's \
                     global sbx network policy; proxy_allow adds hosts to it and does not \
                     restrict it — use network = \"none\" for no egress"
                ));
            }
            let composition = profile_composition(profile);
            for kit in profile.kit_args.keys() {
                if !composition.contains(kit) {
                    out.push(format!(
                        "[sandbox] profile.{name} kit_args names kit {kit:?}, but no kit in \
                         that profile's composition declares it — the create would be \
                         refused"
                    ));
                }
            }
            for secret in &profile.secrets {
                if let Err(message) = secret.check() {
                    out.push(format!("[sandbox] profile.{name} {message}"));
                }
            }
            if profile.location != "local" && profile.location != "cloud" {
                out.push(format!(
                    "[sandbox] profile.{name} location = {:?} is invalid — only \"local\" \
                     or \"cloud\" are supported",
                    profile.location
                ));
            }
            if profile.location == "cloud" {
                if !ttl_has_deadline(&profile.ttl) {
                    out.push(format!(
                        "[sandbox] profile.{name} ttl = {:?} is invalid — expected one or \
                         more <digits><h|m|s> groups such as \"30m\" or \"1h30m\" \
                         (\"none\" gives a cloud sandbox no deadline, so it would outlive \
                         the daemon)",
                        profile.ttl
                    ));
                }
                if !CLOUD_SHAPES
                    .iter()
                    .any(|(size, _, _)| *size == profile.cloud_size)
                {
                    let names: Vec<&str> = CLOUD_SHAPES.iter().map(|(n, _, _)| *n).collect();
                    out.push(format!(
                        "[sandbox] profile.{name} cloud_size = {:?} is invalid — expected \
                         one of {}",
                        profile.cloud_size,
                        names.join(", ")
                    ));
                }
            }
        }
        out
    }
}

/// The billable cloud shapes sbx's `--cpus`/`--memory` pair accepts. Defined
/// once, here in the config layer: the config warnings and the sbx create
/// plan (`shell::sbx::cloud_plan`) both read it.
pub const CLOUD_SHAPES: &[(&str, &str, &str)] = &[
    ("micro", "1", "2g"),
    ("small", "2", "4g"),
    ("medium", "4", "8g"),
    ("large", "8", "16g"),
    ("xl", "16", "32g"),
];

/// `<digits><h|m|s>` groups, one or more, case-insensitive units — the ttl
/// shapes sbx accepts that carry a deadline. `none` is a valid sbx value but
/// means no deadline, so the daemon refuses it.
pub fn ttl_has_deadline(ttl: &str) -> bool {
    if ttl.is_empty() {
        return false;
    }
    let mut digits = 0usize;
    let mut ok = true;
    for b in ttl.as_bytes() {
        if b.is_ascii_digit() {
            digits += 1;
        } else if matches!(b, b'h' | b'm' | b's' | b'H' | b'M' | b'S') {
            if digits == 0 {
                ok = false;
            }
            digits = 0;
        } else {
            return false;
        }
    }
    // The string must end on a unit, so the last group carried digits.
    ok && digits == 0
}

/// Every kit name in a profile's create composition: the `daemoneye` mixin,
/// the profile's mixins and its workload, each named by its basename (the
/// last path segment, without a `.zip` suffix).
pub fn profile_composition(profile: &SandboxProfile) -> Vec<String> {
    let mut names = vec!["daemoneye".to_string()];
    names.extend(profile.mixins.iter().map(|m| kit_basename(m)));
    names.push(kit_basename(&profile.kit));
    names.sort();
    names.dedup();
    names
}

/// A kit reference's name: its last path segment, without a `.zip` suffix.
pub fn kit_basename(reference: &str) -> String {
    let last = reference.rsplit('/').next().unwrap_or(reference);
    last.strip_suffix(".zip").unwrap_or(last).to_string()
}

/// Execution backend selection (`[execution]`).
/// `backend` defaults to `"pty"`, the only substrate; `"tmux"` was removed in
/// 2.0 and is accepted only so old configs load (`validate` warns).
#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct ExecutionConfig {
    /// `"pty"` (the only supported value).
    #[serde(default = "default_execution_backend")]
    pub backend: String,
}

fn default_execution_backend() -> String {
    "pty".to_string()
}

impl Default for ExecutionConfig {
    fn default() -> Self {
        Self {
            backend: default_execution_backend(),
        }
    }
}

impl ExecutionConfig {
    /// Warn about the retired tmux backend and any unrecognised value. Never
    /// panics and never returns a value.
    pub fn validate(&self) {
        let normalised = self.backend.trim().to_ascii_lowercase();
        if normalised == "tmux" {
            log::warn!(
                "[execution] backend = \"tmux\" was removed — commands run in PTY shells. \
                 Delete the `backend` line or set it to \"pty\"."
            );
        } else if normalised != "pty" {
            log::warn!(
                "[execution] backend = {:?} is invalid — supported value is \"pty\". \
                 Falling back to the default, \"pty\".",
                self.backend
            );
        }
    }
}

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn secret_check_refuses_bad_shapes() {
        // Both a service and a host.
        let both = SandboxSecret {
            service: Some("github".into()),
            host: vec!["api.github.com".into()],
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            both.check().err().unwrap(),
            "secret github: declare exactly one of `service` or `host`/`env`"
        );
        // Neither.
        let neither = SandboxSecret {
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            neither.check().err().unwrap(),
            "secret <unnamed>: declare exactly one of `service` or `host`/`env`"
        );
        // A custom secret with no host.
        let no_host = SandboxSecret {
            env: Some("API_KEY".into()),
            from_env: Some("TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            no_host.check().err().unwrap(),
            "secret API_KEY: a custom secret needs at least one `host`"
        );
        // A custom secret with no env.
        let no_env = SandboxSecret {
            host: vec!["api.example.com".into()],
            from_env: Some("TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            no_env.check().err().unwrap(),
            "secret <unnamed>: a custom secret needs an `env` variable name"
        );
        // A service secret with an env.
        let service_env = SandboxSecret {
            service: Some("github".into()),
            env: Some("DE_TEST_KEY".into()),
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            service_env.check().err().unwrap(),
            "secret github: `env` applies only to a custom secret"
        );
        // A service secret with a header.
        let service_header = SandboxSecret {
            service: Some("github".into()),
            header: vec!["X-A".into()],
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            service_header.check().err().unwrap(),
            "secret github: `header` applies only to a custom secret"
        );
        // Zero sources.
        let zero = SandboxSecret {
            service: Some("github".into()),
            ..Default::default()
        };
        assert_eq!(
            zero.check().err().unwrap(),
            "secret github: declare exactly one source — `from_env`, `command` or `ref`"
        );
        // Two sources.
        let two = SandboxSecret {
            service: Some("github".into()),
            from_env: Some("GH_TOKEN".into()),
            command: Some("/usr/bin/op".into()),
            ..Default::default()
        };
        assert_eq!(
            two.check().err().unwrap(),
            "secret github: declare exactly one source — `from_env`, `command` or `ref`"
        );
        // A relative command.
        let relative = SandboxSecret {
            service: Some("github".into()),
            command: Some("op read x".into()),
            ..Default::default()
        };
        assert_eq!(
            relative.check().err().unwrap(),
            "secret github: `command` must be an absolute path starting with `/` (sbx runs \
             it from a fresh temp dir)"
        );
        // A bad env var name.
        let bad_env = SandboxSecret {
            service: Some("github".into()),
            from_env: Some("GH-TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            bad_env.check().err().unwrap(),
            "secret github: `GH-TOKEN` is not a valid environment variable name"
        );
        // A bad custom env name.
        let bad_custom = SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("9BAD".into()),
            from_env: Some("TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            bad_custom.check().err().unwrap(),
            "secret 9BAD: `9BAD` is not a valid environment variable name"
        );
        // Valid service and custom secrets pass.
        let service = SandboxSecret {
            service: Some("github".into()),
            from_env: Some("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(service.check(), Ok(()));
        let custom = SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            command: Some("/usr/local/bin/get-key".into()),
            ..Default::default()
        };
        assert_eq!(custom.check(), Ok(()));
    }

    #[test]
    fn profile_secrets_parse_from_toml() {
        let toml = r#"
            [profile.x]
            network = "none"

            [[profile.x.secrets]]
            service = "github"
            from_env = "GH_TOKEN"

            [[profile.x.secrets]]
            host = ["api.example.com"]
            env = "DE_TEST_KEY"
            command = "/usr/local/bin/get-key"
        "#;
        let value: toml::Value = toml::from_str(toml).expect("fixture TOML");
        let cfg: crate::config::SandboxConfig = value.try_into().expect("the secret tables decode");
        let secrets = &cfg.profile["x"].secrets;
        assert_eq!(secrets.len(), 2, "both secrets parse: {secrets:?}");
        assert_eq!(secrets[0].service.as_deref(), Some("github"));
        assert_eq!(secrets[0].from_env.as_deref(), Some("GH_TOKEN"));
        assert_eq!(secrets[0].check(), Ok(()));
        assert_eq!(secrets[1].host, vec!["api.example.com".to_string()]);
        assert_eq!(secrets[1].env.as_deref(), Some("DE_TEST_KEY"));
        assert_eq!(
            secrets[1].command.as_deref(),
            Some("/usr/local/bin/get-key")
        );
        assert_eq!(secrets[1].check(), Ok(()));

        // An unknown key in a secret table is a parse error, not a silent
        // ignore: a typo'd secret would otherwise quietly set nothing.
        let bad = r#"
            [profile.x]
            [[profile.x.secrets]]
            service = "github"
            from_env = "GH_TOKEN"
            from_evn = "GH_TOKEN"
        "#;
        let value: toml::Value = toml::from_str(bad).expect("fixture TOML");
        let err = value
            .try_into::<crate::config::SandboxConfig>()
            .expect_err("an unknown key must be a parse error");
        assert!(
            err.to_string().contains("from_evn"),
            "the error names the unknown key: {err}"
        );
    }

    #[test]
    fn a_failing_secret_warns_naming_the_profile() {
        let mut profile = crate::config::SandboxProfile::default();
        profile.secrets.push(SandboxSecret {
            service: Some("github".into()),
            from_env: Some("GH_TOKEN".into()),
            command: Some("/usr/bin/op".into()),
            ..Default::default()
        });
        let mut cfg = crate::config::SandboxConfig::default();
        cfg.profile.insert("researcher".into(), profile);
        let warnings = cfg.warnings();
        assert_eq!(
            warnings,
            vec![
                "[sandbox] profile.researcher secret github: declare exactly one source — \
                 `from_env`, `command` or `ref`"
            ]
        );
    }
}

#[test]
fn sandbox_warnings_name_a_bad_cloud_profile() {
    let mut cfg = crate::config::SandboxConfig::default();

    cfg.profile.insert(
        "a".into(),
        crate::config::SandboxProfile {
            location: "orbital".into(),
            ..Default::default()
        },
    );

    cfg.profile.insert(
        "b".into(),
        crate::config::SandboxProfile {
            location: "cloud".into(),
            ttl: "none".into(),
            ..Default::default()
        },
    );

    cfg.profile.insert(
        "c".into(),
        crate::config::SandboxProfile {
            location: "cloud".into(),
            cloud_size: "huge".into(),
            ..Default::default()
        },
    );

    let warnings = cfg.warnings();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("profile.a") && w.contains("location")),
        "a bad location warns, naming the profile: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("profile.b") && w.contains("ttl")),
        "a ttl without a deadline warns, naming the profile: {warnings:?}"
    );
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("profile.c") && w.contains("cloud_size")),
        "an unknown cloud_size warns, naming the profile: {warnings:?}"
    );

    // Every ttl shape the plan refuses warns too.
    for ttl in ["", "0", "1d", "h1", "1h30"] {
        let p = crate::config::SandboxProfile {
            location: "cloud".into(),
            ttl: ttl.into(),
            ..Default::default()
        };
        let mut one = crate::config::SandboxConfig::default();
        one.profile.insert("t".into(), p);
        assert!(
            one.warnings()
                .iter()
                .any(|w| w.contains("ttl =") || w.contains("ttl \"")),
            "ttl `{ttl}` warns: {:?}",
            one.warnings()
        );
    }
}

#[test]
fn local_profile_ttl_and_size_never_warn() {
    let p = crate::config::SandboxProfile {
        ttl: "nonsense".into(),
        cloud_size: "gigantic".into(),
        ..Default::default()
    };
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert("local".into(), p);
    assert!(
        cfg.warnings().is_empty(),
        "a local profile's cloud keys are unused: {:?}",
        cfg.warnings()
    );
}

#[test]
fn sandbox_warnings_name_an_unknown_script_profile() {
    let mut cfg = crate::config::SandboxConfig {
        script_profile: Some("nightly".into()),
        ..Default::default()
    };
    let warnings = cfg.warnings();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("script_profile") && w.contains("nightly")),
        "an unknown script_profile warns, naming it: {warnings:?}"
    );
    cfg.profile
        .insert("nightly".into(), crate::config::SandboxProfile::default());
    assert!(
        !cfg.warnings().iter().any(|w| w.contains("script_profile")),
        "a script_profile that names a profile does not warn: {:?}",
        cfg.warnings()
    );
    cfg.script_profile = None;
    assert!(
        !cfg.warnings().iter().any(|w| w.contains("script_profile")),
        "an unset script_profile does not warn"
    );
}
