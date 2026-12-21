//! Where the runs live.
//!
//! Pattern: Repository – the queue is the store: a run is written whole, read whole, listed by age, and a
//! waiting run is claimed by exactly one worker. `DirRunStore` keeps one JSON file per run (interim, see lib).

use std::fs;
use std::path::{Path, PathBuf};

use crate::{BuildRun, Error, Result, RunId};

/// A claim as found: the process that wrote it (none while the file is still empty) and its age.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Claimer {
    /// The process that made the claim, when the file names one.
    pub pid: Option<u32>,
    /// Seconds since the claim file was made.
    pub age_seconds: u64,
}

/// The contract of the run store.
pub trait RunStore: Send + Sync {
    /// Write a run (create or replace), whole and atomically.
    ///
    /// # Errors
    /// When the store cannot be written.
    fn put(&self, run: &BuildRun) -> Result<()>;
    /// Read one run.
    ///
    /// # Errors
    /// [`Error::UnknownRun`] when there is none.
    fn get(&self, id: &RunId) -> Result<BuildRun>;
    /// All runs, oldest first.
    ///
    /// # Errors
    /// When the store cannot be read.
    fn list(&self) -> Result<Vec<BuildRun>>;
    /// Claim a waiting run for this worker; true for exactly one caller.
    ///
    /// # Errors
    /// When the store cannot be written.
    fn claim(&self, id: &RunId) -> Result<bool>;
    /// Who holds the claim of a run, and for how long; none when there is no claim.
    ///
    /// # Errors
    /// When the store cannot be read.
    fn claimer(&self, id: &RunId) -> Result<Option<Claimer>>;
    /// Give a claim back, so the run can be claimed again (its claimer is gone).
    ///
    /// # Errors
    /// When the store cannot be written.
    fn release_claim(&self, id: &RunId) -> Result<()>;
}

/// One JSON file per run in one folder.
#[derive(Debug)]
pub struct DirRunStore {
    dir: PathBuf,
}

impl DirRunStore {
    /// Open (and create) the folder.
    ///
    /// # Errors
    /// When the folder cannot be made.
    pub fn open(dir: &Path) -> Result<Self> {
        fs::create_dir_all(dir)?;
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    fn file(&self, id: &RunId) -> PathBuf {
        self.dir.join(format!("{}.json", id.as_str()))
    }
}

impl RunStore for DirRunStore {
    fn put(&self, run: &BuildRun) -> Result<()> {
        let tmp = self
            .dir
            .join(format!(".{}.{}.tmp", run.id.as_str(), std::process::id()));
        fs::write(&tmp, serde_json::to_vec_pretty(run)?)?;
        fs::rename(&tmp, self.file(&run.id))?;
        Ok(())
    }

    fn get(&self, id: &RunId) -> Result<BuildRun> {
        match fs::read(self.file(id)) {
            Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Error::UnknownRun),
            Err(e) => Err(e.into()),
        }
    }

    fn list(&self) -> Result<Vec<BuildRun>> {
        let mut runs = Vec::new();
        for entry in fs::read_dir(&self.dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json")
                && let Ok(run) = serde_json::from_slice::<BuildRun>(&fs::read(&path)?)
            {
                runs.push(run);
            }
        }
        runs.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(runs)
    }

    fn claim(&self, id: &RunId) -> Result<bool> {
        let claim = self.dir.join(format!("{}.claim", id.as_str()));
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(claim)
        {
            Ok(mut file) => {
                // The claim names its process, so a claim whose process is gone can be given back.
                std::io::Write::write_all(&mut file, std::process::id().to_string().as_bytes())?;
                Ok(true)
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(e) => Err(e.into()),
        }
    }

    fn claimer(&self, id: &RunId) -> Result<Option<Claimer>> {
        let path = self.dir.join(format!("{}.claim", id.as_str()));
        match fs::read_to_string(&path) {
            Ok(text) => {
                let age_seconds = fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .ok()
                    .and_then(|t| t.elapsed().ok())
                    .map_or(0, |d| d.as_secs());
                Ok(Some(Claimer {
                    pid: text.trim().parse().ok(),
                    age_seconds,
                }))
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn release_claim(&self, id: &RunId) -> Result<()> {
        match fs::remove_file(self.dir.join(format!("{}.claim", id.as_str()))) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::What;

    fn run() -> BuildRun {
        BuildRun::ask("/x".into(), What::Check, vec![], "test".into(), 5)
    }

    #[test]
    fn a_run_is_read_back_whole_and_listed() {
        let dir = tempfile::tempdir().unwrap();
        let s = DirRunStore::open(dir.path()).unwrap();
        let r = run();
        s.put(&r).unwrap();
        assert_eq!(s.get(&r.id).unwrap(), r);
        assert_eq!(s.list().unwrap().len(), 1);
        assert!(matches!(
            s.get(&RunId::parse("nope").unwrap()),
            Err(Error::UnknownRun)
        ));
    }

    #[test]
    fn a_claim_names_the_process_that_made_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = DirRunStore::open(dir.path()).unwrap();
        let r = run();
        s.put(&r).unwrap();
        assert!(s.claim(&r.id).unwrap());
        assert_eq!(
            s.claimer(&r.id).unwrap().unwrap().pid,
            Some(std::process::id())
        );
        s.release_claim(&r.id).unwrap();
        assert!(
            s.claim(&r.id).unwrap(),
            "a released claim can be made again"
        );
    }

    #[test]
    fn exactly_one_caller_claims_a_run() {
        let dir = tempfile::tempdir().unwrap();
        let s = DirRunStore::open(dir.path()).unwrap();
        let r = run();
        s.put(&r).unwrap();
        assert!(s.claim(&r.id).unwrap());
        assert!(!s.claim(&r.id).unwrap());
    }
}
