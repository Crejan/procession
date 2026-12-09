//! The key holder: the process that holds the keys and parses nothing
//! (`SPEC.md`, section 7).
//!
//! `pledge serve` (the reader) reads, checks and decides. It starts a key
//! holder as a child and talks to it over one connection of a Unix socket
//! no path leads to (the holder's standard input is the listening end), or
//! connects to the Mac holder's service (`holder_service.rs`), in the
//! protocol of `doc/holder-protocol.md`, whose examples are checked
//! against this code. The holder receives *what to sign, with which
//! key, and which words to show* and signs it; it never looks inside the data.
//! The reader never opens a key file.
//!
//! The holder in files (`pledge key-holder`, [`serve_holder`]) asks nothing:
//! every key it makes has protection none, and the reader asks on its
//! terminal instead. In this development form both run as the same user, so
//! the separation protects nothing against that user; it is kept so that it
//! is there when the keys move into hardware.
//!
//! A key is a PKCS#8 file `<id>.pk8` (mode 0600) with a `<id>.meta` file the
//! holder stores and returns unread: the reader's description of the key's
//! purpose.

use std::fs;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd as _, AsRawFd as _, OwnedFd};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use p_act::peer::Peer;
use p_ermit::spawn::StdioOnly as _;
use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair, Ed25519KeyPair, KeyPair};

use crate::agent::host_key::fingerprint;
use crate::agent::message::{self, FrameError, read_message};
use crate::agent::wire::{Reader, put_mpint, put_string, put_u32, put_u64, strings};
use crate::dialog::Wait;
use crate::error::{Error, Result};
use crate::paths::{Scratch, check_private, random_name};

/// The version of `doc/holder-protocol.md` this code speaks (section 8).
pub const VERSION: u32 = 1;
/// The most characters of words a holder takes (section 6).
pub const MAX_WORDS_CHARS: usize = 259;
/// How long the reader waits for a reply after it sent stop before it takes the holder as broken (section 7).
pub const STOP_GRACE: Duration = Duration::from_secs(5);

const OP_LIST: u8 = 1;
const OP_SIGN: u8 = 2;
const OP_CREATE: u8 = 3;
const OP_RETIRE: u8 = 4;
const OP_VERSION: u8 = 5;
const OP_CHECK: u8 = 6;
const OP_STOP: u8 = 7;
const STATUS_OK: u8 = 0;
const STATUS_ERROR: u8 = 1;

/// The key types pledge makes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyType {
    /// `ssh-ed25519`
    Ed25519,
    /// `ecdsa-sha2-nistp256`
    EcdsaP256,
}

impl KeyType {
    /// The name used on the command line, in key files and in the protocol.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Ed25519 => "ed25519",
            Self::EcdsaP256 => "ecdsa-p256",
        }
    }

    /// The type from [`name`](Self::name).
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "ed25519" => Some(Self::Ed25519),
            "ecdsa-p256" => Some(Self::EcdsaP256),
            _ => None,
        }
    }
}

/// Whether a key asks the person at every signature (protocol section 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protection {
    /// It signs without asking.
    None,
    /// Every signature asks: Touch ID, or the login password.
    Presence,
}

impl Protection {
    fn byte(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Presence => 1,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0 => Some(Self::None),
            1 => Some(Self::Presence),
            _ => None,
        }
    }
}

/// What a key is for, as the holder keeps it (protocol section 4.1; `SPEC.md` section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyPurpose {
    /// Not kept: listed only by a holder that asks nothing.
    NotKept,
    /// One program's login to one server.
    Bound,
    /// Logins and signatures of every other local program.
    Shared,
    /// Approvals the person was asked for.
    Confirmed,
    /// Approvals in mode `automatic`.
    Automatic,
    /// An agent's certificate.
    Delegation,
    /// pledge's sign-in to the broker.
    Connection,
}

impl KeyPurpose {
    const ALL: [Self; 7] = [
        Self::NotKept,
        Self::Bound,
        Self::Shared,
        Self::Confirmed,
        Self::Automatic,
        Self::Delegation,
        Self::Connection,
    ];

    fn byte(self) -> u8 {
        match self {
            Self::NotKept => 0,
            Self::Bound => 1,
            Self::Shared => 2,
            Self::Confirmed => 3,
            Self::Automatic => 4,
            Self::Delegation => 5,
            Self::Connection => 6,
        }
    }

    fn from_byte(byte: u8) -> Option<Self> {
        Self::ALL.into_iter().find(|purpose| purpose.byte() == byte)
    }

    /// The purpose of a key description's `purpose` word.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "bound" => Some(Self::Bound),
            "shared" => Some(Self::Shared),
            "confirmed" => Some(Self::Confirmed),
            "automatic" => Some(Self::Automatic),
            "delegation" => Some(Self::Delegation),
            "connection" => Some(Self::Connection),
            _ => None,
        }
    }

    /// The protection a key of this purpose is made with by a holder that asks.
    #[must_use]
    pub fn fitting(self) -> Protection {
        match self {
            Self::Shared | Self::Confirmed | Self::Delegation => Protection::Presence,
            Self::NotKept | Self::Bound | Self::Automatic | Self::Connection => Protection::None,
        }
    }
}

/// Why the holder closed a prompt itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    /// At the timeout.
    Deadline,
    /// On the reader's stop.
    Stopped,
}

/// Why a call failed (protocol section 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailReason {
    /// The person tried and was not recognised; the reader may ask once more.
    NotRecognised,
    /// The words handed in do not fit; nothing was shown.
    Words,
    /// Any other failure the holder reported.
    System,
    /// The holder died, answered nonsense or answered with an error. Never on the wire.
    Holder,
}

/// A failed call, with what the holder observed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// Why.
    pub reason: FailReason,
    /// The system's error domain; empty if none.
    pub domain: String,
    /// The system's error code; 0 if none.
    pub code: i64,
    /// The system's text, or what failed.
    pub text: String,
}

impl Failure {
    /// A failure of the holder process itself or of the connection to it.
    #[must_use]
    pub fn holder(text: impl Into<String>) -> Self {
        Self { reason: FailReason::Holder, domain: String::new(), code: 0, text: text.into() }
    }

    fn words() -> Self {
        Self { reason: FailReason::Words, domain: String::new(), code: 0, text: String::new() }
    }
}

/// How a sign, check or retire ended (protocol section 5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending<T> {
    /// Signed, confirmed or retired.
    Done(T),
    /// The person cancelled the prompt.
    Declined,
    /// The holder closed the prompt itself.
    Closed(Closed),
    /// No prompt can be raised now (a locked screen).
    CannotAskNow,
    /// Not done and not the person's no.
    Failed(Failure),
    /// The key can never sign again.
    KeyEnded,
}

