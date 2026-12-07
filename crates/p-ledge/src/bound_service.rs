//! pledge's XPC service for the bound keys of its team's programs, on a Mac (ADR `preserves-bound-key-only-over-xpc`
//! in `doc/adr/`, points 1 and 2).
//!
//! One Mach service, [`SERVICE`], which the property list of pledge's launch agent names. A release's pledge serves
//! it; its listener sets on each connection the requirement on preserve, which XPC judges on every message by the
//! sender's audit token. One message is one SSH agent request, its length included, and the answer is one message the
//! same way. A connection is one agent connection of the program `signed:<team>:de.c-it-work.procession.preserve`,
//! with the rules of `agent_conn.rs`, offered that program's bound keys and no other key. The calls into libxpc are
//! `p_ermit::xpc`, which `holder_xpc.rs` adapts for macOS only; here is what needs no Mac, and the tests put a model
//! of libxpc in its place.
//!
//! What a service for preserve alone checks of a connection is here too ([`serve_preserve`]): the target service
//! (`target_service.rs`) is the other one, with a protocol of its own.
//!
//! The requirement language has no term for the hardened runtime
//! (`adr/mac-holder-binds-each-request-to-pledge.md`, "What identifies pledge"). So before a request is served, the
//! signature of the connection's process is also read and judged as the rule per command and peer judges a program of
//! preserve's (`control_rules.rs`). That reading is of a process by its id, not of the message's sender, and can only
//! refuse more than the requirement does: it refuses a sender without the hardened runtime only while that sender is
//! still the process under the id, and an `exec` after sending passes it. preserve's hardened runtime is a property of
//! how preserve is signed (`ci/package/sign-mac.sh` stops on a signature without it). The known limit is pledge's own
//! towards its key holder: a copy the team's identity signs under preserve's identifier without the hardened runtime
//! lets code in, and with it the bound key.

use std::io::{self, Read, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use p_act::peer::{LOG_INTERVAL, Throttle, own_uid};
use p_ermit::xpc::{Accept, End, Event, Handler, Peer};

use crate::agent_conn::{Door, serve_at};
use crate::code_identity::{Direct, LETTING_CODE_IN, Reach};
use crate::control_rules::{Class, PRESERVE, Rules};
use crate::holder_service::one_frame;
use crate::shared::Shared;

/// The Mach service's name.
pub(crate) const SERVICE: &str = "de.c-it-work.procession.pledge.bound";

/// What pledge needs of a Mac for the service.
pub(crate) trait System: Send + Sync {
    /// Serves the Mach service `name` from now on, with `requirement` on every connection before anything of it is
    /// delivered. `ended` is called if the system ends the listener. `Err`: why there is none.
    fn listen(
        &self,
        name: &str,
        requirement: &str,
        accept: Accept,
        ended: Box<dyn Fn() + Send + Sync>,
    ) -> Result<(), String>;

    /// The process by its own code signature, as the rule per command and peer reads it.
    fn signature(&self, process: i32) -> Option<Direct>;
}

/// What the listener requires of a sender: preserve, signed with a Developer ID of `team`, with nothing that lets code
/// in. `None` for a team that is none.
fn requirement(team: &str) -> Option<String> {
    let mut text = p_ermit::xpc::developer_id_requirement(team, PRESERVE)?;
    for entitlement in LETTING_CODE_IN {
        text.push_str(&format!(" and !(entitlement[\"{entitlement}\"] exists)"));
    }
    Some(text)
}

/// One service of pledge's that answers preserve and nobody else.
pub(crate) struct Kind {
    /// The Mach service's name.
    pub(crate) name: &'static str,
    /// What the service is, for the lines on the standard error.
    pub(crate) what: &'static str,
    /// Whether a message is one request of the service, and what is said of one that is not.
    pub(crate) one_request: fn(&[u8]) -> bool,
    pub(crate) not_one: &'static str,
    /// What preserve is without, where the system ends the listener.
    pub(crate) without: &'static str,
}

/// What every connection of such a service is judged with.
pub(crate) struct Gate {
    system: Arc<dyn System>,
    rules: Rules,
    kind: Kind,
    /// Lines about dropped connections, on the standard error and never in the record.
    dropped: Mutex<Throttle>,
}

/// What serves one connection, on a thread of its own: the requests come from the receiver, which ends with the
/// connection.
type Work = Arc<dyn Fn(&Gate, Arc<dyn Peer>, Receiver<Vec<u8>>) + Send + Sync>;

impl Gate {
    pub(crate) fn dropped(&self, why: &str) {
        let mut throttle = self.dropped.lock().unwrap_or_else(PoisonError::into_inner);
        let what = self.kind.what;
        throttle.report(&format!("{what}: a connection was dropped: {why}"), &mut |line| eprintln!("{line}"));
    }

    /// Whether the process at the other end is preserve's engine by the rule per command and peer.
    pub(crate) fn judge(&self, process: i32) -> Result<(), &'static str> {
        let access = self.rules.admit(self.system.signature(process).as_ref())?;
        if access.class() == Class::PreserveEngine { Ok(()) } else { Err("it is not preserve") }
    }
}

