//! The SFTP backend of our own: a repository on a server that offers SFTP,
//! reached through an `ssh -s sftp` this module spawns.
//!
//! Why not OpenDAL's `sftp`: it cannot be given a pinned `known_hosts` file
//! and no extra `ssh` option, so strict host key checking passes only with
//! the key in the person's real `~/.ssh/known_hosts`. What a site hands out
//! is a pinned host key, and what it asks for is strict checking against
//! exactly that key (`crates/p-reserve/SPEC.md`, the SFTP row). Here the
//! command line is ours, and it is written down in [`ssh_arguments`]:
//!
//! - the pinned file is the only source of host keys (`UserKnownHostsFile`
//!   is it, `GlobalKnownHostsFile` is `/dev/null`) and ssh never writes to it
//!   (`StrictHostKeyChecking=yes`, `UpdateHostKeys=no`); an unknown or
//!   changed key ends the connection;
//! - no `ssh_config` is read (`-F /dev/null`), no password or keyboard
//!   prompt can happen (`BatchMode`), nothing is forwarded;
//! - the one identity is named (`-i`, with `IdentitiesOnly`): a key file, or
//!   the public half of a key an agent holds, reached on `agent_socket`; or no
//!   file is named and the keys are those the agent on `agent_socket` offers,
//!   which is the agent's to decide. Either way no other key file of the
//!   person's `~/.ssh` is offered. The agent may be a socket of this
//!   connection's own, relayed to pledge's bound key service
//!   ([`crate::relay`], on a Mac).
//!
//! The protocol is `openssh-sftp-client` over the child's pipes. The
//! repository layout is restic's (`config`, `keys/`, `snapshots/`, `index/`,
//! `data/<first two hex digits>/`), the one every backend of rustic writes.
//!
//! There is no reconnect: an operation on a connection that ended fails, and
//! the caller opens the repository again.

use std::ffi::OsString;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use futures_util::StreamExt;
use openssh_sftp_client::error::SftpErrorKind;
use openssh_sftp_client::fs::Fs;
use openssh_sftp_client::{Error as ClientError, Sftp, SftpOptions as ClientOptions};
use p_ermit::spawn::StdioOnly as _;
use rustic_core::{
    ALL_FILE_TYPES, BytesList, ErrorKind, FileType, Id, ReadBackend, RusticError, RusticResult, WriteBackend,
};
use tokio::io::{AsyncReadExt, AsyncSeekExt};
use tokio::process::{Child, Command};
use tokio::runtime::{Builder, Runtime};

use crate::relay::{Relay, Serving};

/// Where the repository is and how to reach it. Every path is absolute.
#[derive(Debug, Clone)]
pub struct SftpOptions {
    /// The host name or address; what the pinned file names.
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The repository's directory on the server; empty is the login directory.
    pub root: String,
    /// The pinned `known_hosts`: the only host keys that are trusted.
    pub known_hosts: PathBuf,
    /// The identity: a private key file, or the public half of a key the
    /// agent on `agent_socket` holds. `None`: whatever that agent offers, and
    /// no file; then there must be an `agent_socket` or a `relay`. Never
    /// defaulted.
    pub identity: Option<PathBuf>,
    /// The agent that signs. `None` is no agent at all, never the
    /// environment's `SSH_AUTH_SOCK`.
    pub agent_socket: Option<PathBuf>,
    /// In place of `agent_socket`: each connection makes a socket of its own,
    /// which serves only its `ssh`, and relays it to pledge.
    pub relay: Option<Arc<Relay>>,
    /// The `ssh` to run; `/usr/bin/ssh` on both Debian and macOS.
    pub ssh_program: PathBuf,
    /// How long the connection may take to come up, in seconds.
    pub connect_timeout: u32,
    /// The most bytes a second this connection writes to the server, all writers together; `None` is no limit. Reading is
    /// never limited.
    pub upload_limit: Option<u64>,
}

impl SftpOptions {
    pub fn new(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        root: impl Into<String>,
        known_hosts: impl Into<PathBuf>,
        identity: impl Into<PathBuf>,
    ) -> SftpOptions {
        SftpOptions {
            host: host.into(),
            port,
            user: user.into(),
            root: root.into(),
            known_hosts: known_hosts.into(),
            identity: Some(identity.into()),
            agent_socket: None,
            relay: None,
            ssh_program: PathBuf::from("/usr/bin/ssh"),
            connect_timeout: 20,
            upload_limit: None,
        }
    }

