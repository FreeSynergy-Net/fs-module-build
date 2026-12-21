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
        // Both sides canonical, so a folder reached through a link or a Windows verbatim path is compared as what it is.
        let root = self
            .settings
            .repo_root
            .canonicalize()
            .unwrap_or_else(|_| self.settings.repo_root.clone());
        let allowed = resolved.starts_with(&root) && resolved.join("Cargo.toml").is_file();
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
        loop {
            let run = self.store.get(id)?;
            if run.state.is_over() {
                return Ok(run);
            }
            if !self.pump()? {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DirRunStore;

    fn queue(dir: &Path) -> Queue<DirRunStore> {
        let mut s = Settings::builtin().unwrap();
        s.runs_dir = dir.join("runs");
        s.logs_dir = dir.join("logs");
        s.slot_dir = dir.to_owned();
        s.repo_root = dir.to_owned();
        s.poll_seconds = 1;
        let store = DirRunStore::open(&s.runs_dir).unwrap();
        Queue::new(s, store)
    }

    fn repo(dir: &Path) -> std::path::PathBuf {
        let r = dir.join("r");
        std::fs::create_dir_all(&r).unwrap();
        std::fs::write(r.join("Cargo.toml"), "").unwrap();
        r
    }

    #[test]
    fn a_wait_with_a_limit_returns_at_its_deadline_and_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let q = queue(dir.path());
        let run = q
            .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
            .unwrap();
        let start = Instant::now();
        let seen = q.wait_for(&run.id, Duration::from_millis(300)).unwrap();
        assert_eq!(seen.state, RunState::Waiting, "the waiter did not run it");
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claim_whose_process_really_ended_is_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let q = queue(dir.path());
        let run = q
            .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
            .unwrap();
        assert!(q.store().claim(&run.id).unwrap());
        // the claimer ends: a child that ran and was waited for names a process id that is gone
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let gone = child.id();
        child.wait().unwrap();
        std::fs::write(
            dir.path()
                .join("runs")
                .join(format!("{}.claim", run.id.as_str())),
            gone.to_string(),
        )
        .unwrap();
        q.rescue_dead_workers().unwrap();
        assert!(q.store().claim(&run.id).unwrap(), "the run is taken again");
    }

    #[test]
    fn an_empty_claim_older_than_the_setting_is_stale_a_young_one_is_not() {
        let dir = tempfile::tempdir().unwrap();
        let mut q = queue(dir.path());
        let run = q
            .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
            .unwrap();
        std::fs::write(
            dir.path()
                .join("runs")
                .join(format!("{}.claim", run.id.as_str())),
            "",
        )
        .unwrap();
        q.rescue_dead_workers().unwrap();
        assert!(
            !q.store().claim(&run.id).unwrap(),
            "a young empty claim is kept (the claimer is writing it)"
        );
        q.settings.stale_claim_seconds = 0;
        std::thread::sleep(std::time::Duration::from_millis(1100));
        q.rescue_dead_workers().unwrap();
        assert!(q.store().claim(&run.id).unwrap());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_claim_of_a_dead_process_is_given_back() {
        let dir = tempfile::tempdir().unwrap();
        let q = queue(dir.path());
        let run = q
            .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
            .unwrap();
        std::fs::write(
            dir.path()
                .join("runs")
                .join(format!("{}.claim", run.id.as_str())),
            "4294967290",
        )
        .unwrap();
        assert!(!q.store().claim(&run.id).unwrap());
        q.rescue_dead_workers().unwrap();
        assert!(
            q.store().claim(&run.id).unwrap(),
            "the run can be taken again"
        );
    }

    #[test]
    fn a_repo_outside_the_root_is_stored_as_refused() {
        let dir = tempfile::tempdir().unwrap();
        let q = queue(dir.path());
        let run = q
            .ask(Path::new("/etc"), What::Check, vec![], "t", 5)
            .unwrap();
        assert_eq!(run.state, RunState::Refused);
    }
}
