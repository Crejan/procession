//! libxpc and Security.framework, for the programs of procession that talk over a Mach service with a code signing
//! requirement on the peer: pledge's client of its key holder, preserve's client of its root helper, and the listeners
//! of that helper and of pledge's bound key service. One message is a dictionary of one member `frame`, data; what the bytes mean is the caller's.
//!
//! What needs no Mac is here for every system: [`Event`], [`End`], [`Connection`], [`Peer`] and [`Handler`], so that
//! a caller's logic is tested against a model of libxpc, and what a client's connection holds and lets go. The calls
//! into libxpc are in `mac`, which builds for macOS only; [`connect`], [`listen`], [`serve`] and [`own_team`] are
//! re-exported from it.
//!
//! The declarations are those of `xpc/xpc.h`, `xpc/connection.h`, `dispatch/queue.h`, `Security/SecCode.h` and
//! `CoreFoundation` as they are known, not read from an SDK: a Linux guest can type-check them for
//! `aarch64-apple-darwin` and cannot link or run them.

#[cfg(any(target_os = "macos", test))]
use std::ffi::{CStr, CString, c_int};
use std::sync::Arc;

/// Why a connection ended, or what was wrong with what it delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// `XPC_ERROR_CONNECTION_INVALID`: the name is not served, or the connection is cancelled.
    Invalid,
    /// `XPC_ERROR_CONNECTION_INTERRUPTED`: the program at the other end ended or let the connection go.
    Interrupted,
    /// `XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT`: what arrived is from a sender the requirement does not hold of.
    Requirement,
    /// A message that is not a dictionary of one member `frame` holding data.
    NotAFrame,
    /// An error this module has no name for.
    Other,
    /// The caller cancelled it. Libxpc never says this; callers record it before they cancel, so that the "invalid"
    /// that a cancel brings is not read as a service that is not there.
    Ours,
}

/// What the event handler of a connection is given.
#[derive(Debug)]
pub enum Event<'a> {
    /// A message that is a dictionary whose one member `frame` is data: those bytes.
    Data(&'a [u8]),
    /// An error, or a message of another form.
    End(End),
}

/// What handles the events of one connection, on libxpc's serial queue, one at a time. `true`: the connection is to be
/// cancelled and nothing more is wanted from it.
pub type Handler = Box<dyn Fn(Event<'_>) -> bool + Send + Sync>;

/// A connection to a Mach service, as a client uses one.
pub trait Connection: Send + Sync {
    /// Sends one message, a dictionary whose one member `frame` is the data `frame`.
    fn send(&self, frame: &[u8]);
    /// Ends the connection; nothing sent later is delivered.
    fn cancel(&self);
}

/// The other end of one connection a listener accepted.
pub trait Peer: Send + Sync {
    /// The effective user of the process at the other end, from the connection and not from a message
    /// (`xpc_connection_get_euid`).
    fn user(&self) -> u32;
    /// The process at the other end, from the connection (`xpc_connection_get_pid`). A process id says nothing by
    /// itself: the requirement judges each message, and what is read by this id can only narrow that.
    fn process(&self) -> i32;
    /// Sends one message that holds `frame`.
    fn send(&self, frame: &[u8]);
    /// Ends the connection.
    fn cancel(&self);
}

/// Makes the handler of each connection a listener accepts. It is called on libxpc's serial queue.
pub type Accept = Box<dyn Fn(Arc<dyn Peer>) -> Handler + Send + Sync>;

/// What the read of this program's own code signature gave ([`own_team`]). That a signature names no team and that it
/// could not be read are two answers: a caller never takes the second for the first (ADR
/// `a-release-build-never-takes-the-development-form` in `doc/adr/`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OwnTeam {
    /// The signature names this team identifier, as it stands; [`is_team`] says whether it is one.
    Team(String),
    /// The signature was read and names no team.
    NoTeam,
    /// The signature could not be read: why, in words for a log.
    NotRead(String),
}

