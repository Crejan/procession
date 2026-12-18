//! `control.sock`: what a person tells their pledge (`adr/control-sock-client-holds-no-decision.md`).
//!
//! One JSON object per line, `schema_version` and `type` on every message.
//! The client sends a `command` with a `ref`, the server answers with a
//! `reply`; replies may come in any order. A line that is not a valid message
//! is answered with one `error` and the connection is closed. This is the
//! framing of `service.sock` too (the shared exchange's: 96 KiB per line, ten
//! seconds from the first byte).
//!
//! What widens what a program may do (`programs.admit`, `programs.forget` of a
//! blocked program) takes effect only after the person's yes in pledge's own
//! dialog; a no or a timeout is `presence-denied` and changes nothing. What
//! only narrows (`programs.block`, forgetting an admission) needs the socket
//! alone.

use std::io::{self, BufRead, BufReader, Write};
use std::net::Shutdown;
use std::os::unix::io::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::agent::text::is_showable;
use crate::agents;
use crate::control_rules::{Access, Class};
use crate::delegations::{DelegatedService, Delegation};
use crate::dialog::{Outcome, Wait};
use crate::events::{self, Subscription};
use crate::holder::{Ask, Ending, KeyType, Protection};
use crate::policy::{Admission, Policy, Standing};
use crate::setup::PURPOSES;
use crate::setup_code::{wipe, wipe_value};
use crate::shared::{KeyInfo, KeyMeta, Shared};

/// The longest line, on every transport.
pub const MAX_LINE: usize = 96 * 1024;
/// How long a line may take from its first byte.
pub const LINE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a command waits for the person.
pub const PRESENCE_TIMEOUT: Duration = Duration::from_secs(60);
/// The `schema_version` of these messages.
pub const SCHEMA_VERSION: u32 = 1;
/// How long a write may take before the connection is given up: a front end that does not read is no front end.
pub const WRITE_TIMEOUT: Duration = Duration::from_secs(10);
/// The most entries one `record` reply holds.
pub const RECORD_PAGE_MAX: usize = 200;
/// The most bytes of entries one `record` reply holds, so that a reply stays within [`MAX_LINE`].
const RECORD_PAGE_BYTES: usize = 64 * 1024;

/// Why a line could not be read.
#[derive(Debug)]
pub enum LineError {
    /// Longer than [`MAX_LINE`].
    TooLong,
    /// Did not end within [`LINE_TIMEOUT`] of its first byte.
    Timeout,
    /// The connection failed or ended inside a line.
    Io(io::Error),
}

/// Reads lines from a Unix socket with the limits of the shared exchange.
pub struct LineReader {
    reader: BufReader<UnixStream>,
    socket: UnixStream,
    timeout: Duration,
    ticks: crate::ticks::Ticks,
}

impl LineReader {
    /// A reader over `socket`.
    ///
    /// # Errors
    ///
    /// The operating system's error if the socket cannot be cloned.
    pub fn new(socket: &UnixStream) -> io::Result<Self> {
        Ok(Self {
            reader: BufReader::new(socket.try_clone()?),
            socket: socket.try_clone()?,
            timeout: LINE_TIMEOUT,
            ticks: crate::ticks::Ticks::default(),
        })
    }

    /// The next line without its `\n`; `Ok(None)` if the connection ended
    /// between lines.
    ///
    /// # Errors
    ///
    /// [`LineError`] for a line that is too long, too slow, or cut off.
    pub fn next_line(&mut self) -> Result<Option<Vec<u8>>, LineError> {
        let mut line = Vec::new();
        let mut started: Option<Instant> = None;
        loop {
            let timeout = match started {
                None => None,
                Some(at) => Some(
                    self.timeout
                        .checked_sub(self.ticks.since(at))
                        .filter(|left| !left.is_zero())
                        .ok_or(LineError::Timeout)?,
                ),
            };
            // macOS refuses to set a timeout on a socket whose peer has gone
            // (EINVAL); the read then ends at once, so the error is not needed.
            let _ = self.socket.set_read_timeout(timeout);
            let buffer = match self.reader.fill_buf() {
                Ok(buffer) => buffer,
                Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                    return Err(LineError::Timeout);
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(LineError::Io(e)),
            };
            if buffer.is_empty() {
                return if line.is_empty() {
                    Ok(None)
                } else {
                    Err(LineError::Io(io::ErrorKind::UnexpectedEof.into()))
                };
            }
            started.get_or_insert_with(|| self.ticks.now());
            let (taken, done) = match buffer.iter().position(|b| *b == b'\n') {
                Some(end) => (end + 1, true),
                None => (buffer.len(), false),
            };
            line.extend_from_slice(&buffer[..taken - usize::from(done)]);
            self.reader.consume(taken);
            if line.len() > MAX_LINE {
                return Err(LineError::TooLong);
            }
            if done {
                return Ok(Some(line));
            }
        }
    }
}

fn write_line(stream: &mut UnixStream, message: &Value) -> io::Result<()> {
    let mut bytes = serde_json::to_vec(message).map_err(io::Error::other)?;
    bytes.push(b'\n');
    let written = stream.write_all(&bytes).and_then(|()| stream.flush());
    wipe(&mut bytes);
    written
}

/// A command, as the client sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Command {
    schema_version: u32,
    #[serde(rename = "type")]
    message_type: String,
    #[serde(rename = "ref")]
    reference: String,
    name: String,
    #[serde(default)]
    args: Value,
}

fn valid_reference(reference: &str) -> bool {
    (1..=64).contains(&reference.len())
        && reference.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The error codes of a reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    /// No such command.
    UnknownCommand,
    /// The arguments do not fit the command.
    BadArguments,
    /// What was named does not exist.
    NotFound,
    /// What was asked for exists already.
    AlreadyExists,
    /// A rule says no.
    Refused,
    /// The presence check failed or the person said no.
    PresenceDenied,
    /// No terminal, no key holder, or the record could not be written.
    Unavailable,
    /// A broker is configured and cannot be reached, or did not answer, or could not take it now: nothing was
    /// issued; try again.
    BrokerUnavailable,
    /// The broker refused to register the delegation.
    BrokerRefused,
    /// `agents.start`: pledge knows no service of the site that is good now.
    NoServices,
    /// `agents.start`: a service that was named is none pledge knows from the site, or its entry is not good now.
    UnknownService,
    /// `agents.start`: a narrowing names no service, where there are several, or one the delegation is not for.
    NarrowingService,
    /// `agents.start`: a narrowing of a position that no entry pledge holds marks narrowable.
    NarrowingNotOffered,
    /// `agents.start`: a narrowing's pattern does not compile.
    BadPattern,
    /// `agents.start`: more narrowings than `agents.list` can show of one delegation.
    NarrowingsTooLarge,
    /// `agents.start`: more services than a bundle takes.
    TooManyServices,
    /// `setup`: what was typed is not a one-time code.
    BadCode,
    /// `setup`: the tag does not verify: another code, or another bundle than the one that was sent.
    TagMismatch,
    /// `setup`: what was sent is not a site bundle, or one pledge cannot use.
    BadBundle,
    /// `setup`: the bundle has expired.
    Expired,
    /// `setup`: `config.json` is another person's. `vpn.certificate`: the certificate is for another person.
    OtherPerson,
    /// `setup`: `config.json` is another site's. `vpn.certificate`: the certificate is for another site.
    OtherSite,
    /// `setup`: `config.json` names another broker.
    OtherBroker,
    /// `setup`: an anchor in `config.json` is another one.
    OtherAnchor,
    /// `setup`: what lies where the VPN key is kept cannot be used as it.
    BadVpnKey,
    /// `vpn.certificate`: pledge was not set up from a bundle with a VPN, or holds no VPN key.
    NoVpn,
    /// `vpn.certificate`: the file or the certificate fails a check of `doc/approval-formats.md`, section 14, other
    /// than the ones with a code of their own; the terminal of `pledge serve` says which.
    BadVpnCertificate,
    /// `vpn.certificate`: the certificate does not start later than the one pledge holds.
    NotNewer,
    /// `vpn.profile`: pledge has written no profile: it holds no certificate yet, or this is no Mac.
    NoProfile,
    /// `backup.target`: pledge keeps no backup target: no setup was from a bundle with `backup`.
    NoBackup,
    /// `setup`: `config.json` cannot be read, or would not be.
    BadConfig,
    /// `setup`: it ended after it began to make keys.
    Unfinished,
    /// `setup`: the four keys are there, and `config.json` names no site or no SSH CA.
    IncompleteConfig,
    /// `setup`: one of the four keys has ended or is blocked.
    KeyEnded,
    /// `setup`: the keys are not those the person was asked about.
    Changed,
}

