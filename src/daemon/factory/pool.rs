//! The sandboxes that the runs work in. A commit under review has one: its
//! gates make it, and the reviewer's commands take it over. A step of the
//! architect has one of the same kind for its commands. The executor has
//! another, which it keeps from one phase to the next. No two runs share one,
//! and `[factory.sandboxes]` says how many there are; past that a step waits
//! for its place.
//!
//! An executor's sandbox holds nothing between two of its steps that is not on
//! the run's branch or in its cache. So one that is not in use gives way to
//! whoever waits, or a run could wait for a place that it holds itself.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;

use crate::config::{Config, ConfigHandle, SandboxConfig, SandboxNetwork, SandboxProfile};
use crate::daemon::executor::ghost_sandbox::{STARTUP_SWEEP_WAIT, SandboxState};
use crate::daemon::executor::sbx_budget::{create_refusal, meminfo, running_memory};
use crate::daemon::factory::cache::BuildCache;
use crate::daemon::factory::sandbox::FactorySandbox;
use crate::daemon::utils::sh_single_quote;
use crate::factory::placement::place_executor;
use crate::factory::role_tools::CommandPlace;
use crate::factory::stop::StopSignal;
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

/// What a step waits for when a place is free and the memory for it is not.
const MEMORY_IS_SHORT: &str = "a sandbox: [sandbox] max_memory is used up";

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

/// What the executor's step needs a sandbox for.
pub struct ForExecutor<'a> {
    pub run: &'a str,
    /// The profile that the repository's own configuration names.
    pub profile: Option<&'a str>,
    pub cache: Option<BuildCache>,
    /// The network rule that lets rexyMCP reach its model from in there.
    /// `None` for DaemonEye's executor, whose model is called from this host:
    /// then only its commands are in the sandbox, which can be a cloud one.
    pub model: Option<&'a str>,
}

/// A run's place for its checks, taken before its sandbox is there.
struct Slot {
    cloud: bool,
    commit: String,
    sandbox: Option<Arc<FactorySandbox>>,
}

/// A run's place for its executor.
struct ExecutorSlot {
    cloud: bool,
    /// See [`made_with`].
    made_with: String,
    /// When a cloud one is too old for another step.
    old_at: Option<Instant>,
    /// Whether a step works in it, or it is being made.
    busy: bool,
    /// Whether its sandbox is being removed, by its own run or by another that
    /// waits. The place is taken until that is done.
    leaving: bool,
    sandbox: Option<Arc<FactorySandbox>>,
}

/// What an executor's sandbox is made with. One that was made with something
/// else is not used again.
fn made_with(config: &Config, profile: &str, model: Option<&str>) -> String {
    let entry = config.sandbox.factory_profile(profile);
    format!("{profile} {model:?} {entry:?}")
}

/// An executor's place that is given up. It is free when this value goes.
struct Leaving<'a> {
    places: &'a RunSandboxes,
    run: String,
    sandbox: Option<Arc<FactorySandbox>>,
}

impl Leaving<'_> {
    async fn close(self) {
        if let Some(sandbox) = &self.sandbox {
            sandbox.close().await;
        }
    }
}

impl Drop for Leaving<'_> {
    fn drop(&mut self) {
        self.places.slots().executors.remove(&self.run);
        self.places.changed.notify_waiters();
    }
}

/// The places that are taken, each by its run.
#[derive(Default)]
struct Slots {
    checks: BTreeMap<String, Slot>,
    executors: BTreeMap<String, ExecutorSlot>,
}

/// Takes a place, and gives the profile for it, when there is one. An error is
/// for a person.
type Take<'a> = dyn Fn(&Config, &Profiles) -> Result<Option<String>, String> + Sync + 'a;

/// The sandboxes of every run.
#[derive(Default)]
pub struct RunSandboxes {
    state: Arc<SandboxState>,
    slots: Mutex<Slots>,
    /// The runs a person stopped, until they are driven again.
    stopping: Mutex<BTreeSet<String>>,
    /// The runs whose step waits for a place, each with what it waits for.
    waiting: Mutex<BTreeMap<String, &'static str>>,
    changed: tokio::sync::Notify,
}