/// What [`own_team`] needs of Security.framework.
#[cfg(any(target_os = "macos", test))]
trait SignatureCalls {
    /// `SecCodeCopySelf` and `SecCodeCopySigningInformation`: what this program's signature says of its team. `Err`:
    /// the call that gave no success, and its status.
    fn signing_information(&self) -> Result<TeamMember, (&'static str, i32)>;
}

/// The member `kSecCodeInfoTeamIdentifier` of the signing information.
#[cfg(any(target_os = "macos", test))]
enum TeamMember {
    /// The information holds none.
    Absent,
    /// It is there and does not read as a string.
    Unreadable,
    Text(String),
}

/// [`own_team`] on the calls of `calls`. Only a success whose information holds no team is [`OwnTeam::NoTeam`].
#[cfg(any(target_os = "macos", test))]
fn read_own_team(calls: &impl SignatureCalls) -> OwnTeam {
    match calls.signing_information() {
        Ok(TeamMember::Text(team)) => OwnTeam::Team(team),
        Ok(TeamMember::Absent) => OwnTeam::NoTeam,
        Ok(TeamMember::Unreadable) => OwnTeam::NotRead("its team identifier does not read as a string".to_owned()),
        Err((call, status)) => OwnTeam::NotRead(format!("{call} gave no result, status {status}")),
    }
}

/// A team identifier: ten capital letters or digits.
#[must_use]
pub fn is_team(team: &str) -> bool {
    team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// The code signing requirement of a program of `team` under `identifier`: Apple's anchor for a Developer ID
/// Application certificate (leaf extension 1.2.840.113635.100.6.1.13), that team, and that identifier. `None` for a
/// team that is none or an identifier outside letters, digits, dots and hyphens, so that neither can end the quotes
/// they stand in.
#[must_use]
pub fn developer_id_requirement(team: &str, identifier: &str) -> Option<String> {
    let identifier_ok =
        !identifier.is_empty() && identifier.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'));
    (is_team(team) && identifier_ok).then(|| {
        format!(
            "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
             leaf[subject.OU] = \"{team}\" and identifier \"{identifier}\""
        )
    })
}

/// What a client's connection needs of libxpc and libdispatch.
#[cfg(any(target_os = "macos", test))]
trait ClientCalls: Send + Sync + 'static {
    /// A connection or a queue.
    type Object: Copy + Send + Sync;
    /// A new serial queue.
    fn queue(&self) -> Option<Self::Object>;
    fn release_queue(&self, queue: Self::Object);
    /// A client's connection to the Mach service `name`, its events on `queue`.
    fn connection(&self, name: &CStr, queue: Self::Object) -> Option<Self::Object>;
    fn set_handler(&self, connection: Self::Object, handler: Handler);
    /// Zero where libxpc takes the requirement.
    fn require(&self, connection: Self::Object, requirement: &CStr) -> c_int;
    fn resume(&self, connection: Self::Object);
    fn send(&self, connection: Self::Object, frame: &[u8]);
    fn cancel(&self, connection: Self::Object);
    fn release(&self, connection: Self::Object);
}

/// A client's connection and the queue made for it, which are let go together.
#[cfg(any(target_os = "macos", test))]
struct Client<C: ClientCalls> {
    calls: C,
    connection: C::Object,
    queue: C::Object,
}

#[cfg(any(target_os = "macos", test))]
impl<C: ClientCalls> Connection for Client<C> {
    fn send(&self, frame: &[u8]) {
        self.calls.send(self.connection, frame);
    }