    /// Write at most `bytes_per_second` bytes a second to the server (at least 1).
    pub fn upload_limit(mut self, bytes_per_second: u64) -> SftpOptions {
        self.upload_limit = Some(bytes_per_second.max(1));
        self
    }

    pub fn agent_socket(mut self, socket: impl Into<PathBuf>) -> SftpOptions {
        self.agent_socket = Some(socket.into());
        self
    }

    /// A connection that names no identity file: it logs in with what the agent on `socket` offers.
    pub fn through_agent(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        root: impl Into<String>,
        known_hosts: impl Into<PathBuf>,
        socket: impl Into<PathBuf>,
    ) -> SftpOptions {
        let mut options = SftpOptions::new(host, port, user, root, known_hosts, PathBuf::new()).agent_socket(socket);
        options.identity = None;
        options
    }

    /// A connection that names no identity file and logs in with what pledge offers over `relay`.
    pub fn through_relay(
        host: impl Into<String>,
        port: u16,
        user: impl Into<String>,
        root: impl Into<String>,
        known_hosts: impl Into<PathBuf>,
        relay: Arc<Relay>,
    ) -> SftpOptions {
        let mut options = SftpOptions::new(host, port, user, root, known_hosts, PathBuf::new());
        options.identity = None;
        options.relay = Some(relay);
        options
    }
}

/// What went wrong with the connection, as a front end names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SftpFailure {
    /// An option is not acceptable; nothing was started.
    Options,
    /// `ssh` could not be started.
    Spawn,
    /// The server's host key is not the pinned one, or none is pinned for it.
    HostKey,
    /// The server refused the identity.
    Auth,
    /// The server could not be reached in time.
    Unreachable,
    /// Anything else, with `ssh`'s own words.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SftpError {
    pub failure: SftpFailure,
    pub detail: String,
}

impl std::fmt::Display for SftpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.failure, self.detail)
    }
}

impl std::error::Error for SftpError {}

fn refuse(detail: impl Into<String>) -> SftpError {
    SftpError { failure: SftpFailure::Options, detail: detail.into() }
}

/// A host, user or number that goes on the command line as an argument of its
/// own: no leading `-` (ssh would take it for an option), no space or control
/// character.
fn word(what: &str, value: &str) -> Result<(), SftpError> {
    if value.is_empty() {
        return Err(refuse(format!("{what} is empty")));
    }
    if value.starts_with('-') {
        return Err(refuse(format!("{what} starts with `-`")));
    }
    if value.chars().any(|c| c.is_whitespace() || c.is_control() || c == '"' || c == '\\' || c == '@') {
        return Err(refuse(format!("{what} holds a character that does not belong in one")));
    }
    Ok(())
}

/// A path that goes into an `ssh -o Name="..."` value.
fn option_path(what: &str, path: &Path) -> Result<String, SftpError> {
    let text = path.to_str().ok_or_else(|| refuse(format!("{what} is not text")))?;
    if !path.is_absolute() {
        return Err(refuse(format!("{what} is not an absolute path")));
    }
    if text.chars().any(|c| c.is_control() || c == '"' || c == '\\') {
        return Err(refuse(format!("{what} holds a quote, a backslash or a control character")));
    }
    Ok(text.to_owned())
}

/// The whole command line of the `ssh` that carries the connection (without
/// the program). Everything that makes the connection strict is here. With a
/// `relay`, `agent_socket` is the socket it made for this connection.
pub fn ssh_arguments(options: &SftpOptions) -> Result<Vec<OsString>, SftpError> {
    word("host", &options.host)?;
    word("user", &options.user)?;
    if options.port == 0 {
        return Err(refuse("port is 0"));
    }
    if options.connect_timeout == 0 {
        return Err(refuse("connect_timeout is 0"));
    }
    let known_hosts = option_path("known_hosts", &options.known_hosts)?;
    let (only, identity) = match &options.identity {
        Some(file) => ("yes", format!("IdentityFile=\"{}\"", option_path("identity", file)?)),
        // `none` also keeps ssh from the person's default key files.
        None if options.agent_socket.is_some() => ("no", "IdentityFile=none".to_owned()),
        None => return Err(refuse("neither an identity nor an agent_socket")),
    };
    let agent = match &options.agent_socket {
        Some(socket) => format!("IdentityAgent=\"{}\"", option_path("agent_socket", socket)?),
        None => "IdentityAgent=none".to_owned(),
    };
    let mut args: Vec<String> = vec!["-F".into(), "/dev/null".into()];
    for line in [
        "BatchMode=yes".to_owned(),
        "StrictHostKeyChecking=yes".to_owned(),
        format!("UserKnownHostsFile=\"{known_hosts}\""),
        "GlobalKnownHostsFile=/dev/null".to_owned(),
        "UpdateHostKeys=no".to_owned(),
        "VerifyHostKeyDNS=no".to_owned(),
        format!("IdentitiesOnly={only}"),
        // Not `-i`: ssh drops a `-i` file that is not there and then offers the person's default keys instead.
        identity,
        agent,
        "PasswordAuthentication=no".to_owned(),
        "KbdInteractiveAuthentication=no".to_owned(),
        "ClearAllForwardings=yes".to_owned(),
        "ForwardAgent=no".to_owned(),
        "LogLevel=ERROR".to_owned(),
        format!("ConnectTimeout={}", options.connect_timeout),
        "ServerAliveInterval=15".to_owned(),
        "ServerAliveCountMax=4".to_owned(),
    ] {
        args.push("-o".into());
        args.push(line);
    }
    args.extend(["-p".to_owned(), options.port.to_string(), "-l".to_owned(), options.user.clone()]);
    // `--` ends the options: a host can never be read as one.
    args.extend(["-s".to_owned(), "--".to_owned(), options.host.clone(), "sftp".to_owned()]);
    Ok(args.into_iter().map(OsString::from).collect())
}

