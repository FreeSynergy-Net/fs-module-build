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
    Some(SourceState {
        head,
        dirty: dirty_of(&changed_paths(&status)),
    })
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

#[cfg(test)]
mod tests {
    use super::*;

    fn v(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn nothing_changed_is_not_dirty() {
        assert!(!dirty_of(&[]));
    }

    #[test]
    fn a_changed_source_file_is_dirty() {
        assert!(dirty_of(&v(&["crates/x/src/lib.rs"])));
    }

    #[test]
    fn the_two_patch_files_alone_are_not_dirty() {
        assert!(!dirty_of(&v(&[".cargo/config.toml"])));
        assert!(!dirty_of(&v(&[".fs/ci-patch.toml"])));
        assert!(!dirty_of(&v(&[".cargo/config.toml", ".fs/ci-patch.toml"])));
    }

    #[test]
    fn the_patch_files_beside_a_source_change_are_dirty() {
        assert!(dirty_of(&v(&[".cargo/config.toml", "src/lib.rs"])));
    }

    #[test]
    fn a_lock_alone_is_not_dirty() {
        assert!(!dirty_of(&v(&["Cargo.lock"])));
        assert!(!dirty_of(&v(&["Cargo.lock", ".cargo/config.toml"])));
    }

    #[test]
    fn a_manifest_change_is_dirty_alone_and_with_a_lock() {
        assert!(dirty_of(&v(&["Cargo.toml"])));
        assert!(dirty_of(&v(&["Cargo.lock", "Cargo.toml"])));
        assert!(dirty_of(&v(&["crates/x/Cargo.toml"])));
        assert!(dirty_of(&v(&["Cargo.lock", "crates/x/Cargo.toml"])));
    }

    #[test]
    fn a_file_that_only_ends_like_a_patch_file_is_dirty() {
        assert!(dirty_of(&v(&["x/.cargo/config.toml"])));
        assert!(dirty_of(&v(&["Cargo.lock.bak"])));
    }

    #[test]
    fn the_porcelain_list_gives_the_paths_and_both_sides_of_a_rename() {
        let text = " M src/a.rs\0M  Cargo.lock\0R  new name.rs\0old name.rs\0";
        assert_eq!(
            changed_paths(text),
            v(&["src/a.rs", "Cargo.lock", "new name.rs", "old name.rs"])
        );
    }

    #[test]
    fn a_path_that_starts_with_a_space_keeps_it() {
        assert_eq!(changed_paths(" M  odd name.rs\0"), v(&[" odd name.rs"]));
    }

    #[test]
    fn an_empty_porcelain_list_is_no_change() {
        assert_eq!(changed_paths(""), Vec::<String>::new());
    }

    fn git_in(dir: &std::path::Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@example.org",
                "-c",
                "commit.gpgsign=false",
            ])
            .args(args)
            .output()
            .expect("git runs")
            .status
            .success();
        assert!(ok, "git {args:?} failed");
    }

    fn repo_with_files() -> tempfile::TempDir {
        let dir = tempfile::tempdir().expect("temp dir");
        let root = dir.path();
        git_in(root, &["init", "-q"]);
        for (name, text) in [
            ("src/lib.rs", "a\n"),
            ("Cargo.toml", "[package]\n"),
            ("Cargo.lock", "# lock\n"),
            (".cargo/config.toml", "# c\n"),
            (".fs/ci-patch.toml", "# p\n"),
        ] {
            let file = root.join(name);
            std::fs::create_dir_all(file.parent().expect("parent")).expect("dirs");
            std::fs::write(file, text).expect("write");
        }
        git_in(root, &["add", "-A"]);
        git_in(root, &["commit", "-q", "-m", "first"]);
        dir
    }

    #[test]
    fn a_clean_checkout_gives_its_commit_and_not_dirty() {
        let dir = repo_with_files();
        let state = read(dir.path()).expect("a git checkout");
        assert_eq!(state.head.len(), 40);
        assert!(!state.dirty);
    }

    #[test]
    fn a_changed_patch_file_or_lock_alone_keeps_a_real_checkout_clean() {
        let dir = repo_with_files();
        std::fs::write(dir.path().join(".cargo/config.toml"), "# changed\n").expect("write");
        std::fs::write(dir.path().join(".fs/ci-patch.toml"), "# changed\n").expect("write");
        std::fs::write(dir.path().join("Cargo.lock"), "# changed\n").expect("write");
        assert!(!read(dir.path()).expect("state").dirty);
    }

    #[test]
    fn a_changed_source_or_manifest_makes_a_real_checkout_dirty() {
        let dir = repo_with_files();
        std::fs::write(dir.path().join("src/lib.rs"), "b\n").expect("write");
        assert!(read(dir.path()).expect("state").dirty);
        git_in(dir.path(), &["checkout", "--", "src/lib.rs"]);
        std::fs::write(dir.path().join("Cargo.toml"), "[package]\n[patch]\n").expect("write");
        assert!(read(dir.path()).expect("state").dirty);
    }

    #[test]
    fn an_untracked_file_does_not_make_a_checkout_dirty() {
        let dir = repo_with_files();
        std::fs::write(dir.path().join("notes.txt"), "x\n").expect("write");
        assert!(!read(dir.path()).expect("state").dirty);
    }
}
