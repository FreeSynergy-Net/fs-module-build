//! Runs cargo once for a run and fills in the result.
//!
//! Pattern: Command executor – one cargo call per run with everything at once (`--keep-going`, JSON
//! messages); stdout is the message stream (parsed by `Diagnostics`), stderr and stdout both go to the full log.

use std::fs::{self, OpenOptions};
use std::io::{BufReader, Cursor, Write};
use std::path::Path;
use std::process::{Command, Stdio};

use crate::junit::JunitResult;
use crate::run::now;
use crate::{BuildRun, Counts, Diagnostics, Level, PackageName, Result, RunState, Settings, What};

const NEXTEST_CONFIG: &str = include_str!("../data/nextest-junit.toml");

/// The nextest config of one run: the template (data) with the `JUnit` path of this run, written by the TOML writer so
/// that a backslash or a quote in the path is escaped right on every OS.
fn nextest_config_for(junit: &Path) -> Result<String> {
    let mut config: toml::Table = NEXTEST_CONFIG
        .parse()
        .map_err(|e| std::io::Error::other(format!("nextest template: {e}")))?;
    let path = config
        .get_mut("profile")
        .and_then(|p| p.get_mut("default"))
        .and_then(|p| p.get_mut("junit"))
        .and_then(toml::Value::as_table_mut)
        .ok_or_else(|| std::io::Error::other("nextest template has no junit table"))?;
    path.insert(
        "path".into(),
        toml::Value::String(junit.to_string_lossy().into_owned()),
    );
    toml::to_string(&config).map_err(|e| std::io::Error::other(e.to_string()).into())
}

/// How a run ends: cargo's own exit, the errors it reported, and whether a test run left no readable report (a silent
/// pass is never `Done`).
fn settle(cargo_succeeded: bool, errors: usize, report_missing: bool) -> RunState {
    if cargo_succeeded && errors == 0 && !report_missing {
        RunState::Done
    } else {
        RunState::Failed
    }
}

/// Why a run with no errors and no failed test still failed: no readable report (cargo itself succeeded), or the
/// exit of cargo.
fn reason_of(cargo_succeeded: bool, code: Option<i32>, report_missing: bool) -> String {
    if cargo_succeeded && report_missing {
        "no-test-report".to_owned()
    } else {
        format!(
            "cargo exited with {}; see the full log",
            code.map_or_else(|| "a signal".to_owned(), |c| c.to_string())
        )
    }
}

/// The facts of the sources are read BEFORE cargo starts: the run id then names the commit it started from.
fn record_source_state(run: &mut BuildRun) {
    if let Some(state) = crate::source_state::read(&run.repo) {
        run.head = Some(state.head);
        run.dirty = Some(state.dirty);
        run.patch = Some(state.patch);
        run.patch_differs = Some(state.patch_differs);
    }
}

/// The executor.
#[derive(Debug)]
pub struct CargoRunner<'a> {
    settings: &'a Settings,
}

impl<'a> CargoRunner<'a> {
    /// An executor over these settings.
    #[must_use]
    pub fn new(settings: &'a Settings) -> Self {
        Self { settings }
    }

    /// Run it and record the outcome in `run` (state, diagnostics, counts, log).
    ///
    /// # Errors
    /// When the log cannot be written; a cargo that cannot start is a `Failed` run, not an error.
    pub fn execute(&self, run: &mut BuildRun) -> Result<()> {
        let Some(args) = self.settings.commands.get(run.what.name()) else {
            run.state = RunState::Refused;
            run.reason = Some("refused-what".into());
            run.ended_at = Some(now());
            return Ok(());
        };
        record_source_state(run);
        fs::create_dir_all(&self.settings.logs_dir)?;
        let log_path = self
            .settings
            .logs_dir
            .join(format!("{}.log", run.id.as_str()));
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log_path)?;
        let err_log = log.try_clone()?;
        run.log = Some(log_path);

        let target = self.settings.target_of(&run.repo);
        // The report and its config sit beside the log of THIS run (an absolute path: nextest would otherwise write
        // into a `target` folder of the repo).
        let nextest_config = self
            .settings
            .logs_dir
            .join(format!("{}.nextest.toml", run.id.as_str()));
        let junit = self
            .settings
            .logs_dir
            .join(format!("{}.junit.xml", run.id.as_str()));
        if run.what == What::Test {
            fs::write(&nextest_config, nextest_config_for(&junit)?)?;
        }
        let mut cmd = match self.settings.wrapper.split_first() {
            Some((first, rest)) => {
                let mut c = Command::new(first);
                c.args(rest).arg("cargo");
                c
            }
            None => Command::new("cargo"),
        };
        if let Some(config) = &run.config {
            cmd.arg("--config").arg(config);
        }
        cmd.args(arguments(
            args,
            run.what == What::Test,
            self.settings.jobs,
            &run.packages,
            &nextest_config,
            self.settings.test_threads,
        ))
        .current_dir(&run.repo);
        for (k, v) in &self.settings.env {
            if std::env::var_os(k).is_none() {
                cmd.env(k, v);
            }
        }
        cmd.env("CARGO_TARGET_DIR", &target)
            .env("PATH", self.settings.path_with_extra());
        cmd.stdout(Stdio::piped()).stderr(Stdio::from(err_log));

