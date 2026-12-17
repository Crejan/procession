//! What a service does with a call, in the order of `SPEC.md`, "What the service does with a call". No HTTP here: the call
//! arrives parsed out of its tool call (the MCP layer), the answer goes back as an [`Outcome`].
//!
//! The service holds no rule about who may what. It checks what is its to check, signs requests with a key of its own, and
//! acts only on an approval it has verified itself. **What a service is and what an approved call does are the service's**,
//! given through [`Actions`]: its name, which actions it has and whether their output can carry text that is not its own,
//! the class of its arguments, how a call's parameters are rated, and what an approved and verified call does.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use crate::exchange::{Outcome as Answered, Submit};
use crate::limits::{
    CLEARANCE_VALID_SECONDS, CLOCK_TOLERANCE_SECONDS as SKEW_SECS, MAX_CALL_BYTES as CALL_MAX,
    MAX_DEADLINE_AHEAD_SECONDS as MAX_AHEAD_SECS,
};
use crate::rating::Rating;
use crate::service::catalogue::{Patterns, ToolSpec};
use crate::service::outcome::{self, Outcome, Why};
use crate::service::pledge::{PledgeLink, Waited};
use crate::service::store::{StoreError, UsedStore};
use crate::sign::{
    ApprovalKind, ApprovalTrust, PublicKey, SignError, Signer, sign_request, signature_agent, signature_from_base64,
    signature_person, verify_approval, verify_clearance,
};
use crate::{Call, Document, Request, Timestamp};

/// A signature is at most 4 KiB (p-act has no limit of its own for it yet); a call's limit is p-act's.
const SIG_MAX: usize = 4 * 1024;

/// What the service knows of an action of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Found {
    /// Whether the action takes any parameter at all.
    pub takes_params: bool,
    /// Whether its output can carry text that is not the service's (signed in the request with the rating).
    pub host_text: bool,
}

/// What was approved, as the request said it: the rating and whether the output may carry text from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Approved {
    pub rating: Rating,
    pub host_text: bool,
}

/// Who a call is for, as the agent's certificate says: the person it was made for and the groups of its delegation.
/// Built by the core from the certificate inside the call's signature, with `sign::signature_agent` (the one reader of an
/// agent's certificate); if that cannot be read the call ends before anybody is asked (`refused`/`invalid`, exact
/// `agent-certificate:<why>`).
///
/// **What a service may believe of it:**
/// - at [`Actions::rate`] both are **a claim**: nothing about the call's signature has been verified yet. A service may still
///   rate by them, because the request it signs carries the same certificate, the approval is over that request, and
///   [`Actions::perform`] runs only after the approval is verified.
/// - at [`Actions::perform`] **the person is verified**: the approval is over the request, by the person's own approval
///   keys, and the request names this call.
/// - **the groups are the delegation's own word.** They are true membership only under a verified clearance of stage 3.
///   Under `Approver::Local` and in stage 2 they are what the person's own pledge wrote into the delegation, and **a service
///   must not grant anything by them**: they say what the person narrowed the agent to, not what the person may do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    person: String,
    groups: Vec<String>,
}

impl Caller {
    /// A caller (for the core, and for a service's tests that call its rules directly).
    #[must_use]
    pub fn new(person: impl Into<String>, groups: Vec<String>) -> Caller {
        Caller { person: person.into(), groups }
    }

    /// The person the agent acts for: a claim at `rate`, verified at `perform`.
    #[must_use]
    pub fn person(&self) -> &str {
        &self.person
    }

    /// The groups of the agent's delegation, sorted, without duplicates: a claim, and never a ground to grant anything.
    #[must_use]
    pub fn groups(&self) -> &[String] {
        &self.groups
    }
}

/// Why a service's rule refuses a call at [`Actions::rate`]: the class the agent is told, and the words for the log. The core
/// maps them to `refused` with that class: [`Rejected::Invalid`] is `invalid`, exact `params-not-accepted:<words>`;
/// [`Rejected::NotAllowed`] is `not-allowed` and [`Rejected::TryLater`] is `try-later`, exact `service-rule:<words>`.
///
/// **The rule for a refusal's words:** `rate` runs for a caller nobody has verified (the call's signature is checked by
/// pledge, not by the service, and the approval has not been asked yet), so **what a refusal reveals must be information that
/// the service rates `open`**: the words go to the service's log and no further, but a rule that refuses by a secret is a
/// service that tells a stranger the secret by whether it refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rejected {
    /// The call itself is wrong: its parameters are not ones this action takes.
    Invalid(String),
    /// The service's own rule does not allow it for this caller.
    NotAllowed(String),
    /// Not now: ask again later.
    TryLater(String),
}

