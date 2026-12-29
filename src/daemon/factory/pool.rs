//! The sandboxes that the runs' checks work in. A commit under review has one:
//! its gates make it, and the reviewer's commands take it over. A run holds at
//! most one, no two runs share one, and `[factory.sandboxes]` says how many
//! there are; past that a step waits for its place.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::config::{Config, ConfigHandle, SandboxConfig};
use crate::daemon::executor::ghost_sandbox::{STARTUP_SWEEP_WAIT, SandboxState};
use crate::daemon::executor::sbx_budget::{create_refusal, meminfo, running_memory};
use crate::daemon::factory::cache::BuildCache;
use crate::daemon::factory::sandbox::FactorySandbox;
use crate::daemon::utils::sh_single_quote;
use crate::factory::role_tools::CommandPlace;
use crate::factory::{Held, Placement, SandboxLimits, place};
use crate::shell::sbx::{SandboxKind, sandbox_name};
use crate::util::UnpoisonExt;

#[cfg(test)]
#[path = "pool_tests.rs"]
mod tests;

/// The checkout's directory in the sandbox's home.
pub const CHECKOUT: &str = "checkout";

/// How often a waiting step looks again without being told: the memory that a
/// chat's or a ghost's sandbox holds is freed without a word to the factory.
const LOOK_AGAIN: Duration = Duration::from_secs(5);

/// Why a step has no sandbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSandbox {
    /// A person has to change the configuration.
    Blocked(String),
    /// It may work later.
    Failed(String),
}

/// The commit a step needs a checkout of.
pub struct Wanted<'a> {
    pub run: &'a str,
    pub repo: &'a Path,
    pub branch: &'a str,
    pub commit: &'a str,
    /// The profile that the repository's own configuration names.
    pub profile: Option<&'a str>,
    /// A directory on the host for the way in.
    pub work: &'a Path,
    /// Where the repository's builds are kept.
    pub cache: Option<BuildCache>,
}

/// A run's place, taken before its sandbox is there.
struct Slot {
    cloud: bool,
    commit: String,
    sandbox: Option<Arc<FactorySandbox>>,
}

/// The sandboxes of every run's checks.
#[derive(Default)]
pub struct CheckSandboxes {
    state: Arc<SandboxState>,
    slots: Mutex<BTreeMap<String, Slot>>,
    /// The runs a person stopped, until they are driven again.
    stopping: Mutex<BTreeSet<String>>,
    changed: tokio::sync::Notify,
}

impl CheckSandboxes {
    pub fn new(state: Arc<SandboxState>) -> Self {
        CheckSandboxes {
            state,
            ..Default::default()
        }
    }

    /// A sandbox with a checkout of the commit at [`CHECKOUT`]: the one the
    /// run has for it, or else a new one, once there is a place for it.
    pub async fn checkout(
        &self,
        config: &ConfigHandle,
        wanted: &Wanted<'_>,
    ) -> Result<Arc<FactorySandbox>, NoSandbox> {
        if let Some(sandbox) = self.held(wanted) {
            match sandbox.put_back(CHECKOUT, wanted.commit).await {
                Ok(()) => return Ok(sandbox),
                // A person can remove it, and a cloud one has an end.
                Err(e) => log::warn!("run {} gets a new sandbox: {e}", wanted.run),
            }
        }
        self.release(wanted.run).await;
        let run = self.state.sbx_runner();
        loop {
            let (config, profile) = self.wait_for_place(config, wanted).await?;
            // New for each sandbox: the name of a removed one can live on in
            // sbx's logs.
            let suffix = &uuid::Uuid::new_v4().simple().to_string()[..4];
            let id = format!("{}-{suffix}", wanted.run);
            // Until then a sandbox of the daemon before this one may still use
            // the cache.
            let swept = self.state.wait_for_startup_sweep(STARTUP_SWEEP_WAIT);
            if let Err(e) = swept.await {
                self.release(wanted.run).await;
                return Err(NoSandbox::Failed(e));
            }
            let sandbox = with_cache(&config, wanted.cache.clone(), &profile).await;
            match FactorySandbox::open(&self.state, &run, &sandbox, &id, &profile).await {
                Ok(sandbox) => return self.fill(sandbox, wanted).await,
                Err(e) => {
                    self.release(wanted.run).await;
                    // Something else took the memory since the look.
                    if fits(&self.state, &config, &profile) {
                        return Err(NoSandbox::Failed(e));
                    }
                }
            }
        }
    }

