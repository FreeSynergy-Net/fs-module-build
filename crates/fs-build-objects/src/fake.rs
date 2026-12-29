//! An in-memory port: the host as far as the store needs it (revisions, unique label per kind, `changed` on a stale revision).
//!
//! Pattern: Fake (a test double that keeps the rules of the real one that the rows need). A row `Refused` is made by `refuse_next`.

use std::collections::BTreeMap;
use std::sync::Mutex;

use crate::port::{ObjId, PortError, Row, RunPort, Stored};

/// The most rows a `create_many` takes (the host's block).
pub const BLOCK_ROWS: usize = 500;

#[derive(Default)]
struct Inner {
    next: u64,
    objects: BTreeMap<(String, String), Stored>,
    blocks: Vec<usize>,
    refuse: Option<String>,
    blocks_left: Option<usize>,
}

/// The fake.
#[derive(Default)]
pub struct FakePort(Mutex<Inner>);

impl FakePort {
    /// An empty host.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next write is refused with this host word.
    ///
    /// # Panics
    ///
    /// When another thread panicked while holding the fake's lock.
    pub fn refuse_next(&self, word: &str) {
        self.0.lock().unwrap().refuse = Some(word.to_owned());
    }

    /// The host fails (is unreachable) after this many more `create_many` blocks: a crash between blocks.
    ///
    /// # Panics
    ///
    /// When another thread panicked while holding the fake's lock.
    pub fn fail_after_blocks(&self, blocks: usize) {
        self.0.lock().unwrap().blocks_left = Some(blocks);
    }

    /// The sizes of the `create_many` blocks so far.
    ///
    /// # Panics
    ///
    /// When another thread panicked while holding the fake's lock.
    #[must_use]
    pub fn blocks(&self) -> Vec<usize> {
        self.0.lock().unwrap().blocks.clone()
    }

    /// Another worker changes a field behind the store's back (the revision rises).
    ///
    /// # Panics
    ///
    /// When another thread panicked while holding the fake's lock.
    pub fn touch(&self, kind: &str, id: &ObjId) {
        let mut inner = self.0.lock().unwrap();
        if let Some(o) = inner.objects.get_mut(&(kind.to_owned(), id.0.clone())) {
            o.revision += 1;
        }
    }
}

fn get<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
}

impl RunPort for FakePort {
    fn create(&self, kind: &str, row: &Row) -> Result<ObjId, PortError> {
        let mut inner = self.0.lock().unwrap();
        if let Some(word) = inner.refuse.take() {
            return Err(PortError::Refused(word));
        }
        if get(row, "asked-by").is_some() {
            return Err(PortError::Refused("field-computed".to_owned()));
        }
        if let Some(label) = get(row, "label")
            && inner.objects.iter().any(|((k, _), o)| {
                k == kind && get(&o.row, "label") == Some(label) && kind == "build-run"
            })
        {
            return Err(PortError::Refused("label-taken".to_owned()));
        }
        inner.next += 1;
        let id = ObjId(format!("obj-{}", inner.next));
        let stored = Stored {
            id: id.clone(),
            revision: 1,
            row: row.clone(),
        };
        inner
            .objects
            .insert((kind.to_owned(), id.0.clone()), stored);
        Ok(id)
    }

    fn update(&self, kind: &str, id: &ObjId, expect: u64, changes: &Row) -> Result<u64, PortError> {
        let mut inner = self.0.lock().unwrap();
        if let Some(word) = inner.refuse.take() {
            return Err(PortError::Refused(word));
        }
        let o = inner
            .objects
            .get_mut(&(kind.to_owned(), id.0.clone()))
            .ok_or(PortError::Unknown)?;
        if o.revision != expect {
            return Err(PortError::Changed);
        }
        if changes
            .iter()
            .any(|(k, _)| k == "asked-by" || k == "label" || k == "of-run")
        {
            return Err(PortError::Refused("field-read-only".to_owned()));
        }
        for (k, v) in changes {
            match o.row.iter_mut().find(|(rk, _)| rk == k) {
                Some(slot) => slot.1.clone_from(v),
                None => o.row.push((k.clone(), v.clone())),
            }
        }
        o.revision += 1;
        Ok(o.revision)
    }

    fn create_many(&self, kind: &str, rows: &[Row]) -> Result<(), PortError> {
        {
            let mut inner = self.0.lock().unwrap();
            if let Some(word) = inner.refuse.take() {
                return Err(PortError::Refused(word));
            }
            if let Some(left) = inner.blocks_left.as_mut() {
                if *left == 0 {
                    return Err(PortError::Unavailable);
                }
                *left -= 1;
            }
            if rows.len() > BLOCK_ROWS {
                return Err(PortError::Refused("block-too-large".to_owned()));
            }
            inner.blocks.push(rows.len());
        }
        for row in rows {
            self.create(kind, row)?;
        }
        Ok(())
    }

    fn find_by_label(&self, kind: &str, label: &str) -> Result<Option<Stored>, PortError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .objects
            .iter()
            .find(|((k, _), o)| k == kind && get(&o.row, "label") == Some(label))
            .map(|(_, o)| o.clone()))
    }

    fn list(&self, kind: &str) -> Result<Vec<Stored>, PortError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .objects
            .iter()
            .filter(|((k, _), _)| k == kind)
            .map(|(_, o)| o.clone())
            .collect())
    }

    fn list_of_run(&self, kind: &str, run: &ObjId) -> Result<Vec<Stored>, PortError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .objects
            .iter()
            .filter(|((k, _), o)| k == kind && get(&o.row, "of-run") == Some(run.0.as_str()))
            .map(|(_, o)| o.clone())
            .collect())
    }
}