/// What `ssh` said when it ended, as a failure.
fn classify(stderr: &str) -> SftpFailure {
    let s = stderr.to_ascii_lowercase();
    if s.contains("host key verification failed")
        || s.contains("remote host identification has changed")
        || s.contains("no matching host key")
        || s.contains("host key is not known")
        || s.contains("no ed25519 host key is known")
        || s.contains("no rsa host key is known")
        || s.contains("no ecdsa host key is known")
    {
        SftpFailure::HostKey
    } else if s.contains("permission denied") || s.contains("too many authentication failures") {
        SftpFailure::Auth
    } else if s.contains("connection refused")
        || s.contains("timed out")
        || s.contains("could not resolve")
        || s.contains("no route to host")
        || s.contains("network is unreachable")
    {
        SftpFailure::Unreachable
    } else {
        SftpFailure::Other
    }
}

const STDERR_KEPT: usize = 8 * 1024;

/// What ssh wrote to its stderr so far: all of it, for naming the failure, and its last three lines, escaped
/// and bounded, for a person (the first lines may be a banner or a long warning, the cause is last).
fn said(buffer: &Mutex<Vec<u8>>) -> (String, String) {
    let bytes = buffer.lock().unwrap_or_else(|p| p.into_inner());
    let all = String::from_utf8_lossy(&bytes).into_owned();
    let lines: Vec<&str> = all.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let last = lines[lines.len().saturating_sub(3)..].join(" | ");
    (all, crate::text::for_log(&last))
}

fn tail(buffer: &Mutex<Vec<u8>>) -> String {
    said(buffer).1
}

/// A repository over SFTP: an open connection, and the directory it is in.
pub struct SftpBackend {
    // Declared before `rt`: dropped (by `Drop`) while the runtime still runs.
    sftp: Option<Sftp>,
    child: Mutex<Option<Child>>,
    /// The agent socket of this `ssh`, where it has one of its own; closed before the `ssh` is reaped, and removed
    /// with the backend.
    relayed: Option<Serving>,
    stderr: Arc<Mutex<Vec<u8>>>,
    root: String,
    location: String,
    pacer: Option<Pacer>,
    rt: Runtime,
}

/// The pace of the bytes a backend writes: each slice of a file waits for its turn on one timeline, so that however many
/// threads write, the bytes a second stay at the limit.
struct Pacer {
    bytes_per_second: u64,
    free_at: Mutex<std::time::Instant>,
}

impl Pacer {
    /// The time `bytes` more wait for their turn; the turn is theirs from then on.
    fn turn(&self, bytes: usize) -> Duration {
        let now = std::time::Instant::now();
        let mut free_at = self.free_at.lock().unwrap_or_else(|p| p.into_inner());
        let start = (*free_at).max(now);
        *free_at = start + Duration::from_secs_f64(bytes as f64 / self.bytes_per_second as f64);
        start - now
    }
}

/// A file is written in slices of this size, each paced.
const SLICE: usize = 64 * 1024;

impl std::fmt::Debug for SftpBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SftpBackend").field("location", &self.location).finish_non_exhaustive()
    }
}

static TEMP: AtomicU64 = AtomicU64::new(0);

