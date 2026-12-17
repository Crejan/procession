//! What pledge does with a request a service submitted (`SPEC.md`, section 4;
//! `doc/approval-connections.md`, 3.7): check, derive the mode, ask or sign,
//! **sign, record, store, send**.
//!
//! pledge's answer to a request is final until the call's deadline. The same
//! bytes submitted again get the same answer again from the store of answers
//! (`answers.rs`); a verdict, an approval and a decline are kept, a passing
//! condition (`limit`, `muted`, `unavailable`, `blocked`, `presence-failed`) is not. A call's identifier is
//! used once pledge approved or the person declined; a different request under
//! it is refused `call-used`. A request that was cancelled before the person's yes is over: the same
//! bytes submitted again, even before its dialog has closed, are a new request. A yes that a cancel, or the broker
//! turning not-ready, crosses stands: it is for exactly these bytes.
//!
//! A request from the broker is judged after the services' entries that came before it on its connection are verified.
//!
//! What a withdrawal, a block or the delegation's end forbids is looked at
//! again after a request has joined those that wait, before it is signed and
//! when its approval is recorded: they can arrive at any point in between.
//!
//! The checks, in order: the delegation (pledge's own, not withdrawn, not
//! ended), that its stored grant is the one the call's certificate fixes, that
//! the call's service is one the delegation was issued with, that its
//! parameters are within what the delegation narrows them to, the
//! deadline by pledge's own clock, the identifier, the service's
//! signature and the host it names, that every field can be shown as it is, the
//! limits, and the mode from the ceilings.
//!
//! An approval: the identifier is reserved on disk, the holder signs, then the
//! record entry is written. If that write fails, the answer is
//! refused/unavailable and the signature is thrown away: no record, no
//! approval handed over. A request that waits for the person is recorded
//! `received` before its dialog opens.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::Duration;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::exchange::{Answer, Approved, By, Outcome, PledgeReason, Refused, Submit};
use p_act::rating::{Mode, Rating};
use p_act::sign::{PublicKey, signature_agent, signature_certificate, verify_call_agent, verify_request};
use p_act::{Document, DocumentHash, Request, Timestamp};
use serde_json::{Map, Value, json};

use crate::agent::text::is_clean;
use crate::answers::{Answers, Stored};
use crate::config::{BrokerEntry, Config};
use crate::delegations::{Delegation, Delegations, RatingWords};
use crate::dialog::{Description, Outcome as Dialog, Wait};
use crate::holder::{Ask, Closed, Ending as HolderEnding, FailReason, Protection};
use crate::known_services::{HostKey, Unplaced};
use crate::mute::Muter;
use crate::narrowing::{self, Outside};
use crate::shared::{KeyInfo, Shared};

/// The namespace of an approval.
/// The one line a dialog shows when the service says the result can carry text written by others: always the same.
pub const HOST_TEXT_LINE: &str = "The result may contain text written by others on that host.";

pub const APPROVAL_NAMESPACE: &str = "approval-v1@procession";
/// A request whose submitter goes away at or after its deadline, or within this many seconds
/// before it, is recorded `expired` and not `cancelled`: a service that gives up at its own deadline
/// does so a moment before pledge's clock reaches it. (If `p_act::limits` should hold this number,
/// it moves there; until then it is here.)
pub const CANCEL_AS_EXPIRED_SECONDS: i64 = 2;
/// The tolerated clock difference, which applies only to "more than ten minutes ahead".
pub const TOLERANCE_SECONDS: i64 = p_act::limits::CLOCK_TOLERANCE_SECONDS;

/// Where an answer goes: one connection's writer.
pub type Send = Arc<dyn Fn(&Answer) + std::marker::Send + Sync>;

/// Whoever submitted, on one connection.
#[derive(Clone)]
pub struct Responder {
    /// Distinguishes the connections that submitted the same request.
    pub id: u64,
    /// Writes an answer to the connection.
    pub send: Send,
    /// Information for the record: the peer's user and process.
    pub peer: Option<crate::peer::Seen>,
    /// The request came over the broker's connection, not `service.sock`.
    pub via_broker: bool,
    /// How many services' entries came before it: it is judged after them (`KnownServices::came`).
    pub entries: u64,
}

struct Inflight {
    responders: Vec<Responder>,
    /// The last submitter went away, or the broker released the request: it is closing.
    closing: bool,
    /// Who submitted the same bytes while it was closing: a new request once this one is let go, unless it keeps a
    /// verdict, which they then get.
    late: Vec<Responder>,
    /// When the last submitter went away (Unix time), 0 while one is still there.
    cancelled: Arc<AtomicI64>,
    /// Set with `cancelled` when the request is refused for a reason that arrived while it waited (a block, a
    /// withdrawal): the dialog closes and the answer is `refused` with it.
    refused: Arc<Mutex<Option<PledgeReason>>>,
    /// Set with `cancelled` when the broker cannot clear right now: the dialog closes, nothing is answered or stored
    /// (unless the person's yes came first: it stands), the broker sends the request again with its next standing.
    /// The words say why.
    released: Arc<Mutex<Option<&'static str>>>,
    /// How many services' entries came before it, on the connection it was last submitted on.
    entries: Arc<AtomicU64>,
    agent: Option<String>,
}

/// The state of approvals: configuration, delegations, answers, what is open.
pub struct Approvals {
    config: RwLock<Arc<Config>>,
    /// The delegations pledge issued.
    pub delegations: Delegations,
    /// The store of answers and used identifiers.
    pub answers: Answers,
    inflight: Mutex<HashMap<String, Inflight>>,
    /// Held while a restriction is put in force and while an approval is looked at and recorded.
    restrictions: Mutex<()>,
    muter: Mutex<Muter>,
    next_responder: AtomicU64,
    /// Where a test stops the thread of a request.
    #[cfg(test)]
    pub(crate) stops: Stops,
}

/// Where a test stops the thread of a request, to let a restriction arrive there. Each is open unless closed.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Stops {
    /// The delegation was checked and the request is not yet among those waiting under it.
    pub(crate) checked: crate::testing::Gate,
    /// The approval is signed and not yet recorded.
    pub(crate) signed: crate::testing::Gate,
    /// How many requests have ended: recorded, and their answer, where one follows, handed to who waited for it.
    pub(crate) ended: std::sync::atomic::AtomicUsize,
    /// How often a request whose presence check could not be asked has begun to wait before it asks again.
    pub(crate) paused: std::sync::atomic::AtomicUsize,
}

impl Approvals {
    /// Assembles the state.
    #[must_use]
    pub fn new(config: Config, delegations: Delegations, answers: Answers) -> Self {
        Self {
            config: RwLock::new(Arc::new(config)),
            delegations,
            answers,
            inflight: Mutex::new(HashMap::new()),
            restrictions: Mutex::new(()),
            muter: Mutex::new(Muter::default()),
            next_responder: AtomicU64::new(1),
            #[cfg(test)]
            stops: Stops::default(),
        }
    }

