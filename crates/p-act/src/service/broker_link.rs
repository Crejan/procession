//! The service's end of the broker's address: submit one request over TLS, wait for its answer, keep the connection and
//! lose it gracefully (`approval-connections.md` section 4). One request per connection; the request's bytes are the
//! service's to keep until the deadline, and **the same bytes** are submitted again whenever the connection is gone.
//!
//! What this does and says, exactly (the designer's rules for it):
//!
//! - Nothing accepted yet (the connect, the handshake or the first `submit` fails): try again after a pause of one
//!   second, for ten seconds from the first attempt, then `unavailable`, exact `no-route:broker-connect:<why>`.
//! - A `submit` that went out whole, on any connection: try again until the deadline; at the deadline with no answer:
//!   `expired`, exact `deadline`.
//! - While it waits it sends `ping` every 30 s; every line received (a `pong` too) counts; 90 s of nothing closes the
//!   connection and submits again. The deadline and the cancel are looked at every tick.
//! - `cancel`: if a connection is up, `cancel` is sent and it is closed; if none is, nothing is sent and the broker's own
//!   deadline ends it (no connection is opened to cancel).
//! - The broker's `error`: `timeout` closes, pauses and submits again; `busy` on the first attempt is `refused`/`try-later`
//!   at once, exact `broker-busy`, and on a later attempt is a pause and another; `superseded` means someone else submitted
//!   these bytes (a call has one thread and closes its connection before it opens the next), or a bug: no new submit,
//!   `unavailable`, exact `no-route:broker-error-superseded`, noted as a line that wants an operator's eye; every other
//!   code (an unknown one as `unknown`, never echoed): `unavailable`, exact `no-route:broker-error-<code>`, no retry.
//! - A line that does not parse, or is of a kind the broker never sends a service: `error` `malformed-line` is sent, the
//!   connection closed, `unavailable`, exact `no-route:broker-line`, no retry. An `approved` without both clearance members
//!   (or with a clearance that does not parse) is `unavailable`, exact `approval-invalid:<what>`, no retry. An answer with a
//!   `result` this program does not know is no answer: no `ack`, and it goes on waiting (3.6).
//! - After any answer it knows for its hash (approved, declined, refused, expired) it sends `ack`, best effort, **before**
//!   anything is verified; a failed `ack` changes nothing.
//! - A write that fails (a `submit`, a `ping`, an entry) decides nothing yet: what the broker sent before it closed is read
//!   and acted on by the rules above, and only where nothing more comes is the connection lost.
//!
//! What an answer means to the call (the approval, the clearance) is the core's to verify, not this module's.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rustls::ClientConfig;

use crate::Timestamp;
use crate::broker::{EntryAnswer, EntryMessage, FromService, ToService};
use crate::broker_tls::{LineTooLong, TlsLines, Wire, client_config};
use crate::exchange::{
    Answer, Cancel, ClearancePolicy, ErrorCode, ErrorMessage, ExchangeError, Message, Outcome, Submit,
};
use crate::service::outcome::{Outcome as Told, Why};
use crate::service::pledge::Waited;
use crate::service::settings::Broker;

/// The answers of a broker to a service carry a clearance, configured and never read from what arrives.
pub const POLICY: ClearancePolicy = ClearancePolicy::Required;

/// How long the broker may take to answer a service's entry.
const ENTRY_WITHIN: Duration = Duration::from_secs(30);

/// The times of the exchange. The ones the connections document fixes (section 4) are the defaults and what a service
/// runs with; a test builds shorter ones.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timing {
    /// A `ping` is sent this often while waiting: 30 s.
    pub ping: Duration,
    /// Nothing received for this long closes the connection and submits again: 90 s.
    pub silence: Duration,
    /// How often the deadline, the cancel, the ping and the silence are looked at: 50 ms.
    pub tick: Duration,
    /// Each step of the TLS handshake, and a write: 10 s.
    pub io: Duration,
    /// The pause before every new attempt: 1 s.
    pub pause: Duration,
    /// How long, from the first attempt, a service tries before anything has been accepted: 10 s.
    pub window: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            ping: Duration::from_secs(30),
            silence: Duration::from_secs(90),
            tick: Duration::from_millis(50),
            io: Duration::from_secs(10),
            pause: Duration::from_secs(1),
            window: Duration::from_secs(10),
        }
    }
}

