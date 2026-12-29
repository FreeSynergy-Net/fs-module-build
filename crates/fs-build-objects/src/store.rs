//! The run store over the object host.
//!
//! Pattern: Repository over a Port. A run is the object of the kind `build-run`; its diagnostics and failed tests follow it as objects of
//! their own kinds (a part holds at most 1024 rows and a run can have more messages). The state moves only FORWARD (waiting -> running ->
//! done / failed / refused, nothing out of a finished state); the one step back is `release_claim` (running -> waiting) for a dead worker.
//! A claim is an update waiting -> running under the expected revision: a `changed` refusal is a lost race, never an error.

use fs_build::{BuildRun, Claimer, Error, Result, RunId, RunState, RunStore};

use crate::map::{
    MAX_DIAGNOSTICS, MAX_FAILURES, diagnostic_of, diagnostic_row, failure_of, failure_row,
    run_changes, run_of, run_row,
};
use crate::port::{ObjId, PortError, Row, RunPort, Stored};
use crate::time::to_text;

/// The kind of a run.
pub const RUN: &str = "build-run";
/// The kind of a diagnostic.
pub const DIAGNOSTIC: &str = "build-diagnostic";
/// The kind of a failed test.
pub const FAILURE: &str = "build-test-failure";
/// The most rows of one `create_many` block.
pub const BLOCK_ROWS: usize = 500;
/// The most bytes of one block (1 MiB).
pub const BLOCK_BYTES: usize = 1024 * 1024;

/// The store.
pub struct ObjectRunStore<P: RunPort> {
    port: P,
    now: fn() -> u128,
    pid: u32,
    alive: fn(u32) -> bool,
}

/// A claim older than this is taken back even when its process looks alive (a lease; the pid may have been reused).
pub const LEASE_SECONDS: u64 = 6 * 3600;

fn store_error(e: PortError) -> Error {
    Error::Store(match e {
        PortError::Changed => "changed".to_owned(),
        PortError::Unknown => "unknown".to_owned(),
        PortError::Refused(word) => word,
        PortError::Unavailable => "unavailable".to_owned(),
    })
}

/// The step a state may take: out of `waiting` to running, refused or failed (could not start); out of `running` to done or failed; nothing
/// out of a finished state (no step back, no skip from refused).
const fn may_move(from: RunState, to: RunState) -> bool {
    use RunState::{Done, Failed, Refused, Running, Waiting};
    matches!(
        (from, to),
        (Waiting, Waiting | Running | Refused | Failed)
            | (Running, Running | Done | Failed)
            | (Done, Done)
            | (Failed, Failed)
            | (Refused, Refused)
    )
}

impl<P: RunPort> ObjectRunStore<P> {
    /// A store over this port; `pid` is the process that claims runs.
    pub fn new(port: P, pid: u32) -> Self {
        Self {
            port,
            now: fs_build::now,
            pid,
            alive: fs_build::process_alive,
        }
    }

    /// The same, with a clock of the rows.
    pub fn with_clock(port: P, pid: u32, now: fn() -> u128) -> Self {
        Self {
            port,
            now,
            pid,
            alive: fs_build::process_alive,
        }
    }

    /// The same, with a test of whether a process is alive (the rows set it).
    #[must_use]
    pub fn with_liveness(mut self, alive: fn(u32) -> bool) -> Self {
        self.alive = alive;
        self
    }

    /// The port (the rows look at the fake behind it).
    pub fn port(&self) -> &P {
        &self.port
    }

    fn find(&self, id: &RunId) -> Result<Option<Stored>> {
        self.port
            .find_by_label(RUN, id.as_str())
            .map_err(store_error)
    }

    fn blocks(&self, kind: &str, rows: Vec<Row>) -> Result<()> {
        let mut block: Vec<Row> = Vec::new();
        let mut bytes = 0;
        for row in rows {
            let size: usize = row.iter().map(|(k, v)| k.len() + v.len()).sum();
            if !block.is_empty() && (block.len() >= BLOCK_ROWS || bytes + size > BLOCK_BYTES) {
                self.port.create_many(kind, &block).map_err(store_error)?;
                block.clear();
                bytes = 0;
            }
            bytes += size;
            block.push(row);
        }
        if !block.is_empty() {
            self.port.create_many(kind, &block).map_err(store_error)?;
        }
        Ok(())
    }

    /// Writes the diagnostics and failed tests that are not stored yet. A block is all-or-nothing and the rows are written in order, so after a
    /// crash between blocks the number of rows already stored is the place to resume from: the next call completes the list.
    fn follow_up(&self, object: &ObjId, run: &BuildRun) -> Result<()> {
        let done = self
            .port
            .list_of_run(DIAGNOSTIC, object)
            .map_err(store_error)?
            .len();
        let rows: Vec<Row> = run
            .diagnostics
            .iter()
            .take(MAX_DIAGNOSTICS)
            .enumerate()
            .skip(done)
            .map(|(i, d)| diagnostic_row(&object.0, i, d))
            .collect();
        self.blocks(DIAGNOSTIC, rows)?;
        let done = self
            .port
            .list_of_run(FAILURE, object)
            .map_err(store_error)?
            .len();
        let rows: Vec<Row> = run
            .failed_tests
            .iter()
            .take(MAX_FAILURES)
            .skip(done)
            .map(|f| failure_row(&object.0, f))
            .collect();
        self.blocks(FAILURE, rows)
    }
}

