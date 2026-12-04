//! The core decides, once (SPEC 1, 3.3): one function per operation, one transaction each, written against
//! [`Tx`] so that every store gets the same rules. The clock is a parameter (`now`), never read here.

use std::collections::BTreeSet;
use std::sync::Arc;

use jiff::{SignedDuration, Timestamp};
use p_lace_adapter::EventName;
use uuid::Uuid;

use crate::acts::wire_open;
use crate::adapters::Adapters;
use crate::error::{Code, Refusal, Result};
use crate::model::{
    Actor, Credential, Event, EventKind, Person, ReleaseReason, Reservation, Resource, ResourceDef, SOURCE_UI, Surface,
};
use crate::store::{Store, Tx};
use crate::validate;

/// The server settings the rules depend on (SPEC 12: `admin_groups`, `max_until`; the names of the adapters).
#[derive(Debug, Clone)]
pub struct Policy {
    /// The server's administrator groups.
    pub admin_groups: Vec<String>,
    /// How far ahead an `until` may be (default 90 days).
    pub max_until: SignedDuration,
    /// Names of configured adapters; `notice` is always known. [`Core::with_adapters`] replaces them by ones that run.
    pub adapters: BTreeSet<String>,
    /// How old asserted groups may be where the cache stands in for a request's groups (`token_groups_max_age`,
    /// default 7 days): person tokens and the target of a hand-over.
    pub groups_max_age: SignedDuration,
    /// Server-wide link templates per kind (`[links.<kind>]`).
    pub kind_links: crate::links::KindLinks,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            admin_groups: Vec::new(),
            max_until: SignedDuration::from_hours(90 * 24),
            adapters: BTreeSet::new(),
            groups_max_age: SignedDuration::from_hours(7 * 24),
            kind_links: crate::links::KindLinks::new(),
        }
    }
}

/// The core: a store and a policy, and the status answers that reads show beside it (never read by an operation).
#[derive(Debug)]
pub struct Core<S> {
    pub(crate) store: S,
    pub(crate) policy: Policy,
    pub(crate) status: std::sync::Arc<crate::status::StatusBoard>,
    adapters: Arc<Adapters>,
}

/// An event under construction.
pub(crate) struct Ev<'a> {
    kind: EventKind,
    resource: &'a str,
    reservation: Option<Uuid>,
    reason: Option<ReleaseReason>,
    detail: Option<String>,
}

impl<'a> Ev<'a> {
    pub(crate) fn new(kind: EventKind, resource: &'a str) -> Self {
        Self { kind, resource, reservation: None, reason: None, detail: None }
    }
    pub(crate) fn rsv(mut self, id: Uuid) -> Self {
        self.reservation = Some(id);
        self
    }
    fn reason(mut self, r: ReleaseReason) -> Self {
        self.reason = Some(r);
        self
    }
    pub(crate) fn detail(mut self, d: String) -> Self {
        self.detail = Some(d);
        self
    }
    /// Write it as the server's own act.
    pub(crate) fn by_server(self, tx: &mut dyn Tx, at: Timestamp) -> Result<()> {
        self.write(tx, "server", Surface::Server, None, at)
    }
    fn write(self, tx: &mut dyn Tx, by: &str, surface: Surface, call_id: Option<&String>, at: Timestamp) -> Result<()> {
        tx.append_event(Event {
            seq: 0,
            at,
            kind: self.kind,
            resource: self.resource.to_owned(),
            reservation: self.reservation,
            by: by.to_owned(),
            surface,
            call_id: call_id.cloned(),
            reason: self.reason,
            detail: self.detail,
        })
    }
}

pub(crate) fn log(tx: &mut dyn Tx, actor: &Actor, now: Timestamp, ev: Ev<'_>) -> Result<()> {
    ev.write(tx, &actor.login, actor.surface, actor.call_id.as_ref(), now)
}

pub(crate) fn resource_of(tx: &dyn Tx, id: &str) -> Result<Resource> {
    tx.resource(id)?.ok_or_else(|| Refusal::new(Code::UnknownResource, "resource", "does not exist").into())
}