/// How a connection to the broker is opened: the address's wire. The one that matters opens TCP; tests open another.
type Connector = Box<dyn Fn() -> io::Result<Box<dyn Wire>> + Send + Sync>;

/// What the window, the silence, the pings and the wait for an entry's answer are measured by: the machine's monotonic clock. Only this crate's own
/// tests set another (`BrokerLink::with_monotonic`, which a build without them does not have).
type Monotonic = Box<dyn Fn() -> Instant + Send + Sync>;

/// The way to the site's broker.
pub struct BrokerLink {
    mono: Monotonic,
    connector: Connector,
    config: Arc<ClientConfig>,
    name: String,
    timing: Timing,
}

impl std::fmt::Debug for BrokerLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BrokerLink").field("name", &self.name).field("timing", &self.timing).finish_non_exhaustive()
    }
}

/// An open connection to the broker.
type Conn = TlsLines<Box<dyn Wire>>;

/// How one connection ended.
enum Attempt {
    Over(Waited),
    /// Try again after the pause: why, and whether a `submit` went out whole on this connection.
    Again {
        why: String,
        sent: bool,
    },
}

impl BrokerLink {
    /// The link for the checked `broker` settings: TCP to `address` (the system's resolver, ten seconds to connect), TLS 1.3
    /// verified against the site's root under the broker's name.
    ///
    /// # Errors
    /// The root does not read as TLS roots.
    pub fn new(broker: &Broker) -> Result<Self, String> {
        let address = broker.address().to_owned();
        let connector: Connector = Box::new(move || {
            use std::net::ToSocketAddrs as _;
            let mut last = io::Error::new(io::ErrorKind::NotFound, "the address names no host");
            for candidate in address.to_socket_addrs()? {
                match std::net::TcpStream::connect_timeout(&candidate, Duration::from_secs(10)) {
                    Ok(stream) => return Ok(Box::new(stream) as Box<dyn Wire>),
                    Err(e) => last = e,
                }
            }
            Err(last)
        });
        Self::with_connector(broker, connector, Timing::default())
    }

    /// As [`BrokerLink::new`] with another way to open the wire and other times: for tests, which run over Unix sockets
    /// and cannot wait ninety seconds.
    ///
    /// # Errors
    /// The root does not read as TLS roots.
    #[doc(hidden)]
    pub fn with_connector(broker: &Broker, connector: Connector, timing: Timing) -> Result<Self, String> {
        let config = client_config(broker.tls_root())?;
        let mono: Monotonic = Box::new(Instant::now);
        Ok(Self { mono, connector, config, name: broker.server_name().to_owned(), timing })
    }

    /// The window, the silence, the pings and an entry's wait by `mono`: for the tests that are about them, which move it themselves.
    #[cfg(test)]
    pub(crate) fn with_monotonic(mut self, mono: impl Fn() -> Instant + Send + Sync + 'static) -> Self {
        self.mono = Box::new(mono);
        self
    }

    /// Submits `submit` and waits until it is answered, the call's `deadline` passes by `now`, or `cancel` is set. See the
    /// module for what is done when the connection is lost or the broker says something else.
    pub fn submit_and_wait(
        &self,
        submit: &Submit,
        deadline: Timestamp,
        cancel: &AtomicBool,
        note: &dyn Fn(&str),
        now: &dyn Fn() -> i64,
    ) -> Waited {
        let first = (self.mono)();
        let mut sent_before = false;
        let mut attempts = 0_u32;
        loop {
            if now() >= deadline.unix() {
                return Waited::Deadline;
            }
            if cancel.load(Ordering::SeqCst) {
                // No connection is up: nothing is sent, and the broker's deadline ends it.
                return Waited::Cancelled;
            }
            let why = match self.attempt(submit, deadline, cancel, note, now, attempts == 0) {
                Attempt::Over(waited) => return waited,
                Attempt::Again { why, sent } => {
                    sent_before |= sent;
                    why
                }
            };
            attempts += 1;
            if !sent_before && (self.mono)().saturating_duration_since(first) >= self.timing.window {
                return Waited::Ended(Told::Unavailable, format!("no-route:broker-connect:{why}"));
            }
            note(&format!("the broker connection ended ({why}); the same bytes are submitted again"));
            if let Some(over) = self.pause(deadline, cancel, now) {
                return over;
            }
        }
    }

