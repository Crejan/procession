//! pledge's connection to the broker (`doc/approval-connections.md`, section 5; `adr/broker-link-on-a-thread.md`).
//!
//! A dedicated thread with blocking rustls and no runtime. One thread owns the stream: every 50 ms it writes
//! what the outgoing channel holds and reads with a 50 ms timeout, so that no other thread ever touches the
//! stream. The **session** (what is said, in what order, and what it does) is a state machine over p-act's
//! message types, independent of the transport; the **transport** is TLS 1.3 over any `Read + Write` with
//! timeouts. A supervisor reconnects with a delay of 1 s, doubled to 60 s, with jitter; every connection
//! signs in anew and nothing carries over.
//!
//! What this program never does with what the broker says: act on a standing that does not verify as
//! `broker` against the approvals CA, is not for this person, is not for this connection (its nonce) or is not newer
//! (`n`); accept a certificate the CA did not sign for its own key; use a service's entry it has not verified itself
//! (`known_services.rs`); or treat a request as anything but a request to check.
//!
//! A write that fails decides nothing yet: the broker may have said `blocked`, sent a standing or a `cancel` and closed.
//! What it sent is read and acted on as ever, and only where nothing more comes is the connection lost.

use std::collections::HashMap;
use std::io;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use p_act::Document;
use p_act::broker::{
    ClientRelease, ConnectionDocument, FromPledge, NotReadyReason, NotRegisteredReason, Secret32, Signed, Standing,
    ToPledge,
};
use p_act::exchange::{Answer, ClearancePolicy, ExchangeError, Message, PledgeReason};
use p_act::limits::{PING_INTERVAL_SECONDS, SIGNIN_SECONDS};
use p_act::sign::{Fingerprint, Namespace, PublicKey};
use serde_json::json;

use crate::approvals::Responder;
use crate::broker_state::{Applied, Changes, CrlTaken, Withdrawal};
use crate::setup_client::pin_notice;
use crate::shared::Shared;
use crate::version;

/// How often the link thread looks at its outgoing channel and its timers.
pub const TICK: Duration = Duration::from_millis(50);
/// A registration that gets no answer in this long is `unavailable`.
pub const REGISTER_WAIT: Duration = Duration::from_secs(10);
/// A withdrawal the broker has not stored is sent again at most this often on a standing connection.
pub const RESEND_WITHDRAWALS: Duration = Duration::from_secs(60);

// ---------------------------------------------------------------------------
// The transport
// ---------------------------------------------------------------------------

// The stream with its two timeouts and the TLS client configuration are the shared ones of `p_act::broker_tls` (TLS 1.3 only,
// the `ring` provider, the site's TLS root as the only anchor, no client certificate).
pub use p_act::broker_tls::{TlsLines, Wire, client_config, client_config_with_crl};

/// What the session needs of a connection.
pub trait Transport {
    /// The 32 bytes both ends export from this connection (RFC 5705, `TLS_EXPORTER_LABEL`, no context).
    ///
    /// # Errors
    ///
    /// If the connection cannot export (it must be TLS 1.3 and finished).
    fn binding(&mut self) -> io::Result<Secret32>;
    /// Writes one line (with its `\n`).
    ///
    /// # Errors
    ///
    /// If the connection fails.
    fn write_line(&mut self, line: &[u8]) -> io::Result<()>;
    /// The next complete line, waiting at most `wait`; `Ok(None)` if none came yet.
    ///
    /// # Errors
    ///
    /// If the connection ended or failed, or a line was too long.
    fn read_line(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>>;
}

/// How long a write to the broker may wait.
const WRITE_WITHIN: Duration = Duration::from_secs(10);

/// The shared TLS connection of `p_act::broker_tls` is the transport: its exporter is the sign-in binding, its lines are
/// the exchange's framing.
impl<W: Wire + 'static> Transport for TlsLines<W> {
    fn binding(&mut self) -> io::Result<Secret32> {
        self.export_binding()
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        TlsLines::write_line(self, line, WRITE_WITHIN)
    }

    fn read_line(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>> {
        TlsLines::read_line(self, wait)
    }
}

// ---------------------------------------------------------------------------
// The handle other threads use
// ---------------------------------------------------------------------------

/// A registration the broker did not take.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegisterError {
    /// No connection, no answer, or the broker said `unavailable`: try again.
    Unavailable,
    /// `not-registered` with this reason (a code of the closed list).
    Refused(&'static str),
}

#[derive(Debug)]
enum Registration {
    Registered,
    NotRegistered(NotRegisteredReason),
}

/// Why a connection could not be made or ended: the closed list `pledge status` shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkFailure {
    /// No connection to the broker's address.
    Unreachable,
    /// The TLS handshake failed: a certificate the TLS root does not vouch for, or not for that name.
    Tls,
    /// The broker did not accept the sign-in.
    SigninRefused,
    /// The broker refused the sign-in, or closed a link that was up: the key or the person is blocked.
    SigninBlocked,
    /// Another program signed in with this key.
    Superseded,
    /// Nothing was received for [`SILENCE`].
    Silent,
    /// The broker said something that is not allowed here, or the sign-in did not finish.
    Protocol,
    /// The connection was lost.
    Lost,
}

