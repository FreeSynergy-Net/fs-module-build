//! The queue as the tools see it.
//!
//! Pattern: Adapter – implements the port of fs-mcp (`BuildPort`) over `fs_build::Queue`; no logic of its own.

use std::path::Path;
use std::time::Duration;

use fs_build::{
    BuildRun, DirRunStore, Error, PackageName, Queue, Rendering, RunId, RunStore, What, Words,
};
use fs_kernel_mcp::serve::build::{BuildPort, PortError, RunReport, RunSummary};

/// The queue behind the tools.
pub struct QueuePort {
    queue: Queue<DirRunStore>,
    words: Words,
    longest_wait: u64,
}

impl QueuePort {
    /// A port over `queue`; a wait never lasts longer than `longest_wait` seconds, whatever is asked.
    pub fn new(queue: Queue<DirRunStore>, longest_wait: u64) -> Self {
        Self {
            queue,
            words: Words::builtin(),
            longest_wait,
        }
    }
}

fn summary(run: &BuildRun) -> RunSummary {
    RunSummary {
        run: run.id.as_str().to_owned(),
        state: run.state.word().to_owned(),
        what: run.what.name().to_owned(),
        repo: run
            .repo
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        asked_by: run.asked_by.clone(),
        errors: run.counts.errors as u64,
        warnings: run.counts.warnings as u64,
    }
}

fn port_error(e: Error, words: &Words) -> PortError {
    match e {
        Error::UnknownRun => PortError::UnknownRun,
        Error::Refused(why) => PortError::Refused(words.say(why).to_owned()),
        other => PortError::Failed(other.to_string()),
    }
}

impl BuildPort for QueuePort {
    fn ask(
        &self,
        repo: &str,
        what: &str,
        packages: &[String],
        asked_by: &str,
        priority: u8,
    ) -> Result<RunSummary, PortError> {
        let to_port = |e| port_error(e, &self.words);
        let what = What::parse(what)
            .ok_or_else(|| PortError::Refused(self.words.say("refused-what").to_owned()))?;
        let packages = packages
            .iter()
            .map(|p| PackageName::parse(p))
            .collect::<Result<Vec<_>, _>>()
            .map_err(to_port)?;
        let run = self
            .queue
            .ask(Path::new(repo), what, packages, asked_by, priority)
            .map_err(to_port)?;
        Ok(summary(&run))
    }

    fn result(&self, run: &str, wait: Duration) -> Result<RunReport, PortError> {
        let to_port = |e| port_error(e, &self.words);
        let id = RunId::parse(run).map_err(to_port)?;
        let limit = wait.min(Duration::from_secs(self.longest_wait));
        let run = self.queue.wait_for(&id, Some(limit)).map_err(to_port)?;
        Ok(RunReport {
            summary: summary(&run),
            over: run.state.is_over(),
            answer: Rendering::new(&self.words).answer(&run),
        })
    }

    fn list(&self) -> Result<Vec<RunSummary>, PortError> {
        let runs = self
            .queue
            .store()
            .list()
            .map_err(|e| port_error(e, &self.words))?;
        Ok(runs.iter().map(summary).collect())
    }
}
