//! preserve's own SSH agent socket for one `ssh`, relayed to pledge's bound key service (ADR
//! `preserves-bound-key-only-over-xpc` in `doc/adr/`, point 4).
//!
//! On a Mac pledge offers preserve's bound key only over its Mach service, to the signed preserve. `ssh` speaks to an
//! agent on a Unix socket, so preserve gives each `ssh` it starts a socket of its own, in a directory of mode 0700:
//!
//! - **only that `ssh`**: a connection is served only if the process at its other end (`LOCAL_PEERPID`) is the process
//!   id of that `ssh`, and only until [`Serving::close`], which is called before the `ssh` is reaped: until then no
//!   other process can have that id. Every other connection is dropped;
//! - **frames, not requests**: a frame is read by its length, at most [`MAX_MESSAGE`] bytes after the length, and goes
//!   as it is, length included, as one XPC message; the one message that answers it goes back the same way. Nothing of
//!   the agent protocol is interpreted, and no key is here;
//! - **one XPC connection for each of `ssh`'s**, since pledge keeps the session binding per connection, with pledge's
//!   code signing requirement set on it before anything is sent.
//!
//! What the relay needs of a Mac is [`System`]; the tests put a model of libxpc in its place.

use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use std::{fs, ptr};

use p_ermit::peer::{LOG_INTERVAL, Peer, Throttle};
use p_ermit::xpc::{self, Connection, End, Event, Handler};

/// pledge's Mach service for the bound keys.
pub const SERVICE: &str = "de.c-it-work.procession.pledge.bound";
/// pledge's code signing identifier.
const PLEDGE_IDENTIFIER: &str = "de.c-it-work.procession.pledge";

/// What preserve requires of whatever answers for pledge on a Mach service: pledge, signed with a Developer ID of
/// `team`, preserve's own. `None` for a team that is none.
#[must_use]
pub fn requirement_on_pledge(team: &str) -> Option<String> {
    xpc::developer_id_requirement(team, PLEDGE_IDENTIFIER)
}
/// The longest agent message that is relayed, its four bytes of length not counted; pledge takes no longer one.
pub const MAX_MESSAGE: usize = 256 * 1024;
/// How long pledge may take to answer one message. A bound key signs without a dialog.
const ANSWER: Duration = Duration::from_secs(30);
/// The socket's name in its directory.
const SOCKET: &str = "agent";

/// What the relay needs of a Mac.
pub trait System: Send + Sync {
    /// The process at the other end of `connection`, as the kernel says it (`LOCAL_PEERPID`); `None` where it cannot
    /// be read.
    fn peer_process(&self, connection: &UnixStream) -> Option<i32> {
        Peer::read(connection).ok()?.pid()
    }

    /// A connection to the Mach service `service` with `requirement` on its peer, set before anything can be sent; its
    /// events go to `handler`. `Err`: why there is none.
    fn connect(&self, service: &str, requirement: &str, handler: Handler) -> Result<Arc<dyn Connection>, String>;

    /// A line about a connection that was dropped or got no answer, for whoever reads preserve's log.
    fn log(&self, line: &str) {
        eprintln!("{line}");
    }
}

/// libxpc.
#[cfg(target_os = "macos")]
pub struct LibXpc;

#[cfg(target_os = "macos")]
impl System for LibXpc {
    fn connect(&self, service: &str, requirement: &str, handler: Handler) -> Result<Arc<dyn Connection>, String> {
        xpc::connect(service, requirement, handler)
    }
}

/// Where the sockets are made, and what they are relayed to.
pub struct Relay {
    directory: PathBuf,
    requirement: String,
    system: Arc<dyn System>,
}

impl std::fmt::Debug for Relay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Relay").field("directory", &self.directory).finish_non_exhaustive()
    }
}

static NUMBER: AtomicU64 = AtomicU64::new(0);

impl Relay {
    /// A relay to the pledge of `team`, preserve's own, that makes its sockets under `directory`. `None` for a team
    /// that is none.
    #[must_use]
    pub fn new(team: &str, directory: impl Into<PathBuf>, system: Arc<dyn System>) -> Option<Relay> {
        let requirement = requirement_on_pledge(team)?;
        Some(Relay { directory: directory.into(), requirement, system })
    }

