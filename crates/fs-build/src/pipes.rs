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
        self.try_take_within(self.count)
    }

    /// Take the first free pipe, but only while fewer than `limit` of all pipes are held: a lowered limit (the machine guard) counts the
    /// pipes held in the whole set, so it can never allow more runs than `limit`, whichever slots those runs hold.
    ///
    /// # Errors
    /// When a lock file cannot be opened.
    pub fn try_take_within(&self, limit: usize) -> Result<Option<Pipe>> {
        let mut held = 0;
        let mut free = None;
        for number in 1..=self.count {
            let file = OpenOptions::new()
                .create(true)
                .truncate(false)
                .write(true)
                .open(self.dir.join(format!("build.lock.{number}")))?;
            if file.try_lock_exclusive()? {
                if free.is_none() {
                    free = Some(Pipe { file, number });
                }
            } else {
                held += 1;
            }
        }
        // Dropping the other locks gave them back; the one kept is taken only under the limit.
        Ok(free.filter(|_| held < limit))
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

    #[test]
    fn a_lowered_limit_counts_the_held_pipes_of_the_whole_set() {
        let dir = tempfile::tempdir().unwrap();
        let pipes = Pipes::new(dir.path(), 4);
        // two runs hold slots 3 and 4 only (taken when the limit was 4), then the guard lowers the limit to 2
        let a = pipes.try_take().unwrap().unwrap();
        let b = pipes.try_take().unwrap().unwrap();
        let _c = pipes.try_take().unwrap().unwrap();
        let _d = pipes.try_take().unwrap().unwrap();
        drop(a);
        drop(b);
        // slots 1 and 2 are free, but two runs already run: a limit of 2 must not start a third
        assert!(pipes.try_take_within(2).unwrap().is_none());
        assert!(pipes.try_take_within(3).unwrap().is_some());
    }
}
