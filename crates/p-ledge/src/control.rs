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
use std::os::unix::io::AsRawFd as _;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::agent::text::is_showable;
use crate::agents;
use crate::delegations::{DelegatedService, Delegation};
use crate::dialog::{Outcome, Wait};
use crate::holder::{Ask, Ending, KeyType, Protection};
use crate::policy::{Admission, Policy, Standing, login_use};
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
}

impl LineReader {
    /// A reader over `socket`.
    ///
    /// # Errors
    ///
    /// The operating system's error if the socket cannot be cloned.
    pub fn new(socket: &UnixStream) -> io::Result<Self> {
        Ok(Self { reader: BufReader::new(socket.try_clone()?), socket: socket.try_clone()?, timeout: LINE_TIMEOUT })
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
                    self.timeout.checked_sub(at.elapsed()).filter(|left| !left.is_zero()).ok_or(LineError::Timeout)?,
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
            started.get_or_insert_with(Instant::now);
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
            Self::BadConfig => "bad-config",
            Self::Unfinished => "unfinished",
            Self::IncompleteConfig => "incomplete-config",
            Self::KeyEnded => "key-ended",
            Self::Changed => "changed",
        }
    }
}

/// Serves one connection until it ends. The caller has checked that the peer
/// is the person's own user.
pub fn serve(shared: &Arc<Shared>, stream: UnixStream) {
    // Delegations started on this connection whose bundle was not reported
    // written: if the connection ends first, they are withdrawn.
    let mut pending: Vec<Delegation> = Vec::new();
    serve_commands(shared, stream, &mut pending);
    for delegation in pending {
        agents::abandoned(shared, &delegation.id);
        eprintln!("pledge: the bundle of {} was not reported written: the delegation never existed", delegation.id);
    }
}

fn serve_commands(shared: &Arc<Shared>, mut stream: UnixStream, pending: &mut Vec<Delegation>) {
    let Ok(mut lines) = LineReader::new(&stream) else { return };
    let protocol_error = |stream: &mut UnixStream, error: &str| {
        let _ = write_line(stream, &json!({"schema_version": SCHEMA_VERSION, "type": "error", "error": error}));
    };
    loop {
        let mut line = match lines.next_line() {
            Ok(Some(line)) => line,
            Ok(None) | Err(LineError::Io(_) | LineError::Timeout) => return,
            Err(LineError::TooLong) => return protocol_error(&mut stream, "line-too-long"),
        };
        let command = p_ermit::json::from_slice(&line);
        // `setup` carries a one-time code.
        wipe(&mut line);
        let command: Command = match command {
            Ok(command) => command,
            Err(_) => return protocol_error(&mut stream, "malformed-line"),
        };
        if command.schema_version != SCHEMA_VERSION {
            return protocol_error(&mut stream, "unsupported-version");
        }
        if command.message_type != "command" || !valid_reference(&command.reference) {
            return protocol_error(&mut stream, "unknown-type");
        }
        let gone = || peer_gone(&stream);
        let reply = match dispatch(shared, &command.name, command.args, pending, &gone) {
            Ok(data) => {
                json!({"schema_version": SCHEMA_VERSION, "type": "reply", "ref": command.reference, "result": "ok", "data": data})
            }
            Err(code) => {
                json!({"schema_version": SCHEMA_VERSION, "type": "reply", "ref": command.reference, "result": "error", "error": code.as_str()})
            }
        };
        if write_line(&mut stream, &reply).is_err() {
            return;
        }
    }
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

fn dispatch(
    shared: &Arc<Shared>,
    name: &str,
    args: Value,
    pending: &mut Vec<Delegation>,
    gone: &(dyn Fn() -> bool + Sync),
) -> Result<Value, Code> {
    match name {
        "status" => arguments::<NoArgs>(args).map(|_| crate::status::of(shared)),
        "services.list" => {
            let after = arguments::<AfterArgs>(args)?.after.map(|s| (s.host, s.name));
            Ok(shared.services.page(&shared.approvals.config(), after, shared.now()))
        }
        "setup" => crate::setup::run(shared, arguments(args)?, gone),
        "vpn.certificate" => crate::vpn_state::take(shared, arguments(args)?),
        "vpn.profile" => arguments::<NoArgs>(args).and_then(|_| crate::vpn_state::profile(shared)),
        "vpn.retire" => arguments::<NoArgs>(args).and_then(|_| crate::vpn_retire::retire(shared)),
        "keys.list" => arguments::<NoArgs>(args).and_then(|_| keys_list(shared)),
        "keys.create" => keys_create(shared, arguments(args)?),
        "keys.retire" => keys_retire(shared, &arguments::<FingerprintArgs>(args)?.fingerprint),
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
struct DelegationArgs {
    delegation: String,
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
fn plain(word: Option<&str>) -> Result<&str, Code> {
    word.filter(|w| !w.is_empty() && is_showable(w) && !w.contains([' ', '@'])).ok_or(Code::BadArguments)
}

/// `SHA256:` and the 43 characters of an unpadded base64 digest.
fn is_fingerprint(text: &str) -> bool {
    text.strip_prefix("SHA256:").is_some_and(|rest| {
        rest.len() == 43 && rest.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/'))
    })
}

fn keys_create(shared: &Shared, args: CreateArgs) -> Result<Value, Code> {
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
            let user = plain(args.user.as_deref())?;
            // The host is fixed by its host key's fingerprint, always; a name is for showing only.
            let host_key = args.host_key.as_deref().filter(|f| is_fingerprint(f)).ok_or(Code::BadArguments)?;
            (
                KeyMeta {
                    purpose: "bound".into(),
                    program: Some(program.to_owned()),
                    use_: Some(login_use(user, host_key)),
                    comment: format!("pledge bound {user}@{host_key}"),
                    key_type: String::new(),
                    created: String::new(),
                },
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
    let _making = shared.making.lock().map_err(|_| Code::Unavailable)?;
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
    let _making = shared.making.lock().map_err(|_| Code::Unavailable)?;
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
    use std::sync::Arc;
    use std::thread;

    use super::*;
    use crate::dialog::Answer;
    use crate::testing::Rig;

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
        let (mut a, b) = UnixStream::pair().expect("pair");
        let mut reader = LineReader::new(&b).expect("reader");
        reader.timeout = Duration::from_millis(150);
        a.write_all(b"begun").expect("write");
        assert!(matches!(reader.next_line(), Err(LineError::Timeout)));
        let (mut c, d) = UnixStream::pair().expect("pair");
        let mut reader = LineReader::new(&d).expect("reader");
        reader.timeout = Duration::from_millis(100);
        let late = thread::spawn(move || {
            thread::sleep(Duration::from_millis(400));
            c.write_all(b"late\n").expect("write");
        });
        assert_eq!(reader.next_line().expect("line"), Some(b"late".to_vec()), "no timeout before the first byte");
        late.join().expect("thread");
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