    async fn fill(
        &self,
        sandbox: FactorySandbox,
        wanted: &Wanted<'_>,
    ) -> Result<Arc<FactorySandbox>, NoSandbox> {
        let sandbox = Arc::new(sandbox);
        if let Some(slot) = self.slots.lock().unwrap_or_log().get_mut(wanted.run) {
            slot.sandbox = Some(Arc::clone(&sandbox));
        }
        let put = sandbox
            .put_commit(
                wanted.repo,
                wanted.branch,
                wanted.commit,
                CHECKOUT,
                wanted.work,
            )
            .await;
        if let Err(e) = put {
            self.release(wanted.run).await;
            return Err(NoSandbox::Failed(e));
        }
        Ok(sandbox)
    }

    /// The run's sandbox when it is for this commit.
    fn held(&self, wanted: &Wanted<'_>) -> Option<Arc<FactorySandbox>> {
        let slots = self.slots.lock().unwrap_or_log();
        let slot = slots.get(wanted.run)?;
        (slot.commit == wanted.commit)
            .then(|| slot.sandbox.clone())
            .flatten()
    }

    /// Takes a place for the run, as soon as there is one. Gives the profile
    /// for it, and the configuration as it is then.
    async fn wait_for_place(
        &self,
        config: &ConfigHandle,
        wanted: &Wanted<'_>,
    ) -> Result<(Arc<Config>, String), NoSandbox> {
        let mut told = false;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            // A change from here on ends the wait below.
            changed.as_mut().enable();
            if self.stopping.lock().unwrap_or_log().contains(wanted.run) {
                let why = "the run was stopped while it waited for a sandbox";
                return Err(NoSandbox::Failed(why.to_string()));
            }
            let current = config.current();
            let profiles = Profiles::of(&current, wanted.profile).map_err(NoSandbox::Blocked)?;
            if let Some(profile) = self.take_place(&current, &profiles, wanted) {
                return Ok((current, profile));
            }
            if !told {
                log::info!("run {} waits for a sandbox", wanted.run);
                told = true;
            }
            let _ = tokio::time::timeout(LOOK_AGAIN, changed).await;
        }
    }

    fn take_place(
        &self,
        config: &Config,
        profiles: &Profiles,
        wanted: &Wanted<'_>,
    ) -> Option<String> {
        let mut slots = self.slots.lock().unwrap_or_log();
        let cloud = slots.values().filter(|slot| slot.cloud).count();
        let held = Held {
            local: slots.len() - cloud,
            cloud,
        };
        let local_fits = profiles
            .local
            .as_ref()
            .is_some_and(|name| fits(&self.state, config, name));
        let limits = SandboxLimits {
            local: config.factory.sandboxes.local,
            cloud: config.factory.sandboxes.cloud,
        };
        let (cloud, profile) = match place(&limits, &held, local_fits) {
            Placement::Local => (false, profiles.local.clone()?),
            Placement::Cloud => (true, profiles.cloud.clone()?),
            Placement::Wait => return None,
        };
        let slot = Slot {
            cloud,
            commit: wanted.commit.to_string(),
            sandbox: None,
        };
        slots.insert(wanted.run.to_string(), slot);
        Some(profile)
    }

    /// Removes the run's sandbox, and gives its place free once it is gone.
    pub async fn release(&self, run: &str) {
        let sandbox = match self.slots.lock().unwrap_or_log().get_mut(run) {
            None => return,
            Some(slot) => slot.sandbox.take(),
        };
        if let Some(sandbox) = sandbox {
            sandbox.close().await;
        }
        self.slots.lock().unwrap_or_log().remove(run);
        self.changed.notify_waiters();
    }

    /// Whether a person has stopped the run: it then waits no more.
    pub fn stopping(&self, run: &str, yes: bool) {
        let mut stopping = self.stopping.lock().unwrap_or_log();
        if yes {
            stopping.insert(run.to_string());
        } else {
            stopping.remove(run);
        }
        drop(stopping);
        self.changed.notify_waiters();
    }
}