    /// The socket for one `ssh`, in a new directory of mode 0700. It listens; nothing is accepted until
    /// [`Bound::serve`] names the `ssh`.
    ///
    /// # Errors
    ///
    /// No directory or socket could be made.
    pub fn bind(&self) -> io::Result<Bound> {
        if !self.directory.is_absolute() {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "no directory for the socket"));
        }
        let mut tries = 0;
        let own = loop {
            let number = NUMBER.fetch_add(1, Ordering::Relaxed);
            let own = self.directory.join(format!("p-reserve-ssh-{}-{number}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&own) {
                Ok(()) => break own,
                // What a preserve that was killed left under the same process id.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists && tries < 100 => tries += 1,
                Err(e) => return Err(e),
            }
        };
        let place = Place { socket: own.join(SOCKET), directory: own };
        // The umask may have taken the owner's own bits.
        fs::set_permissions(&place.directory, fs::Permissions::from_mode(0o700))?;
        let listener = UnixListener::bind(&place.socket)?;
        listener.set_nonblocking(true)?;
        Ok(Bound { listener, place, requirement: self.requirement.clone(), system: Arc::clone(&self.system) })
    }
}

/// A socket and its directory, removed when dropped.
struct Place {
    socket: PathBuf,
    directory: PathBuf,
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.socket);
        let _ = fs::remove_dir(&self.directory);
    }
}

/// A socket that listens and serves nobody yet.
pub struct Bound {
    listener: UnixListener,
    place: Place,
    requirement: String,
    system: Arc<dyn System>,
}

/// What the connections of one socket share.
struct Shared {
    requirement: String,
    system: Arc<dyn System>,
    /// The `ssh` that is served; `None` from [`Serving::close`] on.
    ssh: Mutex<Option<i32>>,
    /// Why pledge gave no answer, the first time it gave none.
    failure: OnceLock<String>,
}

impl Bound {
    /// The path for `ssh`'s `IdentityAgent`.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.place.socket
    }

    /// Serves the `ssh` with the process id `ssh`, which the caller started and has not reaped. The caller calls
    /// [`Serving::close`] before it reaps it.
    ///
    /// # Errors
    ///
    /// No thread could be started.
    pub fn serve(self, ssh: u32) -> io::Result<Serving> {
        let ssh = i32::try_from(ssh).ok().filter(|ssh| *ssh > 0);
        let ssh = ssh.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a process id"))?;
        let shared = Arc::new(Shared {
            requirement: self.requirement,
            system: self.system,
            ssh: Mutex::new(Some(ssh)),
            failure: OnceLock::new(),
        });
        // Dropping `stop` ends the accepting thread's wait.
        let (stop, stopped) = UnixStream::pair()?;
        let accepting = Arc::clone(&shared);
        let listener = self.listener;
        let thread = thread::Builder::new()
            .name("ssh-agent-relay".to_owned())
            .spawn(move || accept(&listener, &stopped, &accepting, ssh))?;
        Ok(Serving { shared, stop: Mutex::new(Some(stop)), thread: Some(thread), place: self.place })
    }
}

/// The socket of one `ssh`, served. Dropping it closes it and removes the socket.
pub struct Serving {
    shared: Arc<Shared>,
    stop: Mutex<Option<UnixStream>>,
    thread: Option<JoinHandle<()>>,
    place: Place,
}

impl Serving {
    /// The socket's path.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.place.socket
    }

    /// No connection is served from the return of this on; one that was admitted before goes on. To be called before
    /// the `ssh` is reaped, since its process id is another program's to get from then on.
    pub fn close(&self) {
        *self.shared.ssh.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.stop.lock().unwrap_or_else(PoisonError::into_inner).take();
    }

    /// Why pledge gave `ssh` no answer, if it gave none: for the words about a login that failed.
    #[must_use]
    pub fn failure(&self) -> Option<&str> {
        self.shared.failure.get().map(String::as_str)
    }
}

