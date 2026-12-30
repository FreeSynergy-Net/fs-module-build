//! Rows of the source state (head, dirty, patch files) on throw-away git folders.
//!
//! Pattern: none (tests).

use std::process::Command;

use crate::source_state::*;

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

#[test]
fn the_patch_files_show_their_blob_ids_and_match_the_commit_when_untouched() {
    let dir = repo_with_files();
    let state = read(dir.path()).expect("state");
    assert!(!state.patch_differs);
    let parts: Vec<&str> = state.patch.split(' ').collect();
    assert_eq!(parts.len(), 2);
    assert!(parts[0].starts_with(".cargo/config.toml="));
    assert!(parts[1].starts_with(".fs/ci-patch.toml="));
    assert!(
        parts
            .iter()
            .all(|p| p.rsplit('=').next().is_some_and(|id| id.len() == 40))
    );
}

#[test]
fn an_edited_patch_file_is_not_dirty_but_differs_and_shows_another_id() {
    let dir = repo_with_files();
    let before = read(dir.path()).expect("state");
    std::fs::write(
        dir.path().join(".fs/ci-patch.toml"),
        "# other neighbour sha\n",
    )
    .expect("write");
    let after = read(dir.path()).expect("state");
    assert!(!after.dirty, "the patch files never make a run dirty");
    assert!(after.patch_differs);
    assert_ne!(before.patch, after.patch);
}

#[test]
fn a_patch_file_that_exists_only_in_the_folder_or_only_in_the_commit_differs() {
    let dir = repo_with_files();
    std::fs::remove_file(dir.path().join(".cargo/config.toml")).expect("remove");
    let gone = read(dir.path()).expect("state");
    assert!(gone.patch_differs);
    assert!(gone.patch.contains(".cargo/config.toml=absent"));
    // a repository with no patch file at all: absent on both sides is the same
    let bare = tempfile::tempdir().expect("temp dir");
    git_in(bare.path(), &["init", "-q"]);
    std::fs::write(bare.path().join("a.txt"), "x\n").expect("write");
    git_in(bare.path(), &["add", "-A"]);
    git_in(bare.path(), &["commit", "-q", "-m", "first"]);
    let none = read(bare.path()).expect("state");
    assert!(!none.patch_differs);
    assert_eq!(
        none.patch,
        ".cargo/config.toml=absent .fs/ci-patch.toml=absent"
    );
    // a new, uncommitted patch file differs from the commit
    std::fs::create_dir_all(bare.path().join(".fs")).expect("dir");
    std::fs::write(bare.path().join(".fs/ci-patch.toml"), "# new\n").expect("write");
    assert!(read(bare.path()).expect("state").patch_differs);
}
