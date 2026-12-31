//! The cargo home of a run that was asked for a config file.
//!
//! Pattern: Builder - a small folder per run with the asked config as its `config.toml` and links to the caches of the real cargo
//! home; it is the cargo home of the whole run, so EVERY cargo process of it (the test of a crate that asks `cargo metadata`
//! included) sees the config. A `--config` argument would reach only the one command line.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// What of the real cargo home is shared with a run (caches, installed binaries, logins): linked, never copied.
#[cfg(unix)]
const SHARED: [&str; 5] = ["registry", "git", "bin", "credentials.toml", "credentials"];

/// The real cargo home of this process: `CARGO_HOME`, else `~/.cargo`.
#[must_use]
pub fn real_home() -> Option<PathBuf> {
    std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))
}

/// Builds `dest` as a cargo home: `config.toml` = the content of `config`, and links to the shared parts of `real` that exist.
///
/// # Errors
/// When the config cannot be read or `dest` cannot be written.
pub fn build(real: Option<&Path>, config: &Path, dest: &Path) -> io::Result<()> {
    fs::create_dir_all(dest)?;
    fs::copy(config, dest.join("config.toml"))?;
    #[cfg(unix)]
    if let Some(real) = real {
        for name in SHARED {
            let from = real.join(name);
            if from.exists() {
                std::os::unix::fs::symlink(&from, dest.join(name))?;
            }
        }
    }
    // No links without rights on other systems: the run uses its own empty caches (slower, never wrong).
    #[cfg(not(unix))]
    let _ = real;
    Ok(())
}

/// The cargo home of this run when it was asked for a config file (`None` = the normal home), built below the log folder.
///
/// # Errors
/// The reason text of a failed run when the home cannot be set up.
pub fn for_run(logs_dir: &Path, run: &crate::BuildRun) -> Result<Option<PathBuf>, String> {
    let Some(config) = &run.config else {
        return Ok(None);
    };
    sweep(logs_dir);
    let home = logs_dir.join(format!("{}.cargo-home", run.id.as_str()));
    build(real_home().as_deref(), config, &home)
        .map_err(|e| format!("the config file could not be set up: {e}"))?;
    Ok(Some(home))
}

/// A run home older than this belongs to a run that was killed (a run ends after at most two hours): swept at the start of the next run.
const LEFTOVER_SECONDS: u64 = 10_800;

/// Removes the run homes of killed runs below `logs_dir` (they hold links to the credentials of the real home).
pub fn sweep(logs_dir: &Path) {
    let Ok(entries) = fs::read_dir(logs_dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let leftover = path.extension().is_some_and(|e| e == "cargo-home")
            && entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .is_some_and(|age| age.as_secs() > LEFTOVER_SECONDS);
        if leftover {
            remove(&path);
        }
    }
}

/// Removes the folder of a run (only links and the config copy inside: the shared caches are never followed).
pub fn remove(dest: &Path) {
    let _ = fs::remove_dir_all(dest);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_run_home_holds_the_asked_config_and_links_the_caches() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real");
        fs::create_dir_all(real.join("registry")).unwrap();
        fs::write(real.join("registry/index"), "cache").unwrap();
        let config = dir.path().join("patch.toml");
        fs::write(&config, "[patch.x]\n").unwrap();
        let dest = dir.path().join("run");
        build(Some(&real), &config, &dest).unwrap();
        assert_eq!(
            fs::read_to_string(dest.join("config.toml")).unwrap(),
            "[patch.x]\n"
        );
        #[cfg(unix)]
        assert_eq!(
            fs::read_to_string(dest.join("registry/index")).unwrap(),
            "cache"
        );
        // removing the run home never touches the shared caches behind the links
        remove(&dest);
        assert!(!dest.exists());
        assert!(real.join("registry/index").is_file());
    }

    #[test]
    fn a_missing_config_is_an_error_and_no_real_home_is_fine() {
        let dir = tempfile::tempdir().unwrap();
        assert!(
            build(
                None,
                &dir.path().join("absent.toml"),
                &dir.path().join("run")
            )
            .is_err()
        );
        let config = dir.path().join("c.toml");
        fs::write(&config, "").unwrap();
        build(None, &config, &dir.path().join("run2")).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_run_home_of_a_killed_run_is_swept_and_a_fresh_one_stays() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("0001-1.cargo-home");
        let fresh = dir.path().join("0002-2.cargo-home");
        let other = dir.path().join("0001-1.log");
        for d in [&old, &fresh] {
            fs::create_dir_all(d).unwrap();
        }
        fs::write(&other, "log").unwrap();
        let long_ago =
            std::time::SystemTime::now() - std::time::Duration::from_secs(LEFTOVER_SECONDS * 2);
        fs::File::open(&old)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
        sweep(dir.path());
        assert!(!old.exists(), "the leftover is gone");
        assert!(fresh.exists(), "a home of a live run stays");
        assert!(other.exists(), "nothing but run homes is touched");
    }
}
