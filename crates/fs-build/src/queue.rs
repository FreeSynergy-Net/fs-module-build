//! The queue: ask, take a pipe, run, wait.
//!
//! Pattern: Producer–Consumer – every client is a producer (`ask`) and, while it waits for its own run,
//! also a consumer (`pump`): it takes a free pipe and runs the oldest waiting run, whoever asked. A
//! standing service is the same loop without an own run (`fs-build serve`). The run object is the truth.

use std::path::Path;
use std::time::{Duration, Instant};

use crate::run::now;
use crate::{
    BuildRun, CargoRunner, Error, PackageName, Pipes, Result, RunId, RunState, RunStore, Settings,
    What,
};

/// The queue over a store.
pub struct Queue<S: RunStore> {
    settings: Settings,
    store: S,
}

impl<S: RunStore> Queue<S> {
    /// A queue with these settings over this store.
    #[must_use]
    pub fn new(settings: Settings, store: S) -> Self {
        Self { settings, store }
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
        let resolved = repo.canonicalize().unwrap_or_else(|_| repo.to_owned());
        let mut run = BuildRun::ask(
            resolved.clone(),
            what,
            packages,
            asked_by.to_owned(),
            priority.min(9),
        );
        let allowed =
            resolved.starts_with(&self.settings.repo_root) && resolved.join("Cargo.toml").is_file();
        if !allowed {
            run.state = RunState::Refused;
            run.reason = Some("refused-repo".into());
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
        let Some(_pipe) = pipes.try_take()? else {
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
        self.wait_for(id, None)
    }

    /// Like [`Queue::wait`], but gives up after `limit` and returns the run as it is then (not over).
    ///
    /// # Errors
    /// When the run is unknown or the store fails.
    pub fn wait_for(&self, id: &RunId, limit: Option<Duration>) -> Result<BuildRun> {
        let deadline = limit.map(|l| Instant::now() + l);
        loop {
            let run = self.store.get(id)?;
            if run.state.is_over() || deadline.is_some_and(|d| Instant::now() >= d) {
                return Ok(run);
            }
            if !self.pump()? {
                std::thread::sleep(Duration::from_secs(self.settings.poll_seconds));
            }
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
fn process_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}

#[cfg(not(target_os = "linux"))]
fn process_alive(_pid: u32) -> bool {
    true
}

impl From<Error> for std::io::Error {
    fn from(e: Error) -> Self {
        Self::other(e.to_string())
    }
}