impl LinkFailure {
    /// The code as it is shown.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Unreachable => "unreachable",
            Self::Tls => "tls",
            Self::SigninRefused => "signin-refused",
            Self::SigninBlocked => "signin-blocked",
            Self::Superseded => "superseded",
            Self::Silent => "silent",
            Self::Protocol => "protocol",
            Self::Lost => "lost",
        }
    }

    fn of_connect(error: &io::Error) -> Self {
        // rustls's errors are `InvalidData`; what the operating system says is not.
        if error.kind() == io::ErrorKind::InvalidData { Self::Tls } else { Self::Unreachable }
    }

    fn of_end(end: &End) -> Option<Self> {
        match end {
            End::Io(_) => Some(Self::Lost),
            End::Protocol(_) => Some(Self::Protocol),
            End::Blocked => Some(Self::SigninBlocked),
            End::SignIn => Some(Self::SigninRefused),
            End::Superseded => Some(Self::Superseded),
            End::Silent => Some(Self::Silent),
            End::Stopped => None,
        }
    }
}

/// The connection as `pledge status` shows it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkStatus {
    /// Signed in on the current connection.
    pub connected: bool,
    /// Since when it is as `connected` says (Unix time); `None` until the link is started.
    pub since: Option<i64>,
    /// The last failure and when it was (Unix time).
    pub last_failure: Option<(LinkFailure, i64)>,
}

/// What the rest of pledge sees of the connection.
pub struct BrokerLink {
    status: Mutex<LinkStatus>,
    out: Mutex<Sender<Vec<u8>>>,
    ready: AtomicBool,
    standing: AtomicBool,
    generation: AtomicU64,
    waiters: Mutex<HashMap<String, Sender<Registration>>>,
    stop: AtomicBool,
}

impl BrokerLink {
    pub(crate) fn new(out: Sender<Vec<u8>>) -> Arc<Self> {
        Arc::new(Self {
            status: Mutex::new(LinkStatus { connected: false, since: None, last_failure: None }),
            out: Mutex::new(out),
            ready: AtomicBool::new(false),
            standing: AtomicBool::new(false),
            generation: AtomicU64::new(0),
            waiters: Mutex::new(HashMap::new()),
            stop: AtomicBool::new(false),
        })
    }

    /// Signed in on the current connection.
    #[must_use]
    pub fn is_ready(&self) -> bool {
        self.ready.load(Ordering::SeqCst)
    }

    /// Signed in, and a standing verified on **this** connection has been accepted: what issuing needs.
    #[must_use]
    pub fn can_issue(&self) -> bool {
        self.is_ready() && self.standing.load(Ordering::SeqCst)
    }

    /// How the connection stands.
    #[must_use]
    pub fn status(&self) -> LinkStatus {
        *self.status.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn note_connected(&self, connected: bool, now: i64) {
        let mut status = self.status.lock().unwrap_or_else(PoisonError::into_inner);
        if status.connected != connected || status.since.is_none() {
            *status = LinkStatus { connected, since: Some(now), ..*status };
        }
    }

    fn note_failure(&self, failure: LinkFailure, now: i64) {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).last_failure = Some((failure, now));
    }

    /// Ends the link thread at its next tick.
    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    fn queue(&self, line: Vec<u8>) {
        if let Ok(out) = self.out.lock() {
            let _ = out.send(line);
        }
    }

    /// Registers a delegation with the broker and waits for the answer.
    ///
    /// # Errors
    ///
    /// [`RegisterError`] if the broker did not take it.
    pub fn register(&self, certificate: &str, id: &str) -> Result<(), RegisterError> {
        if !self.can_issue() {
            return Err(RegisterError::Unavailable);
        }
        let agent = p_act::sign::agent_certificate(certificate).map_err(|_| RegisterError::Unavailable)?;
        let line =
            FromPledge::Delegation(p_act::broker::DelegationMessage { certificate: certificate.to_owned(), agent })
                .encode()
                .map_err(|_| RegisterError::Unavailable)?;
        let (tx, rx) = mpsc::channel();
        self.waiters.lock().map_err(|_| RegisterError::Unavailable)?.insert(id.to_owned(), tx);
        self.queue(line);
        let answer = rx.recv_timeout(REGISTER_WAIT);
        if let Ok(mut waiters) = self.waiters.lock() {
            waiters.remove(id);
        }
        match answer {
            Ok(Registration::Registered) => Ok(()),
            Ok(Registration::NotRegistered(NotRegisteredReason::Unavailable))
            | Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => Err(RegisterError::Unavailable),
            Ok(Registration::NotRegistered(reason)) => Err(RegisterError::Refused(reason.wire())),
        }
    }

