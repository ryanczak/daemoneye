//! Config section: [sandbox].

use serde::{Deserialize, Serialize};

use super::ConfigDuration;
pub use super::sandbox_limits::MaxMemory;
pub use super::sandbox_limits::SandboxLimits;

/// How a profile's sandbox may reach the network (`network`). `None` (the
/// default) denies all egress; `Proxy` narrows the operator's global sbx
/// policy with per-sandbox denies and widens it with allow rules.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SandboxNetwork {
    #[default]
    None,
    Proxy(ProxyRules),
}

/// The proxy mode's host lists (`network = { proxy = { … } }`). Both default
/// to empty; deny always beats allow.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, PartialEq, Eq, Default)]
#[serde(deny_unknown_fields)]
pub struct ProxyRules {
    /// Hostnames this profile may reach. Default: empty.
    #[serde(default)]
    pub allow: Vec<String>,
    /// Hostnames this profile may never reach, even when an allow rule would
    /// cover them. Default: empty.
    #[serde(default)]
    pub deny: Vec<String>,
}

impl<'de> Deserialize<'de> for SandboxNetwork {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        const EXPECTING: &str =
            "expected \"none\", \"proxy\" or { proxy = { allow = [...], deny = [...] } }";
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = SandboxNetwork;
            fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(EXPECTING)
            }
            fn visit_str<E: serde::de::Error>(self, word: &str) -> Result<Self::Value, E> {
                match word {
                    "none" => Ok(SandboxNetwork::None),
                    "proxy" => Ok(SandboxNetwork::Proxy(ProxyRules::default())),
                    other => Err(E::custom(format!(
                        "unknown network mode `{other}`: {EXPECTING}"
                    ))),
                }
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Self::Value, A::Error> {
                let first = access
                    .next_key::<String>()?
                    .ok_or_else(|| serde::de::Error::custom(EXPECTING))?;
                if first != "proxy" {
                    return Err(serde::de::Error::custom(EXPECTING));
                }
                let rules: ProxyRules = access.next_value()?;
                if access.next_key::<String>()?.is_some() {
                    return Err(serde::de::Error::custom(EXPECTING));
                }
                Ok(SandboxNetwork::Proxy(rules))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

impl Serialize for SandboxNetwork {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            SandboxNetwork::None => serializer.serialize_str("none"),
            SandboxNetwork::Proxy(rules) => {
                use serde::ser::SerializeMap;
                let mut map = serializer.serialize_map(Some(1))?;
                map.serialize_entry("proxy", rules)?;
                map.end()
            }
        }
    }
}

/// Per-profile overrides (`[sandbox.profile.<name>]`), keyed by agent/profile name.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SandboxProfile {
    /// The network mode: `"none"` (default, no route out) or
    /// `{ proxy = { allow, deny } }` (egress via the containerized proxy on a
    /// shared user-defined network, narrowed by `deny` and widened by
    /// `allow`).
    #[serde(default)]
    pub network: SandboxNetwork,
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
    /// Host directories this profile's sandbox reads. Each mount is an sbx
    /// workspace on the local create — sbx mounts the host directory at
    /// `path` inside the sandbox, with no kit declaration anywhere —
    /// read-only unless `writable = true` on the mount. A cloud sandbox
    /// takes no mounts. Never mountable: the daemon's own state
    /// (`~/.daemoneye`, which holds `etc/secrets/`), sbx's own state,
    /// `$HOME` itself, and `/`. In TOML:
    /// `[[sandbox.profile.<name>.mounts]]`. Default: empty.
    #[serde(default)]
    pub mounts: Vec<crate::config::sandbox_mount::SandboxMount>,
    /// Ports this profile's sandbox publishes at create, each an sbx port
    /// spec (`"8080"`, `"127.0.0.1:3000:3000/tcp"`); the host side is always
    /// loopback. A cloud profile takes none. In TOML:
    /// `[sandbox.profile.<name>] publish = [...]`. Default: empty.
    #[serde(default)]
    pub publish: Vec<String>,
    /// Non-secret environment variables set in the sandbox at create, as
    /// `-e KEY=VALUE` on the create. The daemon's own `DE_SHELL` is
    /// refused, and a secret-looking name warns: secrets belong in
    /// `[[sandbox.profile.<name>.secrets]]` or an `env_file`. In TOML:
    /// `[sandbox.profile.<name>] env = { KEY = "value" }`. Default: empty.
    #[serde(default)]
    pub env: std::collections::BTreeMap<String, String>,
    /// Host files of `KEY=VALUE` lines handed to `sbx create --env-file`,
    /// in the profile's order. Each path is absolute, or `~/…` against the
    /// daemon's home. In TOML:
    /// `[sandbox.profile.<name>] env_file = [...]`. Default: empty.
    #[serde(default)]
    pub env_file: Vec<String>,
    /// The working directory commands in this sandbox start in, passed as
    /// `sbx exec -w <dir>` (local only). Default: absent (sbx's own default,
    /// the primary workspace).
    #[serde(default)]
    pub workdir: Option<String>,
    /// A local sbx template tag this profile's sandbox is built from, such
    /// as `my-env:v1`, made with `sbx template save`. Passed as
    /// `create -t <tag>`; a missing tag fails the create. A cloud sandbox
    /// takes none. In TOML: `[sandbox.profile.<name>] template = "…"`.
    /// Default: absent (the image builds from its base).
    #[serde(default)]
    pub template: Option<String>,
    /// The create's image pull policy: `always`, `missing` or `never`.
    /// Unset means `never` with a `template` and `missing` without one.
    /// `always` warns: sbx reaches the registry on every create, which
    /// fails while the OS keychain is locked. A cloud sandbox takes none.
    /// In TOML: `[sandbox.profile.<name>] pull = "…"`. Default: unset.
    #[serde(default)]
    pub pull: Option<String>,
    /// The user commands in this sandbox run as, `<name|uid>[:<group|gid>]`,
    /// passed as `sbx exec -u` (local only — a cloud sandbox runs commands
    /// as its own user). Default: absent (the sandbox's default user).
    #[serde(default)]
    pub user: Option<String>,
    /// The cloud workload: present means the profile's sandbox runs in the
    /// Docker cloud (a sbx `--cloud` sandbox with a TTL); absent means a
    /// container on this host. Read when the sandbox is created.
    #[serde(default)]
    pub cloud: Option<CloudProfile>,
    /// Keep one long-lived sandbox per profile for sandbox shells, named
    /// `de-shell-keep-<profile>`: it keeps its files across shells and
    /// daemon restarts, is stopped (never removed) when no shell uses it,
    /// and is reused by the next sandbox shell of the profile. Applies
    /// only to sandbox shells — ghosts, chats, `run_sandbox` and trials
    /// ignore it. A cloud profile takes none. Remove it with
    /// `sbx rm de-shell-keep-<profile>`. Default: false.
    #[serde(default)]
    pub keep: bool,
    /// The host Git repository this profile's sandbox shell clones at
    /// create, an absolute path or `~/…`, passed as `sbx create --clone`.
    /// The agent works on an in-sandbox clone of the repository; the host
    /// repository is mounted read-only and gains a git remote
    /// `sandbox-<n>`, from which the user fetches the agent's commits.
    /// Requires `keep = true` — the clone's commits live only in the
    /// sandbox until fetched, and `sbx rm` drops them. Applies only to
    /// kept sandbox shells (`is_kept_sandbox`): ghosts, chats,
    /// `run_sandbox` and trials ignore it. The path must exist, and must
    /// not be a refused mount; sbx refuses a path that is not a Git
    /// repository at create. A cloud profile takes none. Default: absent.
    #[serde(default)]
    pub clone: Option<String>,
    /// The sandbox's memory, such as `"4GiB"`, sent as `sbx create
    /// --memory`. Unset falls back to `[sandbox.limits] memory`. Applies at
    /// the next sandbox create. A cloud sandbox takes none (its size comes
    /// from `cloud.size`). In TOML:
    /// `[sandbox.profile.<name>] memory = "4GiB"`. Default: absent.
    #[serde(default)]
    pub memory: Option<crate::config::ByteSize>,
    /// The sandbox's CPU count, sent as `sbx create --cpus`. Unset falls
    /// back to `[sandbox.limits] cpus`. Applies at the next sandbox create.
    /// A cloud sandbox takes none (its size comes from `cloud.size`). In
    /// TOML: `[sandbox.profile.<name>] cpus = 4`. Default: absent.
    #[serde(default)]
    pub cpus: Option<f64>,
}

