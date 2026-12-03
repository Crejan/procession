//! What the register and the adapters do with each other (SPEC 7): an action, checked and then run; the outbox of
//! changes an adapter asked to learn of; the panel a surface shows for a capability; the check of a capability's
//! settings. An adapter reacts and acts; it decides nothing, and its failure never undoes a reservation.

use std::collections::BTreeMap;
use std::time::Duration;

use backon::{BackoffBuilder, ExponentialBuilder};
use jiff::Timestamp;
use p_lace_adapter as contract;
use p_lace_adapter::{Call, EventName, Requires, ResultKind, read_act};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::adapters::{Known, Outcome};
use crate::error::{Code, Error, Refusal, Result};
use crate::model::{Actor, Credential, Delivery, EventKind, Reservation, Resource, ResourceDef};
use crate::ops::{Core, Ev, log, resource_of};
use crate::store::{Store, Tx};
use crate::validate;
use crate::views::ResourceView;

/// The built-in capability, which is no adapter.
const BUILT_IN: &str = "notice";
/// Most accounts adapters may add to one reservation.
// ASSUMED (SPEC 3.2 names no limit).
const MAX_LOGINS: usize = 32;
/// The first delay before an event is tried again, and the longest.
// ASSUMED (SPEC 7.3 says backoff and no times).
const FIRST_DELAY: Duration = Duration::from_secs(5);
const LONGEST_DELAY: Duration = Duration::from_secs(300);

/// A field of a capability's status.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelField {
    /// Its name.
    pub name: String,
    /// Shown text.
    pub title: String,
    /// `text`, `bool`, `number`, `timestamp`, `url` or `enum`.
    #[serde(rename = "type")]
    pub kind: contract::FieldType,
    /// The value, `null` where unknown.
    pub value: Option<String>,
}

/// An action the viewer may run.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelAction {
    /// Its name.
    pub name: String,
    /// The button's text.
    pub title: String,
    /// The JSON Schema of its parameters.
    pub params: Value,
    /// For each parameter whose choices come from the register, the values it may take on this resource for this
    /// viewer; an empty list: it cannot be given.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub choices: BTreeMap<String, Vec<String>>,
    /// What it answers.
    pub result: ResultKind,
    /// Asked before it runs.
    pub confirm: Option<String>,
}

/// A change the adapter has not taken yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelDelivery {
    /// Its position in the outbox (for a retry).
    pub seq: u64,
    /// The event.
    pub event: EventName,
    /// Tries so far.
    pub tries: u32,
    /// No try is left, or the adapter refused: an administrator retries. Later events of the resource wait behind it.
    pub attention: bool,
    /// How the last try ended; empty before the first.
    pub error: String,
    /// The adapter's standard error of that try, for administrators only.
    pub log: Option<String>,
}

/// What a surface shows of one capability of a resource (SPEC 7.4).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AdapterPanel {
    /// The capability.
    pub capability: String,
    /// The adapter is not described: no status, no actions.
    pub broken: bool,
    /// Something is in use on the target; `null` where unknown.
    pub in_use: Option<bool>,
    /// The status fields the adapter declares.
    pub fields: Vec<PanelField>,
    /// Drift: whom the adapter reports who holds no reservation here.
    pub foreign_holder: Option<String>,
    /// The actions the viewer may run.
    pub actions: Vec<PanelAction>,
    /// Changes the adapter has not taken yet, oldest first.
    pub outbox: Vec<PanelDelivery>,
}

/// What an action answered. Its result may be a bearer secret: it is in no debug line.
#[derive(Clone, PartialEq, Eq)]
pub struct Acted {
    /// The result's kind.
    pub kind: ResultKind,
    /// The result; `None` for kind `none`.
    pub result: Option<String>,
}

impl std::fmt::Debug for Acted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Acted").field("kind", &self.kind).finish_non_exhaustive()
    }
}