    /// Tells the broker about a withdrawal, if connected. Returns whether it was queued.
    pub fn send_withdraw(&self, id: &str) -> bool {
        if !self.is_ready() {
            return false;
        }
        let Ok(fingerprint) = id.parse::<Fingerprint>() else { return false };
        FromPledge::Withdraw(fingerprint).encode().map(|line| self.queue(line)).is_ok()
    }

    fn responder_send(self: &Arc<Self>, generation: u64) -> crate::approvals::Send {
        let link = Arc::clone(self);
        Arc::new(move |answer: &Answer| {
            // An answer made for an older connection is not written to this one: the request is submitted again and
            // is answered from the store.
            if link.generation.load(Ordering::SeqCst) != generation {
                return;
            }
            if let Ok(line) = FromPledge::Exchange(Box::new(Message::Answer(answer.clone()))).encode() {
                link.queue(line);
            }
        })
    }
}

// ---------------------------------------------------------------------------
// The session
// ---------------------------------------------------------------------------

/// What the session needs to know about its world.
pub struct SessionConfig {
    /// The person.
    pub person: String,
    /// The approvals CA's key: the anchor for the standing and the certificates.
    pub site_ca: PublicKey,
}

/// Why a connection ended.
#[derive(Debug)]
pub enum End {
    /// The stream failed or closed.
    Io(io::Error),
    /// The broker said `error` with this code, or said something that is not allowed here.
    Protocol(String),
    /// `error blocked`: the broker refused the sign-in because the connection key or the person is blocked, or closed a link
    /// that was up because its key became blocked. Kept as a restriction; not a fault to retry in a loop.
    Blocked,
    /// `error signin`: the broker did not accept the sign-in, or closed a link that was up because the person is no longer
    /// active. Nothing kept changes.
    SignIn,
    /// The broker told this pledge `superseded`: another program signed in with its key. Not an ordinary loss.
    Superseded,
    /// Nothing was received for [`SILENCE`]: the connection is closed and made again.
    Silent,
    /// The link was stopped.
    Stopped,
}

#[derive(Debug, PartialEq, Eq)]
enum Phase {
    AwaitChallenge,
    AwaitReady,
    Ready,
}

/// One connection's conversation.
pub struct Session {
    shared: Arc<Shared>,
    link: Arc<BrokerLink>,
    cfg: Arc<SessionConfig>,
    binding: Secret32,
    phase: Phase,
    nonce: Option<Secret32>,
    last_n: Option<u64>,
    generation: u64,
    responder_id: u64,
    carried_noted: bool,
    /// How long nothing may be sent before a ping goes out.
    ping: Duration,
    /// Why the broker cannot clear right now, while it cannot (told and recorded once per entering).
    not_ready: Option<NotReadyReason>,
    /// How long nothing may be received before the connection is closed.
    silence: Duration,
    /// What the session sends first: the lines of the sign-in.
    pub signed_in: bool,
}

fn sign_connection_document(shared: &Shared, document: &[u8]) -> Option<String> {
    let key = shared.key_with_purpose("connection")?;
    crate::seam::sign(shared, &key.blob, &key.blob, Namespace::Connection, document, "sign in to the broker")
}

impl Session {
    /// A session for a connection whose binding is `binding`.
    #[must_use]
    pub fn new(shared: Arc<Shared>, link: Arc<BrokerLink>, cfg: Arc<SessionConfig>, binding: Secret32) -> Self {
        let generation = link.generation.fetch_add(1, Ordering::SeqCst) + 1;
        let responder_id = shared.approvals.responder_id();
        Self {
            shared,
            link,
            cfg,
            binding,
            phase: Phase::AwaitChallenge,
            nonce: None,
            last_n: None,
            generation,
            responder_id,
            carried_noted: false,
            ping: Duration::from_secs(PING_INTERVAL_SECONDS),
            not_ready: None,
            silence: SILENCE,
            signed_in: false,
        }
    }

    /// The first line: `hello`.
    ///
    /// # Panics
    ///
    /// Never: `hello` always encodes.
    #[must_use]
    pub fn hello() -> Vec<u8> {
        Message::Hello.encode(ClearancePolicy::Refused).expect("hello encodes")
    }

