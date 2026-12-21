//! Reads the XML (`JUnit`) report nextest wrote, with the crate `quick-junit`.
//!
//! Pattern: Adapter – `quick-junit` (nextest's own crate) reads the XML; this turns its report into the counts and the
//! failed tests of a run. libtest's JSON is unstable and not used.

use quick_junit::{Report, TestCaseStatus};

use crate::{TestCounts, TestFailure};

/// The result of reading a report.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct JunitResult {
    /// Passed, failed, skipped.
    pub counts: TestCounts,
    /// The failed tests, in the order of the report.
    pub failures: Vec<TestFailure>,
}

impl JunitResult {
    /// Read a report; `None` when it is not valid.
    #[must_use]
    pub fn read(xml: &str) -> Option<Self> {
        let report = Report::deserialize_from_str(xml).ok()?;
        let mut out = Self::default();
        for suite in &report.test_suites {
            for case in &suite.test_cases {
                match &case.status {
                    TestCaseStatus::Success { .. } => out.counts.passed += 1,
                    TestCaseStatus::Skipped { .. } => out.counts.skipped += 1,
                    TestCaseStatus::NonSuccess {
                        message,
                        description,
                        ..
                    } => {
                        out.counts.failed += 1;
                        let name = match &case.classname {
                            Some(c) => format!("{}::{}", c.as_str(), case.name.as_str()),
                            None => case.name.as_str().to_owned(),
                        };
                        let text = |x: &Option<quick_junit::XmlString>| {
                            x.as_ref()
                                .map(|v| v.as_str().to_owned())
                                .unwrap_or_default()
                        };
                        out.failures.push(TestFailure {
                            name,
                            message: text(message).lines().next().unwrap_or_default().to_owned(),
                            output: text(description),
                        });
                    }
                }
            }
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuites name="nextest-run" tests="3" failures="1" errors="0">
  <testsuite name="demo" tests="3" disabled="0" errors="0" failures="1">
    <testcase name="ok_one" classname="demo"/>
    <testcase name="skipped_one" classname="demo"><skipped/></testcase>
    <testcase name="bad_one" classname="demo"><failure message="assertion failed: 1 == 2">panicked at src/lib.rs:3</failure></testcase>
  </testsuite>
</testsuites>"#;

    #[test]
    fn counts_and_the_failed_test_are_read_from_a_report() {
        let r = JunitResult::read(XML).unwrap();
        assert_eq!(
            (r.counts.passed, r.counts.failed, r.counts.skipped),
            (1, 1, 1)
        );
        assert_eq!(r.failures[0].name, "demo::bad_one");
        assert_eq!(r.failures[0].message, "assertion failed: 1 == 2");
        assert!(r.failures[0].output.contains("src/lib.rs:3"));
    }

    #[test]
    fn a_broken_report_is_none_not_a_guess() {
        assert!(JunitResult::read("not xml at all <").is_none());
    }
}
