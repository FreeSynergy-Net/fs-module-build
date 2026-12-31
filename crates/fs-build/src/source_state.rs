//! The state of the sources a run started from: the commit and whether a tracked file was changed.
//!
//! Pattern: Value Object (`SourceState`) + a pure rule (`dirty_of`) apart from the one function that asks git, so
//! the rule has rows without a repository. A run id then binds to ONE commit: a row of a reviewer can say "green at
//! this sha, run <id>", and the record shows when the folder was not that sha plain.

use std::path::Path;
use std::process::Command;

/// The commit a run started from and whether a tracked file was changed against it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceState {
    /// `git rev-parse HEAD` of the repo folder when the run started (40 hex digits).
    pub head: String,
    /// Whether a tracked file other than the two patch files was changed (see [`dirty_of`]).
    pub dirty: bool,
    /// The git blob id of each of the two patch files as they are NOW in the folder, `path=<id>` or `path=absent`, space
    /// separated: the neighbour shas a patch names are part of what a run built against.
    pub patch: String,
    /// Whether one of the two patch files differs from the commit (another content, or present on one side only).
    pub patch_differs: bool,
}

/// The two files a patch-only run may change: they never make a run dirty.
const PATCH_FILES: [&str; 2] = [".cargo/config.toml", ".fs/ci-patch.toml"];

/// Whether this list of changed tracked files (paths relative to the repository root) makes a run dirty.
///
/// 1. `.cargo/config.toml` and `.fs/ci-patch.toml` never count (a patch-only head is built by changing them).
/// 2. A `Cargo.lock` counts only together with a changed `Cargo.toml` (cargo rewrites a lock on its own; a changed
///    manifest, a patch appended to `Cargo.toml` included, is a real change of the sources).
/// 3. Everything else counts.
#[must_use]
pub fn dirty_of(changed: &[String]) -> bool {
    let manifest_changed = changed
        .iter()
        .any(|p| p == "Cargo.toml" || p.ends_with("/Cargo.toml"));
    changed.iter().any(|p| {
        let patch_file = PATCH_FILES.contains(&p.as_str());
        let lock_alone = !manifest_changed && (p == "Cargo.lock" || p.ends_with("/Cargo.lock"));
        !patch_file && !lock_alone
    })
}

/// The changed tracked files of `git status --porcelain -z --untracked-files=no`: a rename or copy names both paths.
#[must_use]
pub fn changed_paths(porcelain_z: &str) -> Vec<String> {
    let mut paths = Vec::new();
    let mut entries = porcelain_z.split('\0').filter(|e| !e.is_empty());
    while let Some(entry) = entries.next() {
        // `XY path`: two status letters, a space, the path
        let (status, path) = entry.split_at(entry.len().min(2));
        // exactly ONE separator space: a path may itself start with a space
        paths.push(path.strip_prefix(' ').unwrap_or(path).to_owned());
        if status.contains('R') || status.contains('C') {
            // the entry after a rename or copy is the path it came from
            if let Some(from) = entries.next() {
                paths.push(from.to_owned());
            }
        }
    }
    paths
}

/// Ask git about the repo folder. `None` when it is not a git checkout or git cannot be asked (the run goes on
/// without the facts; a record without them says nothing, it never claims a clean state).
#[must_use]
pub fn read(repo: &Path) -> Option<SourceState> {
    let head = git(repo, &["rev-parse", "HEAD"])?;
    let head = head.trim().to_owned();
    if head.len() != 40 || !head.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let status = git(
        repo,
        &["status", "--porcelain", "-z", "--untracked-files=no"],
    )?;
    let (patch, patch_differs) = patch_facts(repo);
    Some(SourceState {
        head,
        dirty: dirty_of(&changed_paths(&status)),
        patch,
        patch_differs,
    })
}

/// The blob ids of the two patch files in the folder and whether they differ from the commit. The ids are git's own
/// (`git hash-object`, `git rev-parse HEAD:<path>`): no hash code of ours and no second algorithm.
fn patch_facts(repo: &Path) -> (String, bool) {
    let mut parts = Vec::new();
    let mut differs = false;
    for path in PATCH_FILES {
        let working = repo
            .join(path)
            .is_file()
            .then(|| git(repo, &["hash-object", "--", path]))
            .flatten()
            .map(|id| id.trim().to_owned());
        let committed =
            git(repo, &["rev-parse", &format!("HEAD:{path}")]).map(|id| id.trim().to_owned());
        differs |= working != committed;
        parts.push(format!("{path}={}", working.as_deref().unwrap_or("absent")));
    }
    (parts.join(" "), differs)
}

/// The facts of the sources are read BEFORE cargo starts: the run id then names the commit it started from.
pub(crate) fn record(run: &mut crate::BuildRun) {
    if let Some(state) = read(&run.repo) {
        run.head = Some(state.head);
        run.dirty = Some(state.dirty);
        run.patch = Some(state.patch);
        run.patch_differs = Some(state.patch_differs);
    }
}

/// The git blob id of one file (`git hash-object`, run in `repo`): what a run that was asked for that file really built with.
#[must_use]
pub fn blob_id(repo: &Path, file: &Path) -> Option<String> {
    git(repo, &["hash-object", "--", &file.to_string_lossy()])
}

fn git(repo: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(args)
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}