/// The cloud-only keys (`[sandbox.profile.<name>.cloud]`). A present table
/// makes the profile cloud, even when empty.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct CloudProfile {
    /// The cloud sandbox's TTL, in sbx's `30m` / `2h` / `1h30m` shape. The
    /// create sends `--ttl <ttl> --on-timeout delete`, so a sandbox never
    /// outlives its daemon by accident; a zero ttl is a load error.
    /// Default: "1h".
    #[serde(default = "default_cloud_ttl")]
    pub ttl: ConfigDuration,
    /// The cloud sandbox's shape, sent to sbx as `create --type`. Default:
    /// "small".
    #[serde(default)]
    pub size: CloudSize,
    /// The cloud sandbox's target platform, `linux/amd64` or `linux/arm64`,
    /// passed as `create --platform`. Unset leaves the choice to sbx's
    /// server. In TOML: `cloud.platform = "linux/arm64"`. Default: absent.
    #[serde(default)]
    pub platform: Option<String>,
    /// Existing persistent cloud volumes to attach at create, each
    /// `NAME:/MOUNTPATH` (made with `sbx --cloud volume create`), passed as
    /// `-v <volume>` per entry. sbx calls volumes experimental: when two
    /// sandboxes mount one volume, the last to exit overwrites it with its
    /// snapshot. In TOML: `cloud.volumes = ["cache:/cache"]`. Default: empty.
    #[serde(default)]
    pub volumes: Vec<String>,
}

impl Default for CloudProfile {
    fn default() -> Self {
        Self {
            ttl: default_cloud_ttl(),
            size: CloudSize::default(),
            platform: None,
            volumes: Vec::new(),
        }
    }
}

fn default_cloud_ttl() -> ConfigDuration {
    ConfigDuration::from_secs(3600)
}

/// The cloud sandbox's size (`[sandbox.profile.<name>.cloud] size`), sent as
/// sbx's `--type`: `included` (the allocation the account includes) or a
/// paid shape.
#[derive(
    Debug, Deserialize, Serialize, schemars::JsonSchema, Clone, Copy, PartialEq, Eq, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum CloudSize {
    /// The allocation your account includes.
    Included,
    Micro,
    #[default]
    Small,
    Medium,
    Large,
    Xl,
}

impl CloudSize {
    pub fn as_str(&self) -> &'static str {
        match self {
            CloudSize::Included => "included",
            CloudSize::Micro => "micro",
            CloudSize::Small => "small",
            CloudSize::Medium => "medium",
            CloudSize::Large => "large",
            CloudSize::Xl => "xl",
        }
    }
}

fn default_sandbox_profile_kit() -> String {
    "shell".to_string()
}

impl Default for SandboxProfile {
    fn default() -> Self {
        Self {
            network: SandboxNetwork::default(),
            kit: default_sandbox_profile_kit(),
            mixins: Vec::new(),
            kit_args: std::collections::BTreeMap::new(),
            secrets: Vec::new(),
            mounts: Vec::new(),
            publish: Vec::new(),
            env: std::collections::BTreeMap::new(),
            env_file: Vec::new(),
            workdir: None,
            template: None,
            pull: None,
            user: None,
            cloud: None,
            keep: false,
            clone: None,
            memory: None,
            cpus: None,
        }
    }
}

/// One declared sandbox secret (`[[sandbox.profile.<name>.secrets]]`). Its
/// shape — exactly one of service / custom — is checked by
/// [`SandboxSecret::check`], so a half-declared secret warns at load and
/// the apply path refuses before any `sbx` call. The `source` field is a
/// required, typed value: exactly one of the three forms.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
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
    /// Where the value comes from — exactly one of the three forms:
    /// `source = { from_env = "GH_TOKEN" }`, `source = { command =
    /// "/usr/bin/pass …" }` or `source = { ref = "op://…" }`.
    pub source: SecretSource,
}

/// Where one secret's value comes from (`source = { … }`): the daemon
/// environment variable holding it, a host command printing it, or a
/// reference sbx resolves itself. A value is never stored in config.
#[derive(Debug, Deserialize, Serialize, Clone, PartialEq, Eq)]
#[serde(
    try_from = "SourceFields",
    into = "SourceFields",
    expecting = "expected a source table with exactly one of from_env, command or ref"
)]
pub enum SecretSource {
    /// The daemon environment variable holding the value, sent to sbx on
    /// stdin.
    FromEnv(String),
    /// A host command printing the value; must be an absolute path.
    Command(String),
    /// A 1Password / AWS reference sbx resolves itself.
    Ref(String),
}

#[derive(Debug, Serialize, Clone, PartialEq, Eq, Default)]
struct SourceFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    from_env: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    command: Option<String>,
    #[serde(rename = "ref", skip_serializing_if = "Option::is_none")]
    reference: Option<String>,
}

impl<'de> Deserialize<'de> for SourceFields {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Fields {
            #[serde(default)]
            from_env: Option<String>,
            #[serde(default)]
            command: Option<String>,
            #[serde(rename = "ref", default)]
            reference: Option<String>,
        }
        let fields = Fields::deserialize(deserializer)?;
        let set = [
            fields.from_env.is_some(),
            fields.command.is_some(),
            fields.reference.is_some(),
        ]
        .iter()
        .filter(|set| **set)
        .count();
        if set != 1 {
            return Err(D::Error::custom(
                "declare exactly one of `from_env`, `command` or `ref`",
            ));
        }
        Ok(SourceFields {
            from_env: fields.from_env,
            command: fields.command,
            reference: fields.reference,
        })
    }
}

impl TryFrom<SourceFields> for SecretSource {
    type Error = String;
    fn try_from(fields: SourceFields) -> Result<Self, Self::Error> {
        if let Some(var) = fields.from_env {
            return Ok(SecretSource::FromEnv(var));
        }
        if let Some(command) = fields.command {
            return Ok(SecretSource::Command(command));
        }
        if let Some(reference) = fields.reference {
            return Ok(SecretSource::Ref(reference));
        }
        Err("declare exactly one of `from_env`, `command` or `ref`".to_string())
    }
}

impl From<SecretSource> for SourceFields {
    fn from(source: SecretSource) -> Self {
        match source {
            SecretSource::FromEnv(var) => SourceFields {
                from_env: Some(var),
                ..Default::default()
            },
            SecretSource::Command(command) => SourceFields {
                command: Some(command),
                ..Default::default()
            },
            SecretSource::Ref(reference) => SourceFields {
                reference: Some(reference),
                ..Default::default()
            },
        }
    }
}

