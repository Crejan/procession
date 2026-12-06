//! pledge's side of the Mac key holder's service (`config.json`, `key_holder_service`;
//! `adr/mac-holder-binds-each-request-to-pledge.md`, "pledge's side" and "The transport"): the requirement on the
//! holder, the start as a connection to each of its two services, a message as one frame of
//! `doc/holder-protocol.md`, the end, and the words where the start stops. The calls into libxpc and
//! Security.framework are `holder_xpc.rs`, which builds for macOS only. Here is what needs no Mac; the tests put a
//! model of libxpc in its place.

use std::io::{self, Write};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use crate::agent::message::read_message;
use crate::error::{Error, Result};
use crate::holder::HolderClient;
use crate::holders::Holders;

/// How long pledge waits for the reply to its version request: `launchd` starts the program at that message.
#[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "`serve` passes it on a Mac"))]
pub(crate) const START_WAIT: Duration = Duration::from_secs(10);

const NEEDS_A_TEAM: &str = "key_holder_service needs a pledge signed by a team";
const NOT_THERE: &str = "the key holder service is not there: it comes with the package, and is reached only from a \
session logged in at the Mac";
const NOT_ITS_REQUIREMENT: &str = "the key holder does not satisfy its requirement";
const CLOSED_BEFORE_THE_VERSION: &str = "the key holder closed the connection before the version reply";
const NOT_A_FRAME: &str = "the key holder sent a message that is not one frame";
const ANOTHER_ERROR: &str = "libxpc gave an error on the connection before the version reply";

/// Why a connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// `XPC_ERROR_CONNECTION_INVALID`: the name is not served, or the connection is cancelled.
    Invalid,
    /// `XPC_ERROR_CONNECTION_INTERRUPTED`: the program at the other end ended or let the connection go.
    Interrupted,
    /// `XPC_ERROR_PEER_CODE_SIGNING_REQUIREMENT`: what arrived is from a sender the requirement does not hold of.
    Requirement,
    /// A message that is not a dictionary of one member `frame` holding exactly one frame.
    NotAFrame,
    /// An error pledge has no name for.
    #[cfg_attr(not(target_os = "macos"), expect(dead_code, reason = "only libxpc gives it"))]
    Other,
    /// pledge cancelled it.
    Ours,
}

/// What the event handler of a connection is given.
pub(crate) enum Event<'a> {
    /// A message that is a dictionary whose one member `frame` is data: those bytes.
    Data(&'a [u8]),
    /// An error, or a message of another form.
    End(End),
}

/// A connection to a Mach service, as pledge uses one.
pub(crate) trait Connection: Send + Sync {
    /// Sends one message, a dictionary whose one member `frame` is the data `frame`.
    fn send(&self, frame: &[u8]);
    /// Ends the connection; nothing sent later is delivered.
    fn cancel(&self);
}

/// What pledge needs of a Mac for the service.
pub(crate) trait System {
    /// The team identifier of this program's own signature.
    fn own_team(&self) -> Option<String>;

    /// A connection to the Mach service `name` on which `requirement` is set before anything can be sent, and whose
    /// events go to `inbox`. `Err`: why there is none.
    fn connect(&self, name: &str, requirement: &str, inbox: Inbox) -> std::result::Result<Arc<dyn Connection>, String>;
}

/// The receiving side of one connection: what its event handler does.
pub(crate) struct Inbox {
    /// A frame's message, or `None` for the end: what the holder client reads.
    messages: Sender<Option<Vec<u8>>>,
    ended: Arc<OnceLock<End>>,
}

impl Inbox {
    /// Takes one event. `true`: the connection is to be cancelled; nothing more is taken from it or sent on it.
    #[must_use]
    pub(crate) fn take(&self, event: Event<'_>) -> bool {
        let end = match event {
            Event::Data(bytes) => match one_frame(bytes) {
                Some(message) if self.ended.get().is_none() => {
                    // A client that is gone reads nothing more.
                    return self.messages.send(Some(message)).is_err();
                }
                Some(_) => return true,
                None => End::NotAFrame,
            },
            Event::End(end) => end,
        };
        // The first end is the reason: a cancel is answered with "invalid" as well.
        let _ = self.ended.set(end);
        let _ = self.messages.send(None);
        true
    }
}

/// The message of `bytes` if they are exactly one frame of the protocol, its length included.
fn one_frame(mut bytes: &[u8]) -> Option<Vec<u8>> {
    let message = read_message(&mut bytes).ok().flatten()?;
    bytes.is_empty().then_some(message)
}

/// The sending side of one connection: what the holder client writes up to a flush is one message.
pub(crate) struct Outgoing {
    connection: Arc<dyn Connection>,
    ended: Arc<OnceLock<End>>,
    frame: Vec<u8>,
}