    /// One connection for a service's entry: the message out, the broker's one answer in, within [`ENTRY_WITHIN`]. No
    /// second attempt: when to try again is the caller's.
    ///
    /// # Errors
    /// Where it ended, in a word a log can hold.
    pub(crate) fn send_entry(&self, message: &EntryMessage) -> Result<EntryAnswer, String> {
        let word = |what: &str, e: &io::Error| format!("{what}:{}", e.kind().to_string().replace(' ', "-"));
        let wire = (self.connector)().map_err(|e| word("connect", &e))?;
        let mut conn = TlsLines::connect(self.config.clone(), &self.name, wire, self.timing.io)
            .map_err(|e| format!("tls:{}", tls_words(&e)))?;
        let line = message.encode().map_err(|e| e.to_string())?;
        let until = (self.mono)() + ENTRY_WITHIN;
        let unsent = conn.write_line(&line, self.timing.io).err().map(|e| word("send", &e));
        while (self.mono)() < until {
            match conn.read_line(self.timing.tick) {
                Ok(Some(line)) => return EntryAnswer::parse(&line).map_err(|_| "answer:not-understood".into()),
                Ok(None) if unsent.is_none() => {}
                Ok(None) => break,
                Err(e) => return Err(unsent.unwrap_or_else(|| word("answer", &e))),
            }
        }
        Err(unsent.unwrap_or_else(|| "answer:none".into()))
    }

    /// The pause before a new attempt, looking at the deadline and the cancel each tick.
    fn pause(&self, deadline: Timestamp, cancel: &AtomicBool, now: &dyn Fn() -> i64) -> Option<Waited> {
        let until = Instant::now() + self.timing.pause;
        while Instant::now() < until {
            if now() >= deadline.unix() {
                return Some(Waited::Deadline);
            }
            if cancel.load(Ordering::SeqCst) {
                return Some(Waited::Cancelled);
            }
            std::thread::sleep(self.timing.tick.min(until.saturating_duration_since(Instant::now())));
        }
        None
    }

