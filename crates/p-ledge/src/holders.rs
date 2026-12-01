//! The key holders of `pledge serve`: one with keys in files, two on a Mac (`adr/mac-process-split.md`).
//!
//! With two, one process holds the keys that ask and makes the presence checks, the other the keys that do not.
//! Each answers one call at a time, so a signature that waits for a touch never holds up one that asks nothing. A
//! key belongs to the holder of its protection, as that holder lists it.

use std::sync::{Arc, Mutex, TryLockError};

use crate::error::{Error, Result};
use crate::holder::{HeldKey, KeyHolder, Protection};

type Slot = Arc<Mutex<Box<dyn KeyHolder>>>;

/// The holders, by what their keys do.
pub struct Holders {
    asking: Slot,
    quiet: Slot,
    asks: bool,
    two: bool,
}

impl Holders {
    /// One holder for every key: the holder in files, or one that asks and holds both kinds.
    #[must_use]
    pub fn one(holder: Box<dyn KeyHolder>) -> Self {
        let asks = holder.asks();
        let slot: Slot = Arc::new(Mutex::new(holder));
        Self { asking: Arc::clone(&slot), quiet: slot, asks, two: false }
    }

    /// `asking` for the keys with a presence check and for the checks without a signature, `quiet` for the keys
    /// without.
    #[must_use]
    pub fn two(asking: Box<dyn KeyHolder>, quiet: Box<dyn KeyHolder>) -> Self {
        let asks = asking.asks();
        Self { asking: Arc::new(Mutex::new(asking)), quiet: Arc::new(Mutex::new(quiet)), asks, two: true }
    }

    /// Whether a presence check is the holder's (a prompt of the system) and not a question of pledge's own.
    #[must_use]
    pub fn asks(&self) -> bool {
        self.asks
    }

    /// The holder of the keys with `protection`.
    #[must_use]
    pub fn of(&self, protection: Protection) -> &Mutex<Box<dyn KeyHolder>> {
        match protection {
            Protection::Presence => self.asking.as_ref(),
            Protection::None => self.quiet.as_ref(),
        }
    }

    /// What `holder` lists of the keys that are its to hold.
    fn part(&self, holder: &mut dyn KeyHolder, protection: Protection) -> Result<Vec<HeldKey>> {
        let mut keys = holder.list()?;
        if self.two {
            keys.retain(|key| key.protection == protection);
        }
        Ok(keys)
    }

    fn parts(&self) -> impl Iterator<Item = Protection> {
        // With one holder its list is the whole list.
        [Protection::Presence, Protection::None].into_iter().take(if self.two { 2 } else { 1 })
    }

    /// Every key, each from the holder of its protection.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if a holder fails or answers nonsense.
    pub fn list(&self) -> Result<Vec<HeldKey>> {
        let mut keys = Vec::new();
        for protection in self.parts() {
            let mut holder = self.of(protection).lock().map_err(|_| Error::Holder("poisoned".into()))?;
            keys.extend(self.part(holder.as_mut(), protection)?);
        }
        Ok(keys)
    }

    /// [`list`](Self::list), unless a holder is in a call now (a prompt can stay for minutes): then `None`.
    pub fn list_if_free(&self) -> Option<Result<Vec<HeldKey>>> {
        let mut keys = Vec::new();
        for protection in self.parts() {
            let mut holder = match self.of(protection).try_lock() {
                Ok(holder) => holder,
                Err(TryLockError::WouldBlock) => return None,
                Err(TryLockError::Poisoned(_)) => return Some(Err(Error::Holder("poisoned".into()))),
            };
            match self.part(holder.as_mut(), protection) {
                Ok(part) => keys.extend(part),
                Err(e) => return Some(Err(e)),
            }
        }
        Some(Ok(keys))
    }
}