impl<T> Ending<T> {
    /// The same ending with `f` applied to what was done.
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Ending<U> {
        match self {
            Self::Done(done) => Ending::Done(f(done)),
            Self::Declined => Ending::Declined,
            Self::Closed(cause) => Ending::Closed(cause),
            Self::CannotAskNow => Ending::CannotAskNow,
            Self::Failed(failure) => Ending::Failed(failure),
            Self::KeyEnded => Ending::KeyEnded,
        }
    }

    /// What was done, if it was.
    pub fn done(self) -> Option<T> {
        match self {
            Self::Done(done) => Some(done),
            _ => None,
        }
    }
}

/// What a call that may ask the person carries: the words after the holder's fixed words, and how long it may
/// take and whether it is still wanted.
pub struct Ask<'a> {
    /// The words (protocol section 6).
    pub words: &'a str,
    /// The deadline and the stop.
    pub wait: &'a Wait<'a>,
}

/// Whether `words` may be handed to a holder: 1 to [`MAX_WORDS_CHARS`] characters, no control character.
#[must_use]
pub fn words_fit(words: &str) -> bool {
    (1..=MAX_WORDS_CHARS).contains(&words.chars().count()) && !words.chars().any(char::is_control)
}

fn put_ending<T>(out: &mut Vec<u8>, ending: &Ending<T>, done: impl FnOnce(&mut Vec<u8>, &T)) {
    match ending {
        Ending::Done(value) => {
            out.push(0);
            done(out, value);
        }
        Ending::Declined => out.push(1),
        Ending::Closed(cause) => out.extend([2, if *cause == Closed::Deadline { 1 } else { 2 }]),
        Ending::CannotAskNow => out.push(3),
        Ending::Failed(failure) => {
            let reason = match failure.reason {
                FailReason::NotRecognised => 1,
                FailReason::Words => 2,
                FailReason::System | FailReason::Holder => 3,
            };
            out.extend([4, reason]);
            put_string(out, failure.domain.as_bytes());
            put_u64(out, u64::from_be_bytes(failure.code.to_be_bytes()));
            put_string(out, failure.text.as_bytes());
        }
        Ending::KeyEnded => out.push(5),
    }
}

fn read_ending<'a, T>(reader: &mut Reader<'a>, done: impl FnOnce(&mut Reader<'a>) -> Option<T>) -> Option<Ending<T>> {
    Some(match reader.u8()? {
        0 => Ending::Done(done(reader)?),
        1 => Ending::Declined,
        2 => Ending::Closed(match reader.u8()? {
            1 => Closed::Deadline,
            2 => Closed::Stopped,
            _ => return None,
        }),
        3 => Ending::CannotAskNow,
        4 => {
            let reason = match reader.u8()? {
                1 => FailReason::NotRecognised,
                2 => FailReason::Words,
                3 => FailReason::System,
                _ => return None,
            };
            let domain = reader.utf8()?.to_owned();
            let code = i64::from_be_bytes(reader.u64()?.to_be_bytes());
            Ending::Failed(Failure { reason, domain, code, text: reader.utf8()?.to_owned() })
        }
        5 => Ending::KeyEnded,
        _ => return None,
    })
}

/// One request of the protocol (section 4), as it is framed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request<'a> {
    Version(u32),
    List,
    Create { key_type: &'a str, meta: &'a [u8], protection: Protection, purpose: KeyPurpose },
    Sign { blob: &'a [u8], data: &'a [u8], words: &'a str, timeout_ms: u32 },
    Check { words: &'a str, timeout_ms: u32 },
    Retire { blob: &'a [u8], words: &'a str, timeout_ms: u32 },
    Stop,
}

impl<'a> Request<'a> {
    pub(crate) fn frame(&self) -> Vec<u8> {
        let mut out = Vec::new();
        let op = match self {
            Self::Version(version) => {
                put_u32(&mut out, *version);
                OP_VERSION
            }
            Self::List => OP_LIST,
            Self::Create { key_type, meta, protection, purpose } => {
                put_string(&mut out, key_type.as_bytes());
                put_string(&mut out, meta);
                out.extend([protection.byte(), purpose.byte()]);
                OP_CREATE
            }
            Self::Sign { blob, data, words, timeout_ms } => {
                put_string(&mut out, blob);
                put_string(&mut out, data);
                put_string(&mut out, words.as_bytes());
                put_u32(&mut out, *timeout_ms);
                OP_SIGN
            }
            Self::Check { words, timeout_ms } => {
                put_string(&mut out, words.as_bytes());
                put_u32(&mut out, *timeout_ms);
                OP_CHECK
            }
            Self::Retire { blob, words, timeout_ms } => {
                put_string(&mut out, blob);
                put_string(&mut out, words.as_bytes());
                put_u32(&mut out, *timeout_ms);
                OP_RETIRE
            }
            Self::Stop => OP_STOP,
        };
        message::frame(op, &out)
    }

    /// The request in `message` (type and payload); `None` if it is not one, to the byte.
    pub(crate) fn parse(message: &'a [u8]) -> Option<Self> {
        let (&op, body) = message.split_first()?;
        let mut reader = Reader::new(body);
        let timeout = |reader: &mut Reader<'_>| reader.u32().filter(|ms| *ms > 0);
        let request = match op {
            OP_VERSION => Self::Version(reader.u32()?),
            OP_LIST => Self::List,
            OP_CREATE => Self::Create {
                key_type: reader.utf8()?,
                meta: reader.string()?,
                protection: Protection::from_byte(reader.u8()?)?,
                purpose: KeyPurpose::from_byte(reader.u8()?).filter(|p| *p != KeyPurpose::NotKept)?,
            },
            OP_SIGN => Self::Sign {
                blob: reader.string()?,
                data: reader.string()?,
                words: reader.utf8()?,
                timeout_ms: timeout(&mut reader)?,
            },
            OP_CHECK => Self::Check { words: reader.utf8()?, timeout_ms: timeout(&mut reader)? },
            OP_RETIRE => {
                Self::Retire { blob: reader.string()?, words: reader.utf8()?, timeout_ms: timeout(&mut reader)? }
            }
            OP_STOP => Self::Stop,
            _ => return None,
        };
        (reader.remaining() == 0).then_some(request)
    }
}

/// The ok payload of a version reply.
pub(crate) fn version_body(version: u32, asks: bool) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, version);
    out.push(u8::from(asks));
    out
}

/// The ok payload of a list reply.
pub(crate) fn list_body(keys: &[HeldKey]) -> Vec<u8> {
    let mut out = Vec::new();
    put_u32(&mut out, u32::try_from(keys.len()).expect("fewer than 4 billion keys"));
    for key in keys {
        put_string(&mut out, &key.blob);
        put_string(&mut out, &key.meta);
        out.extend([key.protection.byte(), key.purpose.byte(), u8::from(key.ended)]);
    }
    out
}

/// The ok payload of a reply that carries an ending; for a sign, `Done` carries the signature.
pub(crate) fn ending_body(ending: &Ending<Option<Vec<u8>>>) -> Vec<u8> {
    let mut out = Vec::new();
    put_ending(&mut out, ending, |out, signature| {
        if let Some(signature) = signature {
            put_string(out, signature);
        }
    });
    out
}