impl RunSandboxes {
    pub fn new(state: Arc<SandboxState>) -> Self {
        RunSandboxes {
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
        self.release_checks(wanted.run).await;
        let take = |config: &Config, profiles: &Profiles| self.take_place(config, profiles, wanted);
        let as_it_is = |_: &mut SandboxProfile| Ok(());
        loop {
            let place = self.wait_for_place(config, wanted.run, wanted.profile, &take);
            let (config, profile) = place.await?;
            let opened = self
                .open(
                    &config,
                    wanted.run,
                    &profile,
                    wanted.cache.clone(),
                    &as_it_is,
                )
                .await;
            match opened {
                Ok(sandbox) => return self.fill(sandbox, wanted).await,
                Err(e) => {
                    self.release_checks(wanted.run).await;
                    // Something else took the memory since the look.
                    if fits(&self.state, &config, &profile) {
                        return Err(NoSandbox::Failed(e));
                    }
                }
            }
        }
    }

    /// The executor's sandbox: the one the run has, or else a new one, once
    /// there is a place for it. It is the caller's until
    /// [`executor_rests`](Self::executor_rests).
    pub async fn executor(
        &self,
        config: &ConfigHandle,
        wanted: &ForExecutor<'_>,
    ) -> Result<Arc<FactorySandbox>, NoSandbox> {
        if let Some(sandbox) = self.kept_executor(&config.current(), wanted) {
            return Ok(sandbox);
        }
        self.release_executor(wanted.run).await;
        let take =
            |config: &Config, profiles: &Profiles| self.take_executor(config, profiles, wanted);
        let with_model = |profile: &mut SandboxProfile| match (&mut profile.network, wanted.model) {
            (_, None) => Ok(()),
            (SandboxNetwork::None, _) => {
                Err("sandbox unavailable: its profile has network = \"none\", \
                 so the executor cannot reach its model"
                    .to_string())
            }
            (SandboxNetwork::Proxy(rules), Some(model)) => {
                rules.allow.push(model.to_string());
                Ok(())
            }
        };
        loop {
            let place = self.wait_for_place(config, wanted.run, wanted.profile, &take);
            let (config, profile) = place.await?;
            let mut entry = config.sandbox.factory_profile(&profile).unwrap_or_default();
            if let Err(e) = with_model(&mut entry) {
                self.release_executor(wanted.run).await;
                return Err(NoSandbox::Blocked(e));
            }
            let opened = self
                .open(
                    &config,
                    wanted.run,
                    &profile,
                    wanted.cache.clone(),
                    &with_model,
                )
                .await;
            match opened {
                Ok(sandbox) => {
                    let sandbox = Arc::new(sandbox);
                    if let Some(slot) = self.slots().executors.get_mut(wanted.run) {
                        slot.sandbox = Some(Arc::clone(&sandbox));
                    }
                    return Ok(sandbox);
                }
                Err(e) => {
                    self.release_executor(wanted.run).await;
                    if fits(&self.state, &config, &profile) {
                        return Err(NoSandbox::Failed(e));
                    }
                }
            }
        }
    }

    /// The executor's step is over: its sandbox stays, but it may give way.
    pub fn executor_rests(&self, run: &str) {
        if let Some(slot) = self.slots().executors.get_mut(run) {
            slot.busy = false;
        }
        self.changed.notify_waiters();
    }

    /// Opens a sandbox for the run in the place it has. `change` has the last
    /// word on its profile.
    async fn open(
        &self,
        config: &Arc<Config>,
        run: &str,
        profile: &str,
        cache: Option<BuildCache>,
        change: &(dyn Fn(&mut SandboxProfile) -> Result<(), String> + Sync),
    ) -> Result<FactorySandbox, String> {
        // Until then a sandbox of the daemon before this one may still use
        // the cache.
        self.state
            .wait_for_startup_sweep(STARTUP_SWEEP_WAIT)
            .await?;
        let mut sandbox = with_cache(config, cache, profile).await;
        if let Some(mut entry) = sandbox.factory_profile(profile) {
            change(&mut entry)?;
            sandbox.profile.insert(profile.to_string(), entry);
        }
        // New for each sandbox: the name of a removed one can live on in sbx's
        // logs.
        let suffix = &uuid::Uuid::new_v4().simple().to_string()[..4];
        let id = format!("{run}-{suffix}");
        let sbx = self.state.sbx_runner();
        FactorySandbox::open(&self.state, &sbx, &sandbox, &id, profile).await
    }

    async fn fill(
        &self,
        sandbox: FactorySandbox,
        wanted: &Wanted<'_>,
    ) -> Result<Arc<FactorySandbox>, NoSandbox> {
        let sandbox = Arc::new(sandbox);
        if let Some(slot) = self.slots().checks.get_mut(wanted.run) {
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
            self.release_checks(wanted.run).await;
            return Err(NoSandbox::Failed(e));
        }
        Ok(sandbox)
    }

    /// The run's sandbox when it is for this commit.
    fn held(&self, wanted: &Wanted<'_>) -> Option<Arc<FactorySandbox>> {
        let slots = self.slots();
        let slot = slots.checks.get(wanted.run)?;
        (slot.commit == wanted.commit)
            .then(|| slot.sandbox.clone())
            .flatten()
    }

    fn slots(&self) -> std::sync::MutexGuard<'_, Slots> {
        self.slots.lock().unwrap_or_log()
    }

