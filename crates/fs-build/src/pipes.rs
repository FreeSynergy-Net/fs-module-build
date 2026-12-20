//! The pipes: N slots taken through the shared lock files.
//!
//! Pattern: Object Pool – at most N builds run at once; a pipe is `build.lock.<i>` locked with flock, the
//! same files build-slot.sh uses, so old and new callers share ONE slot budget (cut A2). A pipe is released
//! when it is dropped; the child process never inherits it (files are opened close-on-exec).

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use fs4::fs_std::FileExt;

use crate::Result;

/// The set of pipes.
#[derive(Debug)]
pub struct Pipes {
    dir: PathBuf,
    count: usize,
}

/// One taken pipe; dropping it frees the slot.
#[derive(Debug)]
pub struct Pipe {
    file: File,
    /// Which slot (1-based).
    pub number: usize,
}

impl Pipes {
    /// `count` pipes whose lock files live in `dir`.
    #[must_use]
    pub fn new(dir: &Path, count: usize) -> Self {
        Self {
            dir: dir.to_owned(),
            count: count.max(1),
        }
    }

    /// Take the first free pipe, or none when all are busy.
    ///
    /// # Errors
    /// When a lock file cannot be opened.
    pub fn try_take(&self) -> Result<Option<Pipe>> {
        for number in 1..=self.count {
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(self.dir.join(format!("build.lock.{number}")))?;
            if file.try_lock_exclusive()? {
                return Ok(Some(Pipe { file, number }));
            }
        }
        Ok(None)
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        let _ = FileExt::unlock(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_pipes_serve_two_takers_and_a_dropped_pipe_is_free_again() {
        let dir = tempfile::tempdir().unwrap();
        let pipes = Pipes::new(dir.path(), 2);
        let a = pipes.try_take().unwrap().unwrap();
        let b = pipes.try_take().unwrap().unwrap();
        assert_ne!(a.number, b.number);
        assert!(pipes.try_take().unwrap().is_none());
        drop(a);
        assert!(pipes.try_take().unwrap().is_some());
    }
}