    fn cancel(&self) {
        self.calls.cancel(self.connection);
    }
}

#[cfg(any(target_os = "macos", test))]
impl<C: ClientCalls> Drop for Client<C> {
    fn drop(&mut self) {
        self.calls.cancel(self.connection);
        self.calls.release(self.connection);
        // The connection keeps a reference of its own to its queue for as long as it has events to deliver.
        self.calls.release_queue(self.queue);
    }
}

/// [`connect`] on the calls of `calls`: the requirement stands before the connection is given to anyone.
#[cfg(any(target_os = "macos", test))]
fn open<C: ClientCalls>(
    calls: C,
    name: &str,
    requirement: &str,
    handler: Handler,
) -> Result<Arc<dyn Connection>, String> {
    let name = CString::new(name).map_err(|_| "the name holds a zero byte".to_owned())?;
    let requirement = CString::new(requirement).map_err(|_| "the requirement holds a zero byte".to_owned())?;
    let queue = calls.queue().ok_or_else(|| "libdispatch makes no queue".to_owned())?;
    let Some(connection) = calls.connection(&name, queue) else {
        calls.release_queue(queue);
        return Err("libxpc makes no connection".to_owned());
    };
    // The requirement first, as the listener has it: where libxpc refuses it the caller's handler is never installed
    // (the connection is given up, so nothing may reach the caller), and one that does nothing stands in.
    let set = calls.require(connection, &requirement);
    calls.set_handler(connection, if set == 0 { handler } else { Box::new(|_| false) });
    // A connection with a handler is resumed once; also one that is given up must be, to be released.
    calls.resume(connection);
    let client = Client { calls, connection, queue };
    if set != 0 {
        return Err(format!("libxpc does not take the requirement on the service: {set}"));
    }
    Ok(Arc::new(client))
}

#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
pub use mac::{connect, listen, own_team, serve};

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    /// libxpc and libdispatch as far as references go: what was made and not let go yet, and the order of the calls.
    /// Security.framework, giving one result.
    struct Signature(fn() -> Result<TeamMember, (&'static str, i32)>);

    impl SignatureCalls for Signature {
        fn signing_information(&self) -> Result<TeamMember, (&'static str, i32)> {
            (self.0)()
        }
    }

    #[test]
    fn unread_signature_is_not_no_team() {
        let read = |gives| read_own_team(&Signature(gives));
        for gives in [
            (|| Err(("SecCodeCopySelf", -67062))) as fn() -> _,
            || Err(("SecCodeCopySigningInformation", 100_024)),
            // A call that says success and gives no object.
            || Err(("SecCodeCopySigningInformation", 0)),
            || Ok(TeamMember::Unreadable),
        ] {
            let got = read(gives);
            assert!(matches!(got, OwnTeam::NotRead(_)), "{got:?}");
        }
        assert_eq!(read(|| Ok(TeamMember::Absent)), OwnTeam::NoTeam);
        assert_eq!(read(|| Ok(TeamMember::Text("ABCDE12345".to_owned()))), OwnTeam::Team("ABCDE12345".to_owned()));
    }

    #[derive(Clone, Default)]
    struct Library {
        calls: Arc<Mutex<Vec<String>>>,
        /// Gives no connection.
        none: bool,
        /// What the requirement is answered with.
        status: c_int,
        /// The handler it was given: at `resume` it is handed one event, as libxpc delivers the end of a cancelled
        /// connection.
        handler: Arc<Mutex<Option<Handler>>>,
    }

    impl Library {
        fn note(&self, call: &str) {
            self.calls.lock().expect("lock").push(call.to_owned());
        }
    }

    impl ClientCalls for Library {
        type Object = u8;
        fn queue(&self) -> Option<u8> {
            self.note("queue");
            Some(1)
        }
        fn release_queue(&self, queue: u8) {
            assert_eq!(queue, 1);
            self.note("release queue");
        }
        fn connection(&self, _: &CStr, queue: u8) -> Option<u8> {
            assert_eq!(queue, 1);
            (!self.none).then(|| {
                self.note("connection");
                2
            })
        }
        fn set_handler(&self, _: u8, handler: Handler) {
            self.note("handler");
            *self.handler.lock().expect("lock") = Some(handler);
        }
        fn require(&self, _: u8, _: &CStr) -> c_int {
            self.note("require");
            self.status
        }
        fn resume(&self, _: u8) {
            self.note("resume");
            if let Some(handler) = &*self.handler.lock().expect("lock") {
                handler(Event::End(End::Invalid));
            }
        }
        fn send(&self, _: u8, _: &[u8]) {
            self.note("send");
        }
        fn cancel(&self, _: u8) {
            self.note("cancel");
        }
        fn release(&self, connection: u8) {
            assert_eq!(connection, 2);
            self.note("release");
        }
    }

    fn connect_on(library: &Library) -> Result<Arc<dyn Connection>, String> {
        open(library.clone(), "org.example.service", "identifier \"a\"", Box::new(|_| false))
    }

    #[test]
    fn a_connections_queue_is_released_with_it() {
        let library = Library::default();
        let connection = connect_on(&library).expect("a connection");
        connection.send(b"x");
        assert_eq!(
            *library.calls.lock().expect("lock"),
            ["queue", "connection", "require", "handler", "resume", "send"]
        );
        drop(connection);
        assert_eq!(library.calls.lock().expect("lock")[6..], ["cancel", "release", "release queue"]);

        // Where there is no connection to hand out, nothing is kept either.
        let none = Library { none: true, ..Library::default() };
        assert!(connect_on(&none).is_err());
        assert_eq!(*none.calls.lock().expect("lock"), ["queue", "release queue"]);
        let refused = Library { status: 22, ..Library::default() };
        assert!(connect_on(&refused).is_err());
        assert_eq!(refused.calls.lock().expect("lock")[4..], ["resume", "cancel", "release", "release queue"]);
    }

    #[test]
    fn a_refused_requirement_never_reaches_the_callers_handler() {
        let reached = Arc::new(Mutex::new(0_u32));
        let counted = Arc::clone(&reached);
        let handler: Handler = Box::new(move |_| {
            *counted.lock().expect("lock") += 1;
            false
        });
        let refused = Library { status: 22, ..Library::default() };
        assert!(open(refused, "org.example.service", "identifier \"a\"", handler).is_err());
        assert_eq!(*reached.lock().expect("lock"), 0, "the caller's handler was given an event");

        // Where the requirement is taken, the handler is the caller's: the model does deliver.
        let counted = Arc::clone(&reached);
        let handler: Handler = Box::new(move |_| {
            *counted.lock().expect("lock") += 1;
            false
        });
        let _kept = open(Library::default(), "org.example.service", "identifier \"a\"", handler).expect("a connection");
        assert_eq!(*reached.lock().expect("lock"), 1);
    }

    #[test]
    fn the_requirement_names_the_team_and_the_identifier_and_neither_can_end_its_quotes() {
        assert_eq!(
            developer_id_requirement("ABCDE12345", "org.example.app").as_deref(),
            Some(
                "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
                 leaf[subject.OU] = \"ABCDE12345\" and identifier \"org.example.app\""
            )
        );
        for (team, identifier) in [
            ("abcde12345", "a.b"),
            ("ABCDE1234", "a.b"),
            ("ABCDE12345\"", "a.b"),
            ("ABCDE12345", ""),
            ("ABCDE12345", "a\" or true"),
            ("ABCDE12345", "a b"),
        ] {
            assert_eq!(developer_id_requirement(team, identifier), None, "{team} {identifier}");
        }
    }
}