/// The three ways the start of the connection ends badly, before the stderr
/// of `ssh` is known.
enum Start {
    Spawn(String),
    /// With what the relay says of pledge, where it got no answer.
    Hello(String, Option<String>),
}

fn timed_out() -> ClientError {
    ClientError::IOError(std::io::Error::new(std::io::ErrorKind::TimedOut, "no answer in time"))
}

impl SftpBackend {
    /// Start `ssh -s sftp` and the protocol on its pipes. Returns once the
    /// server has answered the protocol's hello, so a refused host key or
    /// identity is an error here, not at the first operation.
    pub fn connect(options: &SftpOptions) -> Result<SftpBackend, SftpError> {
        let (args, socket) = match &options.relay {
            None => (ssh_arguments(options)?, None),
            Some(_) if options.agent_socket.is_some() => return Err(refuse("both an agent_socket and a relay")),
            Some(relay) => {
                let socket = relay.bind().map_err(|e| SftpError {
                    failure: SftpFailure::Other,
                    detail: format!("no socket for the agent of ssh: {e}"),
                })?;
                (ssh_arguments(&options.clone().agent_socket(socket.path()))?, Some(socket))
            }
        };
        let identity = options.identity.as_ref().map(|path| ("identity", path));
        for (what, path) in std::iter::once(("known_hosts", &options.known_hosts)).chain(identity) {
            if !path.is_file() {
                return Err(refuse(format!(
                    "{what} {} is not a file",
                    crate::text::shown(&path.display().to_string())
                )));
            }
        }
        let rt = Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .map_err(|e| SftpError { failure: SftpFailure::Spawn, detail: format!("no runtime: {e}") })?;
        let stderr = Arc::new(Mutex::new(Vec::new()));
        let mut command = Command::new(&options.ssh_program);
        command
            .args(&args)
            .env_clear()
            .env("LC_ALL", "C")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        command.as_std_mut().stdio_only();
        if let Some(path) = std::env::var_os("PATH") {
            command.env("PATH", path);
        }
        let patience = Duration::from_secs(u64::from(options.connect_timeout) + 10);
        let program = options.ssh_program.display().to_string();
        let sink = stderr.clone();
        let started = rt.block_on(async move {
            let mut child = command.spawn().map_err(|e| Start::Spawn(format!("could not start {program}: {e}")))?;
            // Served from here, where the process id of this `ssh` is known: it has not been reaped.
            let relayed = match (socket, child.id()) {
                (Some(socket), Some(ssh)) => Some(
                    socket.serve(ssh).map_err(|e| Start::Spawn(format!("could not serve the agent of ssh: {e}")))?,
                ),
                _ => None,
            };
            let stdin = child.stdin.take().expect("piped");
            let stdout = child.stdout.take().expect("piped");
            let mut err = child.stderr.take().expect("piped");
            let drain = tokio::spawn(async move {
                let mut chunk = [0u8; 1024];
                while let Ok(n) = err.read(&mut chunk).await {
                    if n == 0 {
                        break;
                    }
                    let mut kept = sink.lock().unwrap_or_else(|p| p.into_inner());
                    if kept.len() < STDERR_KEPT {
                        kept.extend_from_slice(&chunk[..n]);
                    }
                }
            });
            let hello = match tokio::time::timeout(patience, Sftp::new(stdin, stdout, ClientOptions::new())).await {
                Ok(result) => result,
                Err(_) => Err(timed_out()),
            };
            match hello {
                Ok(sftp) => Ok((sftp, child, relayed)),
                Err(e) => {
                    // Before `ssh` can be reaped: its process id is another program's to get from then on.
                    if let Some(relayed) = &relayed {
                        relayed.close();
                    }
                    // ssh says why it ended on its stderr: give it a moment to end and say it.
                    if tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err() {
                        let _ = child.start_kill();
                        let _ = child.wait().await;
                    }
                    let _ = tokio::time::timeout(Duration::from_secs(1), drain).await;
                    let relay = relayed.as_ref().and_then(Serving::failure).map(str::to_owned);
                    Err(Start::Hello(e.to_string(), relay))
                }
            }
        });
        match started {
            Ok((sftp, child, relayed)) => {
                let root = options.root.trim_end_matches('/').to_owned();
                let root = if root.is_empty() && options.root.starts_with('/') { "/".to_owned() } else { root };
                Ok(SftpBackend {
                    sftp: Some(sftp),
                    child: Mutex::new(Some(child)),
                    relayed,
                    stderr,
                    location: format!("sftp://{}@{}:{}/{}", options.user, options.host, options.port, options.root),
                    root,
                    pacer: options.upload_limit.map(|bytes_per_second| Pacer {
                        bytes_per_second,
                        free_at: Mutex::new(std::time::Instant::now()),
                    }),
                    rt,
                })
            }
            Err(Start::Spawn(detail)) => Err(SftpError { failure: SftpFailure::Spawn, detail }),
            Err(Start::Hello(why, relay)) => {
                let (all, shown) = said(&stderr);
                let (failure, mut detail) = if all.trim().is_empty() {
                    (SftpFailure::Other, format!("the protocol did not start: {why}"))
                } else {
                    (classify(&all), shown)
                };
                if let Some(relay) = relay {
                    detail = format!("{detail} | {}", crate::text::for_log(&relay));
                }
                Err(SftpError { failure, detail })
            }
        }
    }

