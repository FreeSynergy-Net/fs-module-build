//! The settings of the queue: named data, an optional override file on top.
//!
//! Pattern: Value Object – everything someone might want differently (pipes, folders, environment, the
//! four cargo calls) is read from data; code ships only the default file.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::{Machine, Result};

const DEFAULT: &str = include_str!("../data/default-settings.toml");

/// What the user and the machine set for the queue.
#[derive(Clone, Debug, Deserialize)]
pub struct Settings {
    /// Number of builds at the same time (`build.pipes`).
    pub pipes: usize,
    /// Seconds after which an EMPTY claim file counts as stale (the claimer died before it wrote its process).
    pub stale_claim_seconds: u64,
    /// Cargo jobs per run.
    pub jobs: u32,
    /// Test threads per test run.
    pub test_threads: u32,
    /// The limits of the machine (the guard).
    pub machine: Machine,
    /// The wrapper every run starts through (no core dump, memory limit, time limit); empty = none.
    pub wrapper: Vec<String>,
    /// Folder of the shared `build.lock.N` slot files.
    pub slot_dir: PathBuf,
    /// Folder of the run objects.
    pub runs_dir: PathBuf,
    /// Folder of the full logs.
    pub logs_dir: PathBuf,
    /// Root of the per-worktree target folders.
    pub target_root: PathBuf,
    /// Only repos below this folder may be built.
    pub repo_root: PathBuf,
    /// Extra folders in front of PATH (`$HOME` is replaced).
    pub path_extra: Vec<String>,
    /// Seconds between two looks at the queue.
    pub poll_seconds: u64,
    /// Environment given to cargo.
    pub env: BTreeMap<String, String>,
    /// The cargo arguments of each kind of run, by name.
    pub commands: BTreeMap<String, Vec<String>>,
}

impl Settings {
    /// The shipped defaults.
    ///
    /// # Errors
    /// Only when the shipped file is broken (a test reads it).
    pub fn builtin() -> Result<Self> {
        Ok(toml::from_str(DEFAULT)?)
    }

    /// The defaults, replaced key by key by `file` when it exists (`FS_BUILD_SETTINGS` names it).
    ///
    /// # Errors
    /// When the file exists but is not valid.
    pub fn load(file: Option<&Path>) -> Result<Self> {
        let mut base: toml::Table = toml::from_str(DEFAULT)?;
        if let Some(path) = file.filter(|p| p.exists()) {
            let over: toml::Table = toml::from_str(&std::fs::read_to_string(path)?)?;
            for (k, v) in over {
                base.insert(k, v);
            }
        }
        let settings: Self = base.try_into()?;
        settings.floor()
    }

    /// The floor no override may drop: every run goes through a wrapper that sets no core dump and a memory limit, and the
    /// machine profile is usable WHILE the guard is on (see `Machine::check`; its values are the person's, and the guard can be switched off).
    fn floor(self) -> Result<Self> {
        let text = self.wrapper.join(" ");
        if self.wrapper.is_empty() || !text.contains("ulimit -c 0") || !text.contains("limited.sh")
        {
            return Err(crate::Error::Refused("refused-wrapper"));
        }
        if self.machine.enabled {
            self.machine.check().map_err(crate::Error::Refused)?;
        }
        Ok(self)
    }

    /// PATH with the extra folders in front.
    #[must_use]
    pub fn path_with_extra(&self) -> std::ffi::OsString {
        let home = std::env::var("HOME").unwrap_or_default();
        let mut parts: Vec<PathBuf> = self
            .path_extra
            .iter()
            .map(|p| PathBuf::from(p.replace("$HOME", &home)))
            .collect();
        parts.extend(std::env::split_paths(
            &std::env::var_os("PATH").unwrap_or_default(),
        ));
        std::env::join_paths(parts).unwrap_or_default()
    }

    /// The target folder of a checkout: `<target_root>/<name>/<name>`, the shape build-slot.sh uses for a main checkout.
    #[must_use]
    pub fn target_of(&self, repo: &Path) -> PathBuf {
        let name = repo.file_name().map_or_else(
            || "root".to_owned(),
            |n| n.to_string_lossy().trim_start_matches('.').to_owned(),
        );
        self.target_root.join(&name).join(&name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_defaults_load_and_name_four_calls() {
        let s = Settings::builtin().unwrap();
        assert!(s.pipes >= 1);
        for k in ["check", "clippy", "build", "test"] {
            assert!(s.commands.contains_key(k), "{k}");
        }
    }

    #[test]
    fn an_override_cannot_remove_the_limits() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("s.toml");
        std::fs::write(&f, "wrapper = []\n").unwrap();
        assert!(Settings::load(Some(&f)).is_err());
    }

    #[test]
    fn an_override_file_wins_per_key() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("s.toml");
        std::fs::write(&f, "pipes = 1\n").unwrap();
        assert_eq!(Settings::load(Some(&f)).unwrap().pipes, 1);
    }
}