impl Default for SandboxSecret {
    fn default() -> Self {
        Self {
            service: None,
            host: Vec::new(),
            env: None,
            header: Vec::new(),
            source: SecretSource::FromEnv(String::new()),
        }
    }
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
        let from_env = match &self.source {
            SecretSource::FromEnv(var) => Some(var),
            SecretSource::Command(command) => {
                if !command.starts_with('/') {
                    return Err(format!(
                        "secret {label}: `command` must be an absolute path starting with `/` \
                         (sbx runs it from a fresh temp dir)"
                    ));
                }
                None
            }
            SecretSource::Ref(_) => None,
        };
        for name in [self.env.as_deref(), from_env.map(String::as_str)]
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

/// Sandboxing for agent command execution via sbx (`[sandbox]`).
/// Nothing here takes effect while `enabled = false`.
///
/// One `[sandbox.profile.<name>]` per profile: `network` is `"none"` (no
/// egress), `"proxy"` (egress via the sbx proxy) or
/// `{ proxy = { allow = [...], deny = [...] } }` with per-sandbox host lists
/// (deny beats allow); `kit` is an agent name or a kit (a name under
/// `~/.daemoneye/kits/`, a path, git or OCI reference); `mixins` are kit
/// references added after the daemon's `daemoneye` mixin; `kit_args` are
/// passed as `--kit-arg <kit>.<arg>=<value>`; each
/// `[[sandbox.profile.<name>.secrets]]` is a `service` secret or a custom
/// secret (`host` list + `env`, optional `header` list) with a required
/// `source`; a `cloud = { … }` table runs the profile in the Docker cloud.
/// Set secrets with `--sandbox <name>` before `create`; a missing env var or
/// a refused set refuses the sandbox.
#[derive(Debug, Deserialize, Serialize, schemars::JsonSchema, Clone)]
#[serde(deny_unknown_fields)]
pub struct SandboxConfig {
    /// Master feature flag. Default: false — behaviour is unchanged until set.
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub limits: SandboxLimits,
    #[serde(default)]
    /// Profile definitions (`[sandbox.profile.<name>]`). Live: each applies
    /// to the next sandbox created; a running sandbox keeps its profile.
    /// Used only while `enabled` is on.
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["sandbox.enabled"]))]
    pub profile: std::collections::HashMap<String, SandboxProfile>,
    /// The `[sandbox.profile.<name>]` a scheduled script job's sandbox is
    /// created from. Unset: the default (local, mountless) profile. A
    /// profile with a `cloud = { … }` table runs scheduled scripts in a cloud
    /// sandbox. Live: applies to the next sandbox created. Used only while
    /// `enabled` is on.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["sandbox.profile.<name>", "sandbox.enabled"]))]
    pub script_profile: Option<String>,
    /// Whether a chat session's commands run in its one chat sandbox:
    /// foreground commands in a shell inside it, `wait: false` commands in a
    /// dedicated shell inside the same sandbox. `false` runs both on the
    /// host. Default: true. Live. Used only while `enabled` is on.
    #[serde(default = "crate::config::sandbox_chat::default_chat")]
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["sandbox.enabled"]))]
    pub chat: bool,
    /// The `[sandbox.profile.<name>]` a chat sandbox is built from. Default:
    /// "chat" — with no `[sandbox.profile.chat]` defined, a built-in profile
    /// applies (the default profile with `network = "proxy"`). A cloud
    /// profile is an error: chat sandboxes are always local. Live.
    #[serde(default = "crate::config::sandbox_chat::default_chat_profile")]
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["sandbox.profile.<name>", "sandbox.enabled"]))]
    pub chat_profile: String,
    /// The total memory the daemon's running local sandboxes may hold:
    /// `"auto"` (default — half the host's RAM) or a size such as `"8GiB"`.
    /// A create that would pass it is refused. Live. See
    /// `daemon/executor/sbx_budget.rs`.
    #[serde(default)]
    #[schemars(extend("x-reload" = "live"))]
    #[schemars(extend("x-depends-on" = ["sandbox.enabled"]))]
    pub max_memory: MaxMemory,
}

impl SandboxConfig {
    /// The diagnostic form of [`Self::warnings`]: one `Warning` per warning,
    /// each under `sandbox.…` (and `sandbox.script_profile` when the message
    /// names that key).
    pub fn diagnostics(&self, file: &str) -> Vec<super::diagnostic::Diagnostic> {
        use super::diagnostic::{Diagnostic, KeyPath, Severity};
        let mount_problems = self.mount_warnings();
        let publish_problems = self.publish_warnings();
        let env_problems = self.env_warnings();
        let template_problems = self.template_warnings();
        self.warnings()
            .into_iter()
            .map(|message| {
                // A mount problem is known where it is produced, not from
                // the rendered text: the other `[sandbox]` messages
                // interpolate operator text, and a message exactly equal to
                // a mount message is a mount problem even when its text
                // says "mounts".
                if let Some((profile, _)) = mount_problems.iter().find(|(_, m)| *m == message) {
                    return Diagnostic::new(
                        Severity::Error,
                        KeyPath::new()
                            .key("sandbox")
                            .key("profile")
                            .key(profile)
                            .key("mounts"),
                        file,
                        message,
                    );
                }
                // Publish refusals are classified the same way, from the
                // producer's knowledge rather than the message text.
                if let Some((profile, _)) = publish_problems.iter().find(|(_, m)| *m == message) {
                    return Diagnostic::new(
                        Severity::Error,
                        KeyPath::new()
                            .key("sandbox")
                            .key("profile")
                            .key(profile)
                            .key("publish"),
                        file,
                        message,
                    );
                }
                // Env problems, the same way: the env-file, workdir and user
                // refusals are Errors; a secret-looking env key is a Warning.
                if let Some((profile, key, _)) = env_problems.iter().find(|(_, _, m)| *m == message)
                {
                    let secret = crate::config::sandbox_env::env_secret_warnings(
                        profile,
                        &self.profile[profile.as_str()],
                    );
                    let severity = if secret.contains(&message) {
                        Severity::Warning
                    } else {
                        Severity::Error
                    };
                    return Diagnostic::new(
                        severity,
                        KeyPath::new()
                            .key("sandbox")
                            .key("profile")
                            .key(profile)
                            .key(key),
                        file,
                        message,
                    );
                }
                // Template problems, the same way: each problem carries its
                // severity from the producer.
                if let Some((profile, key, _, severity)) =
                    template_problems.iter().find(|(_, _, m, _)| *m == message)
                {
                    let mut path = KeyPath::new().key("sandbox").key("profile").key(profile);
                    for segment in key.split('.') {
                        path = path.key(segment);
                    }
                    return Diagnostic::new(*severity, path, file, message);
                }
                let path = if message.contains("script_profile") {
                    KeyPath::new().key("sandbox").key("script_profile")
                } else if message.contains("chat_profile") {
                    KeyPath::new().key("sandbox").key("chat_profile")
                } else if message.contains("limits.memory") {
                    KeyPath::new().key("sandbox").key("limits").key("memory")
                } else if message.contains("cloud.ttl") {
                    let profile = self.zero_ttl_profile(&message);
                    KeyPath::new()
                        .key("sandbox")
                        .key("profile")
                        .key(&profile)
                        .key("cloud")
                        .key("ttl")
                } else {
                    KeyPath::new().key("sandbox")
                };
                // The memory ceiling is not renderable by sbx, a zero cloud
                // ttl would bill forever, and a refused publish spec would
                // fail at create; every other `[sandbox]` problem is a
                // Warning (mount and publish problems were handled above).
                let severity = if message.contains("limits.memory")
                    || message.contains("a cloud sandbox needs a deadline")
                    || message.contains("chat sandboxes are always local")
                    || publish_problems.iter().any(|(_, m)| *m == message)
                {
                    Severity::Error
                } else {
                    Severity::Warning
                };
                Diagnostic::new(severity, path, file, message)
            })
            .collect()
    }