    fn sftp(&self) -> &Sftp {
        self.sftp.as_ref().expect("open until dropped")
    }

    /// `relative` under the repository's directory.
    fn at(&self, relative: &str) -> String {
        if self.root.is_empty() {
            relative.to_owned()
        } else if self.root == "/" {
            format!("/{relative}")
        } else {
            format!("{}/{relative}", self.root)
        }
    }

    /// How many entries the repository's directory holds, `.` and `..` not counted; `None` if there is no
    /// such directory. Anything but "no such file" is an error: a directory that could not be looked at is
    /// not an empty one.
    pub fn entries_in_root(&self) -> RusticResult<Option<usize>> {
        let dir = if self.root.is_empty() { ".".to_owned() } else { self.root.clone() };
        let mut fs = self.sftp().fs();
        let at = dir.clone();
        self.block(async move {
            let opened = match fs.open_dir(&at).await {
                Ok(d) => d,
                Err(e) if not_found(&e) => return Ok(None),
                Err(e) => return Err(e),
            };
            let mut listing = Box::pin(opened.read_dir());
            let mut count = 0usize;
            while let Some(entry) = listing.next().await {
                if !matches!(entry?.filename().to_str(), Some("." | "..")) {
                    count += 1;
                }
            }
            Ok(Some(count))
        })
        .map_err(|e| self.fail("Looking at the repository's directory failed in the backend.", &dir, e))
    }

    fn path(&self, tpe: FileType, id: &Id) -> String {
        let hex = id.to_hex();
        match tpe {
            FileType::Config => self.at("config"),
            FileType::Pack => self.at(&format!("data/{}/{}", &hex[0..2], &hex[..])),
            _ => self.at(&format!("{}/{}", tpe.dirname(), &hex[..])),
        }
    }

    fn block<T>(&self, work: impl Future<Output = Result<T, ClientError>>) -> Result<T, ClientError> {
        self.rt.block_on(work)
    }

    /// A backend error with what ssh said, if it said anything.
    fn fail(&self, what: &'static str, path: &str, error: ClientError) -> Box<RusticError> {
        let said = tail(&self.stderr);
        let mut e = RusticError::with_source(ErrorKind::Backend, what, error).attach_context("path", path.to_owned());
        if !said.is_empty() {
            e = e.attach_context("ssh", said);
        }
        e
    }
}

fn not_found(error: &ClientError) -> bool {
    matches!(error, ClientError::SftpError(SftpErrorKind::NoSuchFile, _))
}

fn already_there(error: &ClientError) -> bool {
    matches!(error, ClientError::SftpError(SftpErrorKind::Failure, _))
}