impl Code {
    /// The code as it is sent.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UnknownCommand => "unknown-command",
            Self::BadArguments => "bad-arguments",
            Self::NotFound => "not-found",
            Self::AlreadyExists => "already-exists",
            Self::Refused => "refused",
            Self::PresenceDenied => "presence-denied",
            Self::Unavailable => "unavailable",
            Self::BrokerUnavailable => "broker-unavailable",
            Self::BrokerRefused => "broker-refused",
            Self::NoServices => "no-services",
            Self::UnknownService => "unknown-service",
            Self::TooManyServices => "too-many-services",
            Self::NarrowingService => "narrowing-service",
            Self::NarrowingNotOffered => "narrowing-not-offered",
            Self::BadPattern => "bad-pattern",
            Self::NarrowingsTooLarge => "narrowings-too-large",
            Self::BadCode => "bad-code",
            Self::TagMismatch => "tag-mismatch",
            Self::BadBundle => "bad-bundle",
            Self::Expired => "expired",
            Self::OtherPerson => "other-person",
            Self::OtherSite => "other-site",
            Self::OtherBroker => "other-broker",
            Self::OtherAnchor => "other-anchor",
            Self::BadVpnKey => "bad-vpn-key",
            Self::NoVpn => "no-vpn",
            Self::BadVpnCertificate => "bad-vpn-certificate",
            Self::NotNewer => "not-newer",
            Self::NoProfile => "no-profile",
            Self::NoBackup => "no-backup",
            Self::BadConfig => "bad-config",
            Self::Unfinished => "unfinished",
            Self::IncompleteConfig => "incomplete-config",
            Self::KeyEnded => "key-ended",
            Self::Changed => "changed",
        }
    }
}

/// Serves one connection until it ends, every command allowed: the caller has checked that the peer is the
/// person's own user and has no rule per peer ([`serve_as`]).
pub fn serve(shared: &Arc<Shared>, stream: UnixStream) {
    serve_as(shared, stream, &Access::open());
}

/// Serves one connection until it ends, with what `access` allows the peer.
pub fn serve_as(shared: &Arc<Shared>, stream: UnixStream, access: &Access) {
    // Delegations started on this connection whose bundle was not reported
    // written: if the connection ends first, they are withdrawn.
    let mut pending: Vec<Delegation> = Vec::new();
    serve_commands(shared, stream, access, &mut pending);
    for delegation in pending {
        agents::abandoned(shared, &delegation.id);
        eprintln!("pledge: the bundle of {} was not reported written: the delegation never existed", delegation.id);
    }
}

/// The writing end of a connection: replies and events are whole lines, one at a time.
type Out = Arc<Mutex<UnixStream>>;

/// A line that is not taken within the socket's write timeout closes the connection, for the commands and for the
/// events: part of it may be out, so that nothing may follow.
fn send(out: &Out, message: &Value) -> io::Result<()> {
    let mut stream = out.lock().map_err(|_| io::Error::other("the connection's lock is poisoned"))?;
    let written = write_line(&mut stream, message);
    if written.is_err() {
        // With the lock held, so that no other thread writes in between. It fails only where the connection is over.
        let _ = stream.shutdown(Shutdown::Both);
    }
    written
}

/// Tells the thread that pushes events that the connection is over.
struct Closing(Arc<AtomicBool>);

impl Drop for Closing {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

/// Writes what a subscription is handed until the connection ends, the subscriber is dropped, or a write fails;
/// `ended` is set when it stops, so that the connection may subscribe again.
fn push_events(out: &Out, closing: &AtomicBool, subscription: &Subscription, ended: &AtomicBool) {
    push_until_done(out, closing, subscription, ended);
    ended.store(true, Ordering::SeqCst);
}

fn push_until_done(out: &Out, closing: &AtomicBool, subscription: &Subscription, ended: &AtomicBool) {
    loop {
        match subscription.events.recv_timeout(Duration::from_secs(1)) {
            Ok(event) => {
                if send(out, &event).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                if closing.load(Ordering::SeqCst) {
                    return;
                }
            }
            Err(RecvTimeoutError::Disconnected) => {
                // What was waiting has been written. The subscriber reads the state again and subscribes again.
                if subscription.lost.load(Ordering::SeqCst) {
                    // Before the word goes out: a front end that answers it at once may subscribe again.
                    ended.store(true, Ordering::SeqCst);
                    let _ = send(out, &events::of_state("lost", json!({})));
                }
                return;
            }
        }
    }
}

fn serve_commands(shared: &Arc<Shared>, stream: UnixStream, access: &Access, pending: &mut Vec<Delegation>) {
    let Ok(mut lines) = LineReader::new(&stream) else { return };
    let Ok(writer) = stream.try_clone() else { return };
    // The timeout belongs to the socket, not to the handle: it holds for the events' thread too.
    let _ = writer.set_write_timeout(Some(WRITE_TIMEOUT));
    let out: Out = Arc::new(Mutex::new(writer));
    let closing = Closing(Arc::new(AtomicBool::new(false)));
    // Set by the thread that pushes events when it stops.
    let mut subscribed: Option<Arc<AtomicBool>> = None;
    let protocol_error = |error: &str| {
        let _ = send(&out, &json!({"schema_version": SCHEMA_VERSION, "type": "error", "error": error}));
    };
    loop {
        let mut line = match lines.next_line() {
            Ok(Some(line)) => line,
            Ok(None) | Err(LineError::Io(_) | LineError::Timeout) => return,
            Err(LineError::TooLong) => return protocol_error("line-too-long"),
        };
        let command = p_ermit::json::from_slice(&line);
        // `setup` carries a one-time code.
        wipe(&mut line);
        let command: Command = match command {
            Ok(command) => command,
            Err(_) => return protocol_error("malformed-line"),
        };
        if command.schema_version != SCHEMA_VERSION {
            return protocol_error("unsupported-version");
        }
        if command.message_type != "command" || !valid_reference(&command.reference) {
            return protocol_error("unknown-type");
        }
        let gone = || peer_gone(&stream);
        let mut started = None;
        let result = match access.check(&command.name) {
            Err(code) => Err(code),
            Ok(()) if command.name == "events.subscribe" => {
                let active = subscribed.as_ref().is_some_and(|ended| !ended.load(Ordering::SeqCst));
                subscribe(shared, command.args, active).map(|(data, subscription)| {
                    started = Some(subscription);
                    data
                })
            }
            Ok(()) => dispatch(shared, access, &command.name, command.args, pending, &gone),
        };
        let reply = reply_to(&command.reference, result);
        if send(&out, &reply).is_err() {
            return;
        }
        // After the reply: no event comes before the answer to the command that asked for them.
        if let Some(subscription) = started {
            let (out, closing, ended) = (Arc::clone(&out), Arc::clone(&closing.0), Arc::new(AtomicBool::new(false)));
            subscribed = Some(Arc::clone(&ended));
            thread::spawn(move || push_events(&out, &closing, &subscription, &ended));
        }
    }
}

/// The reply to the command with the reference `reference`.
fn reply_to(reference: &str, result: Result<Value, Code>) -> Value {
    match result {
        Ok(data) => {
            json!({"schema_version": SCHEMA_VERSION, "type": "reply", "ref": reference, "result": "ok", "data": data})
        }
        Err(code) => {
            json!({"schema_version": SCHEMA_VERSION, "type": "reply", "ref": reference, "result": "error", "error": code.as_str()})
        }
    }
}

/// The reference of `message` where it is the command `backup.target` without arguments and nothing else, in the form
/// of a line of this socket; `None` otherwise.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn target_request(message: &[u8]) -> Option<String> {
    let command: Command = p_ermit::json::from_slice(message).ok()?;
    let one = command.schema_version == SCHEMA_VERSION
        && command.message_type == "command"
        && valid_reference(&command.reference)
        && command.name == "backup.target"
        && arguments::<NoArgs>(command.args).is_ok();
    one.then_some(command.reference)
}