    /// The run's executor sandbox, when it is as a new one would be. It is
    /// in use from here on.
    fn kept_executor(
        &self,
        config: &Config,
        wanted: &ForExecutor<'_>,
    ) -> Option<Arc<FactorySandbox>> {
        let profiles = Profiles::of(config, wanted.profile).ok()?;
        let mut slots = self.slots();
        let slot = slots.executors.get_mut(wanted.run)?;
        let profile = match slot.cloud {
            true => profiles.cloud?,
            false => profiles.local?,
        };
        let is_old = slot.old_at.is_some_and(|at| Instant::now() >= at);
        if is_old || slot.busy || slot.made_with != made_with(config, &profile, wanted.model) {
            return None;
        }
        let sandbox = slot.sandbox.clone()?;
        slot.busy = true;
        Some(sandbox)
    }

    /// Takes a place for the run with `take`, as soon as there is one. Gives
    /// the profile for it, and the configuration as it is then.
    async fn wait_for_place(
        &self,
        config: &ConfigHandle,
        run: &str,
        own_profile: Option<&str>,
        take: &Take<'_>,
    ) -> Result<(Arc<Config>, String), NoSandbox> {
        let mut waits = None;
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            // A change from here on ends the wait below.
            changed.as_mut().enable();
            if self.stopping.lock().unwrap_or_log().contains(run) {
                let why = "the run was stopped while it waited for a sandbox";
                return Err(NoSandbox::Failed(why.to_string()));
            }
            let current = config.current();
            let profiles = Profiles::of(&current, own_profile).map_err(NoSandbox::Blocked)?;
            if let Some(profile) = take(&current, &profiles).map_err(NoSandbox::Blocked)? {
                return Ok((current, profile));
            }
            if self.one_gives_way(run).await {
                continue;
            }
            let what = self.what_is_short(&current, &profiles);
            waits
                .get_or_insert_with(|| Waits::new(&self.waiting, run))
                .says(what);
            let _ = tokio::time::timeout(LOOK_AGAIN, changed).await;
        }
    }

    /// What a step that found no place waits for. A person can mend a full
    /// memory budget, and the limits alone do not tell that it is that.
    fn what_is_short(&self, config: &Config, profiles: &Profiles) -> &'static str {
        let slots = self.slots();
        let (limits, held, local_fits) = self.room(config, profiles, &slots);
        match profiles.local.is_some() && held.local < limits.local && !local_fits {
            true => MEMORY_IS_SHORT,
            false => "a sandbox",
        }
    }

    fn take_place(
        &self,
        config: &Config,
        profiles: &Profiles,
        wanted: &Wanted<'_>,
    ) -> Result<Option<String>, String> {
        let mut slots = self.slots();
        let (limits, held, local_fits) = self.room(config, profiles, &slots);
        let (cloud, profile) = match place(&limits, &held, local_fits) {
            Placement::Local => (false, profiles.local.clone()),
            Placement::Cloud => (true, profiles.cloud.clone()),
            Placement::Wait => return Ok(None),
        };
        let Some(profile) = profile else {
            return Ok(None);
        };
        let slot = Slot {
            cloud,
            commit: wanted.commit.to_string(),
            sandbox: None,
        };
        slots.checks.insert(wanted.run.to_string(), slot);
        Ok(Some(profile))
    }

    /// rexyMCP never goes to the cloud: its model may be on a network that only
    /// this host reaches.
    fn take_executor(
        &self,
        config: &Config,
        profiles: &Profiles,
        wanted: &ForExecutor<'_>,
    ) -> Result<Option<String>, String> {
        if wanted.model.is_some() {
            let profile = profiles.local.as_ref().ok_or(
                "the executor needs a local sandbox, and [factory.sandboxes] or the repository's \
                 own profile gives it none",
            )?;
            if let Some(why) = refusal(config, profile, &[]) {
                return Err(format!(
                    "a sandbox of the profile {profile} can never start: {why}"
                ));
            }
        }
        let mut slots = self.slots();
        let (limits, held, local_fits) = self.room(config, profiles, &slots);
        let placed = match wanted.model {
            Some(_) => place_executor(&limits, &held, local_fits),
            None => place(&limits, &held, local_fits),
        };
        let (cloud, profile) = match placed {
            Placement::Local => (false, profiles.local.clone()),
            Placement::Cloud => (true, profiles.cloud.clone()),
            Placement::Wait => return Ok(None),
        };
        let Some(profile) = profile else {
            return Ok(None);
        };
        // A cloud sandbox ends when its time is up, whatever runs in it. Half
        // of it is left for a step that begins in one that is there.
        let entry = config.sandbox.factory_profile(&profile);
        let ends_after = entry.and_then(|e| e.cloud).map(|cloud| cloud.ttl.get());
        let slot = ExecutorSlot {
            cloud,
            old_at: ends_after.map(|ttl| Instant::now() + ttl / 2),
            made_with: made_with(config, &profile, wanted.model),
            busy: true,
            leaving: false,
            sandbox: None,
        };
        slots.executors.insert(wanted.run.to_string(), slot);
        Ok(Some(profile))
    }

    /// The limits, what is taken of them, and whether the memory budget has
    /// room for one more local sandbox.
    fn room(
        &self,
        config: &Config,
        profiles: &Profiles,
        slots: &Slots,
    ) -> (SandboxLimits, Held, bool) {
        let kinds = (slots.checks.values().map(|slot| slot.cloud))
            .chain(slots.executors.values().map(|slot| slot.cloud));
        let mut held = Held::default();
        for cloud in kinds {
            *(if cloud {
                &mut held.cloud
            } else {
                &mut held.local
            }) += 1;
        }
        let limits = SandboxLimits {
            local: config.factory.sandboxes.local,
            cloud: config.factory.sandboxes.cloud,
        };
        let local = profiles.local.as_ref();
        let local_fits = local.is_some_and(|name| fits(&self.state, config, name));
        (limits, held, local_fits)
    }

    /// Removes an executor's sandbox that no step works in, `run`'s own before
    /// another's. False when there is none.
    async fn one_gives_way(&self, run: &str) -> bool {
        let leaving = {
            let mut slots = self.slots();
            let rests = |slot: &ExecutorSlot| !slot.busy && slot.sandbox.is_some();
            let own = slots.executors.get(run).is_some_and(rests);
            let mut others = slots.executors.iter();
            let whose = match own {
                true => Some(run.to_string()),
                false => others
                    .find(|(_, slot)| rests(slot))
                    .map(|(run, _)| run.clone()),
            };
            whose.and_then(|whose| self.leaves(&mut slots, &whose))
        };
        let Some(leaving) = leaving else { return false };
        log::info!("the executor's sandbox of run {} gives way", leaving.run);
        leaving.close().await;
        true
    }

    /// Takes the sandbox out of the run's executor slot. `None` when there is
    /// no slot, or it is on its way out already.
    fn leaves(&self, slots: &mut Slots, run: &str) -> Option<Leaving<'_>> {
        let slot = slots.executors.get_mut(run).filter(|slot| !slot.leaving)?;
        slot.leaving = true;
        Some(Leaving {
            places: self,
            run: run.to_string(),
            sandbox: slot.sandbox.take(),
        })
    }

    /// Removes the run's sandboxes, and gives their places free once they are
    /// gone.
    pub async fn release(&self, run: &str) {
        self.release_checks(run).await;
        self.release_executor(run).await;
    }

    /// [`release`](Self::release) for the sandbox of the checks alone.
    pub async fn release_checks(&self, run: &str) {
        let sandbox = match self.slots().checks.get_mut(run) {
            None => return,
            Some(slot) => slot.sandbox.take(),
        };
        if let Some(sandbox) = sandbox {
            sandbox.close().await;
        }
        self.slots().checks.remove(run);
        self.changed.notify_waiters();
    }

    /// [`release`](Self::release) for the executor's sandbox alone. The place is
    /// free afterwards, whoever removed the sandbox.
    pub async fn release_executor(&self, run: &str) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let leaving = {
                let mut slots = self.slots();
                if !slots.executors.contains_key(run) {
                    return;
                }
                self.leaves(&mut slots, run)
            };
            match leaving {
                Some(leaving) => return leaving.close().await,
                // Another run's step removes it just now.
                None => {
                    let _ = tokio::time::timeout(LOOK_AGAIN, changed).await;
                }
            }
        }
    }

    /// What the run's step waits for, if it does.
    pub fn waits(&self, run: &str) -> Option<&'static str> {
        self.waiting.lock().unwrap_or_log().get(run).copied()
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

