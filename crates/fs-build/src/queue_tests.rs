//! Kit rows of the queue: deadline of a limited wait, stale claims, refused repos.
//!
//! Pattern: none (tests).

use super::*;
use crate::DirRunStore;

/// A roomy machine, so a row of the queue does not depend on the machine it runs on (the rows of the guard are in `guard_tests.rs`).
struct Roomy;

impl Reading for Roomy {
    fn available_ram_gb(&self) -> Option<u64> {
        Some(1000)
    }
    fn load15(&self) -> Option<f64> {
        Some(0.0)
    }
    fn free_disk_gb(&self, _path: &Path) -> Option<u64> {
        Some(10_000)
    }
    fn process_running(&self, _name: &str) -> Option<bool> {
        Some(false)
    }
}

fn queue(dir: &Path) -> Queue<DirRunStore> {
    let mut s = Settings::builtin().unwrap();
    s.runs_dir = dir.join("runs");
    s.logs_dir = dir.join("logs");
    s.slot_dir = dir.to_owned();
    s.repo_root = dir.to_owned();
    s.poll_seconds = 1;
    let store = DirRunStore::open(&s.runs_dir).unwrap();
    Queue::new(s, store).with_reading(Box::new(Roomy))
}

fn repo(dir: &Path) -> std::path::PathBuf {
    let r = dir.join("r");
    std::fs::create_dir_all(&r).unwrap();
    std::fs::write(r.join("Cargo.toml"), "").unwrap();
    r
}

#[test]
fn a_wait_with_a_limit_returns_at_its_deadline_and_runs_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let q = queue(dir.path());
    let run = q
        .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
        .unwrap();
    let start = Instant::now();
    let seen = q.wait_for(&run.id, Duration::from_millis(300)).unwrap();
    assert_eq!(seen.state, RunState::Waiting, "the waiter did not run it");
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[cfg(target_os = "linux")]
#[test]
fn a_claim_whose_process_really_ended_is_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let q = queue(dir.path());
    let run = q
        .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
        .unwrap();
    assert!(q.store().claim(&run.id).unwrap());
    // the claimer ends: a child that ran and was waited for names a process id that is gone
    let mut child = std::process::Command::new("true").spawn().unwrap();
    let gone = child.id();
    child.wait().unwrap();
    std::fs::write(
        dir.path()
            .join("runs")
            .join(format!("{}.claim", run.id.as_str())),
        gone.to_string(),
    )
    .unwrap();
    q.rescue_dead_workers().unwrap();
    assert!(q.store().claim(&run.id).unwrap(), "the run is taken again");
}

#[test]
fn an_empty_claim_older_than_the_setting_is_stale_a_young_one_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let mut q = queue(dir.path());
    let run = q
        .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
        .unwrap();
    std::fs::write(
        dir.path()
            .join("runs")
            .join(format!("{}.claim", run.id.as_str())),
        "",
    )
    .unwrap();
    q.rescue_dead_workers().unwrap();
    assert!(
        !q.store().claim(&run.id).unwrap(),
        "a young empty claim is kept (the claimer is writing it)"
    );
    q.settings.stale_claim_seconds = 0;
    std::thread::sleep(std::time::Duration::from_millis(1100));
    q.rescue_dead_workers().unwrap();
    assert!(q.store().claim(&run.id).unwrap());
}

#[cfg(target_os = "linux")]
#[test]
fn a_claim_of_a_dead_process_is_given_back() {
    let dir = tempfile::tempdir().unwrap();
    let q = queue(dir.path());
    let run = q
        .ask(&repo(dir.path()), What::Check, vec![], "t", 5)
        .unwrap();
    std::fs::write(
        dir.path()
            .join("runs")
            .join(format!("{}.claim", run.id.as_str())),
        "4294967290",
    )
    .unwrap();
    assert!(!q.store().claim(&run.id).unwrap());
    q.rescue_dead_workers().unwrap();
    assert!(
        q.store().claim(&run.id).unwrap(),
        "the run can be taken again"
    );
}

#[test]
fn a_repo_outside_the_root_is_stored_as_refused() {
    let dir = tempfile::tempdir().unwrap();
    let q = queue(dir.path());
    let run = q
        .ask(Path::new("/etc"), What::Check, vec![], "t", 5)
        .unwrap();
    assert_eq!(run.state, RunState::Refused);
}

#[test]
fn a_config_file_below_the_allowed_folder_is_kept_and_any_other_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let q = queue(dir.path());
    let r = repo(dir.path());
    let good = dir.path().join("patch.toml");
    std::fs::write(&good, "").unwrap();
    let run = q
        .ask_with_config(&r, What::Check, vec![], "t", 5, Some(&good))
        .unwrap();
    assert_eq!(run.state, RunState::Waiting);
    assert_eq!(run.config, Some(good.canonicalize().unwrap()));
    // a file that does not exist (cargo would read the word as a key) and a folder are refused with their reason
    for bad in [dir.path().join("absent.toml"), dir.path().to_owned()] {
        let run = q
            .ask_with_config(&r, What::Check, vec![], "t", 5, Some(&bad))
            .unwrap();
        assert_eq!(run.state, RunState::Refused, "{bad:?}");
        assert_eq!(run.reason.as_deref(), Some("refused-config"));
    }
    // no config: nothing changes
    let run = q.ask(&r, What::Check, vec![], "t", 5).unwrap();
    assert_eq!((run.state, run.config), (RunState::Waiting, None));
}
