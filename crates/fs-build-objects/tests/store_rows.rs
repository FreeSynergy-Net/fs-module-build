//! Pattern: Test rows (the run store over the object host, with the fake port): mapping, claim, forward state order, blocks, bounds.

use std::path::PathBuf;

use fs_build::{
    BuildRun, Counts, Diagnostic, Error, Level, RunId, RunState, RunStore, TestFailure, What,
};
use fs_build_objects::{
    BLOCK_ROWS, DIAGNOSTIC, FakePort, MAX_DIAGNOSTICS, MAX_MESSAGE, ObjectRunStore, PortError, RUN,
    Row, RunPort, from_text, run_of, to_text,
};

fn clock() -> u128 {
    1_798_506_123_000
}

fn store() -> ObjectRunStore<FakePort> {
    ObjectRunStore::with_clock(FakePort::new(), 4242, clock)
}

fn run() -> BuildRun {
    let mut run = BuildRun::ask(
        PathBuf::from("/work/project"),
        What::Check,
        vec![],
        "ignored".into(),
        5,
    );
    run.asked_at = clock();
    run
}

fn diagnostic(n: usize) -> Diagnostic {
    Diagnostic {
        level: if n.is_multiple_of(2) {
            Level::Error
        } else {
            Level::Warning
        },
        code: Some("E0432".into()),
        file: Some(format!("src/f{n}.rs")),
        line: Some(n),
        column: Some(1),
        message: format!("message {n}"),
        rendered: format!("rendered {n}"),
        packages: vec!["fs-x".into()],
    }
}

#[test]
fn the_moments_are_date_time_texts_and_back() {
    assert_eq!(to_text(1_798_506_123_000), "2026-12-29T01:02:03.000Z");
    assert_eq!(to_text(951_868_799_999), "2000-02-29T23:59:59.999Z");
    for ms in [0, 951_868_799_999, 1_798_506_123_000, 4_102_444_800_000] {
        assert_eq!(from_text(&to_text(ms)), Some(ms));
    }
    for bad in [
        "",
        "2026-12-29",
        "2026-02-30T00:00:00.000Z",
        "2026-12-29T24:00:00.000Z",
        "2026-12-29 01:02:03.000Z",
    ] {
        assert_eq!(from_text(bad), None, "{bad:?}");
    }
}

#[test]
fn a_run_is_stored_as_an_object_and_read_back_and_asked_by_is_never_written() {
    let s = store();
    let r = run();
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!(
        (
            back.id.clone(),
            back.what,
            back.state,
            back.priority,
            back.asked_at
        ),
        (r.id.clone(), What::Check, RunState::Waiting, 5, clock())
    );
    // the host computes `asked-by` from the stamp: the fake has none, so it reads empty, and the row we write has no such word
    assert_eq!(back.asked_by, "");
    let stored = s.port().find_by_label(RUN, r.id.as_str()).unwrap().unwrap();
    assert!(stored.row.iter().all(|(k, _)| k != "asked-by"));
    assert_eq!(s.list().unwrap().len(), 1);
    // a caller that DOES pass it is refused by the host
    let mut row: Row = stored.row.clone();
    row.push(("asked-by".into(), "someone else".into()));
    assert_eq!(
        s.port().create("build-run-2", &row),
        Err(PortError::Refused("field-computed".into()))
    );
}

#[test]
fn a_claim_is_won_once_and_writes_started_at_and_the_worker() {
    let s = store();
    let r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    assert!(!s.claim(&r.id).unwrap(), "the second claim loses");
    let row = s
        .port()
        .find_by_label(RUN, r.id.as_str())
        .unwrap()
        .unwrap()
        .row;
    let held = run_of(&row).unwrap();
    assert_eq!(
        (held.state, held.started_at, held.worker),
        (RunState::Running, Some(clock()), Some(4242))
    );
    let claimer = s.claimer(&r.id).unwrap().unwrap();
    assert_eq!((claimer.pid, claimer.age_seconds), (Some(4242), 0));
}

#[test]
fn a_released_claim_can_be_claimed_again_and_is_the_only_step_back() {
    let s = store().with_liveness(|_| false);
    let r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    s.release_claim(&r.id).unwrap();
    assert_eq!(s.claimer(&r.id).unwrap(), None);
    assert!(s.claim(&r.id).unwrap());
}