impl<P: RunPort> RunStore for ObjectRunStore<P> {
    fn put(&self, run: &BuildRun) -> Result<()> {
        let object = match self.find(&run.id)? {
            None => {
                if run.state != RunState::Waiting {
                    return Err(Error::Refused("run-not-waiting"));
                }
                self.port.create(RUN, &run_row(run)).map_err(store_error)?
            }
            Some(stored) => {
                let held =
                    run_of(&stored.row).ok_or_else(|| Error::Store("unreadable-run".to_owned()))?;
                if !may_move(held.state, run.state) {
                    return Err(Error::Refused("state-backwards"));
                }
                self.port
                    .update(RUN, &stored.id, stored.revision, &run_changes(run))
                    .map_err(store_error)?;
                stored.id
            }
        };
        self.follow_up(&object, run)
    }

    fn get(&self, id: &RunId) -> Result<BuildRun> {
        let stored = self.find(id)?.ok_or(Error::UnknownRun)?;
        let mut run =
            run_of(&stored.row).ok_or_else(|| Error::Store("unreadable-run".to_owned()))?;
        // the diagnostics come back in the order they were written (their label ends with `#index`), not in the order of the host's ids
        let mut found = self
            .port
            .list_of_run(DIAGNOSTIC, &stored.id)
            .map_err(store_error)?;
        found.sort_by_key(|s| {
            s.row
                .iter()
                .find(|(k, _)| k == "label")
                .and_then(|(_, l)| l.rsplit_once('#'))
                .and_then(|(_, n)| n.parse::<usize>().ok())
                .unwrap_or(usize::MAX)
        });
        run.diagnostics = found.iter().filter_map(|s| diagnostic_of(&s.row)).collect();
        run.failed_tests = self
            .port
            .list_of_run(FAILURE, &stored.id)
            .map_err(store_error)?
            .iter()
            .filter_map(|s| failure_of(&s.row))
            .collect();
        Ok(run)
    }

    fn list(&self) -> Result<Vec<BuildRun>> {
        let mut runs: Vec<BuildRun> = self
            .port
            .list(RUN)
            .map_err(store_error)?
            .iter()
            .filter_map(|s| run_of(&s.row))
            .collect();
        runs.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(runs)
    }

    fn claim(&self, id: &RunId) -> Result<bool> {
        let Some(stored) = self.find(id)? else {
            return Err(Error::UnknownRun);
        };
        let held = run_of(&stored.row).ok_or_else(|| Error::Store("unreadable-run".to_owned()))?;
        if held.state != RunState::Waiting {
            return Ok(false);
        }
        let changes: Row = vec![
            ("state".to_owned(), RunState::Running.word().to_owned()),
            ("started-at".to_owned(), to_text((self.now)())),
            ("worker".to_owned(), self.pid.to_string()),
        ];
        match self.port.update(RUN, &stored.id, stored.revision, &changes) {
            Ok(_) => Ok(true),
            Err(PortError::Changed) => Ok(false),
            Err(e) => Err(store_error(e)),
        }
    }

    fn claimer(&self, id: &RunId) -> Result<Option<Claimer>> {
        let Some(stored) = self.find(id)? else {
            return Ok(None);
        };
        let held = run_of(&stored.row).ok_or_else(|| Error::Store("unreadable-run".to_owned()))?;
        if held.state != RunState::Running {
            return Ok(None);
        }
        let age_ms = held
            .started_at
            .map_or(0, |at| (self.now)().saturating_sub(at));
        Ok(Some(Claimer {
            pid: held.worker,
            age_seconds: u64::try_from(age_ms / 1000).unwrap_or(u64::MAX),
        }))
    }

    fn release_claim(&self, id: &RunId) -> Result<()> {
        let Some(stored) = self.find(id)? else {
            return Ok(());
        };
        let held = run_of(&stored.row).ok_or_else(|| Error::Store("unreadable-run".to_owned()))?;
        if held.state != RunState::Running {
            return Ok(());
        }
        // only a DEAD claimer's claim is taken back: its process is gone, or the lease is over; a live worker is never robbed
        let age = held.started_at.map_or(u64::MAX, |at| {
            u64::try_from((self.now)().saturating_sub(at) / 1000).unwrap_or(u64::MAX)
        });
        if held.worker.is_some_and(self.alive) && age <= LEASE_SECONDS {
            return Err(Error::Refused("claim-held"));
        }
        let changes: Row = vec![
            ("state".to_owned(), RunState::Waiting.word().to_owned()),
            ("started-at".to_owned(), String::new()),
            ("worker".to_owned(), String::new()),
        ];
        match self.port.update(RUN, &stored.id, stored.revision, &changes) {
            Ok(_) | Err(PortError::Changed) => Ok(()),
            Err(e) => Err(store_error(e)),
        }
    }
}