    /// The profile name a `[sandbox] profile.<name> …` warning names.
    fn zero_ttl_profile(&self, message: &str) -> String {
        self.profile
            .keys()
            .find(|name| message.contains(&format!("profile.{name} ")))
            .cloned()
            .unwrap_or_default()
    }

    /// Every publish refusal of this section, as `(profile name, message)`
    /// pairs in [`Self::warnings`] order and text. Classification lives
    /// here, never in the message's substrings.
    fn publish_warnings(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            let profile = &self.profile[name];
            out.extend(self.publish_warnings_matching(name, profile));
        }
        out
    }

    /// One profile's publish refusals, as `(profile name, message)` pairs.
    fn publish_warnings_matching(
        &self,
        name: &str,
        profile: &crate::config::SandboxProfile,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for (index, spec) in profile.publish.iter().enumerate() {
            let cloud = profile.cloud.is_some();
            if let Err(reason) = crate::config::sandbox_ports::PortSpec::parse(spec, cloud) {
                out.push((
                    name.to_string(),
                    format!("[sandbox] profile.{name} publish[{index}]: {reason}"),
                ));
            }
        }
        if profile.cloud.is_some() && !profile.publish.is_empty() {
            out.push((
                name.to_string(),
                format!(
                    "[sandbox] profile.{name} publish: a cloud sandbox publishes no ports \
                     yet (publish is local-only until phase 12)"
                ),
            ));
        }
        out
    }

    /// Every mount refusal of this section, as `(profile name, message)`
    /// pairs in [`Self::warnings`] order and text. The classification of a
    /// mount problem is decided here, never from the message's substrings.
    fn mount_warnings(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            let profile = &self.profile[name];
            out.extend(self.mount_warnings_matching(name, profile));
        }
        out
    }

    /// One profile's mount refusals, as `(profile name, message)` pairs.
    fn mount_warnings_matching(
        &self,
        name: &str,
        profile: &crate::config::SandboxProfile,
    ) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let home = super::config_dir()
            .parent()
            .map(std::path::Path::to_path_buf)
            .unwrap_or_else(|| std::path::Path::new("/").to_path_buf());
        for (index, mount) in profile.mounts.iter().enumerate() {
            if let Err(reason) = crate::config::sandbox_mount::check_mount(mount, &home) {
                out.push((
                    name.to_string(),
                    format!("[sandbox] profile.{name} mounts[{index}]: {reason}"),
                ));
            }
        }
        if profile.cloud.is_some() && !profile.mounts.is_empty() {
            out.push((
                name.to_string(),
                format!("[sandbox] profile.{name} mounts: a cloud sandbox has no host mounts"),
            ));
        }
        out
    }

    /// Every env/env_file/workdir/user problem of this section, as
    /// `(profile name, key, message)` triples in [`Self::warnings`] order
    /// and text. Classification lives here, never in the message text.
    fn env_warnings(&self) -> Vec<(String, String, String)> {
        let mut out = Vec::new();
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            let profile = &self.profile[name];
            out.extend(self.env_warnings_matching(name, profile));
        }
        out
    }

    /// One profile's env problems, as `(profile name, key, message)` triples.
    fn env_warnings_matching(
        &self,
        name: &str,
        profile: &crate::config::SandboxProfile,
    ) -> Vec<(String, String, String)> {
        crate::config::sandbox_env::profile_env_problems(name, profile)
            .into_iter()
            .map(|(key, message)| (name.to_string(), key, message))
            .collect()
    }

    /// Every template/pull problem of this section, as
    /// `(profile name, key, message, severity)` tuples in [`Self::warnings`]
    /// order and text. Classification lives here, never in the message text.
    fn template_warnings(&self) -> Vec<(String, String, String, super::diagnostic::Severity)> {
        let mut out = Vec::new();
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            out.extend(self.template_warnings_matching(name, &self.profile[name]));
        }
        out
    }

    /// One profile's template and limit problems, as
    /// `(profile name, key, message, severity)` tuples.
    fn template_warnings_matching(
        &self,
        name: &str,
        profile: &crate::config::SandboxProfile,
    ) -> Vec<(String, String, String, super::diagnostic::Severity)> {
        crate::config::sandbox_template::profile_template_problems(name, profile)
            .into_iter()
            .chain(crate::config::sandbox_limits::profile_limit_problems(
                name, profile,
            ))
            .map(|(key, message, severity)| (name.to_string(), key, message, severity))
            .collect()
    }

    /// Every warning about this `[sandbox]` section, in a stable order. Pure:
    /// the caller decides what to do with them.
    pub fn warnings(&self) -> Vec<String> {
        let mut out = Vec::new();
        if self.limits.memory.get() == 0 || !self.limits.memory.get().is_multiple_of(1024 * 1024) {
            out.push(format!(
                "[sandbox] limits.memory must be a whole number of MiB, at least 1MiB — got {}",
                self.limits.memory
            ));
        }
        if let Some(name) = &self.script_profile
            && !self.profile.contains_key(name)
        {
            out.push(format!(
                "[sandbox] script_profile = {name:?} names no [sandbox.profile.{name}] — \
                 scheduled scripts run on the default (local) profile"
            ));
        }
        out.extend(self.chat_profile_warnings());
        let mut names: Vec<&String> = self.profile.keys().collect();
        names.sort();
        for name in names {
            let profile = &self.profile[name];
            if let SandboxNetwork::Proxy(_) = profile.network {
                out.push(format!(
                    "[sandbox] profile.{name} network = \"proxy\" inherits the operator's \
                     global sbx network policy; network.proxy.allow adds hosts to it and \
                     does not restrict it — use network = \"none\" for no egress"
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
            out.extend(
                self.mount_warnings_matching(name, profile)
                    .into_iter()
                    .map(|(_, message)| message),
            );
            out.extend(
                self.publish_warnings_matching(name, profile)
                    .into_iter()
                    .map(|(_, message)| message),
            );
            out.extend(
                self.env_warnings_matching(name, profile)
                    .into_iter()
                    .map(|(_, _, message)| message),
            );
            out.extend(
                self.template_warnings_matching(name, profile)
                    .into_iter()
                    .map(|(_, _, message, _)| message),
            );
            if let Some(cloud) = &profile.cloud
                && cloud.ttl.get().is_zero()
            {
                out.push(format!(
                    "[sandbox] profile.{name} cloud.ttl = \"0s\" is invalid — \
                         a cloud sandbox needs a deadline, or it would outlive \
                         the daemon"
                ));
            }
        }
        out
    }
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

#[cfg(test)]
mod secret_tests {
    use super::*;

    #[test]
    fn secret_check_refuses_bad_shapes() {
        // Both a service and a host.
        let both = SandboxSecret {
            service: Some("github".into()),
            host: vec!["api.github.com".into()],
            env: None,
            header: Vec::new(),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
        };
        assert_eq!(
            both.check().err().unwrap(),
            "secret github: declare exactly one of `service` or `host`/`env`"
        );
        // Neither.
        let neither = SandboxSecret {
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            neither.check().err().unwrap(),
            "secret <unnamed>: declare exactly one of `service` or `host`/`env`"
        );
        // A custom secret with no host.
        let no_host = SandboxSecret {
            env: Some("API_KEY".into()),
            source: SecretSource::FromEnv("TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            no_host.check().err().unwrap(),
            "secret API_KEY: a custom secret needs at least one `host`"
        );
        // A custom secret with no env.
        let no_env = SandboxSecret {
            host: vec!["api.example.com".into()],
            source: SecretSource::FromEnv("TOKEN".into()),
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
            source: SecretSource::FromEnv("GH_TOKEN".into()),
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
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            service_header.check().err().unwrap(),
            "secret github: `header` applies only to a custom secret"
        );
        // A relative command.
        let relative = SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::Command("op read x".into()),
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
            source: SecretSource::FromEnv("GH-TOKEN".into()),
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
            source: SecretSource::FromEnv("TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(
            bad_custom.check().err().unwrap(),
            "secret 9BAD: `9BAD` is not a valid environment variable name"
        );
        // Valid service and custom secrets pass.
        let service = SandboxSecret {
            service: Some("github".into()),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
            ..Default::default()
        };
        assert_eq!(service.check(), Ok(()));
        let custom = SandboxSecret {
            host: vec!["api.example.com".into()],
            env: Some("DE_TEST_KEY".into()),
            source: SecretSource::Command("/usr/local/bin/get-key".into()),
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
            source = { from_env = "GH_TOKEN" }

            [[profile.x.secrets]]
            host = ["api.example.com"]
            env = "DE_TEST_KEY"
            source = { command = "/usr/local/bin/get-key" }
        "#;
        let value: toml::Value = toml::from_str(toml).expect("fixture TOML");
        let cfg: crate::config::SandboxConfig = value.try_into().expect("the secret tables decode");
        let secrets = &cfg.profile["x"].secrets;
        assert_eq!(secrets.len(), 2, "both secrets parse: {secrets:?}");
        assert_eq!(secrets[0].service.as_deref(), Some("github"));
        assert_eq!(
            secrets[0].source,
            SecretSource::FromEnv("GH_TOKEN".to_string())
        );
        assert_eq!(secrets[0].check(), Ok(()));
        assert_eq!(secrets[1].host, vec!["api.example.com".to_string()]);
        assert_eq!(secrets[1].env.as_deref(), Some("DE_TEST_KEY"));
        assert_eq!(
            secrets[1].source,
            SecretSource::Command("/usr/local/bin/get-key".to_string())
        );
        assert_eq!(secrets[1].check(), Ok(()));

        // An unknown key in a secret table is a parse error, not a silent
        // ignore: a typo'd secret would otherwise quietly set nothing.
        let bad = r#"
            [profile.x]
            [[profile.x.secrets]]
            service = "github"
            source = { from_env = "GH_TOKEN" }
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
            host: vec!["api.github.com".into()],
            env: None,
            header: Vec::new(),
            source: SecretSource::FromEnv("GH_TOKEN".into()),
        });
        let mut cfg = crate::config::SandboxConfig::default();
        cfg.profile.insert("researcher".into(), profile);
        let warnings = cfg.warnings();
        assert_eq!(
            warnings,
            vec![
                "[sandbox] profile.researcher secret github: declare exactly one of \
                 `service` or `host`/`env`"
            ]
        );
    }

    #[test]
    fn secret_source_forms_parse() {
        for (text, expected) in [
            (
                "source = { from_env = \"GH_TOKEN\" }",
                SecretSource::FromEnv("GH_TOKEN".to_string()),
            ),
            (
                "source = { command = \"/usr/bin/pass show x\" }",
                SecretSource::Command("/usr/bin/pass show x".to_string()),
            ),
            (
                "source = { ref = \"op://vault/item/field\" }",
                SecretSource::Ref("op://vault/item/field".to_string()),
            ),
        ] {
            let toml = format!("[[profile.ci.secrets]]\nservice = \"github\"\n{text}\n");
            let value: toml::Value = toml::from_str(&toml).expect("fixture TOML");
            let cfg: crate::config::SandboxConfig = value.try_into().expect("the secret decodes");
            assert_eq!(
                cfg.profile["ci"].secrets[0].source, expected,
                "`{text}` parses to its variant with the value intact"
            );
        }
    }

    #[test]
    fn secret_source_is_required() {
        for text in [
            "service = \"github\"",
            "service = \"github\"\nsource = { from_env = \"A\", command = \"/b\" }",
            "service = \"github\"\nsource = {}",
        ] {
            let toml = format!("[sandbox.profile.ci]\n[[sandbox.profile.ci.secrets]]\n{text}\n");
            let check = check_text(&toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == crate::config::Severity::Error)
                .collect();
            assert_eq!(
                errors.len(),
                1,
                "`{text}` gives exactly one Error: {:?}",
                check.diagnostics
            );
            assert!(
                errors[0]
                    .path
                    .to_string()
                    .starts_with("sandbox.profile.ci.secrets[0]"),
                "the Error sits under the secret: {}",
                errors[0].path
            );
        }
    }

    #[test]
    fn secret_source_serializes_as_it_parses() {
        for source in [
            SecretSource::FromEnv("GH_TOKEN".to_string()),
            SecretSource::Command("/usr/bin/pass show x".to_string()),
            SecretSource::Ref("op://vault/item/field".to_string()),
        ] {
            let secret = SandboxSecret {
                service: Some("github".into()),
                host: Vec::new(),
                env: None,
                header: Vec::new(),
                source: source.clone(),
            };
            let text = toml::to_string(&secret).expect("serializes");
            assert!(!text.contains("reference"), "no `reference` key: {text}");
            if let SecretSource::Ref(_) = source {
                assert!(text.contains("ref ="), "the key is `ref`: {text}");
            }
            let back: SandboxSecret = toml::from_str(&text).expect("parses back");
            assert_eq!(back.source, source, "round-trips: {text}");
        }
    }

    #[test]
    fn secret_source_missing_in_a_later_element_is_pathed() {
        let text = "[models.default]\nprovider = \"anthropic\"\n\
                    [[sandbox.profile.ci.secrets]]\nservice = \"github\"\n\
                    source = { from_env = \"GH_TOKEN\" }\n\
                    [[sandbox.profile.ci.secrets]]\nservice = \"openai\"\n";
        let check = crate::config::check_config_text(std::path::Path::new("config.toml"), text);
        let errors: Vec<_> = check
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(errors.len(), 1, "{:?}", check.diagnostics);
        assert!(
            errors[0]
                .path
                .to_string()
                .starts_with("sandbox.profile.ci.secrets[1]"),
            "the Error names the second secret: {:?}",
            check.diagnostics
        );
    }

    #[test]
    fn secret_source_old_keys_are_refused() {
        for key in ["from_env", "command", "ref"] {
            let toml = format!(
                "[sandbox.profile.ci]\n[[sandbox.profile.ci.secrets]]\nservice = \"github\"\n\
                 {key} = \"x\"\n"
            );
            let check = check_text(&toml);
            let errors: Vec<_> = check
                .diagnostics
                .iter()
                .filter(|d| d.severity == crate::config::Severity::Error)
                .collect();
            assert_eq!(
                errors.len(),
                1,
                "`{key}` gives exactly one Error: {:?}",
                check.diagnostics
            );
            assert_eq!(
                errors[0].path.to_string(),
                format!("sandbox.profile.ci.secrets[0].{key}"),
                "the Error sits at the removed key"
            );
            assert!(
                errors[0].message.contains("2.18.0") && errors[0].message.contains("source = {"),
                "the message names the removal and the new form: {}",
                errors[0].message
            );
        }
        let toml = "[sandbox.profile.ci]\n[[sandbox.profile.ci.secrets]]\nservice = \"github\"\n\
                    from_env = \"x\"\n";
        let err = check_text(toml)
            .into_config(std::path::Path::new("config.toml"))
            .expect_err("a removed key refuses the config");
        assert!(
            err.downcast_ref::<crate::config::RemovedKeysError>()
                .is_some(),
            "`from_env` refuses with a RemovedKeysError: {err:#}"
        );
    }
}

#[test]
fn sandbox_warnings_name_a_bad_cloud_profile() {
    let mut cfg = crate::config::SandboxConfig::default();

    cfg.profile.insert(
        "b".into(),
        crate::config::SandboxProfile {
            cloud: Some(crate::config::CloudProfile {
                ttl: crate::config::ConfigDuration::from_secs(0),
                ..Default::default()
            }),
            ..Default::default()
        },
    );

    let warnings = cfg.warnings();
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("profile.b") && w.contains("cloud.ttl")),
        "a zero cloud ttl warns, naming the profile: {warnings:?}"
    );
}

#[test]
fn an_unknown_cloud_size_is_a_load_error_at_its_path() {
    let err = toml::from_str::<crate::config::Config>(
        "[sandbox.profile.ci]\ncloud = { size = \"huge\" }\n",
    )
    .expect_err("\"huge\" must not load");
    let message = err.to_string();
    assert!(
        message.contains("size") && message.contains("huge"),
        "the error names the key and the value, got: {message}"
    );
}

#[test]
fn cloud_size_round_trips_as_lowercase_words() {
    for (word, size) in [
        ("included", crate::config::CloudSize::Included),
        ("micro", crate::config::CloudSize::Micro),
        ("small", crate::config::CloudSize::Small),
        ("medium", crate::config::CloudSize::Medium),
        ("large", crate::config::CloudSize::Large),
        ("xl", crate::config::CloudSize::Xl),
    ] {
        let text = format!("[sandbox.profile.ci]\ncloud = {{ size = \"{word}\" }}\n");
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        assert_eq!(
            cfg.sandbox.profile["ci"].cloud.as_ref().unwrap().size,
            size,
            "`{word}` parses"
        );
        let written = toml::to_string(&cfg.sandbox.profile["ci"]).unwrap();
        assert!(
            written.contains(&format!("size = \"{word}\"")),
            "serializes as the lowercase word: {written}"
        );
    }
}

#[test]
fn a_bad_template_profile_is_a_config_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "p".into(),
        crate::config::SandboxProfile {
            template: Some("Bad Tag".into()),
            pull: Some("always".into()),
            ..Default::default()
        },
    );
    let got: Vec<(crate::config::Severity, String, String)> = cfg
        .diagnostics("config.toml")
        .iter()
        .map(|d| (d.severity, d.path.to_string(), d.message.clone()))
        .collect();
    assert_eq!(
        got,
        vec![
            (
                crate::config::Severity::Error,
                "sandbox.profile.p.template".to_string(),
                "[sandbox] profile.p template \"Bad Tag\": an image tag, such as my-env:v1"
                    .to_string()
            ),
            (
                crate::config::Severity::Warning,
                "sandbox.profile.p.pull".to_string(),
                "[sandbox] profile.p pull \"always\": sbx reaches the registry on every create, \
                 which fails while the OS keychain is locked"
                    .to_string()
            ),
        ],
        "exactly the two problems, in order"
    );
}