/// The reply this socket gives to `backup.target` with the reference `reference`, for the target service
/// (`target_service.rs`), which has judged who asks.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn target_reply(shared: &Shared, reference: &str) -> Value {
    reply_to(reference, crate::backup::target(shared))
}

/// `events.subscribe`: from the record's present end, so that the `seq` in the reply is the last entry that is not
/// delivered as an event. The events start after the reply.
fn subscribe(shared: &Shared, args: Value, active: bool) -> Result<(Value, Subscription), Code> {
    arguments::<NoArgs>(args)?;
    if active {
        return Err(Code::AlreadyExists);
    }
    // Under the record's lock, which every entry is written and published under.
    let (subscription, seq) = {
        let record = shared.record.lock().map_err(|_| Code::Unavailable)?;
        (shared.bus.subscribe(), record.last_seq())
    };
    Ok((json!({"seq": seq}), subscription))
}

/// Whether the other end has closed the connection. Anything it sent and nobody read yet says that it has not.
fn peer_gone(stream: &UnixStream) -> bool {
    let mut byte = [0_u8; 1];
    // SAFETY: `byte` is valid for the length given; the call only peeks and never waits.
    let n = unsafe {
        libc::recv(stream.as_raw_fd(), byte.as_mut_ptr().cast(), byte.len(), libc::MSG_PEEK | libc::MSG_DONTWAIT)
    };
    match n {
        0 => true,
        1.. => false,
        _ => {
            let kind = io::Error::last_os_error().kind();
            !matches!(kind, io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted)
        }
    }
}

