//! The store behind the core: one trait for what a transaction can read and write, one for running a transaction.
//! The rules (`ops`) are written once against [`Tx`]; a store only has to make `transaction` atomic. The SQLite store
//! of the SPEC (`BEGIN IMMEDIATE`) is a second implementation; [`MemStore`] is the first, for tests.

use std::collections::BTreeMap;
use std::sync::Mutex;

use jiff::Timestamp;
use uuid::Uuid;

use crate::error::{Code, Error, Refusal, Result};
use crate::model::{Event, EventKind, Person, ReleaseReason, Reservation, Resource, SyncRow};
use crate::token::TokenRecord;

/// What one transaction may do. Every method may fail with [`Error::Storage`].
pub trait Tx {
    /// A resource by id.
    fn resource(&self, id: &str) -> Result<Option<Resource>>;
    /// Insert or replace a resource.
    fn put_resource(&mut self, r: Resource) -> Result<()>;
    /// All resources, by id.
    fn resources(&self) -> Result<Vec<Resource>>;
    /// The open reservations of a resource.
    fn reservations_of(&self, resource: &str) -> Result<Vec<Reservation>>;
    /// An open reservation by id.
    fn reservation(&self, id: Uuid) -> Result<Option<Reservation>>;
    /// Open reservations whose `until` is at or before `now` (of one resource, or of all).
    fn reservations_due(&self, now: Timestamp, resource: Option<&str>) -> Result<Vec<Reservation>>;
    /// Insert or replace an open reservation. Refuses with `held` if another open reservation of the same resource
    /// has the same holder: the partial unique index of the SPEC, the second line behind the checks.
    fn put_reservation(&mut self, r: Reservation) -> Result<()>;
    /// Close an open reservation at `at`: it is no longer open (a store may keep the row; the history is the events).
    fn close_reservation(&mut self, id: Uuid, at: Timestamp) -> Result<()>;
    /// A person by login.
    fn person(&self, login: &str) -> Result<Option<Person>>;
    /// Insert or replace a person.
    fn put_person(&mut self, p: Person) -> Result<()>;
    /// The login of every person, in order.
    fn person_logins(&self) -> Result<Vec<String>>;
    /// Append to the history; the store gives `seq`.
    fn append_event(&mut self, e: Event) -> Result<()>;
    /// The history of a resource, oldest first.
    fn events_of(&self, resource: &str) -> Result<Vec<Event>>;
    /// The highest sequence number of any event, 0 if there is none.
    fn last_event_seq(&self) -> Result<u64>;
    /// Events of every resource with a sequence number above `seq`, oldest first, at most `limit`.
    fn events_after(&self, seq: u64, limit: usize) -> Result<Vec<Event>>;
    /// Releases by an administrator of reservations `holder` held, at or after `since`, oldest first.
    fn admin_releases_of(&self, holder: &str, since: Timestamp) -> Result<Vec<Event>>;
    /// Insert or replace a token record.
    fn put_token(&mut self, t: TokenRecord) -> Result<()>;
    /// Every token record.
    fn tokens(&self) -> Result<Vec<TokenRecord>>;
    /// Remove a token by id; whether there was one.
    fn remove_token(&mut self, id: &str) -> Result<bool>;
    /// The row of a resource and an adapter.
    fn sync_row(&self, resource: &str, adapter: &str) -> Result<Option<SyncRow>>;
    /// The rows (of one resource, or all), by resource and adapter.
    fn sync_rows(&self, resource: Option<&str>) -> Result<Vec<SyncRow>>;
    /// Insert or replace the row of `r.resource` and `r.adapter`.
    fn put_sync_row(&mut self, r: SyncRow) -> Result<()>;
    /// Remove a row.
    fn remove_sync_row(&mut self, resource: &str, adapter: &str) -> Result<()>;
}

/// Runs transactions: all writes of the closure happen, or none.
pub trait Store: Send + Sync {
    /// Run `f` as one transaction. If `f` returns `Err`, nothing it wrote is kept. Transactions do not interleave:
    /// check and write of two callers never overlap.
    ///
    /// # Errors
    /// What `f` returns, or [`Error::Storage`].
    fn transaction<R>(&self, f: impl FnOnce(&mut dyn Tx) -> Result<R>) -> Result<R>;
}

#[derive(Debug, Clone, Default)]
struct State {
    resources: BTreeMap<String, Resource>,
    reservations: BTreeMap<Uuid, Reservation>,
    persons: BTreeMap<String, Person>,
    events: Vec<Event>,
    tokens: BTreeMap<String, TokenRecord>,
    /// By (resource, adapter).
    rows: BTreeMap<(String, String), SyncRow>,
}

/// A store in memory. A transaction works on a copy and replaces the state only if it succeeds.
#[derive(Debug, Default)]
pub struct MemStore {
    state: Mutex<State>,
}

impl MemStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

