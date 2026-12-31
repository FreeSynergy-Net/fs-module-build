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
        if let Some(head) = &run.head {
            // the whole commit: a row of a reviewer cites it, a shortened one cannot be checked
            let state = match run.dirty {
                Some(true) => format!(" {}", self.words.say("dirty")),
                Some(false) => format!(" {}", self.words.say("clean")),
                None => String::new(),
            };
            let _ = writeln!(out, "{} {head}{state}", self.words.say("head"));
        }
        if let Some(config) = &run.config {
            let id = run
                .config_id
                .as_deref()
                .map_or_else(String::new, |i| format!(" ({i})"));
            let _ = writeln!(out, "{} {}{id}", self.words.say("config"), config.display());
        }
        if let Some(patch) = &run.patch {
            let mark = if run.patch_differs == Some(true) {
                format!(" {}", self.words.say("dirty-patch"))
            } else {
                String::new()
            };
            let _ = writeln!(out, "{} {patch}{mark}", self.words.say("patch"));
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BuildRun, What};

    fn run() -> BuildRun {
        BuildRun::ask("/x/repo".into(), What::Check, vec![], "test".into(), 5)
    }

    #[test]
    fn a_run_without_the_facts_shows_no_head_line() {
        let words = Words::builtin();
        let text = Rendering::new(&words).answer(&run());
        assert!(!text.contains("head "), "{text}");
    }

    #[test]
    fn a_run_shows_its_whole_commit_and_whether_the_sources_were_changed() {
        let words = Words::builtin();
        let mut r = run();
        r.head = Some("0123456789abcdef0123456789abcdef01234567".into());
        r.dirty = Some(false);
        assert!(
            Rendering::new(&words)
                .answer(&r)
                .contains("head 0123456789abcdef0123456789abcdef01234567 clean")
        );
        r.dirty = Some(true);
        assert!(Rendering::new(&words).answer(&r).contains("DIRTY"));
    }

    #[test]
    fn the_config_file_of_the_run_is_shown() {
        let words = Words::builtin();
        let mut r = run();
        assert!(!Rendering::new(&words).answer(&r).contains("config "));
        r.config = Some("/work/x/.fs/ci-patch.toml".into());
        r.config_id = Some("0123456789abcdef0123456789abcdef01234567".into());
        let text = Rendering::new(&words).answer(&r);
        assert!(
            text.contains(
                "config /work/x/.fs/ci-patch.toml (0123456789abcdef0123456789abcdef01234567)"
            ),
            "{text}"
        );
    }

    #[test]
    fn the_patch_files_are_shown_and_marked_when_they_differ_from_the_commit() {
        let words = Words::builtin();
        let mut r = run();
        r.patch = Some(
            ".cargo/config.toml=absent .fs/ci-patch.toml=0123456789abcdef0123456789abcdef01234567"
                .into(),
        );
        r.patch_differs = Some(false);
        let same = Rendering::new(&words).answer(&r);
        assert!(same.contains("patch files .cargo/config.toml=absent .fs/ci-patch.toml=0123456789abcdef0123456789abcdef01234567"), "{same}");
        assert!(!same.contains("DIRTY-PATCH"), "{same}");
        r.patch_differs = Some(true);
        assert!(Rendering::new(&words).answer(&r).contains("DIRTY-PATCH"));
    }
}