fn reservation_of(tx: &dyn Tx, id: Uuid) -> Result<Reservation> {
    tx.reservation(id)?.ok_or_else(|| Refusal::new(Code::UnknownReservation, "reservation", "does not exist").into())
}

fn new_id(now: Timestamp) -> Uuid {
    let ts = uuid::Timestamp::from_unix(
        uuid::NoContext,
        now.as_second().max(0).unsigned_abs(),
        now.subsec_nanosecond().unsigned_abs(),
    );
    Uuid::new_v7(ts)
}

/// A request to reserve, or to adopt a holder.
struct Claim<'a> {
    resource: &'a str,
    holder: &'a str,
    purpose: &'a str,
    until: Option<Timestamp>,
}

impl<S: Store> Core<S> {
    /// A core over `store`.
    pub fn new(store: S, policy: Policy) -> Self {
        let adapters = Arc::new(Adapters::named(&policy.adapters));
        Self { store, policy, status: Arc::new(crate::status::StatusBoard::off()), adapters }
    }

    /// This core with the adapters that can be run (those of `policy` are names only).
    #[must_use]
    pub fn with_adapters(mut self, adapters: Arc<Adapters>) -> Self {
        self.adapters = adapters;
        self
    }

    /// The adapters.
    pub fn adapters(&self) -> &Arc<Adapters> {
        &self.adapters
    }

    /// This core, its reads showing the answers of `board`.
    #[must_use]
    pub fn with_status(mut self, board: std::sync::Arc<crate::status::StatusBoard>) -> Self {
        self.status = board;
        self
    }

    /// The board the reads show.
    pub fn status_board(&self) -> &std::sync::Arc<crate::status::StatusBoard> {
        &self.status
    }

    /// The store (for the other layers of the server).
    pub fn store(&self) -> &S {
        &self.store
    }

    // --- who may ---------------------------------------------------------------------------------------------

    /// Whether `a` is an administrator of the server (root, or in the server's `admin_groups`, with a credential that
    /// can administer).
    #[must_use]
    pub fn is_server_admin_actor(&self, a: &Actor) -> bool {
        self.is_server_admin(a)
    }

    fn is_server_admin(&self, a: &Actor) -> bool {
        a.can_administer() && (a.is_root || a.in_any(&self.policy.admin_groups))
    }

    pub(crate) fn is_admin(&self, a: &Actor, r: &Resource) -> bool {
        self.is_server_admin(a) || (a.can_administer() && a.in_any(&r.def.admin_groups))
    }

    pub(crate) fn may_reserve(&self, a: &Actor, r: &Resource) -> bool {
        a.in_any(&r.def.reserve_groups) || self.is_admin(a, r)
    }

    /// A host token reaches its own resource only, and only reserve and release (`limited_ok`). (A person token is
    /// bounded by `can_administer`, not here.)
    pub(crate) fn scope(a: &Actor, resource: &str, limited_ok: bool) -> Result<()> {
        match &a.credential {
            Credential::Host { resource: only } if !limited_ok || only != resource => {
                Err(Refusal::not_allowed("this credential does not reach this resource or operation").into())
            }
            _ => Ok(()),
        }
    }

    fn check_until(&self, until: Option<Timestamp>, now: Timestamp) -> Result<()> {
        let Some(u) = until else { return Ok(()) };
        if u <= now {
            return Err(Refusal::invalid("until", "is not in the future").into());
        }
        match now.checked_add(self.policy.max_until) {
            Ok(limit) if u > limit => Err(Refusal::invalid("until", "is further ahead than max_until").into()),
            Ok(_) => Ok(()),
            Err(_) => Err(Refusal::invalid("until", "is out of range").into()),
        }
    }

    // --- persons ---------------------------------------------------------------------------------------------

