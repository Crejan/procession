//! What the register and the adapters do with each other (SPEC 7): an action, checked and then run; the reconciling
//! of each resource with the register after the changes an adapter asked for; the panel a surface shows for a
//! capability; the check of a capability's settings. An adapter reacts and acts; it decides nothing, and its failure
//! never undoes a reservation.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use backon::{BackoffBuilder, ExponentialBuilder};
use jiff::Timestamp;
use p_lace_adapter as contract;
use p_lace_adapter::{Call, EventName, Requires, ResultKind, read_act, read_reconcile, read_status};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::adapters::{Known, Outcome};
use crate::error::{Code, Error, Refusal, Result};
use crate::model::{Actor, Credential, EventKind, Reservation, Resource, ResourceDef, SyncRow, SyncState};
use crate::ops::{Core, Ev, log, resource_of};
use crate::store::{Store, Tx};
use crate::validate;
use crate::views::ResourceView;

/// The built-in capability, which is no adapter.
pub(crate) const BUILT_IN: &str = "notice";
/// Most accounts adapters may add to one reservation.
// ASSUMED (SPEC 3.2 names no limit).
const MAX_LOGINS: usize = 32;
/// The first delay before a reconcile is tried again, and the longest, which is also how often a resource that differs
/// is tried.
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

/// Where a capability stands with the register (SPEC 7.3).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PanelSync {
    /// `in-step`, `pending` or `differs`.
    pub state: SyncState,
    /// When it left `in-step`.
    pub since: Option<Timestamp>,
    /// Tries since the last change the adapter asked for.
    pub tries: u32,
    /// The next try; `null` in step.
    pub next_at: Option<Timestamp>,
    /// How the target differs, as `status` said it (or how `status` failed); `null` unless `differs`.
    pub reason: Option<String>,
    /// How the last try ended; empty before the first.
    pub error: String,
    /// The adapter's standard error of that try, for administrators only.
    pub log: Option<String>,
}

fn panel_sync(row: Option<&SyncRow>, admin: bool) -> PanelSync {
    let Some(r) = row.filter(|r| r.state != SyncState::InStep) else { return PanelSync::default() };
    PanelSync {
        state: r.state,
        since: r.since,
        tries: r.tries,
        next_at: Some(r.next_at),
        reason: (r.state == SyncState::Differs).then(|| r.reason.clone()),
        error: r.error.clone(),
        log: (admin && !r.log.is_empty()).then(|| r.log.clone()),
    }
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
    /// Where it stands with the register.
    pub sync: PanelSync,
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

/// What became of one try to reconcile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reconciled {
    /// The target is as the call asked: the row is in step, or due again for a change that came meanwhile.
    Closed,
    /// It stays, to be tried again after a delay that grows.
    Later,
    /// The target differs from the register: shown, and tried again.
    Differs,
    /// Nothing was tried: nothing waits (any more), or the adapter is not described.
    Skipped,
}