/// Serves [`SERVICE`] for the release's pledge whose rule is `rules`, and returns.
///
/// # Errors
///
/// Why it is not served: a pledge that is not a release's, or no listener.
pub(crate) fn start(system: Arc<dyn System>, shared: &Arc<Shared>, rules: &Rules) -> Result<(), String> {
    let team = rules.team().ok_or("this is no release's pledge")?;
    // The name every connection's program has.
    let program = format!("signed:{team}:{PRESERVE}");
    let shared = Arc::clone(shared);
    let kind = Kind {
        name: SERVICE,
        what: "bound key service",
        one_request: |bytes| one_frame(bytes).is_some(),
        not_one: "a message is not one SSH agent request",
        without: "preserve's bound key is not offered on the SSH agent socket either",
    };
    let work: Work = Arc::new(move |gate, peer, requests| {
        let stream = Messages { gate, peer, requests, request: Vec::new(), read: 0, reply: Vec::new() };
        // Nobody is asked on this door: only a bound key of the program signs here.
        serve_at(&shared, stream, Door::BoundService, Some(&program), Reach::Generally);
    });
    serve_preserve(system, rules, kind, work)
}

/// Serves `kind` for the release's pledge whose rule is `rules`, and returns: the listener requires preserve of a
/// sender, a connection of another user or with a message that is no request of the service ends, and `work` serves
/// the rest. `work` judges the process ([`Gate::judge`]) before it answers.
///
/// # Errors
///
/// Why it is not served: a pledge that is not a release's, or no listener.
pub(crate) fn serve_preserve(system: Arc<dyn System>, rules: &Rules, kind: Kind, work: Work) -> Result<(), String> {
    let team = rules.team().ok_or("this is no release's pledge")?;
    let requirement = requirement(team).ok_or("the team of this pledge's signature is not a team identifier")?;
    let (name, without) = (kind.name, kind.without);
    let gate = Arc::new(Gate {
        system: Arc::clone(&system),
        rules: rules.clone(),
        kind,
        dropped: Mutex::new(Throttle::new("pledge", LOG_INTERVAL)),
    });
    let accept: Accept = Box::new(move |peer| connection(&gate, &work, peer));
    let ended = Box::new(move || {
        eprintln!(
            "pledge: the XPC service {name} is not served by this pledge: launchd gives it only to the launch agent \
             that the package installs. {without}"
        );
    });
    system.listen(name, &requirement, accept, ended)
}

/// Where one connection stands.
enum State {
    /// No message yet: nothing is started for a connection that has sent nothing XPC delivers.
    New,
    /// It is served on a thread of its own, which takes the requests from here.
    Open(Sender<Vec<u8>>),
    /// Nothing more is taken from it.
    Over,
}

/// The handler of one accepted connection. It runs on libxpc's serial queue and waits for nothing.
fn connection(gate: &Arc<Gate>, work: &Work, peer: Arc<dyn Peer>) -> Handler {
    let (gate, work) = (Arc::clone(gate), Arc::clone(work));
    let state = Mutex::new(State::New);
    Box::new(move |event| {
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        let refused = match event {
            // A connection of another user is refused, as the key holder refuses one.
            Event::Data(_) if peer.user() != own_uid() => Some("it is another user's"),
            Event::Data(bytes) if !(gate.kind.one_request)(bytes) => Some(gate.kind.not_one),
            Event::Data(bytes) => {
                if let State::New = *state {
                    *state = State::Open(open(&gate, &work, Arc::clone(&peer)));
                }
                if let State::Open(requests) = &*state
                    && requests.send(bytes.to_vec()).is_ok()
                {
                    return false;
                }
                None
            }
            Event::End(End::Requirement) => Some("it does not satisfy the requirement on preserve"),
            Event::End(_) => None,
        };
        if let Some(why) = refused {
            gate.dropped(why);
        }
        // Dropping the sender ends the connection's thread.
        *state = State::Over;
        true
    })
}