/// What a service is, and what it does for an approved call. Blocking: no runtime.
///
/// **One trait holds the catalogue and the actions**, so that they cannot disagree: [`Actions::catalogue`] is the only
/// source of what the tools are, and what the core needs to know of an action ([`Actions::find`]) and the listing the
/// model's signer reads ([`Actions::listing`]) are derived from it. What a service must still write is its rules, which
/// are code: how arguments are judged, how a call rates, what an approved call does.
pub trait Actions: Send + Sync {
    /// The service's name in a call (`service.name`; the principal is `<name>@<host>`), and its server name in MCP.
    fn name(&self) -> &str;

    /// The tools of this service, now: the only source of what they are. Each passes [`ToolSpec::check`]
    /// ([`Actions::check_catalogue`] says so, and [`Service::open`] asks it at a service's start).
    fn catalogue(&self) -> &[ToolSpec];

    /// What `initialize` tells an agent, in words: one text, the service's own.
    fn instructions(&self) -> &str;

    /// The action `action` (the call's words), if the catalogue has it. Derived from [`Actions::catalogue`]: there is
    /// nothing to keep in step.
    ///
    /// **Outside the slot, like `arguments_ok`**: it looks at nothing but its arguments (the catalogue), no I/O at all.
    fn find(&self, action: &str) -> Option<Found> {
        self.catalogue()
            .iter()
            .find(|tool| tool.action == action)
            .map(|tool| Found { takes_params: tool.takes_params(), host_text: tool.host_text })
    }

    /// The `tools` of a `tools/list` result, from the catalogue.
    fn listing(&self) -> Vec<serde_json::Value> {
        crate::service::catalogue::listing(self.catalogue())
    }

    /// Whether the catalogue is one `pact` would offer whole: every tool passes [`ToolSpec::check`] and no two are one
    /// action. For a service's start.
    ///
    /// # Errors
    /// The first problem, in words.
    fn check_catalogue(&self) -> Result<(), String> {
        crate::service::catalogue::check_catalogue(self.catalogue())
    }

    /// Whether these parameters are of the class the service accepts **for this action** (their number, their characters):
    /// said once for all of them, before any is looked at. A service whose actions all take the same class ignores `action`.
    /// The core has held each parameter to its catalogue pattern before this is asked ([`crate::service::ParamSpec`]); what
    /// is left here is what a pattern cannot say, and the number of the parameters.
    ///
    /// **A rule for every service: `find` and `arguments_ok` do no I/O at all**, not even the local metadata `rate` may read:
    /// they run before the call has a slot (the core bounds only what is inside it), so they look at nothing but their
    /// arguments.
    fn arguments_ok(&self, action: &str, params: &[String]) -> bool;

    /// How the call's parameters rate (the rating the request is signed with, which only the person's approval may
    /// let through). `Err` is why the call is refused: the class and the words ([`Rejected`]).
    ///
    /// **A rule for every service: `rate` waits on nothing outside the process**: no subprocess, no network, no adapter; memory
    /// or a bounded local read (metadata of the local file system, `stat`, `readlink` and `canonicalize`, is allowed). It runs for every call before anybody is asked and again before anything is performed, for a
    /// caller nobody has verified: a `rate` that waits is a way for a stranger to hold the service. What it does not know it
    /// rates as the tool's worst case ([`ToolSpec::rating`]), never as something milder.
    ///
    /// # Errors
    /// The class and the words.
    fn rate(&self, caller: &Caller, action: &str, params: &[String]) -> Result<Rating, Rejected>;

    /// What an approved and verified call does: how it ended for the agent, and the exact code for the log. `call_id` is the
    /// call's identifier and `until` its deadline (seconds since the epoch).
    fn perform(
        &self,
        caller: &Caller,
        approved: Approved,
        call_id: &str,
        until: i64,
        action: &str,
        params: &[String],
    ) -> (Outcome, String);
}

