//! The kind `rpm`: what `package::make` and `execute` do with a repo's `.fs/release.toml` and its folder list.
//!
//! Pattern: Conformance rows – one test per rule, over a temporary repo folder.

use std::fs;
use std::path::Path;

use crate::package::make;

const RELEASE: &str = "[[rpm]]\nname = \"fs-shared-folders\"\ndata = \"data/shared-folders.toml\"\ntag = \"v0.2.0\"\n";
const FOLDERS: &str = "[[folder]]\npath = \"/usr/share/freesynergy/programs\"\n\n[[folder]]\npath = \"/usr/share/freesynergy/modules\"\n";

fn repo(release: &str, folders: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join(".fs")).unwrap();
    fs::create_dir_all(dir.path().join("data")).unwrap();
    fs::write(dir.path().join(".fs/release.toml"), release).unwrap();
    fs::write(dir.path().join("data/shared-folders.toml"), folders).unwrap();
    dir
}

#[test]
fn a_folders_only_package_is_written_with_the_version_of_the_tag() {
    let dir = repo(RELEASE, FOLDERS);
    let made = make(dir.path(), None, 1_700_000_000).unwrap();
    assert_eq!(made.file_name, "fs-shared-folders-0.2.0-1.noarch.rpm");
    assert_eq!(
        &made.bytes[..4],
        &[0xed, 0xab, 0xee, 0xdb],
        "the lead of an rpm file"
    );
}

#[test]
fn the_same_commit_time_gives_the_same_bytes() {
    let dir = repo(RELEASE, FOLDERS);
    let first = make(dir.path(), Some("fs-shared-folders"), 1_700_000_000).unwrap();
    let again = make(dir.path(), Some("fs-shared-folders"), 1_700_000_000).unwrap();
    assert_eq!(first.bytes, again.bytes);
}

#[test]
fn an_unknown_name_and_a_missing_release_file_are_refused() {
    let dir = repo(RELEASE, FOLDERS);
    assert!(
        make(dir.path(), Some("fs-other"), 1)
            .unwrap_err()
            .contains("no [[rpm]] entry")
    );
    let empty = tempfile::tempdir().unwrap();
    assert!(
        make(empty.path(), None, 1)
            .unwrap_err()
            .contains("no .fs/release.toml")
    );
}

#[test]
fn a_folder_outside_our_two_roots_is_refused() {
    let dir = repo(RELEASE, "[[folder]]\npath = \"/usr/bin\"\n");
    assert!(make(dir.path(), None, 1).is_err());
}

#[test]
fn a_data_path_that_leaves_the_repo_is_refused() {
    let release = RELEASE.replace("data/shared-folders.toml", "../outside.toml");
    let dir = repo(&release, FOLDERS);
    assert!(
        make(dir.path(), None, 1)
            .unwrap_err()
            .contains("inside the repo")
    );
    assert!(!Path::new("/srv/FreeSynergy/outside.toml").exists());
}