enum Pair {
    Ed25519(Ed25519KeyPair),
    EcdsaP256(EcdsaKeyPair),
}

struct Stored {
    id: String,
    blob: Vec<u8>,
    meta: Vec<u8>,
    pair: Pair,
}

fn blob_of(pair: &Pair) -> Vec<u8> {
    match pair {
        Pair::Ed25519(pair) => strings(&[b"ssh-ed25519", pair.public_key().as_ref()]),
        Pair::EcdsaP256(pair) => strings(&[b"ecdsa-sha2-nistp256", b"nistp256", pair.public_key().as_ref()]),
    }
}

/// The keys in a directory, held by the key holder process.
pub struct KeyStore {
    dir: PathBuf,
    keys: Vec<Stored>,
}

impl KeyStore {
    /// Loads every `*.pk8` in `dir` (created, mode 0700, if missing). A file
    /// that is not a key of a supported type is an error: a key that cannot
    /// be loaded must not be silently absent.
    ///
    /// # Errors
    ///
    /// [`Error::Io`], [`Error::Unsafe`] or [`Error::Corrupt`].
    pub fn open(dir: &Path) -> Result<Self> {
        crate::paths::ensure_private_dir(dir)?;
        let mut keys = Vec::new();
        let mut names: Vec<_> = fs::read_dir(dir)
            .map_err(Error::io(format!("reading {}", dir.display())))?
            .filter_map(|entry| entry.ok().map(|entry| entry.path()))
            .filter(|path| path.extension().is_some_and(|ext| ext == "pk8"))
            .collect();
        names.sort();
        for path in names {
            crate::paths::check_private(&path, false)?;
            let der = fs::read(&path).map_err(Error::io(format!("reading {}", path.display())))?;
            let pair = load_pair(&der).ok_or_else(|| Error::Corrupt {
                path: path.clone(),
                problem: "not an Ed25519 or ECDSA P-256 PKCS#8 key".into(),
            })?;
            let id = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
            let meta = fs::read(path.with_extension("meta")).unwrap_or_default();
            keys.push(Stored { id, blob: blob_of(&pair), meta, pair });
        }
        Ok(Self { dir: dir.to_owned(), keys })
    }

    /// Makes a key of `key_type` with `meta` stored beside it. Returns its
    /// public blob.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the key cannot be generated, [`Error::Io`] if it
    /// cannot be written.
    pub fn create(&mut self, key_type: KeyType, meta: &[u8]) -> Result<Vec<u8>> {
        let rng = SystemRandom::new();
        let generated = match key_type {
            KeyType::Ed25519 => Ed25519KeyPair::generate_pkcs8(&rng).map(|d| d.as_ref().to_vec()),
            KeyType::EcdsaP256 => {
                EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, &rng).map(|d| d.as_ref().to_vec())
            }
        };
        let der = generated.map_err(|_| Error::Holder("the system's random source failed".into()))?;
        let pair = load_pair(&der).ok_or_else(|| Error::Holder("a key just made does not load".into()))?;
        let blob = blob_of(&pair);
        let id = fingerprint(&blob).trim_start_matches("SHA256:").replace(['/', '+'], "_");
        write_private(&self.dir.join(format!("{id}.pk8")), &der)?;
        write_private(&self.dir.join(format!("{id}.meta")), meta)?;
        // The names too: a key is there after a crash before anything that names it is.
        fs::File::open(&self.dir)
            .and_then(|dir| dir.sync_all())
            .map_err(Error::io(format!("writing {}", self.dir.display())))?;
        self.keys.push(Stored { id, blob: blob.clone(), meta: meta.to_vec(), pair });
        Ok(blob)
    }

    /// Deletes the key with this public blob.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if there is no such key, [`Error::Io`] if its files
    /// cannot be removed.
    pub fn retire(&mut self, blob: &[u8]) -> Result<()> {
        let index =
            self.keys.iter().position(|key| key.blob == blob).ok_or_else(|| Error::Holder("no such key".into()))?;
        let key = self.keys.remove(index);
        for extension in ["pk8", "meta"] {
            let path = self.dir.join(format!("{}.{extension}", key.id));
            fs::remove_file(&path).map_err(Error::io(format!("removing {}", path.display())))?;
        }
        Ok(())
    }

    /// Signs `data` with the key whose blob is `blob`; returns the signature
    /// blob (`string` type, `string` signature).
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if there is no such key or signing fails.
    pub fn sign(&self, blob: &[u8], data: &[u8]) -> Result<Vec<u8>> {
        let key = self.keys.iter().find(|key| key.blob == blob).ok_or_else(|| Error::Holder("no such key".into()))?;
        match &key.pair {
            Pair::Ed25519(pair) => Ok(strings(&[b"ssh-ed25519", pair.sign(data).as_ref()])),
            Pair::EcdsaP256(pair) => {
                let raw = pair.sign(&SystemRandom::new(), data).map_err(|_| Error::Holder("signing failed".into()))?;
                let (r, s) = raw.as_ref().split_at(32);
                let mut body = Vec::new();
                put_mpint(&mut body, r);
                put_mpint(&mut body, s);
                Ok(strings(&[b"ecdsa-sha2-nistp256", &body]))
            }
        }
    }

    /// Every key: public blob and the stored description.
    #[must_use]
    pub fn list(&self) -> Vec<(&[u8], &[u8])> {
        self.keys.iter().map(|key| (key.blob.as_slice(), key.meta.as_slice())).collect()
    }

    fn has(&self, blob: &[u8]) -> bool {
        self.keys.iter().any(|key| key.blob == blob)
    }
}

fn load_pair(der: &[u8]) -> Option<Pair> {
    if let Ok(pair) = Ed25519KeyPair::from_pkcs8(der) {
        return Some(Pair::Ed25519(pair));
    }
    EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_FIXED_SIGNING, der, &SystemRandom::new()).ok().map(Pair::EcdsaP256)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)
        .map_err(Error::io(format!("creating {}", path.display())))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(Error::io(format!("writing {}", path.display())))
}

/// A listening Unix socket that no path leads to, and the one connection made to it, which is this process's own
/// (protocol section 2). The path lies in a fresh directory below `sockets`, mode 0700, for as long as the two take.
fn private_socket(sockets: &Path) -> Result<(UnixListener, UnixStream)> {
    let name = random_name().ok_or_else(|| Error::Holder("no random name".into()))?;
    // Shorter than the socket of an issuing, so the length checked at the start covers it.
    let dir = sockets.join(format!("holder-{name}"));
    let path = dir.join("h.sock");
    fs::DirBuilder::new().mode(0o700).create(&dir).map_err(Error::io(format!("creating {}", dir.display())))?;
    let scratch = Scratch(dir);
    check_private(&scratch.0, true)?;
    let listener = UnixListener::bind(&path).map_err(Error::io(format!("binding {}", path.display())))?;
    let connection = UnixStream::connect(&path).map_err(Error::io(format!("connecting to {}", path.display())))?;
    // What listens is what this process bound, not something put in its place in between.
    let listens = Peer::read_credentials(&connection).map_err(|e| Error::Holder(e.to_string()))?;
    if listens.pid().and_then(|pid| u32::try_from(pid).ok()) != Some(std::process::id()) {
        return Err(Error::Holder("another process listens on the key holder's socket".into()));
    }
    fs::remove_file(&path).map_err(Error::io(format!("removing {}", path.display())))?;
    fs::remove_dir(&scratch.0).map_err(Error::io(format!("removing {}", scratch.0.display())))?;
    Ok((listener, connection))
}