    fn now(&self) -> i64 {
        self.shared.now().unix()
    }

    /// Handles one line from the broker; returns the lines to write.
    ///
    /// # Errors
    ///
    /// [`End`] if the broker said something that ends the connection.
    pub fn handle(&mut self, line: &[u8]) -> Result<Vec<Vec<u8>>, End> {
        let message = match ToPledge::parse(line) {
            Ok(message) => message,
            Err(error) => return self.unreadable(&error),
        };
        // What the broker says with `error` about this connection's own sign-in and standing, before anything else.
        // `signin` and `blocked` are one answer in every phase: a link is a sign-in that lasts.
        if let ToPledge::Exchange(exchange) = &message
            && let Message::Error(error) = &**exchange
        {
            use p_act::exchange::ErrorCode;
            match error.error {
                ErrorCode::Superseded => return Err(End::Superseded),
                ErrorCode::Blocked => return Err(End::Blocked),
                ErrorCode::Signin => return Err(End::SignIn),
                _ => {}
            }
        }
        let mut out = Vec::new();
        match (message, &self.phase) {
            (ToPledge::Challenge(nonce), Phase::AwaitChallenge) => {
                self.nonce = Some(nonce);
                let doc = ConnectionDocument::compose(&self.cfg.person, &nonce, &self.binding)
                    .map_err(|e| End::Protocol(e.to_string()))?;
                let sig = sign_connection_document(&self.shared, doc.as_bytes())
                    .ok_or_else(|| End::Protocol("no connection key to sign in with".into()))?;
                out.push(
                    FromPledge::Signin(Signed { doc: doc.as_bytes().to_vec(), sig })
                        .encode()
                        .map_err(|e| End::Protocol(e.to_string()))?,
                );
                self.phase = Phase::AwaitReady;
            }
            (ToPledge::Ready, Phase::AwaitReady) => {
                self.phase = Phase::Ready;
                self.signed_in = true;
                self.link.ready.store(true, Ordering::SeqCst);
                self.link.note_connected(true, self.now());
                self.shared.event("broker-signed-in", json!({}));
                out.extend(self.withdrawals());
            }
            (ToPledge::Notice(signed), Phase::Ready) => self.standing(&signed),
            // Connected, and the broker cannot clear right now (its certificate, or its directory data, or a reason this
            // pledge does not know): connected without a standing. Nothing is issued; the restrictions on disk stay;
            // withdrawals still go out; the connection stays open. A standing the broker sends by itself ends it.
            (ToPledge::NotReady { reason }, Phase::Ready) => {
                self.link.standing.store(false, Ordering::SeqCst);
                if self.not_ready != Some(reason) {
                    self.not_ready = Some(reason);
                    let (event, words) = match reason {
                        NotReadyReason::Certificate => {
                            ("broker-not-ready", "the broker cannot vouch right now (its certificate is not valid)")
                        }
                        NotReadyReason::Directory => (
                            "broker-directory-stale",
                            "the broker cannot say right now who is active (its directory data is not valid)",
                        ),
                        NotReadyReason::Unknown => (
                            "broker-not-ready-unknown",
                            "the broker cannot clear anything right now, for a reason this pledge does not know",
                        ),
                    };
                    self.shared.event(event, json!({"why": words}));
                    // The dialogs of what came through the broker close: no answer, nothing stored; the broker sends
                    // them again with its standing, if their deadline allows. One record entry per closed request.
                    self.shared
                        .approvals
                        .release_broker_waiting("the broker cannot clear right now: closed, to come again");
                    self.shared.dialogs.tell(&format!(
                        "{words}: nothing can be issued until it can; restrictions already known stay in force"
                    ));
                }
            }
            (ToPledge::Registered(id), Phase::Ready) => self.registration(&id, Registration::Registered),
            (ToPledge::NotRegistered { delegation, reason }, Phase::Ready) => {
                self.registration(&delegation, Registration::NotRegistered(reason))
            }
            (ToPledge::Withdrawn { delegation, stored }, Phase::Ready) => self.withdrawn(delegation.as_str(), stored),
            // The keep-alive: nothing to do; that anything was received is what resets the silence limit.
            (ToPledge::Pong, Phase::Ready) => {}
            (ToPledge::Carried { namespace, signed, host_cert }, Phase::Ready) => {
                self.carried(&namespace, signed, host_cert);
            }
            (ToPledge::TlsCrl { crl }, Phase::Ready) => self.tls_crl(&crl),
            (ToPledge::Exchange(message), Phase::Ready) => self.exchange(*message)?,
            (other, phase) => {
                return Err(End::Protocol(format!("unexpected {:?} in {phase:?}", std::mem::discriminant(&other))));
            }
        }
        Ok(out)
    }