#[test]
fn a_bad_cloud_platform_is_a_config_error_at_its_key() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "p".into(),
        crate::config::SandboxProfile {
            cloud: Some(crate::config::CloudProfile {
                platform: Some("arm64".into()),
                ..Default::default()
            }),
            ..Default::default()
        },
    );
    let got: Vec<(crate::config::Severity, String, String)> = cfg
        .diagnostics("config.toml")
        .iter()
        .map(|d| (d.severity, d.path.to_string(), d.message.clone()))
        .collect();
    assert_eq!(
        got,
        vec![(
            crate::config::Severity::Error,
            "sandbox.profile.p.cloud.platform".to_string(),
            "[sandbox] profile.p cloud.platform \"arm64\": linux/amd64 or linux/arm64".to_string()
        )],
        "the key splits on `.` into one path segment each"
    );
}

#[test]
fn profile_mount_problems_are_errors() {
    // A refused host mount: `/` (the verdict does not depend on HOME).
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "researcher".into(),
        crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/".into(),
                path: "/mnt/root".into(),
            }],
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    let errors: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "a `/` mount gives exactly one Error: {diagnostics:?}"
    );
    assert_eq!(
        errors[0].path.to_string(),
        "sandbox.profile.researcher.mounts",
        "the Error sits at the mounts key path: {diagnostics:?}"
    );
    assert!(
        errors[0].message.contains("profile.researcher mounts[0]"),
        "the message names the profile and the mount: {:?}",
        errors[0].message
    );

    // A cloud profile with a good mount (`/srv/x` is mountable whatever
    // HOME is): the same Error, not a warning.
    let mut cloud = crate::config::SandboxConfig::default();
    cloud.profile.insert(
        "fit".into(),
        crate::config::SandboxProfile {
            mounts: vec![crate::config::sandbox_mount::SandboxMount {
                writable: false,
                host: "/srv/x".into(),
                path: "/mnt/x".into(),
            }],
            cloud: Some(crate::config::CloudProfile::default()),
            ..Default::default()
        },
    );
    let diagnostics = cloud.diagnostics("config.toml");
    let errors: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "a cloud profile with a mount gives exactly one Error: {diagnostics:?}"
    );
    assert_eq!(
        errors[0].path.to_string(),
        "sandbox.profile.fit.mounts",
        "the Error sits at the mounts key path: {diagnostics:?}"
    );
    assert!(
        errors[0]
            .message
            .contains("a cloud sandbox has no host mounts"),
        "the cloud refusal names the reason: {:?}",
        errors[0].message
    );
    assert!(
        cfg.warnings()
            .iter()
            .any(|w| w.contains("profile.researcher mounts[0]")),
        "the warning list carries the mount refusal too: {:?}",
        cfg.warnings()
    );
}

