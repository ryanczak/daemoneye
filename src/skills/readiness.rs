//! Readiness: what a skill needs from the daemon host (its OS, binaries and
//! environment variables) against what the host has. Never a refusal — the
//! caller reports what is missing and the user decides (design § 2.3).

/// One missing thing, readable: `os: macos`, `bin: jq`, `any of: rg, ag`,
/// `env: GEMINI_API_KEY`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Missing {
    Os(String),
    Bin(String),
    AnyBins(Vec<String>),
    Env(String),
}

impl std::fmt::Display for Missing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Missing::Os(os) => write!(f, "os: {os}"),
            Missing::Bin(bin) => write!(f, "bin: {bin}"),
            Missing::AnyBins(bins) => write!(f, "any of: {}", bins.join(", ")),
            Missing::Env(name) => write!(f, "env: {name}"),
        }
    }
}

/// The host facts readiness is checked against, so tests inject a fake
/// instead of touching the real `PATH`, environment and OS.
pub trait HostProbe {
    fn on_path(&self, bin: &str) -> bool;
    fn env_set(&self, name: &str) -> bool;
    fn os(&self) -> &'static str;
}

/// The real host probe: `PATH` lookups for executables, the process
/// environment, and `std::env::consts::OS` (`macos` for `darwin`).
pub struct RealHost;

impl HostProbe for RealHost {
    fn on_path(&self, bin: &str) -> bool {
        crate::util::on_path(bin)
    }

    fn env_set(&self, name: &str) -> bool {
        std::env::var_os(name).is_some()
    }

    fn os(&self) -> &'static str {
        match std::env::consts::OS {
            "darwin" => "macos",
            "linux" => "linux",
            "windows" => "windows",
            other => other,
        }
    }
}

/// The requirements a skill declared, normalised (design § 2.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requirements {
    pub os: Vec<String>,
    pub bins: Vec<String>,
    pub any_bins: Vec<Vec<String>>,
    pub env: Vec<String>,
}

impl Requirements {
    /// True when the host has everything: the OS matches, every binary is
    /// on `PATH`, at least one of each any-of set is on `PATH`, and every
    /// environment variable is set. No requirement at all is ready.
    pub fn satisfied_by(&self, host: &dyn HostProbe) -> bool {
        self.missing(host).is_empty()
    }

    /// What the host is missing, in declaration order: OS, binaries,
    /// any-of sets, environment variables.
    pub fn missing(&self, host: &dyn HostProbe) -> Vec<Missing> {
        let mut out = Vec::new();
        if !self.os.is_empty() && !self.os.iter().any(|os| os == host.os()) {
            out.push(Missing::Os(self.os.join(", ")));
        }
        for bin in &self.bins {
            if !host.on_path(bin) {
                out.push(Missing::Bin(bin.clone()));
            }
        }
        for group in &self.any_bins {
            if !group.iter().any(|bin| host.on_path(bin)) {
                out.push(Missing::AnyBins(group.clone()));
            }
        }
        for name in &self.env {
            if !host.env_set(name) {
                out.push(Missing::Env(name.clone()));
            }
        }
        out
    }
}