    /// A line `ToPledge` did not read ends the connection.
    fn unreadable(&mut self, error: &ExchangeError) -> Result<Vec<Vec<u8>>, End> {
        Err(End::Protocol(format!("a line that cannot be read: {error}")))
    }

    /// A service's entry is verified where the site's SSH CA is configured. Everything else is ignored; noted once.
    fn carried(&mut self, namespace: &str, signed: Signed, host_cert: Option<String>) {
        let config = self.shared.approvals.config();
        let has_ca = config.broker.as_ref().is_some_and(|broker| broker.ssh_ca.is_some());
        match host_cert {
            Some(host_cert) if has_ca && namespace == Namespace::Service.as_str() => {
                crate::known_services::receive(&self.shared, signed.doc, signed.sig, host_cert);
            }
            _ if !self.carried_noted => {
                self.carried_noted = true;
                eprintln!("pledge: the broker sent a `carried` document that this pledge does not use: ignored");
            }
            _ => {}
        }
    }

    /// The site CA's revocation list, unjudged by the broker: kept if it is the root's, well formed and the newest; what is not
    /// is recorded with its reason and the held list stays. Only a pledge set up with a broker has a root to check it under.
    fn tls_crl(&self, crl: &str) {
        let Some(root) = self.shared.approvals.config().broker.as_ref().map(|broker| broker.tls_root.clone()) else {
            return;
        };
        match self.shared.broker_state.take_tls_crl(crl, &root) {
            Ok(CrlTaken::Kept) => {}
            Ok(CrlTaken::NotNewer(number, held)) => {
                self.shared.event("tls-crl-ignored", json!({"why": "not newer", "number": number, "held": held}));
            }
            Ok(CrlTaken::Refused(why)) => {
                self.shared.event("tls-crl-refused", json!({"why": why.to_string()}));
                eprintln!("pledge: the broker's revocation list is not kept: {why}");
            }
            Err(e) => eprintln!("pledge: the broker's revocation list could not be saved, it is held in memory: {e}"),
        }
    }

    fn exchange(&mut self, message: Message) -> Result<(), End> {
        match message {
            Message::Submit(submit) => {
                let responder = Responder {
                    id: self.responder_id,
                    send: self.link.responder_send(self.generation),
                    peer: None,
                    via_broker: true,
                    entries: self.shared.services.came(),
                };
                let shared = Arc::clone(&self.shared);
                thread::spawn(move || crate::approvals::submit(&shared, &submit, responder));
            }
            Message::Cancel(cancel) => self.shared.approvals.cancel(&cancel.request, self.responder_id, self.now()),
            Message::Error(error) => {
                return Err(End::Protocol(format!("the broker sent error {}", error.error.wire())));
            }
            Message::Answer(_) | Message::Hello => {
                return Err(End::Protocol("a message the broker does not send".into()));
            }
        }
        Ok(())
    }

    fn registration(&self, id: &Fingerprint, what: Registration) {
        if let Ok(mut waiters) = self.link.waiters.lock()
            && let Some(waiter) = waiters.remove(id.as_str())
        {
            let _ = waiter.send(what);
        }
    }

    fn withdrawn(&self, id: &str, stored: bool) {
        let state = &self.shared.broker_state;
        let Some(before) = state.withdrawal(id) else { return };
        let now = if stored { Withdrawal::Stored } else { Withdrawal::InForce };
        if before != now && state.set_withdrawal(id, now).is_ok() {
            self.shared
                .event(if stored { "withdrawal-stored" } else { "withdrawal-not-stored" }, json!({"delegation": id}));
        }
    }

    /// The withdrawals the broker has not stored, as lines to send; they are then in force at the broker.
    fn withdrawals(&self) -> Vec<Vec<u8>> {
        let state = &self.shared.broker_state;
        state
            .unstored_withdrawals()
            .into_iter()
            .filter_map(|id| {
                let line = FromPledge::Withdraw(id.parse().ok()?).encode().ok()?;
                if state.withdrawal(&id) == Some(Withdrawal::NotTold) {
                    let _ = state.set_withdrawal(&id, Withdrawal::InForce);
                }
                Some(line)
            })
            .collect()
    }