impl Drop for Serving {
    fn drop(&mut self) {
        self.close();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Accepts until `stopped` ends, and starts the relaying of each connection of the `ssh`.
fn accept(listener: &UnixListener, stopped: &UnixStream, shared: &Arc<Shared>, ssh: i32) {
    let mut dropped = Throttle::new("preserve", LOG_INTERVAL);
    loop {
        let mut wait =
            [listener.as_raw_fd(), stopped.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        // SAFETY: `wait` is two valid entries, as the count says; no timeout.
        let ready = unsafe { libc::poll(ptr::from_mut(&mut wait).cast(), 2, -1) };
        if ready < 0 && io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
            continue;
        }
        if ready < 0 || wait[1].revents != 0 {
            return;
        }
        let connection = match listener.accept() {
            Ok((connection, _)) => connection,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::ConnectionAborted) => continue,
            Err(e) => {
                shared.system.log(&format!("preserve: the agent socket of ssh {ssh} accepts no more: {e}"));
                return;
            }
        };
        // Read and compared under the lock that `close` takes: nothing is admitted after it returned.
        let peer = {
            let served = shared.ssh.lock().unwrap_or_else(PoisonError::into_inner);
            let peer = shared.system.peer_process(&connection);
            if served.is_some() && peer == *served { Ok(()) } else { Err(peer) }
        };
        if let Err(peer) = peer {
            let peer = peer.map_or_else(|| "that cannot be read".to_owned(), |peer| peer.to_string());
            dropped.report(
                &format!("the agent socket of ssh {ssh} dropped a connection of process {peer}"),
                &mut |line| shared.system.log(line),
            );
            continue;
        }
        let shared = Arc::clone(shared);
        // An accepted socket of a Mac keeps the listener's non-blocking mode.
        if connection.set_nonblocking(false).is_ok() {
            // A thread that cannot be started drops the connection, and ssh says that its agent ended.
            let _ = thread::Builder::new().name("ssh-agent-frames".to_owned()).spawn(move || {
                let mut connection = connection;
                if let Err(why) = frames(&mut connection, &shared) {
                    shared.system.log(&format!("preserve: {why}"));
                    let _ = shared.failure.set(why);
                }
                // `connection` is closed only here, with the reason already there for whoever reads the end.
            });
        }
    }
}

/// One agent message with its length from `from`; `None` where there is no further one to relay: the connection
/// ended, or what follows is longer than [`MAX_MESSAGE`].
fn read_frame(from: &mut impl Read) -> Option<Vec<u8>> {
    let mut length = [0_u8; 4];
    from.read_exact(&mut length).ok()?;
    let n = usize::try_from(u32::from_be_bytes(length)).ok().filter(|n| *n <= MAX_MESSAGE)?;
    let mut frame = vec![0; 4 + n];
    frame[..4].copy_from_slice(&length);
    from.read_exact(&mut frame[4..]).ok()?;
    Some(frame)
}

/// Whether `bytes` are one message with its length and nothing else.
fn is_one_frame(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    read_frame(&mut rest).is_some() && rest.is_empty()
}

/// Relays one connection of `ssh` until it ends.
///
/// # Errors
///
/// Why pledge gave no answer.
fn frames(ssh: &mut UnixStream, shared: &Shared) -> Result<(), String> {
    let (answers, answered) = mpsc::channel::<Result<Vec<u8>, End>>();
    let ended = Arc::new(OnceLock::new());
    let seen = Arc::clone(&ended);
    let mut handler: Option<Handler> = Some(Box::new(move |event| match event {
        Event::Data(bytes) => answers.send(Ok(bytes.to_vec())).is_err(),
        Event::End(end) => {
            let _ = seen.set(end);
            let _ = answers.send(Err(end));
            true
        }
    }));
    let mut pledge = None;
    let outcome = loop {
        let Some(request) = read_frame(ssh) else { break Ok(()) };
        // Connected at the first message: a connection that asks nothing reaches nobody.
        if let Some(handler) = handler.take() {
            match shared.system.connect(SERVICE, &shared.requirement, handler) {
                Ok(connected) => pledge = Some(connected),
                Err(why) => break Err(format!("no connection to pledge's bound key service: {why}")),
            }
        }
        let Some(pledge) = &pledge else { break Ok(()) };
        // After an end libxpc would take a further message to a new pledge, which knows nothing of this session.
        if let Some(end) = ended.get() {
            break Err(without(*end));
        }
        pledge.send(&request);
        match answered.recv_timeout(ANSWER) {
            Ok(Ok(answer)) if is_one_frame(&answer) => {
                if ssh.write_all(&answer).is_err() {
                    break Ok(());
                }
            }
            Ok(Ok(_)) => break Err("pledge's bound key service answered with what is no agent message".to_owned()),
            Ok(Err(end)) => break Err(without(end)),
            Err(_) => break Err("pledge's bound key service did not answer in time".to_owned()),
        }
    };
    if let Some(pledge) = pledge {
        pledge.cancel();
    }
    outcome
}

/// What an end of the connection to pledge means.
fn without(end: End) -> String {
    match end {
        End::Invalid => "pledge's bound key service is not there: only a release's pledge, started by its launch \
                         agent, serves it"
            .to_owned(),
        End::Requirement => {
            "what answers as pledge's bound key service does not satisfy preserve's requirement on pledge".to_owned()
        }
        End::Interrupted => {
            "pledge ended the connection without an answer: it serves only the signed preserve".to_owned()
        }
        other => format!("the connection to pledge's bound key service ended: {other:?}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::HANG_GUARD;

    const TEAM: &str = "ABCDE12345";
    /// `SSH_AGENTC_REQUEST_IDENTITIES`, as a frame.
    const LIST: [u8; 5] = [0, 0, 0, 1, 11];

    /// libxpc with pledge behind it: what was connected to and sent, and what each message gets back.
    struct World {
        answer: Result<Vec<u8>, End>,
        connected: Mutex<Vec<(String, String)>>,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
        logged: Mutex<Vec<String>>,
    }

    struct Far {
        handler: Handler,
        answer: Result<Vec<u8>, End>,
        sent: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Connection for Far {
        fn send(&self, frame: &[u8]) {
            self.sent.lock().unwrap().push(frame.to_vec());
            let _ = match &self.answer {
                Ok(bytes) => (self.handler)(Event::Data(bytes)),
                Err(end) => (self.handler)(Event::End(*end)),
            };
        }
        fn cancel(&self) {}
    }

    impl System for World {
        fn connect(&self, service: &str, requirement: &str, handler: Handler) -> Result<Arc<dyn Connection>, String> {
            self.connected.lock().unwrap().push((service.to_owned(), requirement.to_owned()));
            Ok(Arc::new(Far { handler, answer: self.answer.clone(), sent: Arc::clone(&self.sent) }))
        }

        fn log(&self, line: &str) {
            self.logged.lock().unwrap().push(line.to_owned());
        }
    }

    fn world(answer: Result<Vec<u8>, End>) -> Arc<World> {
        Arc::new(World { answer, connected: Mutex::default(), sent: Arc::default(), logged: Mutex::default() })
    }

    fn serving(world: &Arc<World>, directory: &Path, ssh: u32) -> Serving {
        let relay = Relay::new(TEAM, directory, Arc::clone(world) as Arc<dyn System>).expect("a team");
        relay.bind().expect("bind").serve(ssh).expect("serve")
    }

    /// Sends `request` on a new or open connection and reads one frame back; `None` where the connection was ended.
    fn ask(connection: &mut UnixStream, request: &[u8]) -> Option<Vec<u8>> {
        connection.set_read_timeout(Some(HANG_GUARD)).unwrap();
        connection.write_all(request).ok()?;
        read_frame(&mut Heard(connection))
    }

    /// The connection as the test reads it: an end is an end, and a connection that stays open and says nothing is a
    /// failure of its own, never taken for one.
    struct Heard<'a>(&'a mut UnixStream);

    impl Read for Heard<'_> {
        fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
            let read = self.0.read(into);
            if let Err(e) = &read {
                let silent = matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut);
                assert!(!silent, "neither an answer nor the connection's end in {HANG_GUARD:?}");
            }
            read
        }
    }