    /// What the person told pledge, as of now.
    #[must_use]
    pub fn config(&self) -> Arc<Config> {
        Arc::clone(&self.config.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Takes the person and the broker of a setup into the running configuration; the rest stays as it was read at
    /// the start.
    pub(crate) fn adopt(&self, person: &str, broker: &BrokerEntry) {
        let mut config = self.config.write().unwrap_or_else(PoisonError::into_inner);
        let adopted =
            Config { person: Some(person.to_owned()), broker: Some(broker.clone()), ..config.as_ref().clone() };
        *config = Arc::new(adopted);
    }

    /// A new responder identifier.
    pub fn responder_id(&self) -> u64 {
        self.next_responder.fetch_add(1, Ordering::Relaxed)
    }

    /// Puts a restriction in force: an approval is recorded before it, or it is looked at after it.
    pub(crate) fn restrict<T>(&self, change: impl FnOnce() -> T) -> T {
        let _held = self.restrictions.lock().unwrap_or_else(PoisonError::into_inner);
        change()
    }

    /// How many requests of this agent are open.
    fn waiting(&self, agent: &str, except: &str) -> usize {
        self.inflight.lock().map_or(0, |open| {
            open.iter().filter(|(hash, e)| *hash != except && e.agent.as_deref() == Some(agent)).count()
        })
    }

    fn set_agent(&self, hash: &str, agent: &str) {
        if let Ok(mut open) = self.inflight.lock()
            && let Some(entry) = open.get_mut(hash)
        {
            entry.agent = Some(agent.to_owned());
        }
    }

    /// The sender no longer wants an answer. If nobody else submitted the same
    /// bytes, the dialog closes and the request is over. Ignored, and said so,
    /// for a request pledge does not hold.
    pub fn cancel(&self, hash: &DocumentHash, responder: u64, now: i64) {
        if !self.cancel_held(hash, responder, now) {
            eprintln!(
                "pledge: cancel for a request it does not hold (answered, over or never submitted; ignored): {hash}"
            );
        }
    }

    /// The end of a connection: every request it submitted is cancelled. One that was answered meanwhile is no longer
    /// held, which is the usual order and nothing to say.
    pub fn cancel_all(&self, hashes: &[DocumentHash], responder: u64, now: i64) {
        for hash in hashes {
            self.cancel_held(hash, responder, now);
        }
    }

    /// Whether pledge held the request.
    fn cancel_held(&self, hash: &DocumentHash, responder: u64, now: i64) -> bool {
        let key = hash.to_string();
        let Ok(mut open) = self.inflight.lock() else { return true };
        let Some(entry) = open.get_mut(&key) else { return false };
        let before = entry.responders.len();
        entry.responders.retain(|r| r.id != responder);
        entry.late.retain(|r| r.id != responder);
        if before > 0 && entry.responders.is_empty() {
            entry.closing = true;
            entry.cancelled.store(now.max(1), Ordering::SeqCst);
        }
        true
    }

    /// Refuses what is waiting (its dialog closes) for a reason that arrived while it waited: a block, a
    /// withdrawal. `agent` is the delegation of each waiting request; `which` picks them.
    pub fn refuse_waiting(&self, which: impl Fn(&str) -> bool, reason: PledgeReason) {
        let Ok(open) = self.inflight.lock() else { return };
        let now = Timestamp::now().map_or(1, Timestamp::unix);
        for entry in open.values().filter(|e| which(e.agent.as_deref().unwrap_or(""))) {
            if let Ok(mut refused) = entry.refused.lock() {
                refused.get_or_insert(reason);
            }
            entry.cancelled.store(now.max(1), Ordering::SeqCst);
        }
    }

    /// The broker cannot clear right now: the dialogs of the requests that came only through the broker close, with no
    /// answer and nothing stored (the broker sends them again with its next standing, if their deadline allows). A
    /// request `service.sock` also holds is not the broker's and is left alone. How many were closed.
    pub fn release_broker_waiting(&self, why: &'static str) -> usize {
        let Ok(mut open) = self.inflight.lock() else { return 0 };
        let now = Timestamp::now().map_or(1, Timestamp::unix);
        let mut closed = 0;
        for entry in open.values_mut().filter(|e| !e.responders.is_empty() && e.responders.iter().all(|r| r.via_broker))
        {
            if let Ok(mut released) = entry.released.lock() {
                released.get_or_insert(why);
            }
            entry.closing = true;
            entry.cancelled.store(now.max(1), Ordering::SeqCst);
            closed += 1;
        }
        closed
    }

    /// How many submitters hold the request `hash` open; `None` if pledge does not hold it.
    #[cfg(test)]
    pub(crate) fn holders(&self, hash: &str) -> Option<usize> {
        self.inflight.lock().ok()?.get(hash).map(|entry| entry.responders.len())
    }

    /// How many services' entries the open request `hash` is to be judged after; `None` if pledge does not hold it.
    #[cfg(test)]
    pub(crate) fn judged_after(&self, hash: &str) -> Option<u64> {
        self.inflight.lock().ok()?.get(hash).map(|entry| entry.entries.load(Ordering::SeqCst))
    }

    /// How many submitters wait for the request `hash` to close; `None` if pledge does not hold it.
    #[cfg(test)]
    pub(crate) fn late(&self, hash: &str) -> Option<usize> {
        self.inflight.lock().ok()?.get(hash).map(|entry| entry.late.len())
    }
}

/// What a request turned out to be.
enum Ending {
    Approved(String),
    Declined,
    Refused(PledgeReason),
    Expired,
    Cancelled,
    /// Closed because the broker cannot clear right now (not answered, not stored).
    Released,
}

/// What the record says about a request, as far as it was found out.
#[derive(Default)]
struct Facts {
    person: Option<String>,
    delegation: Option<String>,
    agent: Option<String>,
    service: Option<(String, String)>,
    call: Option<String>,
    deadline: Option<Timestamp>,
    /// Fields that can be shown as they are.
    shown: Option<(String, Vec<String>, Option<String>)>,
    rating: Option<Rating>,
    mode: Option<&'static str>,
    key: Option<(&'static str, String)>,
    peer: Option<crate::peer::Seen>,
    via_broker: bool,
    /// Whether the action's result can carry text that is not the service's (signed by the service).
    host_text: Option<bool>,
    /// Pledge's own exact reason for a refusal, for the person and the record; the agent hears the coarse class.
    why: Option<&'static str>,
    /// The key holder's error domain and code of a failed presence check.
    holder: Option<(String, i64)>,
    /// The narrowed action and position a request was refused at, never the value.
    narrowed: Option<(String, String, String)>,
}

/// Seconds from `now` that a stored entry is kept: to the call's deadline, but
/// not past the longest a deadline may be.
/// The cap is 11 minutes: the longest a deadline may be ahead (10) plus the tolerated clock
/// difference (1), both from `p_act::limits`; a verdict on a call whose deadline is further
/// away than that is not kept longer, and such a call is refused `deadline-too-far` anyway.
fn expiry(now: i64, deadline: Option<Timestamp>) -> i64 {
    let cap = now + p_act::limits::MAX_DEADLINE_AHEAD_SECONDS + TOLERANCE_SECONDS;
    deadline.map_or(cap, |d| d.unix().min(cap))
}

fn answer_for(hash: DocumentHash, outcome: Outcome) -> Answer {
    Answer { request: hash, outcome }
}

fn answer_from_stored(hash: DocumentHash, stored: Stored) -> Option<Answer> {
    let outcome = match stored {
        Stored::Approved { approval } => {
            let armoured = String::from_utf8(STANDARD.decode(approval).ok()?).ok()?;
            Outcome::Approved(Approved::new(&armoured, None).ok()?)
        }
        Stored::Declined => Outcome::Declined,
        Stored::Refused { reason } => Outcome::Refused(Refused::Pledge(PledgeReason::from_wire(&reason))),
    };
    Some(answer_for(hash, outcome))
}

/// A verdict is kept; a passing condition is not (`doc/approval-connections.md`, 3.7).
fn is_verdict(reason: PledgeReason) -> bool {
    matches!(
        reason,
        PledgeReason::UnknownDelegation
            | PledgeReason::DelegationEnded
            | PledgeReason::DelegationWithdrawn
            | PledgeReason::ServiceNotDelegated
            | PledgeReason::ParameterNotDelegated
            | PledgeReason::ServiceMismatch
            | PledgeReason::NotShowable
            | PledgeReason::Ceiling
            | PledgeReason::Malformed
            | PledgeReason::DeadlineTooFar
    )
}

/// A submitted request: the whole of what pledge does with it. Returns when
/// the answer has been sent, or when there is nobody left to send it to.
pub fn submit(shared: &Shared, submit: &Submit, responder: Responder) {
    let hash = submit.hash();
    let mut next = take(shared, hash, responder);
    // A request let go with late submitters is taken again for them: a new request, processed here.
    while let Some(taken) = next {
        let mut facts = taken.facts();
        let ending = if store_unwritable(shared, &mut facts) {
            refuse(PledgeReason::Unavailable)
        } else if let Err(ending) = after_the_entries(shared, submit, &taken, &mut facts) {
            ending
        } else {
            process(shared, submit, &hash.to_string(), &taken.cancelled, &taken.refused, &taken.released, &mut facts)
        };
        next = finish(shared, hash, ending, facts);
    }
}

/// Waits until the services' entries that came before the request are verified: whose key the host's is may stand in
/// one of them. `Err`: it ended meanwhile.
fn after_the_entries(shared: &Shared, submit: &Submit, taken: &Taken, facts: &mut Facts) -> Result<(), Ending> {
    let deadline = submit.request().call().deadline();
    let cancelled = || taken.cancelled.load(Ordering::SeqCst) != 0;
    let entries = || taken.entries.load(Ordering::SeqCst);
    // The rule: nothing to wait for.
    if shared.services.wait(entries(), &|| true) {
        return Ok(());
    }
    loop {
        let came = entries();
        let verified = shared.services.wait(came, &|| cancelled() || shared.now() >= deadline);
        if cancelled() {
            return Err(closed(&taken.cancelled, &taken.refused, &taken.released, deadline, facts));
        }
        if !verified {
            facts.deadline = Some(deadline);
            facts.why = Some("the services' entries that came before it were not verified in time");
            return Err(Ending::Expired);
        }
        // Submitted again meanwhile, it is judged after what came before that too.
        if came == entries() {
            return Ok(());
        }
    }
}

/// How a request ends that was closed while it waited.
fn closed(
    cancelled: &AtomicI64,
    refused: &Mutex<Option<PledgeReason>>,
    released: &Mutex<Option<&'static str>>,
    deadline: Timestamp,
    facts: &mut Facts,
) -> Ending {
    // The broker cannot clear right now: not answered, not stored; it comes again with the standing.
    if let Some(why) = released.lock().ok().and_then(|r| *r) {
        facts.why = Some(why);
        return Ending::Released;
    }
    // A block or a withdrawal arrived while it waited.
    if let Some(reason) = refused.lock().ok().and_then(|r| *r) {
        return refuse(reason);
    }
    // A submitter that goes away at or within 2 seconds before the deadline is a request that expired; earlier, one
    // that was cancelled.
    if cancelled.load(Ordering::SeqCst) >= deadline.unix() - CANCEL_AS_EXPIRED_SECONDS {
        Ending::Expired
    } else {
        Ending::Cancelled
    }
}

/// While the store of answers cannot be written, a new request is refused unavailable before anything is asked or
/// signed: what pledge decides now it could not answer again after a restart. The first refusal of a run is recorded.
fn store_unwritable(shared: &Shared, facts: &mut Facts) -> bool {
    let answers = &shared.approvals.answers;
    if answers.writable() {
        return false;
    }
    facts.why = Some("the store of answers cannot be written");
    if answers.first_refusal() {
        shared.event("refusing-answers-unwritable", json!({}));
    }
    true
}

/// What others may set on a request while it is processed, and who submitted it first.
struct Taken {
    cancelled: Arc<AtomicI64>,
    refused: Arc<Mutex<Option<PledgeReason>>>,
    released: Arc<Mutex<Option<&'static str>>>,
    peer: Option<crate::peer::Seen>,
    via_broker: bool,
    entries: Arc<AtomicU64>,
}

impl Taken {
    fn facts(&self) -> Facts {
        Facts { peer: self.peer.clone(), via_broker: self.via_broker, ..Facts::default() }
    }
}

/// Puts a new request for `responders` into flight.
fn hold(open: &mut HashMap<String, Inflight>, key: String, responders: Vec<Responder>) -> Taken {
    let first = responders.first();
    let taken = Taken {
        cancelled: Arc::new(AtomicI64::new(0)),
        refused: Arc::new(Mutex::new(None)),
        released: Arc::new(Mutex::new(None)),
        peer: first.and_then(|r| r.peer.clone()),
        via_broker: first.is_some_and(|r| r.via_broker),
        entries: Arc::new(AtomicU64::new(responders.iter().map(|r| r.entries).max().unwrap_or(0))),
    };
    open.insert(
        key,
        Inflight {
            responders,
            closing: false,
            late: Vec::new(),
            cancelled: Arc::clone(&taken.cancelled),
            refused: Arc::clone(&taken.refused),
            released: Arc::clone(&taken.released),
            entries: Arc::clone(&taken.entries),
            agent: None,
        },
    );
    taken
}

/// Takes a request into flight for `responder`; `None` if it was answered from the store of answers or attached to
/// the same request already held. Both are looked up under one lock: `finish` keeps a verdict before it lets the
/// request go, so a request not held here has its verdict kept, if it has one.
fn take(shared: &Shared, hash: DocumentHash, responder: Responder) -> Option<Taken> {
    let approvals = &shared.approvals;
    let key = hash.to_string();
    let mut open = approvals.inflight.lock().ok()?;
    let now = shared.now().unix();
    if let Some(answer) = approvals.answers.answer(&key, now).and_then(|stored| answer_from_stored(hash, stored)) {
        drop(open);
        (responder.send)(&answer);
        return None;
    }
    if let Some(entry) = open.get_mut(&key) {
        // Already open: nothing is done, and this sender gets the answer too. Once it is closing, this sender waits
        // for it to be let go. A sender already waiting is not added twice: one answer, one dialog.
        entry.entries.fetch_max(responder.entries, Ordering::SeqCst);
        let waiting = if entry.closing { &mut entry.late } else { &mut entry.responders };
        if !waiting.iter().any(|r| r.id == responder.id) {
            waiting.push(responder);
        }
        return None;
    }
    Some(hold(&mut open, key, vec![responder]))
}

/// A request that does not parse is answered `refused` / `malformed`, as a
/// verdict, for the hash of the bytes received.
pub fn refuse_malformed(shared: &Shared, hash: DocumentHash, responder: &Responder) {
    let mut next = take(shared, hash, responder.clone());
    while let Some(taken) = next {
        let mut facts = taken.facts();
        let reason =
            if store_unwritable(shared, &mut facts) { PledgeReason::Unavailable } else { PledgeReason::Malformed };
        next = finish(shared, hash, Ending::Refused(reason), facts);
    }
}

fn refuse(reason: PledgeReason) -> Ending {
    Ending::Refused(reason)
}

/// The blob an approval of `role` carries as its key: the certificate the approvals CA made for it when a broker
/// is configured (a service holds one CA line and nothing else), else the plain key (stage 1: the service
/// lists the person's two keys). `Err` if a broker is configured and no certificate is held yet: not signed.
fn approval_key_blob(shared: &Shared, key: &KeyInfo, role: &str) -> Result<Vec<u8>, ()> {
    if shared.approvals.config().broker.is_none() {
        return Ok(key.blob.clone());
    }
    let line = shared.broker_state.certificate_for(role).ok_or(())?;
    line.split_whitespace().nth(1).and_then(|b64| STANDARD.decode(b64).ok()).ok_or(())
}

/// The words a key that asks shows for a request: the action, the service and its host
/// (`doc/adr/presence-prompt-names-what-is-asked-and-never-cuts.md`). `Call::showable` bounds the names so
/// that they fit.
fn request_words(request: &Request) -> String {
    let call = request.call();
    format!("approve {} of {} on {}", call.action(), call.service().name, call.service().host)
}

fn holder_sign(shared: &Shared, key: &KeyInfo, carried: &[u8], request: &Request) -> Option<String> {
    crate::seam::sign(
        shared,
        &key.blob,
        carried,
        p_act::sign::Namespace::Approval,
        request.as_bytes(),
        &request_words(request),
    )
}

/// How a request in one step ended.
#[derive(Debug)]
pub(crate) enum OneStep {
    Signed(String),
    Declined,
    Expired(Option<&'static str>),
    Cancelled,
    /// The presence check failed: the holder's error domain and code.
    PresenceFailed(String, i64),
    Failed(&'static str),
}

/// How often a presence check that cannot be asked now is asked again
/// (`adr/mac-presence-check-per-signature-also-for-a-plan.md`).
const ASK_AGAIN: Duration = Duration::from_secs(5);

/// Where the dialog of a request in one step stands.
mod shown {
    /// Not on the screen yet: it waits its turn, or its program is starting.
    pub(super) const NOT_YET: u8 = 0;
    /// On the screen, whole.
    pub(super) const UP: u8 = 1;
    /// The person said no in it.
    pub(super) const NO: u8 = 2;
    /// It could not be shown, or it broke.
    pub(super) const FAILED: u8 = 3;
    /// It closed at its deadline.
    pub(super) const TIMED_OUT: u8 = 4;
    /// It was closed because the request is no longer wanted.
    pub(super) const CLOSED: u8 = 5;
}

/// Where the confirmed approval key asks, the request's dialog and the key's prompt come together and the
/// prompt's answer is the yes; the dialog can only say no
/// (`adr/a-plan-keeps-two-steps-as-a-delegation-does.md`). The identifier is reserved before this is called.
///
/// The prompt is up only while the dialog is: it is raised once the dialog says that the request is on the screen,
/// and stopped when the dialog ends, whatever it ends with. A signature that comes after the dialog ended is not
/// used. So no touch approves what pledge's dialog did not show.
pub(crate) fn one_step(
    shared: &Shared,
    key: &KeyInfo,
    carried: &[u8],
    request: &Request,
    what: &Description,
    left: &(dyn Fn() -> Duration + Sync),
    cancelled: &(dyn Fn() -> bool + Sync),
) -> OneStep {
    let dialog = AtomicU8::new(shown::NOT_YET);
    let over = AtomicBool::new(false);
    let mut could_not_ask = false;
    let words = request_words(request);
    let (ending, dialog_then) = std::thread::scope(|scope| {
        let asking = scope.spawn(|| {
            let closed = || over.load(Ordering::SeqCst) || cancelled();
            let wait = Wait { timeout: left(), cancelled: &closed };
            let up = || {
                let _ = dialog.compare_exchange(shown::NOT_YET, shown::UP, Ordering::SeqCst, Ordering::SeqCst);
            };
            let ended = match shared.dialogs.show_request(what, &wait, &up) {
                // Only a terminal has a yes to type, and there it is not the yes: the prompt's answer is.
                Dialog::Answer(true) => return up(),
                Dialog::Answer(false) => shown::NO,
                Dialog::Unavailable => shown::FAILED,
                Dialog::Timeout => shown::TIMED_OUT,
                Dialog::Cancelled => shown::CLOSED,
            };
            dialog.store(ended, Ordering::SeqCst);
        });
        while dialog.load(Ordering::SeqCst) == shown::NOT_YET {
            if asking.is_finished() {
                let _ = dialog.compare_exchange(shown::NOT_YET, shown::FAILED, Ordering::SeqCst, Ordering::SeqCst);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let stop = || dialog.load(Ordering::SeqCst) != shown::UP || cancelled();
        let mut once_more = true;
        let ending = loop {
            if dialog.load(Ordering::SeqCst) != shown::UP {
                // Nothing is asked without the dialog.
                break HolderEnding::Closed(Closed::Stopped);
            }
            let wait = Wait { timeout: left(), cancelled: &stop };
            let ask = Ask { words: &words, wait: &wait };
            let namespace = p_act::sign::Namespace::Approval;
            match crate::seam::sign_asking(shared, &key.blob, carried, namespace, request.as_bytes(), &ask) {
                HolderEnding::CannotAskNow => {
                    // Never a refusal: not answered, asked again, expired at the deadline.
                    could_not_ask = true;
                    let until = shared.ticks.now() + ASK_AGAIN.min(left());
                    #[cfg(test)]
                    shared.approvals.stops.paused.fetch_add(1, Ordering::SeqCst);
                    while shared.ticks.now() < until && !stop() {
                        std::thread::sleep(Duration::from_millis(10));
                    }
                    if stop() {
                        break HolderEnding::Closed(Closed::Stopped);
                    }
                    if left().is_zero() {
                        break HolderEnding::Closed(Closed::Deadline);
                    }
                }
                HolderEnding::Failed(failure) if failure.reason == FailReason::NotRecognised && once_more => {
                    once_more = false;
                    shared.dialogs.tell("the person at the Mac was not recognised: the request is asked once more");
                }
                other => break other,
            }
        };
        // Where the dialog stood when the holder's answer came: closing it below is not its ending.
        let dialog_then = dialog.load(Ordering::SeqCst);
        over.store(true, Ordering::SeqCst);
        (ending, dialog_then)
    });
    let why_not_asked = could_not_ask.then_some("the presence check could not be asked: the screen was locked");
    // How the request ends when its dialog ended first.
    let without_dialog = || match dialog_then {
        shown::NO => OneStep::Declined,
        shown::FAILED => {
            OneStep::Failed("the request's dialog could not be shown or broke: nothing is approved without it")
        }
        shown::TIMED_OUT => OneStep::Expired(why_not_asked),
        _ => OneStep::Cancelled,
    };
    match ending {
        HolderEnding::Done(armoured) if dialog_then == shown::UP => OneStep::Signed(armoured),
        // A touch that came when the dialog was gone approves nothing.
        HolderEnding::Done(_) => without_dialog(),
        HolderEnding::Declined => OneStep::Declined,
        HolderEnding::Closed(Closed::Stopped) => without_dialog(),
        HolderEnding::Closed(Closed::Deadline) | HolderEnding::CannotAskNow => OneStep::Expired(why_not_asked),
        HolderEnding::Failed(failure) if failure.reason == FailReason::Holder => {
            eprintln!("pledge: the key holder failed: {}", failure.text);
            OneStep::Failed("the key holder failed")
        }
        HolderEnding::Failed(failure) => {
            eprintln!("pledge: the presence check failed: {} {} {}", failure.domain, failure.code, failure.text);
            OneStep::PresenceFailed(failure.domain, failure.code)
        }
        HolderEnding::KeyEnded => {
            OneStep::Failed("the confirmed approval key has ended: the hardware no longer signs with it")
        }
    }
}

/// Whether the certificate in the call's signature carries the digest of the grant the entry holds.
fn grant_is_fixed(delegation: &Delegation, call_sig: &str) -> bool {
    delegation
        .grant_digest()
        .zip(signature_certificate(call_sig).ok())
        .is_some_and(|(digest, certificate)| crate::grant::carries(&certificate, &digest))
}

/// The first request refused because a delegation's entry was changed is told to the person, once.
fn tell_changed(shared: &Shared, id: &str, now: i64) {
    if !shared.approvals.delegations.note_changed(id, now).unwrap_or(false) {
        return;
    }
    let id = crate::outside::text(id);
    shared.event(
        "delegation-unusable",
        json!({"delegation": id, "problem": "its entry is not what its certificate fixes: changed outside pledge"}),
    );
    shared.dialogs.tell(&format!(
        "the entry of the delegation {id} in delegations.json was changed outside pledge: it is not what the agent's certificate fixes, and its requests are refused. `pledge agents withdraw {id}` ends it"
    ));
}

/// Holds the call's parameters against what the delegation narrows them to, by what the service's entry marks now.
/// `Some`: the reason it is refused with.
fn outside_the_narrowing(
    shared: &Shared,
    delegation: &Delegation,
    call: &p_act::Call,
    facts: &mut Facts,
) -> Option<PledgeReason> {
    let service = call.service();
    let of_service: Vec<_> = delegation.narrowings.iter().filter(|n| n.is_of(&service.host, &service.name)).collect();
    if of_service.is_empty() {
        return None;
    }
    let now = shared.now();
    let narrowable = match shared.services.narrowable(&shared.approvals.config(), &service.host, &service.name, now) {
        Ok(narrowable) => narrowable,
        // Without a verified entry no narrowed name can be resolved: a passing condition, an entry may come again.
        Err(unplaced) => {
            facts.why = Some(match unplaced {
                Unplaced::NoEntry => {
                    "pledge holds no good entry of the service, so what the delegation narrows cannot be resolved"
                }
                Unplaced::NotCome => {
                    "the service's entry has not come since pledge started, so what the delegation narrows cannot be resolved"
                }
            });
            return Some(PledgeReason::Unavailable);
        }
    };
    let (narrowing, unmarked) = match narrowing::check(&of_service, &narrowable, call.action(), call.params()) {
        Ok(()) => return None,
        Err(Outside::Unmarked(narrowing)) => (narrowing, true),
        Err(Outside::Value(narrowing)) => (narrowing, false),
    };
    facts.why = Some(if unmarked {
        "the service's entry no longer marks a name the delegation narrows"
    } else {
        "a parameter is outside what the delegation narrows it to"
    });
    facts.narrowed = Some((call.action().to_owned(), narrowing.action.clone(), narrowing.position.clone()));
    tell_narrowing(shared, &delegation.id, unmarked, now.unix());
    Some(PledgeReason::ParameterNotDelegated)
}

/// The first request under a delegation refused for a narrowing is told to the person, once. The agent's bundle says
/// nothing of a narrowing, so unlike a service it was not issued for this is also what a misled agent sends.
fn tell_narrowing(shared: &Shared, id: &str, unmarked: bool, now: i64) {
    if !shared.approvals.delegations.note_narrowing(id, now).unwrap_or(false) {
        return;
    }
    let id = crate::outside::text(id);
    shared.dialogs.tell(&if unmarked {
        format!(
            "the agent {id} is refused at a service whose entry no longer marks a position its delegation narrows (`pledge history` names it): start the agent again with `pledge agents start`"
        )
    } else {
        format!(
            "the agent {id} sent a parameter outside what its delegation narrows it to (`pledge history` names the action and the position). Its bundle does not tell it the narrowing: it may only have tried, it may have been misled by text it read, or its key is in other hands. `pledge agents withdraw {id}` ends it"
        )
    });
}

/// The first request under a delegation for a service it is not for is told to the person, once. A holder that got its
/// bundle from pledge never sends one, unless an earlier pledge issued the delegation.
fn tell_other_service(shared: &Shared, delegation: &Delegation, now: i64) {
    if !shared.approvals.delegations.note_other_service(&delegation.id, now).unwrap_or(false) {
        return;
    }
    let id = crate::outside::text(&delegation.id);
    if delegation.issue_again() {
        shared.dialogs.tell(&format!(
            "the delegation {id} was issued by an earlier pledge, so it is for no service and its requests are refused: start the agent again with `pledge agents start`"
        ));
    } else {
        shared.dialogs.tell(&format!(
            "the agent {id} asked for a service its delegation was not issued for (`pledge history` names it): its key may be in other hands. `pledge agents withdraw {id}` ends it"
        ));
    }
}

/// The person's own file and the site disagree on a host's key: told once for a host, until pledge exits.
fn tell_keys_differ(shared: &Shared, host: &str, own: &PublicKey, site: &PublicKey) {
    if !shared.services.tell_differs(host) {
        return;
    }
    shared.dialogs.tell(&format!(
        "requests of the host {} are refused: the key of `hosts` in config.json is {}, the one the site's entry names is {}. Neither is guessed right: ask the administrator. If the site's is, stop pledge serve, take the host out of `hosts`, start it again",
        crate::outside::text(host),
        own.fingerprint(),
        site.fingerprint(),
    ));
}

/// Why a request is refused, and pledge's own words for the record where the reason alone does not say it.
type Stop = (PledgeReason, Option<&'static str>);

/// Whether `delegation` can be signed under now: it is not withdrawn, nobody is blocked, it has not ended, and its
/// delegation key is pledge's and not blocked. That key.
fn in_force(shared: &Shared, delegation: &Delegation, now: Timestamp) -> Result<KeyInfo, Stop> {
    if delegation.withdrawn.is_some() || shared.broker_state.is_withdrawn(&delegation.id) {
        return Err((PledgeReason::DelegationWithdrawn, None));
    }
    if shared.broker_state.is_blocked() {
        return Err((PledgeReason::Blocked, None)); // a passing condition: not kept
    }
    if now.unix() >= delegation.valid_until {
        return Err((PledgeReason::DelegationEnded, None));
    }
    // The certificate counts only under a delegation key, the one that asks: the entry names it, and it is a file.
    let Some(issuer) = shared
        .key_by_fingerprint(&delegation.issuer)
        .filter(|key| key.meta.as_ref().is_some_and(|meta| meta.purpose == "delegation"))
    else {
        return Err((PledgeReason::UnknownDelegation, None));
    };
    if shared.broker_state.is_key_blocked(&delegation.issuer) {
        let why = "the delegation key is blocked by the broker: nothing under its delegations is signed";
        return Err((PledgeReason::Blocked, Some(why)));
    }
    Ok(issuer)
}

/// What stands against an approval under the delegation `id` by the approval key `key`, as things are now: what
/// [`in_force`] says, or a block of that key. Asked again for a request that has passed the first checks.
fn stopped(shared: &Shared, id: &str, key: Option<&str>) -> Option<Stop> {
    let Some(delegation) = shared.approvals.delegations.get(id) else {
        return Some((PledgeReason::UnknownDelegation, None));
    };
    if let Err(stop) = in_force(shared, &delegation, shared.now()) {
        return Some(stop);
    }
    key.is_some_and(|key| shared.broker_state.is_key_blocked(key)).then_some((
        PledgeReason::Blocked,
        Some("the approval key is blocked by the broker: nothing is signed with it"),
    ))
}

fn refuse_for(facts: &mut Facts, (reason, why): Stop) -> Ending {
    facts.why = why;
    refuse(reason)
}

fn description(facts: &Facts, request: &Request) -> Description {
    let mut fields: Vec<(&'static str, String)> = Vec::new();
    let (action, params, claim) = facts.shown.clone().unwrap_or_default();
    fields.push(("person", facts.person.clone().unwrap_or_default()));
    fields.push(("agent", facts.delegation.clone().unwrap_or_default()));
    if let Some((host, name)) = &facts.service {
        fields.push(("service", format!("{name} on {host}")));
    }
    fields.push(("action", action));
    for param in params {
        fields.push(("parameter", param));
    }
    if let Some(claim) = claim {
        fields.push(("the agent's claim", claim));
    }
    let rating = request.rating();
    let words = (RatingWords::of(rating).exposure, RatingWords::of(rating).damage, RatingWords::of(rating).disruption);
    fields.push(("exposure", words.0));
    fields.push(("damage", words.1));
    fields.push(("disruption", words.2));
    fields.push(("deadline", request.call().deadline().to_string()));
    if request.host_text() {
        fields.push(("note", HOST_TEXT_LINE.to_owned()));
    }
    Description { title: "an agent asks for this to be carried out".into(), fields }
}

#[allow(clippy::too_many_lines)]
fn process(
    shared: &Shared,
    submit: &Submit,
    hash: &str,
    cancelled: &Arc<AtomicI64>,
    refused: &Arc<Mutex<Option<PledgeReason>>>,
    released: &Arc<Mutex<Option<&'static str>>>,
    facts: &mut Facts,
) -> Ending {
    let approvals = &shared.approvals;
    let request = submit.request();
    let call = request.call();
    let now = shared.now();
    let deadline = call.deadline();
    facts.call = Some(call.id().to_string());
    facts.host_text = Some(request.host_text());
    facts.deadline = Some(deadline);
    facts.service = Some((call.service().host.clone(), call.service().name.clone()));

    // 1. The call, under one of pledge's own delegations.
    // A certificate that breaks formats 3.1 makes the call not a valid call.
    let Ok(agent) = signature_agent(request.call_sig()) else { return refuse(PledgeReason::Malformed) };
    facts.person = Some(agent.person.clone());
    facts.delegation = Some(agent.delegation.as_str().to_owned());
    facts.agent = Some(agent.delegation.as_str().to_owned());
    let Some(delegation) = approvals.delegations.get(agent.delegation.as_str()) else {
        return refuse(PledgeReason::UnknownDelegation);
    };
    if approvals.config().person.as_deref() != Some(agent.person.as_str()) || delegation.person != agent.person {
        return refuse(PledgeReason::UnknownDelegation);
    }
    let issuer = match in_force(shared, &delegation, now) {
        Ok(issuer) => issuer,
        Err(stop) => return refuse_for(facts, stop),
    };
    let Ok(issuer_key) = PublicKey::parse(&issuer.public_line()) else {
        return refuse(PledgeReason::UnknownDelegation);
    };
    if verify_call_agent(call, request.call_sig(), &issuer_key).is_err() {
        return refuse(PledgeReason::Malformed); // the signature does not verify
    }
    // What the entry grants is what the certificate, now verified, fixes: a file alone widens nothing.
    if delegation.salt.is_some() && !grant_is_fixed(&delegation, request.call_sig()) {
        facts.why = Some("the delegation's entry is not what its certificate fixes: it was changed outside pledge");
        tell_changed(shared, &delegation.id, now.unix());
        return refuse(PledgeReason::Unavailable);
    }
    // A service the delegation was issued with, whatever the rating: nobody is asked otherwise.
    if delegation.salt.is_none() || !delegation.is_for(&call.service().host, &call.service().name) {
        if delegation.issue_again() {
            facts.why = Some("the delegation was issued by an earlier pledge: it is for no service");
        }
        tell_other_service(shared, &delegation, now.unix());
        return refuse(PledgeReason::ServiceNotDelegated);
    }
    // After the service binding and before the ceilings, whatever the rating.
    if let Some(reason) = outside_the_narrowing(shared, &delegation, call, facts) {
        return refuse(reason);
    }
    let Some(ceilings) = delegation.ceilings() else {
        // pledge's own stored data is unusable: its fault, not a verdict on the request.
        shared.event(
            "delegation-unusable",
            json!({"delegation": agent.delegation.as_str(), "problem": "its ceilings are not words of the scales"}),
        );
        return refuse(PledgeReason::Unavailable);
    };
    #[cfg(test)]
    approvals.stops.checked.pass();
    approvals.set_agent(hash, agent.delegation.as_str());
    // From here a restriction finds the request among those that wait. One that came before did not: looked at again.
    if let Some(stop) = stopped(shared, agent.delegation.as_str(), None) {
        return refuse_for(facts, stop);
    }
    let _ = approvals.delegations.touch(agent.delegation.as_str(), now.unix());

    // The deadline, by pledge's own clock. The tolerance never extends it.
    if deadline <= now {
        return refuse(PledgeReason::DeadlinePast);
    }
    if deadline.unix() - now.unix() > p_act::limits::MAX_DEADLINE_AHEAD_SECONDS + TOLERANCE_SECONDS {
        return refuse(PledgeReason::DeadlineTooFar);
    }
    // The identifier: used by another request?
    if approvals.answers.used_for(call.id().as_str(), now.unix()).is_some_and(|other| other != hash) {
        return refuse(PledgeReason::CallUsed);
    }

    // 2. The request: signed by a service key that a known host certified,
    // and host and service are the ones the call names.
    let host_key = match shared.services.host_key(&approvals.config(), call.service(), now) {
        HostKey::Is(key) => key,
        HostKey::Unknown => return refuse(PledgeReason::ServiceMismatch),
        HostKey::Differs { own, site } => {
            facts.why = Some("config.json and the site's entry name different keys for this host: neither is used");
            tell_keys_differ(shared, &call.service().host, &own, &site);
            return refuse(PledgeReason::ServiceMismatch);
        }
    };
    if verify_request(request, submit.request_sig(), &host_key).is_err() {
        return refuse(PledgeReason::ServiceMismatch);
    }

    // 3. Every field can be shown as it is.
    // p-act decides whether the call can be shown whole (every field to the formats' limit, all
    // parameters together at most `MAX_PARAMS_SHOWN_CHARS`); the person's name is pledge's to check.
    if let Err(why) = call.showable() {
        eprintln!("pledge: a call cannot be shown: {why}");
        return refuse(PledgeReason::NotShowable);
    }
    if !is_clean(&agent.person) {
        return refuse(PledgeReason::NotShowable);
    }
    facts.shown = Some((call.action().to_owned(), call.params().to_vec(), call.claim().map(str::to_owned)));
    facts.rating = Some(request.rating());

    // 5. The limits.
    let agent_id = agent.delegation.as_str();
    if approvals.muter.lock().is_ok_and(|muter| muter.is_muted(agent_id, u64::try_from(now.unix()).unwrap_or(0))) {
        return refuse(PledgeReason::Muted);
    }
    if approvals.waiting(agent_id, hash) >= approvals.config().max_waiting() {
        return refuse(PledgeReason::Limit);
    }

    // 6. The mode, from the rating and the two ceilings.
    let mode = ceilings.mode(request.rating());
    facts.mode = Some(match mode {
        Mode::Refuse => "refuse",
        Mode::Ask => "ask",
        Mode::Automatic => "automatic",
    });
    let expires = expiry(now.unix(), Some(deadline));
    let reserved = std::cell::Cell::new(false);
    let reserve = || {
        if !reserved.get() {
            reserved.set(approvals.answers.mark_used(call.id().as_str(), hash, expires).is_ok());
        }
        reserved.get()
    };
    match mode {
        Mode::Refuse => refuse(PledgeReason::Ceiling),
        Mode::Automatic => {
            let Some(key) = shared.key_with_purpose("automatic") else { return refuse(PledgeReason::Unavailable) };
            if key.ended {
                facts.why = Some("the automatic approval key has ended: the key holder no longer signs with it");
                return refuse(PledgeReason::Unavailable);
            }
            if shared.broker_state.is_key_blocked(&key.fingerprint) {
                facts.why = Some("the automatic approval key is blocked by the broker: nothing is signed with it");
                return refuse(PledgeReason::Blocked);
            }
            let Ok(carried) = approval_key_blob(shared, &key, "automatic") else {
                return refuse(PledgeReason::Unavailable);
            };
            if !reserve() {
                return refuse(PledgeReason::Unavailable);
            }
            facts.key = Some(("automatic", key.fingerprint.clone()));
            if let Some(stop) = stopped(shared, agent_id, Some(&key.fingerprint)) {
                return refuse_for(facts, stop);
            }
            holder_sign(shared, &key, &carried, request)
                .map_or_else(|| refuse(PledgeReason::Unavailable), Ending::Approved)
        }
        Mode::Ask => {
            let Some(key) = shared.key_with_purpose("confirmed") else { return refuse(PledgeReason::Unavailable) };
            // Nobody is asked for a key that signs nothing.
            if key.ended {
                facts.why = Some("the confirmed approval key has ended: the key holder no longer signs with it");
                return refuse(PledgeReason::Unavailable);
            }
            if shared.broker_state.is_key_blocked(&key.fingerprint) {
                facts.why = Some("the confirmed approval key is blocked by the broker: nothing is signed with it");
                return refuse(PledgeReason::Blocked);
            }
            let Ok(carried) = approval_key_blob(shared, &key, "confirmed") else {
                return refuse(PledgeReason::Unavailable);
            };
            // A request that waits is recorded when it arrives, before it is queued or shown: no record, no dialog.
            if shared.append(received_entry(hash, facts)).is_err() {
                return refuse(PledgeReason::Unavailable);
            }
            let what = description(facts, request);
            let left = |now: Timestamp| Duration::from_secs(u64::try_from(deadline.unix() - now.unix()).unwrap_or(0));
            let is_cancelled = || cancelled.load(Ordering::SeqCst) != 0;
            let mut signed = None;
            let agreed = if key.protection == Protection::Presence {
                // One step: the identifier is used before the key can sign, so a cancelled touch is a decline.
                if !reserve() {
                    return refuse(PledgeReason::Unavailable);
                }
                match one_step(shared, &key, &carried, request, &what, &|| left(shared.now()), &is_cancelled) {
                    OneStep::Signed(armoured) => {
                        signed = Some(armoured);
                        Dialog::Answer(true)
                    }
                    OneStep::Declined => Dialog::Answer(false),
                    OneStep::Expired(why) => {
                        facts.why = why;
                        Dialog::Timeout
                    }
                    OneStep::Cancelled => Dialog::Cancelled,
                    OneStep::PresenceFailed(domain, code) => {
                        // A passing condition: not stored, not a decline, the same bytes may come again.
                        facts.why = Some("the presence check on this machine failed: the request may be sent again");
                        facts.holder = Some((domain, code));
                        return refuse(PledgeReason::PresenceFailed);
                    }
                    OneStep::Failed(why) => {
                        facts.why = Some(why);
                        return refuse(PledgeReason::Unavailable);
                    }
                }
            } else {
                let wait = Wait { timeout: left(shared.now()), cancelled: &is_cancelled };
                shared.dialogs.ask_request(&what, &wait).and_then(|yes| {
                    if !yes {
                        return Dialog::Answer(false);
                    }
                    // The presence check, for this one signature.
                    let wait = Wait { timeout: left(shared.now()), cancelled: &is_cancelled };
                    shared.dialogs.confirm(&format!("sign the approval for the request: {}", call.action()), &wait)
                })
            };
            match agreed {
                Dialog::Answer(true) => {
                    if !reserve() {
                        return refuse(PledgeReason::Unavailable);
                    }
                    facts.key = Some(("confirmed", key.fingerprint.clone()));
                    if let Some(armoured) = signed {
                        return Ending::Approved(armoured);
                    }
                    if let Some(stop) = stopped(shared, agent_id, Some(&key.fingerprint)) {
                        return refuse_for(facts, stop);
                    }
                    holder_sign(shared, &key, &carried, request)
                        .map_or_else(|| refuse(PledgeReason::Unavailable), Ending::Approved)
                }
                Dialog::Answer(false) => {
                    // The person's no stands even if it cannot be written: kept in memory until pledge exits.
                    if !reserve() {
                        approvals.answers.remember_used(call.id().as_str(), hash, expires);
                    }
                    let now = u64::try_from(shared.now().unix()).unwrap_or(0);
                    if approvals.muter.lock().is_ok_and(|mut muter| muter.declined(agent_id, now)) {
                        shared.event("agent-muted", json!({"delegation": agent_id}));
                        shared.dialogs.tell(&format!("the agent {agent_id} was declined {} times within ten minutes: its requests are refused for ten minutes", crate::mute::DECLINES));
                    }
                    Ending::Declined
                }
                Dialog::Timeout => Ending::Expired,
                Dialog::Cancelled => closed(cancelled, refused, released, deadline, facts),
                Dialog::Unavailable => refuse(PledgeReason::Unavailable),
            }
        }
    }
}

/// What was read about the connecting process, as the record holds it: `uid` always, `pid` and
/// `program` when they could be read (the program only if it can be shown as it is).
pub(crate) fn peer_json(seen: &crate::peer::Seen) -> Value {
    let mut peer = json!({"uid": seen.uid, "pid": seen.pid});
    // The kernel gives bytes: the path is written escaped and cut to 200 characters, never left out for what is in it.
    if let Some(program) = seen.program.as_deref() {
        let shown = p_ermit::text::escape_clipped(program, 200);
        peer["program"] = shown.text.into();
        if shown.flagged > 0 {
            peer["escaped"] = true.into();
        }
        if shown.clipped {
            peer["clipped"] = true.into();
        }
    }
    peer
}

fn received_entry(hash: &str, facts: &Facts) -> Value {
    let mut entry = Map::new();
    entry.insert("type".into(), "received".into());
    entry.insert("request_hash".into(), hash.into());
    for (name, value) in [
        ("person", facts.person.clone().map(Value::from)),
        ("delegation", facts.delegation.clone().map(Value::from)),
        ("service", facts.service.as_ref().map(|(host, name)| json!({"host": host, "name": name}))),
        ("call", facts.call.clone().map(Value::from)),
        ("deadline", facts.deadline.map(|d| Value::from(d.to_string()))),
        ("rating", facts.rating.map(|r| json!(RatingWords::of(r)))),
        ("mode", facts.mode.map(Value::from)),
        ("peer", facts.peer.as_ref().map(peer_json)),
        ("via", facts.via_broker.then(|| Value::from("broker"))),
    ] {
        if let Some(value) = value {
            entry.insert(name.into(), value);
        }
    }
    if let Some((action, params, claim)) = &facts.shown {
        entry.insert("action".into(), action.clone().into());
        entry.insert("params".into(), params.clone().into());
        if let Some(claim) = claim {
            entry.insert("claim".into(), claim.clone().into());
        }
    }
    Value::Object(entry)
}

fn entry(hash: &str, ending: &Ending, facts: &Facts) -> Value {
    let mut entry = Map::new();
    entry.insert("type".into(), "request".into());
    let (result, reason) = match ending {
        Ending::Approved(_) => ("approved", None),
        Ending::Declined => ("declined", None),
        Ending::Refused(reason) => ("refused", Some(reason.wire())),
        Ending::Expired => ("expired", None),
        Ending::Cancelled => ("cancelled", None),
        Ending::Released => ("closed", None),
    };
    entry.insert("result".into(), result.into());
    if let Some(reason) = reason {
        entry.insert("reason".into(), reason.into());
    }
    entry.insert("request_hash".into(), hash.into());
    let mut put = |name: &str, value: Option<Value>| {
        if let Some(value) = value {
            entry.insert(name.into(), value);
        }
    };
    put("person", facts.person.clone().map(Value::from));
    put("delegation", facts.delegation.clone().map(Value::from));
    put("agent", facts.agent.clone().map(Value::from));
    put("service", facts.service.as_ref().map(|(host, name)| json!({"host": host, "name": name})));
    put("call", facts.call.clone().map(Value::from));
    put("deadline", facts.deadline.map(|d| Value::from(d.to_string())));
    if let Some((action, params, claim)) = &facts.shown {
        put("action", Some(action.clone().into()));
        put("params", Some(params.clone().into()));
        put("claim", claim.clone().map(Value::from));
    }
    put("rating", facts.rating.map(|r| json!(RatingWords::of(r))));
    put("mode", facts.mode.map(Value::from));
    if let Some((role, fingerprint)) = &facts.key {
        put("key", Some((*role).into()));
        put("key_fingerprint", Some(fingerprint.clone().into()));
    }
    put("peer", facts.peer.as_ref().map(peer_json));
    put("via", facts.via_broker.then(|| Value::from("broker")));
    put("host_text", facts.host_text.map(Value::from));
    put("why", facts.why.map(Value::from));
    put("holder", facts.holder.as_ref().map(|(domain, code)| json!({"domain": domain, "code": code})));
    if let Some((action, of, position)) = &facts.narrowed {
        put("action", Some(action.clone().into()));
        put("narrowed", Some(format!("{of}.{position}").into()));
    }
    Value::Object(entry)
}

impl Ending {
    /// What the store of answers keeps of this ending: a verdict, or nothing.
    fn kept(&self) -> Option<Stored> {
        match self {
            Self::Approved(armoured) => Some(Stored::Approved { approval: STANDARD.encode(armoured) }),
            Self::Declined => Some(Stored::Declined),
            Self::Refused(reason) if is_verdict(*reason) => Some(Stored::Refused { reason: reason.wire().to_owned() }),
            _ => None,
        }
    }
}

/// Records the ending, keeps what is to be kept, and sends the answer. An ending that keeps a verdict lets the request
/// go only after the verdict is kept: the same bytes arriving meanwhile attach and get this ending, and afterwards find
/// it kept. An ending that keeps nothing lets the request go first: the same bytes from then on are a new request.
/// Who submitted the same bytes while the request was closing gets the verdict it keeps; if it keeps none, they are a
/// new request, put into flight under the lock that lets this one go and returned to be processed.
fn finish(shared: &Shared, hash: DocumentHash, mut ending: Ending, mut facts: Facts) -> Option<Taken> {
    let approvals = &shared.approvals;
    let key = hash.to_string();
    // A responder that gets this ending's answer is not also a late one: answered once.
    let answers = !matches!(ending, Ending::Cancelled | Ending::Released);
    let let_go = |kept: bool| {
        let Ok(mut open) = approvals.inflight.lock() else { return (Vec::new(), None) };
        let Some(entry) = open.remove(&key) else { return (Vec::new(), None) };
        let mut responders = entry.responders;
        let mut late = entry.late;
        if answers {
            late.retain(|r| !responders.iter().any(|held| held.id == r.id));
        }
        if kept || late.is_empty() {
            responders.extend(late);
            return (responders, None);
        }
        let again = hold(&mut open, key.clone(), late);
        (responders, Some(again))
    };
    let early = ending.kept().is_none().then(|| let_go(false));
    let now = shared.now().unix();
    #[cfg(test)]
    if matches!(ending, Ending::Approved(_)) {
        approvals.stops.signed.pass();
    }
    approvals.restrict(|| {
        // A signature made while a restriction arrived is thrown away.
        if matches!(ending, Ending::Approved(_))
            && let Some(delegation) = &facts.delegation
            && let Some(stop) = stopped(shared, delegation, facts.key.as_ref().map(|(_, fp)| fp.as_str()))
        {
            ending = refuse_for(&mut facts, stop);
        }
        // No record, no approval.
        if let Err(e) = shared.append(entry(&key, &ending, &facts)) {
            eprintln!("pledge: the record cannot be written, so nothing is signed: {e}");
            if matches!(ending, Ending::Approved(_)) {
                ending = Ending::Refused(PledgeReason::Unavailable);
            }
        }
    });
    if let Some(stored) = ending.kept() {
        let expires = expiry(now, facts.deadline);
        if expires > now
            && let Err(e) = approvals.answers.keep(&key, stored, expires)
        {
            eprintln!("pledge: the answer could not be stored, it is kept until pledge exits: {e}");
            shared.event("answers-unwritable", json!({"request_hash": key}));
        }
    }
    let (responders, again) = early.unwrap_or_else(|| let_go(ending.kept().is_some()));
    let outcome = match ending {
        Ending::Approved(armoured) => match Approved::new(&armoured, None) {
            Ok(approved) => Outcome::Approved(approved),
            Err(_) => Outcome::Refused(Refused::Pledge(PledgeReason::Unavailable)),
        },
        Ending::Declined => Outcome::Declined,
        Ending::Refused(reason) => Outcome::Refused(Refused::Pledge(reason)),
        Ending::Expired => Outcome::Expired(By::Pledge),
        Ending::Cancelled | Ending::Released => {
            #[cfg(test)]
            approvals.stops.ended.fetch_add(1, Ordering::SeqCst);
            return again;
        }
    };
    let answer = answer_for(hash, outcome);
    for responder in responders {
        (responder.send)(&answer);
    }
    #[cfg(test)]
    approvals.stops.ended.fetch_add(1, Ordering::SeqCst);
    again
}