/// Whose approval the service accepts, with the keys read (stage 1: one person, their two approval keys listed directly,
/// no clearance): what [`Service::open`] makes of the checked [`crate::service::Settings`]. A service that builds its parts
/// itself (a test) gives this to [`Service::new`].
pub struct Trust {
    /// `service.host` of the calls this service takes.
    pub host: String,
    /// The one person whose approvals count.
    pub person: String,
    pub confirmed: PublicKey,
    pub automatic: PublicKey,
    /// How many calls may be rated, waiting or performed at once: every call is inside a slot from before its first `rate`
    /// to the end of its thread; past this the answer is busy.
    pub max_waiting: usize,
}

/// The tool call as the MCP layer parsed it.
#[derive(Debug)]
pub struct ToolCall<'a> {
    pub name: &'a str,
    pub params: &'a [String],
    pub claim: Option<&'a str>,
    /// `_meta."procession/call"`, base64 of the call's bytes.
    pub call: &'a str,
    /// `_meta."procession/call_sig"`, base64 of the armoured signature.
    pub call_sig: &'a str,
}

/// What came of a tool call.
#[derive(Debug, PartialEq, Eq)]
pub enum Handled {
    /// The agent is told this.
    Outcome { outcome: Outcome, id: String },
    /// Too many calls wait: a transport decision, no outcome (HTTP 503).
    Busy,
    /// The agent went away: nobody to tell.
    Cancelled,
    /// The tool call itself is malformed (a signer bug): a JSON-RPC error.
    BadParams(&'static str),
}

/// What a waiting call has reached, for the stream the agent reads. Only
/// acceptance: there is no notice of a request's progress (the designer's
/// decision); the stream is a head and keepalive comments until the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    /// The first checks passed and there is a place to wait: from here the call is going to be decided.
    Accepted,
}

/// What the service reads the time by.
pub type Clock = Box<dyn Fn() -> Timestamp + Send + Sync>;

/// Whose approvals count, and what must stand behind them: one service is set up for exactly one.
enum Verifier {
    /// Stage 1: one person's two approval keys, listed directly. No clearance.
    Local { person: String, confirmed: PublicKey, automatic: PublicKey },
    /// Stage 2: the approvals CA's key stands behind the approval key (certified for `<person>:confirmed` or `:automatic`, the
    /// person the call's certificate names) and behind the broker's clearance.
    #[cfg_attr(not(feature = "service-broker"), allow(dead_code))]
    Site(PublicKey),
}

/// Where a request goes and an answer comes from: one way, by configuration.
enum Door {
    Pledge(PledgeLink),
    #[cfg(feature = "service-broker")]
    Broker(crate::service::broker_link::BrokerLink),
}

impl Door {
    fn submit_and_wait(
        &self,
        submit: &Submit,
        deadline: Timestamp,
        cancel: &AtomicBool,
        note: &dyn Fn(&str),
        now: &dyn Fn() -> i64,
    ) -> Waited {
        match self {
            Door::Pledge(link) => link.submit_and_wait(submit, deadline, cancel, note, now),
            #[cfg(feature = "service-broker")]
            Door::Broker(link) => link.submit_and_wait(submit, deadline, cancel, note, now),
        }
    }
}

/// The service.
pub struct Service<A: Actions> {
    host: String,
    max_waiting: usize,
    verifier: Verifier,
    signer: Signer,
    store: UsedStore,
    door: Door,
    /// What the service is and what an approved call does (its own). Public because it is the service's own part: a
    /// service reads and (in its tests) replaces what it keeps there.
    pub actions: A,
    /// The catalogue's patterns, compiled.
    patterns: Patterns,
    /// One line per call, with the exact code. Never shown to an agent.
    log: Box<dyn Fn(&str) + Send + Sync>,
    waiting: AtomicUsize,
    /// The clock the deadlines are read by: the real one, unless a test sets another (`with_clock`).
    clock: Clock,
}

struct Slot<'a>(&'a AtomicUsize);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// An end of the call's handling: what the agent is told, the exact code for the log.
type Ended = (Outcome, String);

fn invalid(exact: impl Into<String>) -> Ended {
    (Outcome::Refused(Why::Invalid), exact.into())
}