    /// A directory with a short path: a Unix socket's path is at most 103 bytes on a Mac, and `TMPDIR` can be long.
    /// It is made in `PRESERVE_TEST_SHORT_DIR` where that is set, as the Mac's hand script sets it, else in `/tmp`.
    fn short() -> tempfile::TempDir {
        let parent = std::env::var_os("PRESERVE_TEST_SHORT_DIR").unwrap_or_else(|| "/tmp".into());
        tempfile::Builder::new().prefix("preserve-relay-").tempdir_in(parent).expect("a short directory")
    }

    fn connect(serving: &Serving) -> UnixStream {
        UnixStream::connect(serving.path()).expect("connect")
    }

    #[test]
    fn relay_answers_only_its_ssh() {
        let dir = short();
        let answer = vec![0, 0, 0, 1, 5];
        let world = world(Ok(answer.clone()));
        // The `ssh` of the one socket is this process; the other socket's is not.
        let ours = serving(&world, dir.path(), std::process::id());
        let others = serving(&world, dir.path(), 1);
        let directory = ours.path().parent().unwrap().to_owned();
        assert_eq!(fs::metadata(&directory).unwrap().permissions().mode() & 0o7777, 0o700);

        assert_eq!(ask(&mut connect(&others), &LIST), None);
        assert!(world.connected.lock().unwrap().is_empty(), "a dropped peer reaches nobody");
        let dropped =
            format!("preserve: the agent socket of ssh 1 dropped a connection of process {}", std::process::id());
        assert_eq!(*world.logged.lock().unwrap(), [dropped]);

        assert_eq!(ask(&mut connect(&ours), &LIST), Some(answer));
        let requirement = format!(
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
             leaf[subject.OU] = \"{TEAM}\" and identifier \"de.c-it-work.procession.pledge\""
        );
        assert_eq!(
            *world.connected.lock().unwrap(),
            [("de.c-it-work.procession.pledge.bound".to_owned(), requirement)]
        );

        // Closed, as before its `ssh` is reaped: not even that process id is served any more.
        ours.close();
        let late = UnixStream::connect(ours.path()).ok().and_then(|mut late| ask(&mut late, &LIST));
        assert_eq!(late, None);
        assert_eq!(world.connected.lock().unwrap().len(), 1);
        drop(ours);
        assert!(!directory.exists(), "the socket and its directory are removed");
    }