/// What became of one delivery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Delivered {
    /// The adapter took it, or does not want it: it is gone from the outbox.
    Done,
    /// It stays, to be tried again later.
    Later,
    /// It needs attention.
    Attention,
    /// Nothing was tried: it is not (or no longer) the next one, or the adapter is not described.
    Skipped,
}

/// The payload of a row of the outbox: the change as it was.
#[derive(Serialize, Deserialize)]
struct Change {
    resource: contract::Resource,
    before: Option<contract::Reservation>,
    after: Option<contract::Reservation>,
}

fn wire_resource(r: &Resource, capability: &str) -> contract::Resource {
    contract::Resource {
        id: r.def.id.clone(),
        kind: r.def.kind.clone(),
        name: r.display_name().to_owned(),
        labels: r.def.labels.clone(),
        attributes: r.def.attributes.clone(),
        settings: r.def.capabilities.get(capability).cloned().unwrap_or_else(|| Value::Object(Map::new())),
    }
}

fn wire_reservation(tx: &dyn Tx, r: &Reservation) -> Result<contract::Reservation> {
    let holder = tx.person(&r.holder)?;
    let shared_with = r
        .shared_with
        .iter()
        .map(|l| Ok(contract::Sharee { login: l.clone(), mail: tx.person(l)?.map(|p| p.mail).unwrap_or_default() }))
        .collect::<Result<Vec<_>>>()?;
    Ok(contract::Reservation {
        id: r.id.to_string(),
        holder: r.holder.clone(),
        holder_name: holder.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
        holder_mail: holder.map(|p| p.mail).unwrap_or_default(),
        purpose: r.purpose.clone(),
        since: r.since,
        until: r.until,
        shared_with,
        logins: r.logins.clone(),
    })
}

fn open_of(tx: &dyn Tx, resource: &str, now: Timestamp) -> Result<Vec<Reservation>> {
    Ok(tx.reservations_of(resource)?.into_iter().filter(|r| r.until.is_none_or(|u| u > now)).collect())
}

fn no_such_action() -> Error {
    Refusal::new(Code::UnknownResource, "action", "the resource offers no such action").into()
}

fn failed(message: String) -> Error {
    Error::Adapter { refused: false, message }
}

/// The accounts of an `act` answer, on the reservation the action concerned when it was called (`was`).
fn record_accounts(
    tx: &mut dyn Tx,
    was: Option<&Reservation>,
    accounts: &[String],
    now: Timestamp,
) -> Result<std::result::Result<uuid::Uuid, &'static str>> {
    // ASSUMED (SPEC 7.2 names `reservation_logins` and not the reservation): `concerned` says which.
    let Some(was) = was else { return Ok(Err("no one reservation they belong to")) };
    let Some(mut r) = tx.reservation(was.id)?.filter(|r| r.holder == was.holder && r.until.is_none_or(|u| u > now))
    else {
        return Ok(Err("the reservation has ended"));
    };
    for a in accounts {
        if validate::login(a, "reservation_logins").is_err() {
            return Ok(Err("one is not a login"));
        }
        if !r.logins.contains(a) {
            r.logins.push(a.clone());
        }
    }
    if r.logins.len() > MAX_LOGINS {
        return Ok(Err("too many accounts"));
    }
    let id = r.id;
    tx.put_reservation(r)?;
    Ok(Ok(id))
}

fn delay(tries: u32) -> Duration {
    let backoff =
        ExponentialBuilder::default().with_min_delay(FIRST_DELAY).with_max_delay(LONGEST_DELAY).without_max_times();
    backoff.build().nth(tries.saturating_sub(1).min(64) as usize).unwrap_or(LONGEST_DELAY)
}

