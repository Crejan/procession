//! The service's end of `service.sock`: submit one request, wait for its
//! answer. One request per connection, as the connections document asks of a
//! service. The messages are `crate::exchange`'s; this is only the transport.
//!
//! Stage 1: `ClearancePolicy::Refused` in both directions. A stage-2 service
//! has the other policy, set at its start and never read from what arrives.

use std::os::unix::fs::{FileTypeExt, MetadataExt};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use crate::Timestamp;
use crate::exchange::{
    Answer, Cancel, ClearancePolicy, ExchangeError, LineBuffer, Message, Outcome, Submit, write_message,
};

/// Stage 1: pledge never sends a clearance.
pub const POLICY: ClearancePolicy = ClearancePolicy::Refused;
/// A line that is not complete within this after its first byte ends the connection.
const LINE_TIMEOUT: Duration = Duration::from_secs(10);
const WRITE_TIMEOUT: Duration = Duration::from_secs(5);
/// How often the wait looks at the cancel flag and the clock.
const TICK: Duration = Duration::from_millis(100);

/// How a wait ended.
#[derive(Debug)]
pub enum Waited {
    /// An answer to this request that is one (an unknown `result` is not).
    Answer(Outcome),
    /// The call's deadline passed by our own clock with no answer.
    Deadline,
    /// The agent went away: `cancel` was sent and the connection closed.
    Cancelled,
    /// Over, and said in the service's own words (the outcome the agent is told, the exact code): what the transport
    /// knows better than the core how to name (the broker's `busy`, a connection that could not be opened).
    Ended(crate::service::outcome::Outcome, String),
    /// Pledge could not be reached, or the connection broke or broke the rules.
    Broken(String),
}

/// Pledge's socket and who must own it.
#[derive(Debug, Clone)]
pub struct PledgeLink {
    pub socket: PathBuf,
    /// The uid of the person: the directory, the socket and the peer must be theirs.
    pub uid: u32,
}

impl PledgeLink {
    /// The door seen from this side (`crates/p-ledge/SPEC.md`, section 7): neither
    /// the directory nor the socket is a symlink, both belong to the person,
    /// and the socket is a socket.
    fn check_door(&self) -> Result<(), String> {
        let dir = self.socket.parent().ok_or("socket without a directory")?;
        for (path, want_socket) in [(dir, false), (self.socket.as_path(), true)] {
            let meta = path.symlink_metadata().map_err(|e| format!("{}: {e}", path.display()))?;
            if meta.file_type().is_symlink() {
                return Err(format!("{} is a symlink", path.display()));
            }
            if meta.uid() != self.uid {
                return Err(format!("{} is not the person's (uid {})", path.display(), meta.uid()));
            }
            if want_socket != meta.file_type().is_socket() || (!want_socket && !meta.is_dir()) {
                return Err(format!("{} is not what it should be", path.display()));
            }
        }
        Ok(())
    }

    /// Connects and checks the peer's uid; the door check comes first.
    ///
    /// # Errors
    /// Why pledge cannot be used, in words.
    pub fn connect(&self) -> Result<UnixStream, String> {
        self.check_door()?;
        let stream = UnixStream::connect(&self.socket).map_err(|e| format!("cannot connect: {e}"))?;
        let peer = peer_uid(&stream).ok_or("cannot tell who is on the socket")?;
        if peer != self.uid {
            return Err(format!("the peer is uid {peer}, not the person's"));
        }
        stream.set_write_timeout(Some(WRITE_TIMEOUT)).map_err(|e| e.to_string())?;
        stream.set_read_timeout(Some(LINE_TIMEOUT)).map_err(|e| e.to_string())?;
        Ok(stream)
    }