/// The end of a call that a service's rule refused.
fn rejected(why: Rejected) -> Ended {
    match why {
        Rejected::Invalid(words) => invalid(format!("params-not-accepted:{words}")),
        Rejected::NotAllowed(words) => (Outcome::Refused(Why::NotAllowed), format!("service-rule:{words}")),
        Rejected::TryLater(words) => (Outcome::Refused(Why::TryLater), format!("service-rule:{words}")),
    }
}

fn unavailable(exact: impl Into<String>) -> Ended {
    (Outcome::Unavailable, exact.into())
}

fn real_now() -> Timestamp {
    Timestamp::now().unwrap_or_else(|| Timestamp::from_unix(0).expect("the epoch"))
}

impl<A: Actions> Service<A> {
    #[must_use]
    pub fn new(
        settings: Trust,
        signer: Signer,
        store: UsedStore,
        pledge: PledgeLink,
        actions: A,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Self {
        let Trust { host, person, confirmed, automatic, max_waiting } = settings;
        Self::assemble(
            host,
            max_waiting,
            Verifier::Local { person, confirmed, automatic },
            signer,
            store,
            Door::Pledge(pledge),
            actions,
            log,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        host: String,
        max_waiting: usize,
        verifier: Verifier,
        signer: Signer,
        store: UsedStore,
        door: Door,
        actions: A,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Self {
        Self {
            host,
            max_waiting,
            verifier,
            signer,
            store,
            door,
            actions,
            patterns: Patterns::default(),
            log,
            waiting: AtomicUsize::new(0),
            clock: Box::new(real_now),
        }
    }

    /// The same service sending through `link` (tests: a link over another wire and other times). Only a service set up for
    /// the broker has one.
    #[cfg(feature = "service-broker")]
    #[doc(hidden)]
    #[must_use]
    pub fn with_broker_link(mut self, link: crate::service::broker_link::BrokerLink) -> Self {
        assert!(matches!(self.door, Door::Broker(_)), "only a service set up for the broker has a broker link");
        self.door = Door::Broker(link);
        self
    }

    /// The door to pledge, for a service set up for one person on this machine; `None` for one set up for the broker.
    #[must_use]
    pub fn pledge(&self) -> Option<&PledgeLink> {
        match &self.door {
            Door::Pledge(link) => Some(link),
            #[cfg(feature = "service-broker")]
            Door::Broker(_) => None,
        }
    }

    /// The service the checked `settings` describe: the service's key and certificate, the two approval keys read, the
    /// directory of identifiers made (mode 0700) and its old entries purged, and the door to pledge.
    ///
    /// # Errors
    /// A catalogue that does not pass [`Actions::check_catalogue`] (a pattern the engine refuses among it); else what is
    /// missing or wrong, in words that name the path.
    pub fn open(
        settings: &crate::service::Settings,
        actions: A,
        log: Box<dyn Fn(&str) + Send + Sync>,
    ) -> Result<Self, String> {
        actions.check_catalogue()?;
        let key = |path: &std::path::Path| PublicKey::read(path).map_err(|e| format!("{}: {e}", path.display()));
        let signer = Signer::certified(settings.service_key())
            .map_err(|e| format!("{}: {e}", settings.service_key().display()))?;
        let store = UsedStore::new(settings.used_dir());
        store.ensure().map_err(|e| format!("{}: {e}", settings.used_dir().display()))?;
        if let Some(now) = Timestamp::now() {
            store.purge(now);
        }
        let (verifier, door) = match settings.approver() {
            crate::service::Approver::Local(local) => (
                Verifier::Local {
                    person: local.person().to_owned(),
                    confirmed: key(local.confirmed_key())?,
                    automatic: key(local.automatic_key())?,
                },
                Door::Pledge(PledgeLink { socket: local.pledge_socket().to_path_buf(), uid: local.pledge_uid() }),
            ),
            #[cfg(feature = "service-broker")]
            crate::service::Approver::Broker(broker) => (
                Verifier::Site(broker.site_ca().clone()),
                Door::Broker(
                    crate::service::broker_link::BrokerLink::new(broker).map_err(|e| format!("tls_root: {e}"))?,
                ),
            ),
            #[cfg(not(feature = "service-broker"))]
            crate::service::Approver::Broker(_) => {
                return Err("the broker as approver needs the feature service-broker".into());
            }
        };
        Ok(Self::assemble(
            settings.host().to_owned(),
            settings.max_waiting(),
            verifier,
            signer,
            store,
            door,
            actions,
            log,
        ))
    }

    /// The same service reading the time from `clock` (tests: a fixed or an injected one; nothing else sets it).
    #[must_use]
    pub fn with_clock(mut self, clock: Clock) -> Self {
        self.clock = clock;
        self
    }

    fn now(&self) -> Timestamp {
        (self.clock)()
    }

    /// A line for the service's own log from the transport it runs under (a listener that cannot keep its certificate, say):
    /// not about a call, so no call id. The words are the transport's and never hold what a client sent.
    pub fn note(&self, text: &str) {
        (self.log)(text);
    }

    /// `service.host` of the calls this service takes.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// How many calls wait now.
    #[must_use]
    pub fn waiting(&self) -> usize {
        self.waiting.load(Ordering::SeqCst)
    }

    /// Handles one tool call to its end. `cancel` is set when the agent's
    /// connection goes away.
    pub fn handle(&self, tool: &ToolCall<'_>, cancel: &AtomicBool) -> Handled {
        self.handle_with(tool, cancel, &|_| {})
    }

    /// As [`Service::handle`], telling `events` what the call has reached.
    pub fn handle_with(&self, tool: &ToolCall<'_>, cancel: &AtomicBool, events: &dyn Fn(Event)) -> Handled {
        let Ok(call_bytes) = STANDARD.decode(tool.call) else {
            return Handled::BadParams("procession/call is not base64");
        };
        if call_bytes.len() > CALL_MAX || tool.call_sig.len() > SIG_MAX * 4 / 3 + 4 {
            return Handled::BadParams("the call or its signature is too large");
        }
        let Ok(armoured) = signature_from_base64(tool.call_sig) else {
            return Handled::BadParams("procession/call_sig is not an armoured signature");
        };
        // From here the call parses or it is refused as invalid; its identifier is known only if it parses.
        let call = match Call::parse(call_bytes) {
            Ok(call) => call,
            Err(error) => {
                let exact = format!("malformed:{error}");
                (self.log)(&format!(
                    "call id=- outcome=refused/invalid exact={}",
                    crate::service::audit::quote(&exact)
                ));
                return Handled::Outcome { outcome: Outcome::Refused(Why::Invalid), id: String::new() };
            }
        };
        let id = call.id().as_str().to_string();
        let (outcome, exact, hash) = match self.decide(tool, &call, &armoured, cancel, events) {
            Ok(done) => done,
            Err(Stop::Busy) => return Handled::Busy,
            Err(Stop::Cancelled(hash)) => {
                (self.log)(&format!("call id={id} hash={hash} outcome=cancelled"));
                return Handled::Cancelled;
            }
            Err(Stop::Ended(outcome, exact, hash)) => (outcome, exact, hash),
        };
        let person = signature_person(&armoured).unwrap_or_else(|_| "-".into());
        (self.log)(&format!(
            "call id={id} hash={} person={} action={} outcome={}{} exact={}",
            if hash.is_empty() { "-" } else { &hash },
            crate::service::audit::quote(&person),
            crate::service::audit::quote(call.action()),
            outcome.word(),
            outcome.reason().map_or(String::new(), |r| format!("/{r}")),
            crate::service::audit::quote(&exact),
        ));
        Handled::Outcome { outcome, id }
    }

    /// Steps 1 to 5 of the SPEC. `Ok` carries the end of a call that was asked
    /// about; an `Err(Stop::Ended)` is a call that ended before or without that.
    fn decide(
        &self,
        tool: &ToolCall<'_>,
        call: &Call,
        armoured: &str,
        cancel: &AtomicBool,
        events: &dyn Fn(Event),
    ) -> Result<(Outcome, String, String), Stop> {
        let early = |(outcome, exact): Ended| Stop::Ended(outcome, exact, String::new());
        // 1. The call names this host and this service, has not ended, names a verb of the table
        //    with arguments the verb accepts, and the tool call says what the call says.
        if call.service().host != self.host || call.service().name != self.actions.name() {
            return Err(early(invalid("wrong-service")));
        }
        let (at, deadline) = (self.now(), call.deadline());
        if deadline.unix() <= at.unix() {
            return Err(early(invalid("deadline-past")));
        }
        if deadline.unix() - at.unix() > MAX_AHEAD_SECS + SKEW_SECS {
            return Err(early(invalid("deadline-too-far")));
        }
        let Some(found) = self.actions.find(call.action()) else {
            return Err(early(invalid("unknown-action")));
        };
        // Each parameter against its catalogue pattern, as a whole, before the service's own rules see any of them.
        if let Some(tool) = self.actions.catalogue().iter().find(|tool| tool.action == call.action()) {
            match self.patterns.hold(tool, call.params()) {
                Ok(true) => {}
                Ok(false) => return Err(early(invalid("params-not-accepted"))),
                Err(why) => return Err(early(unavailable(format!("catalogue-pattern:{why}")))),
            }
        }
        if !self.actions.arguments_ok(call.action(), call.params())
            || (!found.takes_params && !call.params().is_empty())
        {
            return Err(early(invalid("params-not-accepted")));
        }
        if tool.name != call.action().replace(' ', "_") || tool.params != call.params() || tool.claim != call.claim() {
            return Err(early(invalid("mismatch")));
        }
        // Whether it can be shown (every field whole, all parameters together at most 2000 characters) is
        // decided here, before anybody is asked; pledge checks again and is the authority.
        call.showable().map_err(|e| early(invalid(format!("not-showable:{e}"))))?;
        // 2. Who the call is for, as the agent's certificate says (the one reader of it); if it cannot be read, nobody is asked.
        let agent = signature_agent(armoured).map_err(|e| early(invalid(format!("agent-certificate:{e}"))))?;
        let caller = Caller::new(agent.person, agent.groups);
        // A place, **before the service's own code is called for this call**: everything it does for a call (rate, the wait,
        // the re-rate, perform) happens inside a slot, so that the core bounds the threads and a service's good behaviour is
        // not the bound. Past `max_waiting` the answer is busy, before anything is rated. A thread stuck in `rate` keeps its
        // slot.
        if self.waiting.fetch_add(1, Ordering::SeqCst) >= self.max_waiting {
            self.waiting.fetch_sub(1, Ordering::SeqCst);
            return Err(Stop::Busy);
        }
        let _slot = Slot(&self.waiting);
        // Rate the call, and sign a request with the service's own key.
        let rating = self.actions.rate(&caller, call.action(), call.params()).map_err(|e| early(rejected(e)))?;
        // The request says whether the verb's output can carry text that is not the service's, signed with the rating.
        let request = Request::compose(call, armoured, rating, found.host_text)
            .map_err(|e| early(unavailable(format!("compose:{e}"))))?;
        let request_sig = sign_request(&self.signer, &request).map_err(|e| early(unavailable(format!("sign:{e}"))))?;
        let hash = request.hash().to_string();
        let ended = |(outcome, exact): Ended| Stop::Ended(outcome, exact, hash.clone());
        // The identifier is taken **before** anything is sent.
        events(Event::Accepted);
        match self.store.record(call.id(), deadline) {
            Ok(()) => {}
            Err(StoreError::Used) => return Err(ended(invalid("call-used"))),
            Err(StoreError::Io(why)) => return Err(ended(unavailable(format!("store:{why}")))),
        }
        // 3. Send it to pledge and wait until the deadline.
        let submit =
            Submit::new(request.clone(), &request_sig).map_err(|e| ended(unavailable(format!("submit:{e}"))))?;
        let note = |text: &str| {
            (self.log)(&format!(
                "call id={} hash={hash} note={}",
                call.id().as_str(),
                crate::service::audit::quote(text)
            ))
        };
        let approval = match self.door.submit_and_wait(&submit, deadline, cancel, &note, &|| self.now().unix()) {
            Waited::Cancelled => return Err(Stop::Cancelled(hash.clone())),
            Waited::Deadline => return Err(ended((Outcome::Expired, "deadline".into()))),
            Waited::Broken(why) => return Err(ended(unavailable(format!("no-route:{why}")))),
            Waited::Ended(outcome, exact) => return Err(ended((outcome, exact))),
            Waited::Answer(Answered::Declined) => return Err(ended((Outcome::Declined, "declined".into()))),
            Waited::Answer(Answered::Expired(by)) => {
                return Err(ended((Outcome::Expired, format!("expired-by-{}", by.wire()))));
            }
            Waited::Answer(Answered::Refused(refused)) => {
                let (outcome, exact) = outcome::refusal(refused);
                return Err(ended((outcome, exact)));
            }
            Waited::Answer(Answered::Approved(approved)) => approved,
            Waited::Answer(Answered::Unknown) => unreachable!("an unknown result is not an answer"),
        };
        // 4. Before it runs: the approval is over exactly this request, by the person the call's
        //    delegation names, with the confirmed key if the rating is at the top of any scale.
        let kind = self.verify(&request, &approval).map_err(&ended)?;
        // ... the deadline has not passed by our own clock, and nothing was run for this identifier
        //     (it was taken at submit: this handler is the only one that got this far).
        if self.now().unix() >= deadline.unix() {
            return Err(ended((Outcome::Expired, "approval-after-deadline".into())));
        }
        if cancel.load(Ordering::SeqCst) {
            return Err(Stop::Cancelled(hash.clone()));
        }
        // 5. Rate again **immediately before** performing, with the same caller: what the service knows may have changed while
        //    a person was being asked (a table, a limit, the state of the host). If it rates above what was approved, or its
        //    rule now rejects, nothing is performed: `refused`/`try-later`, exact `rating-rose` or the rejection's own code.
        match self.actions.rate(&caller, call.action(), call.params()) {
            Ok(now) if now.within(request.rating()) => {}
            Ok(_) => return Err(ended((Outcome::Refused(Why::TryLater), "rating-rose".into()))),
            Err(why) => return Err(ended((Outcome::Refused(Why::TryLater), rejected(why).1))),
        }
        // Run the dispatcher, refusing above what was approved.
        // What was approved is what the request said: the rating and whether the output may carry host text.
        let approved = Approved { rating: request.rating(), host_text: request.host_text() };
        let (outcome, exact) =
            self.actions.perform(&caller, approved, call.id().as_str(), deadline.unix(), call.action(), call.params());
        Ok((outcome, format!("{exact} approval={}", ApprovalKindWord(kind)), hash.clone()))
    }

    fn verify(&self, request: &Request, approved: &crate::exchange::Approved) -> Result<ApprovalKind, Ended> {
        let approval = approved.approval();
        let refused = |e: SignError| match e {
            SignError::AutomaticNotAcceptable => unavailable("approval-invalid:automatic-at-the-top"),
            SignError::ApprovalForAnotherPerson => unavailable("approval-invalid:person-mismatch"),
            other => unavailable(format!("approval-invalid:{other}")),
        };
        match &self.verifier {
            Verifier::Local { person, confirmed, automatic } => {
                // The person is passed to p-act, which refuses a request whose call belongs to another.
                let trust = ApprovalTrust::PersonKeys { person, confirmed, automatic };
                verify_approval(request, approval, trust).map_err(refused)
            }
            Verifier::Site(site_ca) => {
                // The key is the approvals CA's for `<person>:confirmed` or `:automatic`, the person the call's certificate names.
                let kind = verify_approval(request, approval, ApprovalTrust::SiteCa(site_ca)).map_err(refused)?;
                // And the broker's clearance over exactly this request and this approval, fresh.
                let Some(cleared) = &approved.clearance else {
                    return Err(unavailable("approval-invalid:clearance-missing"));
                };
                let clearance = &cleared.clearance;
                verify_clearance(clearance, cleared.clearance_sig(), site_ca, approval)
                    .map_err(|e| unavailable(format!("approval-invalid:clearance:{e}")))?;
                if !clearance.covers(request) {
                    return Err(unavailable("approval-invalid:clearance-for-another-request"));
                }
                // Accepted while it is at most 60 s old; one dated up to 60 s ahead is the tolerated clock difference.
                let age = self.now().unix() - clearance.at().unix();
                if age > CLEARANCE_VALID_SECONDS {
                    return Err(unavailable("approval-invalid:clearance-stale"));
                }
                if -age > SKEW_SECS {
                    return Err(unavailable("approval-invalid:clearance-ahead"));
                }
                Ok(kind)
            }
        }
    }
}

struct ApprovalKindWord(ApprovalKind);

impl std::fmt::Display for ApprovalKindWord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self.0 {
            ApprovalKind::Confirmed => "confirmed",
            ApprovalKind::Automatic => "automatic",
        })
    }
}

enum Stop {
    Busy,
    Cancelled(String),
    Ended(Outcome, String, String),
}
