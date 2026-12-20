//! Names that are checked once where they enter (parse, don't validate).
//!
//! Pattern: Value Object – a run id and a package name are never a bare `String` after parsing.

use serde::{Deserialize, Serialize};

use crate::{Error, Result};

/// The id of one run: `<milliseconds>-<process>`, sortable by age.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct RunId(String);

impl RunId {
    /// A fresh id for a run asked now by this process.
    #[must_use]
    pub fn fresh() -> Self {
        let ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis());
        Self(format!("{ms:016}-{}", std::process::id()))
    }

    /// Read an id from the edge (a command line argument or a file name).
    ///
    /// # Errors
    /// [`Error::UnknownRun`] when it holds anything but letters, digits and dash.
    pub fn parse(text: &str) -> Result<Self> {
        let ok = !text.is_empty()
            && text.len() <= 64
            && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
        if ok {
            Ok(Self(text.to_owned()))
        } else {
            Err(Error::UnknownRun)
        }
    }

    /// The id as text (file names, output).
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RunId {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        Self::parse(&value)
    }
}

impl From<RunId> for String {
    fn from(id: RunId) -> Self {
        id.0
    }
}

/// A cargo package name (`-p <name>`), checked so no option can hide in it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct PackageName(String);

impl PackageName {
    /// Read a package name from the edge.
    ///
    /// # Errors
    /// [`Error::Refused`] when it holds anything but letters, digits, dash and underscore.
    pub fn parse(text: &str) -> Result<Self> {
        let ok = !text.is_empty()
            && !text.starts_with('-')
            && text
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if ok {
            Ok(Self(text.to_owned()))
        } else {
            Err(Error::Refused("refused-package"))
        }
    }

    /// The name as text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for PackageName {
    type Error = Error;
    fn try_from(value: String) -> Result<Self> {
        Self::parse(&value)
    }
}

impl From<PackageName> for String {
    fn from(name: PackageName) -> Self {
        name.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_with_a_path_is_refused() {
        assert!(RunId::parse("../etc").is_err());
        assert!(RunId::parse(RunId::fresh().as_str()).is_ok());
    }

    #[test]
    fn a_package_that_looks_like_an_option_is_refused() {
        assert!(PackageName::parse("--manifest-path").is_err());
        assert!(PackageName::parse("fs-types").is_ok());
    }
}