/// Starts the thread of `peer`'s connection and returns where its requests go.
fn open(gate: &Arc<Gate>, work: &Work, peer: Arc<dyn Peer>) -> Sender<Vec<u8>> {
    let (sender, requests) = mpsc::channel();
    let (gate, work) = (Arc::clone(gate), Arc::clone(work));
    thread::spawn(move || work(&gate, peer, requests));
    sender
}

/// One connection's messages as the stream `agent_conn.rs` serves: what arrives is read, and what is written up to a
/// flush is one message back.
struct Messages<'a> {
    gate: &'a Gate,
    peer: Arc<dyn Peer>,
    requests: Receiver<Vec<u8>>,
    /// The request being read, and how much of it was.
    request: Vec<u8>,
    read: usize,
    reply: Vec<u8>,
}

impl Read for Messages<'_> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        if self.read == self.request.len() {
            // The connection ended: so does the agent connection.
            let Ok(next) = self.requests.recv() else { return Ok(0) };
            if let Err(why) = self.gate.judge(self.peer.process()) {
                self.gate.dropped(why);
                self.peer.cancel();
                return Ok(0);
            }
            (self.request, self.read) = (next, 0);
        }
        let n = into.len().min(self.request.len() - self.read);
        into[..n].copy_from_slice(&self.request[self.read..self.read + n]);
        self.read += n;
        Ok(n)
    }
}

