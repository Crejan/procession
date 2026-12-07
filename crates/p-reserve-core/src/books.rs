//! The ledger and the start markers of writing jobs, as one thing that every program that runs a job uses.
//!
//! `preserve run`, `preserve reprovision` and `preserve serve` run a job the same way: the markers of jobs that began
//! and never ended become `interrupted` entries, a marker is written and locked before the job starts, each pair is
//! recorded in the ledger as soon as it is done, and the marker goes when the job's last entry is saved. The rule
//! lives here once ([`Books`]); the programs differ in what they run between those steps.
//!
//! The ledger file is the truth, not a copy held by a program: [`Books::record`] reads it, adds the entry and saves
//! it, so a daemon and a one-shot `preserve run` that overlap in time do not overwrite one another's entries (they
//! can still overlap within the one read and write; no lock is taken).

use std::fs::DirBuilder;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use thiserror::Error;

use crate::ledger::{Ledger, Pair, Run};
use crate::maintenance::{Maintenance, MaintenanceCause, MaintenanceResult};
use crate::marker::{Job, Marker, MarkerDir, MarkerError, Recovered};
use crate::textfile::{Textfile, TextfileError};

/// Why the books could not be kept.
#[derive(Debug, Error)]
pub enum BooksError {
    #[error("cannot make {0}: {1}")]
    Directory(String, std::io::Error),
    #[error("the ledger cannot be written: {0}")]
    Unwritable(TextfileError),
    #[error("{0}")]
    Ledger(#[from] TextfileError),
    #[error("{0}")]
    Marker(#[from] MarkerError),
}

/// The ledger file and the directory of the start markers.
#[derive(Debug, Clone)]
pub struct Books {
    store: Textfile,
    markers: MarkerDir,
}

impl Books {
    /// The books at `ledger` (metric names under `prefix`) and `markers`. Nothing is read or written.
    pub fn new(ledger: &Path, prefix: &str, markers: impl Into<PathBuf>) -> Result<Books, BooksError> {
        Ok(Books { store: Textfile::new(ledger, prefix)?, markers: MarkerDir::new(markers) })
    }

    /// Make sure the ledger can be written before anything is backed up: its directory is made (0755) where it is
    /// not there, and the ledger as it is saved again. A ledger that cannot be written stops a job before it stores
    /// anything, not after.
    pub fn prepare(&self) -> Result<(), BooksError> {
        let ledger = self.store.load()?;
        if let Some(dir) = self.store.path().parent().filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
            DirBuilder::new()
                .recursive(true)
                .mode(0o755)
                .create(dir)
                .map_err(|e| BooksError::Directory(dir.display().to_string(), e))?;
        }
        self.store.save(&ledger).map_err(BooksError::Unwritable)
    }

    /// The ledger as last saved.
    pub fn load(&self) -> Result<Ledger, BooksError> {
        Ok(self.store.load()?)
    }

    /// The pairs of the backups running now, whoever runs them (`marker::MarkerDir::running_backups`).
    pub fn running_backups(&self) -> Result<Vec<Pair>, BooksError> {
        Ok(self.markers.running_backups()?)
    }

    /// Turn the markers of jobs that began and never ended into `interrupted` entries (`marker::MarkerDir::recover`).
    pub fn recover(&self) -> Result<Vec<Recovered>, BooksError> {
        let mut ledger = self.store.load()?;
        Ok(self.markers.recover(&mut ledger, &self.store)?)
    }

    /// Write and lock the marker of `job`, which is about to start.
    pub fn begin(&self, job: &Job) -> Result<Marker, BooksError> {
        Ok(self.markers.begin(job)?)
    }

    /// Note that a due run of `pair` was put off ([`Ledger::defer`]): the saved ledger, or `None` where nothing
    /// changed and nothing was written.
    pub fn defer(&self, pair: Pair, at: SystemTime) -> Result<Option<Ledger>, BooksError> {
        let mut ledger = self.store.load()?;
        if !ledger.defer(pair, at) {
            return Ok(None);
        }
        self.store.save(&ledger).map_err(BooksError::Unwritable)?;
        Ok(Some(ledger))
    }

    /// Record how `task` of `target` ended ([`Ledger::maintained`]): the ledger as it is now, saved where it changed.
    pub fn maintained(
        &self,
        target: &str,
        task: Maintenance,
        result: MaintenanceResult,
        cause: Option<MaintenanceCause>,
        at: SystemTime,
    ) -> Result<Ledger, BooksError> {
        let mut ledger = self.store.load()?;
        if ledger.maintained(target, task, result, cause, at) {
            self.store.save(&ledger).map_err(BooksError::Unwritable)?;
        }
        Ok(ledger)
    }

    /// Record how `pair` ended: read the ledger, add the entry, save it.
    pub fn record(&self, pair: Pair, run: Run, at: SystemTime) -> Result<Ledger, BooksError> {
        let mut ledger = self.store.load()?;
        ledger.record(pair, run, at);
        self.store.save(&ledger).map_err(BooksError::Unwritable)?;
        Ok(ledger)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::marker::JobKind;

    fn books(dir: &Path) -> Books {
        Books::new(&dir.join("state/ledger.prom"), "preserve_", dir.join("state/markers")).unwrap()
    }

    fn job(id: &str) -> Job {
        Job {
            id: id.to_owned(),
            kind: JobKind::Backup,
            pairs: vec![Pair::new("home", "offsite")],
            target: None,
            started: SystemTime::now(),
        }
    }

    #[test]
    fn two_holders_of_the_books_do_not_overwrite_each_others_entries() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (books(dir.path()), books(dir.path()));
        a.prepare().unwrap();
        let now = SystemTime::now();
        a.record(Pair::new("one", "t"), Run::stored(1, 0), now).unwrap();
        // `b` never saw the first entry in memory: it reads the file
        b.record(Pair::new("two", "t"), Run::stored(1, 0), now + Duration::from_secs(1)).unwrap();
        let ledger = a.load().unwrap();
        assert!(ledger.entry(&Pair::new("one", "t")).is_some() && ledger.entry(&Pair::new("two", "t")).is_some());
    }

    #[test]
    fn a_job_that_began_and_was_dropped_is_found_once_as_interrupted() {
        let dir = tempfile::tempdir().unwrap();
        let books = books(dir.path());
        books.prepare().unwrap();
        drop(books.begin(&job("j-1")).unwrap());
        let found = books.recover().unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].pairs, vec![Pair::new("home", "offsite")]);
        assert!(books.recover().unwrap().is_empty());
        let entry = *books.load().unwrap().entry(&Pair::new("home", "offsite")).unwrap();
        assert_eq!(entry.last_cause, Some(crate::ledger::Cause::Interrupted));
    }

    #[test]
    fn prepare_stops_before_anything_where_the_ledger_cannot_be_written() {
        let dir = tempfile::tempdir().unwrap();
        // the ledger's directory is a file: it can be neither made nor written
        std::fs::write(dir.path().join("state"), b"x").unwrap();
        assert!(books(dir.path()).prepare().is_err());
    }
}