/// How a try ended, to be written into its row.
enum End {
    /// The target is as `sent` asked: by the call's exit 0, or, with the call's error, as `status` found.
    Matches { sent: Vec<contract::Reservation>, found: Option<String> },
    /// Tries are left.
    Later { error: String, log: String },
    /// `status` found the target otherwise, or gave no answer.
    Differs { reason: String, error: String, log: String },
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

/// Every reservation of a resource that is not closed, as a call carries them: what the register is, for `applied`. One
/// whose end has come stays in until its release is a change of its own.
pub(crate) fn wire_open(tx: &dyn Tx, resource: &str) -> Result<Vec<contract::Reservation>> {
    tx.reservations_of(resource)?.iter().map(|r| wire_reservation(tx, r)).collect()
}

/// In the transaction of a definition: the rows of capabilities the resource no longer has go.
pub(crate) fn drop_lost_rows(tx: &mut dyn Tx, def: &ResourceDef) -> Result<()> {
    for row in tx.sync_rows(Some(&def.id))? {
        if !def.capabilities.contains_key(&row.adapter) {
            tx.remove_sync_row(&def.id, &row.adapter)?;
        }
    }
    Ok(())
}

/// Adds the reservations `open` to what `held` names, so that nothing the register held is forgotten: one entry per
/// reservation and holder (a hand-over keeps the identifier), as it stood last, with every sharee and account it had.
fn gather(held: &mut Vec<contract::Reservation>, open: &[contract::Reservation]) {
    for now in open {
        let Some(was) = held.iter_mut().find(|h| h.id == now.id && h.holder == now.holder) else {
            held.push(now.clone());
            continue;
        };
        let before = std::mem::replace(was, now.clone());
        for s in before.shared_with {
            if !was.shared_with.iter().any(|x| x.login == s.login) {
                was.shared_with.push(s);
            }
        }
        for l in before.logins {
            if !was.logins.contains(&l) {
                was.logins.push(l);
            }
        }
    }
}

/// The row is in step, `applied` being what the register held.
fn in_step(row: &mut SyncRow, applied: Vec<contract::Reservation>) {
    row.applied = Some(applied);
    row.came.clear();
    row.wanted = row.generation;
    row.state = SyncState::InStep;
    row.since = None;
    row.tries = 0;
    row.judged = false;
    row.reason.clear();
    row.error.clear();
    row.log.clear();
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
    /// register's choices, then call the adapter, then record that it ran (never its result) and the accounts it names.
    /// No transaction is open while it runs; an event of the same resource waits for it.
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
                let before = wire_open(tx, resource)?;
                match record_accounts(tx, concerned.as_ref(), &a.reservation_logins, now)? {
                    Ok(id) => {
                        event = event.rsv(id);
                        // The accounts are part of the register: a row in step moves `applied` with them.
                        let res = resource_of(tx, resource)?;
                        self.changed(tx, &res, None, &before, now)?;
                    }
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

    /// In the transaction of every change of a resource's reservations, after it, `before` being [`wire_open`] as it was
    /// and `event` naming the change if adapters can ask for it: an adapter of the resource that asks for it (or is not
    /// described, so that nothing is lost while it is broken) has a change waiting, and for no other is anything called.
    /// A row in step moves `applied` along; one out of step adds what is open now to it. A row that is not there yet
    /// starts in step with `before`.
    pub(crate) fn changed(
        &self,
        tx: &mut dyn Tx,
        res: &Resource,
        event: Option<EventName>,
        before: &[contract::Reservation],
        now: Timestamp,
    ) -> Result<()> {
        let open = wire_open(tx, &res.def.id)?;
        for capability in res.def.capabilities.keys() {
            if capability == BUILT_IN || !self.adapters().configured(capability) {
                continue;
            }
            let wants = event.is_some_and(|e| self.adapters().wants(capability, e) != Some(false));
            let mut row = tx.sync_row(&res.def.id, capability)?.unwrap_or_else(|| SyncRow {
                applied: Some(before.to_vec()),
                ..SyncRow::new(&res.def.id, capability, now)
            });
            if wants {
                row.generation = row.generation.saturating_add(1);
                if row.state == SyncState::InStep {
                    row.state = SyncState::Pending;
                    row.since = Some(now);
                }
                row.next_at = now;
                row.tries = 0;
                row.judged = false;
            }
            if row.state == SyncState::InStep {
                row.applied = Some(open.clone());
            } else {
                gather(row.applied.get_or_insert_default(), &open);
                gather(&mut row.came, &open);
            }
            tx.put_sync_row(row)?;
        }
        Ok(())
    }

    /// The rows to try now: not in step, their time has come, their adapter described. The row of an adapter that is no
    /// longer configured goes: there is nothing left to be in step with.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn reconciles_due(&self, now: Timestamp) -> Result<Vec<SyncRow>> {
        let rows = self.store.transaction(|tx| {
            let mut kept = Vec::new();
            for row in tx.sync_rows(None)? {
                if self.adapters().configured(&row.adapter) {
                    kept.push(row);
                } else {
                    tx.remove_sync_row(&row.resource, &row.adapter)?;
                }
            }
            Ok(kept)
        })?;
        Ok(rows
            .into_iter()
            .filter(|r| r.state != SyncState::InStep && r.next_at <= now)
            .filter(|r| self.adapters().described(&r.adapter).is_some())
            .collect())
    }

    /// One try of a row (SPEC 7.3): call `reconcile` with the register as it is and what was last applied. Exit 0: in
    /// step. Else, while tries are left, later; after a refusal or the last try `status` is asked with the same input:
    /// a target that matches closes the row, one that differs (or no answer) leaves it `differs`, tried again every
    /// longest delay. The reservations stand whatever comes.
    ///
    /// # Errors
    /// `Storage` only.
    pub fn reconcile(&self, due: &SyncRow, now: Timestamp) -> Result<Reconciled> {
        let (id, name) = (due.resource.as_str(), due.adapter.as_str());
        let Some(described) = self.adapters().described(name) else { return Ok(Reconciled::Skipped) };
        let _turn = self.adapters().turn(name, id);
        // What has ended is released first: the call sends the register of now.
        self.expire(now)?;
        let read = self.store.transaction(|tx| {
            let Some(mut row) = tx.sync_row(id, name)?.filter(|r| r.state != SyncState::InStep && r.next_at <= now)
            else {
                return Ok(None);
            };
            let Some(res) = tx.resource(id)?.filter(|r| r.def.capabilities.contains_key(name)) else {
                tx.remove_sync_row(id, name)?;
                return Ok(None);
            };
            // Marked while the adapter was not described, and it turns out to ask for no change at all.
            if row.state == SyncState::Pending && described.describe.events.is_empty() {
                in_step(&mut row, wire_open(tx, id)?);
                tx.put_sync_row(row)?;
                return Ok(None);
            }
            let sent = open_of(tx, id, now)?.iter().map(|r| wire_reservation(tx, r)).collect::<Result<Vec<_>>>()?;
            // From here on `came` holds what this try does not send.
            row.came.clear();
            tx.put_sync_row(row.clone())?;
            Ok(Some((row, wire_resource(&res, name), sent)))
        })?;
        let Some((row, resource, sent)) = read else { return Ok(Reconciled::Skipped) };
        let ran = self.adapters().call(
            name,
            |config| Call::Reconcile {
                config,
                resource: resource.clone(),
                reservations: sent.clone(),
                applied: row.applied.clone(),
            },
            true,
        );
        // Cut off because the server stops: that was no try of the adapter's.
        if self.adapters().stopped() {
            return Ok(Reconciled::Skipped);
        }
        let (refused, error) = match ran.outcome {
            Outcome::Done(stdout) => match read_reconcile(&stdout) {
                Ok(()) => return self.settle(&row, End::Matches { sent, found: None }, now),
                Err(w) => (false, format!("the adapter's answer: {w}")),
            },
            Outcome::Refused(m) => (true, format!("refused: {m}")),
            Outcome::Unreachable(m) => (false, format!("cannot reach its target: {m}")),
            Outcome::Failed(why) => (false, format!("failed: {why}")),
        };
        let mut log = ran.stderr;
        if !refused && !row.judged && row.tries.saturating_add(1) < self.adapters().retries() {
            return self.settle(&row, End::Later { error, log }, now);
        }
        let asked = self.adapters().call(
            name,
            |config| Call::Status { config, resource, reservations: sent.clone(), applied: row.applied.clone() },
            true,
        );
        if self.adapters().stopped() {
            return Ok(Reconciled::Skipped);
        }
        let differs = match asked.outcome {
            Outcome::Done(stdout) => match read_status(&stdout, &described.describe) {
                Ok(status) => status.differs,
                Err(w) => Some(format!("status: the adapter's answer: {w}")),
            },
            Outcome::Refused(m) => Some(format!("status refused: {m}")),
            Outcome::Unreachable(m) => Some(format!("status cannot reach its target: {m}")),
            Outcome::Failed(why) => {
                log.push_str(&asked.stderr);
                Some(format!("status failed: {why}"))
            }
        };
        let end = match differs {
            None => End::Matches { sent, found: Some(error) },
            Some(reason) => End::Differs { reason, error, log },
        };
        self.settle(&row, end, now)
    }

    /// Write how the try of `tried` ended into the row as it is now, and into the history where a mismatch begins or
    /// ends. A change the adapter asked for while it ran has made the row due again with all its tries; that stays.
    fn settle(&self, tried: &SyncRow, end: End, now: Timestamp) -> Result<Reconciled> {
        let (id, name) = (tried.resource.as_str(), tried.adapter.as_str());
        let differed = tried.state == SyncState::Differs;
        let keep = |log: String| log.chars().take(4000).collect::<String>();
        let (result, closed) = self.store.transaction(|tx| {
            // Gone: the capability was taken from the resource while the call ran.
            let Some(mut row) = tx.sync_row(id, name)? else { return Ok((Reconciled::Skipped, false)) };
            let moved = row.generation != tried.generation;
            let next = |wait| now.checked_add(wait).unwrap_or(Timestamp::MAX);
            let mut history = None;
            let (result, closed) = match end {
                End::Matches { sent, found } => {
                    if differed || (found.is_some() && !moved) {
                        let how = found
                            .map_or_else(|| "by the adapter".to_owned(), |error| format!("found by status; {error}"));
                        history = Some((EventKind::Matches, format!("{name}: {how}")));
                    }
                    let mut applied = sent;
                    gather(&mut applied, &row.came);
                    if moved {
                        row.applied = Some(applied);
                        row.came.clear();
                        row.wanted = tried.generation;
                        row.state = SyncState::Pending;
                        row.reason.clear();
                        row.error.clear();
                        row.log.clear();
                    } else {
                        in_step(&mut row, applied);
                    }
                    (Reconciled::Closed, true)
                }
                End::Later { error, log } => {
                    if !moved {
                        row.tries = tried.tries.saturating_add(1);
                        row.next_at = next(delay(row.tries));
                    }
                    row.error = error;
                    row.log = keep(log);
                    (Reconciled::Later, false)
                }
                End::Differs { reason, error, log } => {
                    if !differed {
                        history = Some((EventKind::Differs, format!("{name}: {reason}; {error}")));
                    }
                    if !moved {
                        row.tries = tried.tries.saturating_add(1);
                        row.next_at = next(LONGEST_DELAY);
                        row.judged = true;
                    }
                    row.state = SyncState::Differs;
                    row.reason = reason;
                    row.error = error;
                    row.log = keep(log);
                    (Reconciled::Differs, false)
                }
            };
            if let Some((kind, detail)) = history {
                Ev::new(kind, id).detail(detail).by_server(tx, now)?;
            }
            tx.put_sync_row(row)?;
            Ok((result, closed))
        })?;
        if closed {
            self.adapters().forget_status(id);
        }
        Ok(result)
    }

    /// The resources with a row that differs, retired ones too.
    ///
    /// # Errors
    /// `Storage` only.
    pub(crate) fn differing(&self) -> Result<BTreeSet<String>> {
        let rows = self.store.transaction(|tx| tx.sync_rows(None))?;
        Ok(rows.into_iter().filter(|r| r.state == SyncState::Differs).map(|r| r.resource).collect())
    }

    /// An administrator of the resource has a row that waits or differs tried at once. Nobody closes one by hand.
    ///
    /// # Errors
    /// `unknown-resource`, `not-allowed`, `invalid` (nothing waits for this adapter).
    pub fn try_now(&self, actor: &Actor, resource: &str, capability: &str, now: Timestamp) -> Result<()> {
        self.store.transaction(|tx| {
            let res = resource_of(tx, resource)?;
            Self::scope(actor, resource, false)?;
            if !self.is_admin(actor, &res) {
                return Err(Refusal::not_allowed("only an administrator has it tried at once").into());
            }
            let Some(mut row) = tx.sync_row(resource, capability)?.filter(|r| r.state != SyncState::InStep) else {
                return Err(Refusal::invalid("capability", "nothing waits for this adapter").into());
            };
            row.next_at = now;
            tx.put_sync_row(row)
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
        let (asked, held, rows) = self.store.transaction(|tx| {
            let mut asked = Vec::new();
            let mut held = Vec::new();
            let mut rows = BTreeMap::new();
            for v in views {
                let reservations =
                    v.held.iter().map(|h| wire_reservation(tx, &h.reservation)).collect::<Result<Vec<_>>>()?;
                for c in capabilities(v) {
                    let row = tx.sync_row(&v.resource.def.id, &c)?;
                    let call = Call::Status {
                        config: Map::new(),
                        resource: wire_resource(&v.resource, &c),
                        reservations: reservations.clone(),
                        applied: row.as_ref().and_then(|r| r.applied.clone()),
                    };
                    if let Some(row) = row {
                        rows.insert((v.resource.def.id.clone(), c.clone()), row);
                    }
                    asked.push((v.resource.def.id.clone(), c, call));
                }
                held.push(reservations);
            }
            Ok((asked, held, rows))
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
                        let sync = panel_sync(rows.get(&(v.resource.def.id.clone(), capability.clone())), admin);
                        AdapterPanel {
                            broken: described.is_none(),
                            in_use: status.as_ref().map(|s| s.in_use),
                            fields,
                            foreign_holder,
                            actions,
                            sync,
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