fn arguments<T: for<'de> Deserialize<'de>>(args: Value) -> Result<T, Code> {
    serde_json::from_value(if args.is_null() { Value::Object(Map::new()) } else { args })
        .map_err(|_| Code::BadArguments)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoArgs {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateArgs {
    purpose: String,
    #[serde(default)]
    key_type: Option<String>,
    program: Option<String>,
    user: Option<String>,
    host_key: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FingerprintArgs {
    fingerprint: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProgramArgs {
    program: String,
    #[serde(default)]
    scope: Option<String>,
}

/// What a command that can change the VPN's state answered, after the subscribers were told what that state is.
fn vpn_changed(shared: &Shared, answer: Result<Value, Code>) -> Result<Value, Code> {
    shared.vpn_changed();
    answer
}

fn dispatch(
    shared: &Arc<Shared>,
    access: &Access,
    name: &str,
    args: Value,
    pending: &mut Vec<Delegation>,
    gone: &(dyn Fn() -> bool + Sync),
) -> Result<Value, Code> {
    match name {
        "status" => arguments::<NoArgs>(args).map(|_| status(shared, access)),
        "services.list" => {
            let after = arguments::<AfterArgs>(args)?.after.map(|s| (s.host, s.name));
            Ok(shared.services.page(&shared.approvals.config(), after, shared.now()))
        }
        "setup" => setup_job(shared, arguments(args)?, gone),
        "vpn.certificate" => vpn_changed(shared, crate::vpn_state::take(shared, arguments(args)?)),
        "vpn.profile" => vpn_changed(shared, arguments::<NoArgs>(args).and_then(|_| crate::vpn_state::profile(shared))),
        "vpn.retire" => vpn_changed(shared, arguments::<NoArgs>(args).and_then(|_| crate::vpn_retire::retire(shared))),
        "keys.list" => arguments::<NoArgs>(args).and_then(|_| keys_list(shared)),
        "keys.create" => keys_create(shared, access, arguments(args)?),
        "keys.retire" => keys_retire(shared, &arguments::<FingerprintArgs>(args)?.fingerprint),
        "backup.target" => arguments::<NoArgs>(args).and_then(|_| crate::backup::target(shared)),
        "programs.list" => arguments::<NoArgs>(args).and_then(|_| programs_list(shared)),
        "programs.admit" => {
            let args: ProgramArgs = arguments(args)?;
            if args.scope.as_deref().is_some_and(|scope| scope != "generally") {
                return Err(Code::BadArguments);
            }
            program_decision(shared, &args.program, ProgramChange::AdmitGenerally)
        }
        "programs.block" => program_decision(shared, &arguments::<ProgramArgs>(args)?.program, ProgramChange::Block),
        "programs.forget" => program_decision(shared, &arguments::<ProgramArgs>(args)?.program, ProgramChange::Forget),
        "agents.start" => {
            let (data, delegation) = agents::start(shared, arguments(args)?)?;
            pending.push(delegation);
            Ok(data)
        }
        "agents.delivered" => {
            let id = arguments::<DelegationArgs>(args)?.delegation;
            let at = pending.iter().position(|d| d.id == id).ok_or(Code::NotFound)?;
            agents::delivered(shared, pending.remove(at))
        }
        "agents.failed" => {
            let id = arguments::<DelegationArgs>(args)?.delegation;
            let at = pending.iter().position(|d| d.id == id).ok_or(Code::NotFound)?;
            agents::abandoned(shared, &pending.remove(at).id);
            Ok(json!({}))
        }
        "agents.list" => {
            let after = arguments::<AgentsAfterArgs>(args)?.after;
            Ok(agents::page(shared, after.as_deref()))
        }
        "agents.withdraw" => agents::withdraw(shared, &arguments::<DelegationArgs>(args)?.delegation),
        "record" => record_page(shared, arguments(args)?),
        "jobs.list" => arguments::<NoArgs>(args).map(|_| shared.jobs.list()),
        "jobs.cancel" => shared.jobs.cancel(&arguments::<JobArgs>(args)?.job),
        _ => Err(Code::UnknownCommand),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AfterArgs {
    #[serde(default)]
    after: Option<DelegatedService>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentsAfterArgs {
    #[serde(default)]
    after: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct JobArgs {
    job: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RecordArgs {
    #[serde(default)]
    after: Option<u64>,
    #[serde(default)]
    limit: Option<usize>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DelegationArgs {
    delegation: String,
}

/// Who performs the presence check of a key at each signature, as a front end needs to know it: `key` where the
/// key enforces it (Touch ID or the login password, which a front end can decline and never approve), `pledge` where
/// pledge's own dialog asks, `none` where nobody does.
fn presence_by(key: &KeyInfo) -> &'static str {
    if key.protection == Protection::Presence {
        return "key";
    }
    match key.meta.as_ref().map(|meta| meta.purpose.as_str()) {
        Some("shared" | "confirmed" | "delegation") => "pledge",
        _ => "none",
    }
}

fn key_json(key: &KeyInfo) -> Value {
    let meta = key.meta.as_ref();
    json!({
        "purpose": meta.map_or("unknown", |m| m.purpose.as_str()),
        "fingerprint": key.fingerprint,
        "public": key.public_line(),
        "created": meta.map_or("", |m| m.created.as_str()),
        "program": meta.and_then(|m| m.program.clone()),
        "use": meta.and_then(|m| m.use_.clone()),
        "protection": if key.protection == Protection::Presence { "presence" } else { "none" },
        "presence_by": presence_by(key),
        "ended": key.ended,
        "own": key.own,
    })
}

/// Every key a holder lists, pledge's own or not, as it stands now where the holders are free to say.
fn keys_list(shared: &Shared) -> Result<Value, Code> {
    if let Err(e) = shared.refresh_keys() {
        eprintln!("pledge: the keys could not be listed again: {e}");
    }
    let keys = shared.keys.read().map_err(|_| Code::Unavailable)?;
    let mut listed = json!({"keys": keys.iter().map(key_json).collect::<Vec<_>>()});
    // The VPN key is no purpose of the keys: a member of its own, where pledge holds one.
    if let Some(vpn) = crate::vpn_retire::listed(shared.state_dir()) {
        listed["vpn"] = vpn;
    }
    Ok(listed)
}

/// The presence check for an act that ends in no signature: by the holder where it can ask
/// (`adr/presence-for-acts-without-a-signature.md`), else on the terminal.
fn presence(shared: &Shared, question: &str) -> Result<(), Code> {
    presence_within(shared, question, &Wait::up_to(PRESENCE_TIMEOUT))
}

/// [`presence`], within `wait`.
pub(crate) fn presence_within(shared: &Shared, question: &str, wait: &Wait<'_>) -> Result<(), Code> {
    if shared.holders.asks() {
        return match shared.check(&Ask { words: question, wait }) {
            Ending::Done(()) => Ok(()),
            Ending::Declined | Ending::Closed(_) => Err(Code::PresenceDenied),
            Ending::CannotAskNow | Ending::Failed(_) | Ending::KeyEnded => Err(Code::Unavailable),
        };
    }
    match shared.dialogs.confirm(question, wait) {
        Outcome::Answer(true) => Ok(()),
        Outcome::Answer(false) | Outcome::Timeout => Err(Code::PresenceDenied),
        Outcome::Unavailable | Outcome::Cancelled => Err(Code::Unavailable),
    }
}

/// A word of a bound key's description: shown as it is, so it must be
/// showable, and it cannot hold a space or `@` that would make `user@host`
/// ambiguous.
pub(crate) fn plain(word: Option<&str>) -> Result<&str, Code> {
    word.filter(|w| !w.is_empty() && is_showable(w) && !w.contains([' ', '@'])).ok_or(Code::BadArguments)
}

/// `SHA256:` and the 43 characters of an unpadded base64 digest.
fn is_fingerprint(text: &str) -> bool {
    text.strip_prefix("SHA256:").is_some_and(|rest| {
        rest.len() == 43 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
    })
}

fn keys_create(shared: &Shared, access: &Access, args: CreateArgs) -> Result<Value, Code> {
    let key_type = match args.key_type.as_deref() {
        None => shared.default_key_type(),
        Some(name) => KeyType::from_name(name).ok_or(Code::BadArguments)?,
    };
    // A holder that asks makes P-256 keys only (`doc/holder-protocol.md`, section 4.1): said before anyone is asked.
    if shared.form == "holder" && key_type != KeyType::EcdsaP256 {
        return Err(Code::BadArguments);
    }
    let (meta, question) = match args.purpose.as_str() {
        "shared" => {
            if args.program.is_some() || args.user.is_some() || args.host_key.is_some() {
                return Err(Code::BadArguments);
            }
            (KeyMeta::of_purpose("shared"), format!("make a shared {} key", key_type.name()))
        }
        "bound" => {
            let program =
                args.program.as_deref().filter(|p| !p.is_empty() && is_showable(p)).ok_or(Code::BadArguments)?;
            // Where programs are named by their signature, a key is bound to a name that is one.
            if !access.names_a_program(program) {
                return Err(Code::BadArguments);
            }
            let user = plain(args.user.as_deref())?;
            // The host is fixed by its host key's fingerprint, always; a name is for showing only.
            let host_key = args.host_key.as_deref().filter(|f| is_fingerprint(f)).ok_or(Code::BadArguments)?;
            (
                KeyMeta::bound(program, user, host_key),
                format!(
                    "make a {} key for the program {program} to log in as {user} on the host with key {host_key}",
                    key_type.name()
                ),
            )
        }
        purpose @ ("confirmed" | "automatic" | "delegation" | "connection") => {
            if args.program.is_some() || args.user.is_some() || args.host_key.is_some() {
                return Err(Code::BadArguments);
            }
            if shared.key_with_purpose(purpose).is_some() {
                return Err(Code::AlreadyExists);
            }
            let what = match purpose {
                "confirmed" => "approvals the person was asked for",
                "automatic" => "approvals in mode automatic",
                "connection" => "signing in to the broker",
                _ => "an agent's certificate",
            };
            (
                KeyMeta::of_purpose(purpose),
                format!("make the {purpose} key, for {what} (never offered on the SSH agent socket)"),
            )
        }
        _ => return Err(Code::BadArguments),
    };
    presence(shared, &question)?;
    let _making = shared.lock_making().map_err(|_| Code::Unavailable)?;
    // One key per purpose, also if another was made while this question was open.
    if PURPOSES.contains(&args.purpose.as_str()) && shared.key_with_purpose(&args.purpose).is_some() {
        return Err(Code::AlreadyExists);
    }
    let key = shared.create_key(key_type, meta).map_err(|_| Code::Unavailable)?;
    shared.event("key-created", json!({"purpose": args.purpose, "key_fingerprint": key.fingerprint}));
    Ok(key_json(&key))
}

fn keys_retire(shared: &Shared, fingerprint: &str) -> Result<Value, Code> {
    let key = shared
        .keys
        .read()
        .map_err(|_| Code::Unavailable)?
        .iter()
        .find(|k| k.fingerprint == fingerprint)
        .cloned()
        .ok_or(Code::NotFound)?;
    let question = format!("retire the key {} (it is deleted)", key.fingerprint);
    // A key that asks is asked for by the holder itself when it is retired.
    if key.protection != Protection::Presence {
        presence(shared, &question)?;
    }
    // Not while a setup names the keys there are.
    let _making = shared.lock_making().map_err(|_| Code::Unavailable)?;
    let wait = Wait::up_to(PRESENCE_TIMEOUT);
    shared.retire_key(fingerprint, &Ask { words: &question, wait: &wait }).map_err(|e| match e {
        crate::error::Error::Refused(_) => Code::PresenceDenied,
        _ => Code::Unavailable,
    })?;
    shared.event(
        "key-retired",
        json!({"purpose": key.meta.as_ref().map(|m| m.purpose.clone()), "key_fingerprint": key.fingerprint}),
    );
    Ok(json!({}))
}

/// `status`: what this pledge is, and what this peer can do with it. A peer that may not see how pledge stands is
/// told no more than its version and the commands it may call.
fn status(shared: &Shared, access: &Access) -> Value {
    let mut data = if access.class() == Class::Person {
        crate::status::of(shared)
    } else {
        json!({"version": crate::version::VERSION, "release": crate::version::release(), "commit": crate::version::COMMIT})
    };
    data["protocol"] = json!({
        "schema_version": SCHEMA_VERSION,
        "commands": access.commands(),
        "events": access.events(),
        "jobs": if access.class() == Class::Person { vec!["setup"] } else { Vec::new() },
        "record_page": RECORD_PAGE_MAX,
    });
    data
}

/// `setup`, as a job. Bound to the connection, the reply comes when it ends (with the job's identifier beside what
/// it always held) and closing the connection cancels it. With `job`, the reply is the identifier at once and the
/// work goes on; `jobs.list` says how it ends.
fn setup_job(
    shared: &Arc<Shared>,
    args: crate::setup::SetupArgs,
    gone: &(dyn Fn() -> bool + Sync),
) -> Result<Value, Code> {
    let job = shared.jobs.start(shared, "setup");
    if args.detached() {
        let (shared, running) = (Arc::clone(shared), Arc::clone(&job));
        thread::spawn(move || {
            let result = crate::setup::run(&shared, args, &running, &|| running.cancelled());
            shared.jobs.finish(&shared, &running, &result);
        });
        return Ok(json!({"job": job.id()}));
    }
    let result = crate::setup::run(shared, args, &job, &|| gone() || job.cancelled());
    shared.jobs.finish(shared, &job, &result);
    result.map(|mut data| {
        if let Value::Object(members) = &mut data {
            members.insert("job".into(), job.id().into());
        }
        data
    })
}

/// `record`: the entries after `after` (from the start of what is kept if none is given), at most `limit`, in pages
/// that fit a line. `next` is what to ask `after` the next time, or null where there is no more. What the file says
/// of itself comes with every page: where it starts, where its chain breaks.
fn record_page(shared: &Shared, args: RecordArgs) -> Result<Value, Code> {
    let limit = args.limit.unwrap_or(100);
    if !(1..=RECORD_PAGE_MAX).contains(&limit) {
        return Err(Code::BadArguments);
    }
    let report =
        crate::record::read_and_verify(&shared.state_dir().join("record.jsonl")).map_err(|_| Code::Unavailable)?;
    let after = args.after.unwrap_or(0);
    let mut entries = Vec::new();
    let (mut bytes, mut next) = (0, None);
    for entry in report.entries.iter().filter(|entry| entry["seq"].as_u64().is_some_and(|seq| seq > after)) {
        let size = entry.to_string().len();
        if entries.len() == limit || (bytes + size > RECORD_PAGE_BYTES && !entries.is_empty()) {
            next = entries.last().map(|last: &Value| last["seq"].clone());
            break;
        }
        bytes += size;
        // An entry that cannot go in a line is said to be there and how large it is.
        entries.push(if size > RECORD_PAGE_BYTES / 2 {
            json!({"seq": entry["seq"], "too_large": true, "bytes": size})
        } else {
            entry.clone()
        });
    }
    let breaks: Vec<Value> =
        report.breaks.iter().take(20).map(|b| json!({"line": b.line, "problem": b.problem})).collect();
    Ok(json!({
        "entries": entries,
        "next": next,
        "starts_at": report.starts_at,
        "breaks": breaks,
        "breaks_total": report.breaks.len(),
        "clock_back": report.clock_back.len(),
    }))
}

fn programs_list(shared: &Shared) -> Result<Value, Code> {
    let policy = shared.policy.lock().map_err(|_| Code::Unavailable)?;
    let programs: Vec<Value> = policy
        .programs()
        .map(|(program, standing)| json!({"program": program, "state": if standing == Standing::Admitted { "admitted" } else { "blocked" }}))
        .collect();
    Ok(json!({"programs": programs}))
}

/// What a `programs.*` command changes about a program.
#[derive(Clone, Copy)]
enum ProgramChange {
    AdmitGenerally,
    Block,
    Forget,
}

impl ProgramChange {
    /// The question for the person if the change widens what `program` may do; `None` if it only narrows. The
    /// program comes last, so that none of pledge's words follow it.
    fn widening_question(self, policy: &Policy, program: &str) -> Option<String> {
        match self {
            Self::AdmitGenerally => Some(format!("admit generally the program {program}")),
            Self::Block => None,
            Self::Forget => (policy.standing(program) == Some(Standing::Blocked))
                .then(|| format!("forget the block on the program {program}")),
        }
    }

    fn apply(self, policy: &mut Policy, program: &str) {
        match self {
            Self::AdmitGenerally => {
                policy.admit(program, Admission::AdmitGenerally);
            }
            Self::Block => {
                policy.admit(program, Admission::Block);
            }
            Self::Forget => policy.forget(program),
        }
    }

    fn record(self, shared: &Shared, program: &str) {
        match self {
            Self::AdmitGenerally => {
                shared.event("program-admitted", json!({"program": program, "scope": "generally"}));
            }
            Self::Block => shared.event("program-blocked", json!({"program": program})),
            Self::Forget => shared.event("program-forgotten", json!({"program": program})),
        }
    }
}

/// What only narrows is applied at once. What widens (admitting generally, lifting a block) waits for the
/// person's yes in pledge's own dialog: a program that can write to this socket admits nothing.
fn program_decision(shared: &Shared, program: &str, change: ProgramChange) -> Result<Value, Code> {
    if program.is_empty() || !is_showable(program) {
        return Err(Code::BadArguments);
    }
    // Read and applied under one lock, so that a block set meanwhile is not lifted unasked.
    let question = {
        let mut policy = shared.policy.lock().map_err(|_| Code::Unavailable)?;
        let question = change.widening_question(&policy, program);
        if question.is_none() {
            change.apply(&mut policy, program);
        }
        question
    };
    if let Some(question) = question {
        presence(shared, &question)?;
        change.apply(&mut *shared.policy.lock().map_err(|_| Code::Unavailable)?, program);
    }
    shared.save_programs().map_err(|_| Code::Unavailable)?;
    change.record(shared, program);
    Ok(json!({}))
}

/// Why a command did not succeed, on the client's side.
#[derive(Debug, thiserror::Error)]
pub enum ClientError {
    /// The socket could not be used.
    #[error("{0}")]
    Io(#[from] io::Error),
    /// What came back is not a reply to the command.
    #[error("unexpected answer from pledge serve: {0}")]
    Protocol(String),
    /// pledge serve said no, with this code.
    #[error("pledge serve refused: {0}")]
    Refused(String),
}

/// The command line's end of `control.sock`.
pub struct Client {
    stream: UnixStream,
    lines: LineReader,
    next: u64,
}

impl Client {
    /// A client over a connection already made.
    #[must_use]
    pub fn from_stream(stream: UnixStream) -> Self {
        let lines = LineReader::new(&stream).expect("a socket can be cloned");
        Self { stream, lines, next: 1 }
    }

    /// Connects to the control socket at `path`.
    ///
    /// # Errors
    ///
    /// [`ClientError::Io`] if `pledge serve` is not there.
    pub fn connect(path: &Path) -> Result<Self, ClientError> {
        let stream = UnixStream::connect(path)?;
        let lines = LineReader::new(&stream)?;
        Ok(Self { stream, lines, next: 1 })
    }

    /// Sends a command and waits for its reply; returns its `data`.
    ///
    /// # Errors
    ///
    /// [`ClientError::Refused`] with the code if the command was refused.
    pub fn call(&mut self, name: &str, args: Value) -> Result<Value, ClientError> {
        let reference = self.next.to_string();
        self.next += 1;
        let mut message =
            json!({"schema_version": SCHEMA_VERSION, "type": "command", "ref": reference, "name": name, "args": null});
        message["args"] = args;
        let written = write_line(&mut self.stream, &message);
        // `setup` carries a one-time code.
        wipe_value(message);
        written?;
        let line = self
            .lines
            .next_line()
            .map_err(|e| ClientError::Protocol(format!("{e:?}")))?
            .ok_or_else(|| ClientError::Protocol("the connection ended".into()))?;
        let reply: Value = p_ermit::json::parse_slice(&line).map_err(|e| ClientError::Protocol(e.to_string()))?;
        if reply["type"] == "error" {
            return Err(ClientError::Protocol(reply["error"].as_str().unwrap_or("?").to_owned()));
        }
        if reply["type"] != "reply" || reply["ref"] != reference.as_str() {
            return Err(ClientError::Protocol("a reply to another command".into()));
        }
        match reply["result"].as_str() {
            Some("ok") => Ok(reply["data"].clone()),
            _ => Err(ClientError::Refused(reply["error"].as_str().unwrap_or("?").to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Read;
    use std::sync::Arc;
    use std::thread;

    use super::*;
    use crate::dialog::Answer;
    use crate::testing::Rig;
    use crate::testing::guard::{HANG_GUARD, holds, recv};
    use crate::ticks::Hand;

    fn connect(rig: &Rig) -> UnixStream {
        let (client, server) = UnixStream::pair().expect("pair");
        let shared = Arc::clone(&rig.shared);
        thread::spawn(move || serve(&shared, server));
        client
    }

    fn raw(stream: &mut UnixStream, text: &str) -> Value {
        stream.write_all(text.as_bytes()).expect("write");
        let mut line = String::new();
        BufReader::new(stream.try_clone().expect("clone")).read_line(&mut line).expect("read");
        serde_json::from_str(&line).expect("json")
    }

    fn command(name: &str, args: &Value) -> String {
        format!("{}\n", json!({"schema_version": 1, "type": "command", "ref": "1", "name": name, "args": args}))
    }

    fn call(stream: &mut UnixStream, name: &str, args: Value) -> Value {
        raw(stream, &command(name, &args))
    }

    #[test]
    fn keys_are_made_listed_and_retired_with_a_presence_check_and_recorded() {
        let rig = Rig::new([
            Outcome::Answer(Answer::Yes(true)),
            Outcome::Answer(Answer::Yes(true)),
            Outcome::Answer(Answer::Yes(true)),
        ]);
        let mut conn = connect(&rig);
        let made = call(&mut conn, "keys.create", json!({"purpose": "shared"}));
        assert_eq!(made["result"], "ok", "{made}");
        let fingerprint = made["data"]["fingerprint"].as_str().expect("fingerprint").to_owned();
        assert!(made["data"]["public"].as_str().expect("public").starts_with("ssh-ed25519 AAAA"));
        let bound = call(
            &mut conn,
            "keys.create",
            json!({"purpose": "bound", "key_type": "ecdsa-p256", "program": "/opt/preserve", "user": "u1", "host_key": "SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w"}),
        );
        assert_eq!(bound["data"]["use"], "login u1@SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w");
        let listed = call(&mut conn, "keys.list", json!({}));
        assert_eq!(listed["data"]["keys"].as_array().map(Vec::len), Some(2));
        assert_eq!(call(&mut conn, "keys.retire", json!({"fingerprint": fingerprint}))["result"], "ok");
        assert_eq!(call(&mut conn, "keys.list", json!({}))["data"]["keys"].as_array().map(Vec::len), Some(1));
        let events: Vec<_> = rig.record().iter().filter_map(|e| e["event"].as_str().map(str::to_owned)).collect();
        assert_eq!(events, ["key-created", "key-created", "key-retired"]);
        assert!(rig.shown()[0].contains("make a shared ed25519 key"), "{:?}", rig.shown());
    }

    const TEAM: &str = "TEAMTEAM01";
    const HOST_KEY: &str = "SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w";

    /// A connection of a release's pledge from the program `identifier` of its team.
    fn connect_from(rig: &Rig, identifier: &str) -> UnixStream {
        use crate::code_identity::Direct;
        use crate::control_rules::{PLEDGE, Rules};
        let own = Direct { name: format!("signed:{TEAM}:{PLEDGE}"), worth: Ok(()) };
        let peer = Direct { name: format!("signed:{TEAM}:{identifier}"), worth: Ok(()) };
        let access = Rules::for_release(Some(&own)).admit(Some(&peer)).expect("admitted");
        let (client, server) = UnixStream::pair().expect("pair");
        let shared = Arc::clone(&rig.shared);
        thread::spawn(move || serve_as(&shared, server, &access));
        client
    }

    fn engine() -> String {
        format!("signed:{TEAM}:{}", crate::control_rules::PRESERVE)
    }

    #[test]
    fn preserves_app_reads_status_keys_and_its_target_and_every_other_command_is_refused_unasked() {
        let rig = Rig::new([Outcome::Answer(Answer::Yes(true))]);
        let mut app = connect_from(&rig, crate::control_rules::PRESERVE_APP);
        let status = call(&mut app, "status", json!({}));
        assert_eq!(status["data"]["protocol"]["commands"], json!(["status", "keys.list", "backup.target"]));
        assert_eq!(
            (
                status["data"]["protocol"]["events"].as_bool(),
                status["data"]["protocol"]["jobs"].as_array().map(Vec::len)
            ),
            (Some(false), Some(0))
        );
        // What it may not see of how pledge stands is not told.
        for hidden in ["person", "site", "broker", "agent_socket", "keys", "programs"] {
            assert!(status["data"].get(hidden).is_none(), "{hidden}");
        }
        assert!(status["data"]["version"].is_string());
        for (name, args) in [
            ("programs.admit", json!({"program": "/bin/sh", "scope": "generally"})),
            ("programs.block", json!({"program": "/bin/sh"})),
            ("programs.list", json!({})),
            ("keys.retire", json!({"fingerprint": HOST_KEY})),
            ("record", json!({})),
            ("jobs.list", json!({})),
            ("events.subscribe", json!({})),
            ("agents.list", json!({})),
            ("vpn.retire", json!({})),
            ("keys.create", json!({"purpose": "shared"})),
            // Its engine's bound key too: pledge makes that one at setup, and the app makes no key.
            ("keys.create", json!({"purpose": "bound", "program": engine(), "user": "u1", "host_key": HOST_KEY})),
        ] {
            let reply = call(&mut app, name, args);
            assert_eq!(
                (reply["result"].as_str(), reply["error"].as_str()),
                (Some("error"), Some("refused")),
                "{name} {reply}"
            );
        }
        assert!(rig.shown().is_empty(), "nobody was asked for what was refused: {:?}", rig.shown());
        assert_eq!(call(&mut app, "keys.list", json!({}))["data"]["keys"].as_array().map(Vec::len), Some(0));
    }

    #[test]
    fn preserves_engine_is_refused_every_command_the_backup_target_too() {
        let rig = Rig::new([]);
        let mut daemon = connect_from(&rig, crate::control_rules::PRESERVE);
        for name in ["backup.target", "status", "keys.list", "keys.create", "record", "events.subscribe"] {
            assert_eq!(call(&mut daemon, name, json!({}))["error"], "refused", "{name}");
        }
        assert!(rig.shown().is_empty(), "{:?}", rig.shown());
    }

    #[test]
    fn pledges_own_programs_may_say_everything_and_a_bound_key_is_for_a_name_that_a_signature_gives() {
        let rig = Rig::new([Outcome::Answer(Answer::Yes(true)), Outcome::Answer(Answer::Yes(true))]);
        for identifier in [crate::control_rules::PLEDGE, crate::control_rules::PLEDGE_APP] {
            let mut person = connect_from(&rig, identifier);
            let status = call(&mut person, "status", json!({}));
            assert_eq!(
                status["data"]["protocol"]["commands"].as_array().map(Vec::len),
                Some(crate::control_rules::COMMANDS.len())
            );
            assert_eq!(status["data"]["protocol"]["events"], true);
            assert_eq!(status["data"]["protocol"]["jobs"], json!(["setup"]));
            assert!(status["data"]["keys"].is_number(), "the whole status");
        }
        let mut person = connect_from(&rig, crate::control_rules::PLEDGE);
        let bound = |program: &str| json!({"purpose": "bound", "program": program, "user": "u1", "host_key": HOST_KEY});
        // A path is a name that anything can stand on.
        assert_eq!(call(&mut person, "keys.create", bound("/usr/bin/ssh"))["error"], "bad-arguments");
        assert_eq!(call(&mut person, "keys.create", bound("apple:com.apple.ssh"))["error"], "bad-arguments");
        assert_eq!(call(&mut person, "keys.create", bound(&engine()))["result"], "ok");
        assert_eq!(call(&mut person, "keys.create", bound("adhoc:aa11:/tmp/tool"))["result"], "ok");
        // Another program of the team, or a program of no team, is not let in at all (`control_rules.rs`).
    }

    #[test]
    fn every_command_of_the_table_is_dispatched_and_a_name_that_is_not_in_it_is_unknown() {
        let rig = Rig::new([]);
        let mut conn = connect(&rig);
        for (name, _) in crate::control_rules::COMMANDS {
            let reply = call(&mut conn, name, json!({"unknown_member": 1}));
            assert_ne!(reply["error"], "unknown-command", "{name}");
            assert_eq!(reply["type"], "reply", "{name}");
        }
        assert_eq!(call(&mut conn, "keys.no-such", json!({}))["error"], "unknown-command");
    }

    #[test]
    fn a_key_says_who_performs_its_presence_check() {
        let rig = Rig::new([]);
        for purpose in ["shared", "confirmed", "delegation", "bound", "automatic", "connection"] {
            rig.key(KeyMeta::of_purpose(purpose));
        }
        let mut conn = connect(&rig);
        let listed = call(&mut conn, "keys.list", json!({}));
        let by: std::collections::BTreeMap<String, String> = listed["data"]["keys"]
            .as_array()
            .expect("keys")
            .iter()
            .map(|key| {
                (
                    key["purpose"].as_str().expect("purpose").to_owned(),
                    key["presence_by"].as_str().expect("by").to_owned(),
                )
            })
            .collect();
        for (purpose, expected) in [
            ("shared", "pledge"),
            ("confirmed", "pledge"),
            ("delegation", "pledge"),
            ("bound", "none"),
            ("automatic", "none"),
            ("connection", "none"),
        ] {
            assert_eq!(by[purpose], expected, "{purpose}");
        }
    }

    #[test]
    fn the_record_is_read_over_the_socket_in_pages_with_what_the_file_says_of_itself() {
        let rig = Rig::new([]);
        let mut conn = connect(&rig);
        for n in 0..5 {
            rig.shared.event("probe", json!({"n": n}));
        }
        let all = rig.record();
        let first = call(&mut conn, "record", json!({"limit": 2}));
        assert_eq!(first["data"]["entries"], json!(all[..2]), "{first}");
        assert_eq!(first["data"]["next"], 2);
        let rest = call(&mut conn, "record", json!({"after": 2, "limit": 10}));
        assert_eq!(rest["data"]["entries"], json!(all[2..]));
        assert_eq!(
            (
                rest["data"]["next"].is_null(),
                rest["data"]["breaks_total"].as_u64(),
                rest["data"]["starts_at"].is_null()
            ),
            (true, Some(0), true)
        );
        for bad in [json!({"limit": 0}), json!({"limit": 201}), json!({"after": "1"}), json!({"path": "/etc/passwd"})] {
            assert_eq!(call(&mut conn, "record", bad)["error"], "bad-arguments");
        }
        // An entry too large for a line is said to be there; a page stays within what a line can hold.
        rig.shared.event("big", json!({"text": "x".repeat(40 * 1024)}));
        rig.shared.event("after-big", json!({}));
        let page = call(&mut conn, "record", json!({"after": 5}));
        assert_eq!(
            page["data"]["entries"][0],
            json!({"seq": 6, "too_large": true, "bytes": page["data"]["entries"][0]["bytes"]})
        );
        assert!(page["data"]["entries"][0]["bytes"].as_u64() > Some(40 * 1024));
        assert_eq!(page["data"]["entries"][1]["event"], "after-big");
        // Where the chain breaks the page says so, and keeps going.
        let path = rig.dir.path().join("record.jsonl");
        let mut text = std::fs::read_to_string(&path).expect("record");
        text.push_str("not json\n");
        std::fs::write(&path, text).expect("write");
        let broken = call(&mut conn, "record", json!({"after": 100}));
        assert_eq!(broken["data"]["breaks_total"], 1, "{broken}");
        assert_eq!(broken["data"]["breaks"][0]["problem"], "not a JSON object");
    }

    /// The lines of one connection, read as they come: what a read takes beyond a line is kept for the next.
    struct Lines(BufReader<UnixStream>);

    impl Lines {
        fn of(stream: &UnixStream) -> Self {
            stream.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
            Self(BufReader::new(stream.try_clone().expect("clone")))
        }

        fn next(&mut self) -> Value {
            let mut line = String::new();
            self.0.read_line(&mut line).expect("a line");
            serde_json::from_str(&line).expect("json")
        }
    }

    #[test]
    fn events_are_the_entries_of_the_record_from_the_reply_on_and_every_subscriber_gets_them() {
        let rig = Rig::new([Outcome::Answer(Answer::Yes(true))]);
        rig.shared.event("before", json!({}));
        let (mut first, mut second) = (connect(&rig), connect(&rig));
        let (mut first_lines, mut second_lines) = (Lines::of(&first), Lines::of(&second));
        let reply = call(&mut first, "events.subscribe", json!({}));
        assert_eq!((reply["result"].as_str(), reply["data"]["seq"].as_u64()), (Some("ok"), Some(1)), "{reply}");
        assert_eq!(call(&mut second, "events.subscribe", json!({}))["data"]["seq"], 1);
        assert_eq!(call(&mut first, "events.subscribe", json!({}))["error"], "already-exists");
        // A command's own entry arrives as an event, with its `seq`, the same entry that `record` gives.
        let mut maker = connect(&rig);
        assert_eq!(call(&mut maker, "keys.create", json!({"purpose": "shared"}))["result"], "ok");
        for lines in [&mut first_lines, &mut second_lines] {
            let event = lines.next();
            assert_eq!(
                (event["type"].as_str(), event["name"].as_str(), event["seq"].as_u64()),
                (Some("event"), Some("key-created"), Some(2)),
                "{event}"
            );
            assert_eq!(event["data"], rig.record()[1]);
        }
        // Commands and replies go on on a connection that is subscribed.
        assert_eq!(call(&mut first, "keys.list", json!({}))["data"]["keys"].as_array().map(Vec::len), Some(1));
    }

    #[test]
    fn a_subscriber_that_does_not_keep_up_is_told_it_lost_events_and_may_subscribe_again() {
        let rig = Rig::new([]);
        let (mut slow, server) = UnixStream::pair().expect("pair");
        let (shared, its_end) = (Arc::clone(&rig.shared), server.try_clone().expect("clone"));
        thread::spawn(move || serve(&shared, server));
        let mut lines = Lines::of(&slow);
        assert_eq!(call(&mut slow, "events.subscribe", json!({}))["result"], "ok");
        // No write to this front end gives up by itself: a writer of the record that waited for it would never go on.
        its_end.set_write_timeout(None).expect("no limit");
        // Written without the flush of each entry, which on a Mac alone takes more than the time judged here.
        rig.shared.record.lock().expect("record").unflushed();
        // Nobody reads: the socket buffer and the queue fill, and the subscriber is dropped, never waited for.
        let padding = "x".repeat(8 * 1024);
        let (shared, (done, written)) = (Arc::clone(&rig.shared), std::sync::mpsc::channel());
        thread::spawn(move || {
            for n in 0..(crate::events::QUEUE as u64 + 64) {
                shared.event("probe", json!({"n": n, "padding": padding}));
            }
            done.send(()).expect("the test waits");
        });
        recv("writing the record never waits for a front end", &written);
        let mut last = 0;
        loop {
            let event = lines.next();
            if event["name"] == "lost" {
                break;
            }
            assert!(event["seq"].as_u64() > Some(last), "in order");
            last = event["seq"].as_u64().expect("seq");
        }
        // What it missed is in the record, from where it stopped.
        let mut conn = connect(&rig);
        let page = call(&mut conn, "record", json!({"after": last, "limit": 1}));
        assert_eq!(page["data"]["entries"][0]["seq"].as_u64(), Some(last + 1));
        assert_eq!(call(&mut slow, "events.subscribe", json!({}))["result"], "ok", "again");
    }

    #[test]
    fn a_connection_that_does_not_take_a_line_is_closed() {
        let (mut front_end, server) = UnixStream::pair().expect("pair");
        // Set while both ends are there: macOS refuses it on a socket whose peer has gone.
        front_end.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
        server.set_write_timeout(Some(Duration::from_millis(200))).expect("timeout");
        let out: Out = Arc::new(Mutex::new(server));
        // Nobody reads: the buffer fills, and a write runs into the timeout.
        let line = json!({"padding": "x".repeat(8 * 1024)});
        assert!((0..4096).any(|_| send(&out, &line).is_err()), "the socket's buffer has an end");
        // The end comes after what was written, part of a line perhaps, although `out` still holds the socket.
        front_end.read_to_end(&mut Vec::new()).expect("closed, not only silent");
    }

    #[test]
    fn without_a_yes_nothing_is_made_and_without_a_terminal_it_is_unavailable() {
        let rig = Rig::new([Outcome::Answer(Answer::Yes(false)), Outcome::Timeout]);
        let mut conn = connect(&rig);
        for expected in ["presence-denied", "presence-denied", "unavailable"] {
            let reply = call(&mut conn, "keys.create", json!({"purpose": "shared"}));
            assert_eq!((reply["result"].as_str(), reply["error"].as_str()), (Some("error"), Some(expected)));
        }
        assert_eq!(call(&mut conn, "keys.list", json!({}))["data"]["keys"].as_array().map(Vec::len), Some(0));
    }

    fn programs(conn: &mut UnixStream) -> Value {
        call(conn, "programs.list", json!({}))["data"]["programs"].clone()
    }

    #[test]
    fn decisions_about_programs_are_made_listed_remembered_and_recorded_and_what_widens_is_confirmed() {
        let rig = Rig::new([Outcome::Answer(Answer::Yes(true)), Outcome::Answer(Answer::Yes(true))]);
        let mut conn = connect(&rig);
        assert_eq!(
            call(&mut conn, "programs.admit", json!({"program": "/usr/bin/git", "scope": "generally"}))["result"],
            "ok"
        );
        assert_eq!(call(&mut conn, "programs.block", json!({"program": "/usr/bin/curl"}))["result"], "ok");
        assert_eq!(
            programs(&mut conn),
            json!([{"program": "/usr/bin/curl", "state": "blocked"}, {"program": "/usr/bin/git", "state": "admitted"}])
        );
        assert_eq!(call(&mut conn, "programs.forget", json!({"program": "/usr/bin/curl"}))["result"], "ok");
        assert_eq!(programs(&mut conn).as_array().map(Vec::len), Some(1));
        let saved = std::fs::read_to_string(rig.dir.path().join("programs.json")).expect("saved");
        assert!(saved.contains("admitted") && !saved.contains("blocked"), "{saved}");
        let events: Vec<_> = rig.record().iter().filter_map(|e| e["event"].as_str().map(str::to_owned)).collect();
        assert_eq!(events, ["program-admitted", "program-blocked", "program-forgotten"]);
        assert_eq!(
            rig.shown(),
            [
                "confirm admit generally the program /usr/bin/git",
                "confirm forget the block on the program /usr/bin/curl"
            ],
            "the block asked nothing"
        );
    }

    #[test]
    fn without_the_persons_yes_a_socket_writer_admits_nothing_and_lifts_no_block() {
        let rig =
            Rig::new([Outcome::Answer(Answer::Yes(false)), Outcome::Timeout, Outcome::Answer(Answer::Yes(false))]);
        let mut conn = connect(&rig);
        assert_eq!(call(&mut conn, "programs.block", json!({"program": "/usr/bin/curl"}))["result"], "ok");
        for (name, program) in [
            ("programs.admit", "/usr/bin/git"),
            ("programs.admit", "/usr/bin/git"),
            ("programs.forget", "/usr/bin/curl"),
        ] {
            let reply = call(&mut conn, name, json!({"program": program}));
            assert_eq!(reply["error"], "presence-denied", "{name} {program}");
        }
        assert_eq!(programs(&mut conn), json!([{"program": "/usr/bin/curl", "state": "blocked"}]));
        let saved = std::fs::read_to_string(rig.dir.path().join("programs.json")).expect("saved");
        assert!(!saved.contains("/usr/bin/git"), "{saved}");
        let events: Vec<_> = rig.record().iter().filter_map(|e| e["event"].as_str().map(str::to_owned)).collect();
        assert_eq!(events, ["program-blocked"]);
    }

    #[test]
    fn bad_commands_get_their_own_codes_and_the_connection_goes_on() {
        let rig = Rig::new([]);
        let mut conn = connect(&rig);
        for (name, args, code) in [
            ("nonsense", json!({}), "unknown-command"),
            ("status", json!({"extra": 1}), "bad-arguments"),
            ("keys.create", json!({"purpose": "other"}), "bad-arguments"),
            (
                "keys.create",
                json!({"purpose": "bound", "program": "p", "user": "a b", "host_key": "SHA256:1T2d+o1uviO6G2bFXBL66gkeZjLHNtJDENGwH+Q0A+w"}),
                "bad-arguments",
            ),
            (
                "keys.create",
                json!({"purpose": "bound", "program": "p", "user": "u", "host_key": "SHA256:short"}),
                "bad-arguments",
            ),
            ("keys.create", json!({"purpose": "shared", "key_type": "rsa"}), "bad-arguments"),
            ("keys.retire", json!({"fingerprint": "SHA256:none"}), "not-found"),
            ("programs.admit", json!({"program": "p", "scope": "once"}), "bad-arguments"),
            ("programs.block", json!({"program": "evil\u{202E}"}), "bad-arguments"),
            ("programs.block", json!({}), "bad-arguments"),
        ] {
            let reply = call(&mut conn, name, args.clone());
            assert_eq!(reply["error"], code, "{name} {args}");
        }
        assert_eq!(call(&mut conn, "status", Value::Null)["data"]["form"], "files");
    }

    #[test]
    fn protocol_violations_get_one_error_and_the_connection_is_closed() {
        let rig = Rig::new([]);
        for (text, expected) in [
            ("not json\n".to_owned(), "malformed-line"),
            (
                "{\"schema_version\":1,\"type\":\"command\",\"ref\":\"1\",\"name\":\"status\",\"name\":\"keys.list\"}\n".to_owned(),
                "malformed-line",
            ),
            (
                format!(
                    "{}\n",
                    json!({"schema_version": 1, "type": "command", "ref": "1", "name": "status", "extra": 1})
                ),
                "malformed-line",
            ),
            (
                format!("{}\n", json!({"schema_version": 2, "type": "command", "ref": "1", "name": "status"})),
                "unsupported-version",
            ),
            (
                format!("{}\n", json!({"schema_version": 1, "type": "request", "ref": "1", "name": "status"})),
                "unknown-type",
            ),
            (
                format!("{}\n", json!({"schema_version": 1, "type": "command", "ref": "a b", "name": "status"})),
                "unknown-type",
            ),
            (format!("{}\n", "x".repeat(MAX_LINE + 10)), "line-too-long"),
        ] {
            let mut conn = connect(&rig);
            let reply = raw(&mut conn, &text);
            assert_eq!(
                (reply["type"].as_str(), reply["error"].as_str()),
                (Some("error"), Some(expected)),
                "{}",
                &text[..text.len().min(40)]
            );
            let mut rest = String::new();
            assert_eq!(BufReader::new(conn).read_line(&mut rest).expect("eof"), 0, "closed");
        }
    }

    #[test]
    fn the_line_reader_enforces_its_limits() {
        let (mut a, b) = UnixStream::pair().expect("pair");
        let mut reader = LineReader::new(&b).expect("reader");
        a.write_all(b"one\ntwo\npart").expect("write");
        assert_eq!(reader.next_line().expect("line"), Some(b"one".to_vec()));
        assert_eq!(reader.next_line().expect("line"), Some(b"two".to_vec()));
        a.write_all(b"ial\n").expect("write");
        assert_eq!(reader.next_line().expect("line"), Some(b"partial".to_vec()));
        let writer = thread::spawn(move || {
            let _ = a.write_all(&vec![b'x'; MAX_LINE + 1]);
        });
        let outcome = reader.next_line();
        assert!(matches!(outcome, Err(LineError::TooLong)), "{outcome:?}");
        drop(reader);
        writer.join().expect("writer");
        let (mut c, d) = UnixStream::pair().expect("pair");
        let mut reader = LineReader::new(&d).expect("reader");
        c.write_all(b"ab").expect("write");
        drop(c);
        assert!(matches!(reader.next_line(), Err(LineError::Io(_))), "cut off inside a line");
        assert_eq!(LineReader::new(&UnixStream::pair().expect("pair").1).map(|_| ()).ok(), Some(()));
    }

    #[test]
    fn a_line_that_does_not_end_in_time_is_a_timeout_but_silence_between_lines_is_not() {
        let clocked = |socket: &UnixStream| {
            let (mut reader, hand) = (LineReader::new(socket).expect("reader"), Hand::new());
            reader.ticks = hand.ticks();
            (reader, hand)
        };
        // A line has begun; its time passes before its end comes.
        let (mut a, b) = UnixStream::pair().expect("pair");
        let (mut reader, hand) = clocked(&b);
        let reading = thread::spawn(move || reader.next_line());
        a.write_all(b"begun").expect("write");
        holds("the line's time has begun", || hand.all_looks() >= 1);
        hand.advance(LINE_TIMEOUT);
        a.write_all(b"more").expect("write");
        assert!(matches!(reading.join().expect("thread"), Err(LineError::Timeout)));
        // Before a line's first byte no time runs, and the socket has no limit then.
        let (mut c, d) = UnixStream::pair().expect("pair");
        let (mut reader, hand) = clocked(&d);
        hand.advance(LINE_TIMEOUT * 360);
        c.write_all(b"late\n").expect("write");
        assert_eq!(reader.next_line().expect("line"), Some(b"late".to_vec()), "no timeout before the first byte");
        assert_eq!(d.read_timeout().expect("the socket's limit"), None);
    }

    #[test]
    fn the_client_gets_data_and_refusals() {
        let rig = Rig::new([]);
        let (client_side, server_side) = UnixStream::pair().expect("pair");
        let shared = Arc::clone(&rig.shared);
        thread::spawn(move || serve(&shared, server_side));
        let mut client = Client { lines: LineReader::new(&client_side).expect("reader"), stream: client_side, next: 1 };
        assert_eq!(client.call("status", json!({})).expect("status")["form"], "files");
        assert!(
            matches!(client.call("keys.retire", json!({"fingerprint": "x"})), Err(ClientError::Refused(code)) if code == "not-found")
        );
    }
}