struct MemTx<'a>(&'a mut State);

impl Store for MemStore {
    fn transaction<R>(&self, f: impl FnOnce(&mut dyn Tx) -> Result<R>) -> Result<R> {
        let mut guard = self.state.lock().map_err(|_| Error::Storage("store lock poisoned".into()))?;
        let mut copy = guard.clone();
        let out = f(&mut MemTx(&mut copy))?;
        *guard = copy;
        Ok(out)
    }
}

impl Tx for MemTx<'_> {
    fn resource(&self, id: &str) -> Result<Option<Resource>> {
        Ok(self.0.resources.get(id).cloned())
    }
    fn put_resource(&mut self, r: Resource) -> Result<()> {
        self.0.resources.insert(r.def.id.clone(), r);
        Ok(())
    }
    fn resources(&self) -> Result<Vec<Resource>> {
        Ok(self.0.resources.values().cloned().collect())
    }
    fn reservations_of(&self, resource: &str) -> Result<Vec<Reservation>> {
        Ok(self.0.reservations.values().filter(|r| r.resource == resource).cloned().collect())
    }
    fn reservation(&self, id: Uuid) -> Result<Option<Reservation>> {
        Ok(self.0.reservations.get(&id).cloned())
    }
    fn reservations_due(&self, now: Timestamp, resource: Option<&str>) -> Result<Vec<Reservation>> {
        Ok(self
            .0
            .reservations
            .values()
            .filter(|r| r.until.is_some_and(|u| u <= now) && resource.is_none_or(|x| x == r.resource))
            .cloned()
            .collect())
    }
    fn put_reservation(&mut self, r: Reservation) -> Result<()> {
        let clash =
            self.0.reservations.values().any(|o| o.id != r.id && o.resource == r.resource && o.holder == r.holder);
        if clash {
            return Err(Refusal::new(Code::Held, "holder", "already holds a place of this resource").into());
        }
        self.0.reservations.insert(r.id, r);
        Ok(())
    }
    fn close_reservation(&mut self, id: Uuid, _at: Timestamp) -> Result<()> {
        self.0.reservations.remove(&id);
        Ok(())
    }
    fn person(&self, login: &str) -> Result<Option<Person>> {
        Ok(self.0.persons.get(login).cloned())
    }
    fn put_person(&mut self, p: Person) -> Result<()> {
        self.0.persons.insert(p.login.clone(), p);
        Ok(())
    }
    fn person_logins(&self) -> Result<Vec<String>> {
        Ok(self.0.persons.keys().cloned().collect())
    }
    fn append_event(&mut self, mut e: Event) -> Result<()> {
        e.seq = self.0.events.len() as u64 + 1;
        self.0.events.push(e);
        Ok(())
    }
    fn events_of(&self, resource: &str) -> Result<Vec<Event>> {
        Ok(self.0.events.iter().filter(|e| e.resource == resource).cloned().collect())
    }
    fn last_event_seq(&self) -> Result<u64> {
        Ok(self.0.events.len() as u64)
    }
    fn events_after(&self, seq: u64, limit: usize) -> Result<Vec<Event>> {
        Ok(self.0.events.iter().filter(|e| e.seq > seq).take(limit).cloned().collect())
    }
    fn admin_releases_of(&self, holder: &str, since: Timestamp) -> Result<Vec<Event>> {
        Ok(self
            .0
            .events
            .iter()
            .filter(|e| {
                e.kind == EventKind::Released
                    && e.reason == Some(ReleaseReason::Admin)
                    && e.detail.as_deref() == Some(holder)
                    && e.at >= since
            })
            .cloned()
            .collect())
    }
    fn put_token(&mut self, t: TokenRecord) -> Result<()> {
        self.0.tokens.insert(t.id.clone(), t);
        Ok(())
    }
    fn tokens(&self) -> Result<Vec<TokenRecord>> {
        Ok(self.0.tokens.values().cloned().collect())
    }
    fn remove_token(&mut self, id: &str) -> Result<bool> {
        Ok(self.0.tokens.remove(id).is_some())
    }
    fn sync_row(&self, resource: &str, adapter: &str) -> Result<Option<SyncRow>> {
        Ok(self.0.rows.get(&(resource.to_owned(), adapter.to_owned())).cloned())
    }
    fn sync_rows(&self, resource: Option<&str>) -> Result<Vec<SyncRow>> {
        Ok(self.0.rows.values().filter(|x| resource.is_none_or(|r| r == x.resource)).cloned().collect())
    }
    fn put_sync_row(&mut self, r: SyncRow) -> Result<()> {
        self.0.rows.insert((r.resource.clone(), r.adapter.clone()), r);
        Ok(())
    }
    fn remove_sync_row(&mut self, resource: &str, adapter: &str) -> Result<()> {
        self.0.rows.remove(&(resource.to_owned(), adapter.to_owned()));
        Ok(())
    }
}
