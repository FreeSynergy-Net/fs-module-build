//! The shared parts of the run store rows.

use std::path::PathBuf;

use fs_build::{BuildRun, Diagnostic, Level, RunState, RunStore, What};
use fs_build_objects::{FakePort, ObjectRunStore};

pub fn clock() -> u128 {
    1_798_506_123_000
}

pub fn store() -> ObjectRunStore<FakePort> {
    ObjectRunStore::with_clock(FakePort::new(), 4242, clock)
}

pub fn run() -> BuildRun {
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

pub fn diagnostic(n: usize) -> Diagnostic {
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

pub fn failed_run_with(s: &ObjectRunStore<FakePort>, count: usize) -> BuildRun {
    let mut r = run();
    s.put(&r).unwrap();
    assert!(s.claim(&r.id).unwrap());
    r.state = RunState::Failed;
    r.diagnostics = (0..count).map(diagnostic).collect();
    r
}
