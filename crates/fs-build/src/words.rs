//! The words the command line shows, named, with the languages inside.
//!
//! Pattern: Flyweight – one table loaded once; callers ask by name and never hold text of their own
//! (stand-in for the text object crate, same shape: name in, text out, language inside).

use std::collections::BTreeMap;

use serde::Deserialize;

const DATA: &str = include_str!("../data/words.toml");

#[derive(Deserialize)]
struct Entry {
    en: String,
}

/// The table of words.
#[derive(Debug)]
pub struct Words(BTreeMap<String, String>);

impl Words {
    /// The built-in words.
    ///
    /// # Panics
    /// Never for the shipped data (a test reads it).
    #[must_use]
    pub fn builtin() -> Self {
        let table: BTreeMap<String, Entry> = toml::from_str(DATA).expect("shipped words are valid");
        Self(table.into_iter().map(|(k, v)| (k, v.en)).collect())
    }

    /// Whether the table knows this name.
    #[must_use]
    pub fn has(&self, name: &str) -> bool {
        self.0.contains_key(name)
    }

    /// The text of a word; an unknown name shows the name itself, so nothing is hidden.
    #[must_use]
    pub fn say<'a>(&'a self, name: &'a str) -> &'a str {
        self.0.get(name).map_or(name, String::as_str)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_the_code_names_exists() {
        let w = Words::builtin();
        for name in [
            "waiting",
            "running",
            "done",
            "failed",
            "refused",
            "errors",
            "warnings",
            "run",
            "head",
            "dirty",
            "clean",
            "patch",
            "dirty-patch",
            "refused-config",
            "config",
            "none",
            "no-runs",
            "unknown-run",
            "refused-what",
            "refused-repo",
            "refused-package",
            "refused-wrapper",
            "still-running",
            "log",
            "file-system",
        ] {
            assert!(w.has(name), "{name}");
        }
    }
}
