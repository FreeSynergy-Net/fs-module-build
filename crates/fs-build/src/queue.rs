//! The queue: ask, take a pipe, run, wait.
//!
//! Pattern: Producer–Consumer – every client is a producer (`ask`) and, while it waits for its own run,
//! also a consumer (`pump`): it takes a free pipe and runs the oldest waiting run, whoever asked. A
//! standing service is the same loop without an own run (`fs-build serve`). The run object is the truth.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::run::now;
use crate::{
    BuildRun, CargoRunner, Error, PackageName, Pipes, Reading, Result, RunId, RunState, RunStore,
    Settings, Verdict, What, verdict,
};

/// The queue over a store.
pub struct Queue<S: RunStore> {
    settings: Settings,
    store: S,
    reading: Box<dyn Reading + Send + Sync>,
}

impl<S: RunStore> Queue<S> {
    /// A queue with these settings over this store.
    #[must_use]
    pub fn new(settings: Settings, store: S) -> Self {
        #[cfg(target_os = "linux")]
        let reading: Box<dyn Reading + Send + Sync> = Box::new(crate::Procfs);
        #[cfg(not(target_os = "linux"))]
        let reading: Box<dyn Reading + Send + Sync> = Box::new(crate::Unreadable);
        Self {
            settings,
            store,
            reading,
        }
    }

    /// The same queue with another reading of the machine (a test hands in a fake one).
    #[must_use]
    pub fn with_reading(mut self, reading: Box<dyn Reading + Send + Sync>) -> Self {
        self.reading = reading;
        self
    }

    /// How many pipes the machine allows right now, and the limit that lowered it.
    #[must_use]
    pub fn guard(&self) -> Verdict {
        verdict(
            &self.settings.machine,
            self.settings.pipes,
            self.reading.as_ref(),
        )
    }

    /// The store (to read runs).
    #[must_use]
    pub fn store(&self) -> &S {
        &self.store
    }

    /// Ask for a run. A request outside the allowed folder or without a `Cargo.toml` is stored as a
    /// refused run with its reason, so it is visible like any other.
    ///
    /// # Errors
    /// When the store cannot be written.
    pub fn ask(
        &self,
        repo: &Path,
        what: What,
        packages: Vec<PackageName>,
        asked_by: &str,
        priority: u8,
    ) -> Result<BuildRun> {
        self.ask_with_config(repo, what, packages, asked_by, priority, None)
    }

    /// [`Queue::ask`] with a cargo config file (`--config <file>`, for example the `.fs/ci-patch.toml` of a patch-only head): it
    /// must be a file below the allowed folder, else the run is stored as refused (`refused-config`).
    ///
    /// # Errors
    /// When the store cannot be written.
    pub fn ask_with_config(
        &self,
        repo: &Path,
        what: What,
        packages: Vec<PackageName>,
        asked_by: &str,
        priority: u8,
        config: Option<&Path>,
    ) -> Result<BuildRun> {
        let resolved = repo.canonicalize().unwrap_or_else(|_| repo.to_owned());
        let mut run = BuildRun::ask(
            resolved.clone(),
            what,
            packages,
            asked_by.to_owned(),
            priority.min(9),
        );
        // Both sides canonical, so a folder reached through a link or a Windows verbatim path is compared as what it is.
        let root = self
            .settings
            .repo_root
            .canonicalize()
            .unwrap_or_else(|_| self.settings.repo_root.clone());
        let allowed = resolved.starts_with(&root) && resolved.join("Cargo.toml").is_file();
        let config = config.map(|c| c.canonicalize().unwrap_or_else(|_| c.to_owned()));
        let config_ok = config
            .as_ref()
            .is_none_or(|c| c.starts_with(&root) && c.is_file());
        run.config = config;
        if !allowed {
            run.state = RunState::Refused;
            run.reason = Some("refused-repo".into());
            run.ended_at = Some(now());
        } else if !config_ok {
            run.state = RunState::Refused;
            run.reason = Some("refused-config".into());
            run.ended_at = Some(now());
        } else if !self.settings.commands.contains_key(what.name()) {
            run.state = RunState::Refused;
            run.reason = Some("refused-what".into());
            run.ended_at = Some(now());
        }
        self.store.put(&run)?;
        Ok(run)
    }

    /// Take a free pipe and run the oldest waiting run (lowest priority number first, then oldest).
    /// Returns whether a run was executed.
    ///
    /// # Errors
    /// When the store or the log cannot be written.
    pub fn pump(&self) -> Result<bool> {
        self.pump_with(&self.guard())
    }

