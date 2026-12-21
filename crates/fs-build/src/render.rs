//! The answer a session reads: counts first, then errors, then warnings, then where the full log is.
//!
//! Pattern: Facade – one text for a whole run, built from the run object and the words table.

use std::fmt::Write as _;

use crate::{BuildRun, Level, RunState, Words};

/// The text forms of a run.
pub struct Rendering<'a> {
    words: &'a Words,
}

impl<'a> Rendering<'a> {
    /// A rendering with these words.
    #[must_use]
    pub fn new(words: &'a Words) -> Self {
        Self { words }
    }

    /// One line for `fs-build list`.
    #[must_use]
    pub fn line(&self, run: &BuildRun) -> String {
        let repo = run
            .repo
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        format!(
            "{}  {:<8}  {:<6}  {}  {}  {}={} {}={}",
            run.id.as_str(),
            self.words.say(run.state.word()),
            run.what.name(),
            repo,
            run.asked_by,
            self.words.say("errors"),
            run.counts.errors,
            self.words.say("warnings"),
            run.counts.warnings
        )
    }

    /// The full answer.
    #[must_use]
    pub fn answer(&self, run: &BuildRun) -> String {
        let mut out = format!(
            "{} {}: {}\n",
            self.words.say("run"),
            run.id.as_str(),
            self.words.say(run.state.word())
        );
        if matches!(run.state, RunState::Waiting | RunState::Running) {
            let _ = writeln!(out, "{}", self.words.say("still-running"));
            return out;
        }
        let _ = writeln!(
            out,
            "{}={} {}={}",
            self.words.say("errors"),
            run.counts.errors,
            self.words.say("warnings"),
            run.counts.warnings
        );
        if let Some(reason) = &run.reason {
            let _ = writeln!(out, "{}", self.words.say(reason));
        }
        if run.diagnostics.is_empty() && run.state == RunState::Done {
            let _ = writeln!(out, "{}", self.words.say("none"));
        }
        for level in [Level::Error, Level::Warning] {
            for d in run.diagnostics.iter().filter(|d| d.level == level) {
                let _ = write!(out, "\n{}", d.rendered.trim_end());
                if d.packages.len() > 1 {
                    let _ = write!(out, "\n  ({})", d.packages.join(", "));
                }
                out.push('\n');
            }
        }
        if run.what == crate::What::Test {
            let t = run.tests;
            let _ = writeln!(
                out,
                "\n{}={} {}={} {}={}",
                self.words.say("tests-passed"),
                t.passed,
                self.words.say("tests-failed"),
                t.failed,
                self.words.say("tests-skipped"),
                t.skipped
            );
            for f in &run.failed_tests {
                let _ = writeln!(
                    out,
                    "\n{} {}\n{}",
                    self.words.say("test-failed"),
                    f.name,
                    f.output.trim_end()
                );
            }
        }
        if let Some(log) = &run.log {
            let _ = writeln!(out, "\n{}: {}", self.words.say("log"), log.display());
        }
        out
    }
}