impl<S: Store> Core<S> {
    /// Whether `a` may run an action of `r` that requires `need`, `open` being the open reservations.
    fn may_run(&self, a: &Actor, r: &Resource, open: &[Reservation], need: Requires) -> bool {
        if matches!(a.credential, Credential::Host { .. }) {
            return false;
        }
        let holds = || open.iter().any(|x| x.holder == a.login);
        self.is_admin(a, r)
            || match need {
                Requires::Holder => holds(),
                Requires::HolderOrSharee => holds() || open.iter().any(|x| x.shared_with.contains(&a.login)),
                Requires::ReserveGroup => self.may_reserve(a, r),
                Requires::Admin => false,
            }
    }

    /// Run an adapter's action (SPEC 7.2, 7.4): check who may, what the parameters are and that they are among the
    /// register's choices, then call the adapter,
    /// then record that it ran (never its result) and the accounts it names. No transaction is open while it runs; an
    /// event of the same resource waits for it.
    ///
    /// # Errors
    /// `unknown-resource` (also for an action the resource does not offer, and for a broken adapter); `not-allowed`;
    /// `invalid` (`params`); `adapter-refused` with the adapter's reason; `adapter-failed`.
    pub fn act(
        &self,
        actor: &Actor,
        resource: &str,
        capability: &str,
        action: &str,
        params: &Value,
        now: Timestamp,
    ) -> Result<Acted> {
        let offered = || -> Result<_> {
            let res = self.resource(resource)?;
            Self::scope(actor, resource, false)?;
            if capability == BUILT_IN || !res.def.capabilities.contains_key(capability) {
                return Err(no_such_action());
            }
            let described = self.adapters().described(capability).ok_or_else(no_such_action)?;
            Ok(described)
        };
        let described = offered()?;
        let declared = described.describe.action(action).ok_or_else(no_such_action)?;
        let _turn = self.adapters().turn(capability, resource);
        let unfit = |why: &'static str| {
            move |w: contract::Wrong| Error::RefusedAt { at: w.member, refusal: Refusal::invalid("params", why) }
        };
        let (wired, concerned, wired_open, caller) = self.store.transaction(|tx| {
            let res = resource_of(tx, resource)?;
            if !res.def.capabilities.contains_key(capability) {
                return Err(no_such_action());
            }
            let open = open_of(tx, resource, now)?;
            if !self.may_run(actor, &res, &open, declared.requires) {
                return Err(Refusal::not_allowed("this action is not for you").into());
            }
            let wired = wire_resource(&res, capability);
            let wired_open = open.iter().map(|r| wire_reservation(tx, r)).collect::<Result<Vec<_>>>()?;
            described.schemas.check_params(action, params).map_err(unfit("do not fit the action's schema"))?;
            declared
                .check_choices(&wired, &wired_open, &actor.login, params)
                .map_err(unfit("are not among the choices the register gives"))?;
            let concerned = contract::concerned(&wired_open, &actor.login)
                .and_then(|c| open.iter().find(|r| r.id.to_string() == c.id))
                .cloned();
            let person = tx.person(&actor.login)?;
            let caller = contract::Caller {
                login: actor.login.clone(),
                name: person.as_ref().map(|p| p.name.clone()).unwrap_or_default(),
                mail: person.map(|p| p.mail).unwrap_or_default(),
                groups: actor.groups.clone(),
            };
            Ok((wired, concerned, wired_open, caller))
        })?;
        let secret = declared.result == ResultKind::SecretUrl;
        let ran = self.adapters().call(
            capability,
            |config| Call::Act {
                config,
                resource: wired,
                reservations: wired_open,
                action: action.to_owned(),
                params: params.clone(),
                caller,
            },
            !secret,
        );
        let answer = match ran.outcome {
            Outcome::Done(stdout) => {
                read_act(&stdout, declared).map_err(|w| failed(format!("the adapter's answer: {w}")))
            }
            Outcome::Refused(message) => Err(Error::Adapter { refused: true, message }),
            Outcome::Unreachable(m) => Err(failed(format!("the adapter cannot reach its target now, try again: {m}"))),
            Outcome::Failed(why) => Err(failed(format!("the adapter failed: {why}"))),
        };
        let word = match &answer {
            Ok(_) => "done",
            Err(e) if e.code() == Some(Code::AdapterRefused) => "refused",
            Err(_) => "failed",
        };
        let unrecorded = self.store.transaction(|tx| {
            let mut event = Ev::new(EventKind::Acted, resource).detail(format!("{capability} {action}: {word}"));
            let mut unrecorded = None;
            if let Ok(a) = &answer
                && !a.reservation_logins.is_empty()
            {
                match record_accounts(tx, concerned.as_ref(), &a.reservation_logins, now)? {
                    Ok(id) => event = event.rsv(id),
                    Err(why) => unrecorded = Some(why),
                }
            }
            log(tx, actor, now, event)?;
            Ok(unrecorded)
        });
        self.adapters().forget_status(resource);
        let (answer, unrecorded) = (answer?, unrecorded?);
        if let Some(why) = unrecorded {
            return Err(failed(format!("the action ran, but the accounts it named are not recorded: {why}")));
        }
        Ok(Acted { kind: declared.result, result: answer.result })
    }

    /// In the transaction of a change: one row of the outbox for every adapter of the resource that wants the event
    /// (or is not described, so that nothing is lost while it is broken).
    pub(crate) fn announce(
        &self,
        tx: &mut dyn Tx,
        res: &Resource,
        event: EventName,
        before: Option<&Reservation>,
        after: Option<&Reservation>,
        now: Timestamp,
    ) -> Result<()> {
        for capability in res.def.capabilities.keys() {
            if capability == BUILT_IN
                || !self.adapters().configured(capability)
                || self.adapters().wants(capability, event) == Some(false)
            {
                continue;
            }
            let change = Change {
                resource: wire_resource(res, capability),
                before: before.map(|r| wire_reservation(tx, r)).transpose()?,
                after: after.map(|r| wire_reservation(tx, r)).transpose()?,
            };
            let payload =
                serde_json::to_string(&change).map_err(|_| Error::Storage("an event could not be written".into()))?;
            tx.append_delivery(Delivery {
                seq: 0,
                adapter: capability.clone(),
                resource: res.def.id.clone(),
                event,
                payload,
                tries: 0,
                next_at: now,
                attention: false,
                error: String::new(),
                log: String::new(),
            })?;
        }
        Ok(())
    }

    /// The rows of the outbox to try now: of each adapter and resource the oldest, if its time has come, it needs no
    /// attention and its adapter is described. Later rows of the same resource wait for it: order is kept.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn deliveries_due(&self, now: Timestamp) -> Result<Vec<Delivery>> {
        let rows = self.store.transaction(|tx| tx.deliveries(None))?;
        let mut seen = std::collections::BTreeSet::new();
        Ok(rows
            .into_iter()
            .filter(|d| seen.insert((d.adapter.clone(), d.resource.clone())))
            .filter(|d| !d.attention && d.next_at <= now && self.adapters().described(&d.adapter).is_some())
            .collect())
    }

    /// Try one row of the outbox: call `event`, and remove the row, set its next try, or mark it for attention (a
    /// refusal at once; exit 2 and failures after `adapter_retries` tries). The reservation stands whatever comes.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn deliver(&self, due: &Delivery, now: Timestamp) -> Result<Delivered> {
        let Some(described) = self.adapters().described(&due.adapter) else { return Ok(Delivered::Skipped) };
        let _turn = self.adapters().turn(&due.adapter, &due.resource);
        let next = self
            .store
            .transaction(|tx| Ok(tx.deliveries(Some(&due.resource))?.into_iter().find(|d| d.adapter == due.adapter)))?;
        let Some(mut row) = next.filter(|d| d.seq == due.seq && !d.attention && d.next_at <= now) else {
            return Ok(Delivered::Skipped);
        };
        if !described.describe.events.contains(&row.event) {
            self.store.transaction(|tx| tx.remove_delivery(row.seq))?;
            return Ok(Delivered::Done);
        }
        let change: Change =
            serde_json::from_str(&row.payload).map_err(|_| Error::Storage("a stored event is not valid".into()))?;
        let event = row.event;
        let ran = self.adapters().call(
            &row.adapter,
            |config| Call::Event {
                config,
                event,
                resource: change.resource,
                before: change.before,
                after: change.after,
            },
            true,
        );
        // Cut off because the server stops: that was no try of the adapter's.
        if self.adapters().stopped() {
            return Ok(Delivered::Skipped);
        }
        let (refused, error) = match ran.outcome {
            Outcome::Done(stdout) => match p_lace_adapter::read_event(&stdout) {
                Ok(()) => {
                    self.store.transaction(|tx| tx.remove_delivery(row.seq))?;
                    self.adapters().forget_status(&row.resource);
                    return Ok(Delivered::Done);
                }
                Err(w) => (false, format!("the adapter's answer: {w}")),
            },
            Outcome::Refused(m) => (true, format!("refused: {m}")),
            Outcome::Unreachable(m) => (false, format!("cannot reach its target: {m}")),
            Outcome::Failed(why) => (false, format!("failed: {why}")),
        };
        row.tries = row.tries.saturating_add(1);
        row.attention = refused || row.tries >= self.adapters().retries();
        row.next_at = now.checked_add(delay(row.tries)).unwrap_or(Timestamp::MAX);
        row.error = error;
        row.log = ran.stderr.chars().take(4000).collect();
        let attention = row.attention;
        self.store.transaction(|tx| {
            if attention {
                let detail = format!("{} {}", row.adapter, row.event.as_str());
                Ev::new(EventKind::NeedsAttention, &row.resource).detail(detail).by_server(tx, now)?;
            }
            tx.put_delivery(row.clone())
        })?;
        Ok(if attention { Delivered::Attention } else { Delivered::Later })
    }

    /// An administrator of the resource has a row that needs attention tried again, from the first try.
    ///
    /// # Errors
    /// `unknown-resource`, `not-allowed`, `invalid` (no such row needs attention).
    pub fn retry_delivery(&self, actor: &Actor, resource: &str, seq: u64, now: Timestamp) -> Result<()> {
        self.store.transaction(|tx| {
            let res = resource_of(tx, resource)?;
            Self::scope(actor, resource, false)?;
            if !self.is_admin(actor, &res) {
                return Err(Refusal::not_allowed("only an administrator retries").into());
            }
            let Some(mut row) = tx.deliveries(Some(resource))?.into_iter().find(|d| d.seq == seq && d.attention) else {
                return Err(Refusal::invalid("seq", "no such event needs attention").into());
            };
            row.attention = false;
            row.tries = 0;
            row.next_at = now;
            tx.put_delivery(row)
        })
    }

    /// For every view, the panel of each of its adapter capabilities as `actor` sees it, asking `status` where the
    /// cache is old and waiting up to `wait`.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn panels(&self, actor: &Actor, views: &[ResourceView], wait: Duration) -> Result<Vec<Vec<AdapterPanel>>> {
        let capabilities = |v: &ResourceView| -> Vec<String> {
            v.resource
                .def
                .capabilities
                .keys()
                .filter(|c| *c != BUILT_IN && self.adapters().configured(c))
                .cloned()
                .collect()
        };
        if views.iter().all(|v| capabilities(v).is_empty()) {
            return Ok(views.iter().map(|_| Vec::new()).collect());
        }
        let (asked, held, outbox) = self.store.transaction(|tx| {
            let mut asked = Vec::new();
            let mut held = Vec::new();
            for v in views {
                let reservations =
                    v.held.iter().map(|h| wire_reservation(tx, &h.reservation)).collect::<Result<Vec<_>>>()?;
                for c in capabilities(v) {
                    let call = Call::Status {
                        config: Map::new(),
                        resource: wire_resource(&v.resource, &c),
                        reservations: reservations.clone(),
                    };
                    asked.push((v.resource.def.id.clone(), c, call));
                }
                held.push(reservations);
            }
            Ok((asked, held, tx.deliveries(None)?))
        })?;
        let mut answers = self.adapters().status(asked, wait).into_iter();
        Ok(views
            .iter()
            .zip(held)
            .map(|(v, wired_open)| {
                let open: Vec<Reservation> = v.held.iter().map(|h| h.reservation.clone()).collect();
                let admin = self.is_admin(actor, &v.resource);
                capabilities(v)
                    .into_iter()
                    .map(|capability| {
                        let status = answers.next().flatten();
                        let described = match self.adapters().known(&capability) {
                            Some(Known::Ready(d)) => Some(d),
                            _ => None,
                        };
                        let declared = described.as_ref().map(|d| &d.describe);
                        let fields = declared
                            .iter()
                            .flat_map(|d| &d.status)
                            .map(|f| PanelField {
                                name: f.name.clone(),
                                title: f.title.clone(),
                                kind: f.kind,
                                value: status.as_ref().and_then(|s| s.fields.get(&f.name).cloned()),
                            })
                            .collect();
                        let wired = wire_resource(&v.resource, &capability);
                        let actions = declared
                            .iter()
                            .flat_map(|d| &d.actions)
                            .filter(|a| self.may_run(actor, &v.resource, &open, a.requires))
                            .map(|a| PanelAction {
                                name: a.name.clone(),
                                title: a.title.clone(),
                                params: a.params.clone(),
                                choices: a.resolve_choices(&wired, &wired_open, &actor.login),
                                result: a.result,
                                confirm: a.confirm.clone(),
                            })
                            .collect();
                        // The core's own look: a cached answer must not call a holder of now a stranger.
                        let foreign_holder = status
                            .as_ref()
                            .and_then(|s| s.foreign_holder.clone())
                            .filter(|f| !open.iter().any(|r| r.holder == *f || r.logins.iter().any(|l| l == f)));
                        let outbox = outbox
                            .iter()
                            .filter(|d| d.adapter == capability && d.resource == v.resource.def.id)
                            .map(|d| PanelDelivery {
                                seq: d.seq,
                                event: d.event,
                                tries: d.tries,
                                attention: d.attention,
                                error: d.error.clone(),
                                log: (admin && !d.log.is_empty()).then(|| d.log.clone()),
                            })
                            .collect();
                        AdapterPanel {
                            broken: described.is_none(),
                            in_use: status.as_ref().map(|s| s.in_use),
                            fields,
                            foreign_holder,
                            actions,
                            outbox,
                            capability,
                        }
                    })
                    .collect()
            })
            .collect())
    }

    /// A definition's adapter settings against each adapter's schema. While an adapter is not described, settings that
    /// are as the register has them pass, and new or changed ones are refused: nothing goes in unchecked.
    pub(crate) fn check_settings(&self, tx: &dyn Tx, def: &ResourceDef) -> Result<()> {
        for (capability, settings) in def.capabilities.iter().filter(|(c, _)| *c != BUILT_IN) {
            let refused = |at: String, why| Error::RefusedAt { at, refusal: Refusal::invalid("capabilities", why) };
            match self.adapters().described(capability) {
                Some(d) => d
                    .schemas
                    .check_settings(settings)
                    .map_err(|e| refused(format!("{capability}: {e}"), "settings do not fit the adapter's schema"))?,
                // A name without a command (a core built from a policy alone) has no schema to check against.
                None if !self.adapters().runnable(capability) => {}
                None => {
                    let kept = tx.resource(&def.id)?;
                    if kept.as_ref().and_then(|r| r.def.capabilities.get(capability)) != Some(settings) {
                        return Err(refused(
                            capability.clone(),
                            "the adapter is not described: new or changed settings cannot be checked",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