/// Says what a run waits for, for as long as it lives.
struct Waits<'a> {
    waiting: &'a Mutex<BTreeMap<String, &'static str>>,
    run: &'a str,
}

impl<'a> Waits<'a> {
    fn new(waiting: &'a Mutex<BTreeMap<String, &'static str>>, run: &'a str) -> Self {
        Waits { waiting, run }
    }

    fn says(&self, what: &'static str) {
        let mut waiting = self.waiting.lock().unwrap_or_log();
        if waiting.insert(self.run.to_string(), what) != Some(what) {
            log::info!("run {} waits for {what}", self.run);
        }
    }
}

impl Drop for Waits<'_> {
    fn drop(&mut self) {
        self.waiting.lock().unwrap_or_log().remove(self.run);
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
pub struct InCheckout(pub Arc<FactorySandbox>, pub StopSignal);

#[async_trait]
impl CommandPlace for InCheckout {
    async fn run(&self, command: &str, limit: Duration) -> Result<(Option<i32>, String), String> {
        let command = format!("exec bash -c {}", sh_single_quote(command));
        let ran = self.0.exec_until(&self.1, CHECKOUT, &command, limit).await;
        if let Err(e) = &ran
            && !self.1.is_set()
        {
            self.0.look_after(e).await;
        }
        ran.map(|ran| (ran.code, ran.output))
    }

    fn lost(&self) -> Option<String> {
        self.0.lost()
    }
}