/// The profile for each kind of place that the configuration allows.
#[derive(Debug, PartialEq, Eq)]
struct Profiles {
    local: Option<String>,
    cloud: Option<String>,
}

impl Profiles {
    /// `own`, the repository's profile, stands for the factory's of its kind.
    /// An error is something only a person can put right: with it, a step
    /// would wait for ever or work in the wrong kind of sandbox.
    fn of(config: &Config, own: Option<&str>) -> Result<Profiles, String> {
        let factory = &config.factory.sandboxes;
        let is_cloud = |name: &str| match config.sandbox.factory_profile(name) {
            None => Err(format!("there is no [sandbox.profile.{name}]")),
            Some(profile) => Ok(profile.cloud.is_some()),
        };
        if factory.local == 0 && factory.cloud == 0 {
            return Err("[factory.sandboxes] allows no sandbox: local and cloud are 0".into());
        }
        let own_is_cloud = own.map(is_cloud).transpose()?;
        let pick = |cloud: bool, theirs: Option<&str>| {
            let mine = own.filter(|_| own_is_cloud == Some(cloud));
            mine.or(theirs).map(str::to_string)
        };
        let local = pick(false, Some(&factory.local_profile)).filter(|_| factory.local > 0);
        let cloud = pick(true, factory.cloud_profile.as_deref()).filter(|_| factory.cloud > 0);
        if let Some(name) = &local
            && is_cloud(name)?
        {
            return Err(format!(
                "[factory.sandboxes] local_profile {name} is a cloud profile"
            ));
        }
        if factory.cloud > 0 {
            let name = cloud
                .as_deref()
                .ok_or("[factory.sandboxes] cloud has no cloud_profile")?;
            if !is_cloud(name)? {
                return Err(format!(
                    "[factory.sandboxes] cloud_profile {name} has no cloud table"
                ));
            }
        } else if let Some(name) = &local
            && let Some(why) = refusal(config, name, &[])
        {
            return Err(format!(
                "a sandbox of the profile {name} can never start: {why}"
            ));
        }
        Ok(Profiles { local, cloud })
    }
}

/// The sandbox section for a sandbox of `profile`, with the cache in it. The
/// cache's size is read off the runtime, since it can hold many files.
async fn with_cache(
    config: &Arc<Config>,
    cache: Option<BuildCache>,
    profile: &str,
) -> SandboxConfig {
    let Some(cache) = cache else {
        return config.sandbox.clone();
    };
    let (from, name) = (Arc::clone(config), profile.to_string());
    let made = tokio::task::spawn_blocking(move || cache.into_profile(&from.sandbox, &name));
    made.await.unwrap_or_else(|e| {
        log::warn!("no build cache for this sandbox: {e}");
        config.sandbox.clone()
    })
}

/// Whether the memory budget has room for a sandbox of the profile now.
fn fits(state: &SandboxState, config: &Config, profile: &str) -> bool {
    refusal(config, profile, &running_memory(state)).is_none()
}

fn refusal(config: &Config, profile: &str, running: &[(String, u64)]) -> Option<String> {
    let entry = config.sandbox.factory_profile(profile).unwrap_or_default();
    let name = sandbox_name(SandboxKind::Factory, "next");
    create_refusal(
        &config.sandbox,
        &name,
        &entry,
        meminfo().as_deref(),
        running,
    )
}

/// A reviewer's commands, in the checkout of its sandbox.
pub struct InCheckout(pub Arc<FactorySandbox>);

#[async_trait]
impl CommandPlace for InCheckout {
    async fn run(&self, command: &str, limit: Duration) -> Result<(Option<i32>, String), String> {
        let command = format!("exec bash -c {}", sh_single_quote(command));
        let ran = self.0.exec(CHECKOUT, &command, limit).await?;
        Ok((ran.code, ran.output))
    }
}