/// The holder's end of the transport (protocol section 2): accepts one connection on standard input, a listening
/// Unix socket, and closes that socket, so that no second connection is ever accepted.
///
/// # Errors
///
/// Standard input is no listening Unix socket, or accepting fails.
pub fn accept_on_stdin() -> io::Result<UnixStream> {
    let listener = UnixListener::from(io::stdin().as_fd().try_clone_to_owned()?);
    let (connection, _) = listener.accept()?;
    // Standard input still is the listener. /dev/null takes its place, so that the number 0 stays taken.
    let null = fs::File::open("/dev/null")?;
    // SAFETY: both descriptors are open for the call.
    if unsafe { libc::dup2(null.as_raw_fd(), 0) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(connection)
}

/// Serves the holder in files until `input` ends: a holder that asks nothing (protocol section 4.1). A request
/// that does not read gets an error reply; a frame that does not read ends it.
///
/// # Errors
///
/// [`Error::Holder`] if the connection to the reader breaks.
pub fn serve_holder<R: Read, W: Write>(mut store: KeyStore, mut input: R, mut output: W) -> Result<()> {
    let mut versioned = false;
    loop {
        let message = match read_message(&mut input) {
            Ok(Some(message)) => message,
            Ok(None) => return Ok(()),
            // A socket whose other end closed with a reply still unread says this instead of ending.
            Err(FrameError::Io(e)) if e.kind() == io::ErrorKind::ConnectionReset => return Ok(()),
            Err(e) => return Err(Error::Holder(e.to_string())),
        };
        let Some(reply) = answer(&mut store, &mut versioned, &message) else { continue };
        output.write_all(&reply).and_then(|()| output.flush()).map_err(|e| Error::Holder(e.to_string()))?;
    }
}

/// The framed reply to one request; `None` for stop, which is never answered.
fn answer(store: &mut KeyStore, versioned: &mut bool, message: &[u8]) -> Option<Vec<u8>> {
    let ok = |payload: &[u8]| message::frame(STATUS_OK, payload);
    let error = |text: &str| message::frame(STATUS_ERROR, text.as_bytes());
    let ended = |ending: Ending<Option<Vec<u8>>>| ok(&ending_body(&ending));
    let Some(request) = Request::parse(message) else { return Some(error("bad operation")) };
    Some(match request {
        Request::Stop => return None,
        Request::Version(version) => {
            *versioned = version == VERSION;
            ok(&version_body(VERSION, false))
        }
        _ if !*versioned => error("version first"),
        Request::List => {
            let keys: Vec<HeldKey> = store
                .list()
                .into_iter()
                .map(|(blob, meta)| HeldKey {
                    blob: blob.to_vec(),
                    meta: meta.to_vec(),
                    protection: Protection::None,
                    purpose: KeyPurpose::NotKept,
                    ended: false,
                })
                .collect();
            ok(&list_body(&keys))
        }
        Request::Create { protection: Protection::Presence, .. } => {
            error("this holder asks nothing: it makes no key with presence")
        }
        Request::Create { key_type, meta, .. } => match KeyType::from_name(key_type) {
            None => error("bad operation"),
            Some(key_type) => match store.create(key_type, meta) {
                Ok(blob) => ok(&strings(&[&blob])),
                Err(e) => error(&e.to_string()),
            },
        },
        Request::Sign { blob, .. } | Request::Retire { blob, .. } if !store.has(blob) => error("no such key"),
        Request::Sign { words, .. } | Request::Retire { words, .. } if !words_fit(words) => {
            ended(Ending::Failed(Failure::words()))
        }
        Request::Sign { blob, data, .. } => match store.sign(blob, data) {
            Ok(signature) => ended(Ending::Done(Some(signature))),
            Err(e) => error(&e.to_string()),
        },
        Request::Retire { blob, .. } => match store.retire(blob) {
            Ok(()) => ended(Ending::Done(None)),
            Err(e) => error(&e.to_string()),
        },
        Request::Check { .. } => error("this holder asks nothing"),
    })
}

/// The reader's end: asks the holder to list, sign, make and delete keys.
pub struct HolderClient<W> {
    replies: Receiver<Option<Vec<u8>>>,
    output: W,
    child: Option<Child>,
    /// Ends the connection to a holder that pledge did not start.
    hang_up: Option<Box<dyn FnOnce() + Send>>,
    asks: bool,
    broken: bool,
}

/// A client of a holder started as a child process.
pub type ChildHolder = HolderClient<UnixStream>;

/// One key as the holder lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldKey {
    /// The public key blob.
    pub blob: Vec<u8>,
    /// The description stored with it, unread by the holder.
    pub meta: Vec<u8>,
    /// Whether it asks at every signature.
    pub protection: Protection,
    /// What the holder keeps of its purpose.
    pub purpose: KeyPurpose,
    /// It can never sign again.
    pub ended: bool,
}

impl ChildHolder {
    /// Starts `program key-holder --keys-dir <dir>` as a child, the holder in files, and agrees the version.
    /// `sockets` is a directory of the person alone, in which the socket to the holder is made.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be started, [`Error::Holder`] if it does not speak this version or asks.
    pub fn spawn(program: &Path, keys_dir: &Path, sockets: &Path) -> Result<Self> {
        let mut command = Command::new(program);
        command.arg("key-holder").arg("--keys-dir").arg(keys_dir);
        let mut client = Self::launch(command, program, sockets)?;
        client.agree(false, None)?;
        Ok(client)
    }

    /// Starts `program` as a child, a key holder that asks (the one for a Mac, `doc/holder-for-a-mac.md`), and
    /// agrees the version. It gets no argument and an empty environment: nothing of pledge's own start reaches it.
    /// `sockets` as for [`spawn`](Self::spawn).
    ///
    /// # Errors
    ///
    /// [`Error::Io`] if it cannot be started, [`Error::Holder`] if it does not speak this version or asks nothing.
    pub fn start(program: &Path, sockets: &Path) -> Result<Self> {
        let mut command = Command::new(program);
        command.env_clear();
        let mut client = Self::launch(command, program, sockets)?;
        client.agree(true, None)?;
        Ok(client)
    }

