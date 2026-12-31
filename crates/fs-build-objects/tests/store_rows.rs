//! Pattern: Test rows (the run store over the object host, with the fake port): mapping, claim, forward state order, blocks, bounds.

#[allow(
    dead_code,
    reason = "each rows file uses its part of the shared helpers"
)]
mod support;

use support::{clock, diagnostic, run, store};

use fs_build::{Counts, Error, RunId, RunState, RunStore, TestFailure, What};
use fs_build_objects::{
    BLOCK_ROWS, DIAGNOSTIC, MAX_DIAGNOSTICS, MAX_MESSAGE, PortError, RUN, Row, RunPort, from_text,
    run_of, to_text,
};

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
fn the_commit_and_the_source_state_are_stored_and_read_back_and_an_old_run_has_neither() {
    let s = store();
    let mut r = run();
    s.put(&r).unwrap();
    let plain = s.get(&r.id).unwrap();
    assert_eq!((plain.head, plain.dirty), (None, None));
    // the facts are known when the run starts: an update writes them
    r.head = Some("0123456789abcdef0123456789abcdef01234567".into());
    r.dirty = Some(true);
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!(
        (back.head.as_deref(), back.dirty),
        (Some("0123456789abcdef0123456789abcdef01234567"), Some(true))
    );
    let stored = s.port().find_by_label(RUN, r.id.as_str()).unwrap().unwrap();
    let word = |key: &str| {
        stored
            .row
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(word("source-state"), Some("dirty"));
    r.dirty = Some(false);
    s.put(&r).unwrap();
    assert_eq!(s.get(&r.id).unwrap().dirty, Some(false));
    // the two patch files: their blob ids and whether they differ from the commit
    r.patch = Some(
        ".cargo/config.toml=absent .fs/ci-patch.toml=0123456789abcdef0123456789abcdef01234567"
            .into(),
    );
    r.patch_differs = Some(true);
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!(back.patch, r.patch);
    assert_eq!(back.patch_differs, Some(true));
    // the cargo config file the run was asked to use
    r.config = Some("/work/x/.fs/ci-patch.toml".into());
    r.config_id = Some("0123456789abcdef0123456789abcdef01234567".into());
    s.put(&r).unwrap();
    let back = s.get(&r.id).unwrap();
    assert_eq!((back.config, back.config_id), (r.config, r.config_id));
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