    /// Record that a person was seen (SPEC 5.4). Only the proxy and the local socket (`Web`, `Cli`) assert groups
    /// trustworthily enough to be cached: from those the groups, name, mail and `groups_at` are replaced; from any
    /// other surface a new person is recorded with no groups, and a known one only gets `last_seen`. Called by the
    /// entrances, not by the operations: a refused operation must still leave the person known.
    ///
    /// # Errors
    /// `invalid` for a login, name, mail or group that fails the rule for strings from outside.
    pub fn see(
        &self,
        login: &str,
        name: &str,
        mail: &str,
        groups: &[String],
        surface: Surface,
        now: Timestamp,
    ) -> Result<()> {
        validate::login(login, "login")?;
        validate::plain(name, "name", validate::MAX_NAME)?;
        validate::plain(mail, "mail", validate::MAX_LABEL_VALUE)?;
        groups.iter().try_for_each(|g| validate::account(g, "groups"))?;
        let asserts = matches!(surface, Surface::Web | Surface::Cli);
        self.store.transaction(|tx| {
            let person = match tx.person(login)? {
                Some(mut p) if asserts => {
                    name.clone_into(&mut p.name);
                    mail.clone_into(&mut p.mail);
                    p.groups = groups.to_vec();
                    p.groups_at = Some(now);
                    p.last_seen = now;
                    p
                }
                Some(mut p) => {
                    p.last_seen = now;
                    p
                }
                None if asserts => Person {
                    login: login.to_owned(),
                    name: name.to_owned(),
                    mail: mail.to_owned(),
                    groups: groups.to_vec(),
                    groups_at: Some(now),
                    last_seen: now,
                },
                None => Person {
                    login: login.to_owned(),
                    name: String::new(),
                    mail: String::new(),
                    groups: Vec::new(),
                    groups_at: None,
                    last_seen: now,
                },
            };
            tx.put_person(person)
        })
    }

    // --- expiry ----------------------------------------------------------------------------------------------

