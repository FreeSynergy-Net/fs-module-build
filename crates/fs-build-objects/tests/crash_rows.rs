//! Pattern: Test rows (the run store over the object host, with the fake port): a crash between blocks, a live and a dead claimer, bounds.

#[allow(
    dead_code,
    reason = "each rows file uses its part of the shared helpers"
)]
mod support;

use fs_build::{Error, RunState, RunStore};
use fs_build_objects::{
    BLOCK_ROWS, DIAGNOSTIC, FakePort, LEASE_SECONDS, MAX_DIAGNOSTICS, ObjectRunStore, RUN, RunPort,
};
use support::{clock, diagnostic, failed_run_with, run, store};

#[test]
fn a_crash_between_the_blocks_is_completed_by_the_next_put() {
    let s = store();
    let r = failed_run_with(&s, 1200);
    s.port().fail_after_blocks(1);
    assert!(matches!(s.put(&r), Err(Error::Store(word)) if word == "unavailable"));
    let id = s
        .port()
        .find_by_label(RUN, r.id.as_str())
        .unwrap()
        .unwrap()
        .id;
    assert_eq!(
        s.port().list_of_run(DIAGNOSTIC, &id).unwrap().len(),
        BLOCK_ROWS,
        "one block is stored"
    );
    // the run itself already moved to its end state; the next put resumes from what is stored
    let s2 = s;
    let mut again = r.clone();
    again.state = RunState::Failed;
    s2.port().fail_after_blocks(usize::MAX);
    s2.put(&again).unwrap();
    let back = s2.get(&r.id).unwrap();
    assert_eq!(back.diagnostics.len(), 1200);
    assert_eq!(back.diagnostics[1100], diagnostic(1100));
}

#[test]
fn a_live_claimer_is_never_robbed_but_a_dead_one_is() {
    let live = ObjectRunStore::with_clock(FakePort::new(), 4242, clock).with_liveness(|_| true);
    let r = run();
    live.put(&r).unwrap();
    assert!(live.claim(&r.id).unwrap());
    assert!(matches!(
        live.release_claim(&r.id),
        Err(Error::Refused("claim-held"))
    ));
    assert_eq!(live.get(&r.id).unwrap().state, RunState::Running);
    let dead = ObjectRunStore::with_clock(FakePort::new(), 4242, clock).with_liveness(|_| false);
    dead.put(&r).unwrap();
    assert!(dead.claim(&r.id).unwrap());
    dead.release_claim(&r.id).unwrap();
    assert_eq!(dead.get(&r.id).unwrap().state, RunState::Waiting);
}

/// The lease: even a claimer that looks alive loses its claim once the lease is over (the pid may have been reused); at the lease
/// itself it is still held. The clock is settable.
#[test]
fn a_claim_past_its_lease_is_taken_back_even_when_its_process_looks_alive() {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NOW_SECONDS: AtomicU64 = AtomicU64::new(0);
    fn moving_clock() -> u128 {
        clock() + u128::from(NOW_SECONDS.load(Ordering::SeqCst)) * 1000
    }
    let live =
        ObjectRunStore::with_clock(FakePort::new(), 4242, moving_clock).with_liveness(|_| true);
    let r = run();
    live.put(&r).unwrap();
    assert!(live.claim(&r.id).unwrap());
    NOW_SECONDS.store(LEASE_SECONDS, Ordering::SeqCst);
    assert!(
        matches!(live.release_claim(&r.id), Err(Error::Refused("claim-held"))),
        "at the lease itself the live claimer still holds"
    );
    NOW_SECONDS.store(LEASE_SECONDS + 1, Ordering::SeqCst);
    live.release_claim(&r.id).unwrap();
    assert_eq!(live.get(&r.id).unwrap().state, RunState::Waiting);
}

#[test]
fn rows_over_the_bounds_are_counted_on_the_run() {
    let s = store();
    let r = failed_run_with(&s, MAX_DIAGNOSTICS + 7);
    s.put(&r).unwrap();
    let row = s
        .port()
        .find_by_label(RUN, r.id.as_str())
        .unwrap()
        .unwrap()
        .row;
    assert_eq!(
        row.iter()
            .find(|(k, _)| k == "truncated")
            .map(|(_, v)| v.as_str()),
        Some("7")
    );
    assert_eq!(s.get(&r.id).unwrap().diagnostics.len(), MAX_DIAGNOSTICS);
}
