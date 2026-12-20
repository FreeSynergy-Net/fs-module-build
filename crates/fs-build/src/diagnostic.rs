//! One diagnostic as a whole, and the list that is deduplicated and sorted.
//!
//! Pattern: Value Object + Builder – `Diagnostics::collect` takes cargo's JSON stream (parsed by the
//! crate `cargo_metadata`, no parser of our own), merges the same message from several targets into one
//! entry and sorts by file and line.

use std::collections::BTreeMap;
use std::io::BufRead;

use cargo_metadata::Message;
use cargo_metadata::diagnostic::DiagnosticLevel;
use serde::{Deserialize, Serialize};

/// How serious.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Level {
    /// Stops the build.
    Error,
    /// Should be fixed.
    Warning,
}

/// One message of the compiler, whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    /// Error or warning.
    pub level: Level,
    /// The lint or error code (`E0432`, `clippy::needless_return`), when there is one.
    pub code: Option<String>,
    /// The file of the main span, relative to the workspace.
    pub file: Option<String>,
    /// Its line.
    pub line: Option<usize>,
    /// Its column.
    pub column: Option<usize>,
    /// The short message.
    pub message: String,
    /// The text as the compiler prints it, with the code and the hints.
    pub rendered: String,
    /// The packages whose build gave this message (one entry when several targets repeat it).
    pub packages: Vec<String>,
}

/// The sorted, merged list of a run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diagnostics(pub Vec<Diagnostic>);

type Key = (
    Level,
    Option<String>,
    Option<usize>,
    Option<usize>,
    Option<String>,
    String,
);

impl Diagnostics {
    /// Read cargo's `--message-format=json` stream (lines that are not messages are ignored).
    pub fn collect(stream: impl BufRead) -> Self {
        let mut merged: BTreeMap<Key, Diagnostic> = BTreeMap::new();
        for message in Message::parse_stream(stream).map_while(Result::ok) {
            let Message::CompilerMessage(m) = message else {
                continue;
            };
            let level = match m.message.level {
                DiagnosticLevel::Error | DiagnosticLevel::Ice => Level::Error,
                DiagnosticLevel::Warning => Level::Warning,
                _ => continue,
            };
            let span = m.message.spans.iter().find(|s| s.is_primary);
            let d = Diagnostic {
                level,
                code: m.message.code.as_ref().map(|c| c.code.clone()),
                file: span.map(|s| s.file_name.clone()),
                line: span.map(|s| s.line_start),
                column: span.map(|s| s.column_start),
                message: m.message.message.clone(),
                rendered: m
                    .message
                    .rendered
                    .clone()
                    .unwrap_or_else(|| m.message.message.clone()),
                packages: vec![package_name(&m.package_id.repr)],
            };
            // A summary line ("N warnings emitted") is a count, not a finding.
            if d.file.is_none()
                && (d.message.contains("warning") || d.message.starts_with("aborting due to"))
                && d.code.is_none()
            {
                continue;
            }
            let key = (
                d.level,
                d.file.clone(),
                d.line,
                d.column,
                d.code.clone(),
                d.message.clone(),
            );
            merged
                .entry(key)
                .and_modify(|e| {
                    for p in &d.packages {
                        if !e.packages.contains(p) {
                            e.packages.push(p.clone());
                        }
                    }
                })
                .or_insert(d);
        }
        // Errors first, then by file and line (the key order already puts Error before Warning).
        Self(merged.into_values().collect())
    }

    /// How many of one level.
    #[must_use]
    pub fn count(&self, level: Level) -> usize {
        self.0.iter().filter(|d| d.level == level).count()
    }
}

/// `path+file:///x/y#fs-types@0.1.11` or `fs-types 0.1.11 (...)` → `fs-types`.
fn package_name(repr: &str) -> String {
    let after_hash = repr.rsplit_once('#').map_or(repr, |(_, t)| t);
    let name = after_hash.split(['@', ' ']).next().unwrap_or(after_hash);
    if name.chars().all(|c| c.is_ascii_digit() || c == '.') {
        repr.rsplit('/')
            .next()
            .unwrap_or(repr)
            .split(['#', '@'])
            .next()
            .unwrap_or(repr)
            .to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(level: &str, msg: &str, file: &str, ln: usize, pkg: &str) -> String {
        format!(
            r#"{{"reason":"compiler-message","package_id":"path+file:///x/{pkg}#{pkg}@0.1.0","manifest_path":"/x/{pkg}/Cargo.toml","target":{{"kind":["lib"],"crate_types":["lib"],"name":"{pkg}","src_path":"/x/{pkg}/src/lib.rs","edition":"2024","doc":true,"doctest":true,"test":true}},"message":{{"rendered":"{level}: {msg}","$message_type":"diagnostic","children":[],"level":"{level}","message":"{msg}","spans":[{{"byte_end":1,"byte_start":0,"column_end":2,"column_start":1,"expansion":null,"file_name":"{file}","is_primary":true,"label":null,"line_end":{ln},"line_start":{ln},"suggested_replacement":null,"suggestion_applicability":null,"text":[]}}],"code":null}}}}"#
        )
    }

    #[test]
    fn errors_come_first_then_by_file_and_line_and_repeats_merge() {
        let stream = [
            line("warning", "unused x", "src/b.rs", 9, "a"),
            line("error", "boom", "src/z.rs", 1, "a"),
            line("warning", "unused x", "src/b.rs", 9, "b"),
            line("warning", "unused y", "src/a.rs", 3, "a"),
        ]
        .join("\n");
        let d = Diagnostics::collect(stream.as_bytes());
        let order: Vec<_> = d.0.iter().map(|x| x.message.as_str()).collect();
        assert_eq!(order, ["boom", "unused y", "unused x"]);
        assert_eq!(d.0[2].packages, ["a", "b"]);
        assert_eq!((d.count(Level::Error), d.count(Level::Warning)), (1, 2));
    }
}