/// The regular files of a directory with their sizes; a missing directory has none.
async fn files(mut fs: Fs, dir: &str) -> Result<Vec<(String, u64)>, ClientError> {
    let opened = match fs.open_dir(dir).await {
        Ok(d) => d,
        Err(e) if not_found(&e) => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut listing = Box::pin(opened.read_dir());
    let mut found = Vec::new();
    while let Some(entry) = listing.next().await {
        let entry = entry?;
        if entry.file_type().is_some_and(|t| t.is_file())
            && let Some(name) = entry.filename().to_str()
        {
            found.push((name.to_owned(), entry.metadata().len().unwrap_or(0)));
        }
    }
    Ok(found)
}

async fn subdirectories(mut fs: Fs, dir: &str) -> Result<Vec<String>, ClientError> {
    let opened = match fs.open_dir(dir).await {
        Ok(d) => d,
        Err(e) if not_found(&e) => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut listing = Box::pin(opened.read_dir());
    let mut found = Vec::new();
    while let Some(entry) = listing.next().await {
        let entry = entry?;
        if entry.file_type().is_some_and(|t| t.is_dir())
            && let Some(name) = entry.filename().to_str()
            && name != "."
            && name != ".."
        {
            found.push(name.to_owned());
        }
    }
    Ok(found)
}

/// `path` and every directory above it that is not there yet, each 0700.
async fn make_directories(mut fs: Fs, path: &str) -> Result<(), ClientError> {
    let mut at = String::new();
    if path.starts_with('/') {
        at.push('/');
    }
    for part in path.split('/').filter(|p| !p.is_empty()) {
        if !at.is_empty() && !at.ends_with('/') {
            at.push('/');
        }
        at.push_str(part);
        match fs.create_dir(&at).await {
            Ok(()) => {
                // The mode is best effort: a server that refuses it still has the directory.
                let _ = fs.set_permissions(&at, 0o700u16.into()).await;
            }
            Err(e) => {
                // Already there (or a directory the person may not make but may use) is fine.
                match fs.metadata(&at).await {
                    Ok(m) if m.file_type().is_some_and(|t| t.is_dir()) => {}
                    _ => return Err(e),
                }
            }
        }
    }
    Ok(())
}

impl ReadBackend for SftpBackend {
    fn location(&self) -> String {
        self.location.clone()
    }

    fn list_with_size(&self, tpe: FileType) -> RusticResult<Vec<(Id, u32)>> {
        let fs = self.sftp().fs();
        let size = |name: &str, len: u64| -> RusticResult<u32> {
            u32::try_from(len).map_err(|_| {
                RusticError::new(
                    ErrorKind::Backend,
                    "The file `{name}` is larger than 4 GiB, which a repository never holds.",
                )
                .attach_context("name", name.to_owned())
            })
        };
        if tpe == FileType::Config {
            let path = self.at("config");
            return match self.block({
                let mut fs = fs.clone();
                let path = path.clone();
                async move { fs.metadata(&path).await }
            }) {
                Ok(m) if m.file_type().is_some_and(|t| t.is_file()) => {
                    Ok(vec![(Id::default(), size("config", m.len().unwrap_or(0))?)])
                }
                Ok(_) => Ok(Vec::new()),
                Err(e) if not_found(&e) => Ok(Vec::new()),
                Err(e) => Err(self.fail("Looking for `config` failed in the backend.", &path, e)),
            };
        }
        let dir = self.at(tpe.dirname());
        let found = if tpe == FileType::Pack {
            self.block({
                let dir = dir.clone();
                async move {
                    let names = subdirectories(fs.clone(), &dir).await?;
                    let lists = futures_util::stream::iter(names)
                        .map(|name| {
                            let fs = fs.clone();
                            let sub = format!("{dir}/{name}");
                            async move { files(fs, &sub).await }
                        })
                        .buffer_unordered(8)
                        .collect::<Vec<_>>()
                        .await;
                    let mut all = Vec::new();
                    for list in lists {
                        all.extend(list?);
                    }
                    Ok(all)
                }
            })
        } else {
            self.block({
                let dir = dir.clone();
                async move { files(fs, &dir).await }
            })
        }
        .map_err(|e| self.fail("Listing failed in the backend.", &dir, e))?;
        let mut out = Vec::new();
        for (name, len) in found {
            if let Some(id) = Id::parse_some(&name, tpe) {
                out.push((id, size(&name, len)?));
            }
        }
        Ok(out)
    }

    fn read_full(&self, tpe: FileType, id: &Id) -> RusticResult<Bytes> {
        let path = self.path(tpe, id);
        let mut fs = self.sftp().fs();
        let read = path.clone();
        self.block(async move { fs.read(&read).await })
            .map(|b| b.freeze())
            .map_err(|e| self.fail("Reading a file failed in the backend.", &path, e))
    }

    fn read_partial(&self, tpe: FileType, id: &Id, _cacheable: bool, offset: u32, length: u32) -> RusticResult<Bytes> {
        let path = self.path(tpe, id);
        let sftp = self.sftp();
        let read = path.clone();
        self.block(async move {
            let mut file = sftp.open(&read).await?;
            file.seek(std::io::SeekFrom::Start(u64::from(offset))).await?;
            let got = file.read_all(length as usize, bytes::BytesMut::new()).await?;
            file.close().await?;
            Ok(got.freeze())
        })
        .map_err(|e| self.fail("Reading part of a file failed in the backend.", &path, e))
    }

    fn warmup_path(&self, tpe: FileType, id: &Id) -> String {
        self.path(tpe, id)
    }
}

impl WriteBackend for SftpBackend {
    fn create(&self) -> RusticResult<()> {
        let root = self.root.clone();
        let fs = self.sftp().fs();
        let mut dirs: Vec<String> =
            ALL_FILE_TYPES.iter().filter(|t| **t != FileType::Config).map(|t| self.at(t.dirname())).collect();
        dirs.extend((0..=255u8).map(|n| self.at(&format!("data/{n:02x}"))));
        self.block(async move {
            if !root.is_empty() {
                make_directories(fs.clone(), &root).await?;
            }
            let made = futures_util::stream::iter(dirs)
                .map(|dir| {
                    let fs = fs.clone();
                    async move { make_directories(fs, &dir).await }
                })
                .buffer_unordered(8)
                .collect::<Vec<_>>()
                .await;
            made.into_iter().collect::<Result<Vec<_>, _>>().map(|_| ())
        })
        .map_err(|e| self.fail("Making the repository's directories failed in the backend.", &self.root, e))
    }

    fn write_bytes(&self, tpe: FileType, id: &Id, _cacheable: bool, content: BytesList) -> RusticResult<()> {
        let path = self.path(tpe, id);
        let temporary = format!("{path}.tmp-{}-{}", std::process::id(), TEMP.fetch_add(1, Ordering::Relaxed));
        let sftp = self.sftp();
        let pacer = self.pacer.as_ref();
        let chunks = content.into_vec();
        let (target, partial) = (path.clone(), temporary.clone());
        self.block(async move {
            let mut fs = sftp.fs();
            let mut opened = sftp.options().write(true).create_new(true).open(&partial).await;
            if let Err(e) = &opened {
                // A pack's directory made by someone else's `init` may be missing: make it, once.
                if not_found(e)
                    && let Some((dir, _)) = partial.rsplit_once('/')
                {
                    make_directories(fs.clone(), dir).await?;
                    opened = sftp.options().write(true).create_new(true).open(&partial).await;
                }
            }
            let mut file = opened?;
            let written = async {
                let _ = file.set_permissions(0o600u16.into()).await;
                for chunk in &chunks {
                    for slice in chunk.chunks(SLICE) {
                        if let Some(pacer) = pacer {
                            tokio::time::sleep(pacer.turn(slice.len())).await;
                        }
                        file.write_all(slice).await?;
                    }
                }
                if sftp.support_fsync() {
                    file.sync_all().await?;
                }
                Ok::<(), ClientError>(())
            }
            .await;
            let closed = file.close().await;
            let result = match (written, closed) {
                (Ok(()), Ok(())) => fs.rename(&partial, &target).await,
                (Err(e), _) | (_, Err(e)) => Err(e),
            };
            if let Err(e) = result {
                // The content is named by its hash: a file already there is the same file.
                let there = fs.metadata(&target).await.ok().and_then(|m| m.len());
                let _ = fs.remove_file(&partial).await;
                if already_there(&e) && there == Some(chunks.iter().map(|c| c.len() as u64).sum()) {
                    return Ok(());
                }
                return Err(e);
            }
            Ok(())
        })
        .map_err(|e| self.fail("Writing a file failed in the backend.", &path, e))
    }

    fn remove(&self, tpe: FileType, id: &Id, _cacheable: bool) -> RusticResult<()> {
        let path = self.path(tpe, id);
        let mut fs = self.sftp().fs();
        let gone = path.clone();
        self.block(async move { fs.remove_file(&gone).await })
            .map_err(|e| self.fail("Removing a file failed in the backend.", &path, e))
    }
}

impl Drop for SftpBackend {
    fn drop(&mut self) {
        let sftp = self.sftp.take();
        let child = self.child.lock().unwrap_or_else(|p| p.into_inner()).take();
        // Before `ssh` can be reaped: its process id is another program's to get from then on.
        if let Some(relayed) = &self.relayed {
            relayed.close();
        }
        self.rt.block_on(async {
            if let Some(sftp) = sftp {
                let _ = tokio::time::timeout(Duration::from_secs(5), sftp.close()).await;
            }
            if let Some(mut child) = child
                && tokio::time::timeout(Duration::from_secs(3), child.wait()).await.is_err()
            {
                let _ = child.start_kill();
                let _ = child.wait().await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    fn options() -> SftpOptions {
        SftpOptions::new("backup.example", 22, "person", "/srv/repo", "/state/known_hosts", "/state/key.pub")
    }

    fn line(options: &SftpOptions) -> String {
        ssh_arguments(options)
            .expect("arguments")
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn the_ssh_command_line_trusts_only_the_pinned_file_reads_no_config_and_names_the_one_identity() {
        let text = line(&options().agent_socket("/run/pledge/agent.sock"));
        for needed in [
            "-F /dev/null",
            "StrictHostKeyChecking=yes",
            "UserKnownHostsFile=\"/state/known_hosts\"",
            "GlobalKnownHostsFile=/dev/null",
            "UpdateHostKeys=no",
            "BatchMode=yes",
            "IdentitiesOnly=yes",
            "IdentityAgent=\"/run/pledge/agent.sock\"",
            "IdentityFile=\"/state/key.pub\"",
            "ClearAllForwardings=yes",
            "-s -- backup.example sftp",
        ] {
            assert!(text.contains(needed), "`{needed}` is missing from: {text}");
        }
        assert!(!text.contains("StrictHostKeyChecking=no") && !text.contains("accept-new"), "{text}");
        assert!(line(&options()).contains("IdentityAgent=none"), "no agent given is no agent, not the environment's");
    }

    #[test]
    fn a_value_that_ssh_could_read_as_an_option_or_a_second_value_is_refused() {
        let refuse = |change: &dyn Fn(&mut SftpOptions)| {
            let mut o = options();
            change(&mut o);
            assert_eq!(ssh_arguments(&o).expect_err("refused").failure, SftpFailure::Options);
        };
        refuse(&|o| o.host = "-oProxyCommand=true".into());
        refuse(&|o| o.host = "host name".into());
        refuse(&|o| o.user = "-l".into());
        refuse(&|o| o.user = "a@b".into());
        refuse(&|o| o.known_hosts = "relative/known_hosts".into());
        refuse(&|o| o.known_hosts = "/state/\"x".into());
        refuse(&|o| o.identity = Some("/state/key\npub".into()));
        refuse(&|o| o.agent_socket = Some("/run/a b\\c".into()));
        refuse(&|o| o.port = 0);
        // A path with a space is fine: it is quoted.
        let mut spaced = options();
        spaced.known_hosts = "/Users/a person/known_hosts".into();
        assert!(line(&spaced).contains("UserKnownHostsFile=\"/Users/a person/known_hosts\""));
    }

    #[test]
    fn an_identity_or_a_pinned_file_that_is_not_there_is_refused_before_ssh_is_started() {
        // ssh would drop a missing identity and offer the person's own default keys instead.
        let dir = tempfile::tempdir().expect("tempdir");
        let there = dir.path().join("there");
        std::fs::write(&there, "x").expect("file");
        let mut o = options();
        o.ssh_program = "/nonexistent/ssh".into();
        o.known_hosts = there.clone();
        o.identity = Some(dir.path().join("missing.pub"));
        assert_eq!(SftpBackend::connect(&o).expect_err("no identity").failure, SftpFailure::Options);
        o.identity = Some(there);
        o.known_hosts = dir.path().join("missing");
        assert_eq!(SftpBackend::connect(&o).expect_err("no pinned file").failure, SftpFailure::Options);
    }

    #[test]
    fn what_ssh_says_when_it_ends_is_named() {
        assert_eq!(classify("Host key verification failed.\n"), SftpFailure::HostKey);
        assert_eq!(classify("@@@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @@@"), SftpFailure::HostKey);
        assert_eq!(classify("person@h: Permission denied (publickey)."), SftpFailure::Auth);
        assert_eq!(classify("ssh: connect to host h port 22: Connection refused"), SftpFailure::Unreachable);
        assert_eq!(classify("something else"), SftpFailure::Other);
    }

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report");
        let leak = Leak::new();
        let ssh = dir.path().join("ssh");
        p_ermit::spawn::stand_in::write(&ssh, &format!("#!/bin/sh\n{}", leak.script(&report)), 0o700);
        let (hosts, key) = (dir.path().join("known_hosts"), dir.path().join("key.pub"));
        std::fs::write(&hosts, "").unwrap();
        std::fs::write(&key, "").unwrap();
        let mut o = SftpOptions::new("backup.example", 22, "person", "/srv/repo", hosts, key);
        o.ssh_program = ssh;
        // The stand-in is not cut short while it writes what it holds: the patience is more than the hang guard's.
        o.connect_timeout = u32::try_from(crate::guard::HANG_GUARD.as_secs()).unwrap();
        // The stand-in speaks no SFTP and ends: the connection fails after it ran.
        assert!(SftpBackend::connect(&o).is_err());
        assert_free(&report, "ssh");
    }
}