    /// Submits `submit` and waits until it is answered, the call's `deadline`
    /// passes, or `cancel` is set. A connection that ends or breaks the rules
    /// is [`Waited::Broken`]; the request is **not** submitted again.
    pub fn submit_and_wait(
        &self,
        submit: &Submit,
        deadline: Timestamp,
        cancel: &AtomicBool,
        note: &dyn Fn(&str),
        now: &dyn Fn() -> i64,
    ) -> Waited {
        let mut stream = match self.connect() {
            Ok(stream) => stream,
            Err(why) => return Waited::Broken(why),
        };
        let hash = submit.hash();
        if let Err(e) = write_message(&mut stream, &Message::Submit(submit.clone()), POLICY) {
            return Waited::Broken(format!("cannot submit: {e}"));
        }
        let mut incoming = Incoming { stream: &stream, lines: LineBuffer::new() };
        loop {
            // At the deadline the call is over: nothing is waited for after it. Whether pledge then
            // records `expired` or `cancelled` for a submitter that goes away is pledge's to settle
            // (`crates/p-ledge/SPEC.md` section 6: at or after the deadline, or within 2 seconds before
            // it, `expired`).
            if now() >= deadline.unix() {
                return Waited::Deadline;
            }
            if cancel.load(Ordering::SeqCst) {
                let _ = write_message(&mut &stream, &Message::Cancel(Cancel { request: hash }), POLICY);
                return Waited::Cancelled;
            }
            match incoming.tick(TICK).map(|tick| match tick {
                Tick::Message(message) => Some(Some(*message)),
                Tick::Quiet => None,
                Tick::Closed => Some(None),
            }) {
                Ok(None) => continue,
                Ok(Some(Some(Message::Answer(Answer { request, outcome })))) if request == hash => match outcome {
                    Outcome::Unknown => note("an answer with a result this program does not know is no answer"),
                    outcome => return Waited::Answer(outcome),
                },
                Ok(Some(Some(Message::Answer(_) | Message::Cancel(_)))) => {
                    note("a message for a request not held: ignored")
                }
                // What a service does not expect from pledge ends the exchange, as any other breach of it.
                Ok(Some(Some(Message::Submit(_)))) => return Waited::Broken("pledge sent a submit".into()),
                Ok(Some(Some(Message::Hello))) => return Waited::Broken("pledge sent a hello".into()),
                Ok(Some(Some(Message::Error(e)))) => {
                    return Waited::Broken(format!("pledge sent error {}", e.error.wire()));
                }
                Ok(Some(None)) => return Waited::Broken("pledge closed the connection".into()),
                Err(e) => return Waited::Broken(format!("bad line from pledge: {e}")),
            }
        }
    }
}

/// Pledge's lines, read with a read timeout of one tick so that the deadline and the cancel are looked at between ticks.
struct Incoming<'a> {
    stream: &'a UnixStream,
    lines: LineBuffer,
}

/// What a tick of waiting came to.
enum Tick {
    /// A message from pledge.
    Message(Box<Message>),
    /// Nothing complete yet: look at the deadline and the cancel, and wait again.
    Quiet,
    /// Pledge closed the connection between lines.
    Closed,
}

impl Incoming<'_> {
    /// The next message, waiting at most about `wait` for bytes; a line that is not complete when the time is up stays in
    /// the buffer for the next tick.
    fn tick(&mut self, wait: Duration) -> Result<Tick, ExchangeError> {
        use std::io::Read as _;
        loop {
            if let Some(line) = self.lines.next_line()? {
                return Message::parse(&line, POLICY).map(|message| Tick::Message(Box::new(message)));
            }
            // If the timeout cannot be set because the peer has already gone (macOS says `EINVAL`), the read below shows it.
            let _ = self.stream.set_read_timeout(Some(wait.max(Duration::from_millis(1))));
            let mut chunk = [0_u8; 8192];
            let n = match (&mut &*self.stream).read(&mut chunk) {
                Ok(n) => n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Ok(Tick::Quiet);
                }
                Err(e) => return Err(ExchangeError::Io(e.kind().to_string())),
            };
            if n == 0 {
                self.lines.finish()?;
                return Ok(Tick::Closed);
            }
            self.lines.push(&chunk[..n]);
        }
    }
}

/// The user of the process on the other end, as the kernel says (`p_ermit::peer`): `None` if it cannot be read, which
/// refuses the connection.
fn peer_uid(stream: &UnixStream) -> Option<u32> {
    p_ermit::peer::Peer::read_credentials(stream).ok().map(|peer| peer.uid())
}

/// Whether anything listens on `socket`: a connect and an immediate close.
#[must_use]
pub fn reachable(link: &PledgeLink) -> bool {
    link.connect().is_ok()
}
