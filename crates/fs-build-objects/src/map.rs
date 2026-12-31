//! A run, a diagnostic and a failed test as rows of the sheet, and back.
//!
//! Pattern: Mapper (pure functions, no host). `asked-by` is NEVER written: the host computes it from the stamp, so a caller cannot pass it.
//! Texts that can be long are bounded before they are written (a cap per message, per rendered text and per test output).

use fs_build::{
    BuildRun, Counts, Diagnostic, Level, PackageName, RunId, RunState, TestCounts, TestFailure,
    What,
};

use std::path::PathBuf;

use crate::port::Row;
use crate::time::{from_text, to_text};

/// The longest message of a diagnostic or failed test, in bytes.
pub const MAX_MESSAGE: usize = 4 * 1024;
/// The longest rendered text of a diagnostic, in bytes.
pub const MAX_RENDERED: usize = 16 * 1024;
/// The longest output of a failed test, in bytes.
pub const MAX_OUTPUT: usize = 16 * 1024;
/// The most diagnostics stored for one run (the counts keep the true numbers).
pub const MAX_DIAGNOSTICS: usize = 5_000;
/// The most failed tests stored for one run.
pub const MAX_FAILURES: usize = 1_000;

/// The text cut at a character boundary to at most `max` bytes, with an ellipsis when it was cut.
#[must_use]
pub fn bounded(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_owned();
    }
    let mut end = max.saturating_sub(3);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn pair(key: &str, value: impl Into<String>) -> (String, String) {
    (key.to_owned(), value.into())
}

fn some(row: &mut Row, key: &str, value: Option<String>) {
    if let Some(v) = value {
        row.push(pair(key, v));
    }
}

/// How many messages and failed tests are NOT stored because of the bounds (the counts of the run stay the true numbers).
#[must_use]
pub fn truncated(run: &BuildRun) -> usize {
    run.diagnostics.len().saturating_sub(MAX_DIAGNOSTICS)
        + run.failed_tests.len().saturating_sub(MAX_FAILURES)
}

