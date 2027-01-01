//! The run object: one build or check, its request, its state and its result.
//!
//! Pattern: Command – a stored request with its outcome; the state moves only forward
//! (waiting → running → done / failed / refused).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{Diagnostic, PackageName, RunId};

/// What kind of run is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum What {
    /// `cargo check`.
    Check,
    /// `cargo clippy`.
    Clippy,
    /// `cargo build` (never a release build).
    Build,
    /// Tests (`cargo nextest`), not served yet.
    Test,
    /// An `.rpm` of a folders-only package, made from the repo's `.fs/release.toml` (no cargo, no signing, no publishing).
    Rpm,
}

impl What {
    /// The name the settings use for this kind.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Check => "check",
            Self::Clippy => "clippy",
            Self::Build => "build",
            Self::Test => "test",
            Self::Rpm => "rpm",
        }
    }

    /// Read a kind from the edge.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [Self::Check, Self::Clippy, Self::Build, Self::Test, Self::Rpm]
            .into_iter()
            .find(|w| w.name() == text)
    }
}

/// Where a run is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    /// In the queue.
    Waiting,
    /// A pipe holds it.
    Running,
    /// Cargo finished without an error.
    Done,
    /// Cargo finished with errors, or could not start.
    Failed,
    /// Refused before cargo ran.
    Refused,
}

impl RunState {
    /// The word name of the state.
    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Refused => "refused",
        }
    }

    /// No further change will happen.
    #[must_use]
    pub fn is_over(self) -> bool {
        matches!(self, Self::Done | Self::Failed | Self::Refused)
    }
}

/// The counts that lead every answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Counts {
    /// Errors (each listed once).
    pub errors: usize,
    /// Warnings (each listed once).
    pub warnings: usize,
}

/// The counts of a test run.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestCounts {
    /// Tests that passed.
    pub passed: usize,
    /// Tests that failed.
    pub failed: usize,
    /// Tests that were skipped or ignored.
    pub skipped: usize,
}

/// One failed test with what it said.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestFailure {
    /// The test (`binary::path`).
    pub name: String,
    /// The first line of the failure.
    pub message: String,
    /// The output of the test, as nextest reported it.
    pub output: String,
}

/// One build or check as an object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BuildRun {
    /// Its id.
    pub id: RunId,
    /// The repo folder.
    pub repo: PathBuf,
    /// What is asked.
    pub what: What,
    /// The packages (`-p`), empty = the workspace.
    pub packages: Vec<PackageName>,
    /// Who asked (the seat or the process).
    pub asked_by: String,
    /// 0 = first.
    pub priority: u8,
    /// Where it is.
    pub state: RunState,
    /// Moments, milliseconds since the epoch.
    pub asked_at: u128,
    /// When a pipe took it.
    pub started_at: Option<u128>,
    /// When it ended.
    pub ended_at: Option<u128>,
    /// The sorted result.
    pub diagnostics: Vec<Diagnostic>,
    /// Counts of the result.
    pub counts: Counts,
    /// Counts of a test run (zero for the other kinds).
    #[serde(default)]
    pub tests: TestCounts,
    /// The failed tests of a test run.
    #[serde(default)]
    pub failed_tests: Vec<TestFailure>,
    /// The process that holds the run while it is running (to notice a dead worker).
    pub worker: Option<u32>,
    /// The full raw log (a file, never /tmp).
    pub log: Option<PathBuf>,
    /// Why it was refused or could not start (a word name or a short fact).
    pub reason: Option<String>,
    /// The commit of the repo folder when the run started (`git rev-parse HEAD`); `None` when git could not be asked.
    #[serde(default)]
    pub head: Option<String>,
    /// Whether a tracked file other than the two patch files was changed when the run started; `None` with `head`.
    #[serde(default)]
    pub dirty: Option<bool>,
    /// The git blob ids of `.cargo/config.toml` and `.fs/ci-patch.toml` as they were when the run started
    /// (`path=<id>` or `path=absent`, space separated); `None` with `head`.
    #[serde(default)]
    pub patch: Option<String>,
    /// Whether one of those two files differed from the commit when the run started; `None` with `head`.
    #[serde(default)]
    pub patch_differs: Option<bool>,
    /// A cargo config file the run was asked to build with (`--config <file>`, an absolute path below the allowed folder), if any.
    #[serde(default)]
    pub config: Option<PathBuf>,
    /// The git blob id of that file as it was when the run started (the content the run built with); `None` without a config or when git could not be asked.
    #[serde(default)]
    pub config_id: Option<String>,
}

impl BuildRun {
    /// A new waiting run.
    #[must_use]
    pub fn ask(
        repo: PathBuf,
        what: What,
        packages: Vec<PackageName>,
        asked_by: String,
        priority: u8,
    ) -> Self {
        Self {
            id: RunId::fresh(),
            repo,
            what,
            packages,
            asked_by,
            priority,
            state: RunState::Waiting,
            asked_at: now(),
            started_at: None,
            ended_at: None,
            diagnostics: Vec::new(),
            counts: Counts::default(),
            tests: TestCounts::default(),
            failed_tests: Vec::new(),
            worker: None,
            log: None,
            reason: None,
            head: None,
            dirty: None,
            patch: None,
            patch_differs: None,
            config: None,
            config_id: None,
        }
    }
}

/// Now, in milliseconds since the epoch.
#[must_use]
pub fn now() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_run_of_before_the_head_was_recorded_still_reads() {
        let mut value = serde_json::to_value(BuildRun::ask(
            "/x".into(),
            What::Check,
            vec![],
            "t".into(),
            5,
        ))
        .expect("json");
        let object = value.as_object_mut().expect("object");
        for key in [
            "head",
            "dirty",
            "patch",
            "patch_differs",
            "config",
            "config_id",
        ] {
            object.remove(key);
        }
        let run: BuildRun = serde_json::from_value(value).expect("an old record reads");
        assert_eq!(
            (run.head, run.dirty, run.patch, run.patch_differs),
            (None, None, None, None)
        );
    }
}
