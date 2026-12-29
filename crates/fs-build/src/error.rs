//! The one error type of the crate.
//!
//! Pattern: Value Object – a closed set of ways the queue can fail, each with a reason a person can read.

/// What went wrong.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file system refused.
    #[error("file-system: {0}")]
    Io(#[from] std::io::Error),
    /// A stored run could not be read or written.
    #[error("run object: {0}")]
    Codec(#[from] serde_json::Error),
    /// The settings file is not valid.
    #[error("settings: {0}")]
    Settings(#[from] toml::de::Error),
    /// The request was refused before cargo ran; the reason is a word name of [`crate::Words`].
    #[error("refused: {0}")]
    Refused(&'static str),
    /// The object store refused or could not be reached (the reason is a short fact, never the text of a run).
    #[error("object store: {0}")]
    Store(String),
    /// There is no run with this id.
    #[error("unknown-run")]
    UnknownRun,
}

/// Result of the crate.
pub type Result<T> = std::result::Result<T, Error>;