    /// Release every reservation whose end has come, with reason `ended` (SPEC 3.2). Returns how many. Every
    /// operation calls this first, so none sees a reservation that is held but over; the 30-second sweep of the
    /// server calls it too.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn expire(&self, now: Timestamp) -> Result<usize> {
        self.store.transaction(|tx| {
            let due = tx.reservations_due(now, None)?;
            for r in &due {
                let before = wire_open(tx, &r.resource)?;
                tx.close_reservation(r.id, now)?;
                Ev::new(EventKind::Released, &r.resource)
                    .rsv(r.id)
                    .reason(ReleaseReason::Ended)
                    .detail(r.holder.clone())
                    .by_server(tx, now)?;
                if let Some(res) = tx.resource(&r.resource)? {
                    self.changed(tx, &res, Some(EventName::Released), &before, now)?;
                }
            }
            Ok(due.len())
        })
    }

    // --- reservations ----------------------------------------------------------------------------------------

    /// Reserve a place for the caller.
    ///
    /// # Errors
    /// `unknown-resource`; `not-allowed` (not in `reserve_groups` and not an administrator); `retired`; `held` (the
    /// caller holds one already, or an exclusive resource is taken); `full`; `invalid` (`purpose`, `until`).
    pub fn reserve(
        &self,
        actor: &Actor,
        resource: &str,
        purpose: &str,
        until: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<Reservation> {
        self.expire(now)?;
        let claim = Claim { resource, holder: &actor.login, purpose, until };
        self.store.transaction(|tx| {
            let res = resource_of(tx, resource)?;
            Self::scope(actor, resource, true)?;
            if !self.may_reserve(actor, &res) {
                return Err(Refusal::not_allowed("not in a group that may reserve this resource").into());
            }
            let before = wire_open(tx, resource)?;
            let r = self.place(tx, &res, &claim, now)?;
            log(tx, actor, now, Ev::new(EventKind::Reserved, resource).rsv(r.id))?;
            self.changed(tx, &res, Some(EventName::Reserved), &before, now)?;
            Ok(r)
        })
    }

    /// An administrator makes a reservation for a holder an adapter reported (drift, SPEC 10.3): the rules of
    /// `reserve` except `reserve_groups`. The holder need not have been seen; the administrator vouches for the
    /// login and the person is recorded (an assumption; the SPEC does not say).
    ///
    /// # Errors
    /// As `reserve`, with `not-allowed` for a caller who is not an administrator of the resource.
    pub fn adopt(
        &self,
        actor: &Actor,
        resource: &str,
        holder: &str,
        purpose: &str,
        until: Option<Timestamp>,
        now: Timestamp,
    ) -> Result<Reservation> {
        self.expire(now)?;
        let claim = Claim { resource, holder, purpose, until };
        self.store.transaction(|tx| {
            let res = resource_of(tx, resource)?;
            Self::scope(actor, resource, false)?;
            if !self.is_admin(actor, &res) {
                return Err(Refusal::not_allowed("only an administrator adopts").into());
            }
            validate::login(holder, "holder")?;
            let before = wire_open(tx, resource)?;
            let r = self.place(tx, &res, &claim, now)?;
            if tx.person(holder)?.is_none() {
                tx.put_person(Person {
                    login: holder.to_owned(),
                    name: String::new(),
                    mail: String::new(),
                    groups: Vec::new(),
                    groups_at: None,
                    last_seen: now,
                })?;
            }
            log(tx, actor, now, Ev::new(EventKind::Adopted, resource).rsv(r.id).detail(holder.to_owned()))?;
            self.changed(tx, &res, Some(EventName::Reserved), &before, now)?;
            Ok(r)
        })
    }

    /// The shared part of `reserve` and `adopt`: input, retired, one place per person, capacity, write.
    fn place(&self, tx: &mut dyn Tx, res: &Resource, c: &Claim<'_>, now: Timestamp) -> Result<Reservation> {
        validate::plain(c.purpose, "purpose", validate::MAX_PURPOSE)?;
        self.check_until(c.until, now)?;
        if res.retired.is_some() {
            return Err(Refusal::new(Code::Retired, "resource", "is retired").into());
        }
        let open = tx.reservations_of(c.resource)?;
        if open.iter().any(|r| r.holder == c.holder) {
            return Err(Refusal::new(Code::Held, "holder", "already holds a place of this resource").into());
        }
        if open.len() >= res.def.capacity as usize {
            let code = if res.def.capacity == 1 { Code::Held } else { Code::Full };
            return Err(Refusal::new(code, "resource", "has no place left").into());
        }
        let r = Reservation {
            id: new_id(now),
            resource: c.resource.to_owned(),
            holder: c.holder.to_owned(),
            purpose: c.purpose.to_owned(),
            since: now,
            until: c.until,
            shared_with: Vec::new(),
            logins: Vec::new(),
        };
        tx.put_reservation(r.clone())?;
        Ok(r)
    }

    /// Load a reservation and its resource and require holder or administrator.
    fn as_holder_or_admin(&self, tx: &dyn Tx, actor: &Actor, id: Uuid) -> Result<(Reservation, Resource)> {
        let rsv = reservation_of(tx, id)?;
        Self::scope(actor, &rsv.resource, false)?;
        let res = resource_of(tx, &rsv.resource)?;
        if actor.login != rsv.holder && !self.is_admin(actor, &res) {
            return Err(Refusal::not_allowed("only the holder or an administrator may do this").into());
        }
        Ok((rsv, res))
    }

    /// Set, move or remove (`None`) the end of a reservation.
    ///
    /// # Errors
    /// `unknown-reservation` (also when it just ended), `not-allowed`, `invalid` (`until`).
    pub fn extend(&self, actor: &Actor, id: Uuid, until: Option<Timestamp>, now: Timestamp) -> Result<Reservation> {
        self.expire(now)?;
        self.store.transaction(|tx| {
            let (mut rsv, res) = self.as_holder_or_admin(tx, actor, id)?;
            self.check_until(until, now)?;
            let before = wire_open(tx, &rsv.resource)?;
            rsv.until = until;
            tx.put_reservation(rsv.clone())?;
            self.changed(tx, &res, None, &before, now)?;
            log(tx, actor, now, Ev::new(EventKind::Extended, &rsv.resource).rsv(id))?;
            Ok(rsv)
        })
    }

    /// Add sharees. Idempotent: a login already shared with is kept once; no event if nothing changed.
    ///
    /// # Errors
    /// `not-allowed`; `unknown-person` for a login never seen; `invalid` for the holder themself, a bad login or
    /// more than [`validate::MAX_SHAREES`].
    pub fn share(&self, actor: &Actor, id: Uuid, logins: &[String], now: Timestamp) -> Result<Reservation> {
        self.expire(now)?;
        self.store.transaction(|tx| {
            let (mut rsv, res) = self.as_holder_or_admin(tx, actor, id)?;
            let mut changed = Vec::new();
            for l in logins {
                validate::login(l, "logins")?;
                if *l == rsv.holder {
                    return Err(Refusal::invalid("logins", "names the holder").into());
                }
                if tx.person(l)?.is_none() {
                    return Err(Refusal::new(Code::UnknownPerson, "logins", "names a person never seen").into());
                }
                if !rsv.shared_with.contains(l) {
                    rsv.shared_with.push(l.clone());
                    changed.push(l.as_str());
                }
            }
            if rsv.shared_with.len() > validate::MAX_SHAREES {
                return Err(Refusal::invalid("logins", "too many sharees").into());
            }
            if !changed.is_empty() {
                let before = wire_open(tx, &rsv.resource)?;
                tx.put_reservation(rsv.clone())?;
                self.changed(tx, &res, None, &before, now)?;
                let detail = changed.join(" ");
                log(tx, actor, now, Ev::new(EventKind::Shared, &rsv.resource).rsv(id).detail(detail))?;
            }
            Ok(rsv)
        })
    }

    /// Remove sharees. Idempotent: a login not shared with is ignored; no event if nothing changed. A sharee is
    /// removed by name even if its login, stored before the login rule, does not fit it.
    ///
    /// # Errors
    /// `unknown-reservation`, `not-allowed`, `invalid` (a bad login that is not a sharee).
    pub fn unshare(&self, actor: &Actor, id: Uuid, logins: &[String], now: Timestamp) -> Result<Reservation> {
        self.expire(now)?;
        self.store.transaction(|tx| {
            let (mut rsv, res) = self.as_holder_or_admin(tx, actor, id)?;
            logins.iter().filter(|l| !rsv.shared_with.contains(l)).try_for_each(|l| validate::login(l, "logins"))?;
            let had = rsv.shared_with.len();
            let removed: Vec<&str> =
                logins.iter().filter(|l| rsv.shared_with.contains(l)).map(String::as_str).collect();
            let detail = removed.join(" ");
            rsv.shared_with.retain(|s| !logins.contains(s));
            if rsv.shared_with.len() != had {
                let before = wire_open(tx, &rsv.resource)?;
                tx.put_reservation(rsv.clone())?;
                self.changed(tx, &res, None, &before, now)?;
                log(tx, actor, now, Ev::new(EventKind::Unshared, &rsv.resource).rsv(id).detail(detail))?;
            }
            Ok(rsv)
        })
    }

    /// Make `to` the holder of the same reservation. The new holder must have been seen, be in `reserve_groups` by
    /// the groups asserted for them at most `groups_max_age` ago (owner decision), and hold none of the resource. The old holder holds
    /// nothing afterwards. The sharees are cleared; the further accounts stay.
    ///
    /// # Errors
    /// `unknown-reservation`, `not-allowed` (caller, or `to` not in `reserve_groups`), `unknown-person`, `held`,
    /// `invalid` (`to` is the holder or not a login).
    pub fn hand_over(&self, actor: &Actor, id: Uuid, to: &str, now: Timestamp) -> Result<Reservation> {
        self.expire(now)?;
        self.store.transaction(|tx| {
            let (mut rsv, res) = self.as_holder_or_admin(tx, actor, id)?;
            validate::login(to, "to")?;
            if to == rsv.holder {
                return Err(Refusal::invalid("to", "is the holder already").into());
            }
            let person = tx.person(to)?.ok_or(Refusal::new(Code::UnknownPerson, "to", "is a person never seen"))?;
            let Some(groups) = person.fresh_groups(now, self.policy.groups_max_age) else {
                return Err(Refusal::new(
                    Code::NotAllowed,
                    "to",
                    "groups are not known or too old: the person must visit once",
                )
                .into());
            };
            if !groups.iter().any(|g| res.def.reserve_groups.contains(g)) {
                return Err(
                    Refusal::new(Code::NotAllowed, "to", "is not in a group that may reserve this resource").into()
                );
            }
            if tx.reservations_of(&rsv.resource)?.iter().any(|o| o.holder == to) {
                return Err(Refusal::new(Code::Held, "to", "already holds a place of this resource").into());
            }
            let before = wire_open(tx, &rsv.resource)?;
            let old = std::mem::replace(&mut rsv.holder, to.to_owned());
            rsv.shared_with.clear();
            tx.put_reservation(rsv.clone())?;
            log(tx, actor, now, Ev::new(EventKind::HandedOver, &rsv.resource).rsv(id).detail(format!("{old} {to}")))?;
            self.changed(tx, &res, Some(EventName::HandedOver), &before, now)?;
            Ok(rsv)
        })
    }

    /// End a reservation: by its holder (reason `holder`), or by an administrator (reason `admin`, recorded with who).
    ///
    /// # Errors
    /// `unknown-reservation`, `not-allowed`.
    pub fn release(&self, actor: &Actor, id: Uuid, now: Timestamp) -> Result<ReleaseReason> {
        self.expire(now)?;
        self.store.transaction(|tx| {
            let rsv = reservation_of(tx, id)?;
            Self::scope(actor, &rsv.resource, true)?;
            let res = resource_of(tx, &rsv.resource)?;
            let reason = if actor.login == rsv.holder {
                ReleaseReason::Holder
            } else if self.is_admin(actor, &res) {
                ReleaseReason::Admin
            } else {
                return Err(Refusal::not_allowed("only the holder or an administrator may release").into());
            };
            let before = wire_open(tx, &rsv.resource)?;
            tx.close_reservation(id, now)?;
            log(
                tx,
                actor,
                now,
                Ev::new(EventKind::Released, &rsv.resource).rsv(id).reason(reason).detail(rsv.holder.clone()),
            )?;
            self.changed(tx, &res, Some(EventName::Released), &before, now)?;
            Ok(reason)
        })
    }

    /// Edit the free note of a resource: anyone who may reserve it, and administrators.
    ///
    /// # Errors
    /// `unknown-resource`, `not-allowed`, `invalid` (`note`).
    pub fn edit_note(&self, actor: &Actor, resource: &str, note: &str, now: Timestamp) -> Result<()> {
        validate::plain(note, "note", validate::MAX_NOTE)?;
        self.store.transaction(|tx| {
            let mut res = resource_of(tx, resource)?;
            Self::scope(actor, resource, false)?;
            if !self.may_reserve(actor, &res) {
                return Err(Refusal::not_allowed("not in a group that may reserve this resource").into());
            }
            note.clone_into(&mut res.note);
            tx.put_resource(res)?;
            log(tx, actor, now, Ev::new(EventKind::NoteEdited, resource))
        })
    }

    // --- resources of source ui --------------------------------------------------------------------------------

    pub(crate) fn require_server_admin(&self, actor: &Actor) -> Result<()> {
        if self.is_server_admin(actor) {
            Ok(())
        } else {
            Err(Refusal::not_allowed("only the server's administrators manage resources").into())
        }
    }

    /// Create a resource with source `ui`.
    ///
    /// # Errors
    /// `not-allowed` (not a server administrator), `invalid` (the definition, or the id exists).
    pub fn create_resource(&self, actor: &Actor, def: ResourceDef, now: Timestamp) -> Result<Resource> {
        self.require_server_admin(actor)?;
        validate::resource_def(&def, &|n| self.adapters.configured(n))?;
        self.store.transaction(|tx| {
            if tx.resource(&def.id)?.is_some() {
                return Err(Refusal::invalid("id", "already exists").into());
            }
            self.check_settings(tx, &def)?;
            let res = Resource { def, note: String::new(), source: SOURCE_UI.to_owned(), retired: None };
            tx.put_resource(res.clone())?;
            log(tx, actor, now, Ev::new(EventKind::ResourceCreated, &res.def.id))?;
            Ok(res)
        })
    }

    /// Replace the definition of a `ui` resource. Open reservations stay, even above a lowered capacity.
    ///
    /// # Errors
    /// `not-allowed` (not a server administrator, or the resource is imported), `unknown-resource`, `invalid`.
    pub fn edit_resource(&self, actor: &Actor, def: ResourceDef, now: Timestamp) -> Result<Resource> {
        self.require_server_admin(actor)?;
        validate::resource_def(&def, &|n| self.adapters.configured(n))?;
        self.store.transaction(|tx| {
            let mut res = Self::ui_resource(tx, &def.id)?;
            self.check_settings(tx, &def)?;
            res.def = def;
            tx.put_resource(res.clone())?;
            crate::acts::drop_lost_rows(tx, &res.def)?;
            log(tx, actor, now, Ev::new(EventKind::ResourceEdited, &res.def.id))?;
            Ok(res)
        })
    }

    /// Retire (`true`) or un-retire (`false`) a `ui` resource. A retired resource keeps its open reservations and
    /// takes no new one. Asking for the state it is in changes nothing: the retirement keeps its time, no event.
    ///
    /// # Errors
    /// As `edit_resource`.
    pub fn set_retired(&self, actor: &Actor, id: &str, retire: bool, now: Timestamp) -> Result<Resource> {
        self.require_server_admin(actor)?;
        self.store.transaction(|tx| {
            let mut res = Self::ui_resource(tx, id)?;
            if res.retired.is_some() == retire {
                return Ok(res);
            }
            res.retired = retire.then_some(now);
            tx.put_resource(res.clone())?;
            let kind = if retire { EventKind::ResourceRetired } else { EventKind::ResourceUnretired };
            log(tx, actor, now, Ev::new(kind, id))?;
            Ok(res)
        })
    }

    fn ui_resource(tx: &dyn Tx, id: &str) -> Result<Resource> {
        let res = resource_of(tx, id)?;
        if res.source == SOURCE_UI {
            Ok(res)
        } else {
            Err(Refusal::not_allowed("an imported resource is edited only by its import").into())
        }
    }

    // --- reading -----------------------------------------------------------------------------------------------

    /// The links of a resource, rendered (SPEC 3.4): its own and the server-wide ones of its kind; links that cannot be
    /// shown are listed as dropped.
    ///
    /// # Errors
    /// `unknown-resource`.
    pub fn links(&self, id: &str) -> Result<crate::links::LinkSet> {
        let res = self.resource(id)?;
        Ok(crate::links::render_links(&res.def, &self.policy.kind_links))
    }

    /// A resource.
    ///
    /// # Errors
    /// `unknown-resource`.
    pub fn resource(&self, id: &str) -> Result<Resource> {
        self.store.transaction(|tx| resource_of(tx, id))
    }

    /// The open reservations of a resource (those whose end has not come as of the last `expire`).
    ///
    /// # Errors
    /// `Storage` only.
    pub fn reservations(&self, resource: &str) -> Result<Vec<Reservation>> {
        self.store.transaction(|tx| tx.reservations_of(resource))
    }

    /// The history of a resource, oldest first.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn history(&self, resource: &str) -> Result<Vec<Event>> {
        self.store.transaction(|tx| tx.events_of(resource))
    }
}
