//! `fs-build-objects`: the run store of the build module over the object host.
//!
//! The runs are objects of the sheet (`build-run`, `build-diagnostic`, `build-test-failure`); the store implements the `RunStore` of `fs-build`
//! over a small port ([`RunPort`]) with an in-memory fake ([`FakePort`]); the host-backed port lives in the composition root of the module.
//!
//! Pattern: Repository over a Port (hexagonal). Deviation: none.

#![warn(missing_docs)]

mod fake;
mod map;
mod port;
mod store;
mod time;

pub use fake::FakePort;
pub use map::{
    MAX_DIAGNOSTICS, MAX_FAILURES, MAX_MESSAGE, MAX_OUTPUT, MAX_RENDERED, bounded, diagnostic_row,
    failure_row, run_changes, run_of, run_row, truncated,
};
pub use port::{ObjId, PortError, Row, RunPort, Stored};
pub use store::{BLOCK_BYTES, BLOCK_ROWS, DIAGNOSTIC, FAILURE, LEASE_SECONDS, ObjectRunStore, RUN};
pub use time::{from_text, to_text};