impl Write for Outgoing {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.frame.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        let frame = std::mem::take(&mut self.frame);
        // pledge does not reconnect: after an interruption libxpc would take a further message to a new holder that
        // `launchd` starts for it.
        if self.ended.get().is_some() {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the connection to the key holder has ended"));
        }
        self.connection.send(&frame);
        Ok(())
    }
}

/// What pledge demands of the holder: a Developer ID Application certificate of `team`, pledge's own, and the
/// holder's identifier. Neither string can end the quotes it stands in: `config.json` takes only an identifier
/// ([`crate::config::is_code_identifier`]), and `team` passed [`is_team`].
fn requirement(team: &str, identifier: &str) -> String {
    format!(
        "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
         leaf[subject.OU] = \"{team}\" and identifier \"{identifier}\""
    )
}

/// A team identifier: ten capital letters or digits, as the holder takes it (`mac/src/BuildSignature.swift`).
fn is_team(team: &str) -> bool {
    team.len() == 10 && team.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// A client of the holder behind the service `name`, with the version agreed within `within`.
fn connect(system: &dyn System, name: &str, requirement: &str, within: Duration) -> Result<HolderClient<Outgoing>> {
    let stops = |why: &str| Error::Holder(format!("key_holder_service in config.json: {name}: {why}"));
    let (messages, replies) = mpsc::channel();
    let ended = Arc::new(OnceLock::new());
    let inbox = Inbox { messages, ended: Arc::clone(&ended) };
    let connection = system.connect(name, requirement, inbox).map_err(|why| stops(&why))?;
    let outgoing = Outgoing { connection: Arc::clone(&connection), ended: Arc::clone(&ended), frame: Vec::new() };
    let hang_up = {
        let ended = Arc::clone(&ended);
        Box::new(move || {
            // Said before the cancel, so that its "invalid" is not read as a service that is not there.
            let _ = ended.set(End::Ours);
            connection.cancel();
        })
    };
    HolderClient::of_service(replies, outgoing, hang_up, within).map_err(|e| match ended.get() {
        Some(End::Invalid) => stops(NOT_THERE),
        Some(End::Requirement) => stops(NOT_ITS_REQUIREMENT),
        Some(End::Interrupted) => stops(CLOSED_BEFORE_THE_VERSION),
        Some(End::NotAFrame) => stops(NOT_A_FRAME),
        Some(End::Other) => stops(ANOTHER_ERROR),
        // The connection stood: what the version exchange says.
        Some(End::Ours) | None => match e {
            Error::Holder(why) => stops(&why),
            other => other,
        },
    })
}

/// The two holders of the service `identifier`, `<identifier>.asking` for the keys that ask and
/// `<identifier>.automatic` for those that do not (`adr/mac-process-split.md`), each with pledge's requirement on it
/// and the version agreed. No process is started.
///
/// # Errors
///
/// [`Error::Refused`] for a pledge that no team signed; [`Error::Holder`], naming the service, if it is not there,
/// does not satisfy the requirement, gives no version reply within `within`, or does not agree.
pub(crate) fn start(system: &dyn System, identifier: &str, within: Duration) -> Result<Holders> {
    let team = system.own_team().filter(|team| is_team(team)).ok_or_else(|| Error::Refused(NEEDS_A_TEAM.to_owned()))?;
    let requirement = requirement(&team, identifier);
    let asking = connect(system, &format!("{identifier}.asking"), &requirement, within)?;
    let quiet = connect(system, &format!("{identifier}.automatic"), &requirement, within)?;
    Ok(Holders::two(Box::new(asking), Box::new(quiet)))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;
    use crate::agent::message;
    use crate::dialog::Wait;
    use crate::holder::{Ask, Ending, Protection, Request, VERSION, list_body, version_body};

    const TEAM: &str = "ABCDE12345";
    const HOLDER: &str = "org.example.pledge.holder";
    const ASKING: &str = "org.example.pledge.holder.asking";
    const AUTOMATIC: &str = "org.example.pledge.holder.automatic";
    /// The version request of `doc/holder-protocol.md`, section 9.
    const VERSION_REQUEST: [u8; 9] = [0, 0, 0, 5, 5, 0, 0, 0, 1];
    const SOON: Duration = Duration::from_millis(200);

    /// What stands behind a Mach service's name in the session.
    #[derive(Clone, Copy)]
    enum Served {
        /// Nothing: not installed, or no session at the Mac.
        Nothing,
        /// A holder that asks, signed by `team` as `identifier`.
        Holder { team: &'static str, identifier: &'static str },
        /// A program that takes the message and lets the connection go.
        LetsGo,
        /// A program that takes the message and never answers.
        Silent,
    }

    const OURS: Served = Served::Holder { team: TEAM, identifier: HOLDER };

    /// libxpc as pledge sees it, as the record has it and the spike showed it for a missing service and for another
    /// identifier: connecting always gives a connection; a message to a name nobody serves brings "invalid"; XPC
    /// judges what a side receives, so a message reaches any holder and the reply of one the requirement does not
    /// hold of is dropped and brings "requirement"; after "interrupted" the connection still takes messages, to a
    /// program started anew; after a cancel it takes none and brings "invalid".
    #[derive(Default)]
    struct World {
        team: Option<&'static str>,
        served: Vec<(&'static str, Served)>,
        sent: Mutex<Vec<(String, Vec<u8>)>>,
        connections: Mutex<Vec<Arc<Link>>>,
    }

    struct Link {
        name: String,
        requirement: String,
        inbox: Inbox,
        cancelled: AtomicBool,
    }

    impl Link {
        fn deliver(&self, event: Event<'_>) {
            if self.inbox.take(event) {
                self.cancel_once();
            }
        }

        fn cancel_once(&self) {
            if !self.cancelled.swap(true, Ordering::SeqCst) {
                let _ = self.inbox.take(Event::End(End::Invalid));
            }
        }
    }

    struct Handle {
        world: Arc<World>,
        link: Arc<Link>,
    }

    impl Connection for Handle {
        fn send(&self, frame: &[u8]) {
            if self.link.cancelled.load(Ordering::SeqCst) {
                return;
            }
            self.world.sent.lock().expect("lock").push((self.link.name.clone(), frame.to_vec()));
            let served = self.world.served.iter().find(|(name, _)| *name == self.link.name);
            match served.map_or(Served::Nothing, |(_, served)| *served) {
                Served::Nothing => self.link.deliver(Event::End(End::Invalid)),
                Served::LetsGo => self.link.deliver(Event::End(End::Interrupted)),
                Served::Silent => {}
                Served::Holder { team, identifier } => {
                    let reply = match Request::parse(&frame[4..]) {
                        Some(Request::Version(_)) => message::frame(0, &version_body(VERSION, true)),
                        Some(Request::List) => message::frame(0, &list_body(&[])),
                        _ => message::frame(1, b"not in this model"),
                    };
                    // The record's text, "pledge's side", for the signature this holder has.
                    let holds = format!(
                        "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and \
                         certificate leaf[subject.OU] = \"{team}\" and identifier \"{identifier}\""
                    );
                    if self.link.requirement == holds {
                        self.link.deliver(Event::Data(&reply));
                    } else {
                        self.link.deliver(Event::End(End::Requirement));
                    }
                }
            }
        }

        fn cancel(&self) {
            self.link.cancel_once();
        }
    }

    impl System for Arc<World> {
        fn own_team(&self) -> Option<String> {
            self.team.map(str::to_owned)
        }

        fn connect(
            &self,
            name: &str,
            requirement: &str,
            inbox: Inbox,
        ) -> std::result::Result<Arc<dyn Connection>, String> {
            let link = Arc::new(Link {
                name: name.to_owned(),
                requirement: requirement.to_owned(),
                inbox,
                cancelled: AtomicBool::new(false),
            });
            self.connections.lock().expect("lock").push(Arc::clone(&link));
            Ok(Arc::new(Handle { world: Arc::clone(self), link }))
        }
    }

    fn world(team: Option<&'static str>, asking: Served, automatic: Served) -> Arc<World> {
        let served = vec![(ASKING, asking), (AUTOMATIC, automatic)];
        Arc::new(World { team, served, ..World::default() })
    }

    fn stops(world: &Arc<World>) -> String {
        start(world, HOLDER, SOON).err().expect("the start stops").to_string()
    }

    fn sent(world: &World) -> Vec<(String, Vec<u8>)> {
        world.sent.lock().expect("lock").clone()
    }

    fn all_cancelled(world: &World) -> bool {
        world.connections.lock().expect("lock").iter().all(|link| link.cancelled.load(Ordering::SeqCst))
    }

    #[test]
    fn the_holder_is_two_services_spoken_to_in_one_frame_a_message_and_let_go_when_pledge_drops_it() {
        let world = world(Some(TEAM), OURS, OURS);
        let holders = start(&world, HOLDER, SOON).expect("the start");
        assert!(holders.asks());
        assert!(holders.list().expect("list").is_empty());
        let list_request = vec![0, 0, 0, 1, 1];
        assert_eq!(
            sent(&world),
            [
                (ASKING.to_owned(), VERSION_REQUEST.to_vec()),
                (AUTOMATIC.to_owned(), VERSION_REQUEST.to_vec()),
                (ASKING.to_owned(), list_request.clone()),
                (AUTOMATIC.to_owned(), list_request),
            ]
        );
        drop(holders);
        assert!(all_cancelled(&world), "the holder is told that pledge has gone");
    }

    #[test]
    fn a_message_that_is_not_exactly_one_frame_ends_the_connection() {
        let two = [VERSION_REQUEST, VERSION_REQUEST].concat();
        let longer = [&VERSION_REQUEST[..], &[0]].concat();
        for (what, bytes) in [
            ("nothing", &[][..]),
            ("a length of 0", &[0, 0, 0, 0]),
            ("a length above the limit", &[0, 4, 0, 1, 0]),
            ("less than the length says", &VERSION_REQUEST[..8]),
            ("a byte after the frame", &longer),
            ("two frames", &two),
        ] {
            let (messages, replies) = mpsc::channel();
            let inbox = Inbox { messages, ended: Arc::default() };
            assert!(!inbox.take(Event::Data(&VERSION_REQUEST)), "{what}: one frame is taken");
            assert_eq!(replies.try_recv(), Ok(Some(VERSION_REQUEST[4..].to_vec())));
            assert!(inbox.take(Event::Data(bytes)), "{what}: the connection is cancelled");
            assert!(inbox.take(Event::Data(&VERSION_REQUEST)), "{what}: nothing more is taken");
            assert_eq!(replies.try_iter().collect::<Vec<_>>(), [None], "{what}");
            assert_eq!(inbox.ended.get(), Some(&End::NotAFrame), "{what}");
        }
    }

    #[test]
    fn a_holder_that_does_not_satisfy_pledges_requirement_stops_the_start_and_is_sent_nothing_but_the_version() {
        let elsewhere = Served::Holder { team: "ZZZZZ99999", identifier: HOLDER };
        let another = Served::Holder { team: TEAM, identifier: "org.example.other" };
        for (asking, automatic, name) in
            [(another, OURS, ASKING), (elsewhere, OURS, ASKING), (OURS, another, AUTOMATIC)]
        {
            let world = world(Some(TEAM), asking, automatic);
            let said = stops(&world);
            let words = format!("{name}: the key holder does not satisfy its requirement");
            assert!(said.ends_with(&words), "{said}");
            assert!(sent(&world).iter().all(|(_, frame)| frame[..] == VERSION_REQUEST));
            assert_eq!(sent(&world).last().map(|(to, _)| to.as_str()), Some(name));
            assert!(all_cancelled(&world));
        }
    }

    #[test]
    fn a_start_that_cannot_reach_the_service_names_it_and_says_why() {
        let missing = stops(&world(Some(TEAM), Served::Nothing, Served::Nothing));
        assert!(
            missing.ends_with(
                "key_holder_service in config.json: org.example.pledge.holder.asking: the key holder service is not \
                 there: it comes with the package, and is reached only from a session logged in at the Mac"
            ),
            "{missing}"
        );
        let let_go = stops(&world(Some(TEAM), Served::LetsGo, OURS));
        assert!(let_go.ends_with(".asking: the key holder closed the connection before the version reply"), "{let_go}");
        // pledge's own cancel after the wait brings "invalid" too, and must not read as a missing service.
        let silent = stops(&world(Some(TEAM), OURS, Served::Silent));
        assert!(silent.contains(".automatic: ") && silent.contains("no reply within"), "{silent}");
        assert!(!silent.contains("is not there"), "{silent}");
        for team in [None, Some("not a team")] {
            let world = world(team, OURS, OURS);
            assert_eq!(stops(&world), "key_holder_service needs a pledge signed by a team");
            assert!(world.connections.lock().expect("lock").is_empty());
        }
    }

    #[test]
    fn a_holder_that_ended_while_pledge_runs_is_sent_nothing_again() {
        let world = world(Some(TEAM), OURS, OURS);
        let holders = start(&world, HOLDER, SOON).expect("the start");
        let asking = Arc::clone(&world.connections.lock().expect("lock")[0]);
        // The program ends. The model's connection would take the next message to a new one, as libxpc's does.
        let _ = asking.inbox.take(Event::End(End::Interrupted));
        let before = sent(&world).len();
        let wait = Wait::up_to(Duration::from_secs(60));
        let mut holder = holders.of(Protection::Presence).lock().expect("holder");
        assert!(matches!(holder.check(&Ask { words: "words", wait: &wait }), Ending::Failed(_)));
        assert!(holder.list().is_err());
        assert_eq!(sent(&world).len(), before);
    }
}