#[test]
fn sandbox_diagnostics_keep_a_warning_whose_text_says_mounts() {
    // bug-04-2: the operator text of a non-mount `[sandbox]` warning may
    // say "mounts"; its severity and key path must not change.
    let mut cfg = crate::config::SandboxConfig {
        script_profile: Some("nightly mounts".into()),
        ..Default::default()
    };
    let got = cfg.diagnostics("config.toml");
    let script = got
        .iter()
        .find(|d| d.path.to_string() == "sandbox.script_profile")
        .unwrap_or_else(|| {
            panic!(
                "the script_profile warning keeps its key path: {:?}",
                got.iter()
                    .map(|d| (d.severity, d.path.to_string()))
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(
        script.severity,
        crate::config::Severity::Warning,
        "an unknown script_profile stays a Warning even when its value says `mounts`: {got:?}"
    );

    cfg.profile.insert(
        "data mounts".into(),
        crate::config::SandboxProfile {
            network: crate::config::SandboxNetwork::Proxy(Default::default()),
            ..Default::default()
        },
    );
    let got = cfg.diagnostics("config.toml");
    let proxy = got
        .iter()
        .filter(|d| d.path.to_string() == "sandbox")
        .find(|d| d.message.contains("data mounts"))
        .unwrap_or_else(|| {
            panic!(
                "the proxy warning of a profile named `data mounts` is present: {:?}",
                got.iter()
                    .map(|d| (d.severity, d.path.to_string()))
                    .collect::<Vec<_>>()
            )
        });
    assert_eq!(
        proxy.severity,
        crate::config::Severity::Warning,
        "a proxy warning whose profile name says `mounts` stays a Warning: {got:?}"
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

#[test]
fn sandbox_memory_renders_in_sbx_syntax() {
    for (text, sbx) in [("1GiB", "1g"), ("512MiB", "512m"), ("1536MiB", "1536m")] {
        let memory: crate::config::ByteSize = text.parse().expect("a valid size");
        assert_eq!(memory.sbx_form(), sbx, "{text} renders as {sbx}");
    }
}

#[test]
fn sandbox_memory_must_be_whole_mib() {
    for (text, expectation) in [
        ("1536KiB", "a whole number of MiB"),
        ("0B", "at least 1MiB"),
    ] {
        let memory: crate::config::ByteSize = text.parse().expect("a parseable size");
        let cfg = crate::config::SandboxConfig {
            limits: SandboxLimits {
                memory,
                ..Default::default()
            },
            ..Default::default()
        };
        let diagnostics = cfg.diagnostics("config.toml");
        let errors: Vec<_> = diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(
            errors.len(),
            1,
            "memory = {text} gives exactly one Error: {diagnostics:?}"
        );
        assert_eq!(
            errors[0].path.to_string(),
            "sandbox.limits.memory",
            "the Error sits at the key's path: {diagnostics:?}"
        );
        assert!(
            errors[0].message.contains(expectation),
            "the refusal says {expectation}: {:?}",
            errors[0].message
        );
    }

    let refused = toml::from_str::<crate::config::Config>("[sandbox.limits]\nmemory = \"1g\"\n")
        .expect_err("the sbx spelling refuses");
    assert!(
        refused.to_string().contains("invalid size"),
        "the refusal shows the new form: {refused}"
    );
}

#[cfg(test)]
fn check_text(text: &str) -> crate::config::ConfigCheck {
    crate::config::check_config_text(std::path::Path::new("config.toml"), text)
}

#[test]
fn profile_shape_network_forms_parse() {
    let word = |toml_network: &str| -> SandboxNetwork {
        let text = format!("[sandbox.profile.ci]\nnetwork = {toml_network}\n");
        toml::from_str::<crate::config::Config>(&text)
            .unwrap_or_else(|e| panic!("`{toml_network}` parses: {e}"))
            .sandbox
            .profile["ci"]
            .network
            .clone()
    };
    assert_eq!(word("\"none\""), SandboxNetwork::None);
    assert_eq!(
        word("\"proxy\""),
        SandboxNetwork::Proxy(ProxyRules::default())
    );
    assert_eq!(
        word("{ proxy = { allow = [\"a.example\"], deny = [\"b.example\"] } }"),
        SandboxNetwork::Proxy(ProxyRules {
            allow: vec!["a.example".to_string()],
            deny: vec!["b.example".to_string()],
        })
    );
    assert_eq!(
        word("{ proxy = {} }"),
        SandboxNetwork::Proxy(ProxyRules::default())
    );
    let absent: crate::config::Config = toml::from_str("[sandbox.profile.ci]\n").unwrap();
    assert_eq!(absent.sandbox.profile["ci"].network, SandboxNetwork::None);
}

#[test]
fn profile_shape_network_unknown_word_is_an_error() {
    let out = check_text("[sandbox.profile.ci]\nnetwork = \"open\"\n");
    let errors: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "one Error: {:#?}", out.diagnostics);
    assert_eq!(errors[0].path.to_string(), "sandbox.profile.ci.network");
    assert!(
        errors[0].message.contains("\"none\", \"proxy\""),
        "the refusal names the valid words: {}",
        errors[0].message
    );
}

#[test]
fn profile_shape_cloud_table_makes_a_profile_cloud() {
    let no_table = toml::from_str::<crate::config::Config>("[sandbox.profile.ci]\n").unwrap();
    assert_eq!(
        crate::shell::sbx::cloud_plan(&no_table.sandbox.profile["ci"]),
        Ok(None),
        "an absent cloud table is a local profile"
    );

    let empty: crate::config::Config =
        toml::from_str("[sandbox.profile.ci]\ncloud = {}\n").unwrap();
    let plan = crate::shell::sbx::cloud_plan(&empty.sandbox.profile["ci"])
        .expect("an empty cloud table plans")
        .expect("…with a plan");
    assert_eq!(plan.ttl, "1h");
    assert_eq!(plan.size, "small");

    let sized: crate::config::Config =
        toml::from_str("[sandbox.profile.ci]\ncloud = { ttl = \"2h\", size = \"micro\" }\n")
            .unwrap();
    let plan = crate::shell::sbx::cloud_plan(&sized.sandbox.profile["ci"])
        .expect("a sized cloud table plans")
        .expect("…with a plan");
    assert_eq!(plan.ttl, "2h");
    assert_eq!(plan.size, "micro");
}

#[test]
fn profile_shape_cloud_zero_ttl_is_an_error() {
    let out = check_text("[sandbox.profile.ci]\ncloud = { ttl = \"0s\" }\n");
    let errors: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "one Error: {:#?}", out.diagnostics);
    assert_eq!(
        errors[0].path.to_string(),
        "sandbox.profile.ci.cloud.ttl",
        "{:#?}",
        out.diagnostics
    );
    assert!(
        errors[0]
            .message
            .contains("a cloud sandbox needs a deadline"),
        "the refusal says why: {}",
        errors[0].message
    );
}

#[test]
fn profile_shape_cloud_ttl_renders_for_sbx() {
    let render = |text: &str| -> String {
        let text = format!("[sandbox.profile.ci]\ncloud = {{ ttl = \"{text}\" }}\n");
        let cfg: crate::config::Config = toml::from_str(&text).unwrap();
        cfg.sandbox.profile["ci"]
            .cloud
            .as_ref()
            .unwrap()
            .ttl
            .sbx_ttl()
    };
    assert_eq!(render("1d"), "24h");
    assert_eq!(render("1h30m"), "1h30m");
    assert_eq!(render("90s"), "1m30s");
    assert_eq!(render("2h"), "2h");
    assert_eq!(render("45m"), "45m");
}

#[test]
fn profile_shape_moved_profile_keys_are_refused() {
    let new_forms = [
        ("proxy_allow", "network = { proxy = { allow = [...] } }"),
        ("proxy_deny", "network = { proxy = { deny = [...] } }"),
        ("location", "cloud = { … }"),
        ("ttl", "cloud = { ttl = \"1h\" }"),
        ("cloud_size", "cloud = { size = \"small\" }"),
    ];
    for (key, new_form) in new_forms {
        let out = check_text(&format!("[sandbox.profile.ci]\n{key} = \"x\"\n"));
        let errors: Vec<_> = out
            .diagnostics
            .iter()
            .filter(|d| d.severity == crate::config::Severity::Error)
            .collect();
        assert_eq!(
            errors.len(),
            1,
            "`{key}` gives exactly one Error: {:#?}",
            out.diagnostics
        );
        assert_eq!(
            errors[0].path.to_string(),
            format!("sandbox.profile.ci.{key}")
        );
        assert!(
            errors[0].message.contains("2.18.0"),
            "the refusal dates the removal: {}",
            errors[0].message
        );
        assert!(
            errors[0].message.contains(new_form),
            "the refusal names the new form `{new_form}`: {}",
            errors[0].message
        );

        let err = crate::config::parse_config_text(
            std::path::Path::new("config.toml"),
            &format!("[sandbox.profile.ci]\n{key} = \"x\"\n"),
        )
        .expect_err("a moved key refuses the load");
        assert!(
            err.downcast_ref::<crate::config::RemovedKeysError>()
                .is_some(),
            "`{key}` refuses with a RemovedKeysError: {err:#}"
        );
    }
}

#[test]
fn profile_shape_unknown_cloud_key_is_refused() {
    let out = check_text("[sandbox.profile.ci]\ncloud = { sizee = \"small\" }\n");
    let errors: Vec<_> = out
        .diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(errors.len(), 1, "one Error: {:#?}", out.diagnostics);
    assert_eq!(
        errors[0].path.to_string(),
        "sandbox.profile.ci.cloud.sizee",
        "{:#?}",
        out.diagnostics
    );
    assert!(
        errors[0].message.contains("size"),
        "the refusal suggests `size`: {}",
        errors[0].message
    );
}

#[test]
fn a_bad_publish_entry_is_a_config_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "web".into(),
        crate::config::SandboxProfile {
            publish: vec!["0.0.0.0:80:80".to_string()],
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    let errors: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "a bad publish entry gives exactly one Error: {diagnostics:?}"
    );
    assert_eq!(
        (
            errors[0].severity,
            errors[0].path.to_string(),
            &errors[0].message
        ),
        (
            crate::config::Severity::Error,
            "sandbox.profile.web.publish".to_string(),
            &"[sandbox] profile.web publish[0]: port spec \"0.0.0.0:80:80\": only loopback \
              (127.0.0.1) is published; publish another address by hand with sbx port publish"
                .to_string(),
        ),
        "the whole diagnostic: {diagnostics:?}"
    );
}

#[test]
fn a_cloud_profile_with_publish_is_a_config_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "cloudy".into(),
        crate::config::SandboxProfile {
            publish: vec!["8080".to_string()],
            cloud: Some(crate::config::CloudProfile::default()),
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    let errors: Vec<_> = diagnostics
        .iter()
        .filter(|d| d.severity == crate::config::Severity::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "a cloud profile with publish gives exactly one Error: {diagnostics:?}"
    );
    assert_eq!(
        (
            errors[0].severity,
            errors[0].path.to_string(),
            &errors[0].message
        ),
        (
            crate::config::Severity::Error,
            "sandbox.profile.cloudy.publish".to_string(),
            &"[sandbox] profile.cloudy publish: a cloud sandbox publishes no ports yet \
              (publish is local-only until phase 12)"
                .to_string(),
        ),
        "the whole diagnostic: {diagnostics:?}"
    );
}

#[test]
fn a_bad_env_profile_is_a_config_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "web".into(),
        crate::config::SandboxProfile {
            env: std::collections::BTreeMap::from([("1X".to_string(), "v".to_string())]),
            workdir: Some("rel".to_string()),
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.severity, d.path.to_string(), &d.message))
            .collect::<Vec<_>>(),
        vec![
            (
                crate::config::Severity::Error,
                "sandbox.profile.web.env".to_string(),
                &"[sandbox] profile.web env \"1X\": a name is letters, digits and _, not \
                  starting with a digit"
                    .to_string(),
            ),
            (
                crate::config::Severity::Error,
                "sandbox.profile.web.workdir".to_string(),
                &"[sandbox] profile.web workdir \"rel\": an absolute path inside the sandbox"
                    .to_string(),
            ),
        ],
        "the whole diagnostic list, in profile-problem order: {diagnostics:?}"
    );
}