/// The fields a run is created with (and changed by): everything but `asked-by`, which the host computes.
#[must_use]
pub fn run_row(run: &BuildRun) -> Row {
    let mut row = vec![
        pair("label", run.id.as_str()),
        pair("repo", run.repo.to_string_lossy()),
        pair("what", run.what.name()),
        pair(
            "packages",
            run.packages
                .iter()
                .map(PackageName::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        pair("priority", run.priority.to_string()),
        pair("state", run.state.word()),
        pair("asked-at", to_text(run.asked_at)),
        pair("errors", run.counts.errors.to_string()),
        pair("warnings", run.counts.warnings.to_string()),
        pair("tests-passed", run.tests.passed.to_string()),
        pair("tests-failed", run.tests.failed.to_string()),
        pair("tests-skipped", run.tests.skipped.to_string()),
        pair("truncated", truncated(run).to_string()),
    ];
    some(&mut row, "started-at", run.started_at.map(to_text));
    some(&mut row, "ended-at", run.ended_at.map(to_text));
    some(&mut row, "reason", run.reason.clone());
    some(&mut row, "head", run.head.clone());
    some(
        &mut row,
        "source-state",
        run.dirty
            .map(|d| if d { "dirty" } else { "clean" }.to_owned()),
    );
    some(&mut row, "patch", run.patch.clone());
    some(&mut row, "config-id", run.config_id.clone());
    some(
        &mut row,
        "config",
        run.config.as_ref().map(|c| c.display().to_string()),
    );
    some(
        &mut row,
        "patch-state",
        run.patch_differs
            .map(|d| if d { "differs" } else { "same" }.to_owned()),
    );
    some(&mut row, "worker", run.worker.map(|w| w.to_string()));
    some(
        &mut row,
        "log",
        run.log.as_ref().map(|l| l.to_string_lossy().into_owned()),
    );
    row
}

/// The fields that change over a run's life (written by an update): the label, the repo, the request and `asked-at` never change.
#[must_use]
pub fn run_changes(run: &BuildRun) -> Row {
    let mut row = run_row(run);
    row.retain(|(k, _)| {
        !matches!(
            k.as_str(),
            "label" | "repo" | "what" | "packages" | "priority" | "asked-at"
        )
    });
    // a field that is gone now (a released claim) is written as empty
    for key in [
        "started-at",
        "ended-at",
        "reason",
        "head",
        "source-state",
        "patch",
        "patch-state",
        "config",
        "config-id",
        "worker",
        "log",
    ] {
        if !row.iter().any(|(k, _)| k == key) {
            row.push(pair(key, ""));
        }
    }
    row
}

/// One diagnostic as a row following the run `of_run` (its object id).
#[must_use]
pub fn diagnostic_row(of_run: &str, index: usize, d: &Diagnostic) -> Row {
    let mut row = vec![
        pair("label", format!("{of_run}#{index}")),
        pair("of-run", of_run),
        pair(
            "level",
            if d.level == Level::Error {
                "error"
            } else {
                "warning"
            },
        ),
        pair("message", bounded(&d.message, MAX_MESSAGE)),
        pair("rendered", bounded(&d.rendered, MAX_RENDERED)),
        pair("packages", d.packages.join(" ")),
    ];
    some(&mut row, "code", d.code.clone());
    some(&mut row, "file", d.file.clone());
    some(&mut row, "line", d.line.map(|n| n.to_string()));
    some(&mut row, "column", d.column.map(|n| n.to_string()));
    row
}

/// One failed test as a row following the run.
#[must_use]
pub fn failure_row(of_run: &str, f: &TestFailure) -> Row {
    vec![
        pair("label", bounded(&f.name, 512)),
        pair("of-run", of_run),
        pair("message", bounded(&f.message, MAX_MESSAGE)),
        pair("output", bounded(&f.output, MAX_OUTPUT)),
    ]
}

fn field<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
        .filter(|v| !v.is_empty())
}

fn number<T: std::str::FromStr>(row: &Row, key: &str) -> Option<T> {
    field(row, key)?.parse().ok()
}

/// The run of a row (without its diagnostics and failed tests, which are separate objects). `None` for a row that is not a run.
#[must_use]
pub fn run_of(row: &Row) -> Option<BuildRun> {
    Some(BuildRun {
        id: RunId::parse(field(row, "label")?).ok()?,
        repo: field(row, "repo")?.into(),
        what: What::parse(field(row, "what")?)?,
        packages: field(row, "packages").map_or_else(Vec::new, |p| {
            p.split_whitespace()
                .filter_map(|n| PackageName::parse(n).ok())
                .collect()
        }),
        asked_by: field(row, "asked-by").unwrap_or_default().to_owned(),
        priority: number(row, "priority")?,
        state: state_of(field(row, "state")?)?,
        asked_at: from_text(field(row, "asked-at")?)?,
        started_at: field(row, "started-at").and_then(from_text),
        ended_at: field(row, "ended-at").and_then(from_text),
        diagnostics: Vec::new(),
        counts: Counts {
            errors: number(row, "errors")?,
            warnings: number(row, "warnings")?,
        },
        tests: TestCounts {
            passed: number(row, "tests-passed").unwrap_or(0),
            failed: number(row, "tests-failed").unwrap_or(0),
            skipped: number(row, "tests-skipped").unwrap_or(0),
        },
        failed_tests: Vec::new(),
        worker: number(row, "worker"),
        log: field(row, "log").map(Into::into),
        reason: field(row, "reason").map(str::to_owned),
        head: field(row, "head").map(str::to_owned),
        dirty: field(row, "source-state").and_then(|w| match w {
            "dirty" => Some(true),
            "clean" => Some(false),
            _ => None,
        }),
        patch: field(row, "patch").map(str::to_owned),
        config: field(row, "config").map(PathBuf::from),
        config_id: field(row, "config-id").map(str::to_owned),
        patch_differs: field(row, "patch-state").and_then(|w| match w {
            "differs" => Some(true),
            "same" => Some(false),
            _ => None,
        }),
    })
}

/// The state of its word.
#[must_use]
pub fn state_of(word: &str) -> Option<RunState> {
    [
        RunState::Waiting,
        RunState::Running,
        RunState::Done,
        RunState::Failed,
        RunState::Refused,
    ]
    .into_iter()
    .find(|s| s.word() == word)
}

/// The diagnostic of a row.
#[must_use]
pub fn diagnostic_of(row: &Row) -> Option<Diagnostic> {
    Some(Diagnostic {
        level: if field(row, "level")? == "error" {
            Level::Error
        } else {
            Level::Warning
        },
        code: field(row, "code").map(str::to_owned),
        file: field(row, "file").map(str::to_owned),
        line: number(row, "line"),
        column: number(row, "column"),
        message: field(row, "message")?.to_owned(),
        rendered: field(row, "rendered").unwrap_or_default().to_owned(),
        packages: field(row, "packages").map_or_else(Vec::new, |p| {
            p.split_whitespace().map(str::to_owned).collect()
        }),
    })
}

/// The failed test of a row.
#[must_use]
pub fn failure_of(row: &Row) -> Option<TestFailure> {
    Some(TestFailure {
        name: field(row, "label")?.to_owned(),
        message: field(row, "message")?.to_owned(),
        output: field(row, "output").unwrap_or_default().to_owned(),
    })
}
