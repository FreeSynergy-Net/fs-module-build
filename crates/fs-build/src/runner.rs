//! Runs cargo once for a run and fills in the result.
//!
//! Pattern: Command executor – one cargo call per run with everything at once (`--keep-going`, JSON
//! messages); stdout is the message stream (parsed by `Diagnostics`), stderr and stdout both go to the full log.

use std::fs::{self, OpenOptions};
use std::io::{BufReader, Cursor, Write};
use std::process::{Command, Stdio};

use crate::run::now;
use crate::{BuildRun, Counts, Diagnostics, Level, Result, RunState, Settings};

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

        let mut cmd = match self.settings.wrapper.split_first() {
            Some((first, rest)) => {
                let mut c = Command::new(first);
                c.args(rest).arg("cargo");
                c
            }
            None => Command::new("cargo"),
        };
        cmd.args(args).current_dir(&run.repo);
        cmd.arg(format!("-j{}", self.settings.jobs));
        if run.packages.is_empty() {
            cmd.arg("--workspace");
        }
        for p in &run.packages {
            cmd.arg("-p").arg(p.as_str());
        }
        for (k, v) in &self.settings.env {
            if std::env::var_os(k).is_none() {
                cmd.env(k, v);
            }
        }
        cmd.env("CARGO_TARGET_DIR", self.settings.target_of(&run.repo));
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
        run.state = if output.status.success() && run.counts.errors == 0 {
            RunState::Done
        } else {
            RunState::Failed
        };
        if run.state == RunState::Failed && run.counts.errors == 0 {
            run.reason = Some(format!(
                "cargo exited with {}; see the full log",
                output
                    .status
                    .code()
                    .map_or_else(|| "a signal".to_owned(), |c| c.to_string())
            ));
        }
        run.ended_at = Some(now());
        Ok(())
    }
}
