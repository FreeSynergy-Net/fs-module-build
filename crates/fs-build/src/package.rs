//! The kind `rpm`: the file of a folders-only package, made from the repo's own description. No cargo, no signing, no publishing.
//!
//! Pattern: Command executor (the second one beside `CargoRunner`; `runner.rs` hands a run of this kind to `execute`) over a Builder:
//! `.fs/release.toml` names the package (`[[rpm]]` with `name`, `data`, `tag`), the data file lists its folders (`[[folder]]` with
//! `path`, the list of the OS family), `fs-lib-package-spec` judges the description and `fs-format-rpm` writes the bytes. The same
//! commit gives the same bytes: the time of the package is the commit time of the repo (`SOURCE_DATE_EPOCH`).
//!
//! A refusal of the description (a folder outside our two roots, a bad name) is a failed run with the refusal as its reason, never a
//! silent skip. The files are written beside the log of the run: `<package>.rpm` and `<package>.rpm.sha256`.

use std::fmt::Write as _;
use std::fs::{self, OpenOptions};
use std::io::Write as _;
use std::path::Path;
use std::process::Command;

use fs_lib_package_spec::{PackageKind, PackageSpec, SpecFile};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::run::now;
use crate::{BuildRun, Result, RunState, Settings};

/// The one mode of every folder of a folders-only package (a floor of the package description; the same number there).
const FOLDER_MODE: u16 = 0o755;

#[derive(Deserialize)]
struct Release {
    #[serde(default)]
    rpm: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    data: String,
    tag: String,
}

#[derive(Deserialize)]
struct Folders {
    folder: Vec<Folder>,
}

#[derive(Deserialize)]
struct Folder {
    path: String,
}

/// The package file of one entry: its file name and its bytes.
#[derive(Debug)]
pub(crate) struct Made {
    pub(crate) file_name: String,
    pub(crate) bytes: Vec<u8>,
}

/// Builds the package `wanted` (or the only one of the repo when none is named) at the time `epoch`.
///
/// # Errors
/// A readable sentence: no `.fs/release.toml`, no such entry, an unreadable data file, or a refusal of the description or the writer.
pub(crate) fn make(
    repo: &Path,
    wanted: Option<&str>,
    epoch: u32,
) -> std::result::Result<Made, String> {
    let text = fs::read_to_string(repo.join(".fs/release.toml"))
        .map_err(|e| format!("no .fs/release.toml: {e}"))?;
    let release: Release = toml::from_str(&text).map_err(|e| format!(".fs/release.toml: {e}"))?;
    let entry = match (wanted, release.rpm.as_slice()) {
        (Some(name), entries) => entries.iter().find(|e| e.name == name),
        (None, [only]) => Some(only),
        (None, _) => {
            return Err(
                "name the package with -p: the repo has none or several [[rpm]] entries".into(),
            );
        }
    }
    .ok_or_else(|| "no [[rpm]] entry of that name in .fs/release.toml".to_owned())?;
    if Path::new(&entry.data).is_absolute() || entry.data.contains("..") {
        return Err("the data file of an [[rpm]] entry lies inside the repo".into());
    }
    let data =
        fs::read_to_string(repo.join(&entry.data)).map_err(|e| format!("{}: {e}", entry.data))?;
    let folders: Folders = toml::from_str(&data).map_err(|e| format!("{}: {e}", entry.data))?;
    let mut files = Vec::new();
    for folder in &folders.folder {
        let dir = SpecFile::dir(&folder.path, FOLDER_MODE)
            .map_err(|r| format!("{}: {r:?}", folder.path))?;
        files.push(dir);
    }
    let spec = PackageSpec {
        name: entry.name.clone(),
        arch: "noarch".into(),
        version: entry.tag.strip_prefix('v').unwrap_or(&entry.tag).to_owned(),
        release: "1".into(),
        license: "MIT OR Apache-2.0".into(),
        summary: "The folders FreeSynergy shares on this system".into(),
        description: "An empty package that only owns the shared folders of FreeSynergy, so that every folder has an owner.".into(),
        url: None,
        files,
        links: Vec::new(),
        requires: Vec::new(),
        provides: Vec::new(),
        obsoletes: Vec::new(),
        conflicts: Vec::new(),
        source_date: epoch,
        kind: PackageKind::Folders,
        capability_prefixes: Vec::new(),
        extra_binaries: Vec::new(),
    };
    let checked = spec
        .checked()
        .map_err(|r| format!("the package description is refused: {r:?}"))?;
    let mut bytes = Vec::new();
    fs_format_rpm::write(&checked, &mut bytes)?;
    Ok(Made {
        file_name: fs_format_rpm::file_name(&checked),
        bytes,
    })
}

/// The commit time of the repo's head (the time a package of this commit always has).
fn commit_time(repo: &Path) -> std::result::Result<u32, String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["log", "-1", "--format=%ct"])
        .output()
        .map_err(|e| format!("git: {e}"))?;
    String::from_utf8_lossy(&out.stdout)
        .trim()
        .parse()
        .map_err(|_| "the repo has no commit to take the time of the package from".to_owned())
}

/// Runs the run: writes the package and its checksum beside the log and records the outcome in `run`.
///
/// # Errors
/// When the log cannot be written; a refused description is a `Failed` run, not an error.
pub(crate) fn execute(settings: &Settings, run: &mut BuildRun) -> Result<()> {
    fs::create_dir_all(&settings.logs_dir)?;
    let log_path = settings.logs_dir.join(format!("{}.log", run.id.as_str()));
    let mut log = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)?;
    run.log = Some(log_path);
    let wanted = run.packages.first().map(|p| p.as_str().to_owned());
    let result = commit_time(&run.repo).and_then(|epoch| make(&run.repo, wanted.as_deref(), epoch));
    match result {
        Ok(made) => {
            let rpm = settings.logs_dir.join(&made.file_name);
            let mut sum = String::new();
            for byte in Sha256::digest(&made.bytes) {
                let _ = write!(sum, "{byte:02x}");
            }
            fs::write(&rpm, &made.bytes)?;
            fs::write(
                settings.logs_dir.join(format!("{}.sha256", made.file_name)),
                format!("{sum}  {}\n", made.file_name),
            )?;
            writeln!(log, "package {} sha256 {sum}", rpm.display())?;
            run.state = RunState::Done;
        }
        Err(reason) => {
            writeln!(log, "refused: {reason}")?;
            run.state = RunState::Failed;
            run.reason = Some(reason);
        }
    }
    run.ended_at = Some(now());
    Ok(())
}