#[test]
fn a_secret_looking_env_key_is_a_warning() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "web".into(),
        crate::config::SandboxProfile {
            env: std::collections::BTreeMap::from([("GITHUB_TOKEN".to_string(), "v".to_string())]),
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.severity, d.path.to_string(), &d.message))
            .collect::<Vec<_>>(),
        vec![(
            crate::config::Severity::Warning,
            "sandbox.profile.web.env".to_string(),
            &"[sandbox] profile.web env \"GITHUB_TOKEN\" looks like a secret: env values sit \
              in config.toml and in sbx's argv; use [[sandbox.profile.web.secrets]] or env_file"
                .to_string(),
        )],
        "the whole diagnostic list: {diagnostics:?}"
    );
}

/// The severity comes from the producer, not the message text: a key whose
/// own text says "looks like a secret" is still an invalid name, an Error,
/// and then a secret-looking name, a Warning (M50 10a, bug-10a-2).
#[test]
fn an_invalid_env_name_mentioning_a_secret_is_an_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "web".into(),
        crate::config::SandboxProfile {
            env: std::collections::BTreeMap::from([(
                "x looks like a secret".to_string(),
                "v".to_string(),
            )]),
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.severity, d.path.to_string(), d.message.clone()))
            .collect::<Vec<_>>(),
        vec![
            (
                crate::config::Severity::Error,
                "sandbox.profile.web.env".to_string(),
                "[sandbox] profile.web env \"x looks like a secret\": a name is letters, digits \
                 and _, not starting with a digit"
                    .to_string(),
            ),
            (
                crate::config::Severity::Warning,
                "sandbox.profile.web.env".to_string(),
                "[sandbox] profile.web env \"x looks like a secret\" looks like a secret: env \
                 values sit in config.toml and in sbx's argv; use \
                 [[sandbox.profile.web.secrets]] or env_file"
                    .to_string(),
            ),
        ],
        "the whole diagnostic list: {diagnostics:?}"
    );
}

