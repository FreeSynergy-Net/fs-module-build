//! The port between the run store and the object host.
//!
//! Pattern: Port (the host is async and lives in the composition root; this trait is the small sync face the store needs, so the mapping,
//! the claim and the forward state order are rowed with an in-memory fake). A row is a list of (field word, text) pairs: the field word is
//! the KEBAB spelling of the sheet field (`started-at` for `started_at`), the value is the text the host stores (integers in decimal, a dateTime as RFC 3339).

/// One row: (field word, value). The words are kebab, as the host wants them.
pub type Row = Vec<(String, String)>;

/// The id the host assigned to an object.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ObjId(pub String);

/// An object as the host holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    /// Its id.
    pub id: ObjId,
    /// Its revision (the expected value of the next `update`).
    pub revision: u64,
    /// Its fields.
    pub row: Row,
}

/// Why the host did not do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PortError {
    /// The revision was not the expected one: another worker was faster (nothing changed).
    Changed,
    /// There is no such object.
    Unknown,
    /// The host refused it (a field outside the written words, a read-only field, a ceiling), with the host's word.
    Refused(String),
    /// The host could not be reached.
    Unavailable,
}

/// The few host words the store needs.
pub trait RunPort: Send + Sync {
    /// Creates one object of the kind. `asked-by` is never in the row: the host computes it from the stamp.
    ///
    /// # Errors
    /// [`PortError`].
    fn create(&self, kind: &str, row: &Row) -> Result<ObjId, PortError>;

    /// Changes fields of one object under the expected revision; returns the new revision.
    ///
    /// # Errors
    /// [`PortError::Changed`] when the revision is not the expected one; others as in [`RunPort::create`].
    fn update(&self, kind: &str, id: &ObjId, expect: u64, changes: &Row) -> Result<u64, PortError>;

    /// Creates many objects of one kind in one unit (the caller keeps a block to 500 rows and 1 MiB).
    ///
    /// # Errors
    /// [`PortError`]; nothing is created then.
    fn create_many(&self, kind: &str, rows: &[Row]) -> Result<(), PortError>;

    /// The object of the kind with this label (the run id text), if any.
    ///
    /// # Errors
    /// [`PortError::Unavailable`] or [`PortError::Refused`].
    fn find_by_label(&self, kind: &str, label: &str) -> Result<Option<Stored>, PortError>;

    /// All objects of the kind.
    ///
    /// # Errors
    /// As [`RunPort::find_by_label`].
    fn list(&self, kind: &str) -> Result<Vec<Stored>, PortError>;

    /// The objects of the kind that follow this run (`of-run` is its id).
    ///
    /// # Errors
    /// As [`RunPort::find_by_label`].
    fn list_of_run(&self, kind: &str, run: &ObjId) -> Result<Vec<Stored>, PortError>;
}