    fn standing(&mut self, signed: &Signed) {
        let ignored = |why: &str| self.shared.event("standing-ignored", json!({"why": why}));
        let Ok(standing) = Standing::parse_verified(signed.doc.clone(), &signed.sig, &self.cfg.site_ca) else {
            return ignored("it does not verify as the broker's");
        };
        let Some(nonce) = self.nonce else { return ignored("no sign-in") };
        if !standing.accepted_by(&self.cfg.person, &nonce, self.last_n) {
            return ignored("not for this person and connection, or not newer");
        }
        let content = standing.content();
        self.last_n = Some(content.n);
        let strings = |list: &[Fingerprint]| list.iter().map(|f| f.as_str().to_owned()).collect::<Vec<_>>();
        let (person, ca, now) = (self.cfg.person.clone(), self.cfg.site_ca.clone(), self.now());
        let shared = Arc::clone(&self.shared);
        let verify = move |line: &str| {
            crate::certs::check(&shared, line, &person, &ca, now).ok().map(|good| good.role.to_owned())
        };
        let (blocked_keys, withdrawn) = (strings(&content.blocked_keys), strings(&content.withdrawn));
        let at = content.at.to_string();
        let applied = Applied {
            blocked: content.blocked,
            blocked_keys: &blocked_keys,
            withdrawn: &withdrawn,
            certificates: &content.certificates,
            groups: &content.groups,
            now,
            at: Some(&at),
        };
        let changes = match self.shared.approvals.restrict(|| self.shared.broker_state.apply(&applied, &verify)) {
            Ok(changes) => changes,
            Err(e) => return ignored(&format!("it could not be kept: {e}")),
        };
        // What is waiting is refused now, with the reason that fits; a standing that could not be saved is in force in
        // memory, so it refuses what waits all the same.
        self.refuse_waiting(&changes);
        if let Some(why) = &changes.unsaved {
            return ignored(&format!("it could not be kept: {why}"));
        }
        self.link.standing.store(true, Ordering::SeqCst);
        self.not_ready = None;
        self.shared.event("standing-accepted", json!({"n": content.n}));
        self.pinned(content.client_release.as_ref().map(ClientRelease::tag));
    }

    /// What is waiting, refused for what a standing newly restricted.
    fn refuse_waiting(&self, changes: &Changes) {
        if changes.newly_blocked {
            self.shared.approvals.refuse_waiting(|_| true, PledgeReason::Blocked);
        }
        for id in &changes.newly_withdrawn {
            self.shared.approvals.refuse_waiting(|agent| agent == id, PledgeReason::DelegationWithdrawn);
        }
        if changes.newly_blocked_keys.iter().any(|fp| {
            ["confirmed", "automatic"]
                .iter()
                .filter_map(|r| self.shared.key_with_purpose(r))
                .any(|k| &k.fingerprint == fp)
        }) {
            self.shared.approvals.refuse_waiting(|_| true, PledgeReason::Blocked);
        }
        // A blocked delegation key: what waits under the delegations it issued.
        let issued: Vec<String> = self
            .shared
            .approvals
            .delegations
            .all()
            .into_iter()
            .filter(|d| changes.newly_blocked_keys.contains(&d.issuer))
            .map(|d| d.id)
            .collect();
        self.shared.approvals.refuse_waiting(|agent| issued.iter().any(|id| id == agent), PledgeReason::Blocked);
    }

    /// The release the site pins decides nothing: told and recorded, once for each tag that is not this pledge's.
    fn pinned(&self, tag: Option<&str>) {
        let own = version::release();
        if self.shared.broker_state.note_release(tag, own)
            && let Some(notice) = tag.and_then(|tag| pin_notice(tag, own))
        {
            self.shared.event("release-pinned", json!({"tag": tag, "release": own, "commit": version::COMMIT}));
            self.shared.dialogs.tell(&notice);
        }
    }