    /// One connection: open it, submit, wait on it.
    fn attempt(
        &self,
        submit: &Submit,
        deadline: Timestamp,
        cancel: &AtomicBool,
        note: &dyn Fn(&str),
        now: &dyn Fn() -> i64,
        first_attempt: bool,
    ) -> Attempt {
        let again = |why: String, sent: bool| Attempt::Again { why, sent };
        let wire = match (self.connector)() {
            Ok(wire) => wire,
            Err(e) => return again(format!("connect:{}", e.kind()), false),
        };
        let mut conn = match TlsLines::connect(self.config.clone(), &self.name, wire, self.timing.io) {
            Ok(conn) => conn,
            Err(e) => return again(format!("tls:{}", tls_words(&e)), false),
        };
        let hash = submit.hash();
        let write = |conn: &mut Conn, message: &FromService| {
            let line = message.encode().map_err(|e| io::Error::other(e.to_string()))?;
            conn.write_line(&line, self.timing.io)
        };
        // The silence and the first ping count from before the submit is on its way, never from after the broker has it.
        let submitted_at = (self.mono)();
        let submit_line = FromService::Exchange(Box::new(Message::Submit(submit.clone())));
        // Why a write failed, if one did: it ends the connection only once no more of what the broker sent comes.
        let mut failed = write(&mut conn, &submit_line).err().map(|e| format!("submit:{}", e.kind()));
        let sent = failed.is_none();
        let (mut last_ping, mut last_heard) = (submitted_at, submitted_at);
        loop {
            if now() >= deadline.unix() {
                return Attempt::Over(Waited::Deadline);
            }
            if cancel.load(Ordering::SeqCst) {
                let _ = write(&mut conn, &FromService::Exchange(Box::new(Message::Cancel(Cancel { request: hash }))));
                return Attempt::Over(Waited::Cancelled);
            }
            let at = (self.mono)();
            if failed.is_none() {
                if at.saturating_duration_since(last_heard) >= self.timing.silence {
                    return again("silence".into(), true);
                }
                if at.saturating_duration_since(last_ping) >= self.timing.ping {
                    failed = write(&mut conn, &FromService::Ping).err().map(|e| format!("ping:{}", e.kind()));
                    last_ping = at;
                }
            }
            let line = match conn.read_line(self.timing.tick) {
                Ok(Some(line)) => line,
                Ok(None) => match failed {
                    Some(why) => return again(why, sent),
                    None => continue,
                },
                Err(e) if e.get_ref().is_some_and(|inner| inner.is::<LineTooLong>()) => {
                    return refuse_line(&mut conn, &write);
                }
                Err(e) => return again(failed.unwrap_or_else(|| format!("lost:{}", e.kind())), sent),
            };
            last_heard = (self.mono)();
            let message = match ToService::parse(&line, POLICY) {
                Ok(message) => message,
                // An approved that breaks the clearance rule is a broker that cannot be believed, said as the approval's.
                Err(e @ (ExchangeError::ClearanceMissing | ExchangeError::BadClearance(_))) => {
                    let _ = write(&mut conn, &FromService::Ack(hash));
                    let what = if matches!(e, ExchangeError::ClearanceMissing) {
                        "clearance-missing"
                    } else {
                        "clearance-malformed"
                    };
                    return Attempt::Over(Waited::Ended(Told::Unavailable, format!("approval-invalid:{what}")));
                }
                Err(_) => return refuse_line(&mut conn, &write),
            };
            match message {
                ToService::Pong => {}
                ToService::Exchange(message) => match *message {
                    Message::Answer(Answer { request, outcome }) if request == hash => match outcome {
                        Outcome::Unknown => note("an answer with a result this program does not know is no answer"),
                        outcome => {
                            // Before anything is verified, best effort.
                            let _ = write(&mut conn, &FromService::Ack(hash));
                            return Attempt::Over(Waited::Answer(outcome));
                        }
                    },
                    Message::Answer(_) | Message::Cancel(_) => note("a message for a request not held: ignored"),
                    Message::Error(ErrorMessage { error }) => {
                        return match error {
                            ErrorCode::Timeout => again("broker-timeout".into(), sent),
                            ErrorCode::Busy if first_attempt => {
                                Attempt::Over(Waited::Ended(Told::Refused(Why::TryLater), "broker-busy".into()))
                            }
                            ErrorCode::Busy => again("broker-busy".into(), sent),
                            ErrorCode::Superseded => {
                                note("the broker says these bytes were submitted by someone else: superseded");
                                Attempt::Over(Waited::Ended(
                                    Told::Unavailable,
                                    "no-route:broker-error-superseded".into(),
                                ))
                            }
                            other => Attempt::Over(Waited::Ended(
                                Told::Unavailable,
                                format!("no-route:broker-error-{}", other.wire()),
                            )),
                        };
                    }
                    Message::Submit(_) | Message::Hello => return refuse_line(&mut conn, &write),
                },
            }
        }
    }
}

/// A line that does not parse or is not what a broker sends: `error` `malformed-line`, the connection closed, no retry.
fn refuse_line(conn: &mut Conn, write: &dyn Fn(&mut Conn, &FromService) -> io::Result<()>) -> Attempt {
    let error = Message::Error(ErrorMessage { error: ErrorCode::MalformedLine });
    let _ = write(conn, &FromService::Exchange(Box::new(error)));
    Attempt::Over(Waited::Ended(Told::Unavailable, "no-route:broker-line".into()))
}

/// What a failed handshake says, in a word a log can hold: a refused certificate is told apart from the rest.
fn tls_words(e: &io::Error) -> String {
    match e.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        Some(rustls::Error::InvalidCertificate(_)) => "certificate".into(),
        _ => e.kind().to_string().replace(' ', "-"),
    }
}