        let output = match cmd.output() {
            Ok(o) => o,
            Err(e) => {
                run.state = RunState::Failed;
                run.reason = Some(format!("cargo could not start: {e}"));
                run.ended_at = Some(now());
                return Ok(());
            }
        };
        log.write_all(&output.stdout)?;
        let diagnostics = Diagnostics::collect(BufReader::new(Cursor::new(&output.stdout)));
        run.counts = Counts {
            errors: diagnostics.count(Level::Error),
            warnings: diagnostics.count(Level::Warning),
        };
        run.diagnostics = diagnostics.0;
        let mut report_missing = false;
        if run.what == What::Test {
            if let Some(result) = fs::read_to_string(&junit)
                .ok()
                .and_then(|xml| JunitResult::read(&xml))
            {
                run.tests = result.counts;
                run.failed_tests = result.failures;
            } else {
                report_missing = true;
            }
        }
        run.state = settle(output.status.success(), run.counts.errors, report_missing);
        if run.state == RunState::Failed && run.counts.errors == 0 && run.tests.failed == 0 {
            run.reason = Some(reason_of(
                output.status.success(),
                output.status.code(),
                report_missing,
            ));
        }
        run.ended_at = Some(now());
        Ok(())
    }
}

/// The words after `cargo`: the words of the kind up to a `--`, then the jobs, then the packages (`-p`, or `--workspace`), then the words from the `--` on
/// (the flags of clippy: `-- -D warnings -W clippy::pedantic` must come last, after the packages). `cargo nextest` reads `-j` as its TEST THREADS
/// (set by `{test_threads}` in the command); its build jobs are `--build-jobs`.
fn arguments(
    words: &[String],
    is_test: bool,
    jobs: u32,
    packages: &[PackageName],
    nextest_config: &Path,
    test_threads: u32,
) -> Vec<String> {
    let at = words.iter().position(|w| w == "--").unwrap_or(words.len());
    let fill = |w: &String| {
        w.replace("{nextest_config}", &nextest_config.to_string_lossy())
            .replace("{test_threads}", &test_threads.to_string())
    };
    let mut out: Vec<String> = words[..at].iter().map(fill).collect();
    if is_test {
        out.extend(["--build-jobs".to_owned(), jobs.to_string()]);
    } else {
        out.push(format!("-j{jobs}"));
    }
    if packages.is_empty() {
        out.push("--workspace".to_owned());
    }
    for p in packages {
        out.extend(["-p".to_owned(), p.as_str().to_owned()]);
    }
    out.extend(words[at..].iter().map(fill));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_words_after_a_double_dash_come_last_after_jobs_and_packages() {
        let words: Vec<String> = [
            "clippy",
            "--keep-going",
            "--",
            "-D",
            "warnings",
            "-W",
            "clippy::pedantic",
        ]
        .map(String::from)
        .to_vec();
        let pkgs = [PackageName::parse("fs-foo").unwrap()];
        let got = arguments(&words, false, 4, &pkgs, Path::new("/x"), 4);
        assert_eq!(
            got.join(" "),
            "clippy --keep-going -j4 -p fs-foo -- -D warnings -W clippy::pedantic"
        );
        let all = arguments(&words, false, 2, &[], Path::new("/x"), 4);
        assert_eq!(
            all.join(" "),
            "clippy --keep-going -j2 --workspace -- -D warnings -W clippy::pedantic"
        );
    }

    #[test]
    fn a_test_run_takes_build_jobs_and_the_thread_words_and_a_kind_without_a_double_dash_is_unchanged()
     {
        let words: Vec<String> = [
            "nextest",
            "run",
            "--test-threads",
            "{test_threads}",
            "--config-file",
            "{nextest_config}",
        ]
        .map(String::from)
        .to_vec();
        let got = arguments(&words, true, 4, &[], Path::new("/n.toml"), 3);
        assert_eq!(
            got.join(" "),
            "nextest run --test-threads 3 --config-file /n.toml --build-jobs 4 --workspace"
        );
    }

    #[test]
    fn exit_zero_without_a_readable_test_report_is_failed_not_done() {
        assert_eq!(settle(true, 0, true), RunState::Failed);
        assert_eq!(settle(true, 0, false), RunState::Done);
        assert_eq!(settle(false, 0, false), RunState::Failed);
    }

    #[test]
    fn a_missing_report_gives_its_own_reason_not_the_exit_text() {
        assert_eq!(reason_of(true, Some(0), true), "no-test-report");
        assert!(reason_of(false, Some(101), true).starts_with("cargo exited with 101"));
    }

    #[test]
    fn a_path_with_backslashes_and_a_quote_survives_the_config() {
        let path = Path::new(r#"C:\work\a "b"\x.junit.xml"#);
        let text = nextest_config_for(path).unwrap();
        let back: toml::Table = text.parse().unwrap();
        let got = back["profile"]["default"]["junit"]["path"]
            .as_str()
            .unwrap();
        assert_eq!(got, path.to_string_lossy());
    }
}