    /// Runs the conversation on `transport` until it ends. `outgoing` holds what other threads want written. After a
    /// write that fails nothing more is written, what arrived is read and handled, and then the connection is lost.
    ///
    /// # Errors
    ///
    /// [`End`] when the connection is over.
    pub fn run<T: Transport>(&mut self, transport: &mut T, outgoing: &mpsc::Receiver<Vec<u8>>) -> Result<(), End> {
        // Why a write failed, once one has.
        let mut failed = None;
        write(transport, &mut failed, &Self::hello());
        let ticks = self.shared.ticks.clone();
        let started = ticks.now();
        let mut last_received = ticks.now();
        let mut last_sent = ticks.now();
        let mut last_resend = ticks.now();
        loop {
            if self.link.stop.load(Ordering::SeqCst) {
                return Err(End::Stopped);
            }
            while failed.is_none()
                && let Ok(line) = outgoing.try_recv()
            {
                write(transport, &mut failed, &line);
                last_sent = ticks.now();
            }
            match transport.read_line(TICK) {
                Ok(Some(line)) => {
                    last_received = ticks.now();
                    for reply in self.handle(&line)? {
                        write(transport, &mut failed, &reply);
                        last_sent = ticks.now();
                    }
                }
                Ok(None) => {
                    if let Some(why) = failed.take() {
                        return Err(End::Io(why));
                    }
                }
                Err(e) => return Err(End::Io(failed.unwrap_or(e))),
            }
            // A connection a write has failed on is only read to its end.
            if failed.is_some() {
                continue;
            }
            // Anything received counts. Nothing for the silence limit: the connection is dead or the broker is; close
            // it and make it again (the 30 s ping is answered by the broker, so a live one is never this quiet).
            if ticks.since(last_received) >= self.silence {
                return Err(End::Silent);
            }
            if self.phase != Phase::Ready && ticks.since(started) > Duration::from_secs(SIGNIN_SECONDS) {
                return Err(End::Protocol("the sign-in did not finish in time".into()));
            }
            if self.phase == Phase::Ready {
                if ticks.since(last_sent) >= self.ping {
                    let ping = FromPledge::Ping.encode().map_err(|e| End::Protocol(e.to_string()))?;
                    write(transport, &mut failed, &ping);
                    last_sent = ticks.now();
                }
                if ticks.since(last_resend) >= RESEND_WITHDRAWALS {
                    for line in self.withdrawals() {
                        write(transport, &mut failed, &line);
                    }
                    last_resend = ticks.now();
                }
            }
        }
    }
}

/// Writes `line`, unless a write on this connection has failed already: why the first one did is kept in `failed`.
fn write<T: Transport>(transport: &mut T, failed: &mut Option<io::Error>, line: &[u8]) {
    if failed.is_none() {
        *failed = transport.write_line(line).err();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.link.ready.store(false, Ordering::SeqCst);
        self.link.standing.store(false, Ordering::SeqCst);
        self.link.note_connected(false, self.now());
    }
}

// ---------------------------------------------------------------------------
// The supervisor
// ---------------------------------------------------------------------------

/// The delay before the next connection attempt: 1 s after a connection that signed in, else the
/// previous delay doubled up to 60 s; `jitter` in `0.0..1.0` adds up to a quarter.
#[must_use]
pub fn backoff(previous: Duration, signed_in: bool, jitter: f64) -> Duration {
    let base = if signed_in {
        Duration::from_secs(1)
    } else {
        (previous * 2).clamp(Duration::from_secs(1), Duration::from_secs(60))
    };
    base.mul_f64(1.0 + 0.25 * jitter.clamp(0.0, 1.0))
}

fn jitter() -> f64 {
    use ring::rand::SecureRandom as _;
    let mut byte = [0_u8; 1];
    let _ = ring::rand::SystemRandom::new().fill(&mut byte);
    f64::from(byte[0]) / 256.0
}

/// A transport that can be used behind a pointer.
pub trait DynTransport: Transport + Send {}
impl<T: Transport + Send> DynTransport for T {}

impl Transport for Box<dyn DynTransport> {
    fn binding(&mut self) -> io::Result<Secret32> {
        (**self).binding()
    }
    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        (**self).write_line(line)
    }
    fn read_line(&mut self, wait: Duration) -> io::Result<Option<Vec<u8>>> {
        (**self).read_line(wait)
    }
}

/// The ceiling of the ordinary backoff, and the pace of a connection the broker refused (`blocked`, `signin`,
/// `superseded`): asked again about every minute, not from 1 s.
pub const PAUSE_RETRY: Duration = Duration::from_secs(60);
/// Nothing received for this long: the connection is closed and made again.
pub const SILENCE: Duration = Duration::from_secs(90);

/// What a refusal of the broker is called in the record, and said to the person, if the connection ended as one.
fn pause_of<T>(result: &Result<T, End>) -> Option<(&'static str, &'static str)> {
    match result {
        Err(End::Blocked) => Some((
            "broker-signin-blocked",
            "the broker refused the sign-in: the connection key or the person is blocked (kept as a restriction)",
        )),
        Err(End::SignIn) => Some((
            "broker-signin-refused",
            "the broker did not accept the sign-in: ask an administrator whether you are still active and whether the connection key is the one the site holds",
        )),
        Err(End::Superseded) => Some((
            "broker-superseded",
            "the broker says another program signed in with this key and replaced this connection: is a second pledge running with the same keys?",
        )),
        _ => None,
    }
}

/// Says "cannot reach the broker" once: again when the reason changes or a connection was up in between.
#[derive(Default)]
struct UnreachableNotice {
    last: Option<String>,
}