#[test]
fn a_cloud_profile_with_a_user_is_a_config_error() {
    let mut cfg = crate::config::SandboxConfig::default();
    cfg.profile.insert(
        "cloudy".into(),
        crate::config::SandboxProfile {
            user: Some("agent".to_string()),
            cloud: Some(crate::config::CloudProfile::default()),
            ..Default::default()
        },
    );
    let diagnostics = cfg.diagnostics("config.toml");
    assert_eq!(
        diagnostics
            .iter()
            .map(|d| (d.severity, d.path.to_string(), &d.message))
            .collect::<Vec<_>>(),
        vec![(
            crate::config::Severity::Error,
            "sandbox.profile.cloudy.user".to_string(),
            &"[sandbox] profile.cloudy user: a cloud sandbox runs commands as its own user \
              (sbx exec --user is local-only)"
                .to_string(),
        )],
        "the whole diagnostic list: {diagnostics:?}"
    );
}

#[test]
fn chat_keys_default_on_and_chat() {
    let built = SandboxConfig::default();
    assert!(built.chat, "chat sandboxing is on by default");
    assert_eq!(built.chat_profile, "chat");
    let loaded: SandboxConfig = toml::from_str("enabled = true\n").expect("a minimal [sandbox]");
    assert!(loaded.chat, "an absent key loads as on");
    assert_eq!(loaded.chat_profile, "chat", "an absent key loads as chat");
}

#[test]
fn a_cloud_chat_profile_is_an_error() {
    let mut cfg = SandboxConfig {
        chat_profile: "remote".into(),
        ..Default::default()
    };
    cfg.profile.insert(
        "remote".into(),
        SandboxProfile {
            cloud: Some(crate::config::CloudProfile::default()),
            ..Default::default()
        },
    );
    let at_key = |cfg: &SandboxConfig| {
        cfg.diagnostics("config.toml")
            .into_iter()
            .find(|d| d.path.to_string() == "sandbox.chat_profile")
            .map(|d| d.severity)
    };
    assert_eq!(
        at_key(&cfg),
        Some(crate::config::Severity::Error),
        "a cloud chat profile"
    );
    cfg.chat_profile = "work".into();
    assert_eq!(
        at_key(&cfg),
        Some(crate::config::Severity::Warning),
        "an undefined chat profile falls back to the built-in"
    );
    cfg.chat_profile = "chat".into();
    assert_eq!(at_key(&cfg), None, "the built-in name needs no definition");
}