#[test]
fn the_state_moves_forward_only() {
    let s = store();
    let mut r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Waiting;
    assert!(
        matches!(s.put(&r), Err(Error::Refused("state-backwards"))),
        "running -> waiting by a put is refused"
    );
    r.state = RunState::Done;
    s.put(&r).unwrap();
    for to in [
        RunState::Failed,
        RunState::Running,
        RunState::Waiting,
        RunState::Refused,
    ] {
        r.state = to;
        assert!(
            matches!(s.put(&r), Err(Error::Refused("state-backwards"))),
            "done -> {to:?}"
        );
    }
    // no skip from waiting to done, and nothing out of refused
    let mut skip = run();
    skip.id = RunId::parse("0000000000000001-9").unwrap();
    s.put(&skip).unwrap();
    skip.state = RunState::Done;
    assert!(matches!(
        s.put(&skip),
        Err(Error::Refused("state-backwards"))
    ));
    skip.state = RunState::Refused;
    s.put(&skip).unwrap();
    skip.state = RunState::Done;
    assert!(matches!(
        s.put(&skip),
        Err(Error::Refused("state-backwards"))
    ));
}

#[test]
fn a_new_run_must_wait() {
    let s = store();
    let mut r = run();
    r.state = RunState::Running;
    assert!(matches!(s.put(&r), Err(Error::Refused("run-not-waiting"))));
}

#[test]
fn diagnostics_follow_the_run_in_blocks_and_come_back_in_order() {
    let s = store();
    let mut r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Failed;
    r.diagnostics = (0..1200).map(diagnostic).collect();
    r.counts = Counts {
        errors: 600,
        warnings: 600,
    };
    s.put(&r).unwrap();
    assert_eq!(s.port().blocks(), vec![BLOCK_ROWS, BLOCK_ROWS, 200]);
    let back = s.get(&r.id).unwrap();
    assert_eq!(back.diagnostics.len(), 1200);
    assert_eq!(
        back.diagnostics[10],
        diagnostic(10),
        "the written order, not the order of the host's ids"
    );
    assert_eq!(back.diagnostics[1199], diagnostic(1199));
    // a second put does not write the messages twice
    s.put(&r).unwrap();
    assert_eq!(s.get(&r.id).unwrap().diagnostics.len(), 1200);
}

#[test]
fn the_texts_and_the_number_of_messages_are_bounded() {
    let s = store();
    let mut r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Failed;
    let mut long = diagnostic(0);
    long.message = "é".repeat(MAX_MESSAGE);
    r.diagnostics = std::iter::once(long)
        .chain((1..=MAX_DIAGNOSTICS).map(diagnostic))
        .collect();
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!(back.diagnostics.len(), MAX_DIAGNOSTICS);
    assert!(
        back.diagnostics[0].message.len() <= MAX_MESSAGE
            && back.diagnostics[0].message.ends_with("...")
    );
    let followers = s
        .port()
        .list_of_run(
            DIAGNOSTIC,
            &s.port()
                .find_by_label(RUN, r.id.as_str())
                .unwrap()
                .unwrap()
                .id,
        )
        .unwrap();
    assert_eq!(followers.len(), MAX_DIAGNOSTICS);
}

#[test]
fn failed_tests_follow_the_run_too() {
    let s = store();
    let mut r = run();
    r.what = What::Test;
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Failed;
    r.tests.failed = 1;
    r.failed_tests = vec![TestFailure {
        name: "bin::a::b".into(),
        message: "boom".into(),
        output: "out".into(),
    }];
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!(back.failed_tests, r.failed_tests);
    assert_eq!(back.tests.failed, 1);
}

#[test]
fn a_host_refusal_is_an_error_with_its_word_and_an_unknown_run_is_unknown() {
    let s = store();
    s.port().refuse_next("ceiling-reached");
    assert!(matches!(s.put(&run()), Err(Error::Store(word)) if word == "ceiling-reached"));
    assert!(matches!(
        s.get(&RunId::parse("nothing-1").unwrap()),
        Err(Error::UnknownRun)
    ));
}

fn failed_run_with(s: &ObjectRunStore<FakePort>, count: usize) -> BuildRun {
    let mut r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Failed;
    r.diagnostics = (0..count).map(diagnostic).collect();
    r
}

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