    /// The one way a holder is started: a listening socket no path leads to is its standard input, and the client
    /// holds the connection made to it. Its standard output is not used. The version is not agreed yet.
    fn launch(mut command: Command, program: &Path, sockets: &Path) -> Result<Self> {
        let (listener, connection) = private_socket(sockets)?;
        let replies = connection.try_clone().map_err(Error::io("the connection to the key holder"))?;
        command.stdin(Stdio::from(OwnedFd::from(listener))).stdout(Stdio::null());
        let child = command.stdio_only().spawn().map_err(Error::io(format!("starting {}", program.display())))?;
        // The command holds pledge's copy of the listener. While that is open, a holder that ends before it accepts
        // leaves the connection open, and pledge waits for a reply that never comes.
        drop(command);
        let mut client = Self::unagreed(replies, connection);
        client.child = Some(child);
        Ok(client)
    }
}

impl<W: Write> HolderClient<W> {
    /// A client over any pair of streams, of a holder that asks nothing (a test wires one to an in-process
    /// holder), after the version is agreed.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder does not speak this version or says that it asks.
    pub fn new<R: Read + Send + 'static>(input: R, output: W) -> Result<Self> {
        let mut client = Self::unagreed(input, output);
        client.agree(false, None)?;
        Ok(client)
    }

    /// A client of a holder pledge reaches without starting it (`holder_service.rs`): a holder that asks, whose
    /// reply to the version request comes within `within`. `replies` gives each reply's message, then `None` at the
    /// connection's end; `output` takes a request's frame up to each flush; `hang_up` ends the connection, when
    /// the holder is taken as broken or the client is dropped.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if no reply comes in time, or the holder does not speak this version or asks nothing.
    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn of_service(
        replies: Receiver<Option<Vec<u8>>>,
        output: W,
        hang_up: Box<dyn FnOnce() + Send>,
        within: Duration,
    ) -> Result<Self> {
        let mut client = Self { replies, output, child: None, hang_up: Some(hang_up), asks: false, broken: false };
        client.agree(true, Some(within))?;
        Ok(client)
    }

    fn unagreed<R: Read + Send + 'static>(mut input: R, output: W) -> Self {
        let (sender, replies) = mpsc::channel();
        thread::spawn(move || {
            loop {
                let reply = read_message(&mut input).ok().flatten();
                let end = reply.is_none();
                if sender.send(reply).is_err() || end {
                    return;
                }
            }
        });
        Self { replies, output, child: None, hang_up: None, asks: false, broken: false }
    }

    /// The version exchange (protocol section 8): the holder must speak [`VERSION`] and ask as `asks`. With
    /// `within`, no reply in that time breaks the holder.
    fn agree(&mut self, asks: bool, within: Option<Duration>) -> Result<()> {
        let refuse = |client: &mut Self, why: String| {
            client.break_holder();
            Err(Error::Holder(why))
        };
        let body = match self.call_within(&Request::Version(VERSION).frame(), within) {
            Ok(body) => body,
            Err(Error::Holder(why)) => {
                return refuse(self, format!("the key holder speaks no version of the protocol: {why}"));
            }
            Err(e) => return refuse(self, format!("the key holder speaks no version of the protocol: {e}")),
        };
        let mut reader = Reader::new(&body);
        let (Some(version), Some(said), 0) = (reader.u32(), reader.u8(), reader.remaining()) else {
            return refuse(self, "the key holder's version reply does not read".into());
        };
        if version != VERSION {
            return refuse(self, format!("the key holder speaks version {version}, pledge speaks {VERSION}"));
        }
        if said != u8::from(asks) {
            return refuse(self, format!("the key holder says asks={said}, pledge expects {}", u8::from(asks)));
        }
        self.asks = asks;
        Ok(())
    }

    fn break_holder(&mut self) {
        self.broken = true;
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(hang_up) = self.hang_up.take() {
            hang_up();
        }
    }

    fn send(&mut self, frame: &[u8]) -> std::result::Result<(), Failure> {
        if self.broken {
            return Err(Failure::holder("the key holder has gone"));
        }
        if let Err(e) = self.output.write_all(frame).and_then(|()| self.output.flush()) {
            self.break_holder();
            return Err(Failure::holder(e.to_string()));
        }
        Ok(())
    }

    fn call_frame(&mut self, frame: &[u8]) -> Result<Vec<u8>> {
        self.call_within(frame, None)
    }

    fn call_within(&mut self, frame: &[u8], within: Option<Duration>) -> Result<Vec<u8>> {
        self.send(frame).map_err(|f| Error::Holder(f.text))?;
        let reply = match within {
            None => self.replies.recv().ok(),
            Some(within) => match self.replies.recv_timeout(within) {
                Ok(reply) => Some(reply),
                Err(RecvTimeoutError::Disconnected) => None,
                Err(RecvTimeoutError::Timeout) => {
                    self.break_holder();
                    return Err(Error::Holder(format!("no reply within {} s", within.as_secs_f32())));
                }
            },
        };
        let Some(Some(reply)) = reply else {
            self.break_holder();
            return Err(Error::Holder("the key holder has gone".into()));
        };
        match reply.split_first() {
            Some((&STATUS_OK, body)) => Ok(body.to_vec()),
            Some((&STATUS_ERROR, body)) => Err(Error::Holder(String::from_utf8_lossy(body).into_owned())),
            _ => {
                self.break_holder();
                Err(Error::Holder("a reply that does not read".into()))
            }
        }
    }

    #[cfg(test)]
    fn call(&mut self, op: u8, payload: &[u8]) -> Result<Vec<u8>> {
        self.call_frame(&message::frame(op, payload))
    }

    /// Sends a request that may ask the person and waits for its ending: stop at the wait's deadline or when it
    /// is cancelled, and the holder taken as broken [`STOP_GRACE`] after that.
    fn call_asking<T>(
        &mut self,
        frame: &[u8],
        wait: &Wait<'_>,
        done: impl FnOnce(&mut Reader<'_>) -> Option<T>,
    ) -> Ending<T> {
        const SLICE: Duration = Duration::from_millis(10);
        if let Err(failure) = self.send(frame) {
            return Ending::Failed(failure);
        }
        let deadline = Instant::now() + wait.timeout;
        let mut stopped: Option<(Closed, Instant)> = None;
        let reply = loop {
            match self.replies.recv_timeout(SLICE) {
                Ok(Some(reply)) => break reply,
                Ok(None) | Err(RecvTimeoutError::Disconnected) => {
                    self.break_holder();
                    return Ending::Failed(Failure::holder("the key holder has gone"));
                }
                Err(RecvTimeoutError::Timeout) => {}
            }
            let now = Instant::now();
            match stopped {
                None => {
                    let cause = if (wait.cancelled)() {
                        Closed::Stopped
                    } else if now >= deadline {
                        Closed::Deadline
                    } else {
                        continue;
                    };
                    stopped = Some((cause, now + STOP_GRACE));
                    if let Err(failure) = self.send(&Request::Stop.frame()) {
                        return Ending::Failed(failure);
                    }
                }
                Some((_, give_up)) if now >= give_up => {
                    self.break_holder();
                    return Ending::Failed(Failure::holder("the key holder did not answer after stop"));
                }
                Some(_) => {}
            }
        };
        let ending = match reply.split_first() {
            Some((&STATUS_ERROR, text)) => return Ending::Failed(Failure::holder(String::from_utf8_lossy(text))),
            Some((&STATUS_OK, body)) => {
                let mut reader = Reader::new(body);
                read_ending(&mut reader, done).filter(|_| reader.remaining() == 0)
            }
            _ => None,
        };
        match (ending, stopped) {
            (None, _) => {
                self.break_holder();
                Ending::Failed(Failure::holder("a reply that does not read"))
            }
            // A signature that arrives after stop is not used (protocol section 5.2).
            (Some(Ending::Done(_)), Some((cause, _))) => Ending::Closed(cause),
            (Some(ending), _) => ending,
        }
    }

    fn timeout_ms(wait: &Wait<'_>) -> u32 {
        u32::try_from(wait.timeout.as_millis()).unwrap_or(u32::MAX).max(1)
    }

    /// Every key held.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder fails or answers nonsense.
    pub fn list(&mut self) -> Result<Vec<HeldKey>> {
        let body = self.call_frame(&Request::List.frame())?;
        let bad = || Error::Holder("bad list".into());
        let mut reader = Reader::new(&body);
        let count = reader.u32().ok_or_else(bad)?;
        let keys = (0..count)
            .map(|_| {
                Some(HeldKey {
                    blob: reader.string()?.to_vec(),
                    meta: reader.string()?.to_vec(),
                    protection: Protection::from_byte(reader.u8()?)?,
                    purpose: KeyPurpose::from_byte(reader.u8()?)?,
                    ended: match reader.u8()? {
                        0 => false,
                        1 => true,
                        _ => return None,
                    },
                })
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(bad)?;
        if reader.remaining() != 0 {
            return Err(bad());
        }
        Ok(keys)
    }

    /// Signs `data` with the key `blob`, asking with `ask.words` if the key asks.
    pub fn sign(&mut self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>> {
        let frame = Request::Sign { blob, data, words: ask.words, timeout_ms: Self::timeout_ms(ask.wait) }.frame();
        self.call_asking(&frame, ask.wait, |reader| reader.string().map(<[u8]>::to_vec))
    }

    /// A presence check that ends in no signature.
    pub fn check(&mut self, ask: &Ask<'_>) -> Ending<()> {
        let frame = Request::Check { words: ask.words, timeout_ms: Self::timeout_ms(ask.wait) }.frame();
        self.call_asking(&frame, ask.wait, |_| Some(()))
    }

    /// Makes a key; returns its public blob.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder cannot make it.
    pub fn create(
        &mut self,
        key_type: KeyType,
        meta: &[u8],
        protection: Protection,
        purpose: KeyPurpose,
    ) -> Result<Vec<u8>> {
        let frame = Request::Create { key_type: key_type.name(), meta, protection, purpose }.frame();
        let body = self.call_frame(&frame)?;
        let mut reader = Reader::new(&body);
        reader
            .string()
            .filter(|_| reader.remaining() == 0)
            .map(<[u8]>::to_vec)
            .ok_or_else(|| Error::Holder("bad create reply".into()))
    }

    /// Deletes a key; one that asks is asked for first, by the holder.
    pub fn retire(&mut self, blob: &[u8], ask: &Ask<'_>) -> Ending<()> {
        let frame = Request::Retire { blob, words: ask.words, timeout_ms: Self::timeout_ms(ask.wait) }.frame();
        self.call_asking(&frame, ask.wait, |_| Some(()))
    }
}

/// What the reader needs from a key holder; [`HolderClient`] is the one that
/// talks to a process, and a test can supply another.
pub trait KeyHolder: Send {
    /// Whether the holder can ask the person (protocol section 4.1).
    fn asks(&self) -> bool;
    /// Every key held.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder fails.
    fn list(&mut self) -> Result<Vec<HeldKey>>;
    /// The signature blob over `data` by the key `blob`, asking with `ask.words` if the key asks.
    fn sign(&mut self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>>;
    /// A presence check that ends in no signature; only a holder that asks can make one.
    fn check(&mut self, ask: &Ask<'_>) -> Ending<()>;
    /// Makes a key; returns its public blob.
    ///
    /// # Errors
    ///
    /// [`Error::Holder`] if the holder cannot make it.
    fn create(
        &mut self,
        key_type: KeyType,
        meta: &[u8],
        protection: Protection,
        purpose: KeyPurpose,
    ) -> Result<Vec<u8>>;
    /// Deletes a key; one that asks is asked for first, by the holder.
    fn retire(&mut self, blob: &[u8], ask: &Ask<'_>) -> Ending<()>;
}

impl<W: Write + Send> KeyHolder for HolderClient<W> {
    fn asks(&self) -> bool {
        self.asks
    }
    fn list(&mut self) -> Result<Vec<HeldKey>> {
        HolderClient::list(self)
    }
    fn sign(&mut self, blob: &[u8], data: &[u8], ask: &Ask<'_>) -> Ending<Vec<u8>> {
        HolderClient::sign(self, blob, data, ask)
    }
    fn check(&mut self, ask: &Ask<'_>) -> Ending<()> {
        HolderClient::check(self, ask)
    }
    fn create(
        &mut self,
        key_type: KeyType,
        meta: &[u8],
        protection: Protection,
        purpose: KeyPurpose,
    ) -> Result<Vec<u8>> {
        HolderClient::create(self, key_type, meta, protection, purpose)
    }
    fn retire(&mut self, blob: &[u8], ask: &Ask<'_>) -> Ending<()> {
        HolderClient::retire(self, blob, ask)
    }
}

impl<W> Drop for HolderClient<W> {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            // Do not leave a holder running, or a zombie.
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(hang_up) = self.hang_up.take() {
            hang_up();
        }
    }
}

/// The key holder for a Mac (`mac/`), as a process.
#[cfg(all(test, target_os = "macos"))]
#[path = "holder_mac_tests.rs"]
pub(crate) mod mac_tests;

#[cfg(test)]
mod tests {
    use std::os::unix::net::UnixStream;
    use std::thread;

    use p_ermit::spawn::leak::{Leak, assert_free};
    use ring::signature::{ED25519, UnparsedPublicKey};

    use super::*;
    use crate::agent::host_key::HostKey;
    use crate::testing::TestDir;

    type Client = HolderClient<UnixStream>;

    /// A client wired to a holder running in a thread.
    fn start(dir: &Path) -> HolderClient<std::io::PipeWriter> {
        crate::testing::holder_in_thread(dir).0
    }

    fn ask(words: &str) -> (String, Wait<'static>) {
        (words.to_owned(), Wait::up_to(Duration::from_secs(60)))
    }

    #[test]
    fn dropping_the_client_of_a_holder_in_a_thread_ends_the_thread() {
        let dir = TestDir::new("holder-drop");
        let (client, holder) = crate::testing::holder_in_thread(&dir.path().join("keys"));
        drop(client);
        let deadline = Instant::now() + Duration::from_secs(60);
        while !holder.is_finished() {
            assert!(Instant::now() < deadline, "the holder thread still runs 60 s after its client was dropped");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_key_is_made_listed_signs_and_is_retired() {
        let dir = TestDir::new("holder");
        let mut client = start(&dir.path().join("keys"));
        let (words, wait) = ask("words");
        let ask = Ask { words: &words, wait: &wait };
        assert!(client.list().expect("list").is_empty());
        let blob = client
            .create(KeyType::Ed25519, b"{\"purpose\":\"shared\"}", Protection::None, KeyPurpose::Shared)
            .expect("create");
        let listed = client.list().expect("list");
        assert_eq!(
            listed,
            [HeldKey {
                blob: blob.clone(),
                meta: b"{\"purpose\":\"shared\"}".to_vec(),
                protection: Protection::None,
                purpose: KeyPurpose::NotKept,
                ended: false,
            }]
        );
        let signature = client.sign(&blob, b"hello", &ask).done().expect("sign");
        let mut reader = Reader::new(&signature);
        assert_eq!((reader.utf8(), reader.remaining()), (Some("ssh-ed25519"), 4 + 64));
        let public = &blob[4 + 11 + 4..];
        UnparsedPublicKey::new(&ED25519, public).verify(b"hello", reader.string().expect("sig")).expect("verifies");
        assert_eq!(client.retire(&blob, &ask), Ending::Done(()));
        assert!(client.list().expect("list").is_empty());
        assert!(matches!(client.sign(&blob, b"x", &ask), Ending::Failed(_)));
        assert!(matches!(client.retire(&blob, &ask), Ending::Failed(_)));
    }

    #[test]
    fn an_ecdsa_key_signs_what_the_host_key_code_verifies() {
        let dir = TestDir::new("holder-p256");
        let mut client = start(&dir.path().join("keys"));
        let blob = client.create(KeyType::EcdsaP256, b"", Protection::None, KeyPurpose::Automatic).expect("create");
        // The same code that verifies a host's signature verifies ours.
        let key = HostKey::parse(&blob).expect("parses as a P-256 key");
        let (words, wait) = ask("words");
        let signature = client.sign(&blob, b"data", &Ask { words: &words, wait: &wait }).done().expect("sign");
        assert!(key.verify(&signature, b"data"));
        assert!(!key.verify(&signature, b"other"));
    }

    #[test]
    fn keys_survive_a_restart_and_are_private_files() {
        let dir = TestDir::new("holder-restart");
        let keys = dir.path().join("keys");
        let blob = start(&keys).create(KeyType::Ed25519, b"m", Protection::None, KeyPurpose::Bound).expect("create");
        thread::sleep(std::time::Duration::from_millis(50));
        let again = start(&keys).list().expect("list");
        assert_eq!(again.len(), 1);
        assert_eq!(again[0].blob, blob);
        for entry in fs::read_dir(&keys).expect("dir") {
            let mode =
                std::os::unix::fs::PermissionsExt::mode(&entry.expect("entry").metadata().expect("meta").permissions());
            assert_eq!(mode & 0o077, 0);
        }
    }

    #[test]
    fn a_file_that_is_not_a_key_stops_the_holder_from_starting() {
        let dir = TestDir::new("holder-corrupt");
        let keys = dir.path().join("keys");
        crate::paths::ensure_private_dir(&keys).expect("dir");
        write_private(&keys.join("bad.pk8"), b"garbage").expect("write");
        assert!(matches!(KeyStore::open(&keys), Err(Error::Corrupt { .. })));
    }

    #[test]
    fn garbage_from_the_reader_is_an_error_answer_not_a_crash() {
        let dir = TestDir::new("holder-garbage");
        let mut client = start(&dir.path().join("keys"));
        assert!(client.call(99, b"x").is_err());
        assert!(client.call(OP_SIGN, &[0xFF; 3]).is_err());
        assert!(client.list().is_ok(), "still serving");
    }

    /// The hex blocks of `doc/holder-protocol.md` section 9, by their example names.
    fn page_examples() -> Vec<(String, Vec<u8>)> {
        let mut examples = Vec::new();
        let (mut name, mut in_hex) = (String::new(), false);
        for line in include_str!("../doc/holder-protocol.md").lines() {
            if let Some(example) = line.strip_prefix("#### Example: ") {
                example.clone_into(&mut name);
            } else if line == "```hex" {
                in_hex = true;
            } else if in_hex && line == "```" {
                in_hex = false;
            } else if in_hex {
                let bytes = line.split_whitespace().map(|b| u8::from_str_radix(b, 16).expect("hex")).collect();
                examples.push((name.clone(), bytes));
            }
        }
        examples
    }

    #[test]
    fn the_bytes_on_the_pipe_are_those_of_the_page() {
        let (blob, signature): (&[u8], &[u8]) = (&[1, 2], &[0xaa, 0xbb]);
        let ok = |body: &[u8]| message::frame(STATUS_OK, body);
        let ended = |ending: Ending<Option<Vec<u8>>>| ok(&ending_body(&ending));
        let requests = [
            ("version request", Request::Version(1)),
            ("list request", Request::List),
            (
                "create request",
                Request::Create {
                    key_type: "ecdsa-p256",
                    meta: b"{}",
                    protection: Protection::Presence,
                    purpose: KeyPurpose::Confirmed,
                },
            ),
            ("sign request", Request::Sign { blob, data: b"hi", words: "log in", timeout_ms: 60_000 }),
            ("check request", Request::Check { words: "make a key", timeout_ms: 60_000 }),
            ("retire request", Request::Retire { blob, words: "retire", timeout_ms: 60_000 }),
            ("stop", Request::Stop),
        ];
        let failed = Failure {
            reason: FailReason::NotRecognised,
            domain: "com.apple.LocalAuthentication".into(),
            code: -1,
            text: "retry limit".into(),
        };
        let mut expected: Vec<(&str, Vec<u8>)> = requests.iter().map(|(name, r)| (*name, r.frame())).collect();
        expected.extend([
            ("version reply", ok(&version_body(1, false))),
            (
                "list reply",
                ok(&list_body(&[HeldKey {
                    blob: blob.to_vec(),
                    meta: b"{}".to_vec(),
                    protection: Protection::Presence,
                    purpose: KeyPurpose::Confirmed,
                    ended: false,
                }])),
            ),
            ("create reply", ok(&strings(&[blob]))),
            ("signed", ended(Ending::Done(Some(signature.to_vec())))),
            ("done", ended(Ending::Done(None))),
            ("declined", ended(Ending::Declined)),
            ("closed at the deadline", ended(Ending::Closed(Closed::Deadline))),
            ("closed by stop", ended(Ending::Closed(Closed::Stopped))),
            ("cannot ask now", ended(Ending::CannotAskNow)),
            ("failed", ended(Ending::Failed(failed))),
            ("key ended", ended(Ending::KeyEnded)),
            ("error", message::frame(STATUS_ERROR, b"no such key")),
        ]);
        let page = page_examples();
        let mut names: Vec<&str> = page.iter().map(|(name, _)| name.as_str()).collect();
        let mut ours: Vec<&str> = expected.iter().map(|(name, _)| *name).collect();
        names.sort_unstable();
        ours.sort_unstable();
        assert_eq!(names, ours, "the page and the code show the same examples");
        for (name, bytes) in &page {
            let ours = &expected.iter().find(|(n, _)| n == name).expect("named").1;
            assert_eq!(bytes, ours, "example {name}");
        }
        // And back: every request on the page reads as the one it shows.
        let shown = |name: &str| &page.iter().find(|(n, _)| n == name).expect("on the page").1;
        for (name, request) in &requests {
            assert_eq!(Request::parse(&shown(name)[4..]).as_ref(), Some(request), "example {name}");
        }
        // And over the socket pledge makes: the page's requests, and the holder in files answers with the page's
        // replies where it gives them.
        let dir = TestDir::new("holder-bytes");
        let (listener, mut reader) = private_socket(dir.path()).expect("socket");
        let (mut holder, _) = listener.accept().expect("accept");
        let store = KeyStore::open(&dir.path().join("keys")).expect("store");
        let replies = holder.try_clone().expect("clone");
        let served = thread::spawn(move || serve_holder(store, &mut holder, replies));
        reader.set_read_timeout(Some(Duration::from_secs(10))).expect("timeout");
        for (request, reply) in [("version request", "version reply"), ("sign request", "error")] {
            reader.write_all(shown(request)).expect("write");
            let mut got = vec![0; shown(reply).len()];
            reader.read_exact(&mut got).expect("read");
            assert_eq!(&got, shown(reply), "{request}");
        }
        drop(reader);
        served.join().expect("thread").expect("ends with the connection");
    }

    /// A holder written by hand to the page: it agrees `version`, then `script` speaks on its end.
    fn by_hand(version: u32, script: impl FnOnce(&mut UnixStream) + Send + 'static) -> Result<Client> {
        let (reader_side, mut holder_side) = UnixStream::pair().expect("pair");
        thread::spawn(move || {
            let first = read_message(&mut holder_side).expect("read").expect("a message");
            assert_eq!(Request::parse(&first), Some(Request::Version(VERSION)));
            holder_side.write_all(&message::frame(STATUS_OK, &version_body(version, false))).expect("write");
            script(&mut holder_side);
        });
        HolderClient::new(reader_side.try_clone().expect("clone"), reader_side)
    }

    fn next(stream: &mut UnixStream) -> Vec<u8> {
        read_message(stream).expect("read").expect("a message")
    }

    fn reply(stream: &mut UnixStream, ending: Ending<Option<Vec<u8>>>) {
        stream.write_all(&message::frame(STATUS_OK, &ending_body(&ending))).expect("write");
    }

    /// A wait that is cancelled after 100 ms.
    fn cancelled_soon() -> impl Fn() -> bool + Sync {
        let start = Instant::now();
        move || start.elapsed() > Duration::from_millis(100)
    }

    #[test]
    fn a_sign_that_is_stopped_ends_and_frees_the_holder() {
        let mut client = by_hand(VERSION, |s| {
            assert!(matches!(Request::parse(&next(s)), Some(Request::Sign { .. })));
            assert_eq!(Request::parse(&next(s)), Some(Request::Stop), "the reader stops the prompt");
            reply(s, Ending::Closed(Closed::Stopped));
            assert_eq!(Request::parse(&next(s)), Some(Request::List));
            s.write_all(&message::frame(STATUS_OK, &list_body(&[]))).expect("write");
        })
        .expect("agreed");
        let cancelled = cancelled_soon();
        let wait = Wait { timeout: Duration::from_secs(600), cancelled: &cancelled };
        let started = Instant::now();
        let ending = client.sign(b"k", b"d", &Ask { words: "w", wait: &wait });
        assert_eq!(ending, Ending::Closed(Closed::Stopped));
        assert!(started.elapsed() < STOP_GRACE, "ended by the stop, not by the deadline");
        assert!(client.list().expect("the holder answers again").is_empty());
    }

    #[test]
    fn a_signature_that_arrives_after_stop_is_not_used() {
        let mut client = by_hand(VERSION, |s| {
            next(s);
            assert_eq!(Request::parse(&next(s)), Some(Request::Stop));
            reply(s, Ending::Done(Some(vec![0xaa])));
        })
        .expect("agreed");
        let cancelled = cancelled_soon();
        let wait = Wait { timeout: Duration::from_secs(600), cancelled: &cancelled };
        assert_eq!(client.sign(b"k", b"d", &Ask { words: "w", wait: &wait }), Ending::Closed(Closed::Stopped));
    }

    #[test]
    fn a_holder_that_dies_ends_the_call_as_failed_not_as_signed() {
        let mut client = by_hand(VERSION, |s| {
            next(s);
        })
        .expect("agreed");
        let wait = Wait::up_to(Duration::from_secs(600));
        let ending = client.sign(b"k", b"d", &Ask { words: "w", wait: &wait });
        assert!(matches!(&ending, Ending::Failed(f) if f.reason == FailReason::Holder), "{ending:?}");
        assert!(client.list().is_err(), "a holder that died is not used again");
    }

    #[test]
    fn a_holder_of_another_version_is_not_used() {
        assert!(by_hand(VERSION + 1, |_| {}).is_err());
    }

    #[test]
    fn words_that_do_not_fit_fail_and_are_never_cut() {
        let dir = TestDir::new("holder-words");
        let mut client = start(&dir.path().join("keys"));
        let blob = client.create(KeyType::Ed25519, b"", Protection::None, KeyPurpose::Automatic).expect("create");
        let wait = Wait::up_to(Duration::from_secs(60));
        let mut sign = |words: &str| client.sign(&blob, b"d", &Ask { words, wait: &wait });
        assert!(matches!(sign(&"é".repeat(MAX_WORDS_CHARS)), Ending::Done(_)), "counted in characters");
        for words in ["é".repeat(MAX_WORDS_CHARS + 1), String::new(), "two\nlines".into()] {
            assert!(matches!(sign(&words), Ending::Failed(Failure { reason: FailReason::Words, .. })), "{words:?}");
        }
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = TestDir::new("fd-holder");
        let report = dir.path().join("report");
        let leak = Leak::new();
        let mut command = Command::new("/bin/sh");
        command.arg("-c").arg(leak.script(&report));
        let mut client = ChildHolder::launch(command, Path::new("/bin/sh"), dir.path()).expect("started");
        assert!(client.child.take().expect("a child").wait().expect("wait").success());
        assert_free(&report, "the key holder");
    }
}