    /// [`Queue::pump`] under ONE verdict of the guard (a waiting loop reads the machine once per turn and uses the verdict for the
    /// start and for its message).
    ///
    /// # Errors
    /// When the store or the log cannot be written.
    pub fn pump_with(&self, guard: &Verdict) -> Result<bool> {
        self.rescue_dead_workers()?;
        let mut waiting: Vec<_> = self
            .store
            .list()?
            .into_iter()
            .filter(|r| r.state == RunState::Waiting)
            .collect();
        if waiting.is_empty() {
            return Ok(false);
        }
        let pipes = Pipes::new(&self.settings.slot_dir, self.settings.pipes);
        let Some(_pipe) = pipes.try_take_within(guard.pipes)? else {
            return Ok(false);
        };
        waiting.sort_by(|a, b| (a.priority, &a.id).cmp(&(b.priority, &b.id)));
        for mut run in waiting {
            if !self.store.claim(&run.id)? {
                continue;
            }
            run.state = RunState::Running;
            run.started_at = Some(now());
            run.worker = Some(std::process::id());
            self.store.put(&run)?;
            CargoRunner::new(&self.settings).execute(&mut run)?;
            self.store.put(&run)?;
            return Ok(true);
        }
        Ok(false)
    }

    /// Wait until the run is over, driving the queue meanwhile.
    ///
    /// # Errors
    /// When the run is unknown or the store fails.
    pub fn wait(&self, id: &RunId) -> Result<BuildRun> {
        let mut said = None;
        loop {
            let run = self.store.get(id)?;
            if run.state.is_over() {
                return Ok(run);
            }
            let guard = self.guard();
            if !self.pump_with(&guard)? {
                // A limit of the machine that holds the queue is named once per change, so a waiting caller knows why.
                let limit = guard.limit;
                if limit.is_some() && limit != said {
                    eprintln!(
                        "fs-build: waiting, {}",
                        limit.as_ref().map(ToString::to_string).unwrap_or_default()
                    );
                }
                said = limit;
                std::thread::sleep(Duration::from_secs(self.settings.poll_seconds));
            }
        }
    }

    /// Look at a run until it is over or `limit` has passed, and return it as it is then. It NEVER runs anything: the
    /// runs belong to the waiting command lines and to `fs-build serve`, so a deadline always holds (an MCP call must
    /// not carry someone else's whole build).
    ///
    /// # Errors
    /// When the run is unknown or the store fails.
    pub fn wait_for(&self, id: &RunId, limit: Duration) -> Result<BuildRun> {
        let deadline = Instant::now() + limit;
        loop {
            let run = self.store.get(id)?;
            if run.state.is_over() || Instant::now() >= deadline {
                return Ok(run);
            }
            self.rescue_dead_workers()?;
            std::thread::sleep(
                Duration::from_secs(self.settings.poll_seconds)
                    .min(deadline.saturating_duration_since(Instant::now())),
            );
        }
    }

    /// The standing service: drive the queue forever.
    ///
    /// # Errors
    /// When the store fails.
    pub fn serve(&self) -> Result<()> {
        loop {
            if !self.pump()? {
                std::thread::sleep(Duration::from_secs(self.settings.poll_seconds));
            }
        }
    }

    /// A run whose worker process is gone is failed with that reason, so nothing waits for it forever.
    fn rescue_dead_workers(&self) -> Result<()> {
        // A claim whose process is gone (it died between the claim and the start), or an empty claim older than the
        // time of the settings, is given back: the run is taken again.
        for run in self
            .store
            .list()?
            .into_iter()
            .filter(|r| r.state == RunState::Waiting)
        {
            let stale = self.store.claimer(&run.id)?.is_some_and(|c| match c.pid {
                Some(pid) => !process_alive(pid),
                None => c.age_seconds > self.settings.stale_claim_seconds,
            });
            if stale {
                self.store.release_claim(&run.id)?;
            }
        }
        for mut run in self
            .store
            .list()?
            .into_iter()
            .filter(|r| r.state == RunState::Running)
        {
            if run.worker.is_some_and(|pid| !process_alive(pid)) {
                run.state = RunState::Failed;
                run.reason = Some("the worker process ended before the run did".into());
                run.ended_at = Some(now());
                self.store.put(&run)?;
            }
        }
        Ok(())
    }
}

#[cfg(target_os = "linux")]
/// Whether a process of this machine is still there (Linux: its `/proc` entry; elsewhere always true, so a claim is never robbed).
#[must_use]
pub fn process_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

#[cfg(not(target_os = "linux"))]
/// Whether a process of this machine is still there (not known here: always true, so a claim is never robbed).
#[must_use]
pub fn process_alive(_pid: u32) -> bool {
    true
}

impl From<Error> for std::io::Error {
    fn from(e: Error) -> Self {
        Self::other(e.to_string())
    }
}

#[cfg(test)]
#[path = "queue_tests.rs"]
mod tests;
