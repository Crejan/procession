//! What the surfaces read: resources with who holds them, as of a time. Reads only; they leave out a reservation whose
//! end has come even if the sweep has not released it yet.

use jiff::Timestamp;

use crate::error::{Code, Refusal, Result};
use crate::model::{Reservation, Resource};
use crate::ops::Core;
use crate::store::{Store, Tx};

/// One open reservation with its holder's display name (the login if none is known).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Held {
    /// The reservation.
    pub reservation: Reservation,
    /// The holder's name.
    pub name: String,
}

/// A resource and who holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResourceView {
    /// The resource.
    pub resource: Resource,
    /// Its open reservations, oldest first.
    pub held: Vec<Held>,
}

fn view_of(tx: &dyn Tx, resource: Resource, now: Timestamp) -> Result<ResourceView> {
    let mut open: Vec<Reservation> =
        tx.reservations_of(&resource.def.id)?.into_iter().filter(|r| r.until.is_none_or(|u| u > now)).collect();
    open.sort_by(|a, b| (a.since, &a.holder).cmp(&(b.since, &b.holder)));
    let held = open
        .into_iter()
        .map(|reservation| {
            let name = tx.person(&reservation.holder)?.map(|p| p.name).filter(|n| !n.is_empty());
            Ok(Held { name: name.unwrap_or_else(|| reservation.holder.clone()), reservation })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(ResourceView { resource, held })
}

impl<S: Store> Core<S> {
    /// Every resource (retired ones too) with who holds it, by id.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn overview(&self, now: Timestamp) -> Result<Vec<ResourceView>> {
        self.store.transaction(|tx| tx.resources()?.into_iter().map(|r| view_of(tx, r, now)).collect())
    }

    /// One resource with who holds it.
    ///
    /// # Errors
    /// `unknown-resource`.
    pub fn view(&self, id: &str, now: Timestamp) -> Result<ResourceView> {
        self.store.transaction(|tx| {
            let r = tx.resource(id)?.ok_or(Refusal::new(Code::UnknownResource, "resource", "does not exist"))?;
            view_of(tx, r, now)
        })
    }

    /// An open reservation by identifier (one whose end has come is not open).
    ///
    /// # Errors
    /// `unknown-reservation`.
    pub fn reservation_by_id(&self, id: uuid::Uuid, now: Timestamp) -> Result<Reservation> {
        self.store
            .transaction(|tx| tx.reservation(id))?
            .filter(|r| r.until.is_none_or(|u| u > now))
            .ok_or_else(|| Refusal::new(Code::UnknownReservation, "reservation", "does not exist").into())
    }

    /// The open reservation of `login` on `resource`.
    ///
    /// # Errors
    /// `invalid` for a login that is not one; `unknown-resource`; `unknown-reservation` if that person holds none.
    pub fn open_reservation(&self, resource: &str, login: &str, now: Timestamp) -> Result<Reservation> {
        crate::validate::login(login, "holder")?;
        let v = self.view(resource, now)?;
        v.held
            .into_iter()
            .map(|h| h.reservation)
            .find(|r| r.holder == login)
            .ok_or_else(|| Refusal::new(Code::UnknownReservation, "holder", "holds no place of this resource").into())
    }
}

impl<S: Store> Core<S> {
    /// The highest sequence number of any event.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn last_event_seq(&self) -> Result<u64> {
        self.store.transaction(|tx| tx.last_event_seq())
    }

    /// Events of every resource after `seq`, oldest first, at most `limit` (for the event stream).
    ///
    /// # Errors
    /// `Storage` only.
    pub fn events_after(&self, seq: u64, limit: usize) -> Result<Vec<crate::model::Event>> {
        self.store.transaction(|tx| tx.events_after(seq, limit))
    }

    /// Releases by an administrator of reservations `holder` held, in the [`RELEASE_NOTICE_DAYS`] before `now`,
    /// oldest first: what the holder is shown on their next visit (SPEC 3.3).
    ///
    /// # Errors
    /// `Storage` only.
    pub fn released_by_admin(&self, holder: &str, now: Timestamp) -> Result<Vec<crate::model::Event>> {
        let since =
            now.checked_sub(jiff::SignedDuration::from_hours(RELEASE_NOTICE_DAYS * 24)).unwrap_or(Timestamp::MIN);
        self.store.transaction(|tx| tx.admin_releases_of(holder, since))
    }
}

/// How long the holder is shown that an administrator ended their reservation.
// ASSUMED, for the owner to confirm: SPEC 3.3 says "on their next visit"; a visit is not recorded apart from the
// request that makes it, so the notice stands for this many days.
pub const RELEASE_NOTICE_DAYS: i64 = 7;

/// Logins stored before the login rule that do not fit it, one entry per row, by kind of row. Holders and sharees are
/// those of open reservations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnfitLogins {
    /// Person rows.
    pub persons: Vec<String>,
    /// Holders of open reservations.
    pub holders: Vec<String>,
    /// Sharees of open reservations.
    pub sharees: Vec<String>,
    /// Owners of person tokens.
    pub person_tokens: Vec<String>,
}

/// Most logins one line of [`UnfitLogins::lines`] names.
const UNFIT_NAMED: usize = 32;

impl UnfitLogins {
    /// One line per kind that has any: how many rows, and the logins (each once, cleaned for output).
    #[must_use]
    pub fn lines(&self) -> Vec<String> {
        let kinds = [
            ("persons", &self.persons),
            ("holders", &self.holders),
            ("sharees", &self.sharees),
            ("person tokens", &self.person_tokens),
        ];
        kinds
            .into_iter()
            .filter(|(_, rows)| !rows.is_empty())
            .map(|(kind, rows)| {
                let distinct: std::collections::BTreeSet<&str> = rows.iter().map(String::as_str).collect();
                let mut named: Vec<String> =
                    distinct.iter().take(UNFIT_NAMED).map(|l| p_ermit::text::escape_clipped(l, 64).text).collect();
                if distinct.len() > UNFIT_NAMED {
                    named.push(format!("and {} more", distinct.len() - UNFIT_NAMED));
                }
                format!(
                    "{kind}: {} row(s) with a login that does not fit the login rule: {}",
                    rows.len(),
                    named.join(" ")
                )
            })
            .collect()
    }
}

impl<S: Store> Core<S> {
    /// The stored logins that do not fit the login rule (`validate::login`). Reads only.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn unfit_logins(&self) -> Result<UnfitLogins> {
        let unfit = |l: &String| crate::validate::login(l, "login").is_err();
        self.store.transaction(|tx| {
            let mut out = UnfitLogins {
                persons: tx.person_logins()?.into_iter().filter(unfit).collect(),
                ..UnfitLogins::default()
            };
            for r in tx.resources()? {
                for rsv in tx.reservations_of(&r.def.id)? {
                    out.holders.extend(Some(rsv.holder).filter(unfit));
                    out.sharees.extend(rsv.shared_with.into_iter().filter(unfit));
                }
            }
            out.person_tokens = tx
                .tokens()?
                .into_iter()
                .filter_map(|t| match t.scope {
                    crate::token::Scope::Person { login } => Some(login),
                    _ => None,
                })
                .filter(unfit)
                .collect();
            Ok(out)
        })
    }
}