impl Write for Messages<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.reply.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.peer.send(&std::mem::take(&mut self.reply));
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::*;
    use crate::agent::message::{self, frame};
    use crate::agent::testing::{SESSION_ID, TestKey, UserauthData, bind_body, ed25519_key};
    use crate::agent::wire::{Reader, strings};
    use crate::code_identity::{Direct, Why};
    use crate::control_rules::PLEDGE;
    use crate::policy::login_use;
    use crate::shared::KeyMeta;
    use crate::testing::Rig;

    pub(crate) const TEAM: &str = "ABCDE12345";

    /// A program that connects to the service.
    #[derive(Clone, Copy)]
    pub(crate) struct Program {
        pub(crate) team: &'static str,
        pub(crate) identifier: &'static str,
        /// It carries `get-task-allow`.
        pub(crate) lets_code_in: bool,
        pub(crate) hardened: bool,
        pub(crate) user_is_pledges: bool,
    }

    pub(crate) const PRESERVES: Program =
        Program { team: TEAM, identifier: PRESERVE, lets_code_in: false, hardened: true, user_is_pledges: true };

    /// libxpc as the listener sees it: a connection is accepted whoever makes it; XPC judges each message by the
    /// requirement on the connection and delivers only what a sender satisfying it sent, with the "requirement" error
    /// otherwise; a handler that says so cancels the connection, which then brings "invalid". The requirement language
    /// has no term for the hardened runtime.
    #[derive(Default)]
    pub(crate) struct World {
        pub(crate) listeners: Mutex<Vec<(String, String, Arc<Accept>)>>,
        processes: Mutex<Vec<Program>>,
    }

    impl System for World {
        fn listen(
            &self,
            name: &str,
            requirement: &str,
            accept: Accept,
            _ended: Box<dyn Fn() + Send + Sync>,
        ) -> Result<(), String> {
            self.listeners.lock().expect("lock").push((name.to_owned(), requirement.to_owned(), Arc::new(accept)));
            Ok(())
        }

        fn signature(&self, process: i32) -> Option<Direct> {
            let program = *self.processes.lock().expect("lock").get(usize::try_from(process).ok()?)?;
            let worth = if !program.hardened {
                Err(Why::NoHardenedRuntime)
            } else if program.lets_code_in {
                Err(Why::OpenToCode)
            } else {
                Ok(())
            };
            Some(Direct { name: format!("signed:{}:{}", program.team, program.identifier), worth })
        }
    }

    /// What reaches the program.
    #[derive(Debug, PartialEq, Eq)]
    pub(crate) enum Came {
        Message(Vec<u8>),
        Cancelled,
    }

    struct Far {
        user: u32,
        process: i32,
        came: Mutex<Sender<Came>>,
        cancelled: AtomicBool,
    }

    impl Peer for Far {
        fn user(&self) -> u32 {
            self.user
        }
        fn process(&self) -> i32 {
            self.process
        }
        fn send(&self, frame: &[u8]) {
            if !self.cancelled.load(Ordering::SeqCst) {
                let _ = self.came.lock().expect("lock").send(Came::Message(frame.to_vec()));
            }
        }
        fn cancel(&self) {
            if !self.cancelled.swap(true, Ordering::SeqCst) {
                let _ = self.came.lock().expect("lock").send(Came::Cancelled);
            }
        }
    }

    pub(crate) struct Client {
        handler: Handler,
        far: Arc<Far>,
        came: Receiver<Came>,
        /// XPC delivers what this program sends.
        satisfies: bool,
    }

    impl Client {
        fn connect(world: &World, program: Program) -> Self {
            Self::connect_to(world, "de.c-it-work.procession.pledge.bound", program)
        }

        /// A connection to the one listener of `service`.
        pub(crate) fn connect_to(world: &World, service: &str, program: Program) -> Self {
            let (requirement, accept) = {
                let listeners = world.listeners.lock().expect("lock");
                let mut named = listeners.iter().filter(|(name, ..)| name == service);
                let (_, requirement, accept) = named.next().expect("a listener");
                assert!(named.next().is_none(), "one listener of {service}");
                (requirement.clone(), Arc::clone(accept))
            };
            // The requirement that holds of this program's signature, written out.
            let holds = format!(
                "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists and certificate \
                 leaf[subject.OU] = \"{}\" and identifier \"{}\" and \
                 !(entitlement[\"com.apple.security.get-task-allow\"] exists) and \
                 !(entitlement[\"com.apple.security.cs.disable-library-validation\"] exists) and \
                 !(entitlement[\"com.apple.security.cs.allow-dyld-environment-variables\"] exists)",
                program.team, program.identifier
            );
            let process = {
                let mut processes = world.processes.lock().expect("lock");
                processes.push(program);
                i32::try_from(processes.len() - 1).expect("few")
            };
            let (sender, came) = mpsc::channel();
            let user = if program.user_is_pledges { own_uid() } else { own_uid().wrapping_add(1) };
            let far = Arc::new(Far { user, process, came: Mutex::new(sender), cancelled: AtomicBool::new(false) });
            let handler = accept(Arc::clone(&far) as Arc<dyn Peer>);
            Self { handler, far, came, satisfies: requirement == holds && !program.lets_code_in }
        }

        fn deliver(&self, event: Event<'_>) {
            if (self.handler)(event) {
                self.far.cancel();
                let _ = (self.handler)(Event::End(End::Invalid));
            }
        }

        /// Sends `bytes` as one message and returns what comes back first.
        pub(crate) fn send(&self, bytes: &[u8]) -> Came {
            if !self.far.cancelled.load(Ordering::SeqCst) {
                self.deliver(if self.satisfies { Event::Data(bytes) } else { Event::End(End::Requirement) });
            }
            self.came.recv_timeout(Duration::from_secs(20)).expect("an answer or the end")
        }

        /// One agent request and its reply: the type byte and the body.
        fn exchange(&self, request: &[u8]) -> (u8, Vec<u8>) {
            let Came::Message(reply) = self.send(&frame(request[0], &request[1..])) else { panic!("cancelled") };
            let reply = one_frame(&reply).expect("one reply, one frame");
            (reply[0], reply[1..].to_vec())
        }

        fn offered(&self) -> Vec<Vec<u8>> {
            let (kind, body) = self.exchange(&[message::REQUEST_IDENTITIES]);
            assert_eq!(kind, message::IDENTITIES_ANSWER);
            let mut reader = Reader::new(&body);
            (0..reader.u32().expect("count"))
                .map(|_| {
                    let blob = reader.string().expect("blob").to_vec();
                    reader.string().expect("comment");
                    blob
                })
                .collect()
        }

        fn bind(&self, host: &TestKey) {
            let mut request = vec![message::EXTENSION];
            request.extend(strings(&[b"session-bind@openssh.com"]));
            request.extend(bind_body(host, &SESSION_ID, 0, None, b""));
            assert_eq!(self.exchange(&request).0, message::SUCCESS);
        }

        fn sign(&self, key: &[u8], data: &[u8]) -> (u8, Vec<u8>) {
            let mut request = vec![message::SIGN_REQUEST];
            request.extend(strings(&[key, data]));
            request.extend_from_slice(&0_u32.to_be_bytes());
            self.exchange(&request)
        }
    }

    fn served(rig: &Rig) -> Arc<World> {
        let world = Arc::new(World::default());
        let own = Direct { name: format!("signed:{TEAM}:{PLEDGE}"), worth: Ok(()) };
        start(Arc::clone(&world) as Arc<dyn System>, &rig.shared, &Rules::for_release(Some(&own))).expect("served");
        world
    }

    fn preserves_key(rig: &Rig, host: &TestKey) -> Vec<u8> {
        let host = crate::agent::host_key::HostKey::parse(&host.blob).expect("key").fingerprint();
        rig.key(KeyMeta {
            purpose: "bound".into(),
            program: Some(format!("signed:{TEAM}:{PRESERVE}")),
            use_: Some(login_use("jan", &host)),
            comment: "bound".into(),
            key_type: String::new(),
            created: String::new(),
        })
    }

    #[test]
    fn the_bound_key_service_offers_preserve_its_bound_key_and_no_other_key() {
        let rig = Rig::new([]);
        let host = ed25519_key(80);
        let shared_key = rig.shared_key();
        let world = served(&rig);
        // With no bound key preserve is offered nothing here, though on the socket it would be offered the shared key.
        let preserve = Client::connect(&world, PRESERVES);
        assert!(preserve.offered().is_empty());
        preserve.bind(&host);
        let login = UserauthData::hostbound(&shared_key, &host.blob).build();
        assert_eq!(preserve.sign(&shared_key, &login).0, message::FAILURE);
        assert_eq!(rig.record().last().expect("entry")["reason"], "key-not-offered");

        let bound = preserves_key(&rig, &host);
        let preserve = Client::connect(&world, PRESERVES);
        assert_eq!(preserve.offered(), std::slice::from_ref(&bound));
        let login = UserauthData::hostbound(&bound, &host.blob).build();
        // Section 3 holds: a login that is not bound to its session is refused.
        assert_eq!(preserve.sign(&bound, &login).0, message::FAILURE);
        preserve.bind(&host);
        let (kind, body) = preserve.sign(&bound, &login);
        assert_eq!(kind, message::SIGN_RESPONSE);
        let signature = Reader::new(&body).string().expect("signature").to_vec();
        assert!(crate::agent::host_key::HostKey::parse(&bound).expect("key").verify(&signature, &login));
        let entry = rig.record().into_iter().last().expect("entry");
        assert_eq!(entry["program"], format!("signed:{TEAM}:{PRESERVE}"));
        assert_eq!(entry["result"], "approved");
        assert!(rig.shown().iter().all(|s| s.starts_with("tell ")), "nobody is asked: {:?}", rig.shown());
    }

    #[test]
    fn the_bound_key_service_answers_no_program_but_preserve() {
        let rig = Rig::new([]);
        preserves_key(&rig, &ed25519_key(81));
        let world = served(&rig);
        let list = frame(message::REQUEST_IDENTITIES, &[]);
        for (what, program) in [
            ("another program of the team", Program { identifier: PLEDGE, ..PRESERVES }),
            ("preserve's identifier under another team", Program { team: "ZZZZZ99999", ..PRESERVES }),
            ("preserve that code can be let into", Program { lets_code_in: true, ..PRESERVES }),
            ("preserve without the hardened runtime", Program { hardened: false, ..PRESERVES }),
            ("preserve of another user", Program { user_is_pledges: false, ..PRESERVES }),
        ] {
            assert_eq!(Client::connect(&world, program).send(&list), Came::Cancelled, "{what}");
        }
        // A message that is not exactly one request ends preserve's own connection.
        let two = [list.clone(), list.clone()].concat();
        assert_eq!(Client::connect(&world, PRESERVES).send(&two), Came::Cancelled);
        assert!(rig.record().iter().all(|entry| entry["type"] != "signing-request"));
        // A pledge that is not a release's serves no such service.
        let unserved = Arc::new(World::default());
        assert!(start(Arc::clone(&unserved) as Arc<dyn System>, &rig.shared, &Rules::open()).is_err());
        assert!(unserved.listeners.lock().expect("lock").is_empty());
    }
}
