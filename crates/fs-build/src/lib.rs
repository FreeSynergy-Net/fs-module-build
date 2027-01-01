//! `fs-build`: the build queue of FreeSynergy.
//!
//! Pattern: Producer–Consumer (a queue of [`BuildRun`] objects, N consumer pipes) + Command (each job is a
//! stored run with its result) + Facade (one command line call per action). Deviation: the queue is a
//! directory store behind the [`RunStore`] trait until the object host serves the kind (build-queue cut 2.2,
//! interim; the adapter over `ObjectRepository` is a card).

#![warn(missing_docs)]

mod cargo_home;
mod diagnostic;
mod error;
mod guard;
#[cfg(target_os = "linux")]
mod guard_reading;
#[cfg(test)]
mod guard_tests;
mod ids;
mod junit;
mod package;
mod pipes;
mod queue;
mod render;
mod run;
mod runner;
mod settings;
mod source_state;
#[cfg(test)]
mod source_state_tests;
#[cfg(test)]
mod package_tests;
mod store;
mod words;

pub use diagnostic::{Diagnostic, Diagnostics, Level};
pub use error::{Error, Result};
pub use guard::{DiskStep, Limit, Machine, Reading, Unreadable, Verdict, verdict};
#[cfg(target_os = "linux")]
pub use guard_reading::Procfs;
pub use ids::{PackageName, RunId};
pub use pipes::{Pipe, Pipes};
pub use queue::{Queue, process_alive};
pub use render::Rendering;
pub use run::{BuildRun, Counts, RunState, TestCounts, TestFailure, What, now};
pub use runner::CargoRunner;
pub use settings::Settings;
pub use source_state::{SourceState, changed_paths, dirty_of};
pub use store::{Claimer, DirRunStore, RunStore};
pub use words::Words;