    #[test]
    fn each_frame_is_one_message_to_pledge_and_none_over_the_limit_goes() {
        let dir = short();
        let world = world(Ok(vec![0, 0, 0, 1, 6]));
        let serving = serving(&world, dir.path(), std::process::id());
        let mut longest = u32::try_from(MAX_MESSAGE).unwrap().to_be_bytes().to_vec();
        longest.resize(4 + MAX_MESSAGE, 7);
        let mut first = connect(&serving);
        for request in [&LIST[..], &longest] {
            assert!(ask(&mut first, request).is_some());
        }
        assert_eq!(*world.sent.lock().unwrap(), [LIST.to_vec(), longest]);
        assert_eq!(world.connected.lock().unwrap().len(), 1, "one connection for one of ssh's");

        // pledge keeps the session binding per connection.
        let mut second = connect(&serving);
        assert!(ask(&mut second, &LIST).is_some());
        assert_eq!(world.connected.lock().unwrap().len(), 2);

        // The whole of it is sent, so that a relay without the limit would pass it on.
        let mut too_long = u32::try_from(MAX_MESSAGE + 1).unwrap().to_be_bytes().to_vec();
        too_long.resize(4 + MAX_MESSAGE + 1, 7);
        assert_eq!(ask(&mut second, &too_long), None);
        assert_eq!(world.sent.lock().unwrap().len(), 3);
    }

    #[test]
    fn where_pledge_gives_no_answer_ssh_loses_its_agent_and_the_words_say_why() {
        let dir = short();
        for (answer, words) in [
            (Err(End::Invalid), "is not there"),
            (Err(End::Requirement), "does not satisfy preserve's requirement"),
            (Err(End::Interrupted), "ended the connection without an answer"),
            (Ok(vec![0, 0, 0, 2, 5]), "no agent message"),
        ] {
            let serving = serving(&world(answer), dir.path(), std::process::id());
            assert_eq!(ask(&mut connect(&serving), &LIST), None, "{words}");
            // Given before the connection was closed, so it is there when `ssh` sees the end.
            assert!(serving.failure().is_some_and(|why| why.contains(words)), "{words}: {:?}", serving.failure());
        }
    }
}