impl UnreachableNotice {
    /// Whether this failure is to be said now.
    fn should_say(&mut self, reason: &str) -> bool {
        if self.last.as_deref() == Some(reason) {
            return false;
        }
        self.last = Some(reason.to_owned());
        true
    }

    /// A connection was made: the next failure is news again.
    fn connected(&mut self) {
        self.last = None;
    }
}

/// Starts the link: a supervisor thread that connects with `connect` (which returns a ready transport, the
/// handshake done), runs a session, and reconnects with [`backoff`]. Returns the handle.
pub fn start(
    shared: &Arc<Shared>,
    cfg: SessionConfig,
    connect: Box<dyn Fn() -> io::Result<Box<dyn DynTransport>> + Send + Sync>,
) -> Arc<BrokerLink> {
    let (tx, rx) = mpsc::channel();
    let link = BrokerLink::new(tx);
    link.note_connected(false, shared.now().unix());
    let (shared, thread_link, cfg) = (Arc::clone(shared), Arc::clone(&link), Arc::new(cfg));
    thread::spawn(move || {
        let mut delay = Duration::from_secs(1);
        let mut paused_for: Option<&'static str> = None;
        let mut unreachable = UnreachableNotice::default();
        while !thread_link.stop.load(Ordering::SeqCst) {
            let mut signed_in = false;
            let mut paused = false;
            match connect() {
                Ok(mut transport) => {
                    unreachable.connected();
                    // What was queued for an older connection is not for this one.
                    while rx.try_recv().is_ok() {}
                    match transport.binding() {
                        Ok(binding) => {
                            let mut session =
                                Session::new(Arc::clone(&shared), Arc::clone(&thread_link), Arc::clone(&cfg), binding);
                            let result = session.run(&mut transport, &rx);
                            signed_in = session.signed_in;
                            // A sign-in that was taken ends an earlier refusal: the next one is news. Not so for
                            // `superseded`: two pledges with one key sign in in turn.
                            if signed_in && !matches!(result, Err(End::Superseded)) {
                                paused_for = None;
                            }
                            if let Some(failure) = result.as_ref().err().and_then(LinkFailure::of_end) {
                                thread_link.note_failure(failure, shared.now().unix());
                            }
                            let pause = pause_of(&result);
                            paused = pause.is_some();
                            if let Some((event, why)) = pause {
                                // Told once per entering (record and the person); asked again at the ceiling, never
                                // from the 1 s start: a refusal is not a fault to loop on.
                                if paused_for != Some(event) {
                                    shared.event(event, json!({"why": why}));
                                    shared.dialogs.tell(why);
                                    eprintln!("pledge: {why}; trying again in about {} seconds", PAUSE_RETRY.as_secs());
                                    if matches!(result, Err(End::Blocked)) {
                                        // Kept like a block in a standing.
                                        if shared
                                            .approvals
                                            .restrict(|| shared.broker_state.note_blocked())
                                            .unwrap_or(false)
                                        {
                                            shared.approvals.refuse_waiting(|_| true, PledgeReason::Blocked);
                                        }
                                    }
                                }
                                paused_for = Some(event);
                                delay = PAUSE_RETRY;
                            } else if let Err(end) = result {
                                shared.event(
                                    "broker-connection-ended",
                                    json!({"why": format!("{end:?}").chars().take(100).collect::<String>()}),
                                );
                            }
                        }
                        Err(e) => {
                            thread_link.note_failure(LinkFailure::Protocol, shared.now().unix());
                            eprintln!("pledge: the broker connection cannot export its binding: {e}");
                        }
                    }
                }
                Err(e) => {
                    thread_link.note_failure(LinkFailure::of_connect(&e), shared.now().unix());
                    let reason = e.to_string();
                    if unreachable.should_say(&reason) {
                        eprintln!("pledge: cannot reach the broker: {reason}");
                    }
                }
            }
            delay =
                if paused { PAUSE_RETRY.mul_f64(1.0 + 0.25 * jitter()) } else { backoff(delay, signed_in, jitter()) };
            let until = shared.ticks.now() + delay;
            while shared.ticks.now() < until && !thread_link.stop.load(Ordering::SeqCst) {
                thread::sleep(Duration::from_millis(100));
            }
        }
    });
    link
}

#[cfg(test)]
mod notice_tests {
    use super::UnreachableNotice;

    #[test]
    fn an_unreachable_broker_is_said_once_again_on_a_new_reason_or_after_a_connection() {
        let mut notice = UnreachableNotice::default();
        assert!(notice.should_say("refused"));
        assert!(!notice.should_say("refused"));
        assert!(notice.should_say("timed out"));
        assert!(!notice.should_say("timed out"));
        notice.connected();
        assert!(notice.should_say("timed out"));
    }
}
