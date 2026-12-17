//! pledge's connection to the broker against p-age's real code, over real TLS 1.3 (rustls on both sides) on
//! a Unix socket in a directory of the test's own. The sandbox cannot bind TCP, so
//! `TcpStream::connect`, name resolution and real-network timeouts are what these tests never ran.

use std::net::Shutdown;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use p_act::Document as _;
use p_act::broker::FromPledge;
use p_act::exchange::{ClearancePolicy, Message, Outcome, Submit};
use p_act::limits::PING_INTERVAL_SECONDS;
use p_act::rating::Rating;
use p_act::sign::{ApprovalKind, ApprovalTrust, PublicKey, verify_approval};
use p_age::net::{Broker, Lines, serve_tls};
use p_age::testing::{BrokerSetup, PersonSpec, SiteBuilder, TestBroker, TestPki, write_certificate};
use tokio::io::AsyncWriteExt;

use crate::approvals_tests::{Lab, yes};
use crate::broker_link::{self, BrokerLink, DynTransport, SessionConfig, TlsLines, Transport};
use crate::broker_state::Withdrawal;
use crate::testing::TestDir;
use crate::testing::guard::{HANG_GUARD, holds, recv};

/// The broker's clock: the real time, which a test can move to a date its own certificate is not valid at.
struct MovableClock(std::sync::atomic::AtomicI64);

impl p_age::net::Clock for MovableClock {
    fn now(&self) -> std::time::SystemTime {
        std::time::UNIX_EPOCH + Duration::from_secs(u64::try_from(self.0.load(Ordering::SeqCst)).unwrap_or(0))
    }
}

/// A broker serving TLS on a Unix socket, and the way to cut its connections.
struct Site2 {
    rt: tokio::runtime::Runtime,
    broker: Arc<Broker>,
    socket: PathBuf,
    root_pem: String,
    tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
    clock: Arc<MovableClock>,
    /// The socket's directory, removed with this.
    _socket_dir: TestDir,
}

impl Drop for Site2 {
    fn drop(&mut self) {
        self.cut();
    }
}

impl Site2 {
    /// `delegation_key` is what the site says jan's delegations are certified by.
    fn new(lab: &Lab, delegation_key: &str) -> Self {
        let dir = lab.material.dir.path();
        let line = |name: &str| std::fs::read_to_string(dir.join(name)).expect("key").trim().to_owned();
        let connection = lab.rig.shared.key_with_purpose("connection").expect("connection key").public_line();
        for role in ["confirmed", "automatic"] {
            {
                let key = lab.rig.shared.key_with_purpose(role).expect("key");
                std::fs::write(dir.join(format!("{role}-tls.pub")), format!("{}\n", key.public_line())).expect("write");
                crate::approvals_tests::keygen(&[
                    "-q",
                    "-s",
                    &dir.join("site-ca").to_string_lossy(),
                    "-I",
                    role,
                    "-n",
                    &format!("jan:{role}"),
                    "-V",
                    "-1m:+1h",
                    "-O",
                    "clear",
                    &dir.join(format!("{role}-tls.pub")).to_string_lossy(),
                ]);
                write_certificate(&dir.join("certificates"), "jan", role, &line(&format!("{role}-tls-cert.pub")));
            }
        }
        let public = |role: &str| lab.rig.shared.key_with_purpose(role).expect("key").public_line();
        let site = SiteBuilder::new()
            .person(
                PersonSpec::new("jan")
                    .keys(&public("confirmed"), &public("automatic"), delegation_key, &connection)
                    .groups(&["admins"]),
            )
            .host("a.example", &lab.material.host_line())
            .build()
            .expect("site");
        let clock = Arc::new(MovableClock(std::sync::atomic::AtomicI64::new(crate::approvals_tests::now())));
        let TestBroker { broker, .. } = BrokerSetup::new(site, dir.join("broker"), dir.join("state"))
            .certificates(PublicKey::parse(&lab.material.ca_line()).expect("approvals ca"), dir.join("certificates"))
            .clock(clock.clone())
            .start();
        let pki = TestPki::new(&["broker.test"]);
        let acceptor = pki.acceptor();
        let ca = pki;

        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().expect("runtime");
        let socket_dir = TestDir::new("tls");
        let socket = socket_dir.path().join("tls.sock");
        let listener = {
            let _guard = rt.enter();
            tokio::net::UnixListener::bind(&socket).expect("bind")
        };
        let tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let (accept_broker, accept_tasks) = (Arc::clone(&broker), Arc::clone(&tasks));
        rt.spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let task = tokio::spawn(serve_tls(stream, acceptor.clone(), Arc::clone(&accept_broker)));
                accept_tasks.lock().expect("tasks").push(task);
            }
        });
        Self { rt, broker, socket, root_pem: ca.root_pem.clone(), tasks, clock, _socket_dir: socket_dir }
    }

    /// The broker closes every connection it holds.
    fn cut(&self) {
        for task in self.tasks.lock().expect("tasks").drain(..) {
            task.abort();
        }
    }

    /// pledge's side: a connection through real TLS to the broker, counted.
    fn link(&self, lab: &Lab, person: &str, attempts: Arc<AtomicUsize>) -> Arc<BrokerLink> {
        let tls = broker_link::client_config(&self.root_pem).expect("client config");
        let socket = self.socket.clone();
        let connect = Box::new(move || -> std::io::Result<Box<dyn DynTransport>> {
            attempts.fetch_add(1, Ordering::SeqCst);
            let stream = std::os::unix::net::UnixStream::connect(&socket)?;
            Ok(Box::new(TlsLines::connect(Arc::clone(&tls), "broker.test", stream, HANG_GUARD)?))
        });
        let cfg =
            SessionConfig { person: person.into(), site_ca: PublicKey::parse(&lab.material.ca_line()).expect("ca") };
        let link = broker_link::start(&lab.rig.shared, cfg, connect);
        let _ = lab.rig.shared.link.set(Arc::clone(&link));
        link
    }

    /// A service's connection (in memory: the service side is not what is tested here): submits, hears the answer.
    fn ask(&self, submit: &Submit) -> Message {
        let line = self.send(&Message::Submit(submit.clone()).encode(ClearancePolicy::Refused).expect("encodes"));
        // A service in stage 2 reads `approved` with the broker's clearance.
        Message::parse(&line, ClearancePolicy::Required).expect("a message")
    }

    /// The first line the broker answers to `line` on a connection of its own.
    fn send(&self, line: &[u8]) -> Vec<u8> {
        let (client, server) = tokio::io::duplex(1 << 20);
        self.rt.block_on(async {
            tokio::spawn(p_age::net::serve_connection(server, [3; 32], Arc::clone(&self.broker)));
            let (rd, mut wr) = tokio::io::split(client);
            wr.write_all(line).await.expect("write");
            let mut lines = Lines::new(rd, HANG_GUARD);
            lines.read(None).await.expect("read").expect("an answer")
        })
    }

    /// A service enters itself; whether the broker kept it.
    fn enter(&self, entry: &p_act::ServiceEntry) -> bool {
        let line = self.send(&p_act::broker::EntryMessage::of(entry).encode().expect("encodes"));
        String::from_utf8(line).expect("text").contains("\"type\":\"kept\"")
    }
}

#[track_caller]
fn eventually(what: &str, f: impl FnMut() -> bool) {
    holds(what, f);
}

fn delegation_key(lab: &Lab) -> String {
    lab.rig.shared.key_with_purpose("delegation").expect("delegation key").public_line()
}

/// A lab, a broker over TLS that knows it, and the link between them, as far as `can_issue`.
fn world() -> (Lab, Site2, Arc<BrokerLink>) {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    let link = site.link(&lab, "jan", Arc::default());
    eventually("signed in, with a standing", || link.can_issue());
    (lab, site, link)
}

#[test]
fn pledge_signs_in_over_tls_gets_the_standing_and_keeps_the_certificates_the_broker_carries() {
    let (lab, _site, link) = world();
    assert!(link.is_ready());
    let state = &lab.rig.shared.broker_state;
    assert!(state.certificate_for("confirmed").is_some() && state.certificate_for("automatic").is_some());
    assert!(!state.is_blocked());
    // The flag is set before the event is written: wait for the event.
    eventually("the standing is in the record", || lab.rig.record().iter().any(|e| e["event"] == "standing-accepted"));
}

#[test]
fn a_delegation_is_registered_a_request_goes_through_the_broker_and_the_approval_verifies_against_the_site_ca() {
    let (mut lab, site, _link) = world();
    // `agents start` registers with the real broker; the bundle is handed over only after `registered`.
    let agent = lab.default_agent();
    let (request, sig) = lab.make(&agent, &["a"], Rating::HARMLESS);
    let submit = Submit::new(request.clone(), &sig).expect("submit");
    // A service submits to the broker; the broker forwards to the connected pledge; the answer comes back.
    let Message::Answer(answer) = site.ask(&submit) else { panic!("an answer") };
    assert_eq!(answer.request, request.hash());
    let Outcome::Approved(approved) = answer.outcome else { panic!("approved, got {:?}", answer.outcome) };
    let ca = PublicKey::parse(&lab.material.ca_line()).expect("ca");
    assert_eq!(
        verify_approval(&request, approved.approval(), ApprovalTrust::SiteCa(&ca)).expect("verifies"),
        ApprovalKind::Automatic,
        "p-age's broker and pledge agree on what an approval is"
    );
    assert_eq!(lab.entries().last().expect("entry")["via"], "broker");
    // The same request again: answered from what pledge kept, no second dialog.
    let Message::Answer(again) = site.ask(&submit) else { panic!("an answer") };
    assert!(matches!(again.outcome, Outcome::Approved(_)));
}

#[test]
fn a_service_that_entered_itself_at_the_broker_is_known_to_pledge_at_sign_in_and_on_change_and_its_requests_verify() {
    use crate::known_services_tests::{GOOD, Made, from_entries, lab, made};
    let mut lab = lab(&[]);
    let site = Site2::new(&lab, &delegation_key(&lab));
    assert!(site.enter(&made(&lab, &GOOD)), "before pledge is there");
    let link = site.link(&lab, "jan", Arc::default());
    eventually("signed in, with a standing", || link.can_issue());
    let taken = |n: usize| {
        eventually("taken", || lab.rig.record().iter().filter(|e| e["event"] == "service-entry-taken").count() == n);
    };
    taken(1);
    assert!(site.enter(&made(&lab, &Made { name: "other", signer: "other", ..GOOD })), "while it is connected");
    taken(2);
    // Started for what the site has, registered at the broker, and used for a request the broker passes on.
    lab.rig.dialogs.push(yes());
    let (data, delegation) = crate::agents::start(&lab.rig.shared, from_entries(&["probe@a.example"])).expect("issued");
    let agent = crate::approvals_tests::Agent { id: delegation.id.clone(), signer: lab.write_bundle(&data, "agent") };
    crate::agents::delivered(&lab.rig.shared, delegation).expect("delivered");
    let (request, sig) = lab.make(&agent, &["a"], Rating::HARMLESS);
    let Message::Answer(answer) = site.ask(&Submit::new(request, &sig).expect("submit")) else { panic!("an answer") };
    assert!(matches!(answer.outcome, Outcome::Approved(_)), "{:?}", answer.outcome);
}

#[test]
fn a_delegation_the_site_does_not_certify_is_refused_by_the_broker_and_nothing_is_issued() {
    let lab = Lab::stage2();
    let site =
        Site2::new(&lab, std::fs::read_to_string(lab.material.dir.path().join("other-host.pub")).expect("key").trim());
    let link = site.link(&lab, "jan", Arc::default());
    eventually("standing", || link.can_issue());
    lab.rig.dialogs.push(yes());
    let args = Lab::start_args(&["ops"], None, None, None);
    assert_eq!(crate::agents::start(&lab.rig.shared, args).err(), Some(crate::control::Code::BrokerRefused));
}

#[test]
fn a_person_the_broker_does_not_know_by_this_key_never_gets_in_is_told_once_and_not_retried_from_one_second() {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    let attempts = Arc::new(AtomicUsize::new(0));
    // Signs in as a person whose connection key is another one: the broker refuses the sign-in.
    let link = site.link(&lab, "eva", Arc::clone(&attempts));
    eventually("the refusal is recorded", || lab.rig.record().iter().any(|e| e["event"] == "broker-signin-refused"));
    // Asked again about every minute, not from 1 s: just short of that, pledge has its chance.
    let hand = &lab.rig.dialogs.hand;
    hand.looked_again();
    hand.advance(broker_link::PAUSE_RETRY - Duration::from_secs(1));
    hand.looked_again();
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    assert!(!link.can_issue());
    assert!(!lab.rig.shared.broker_state.is_blocked());
}

#[test]
fn a_connection_the_broker_cuts_is_made_again_and_signed_in_again() {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    let attempts = Arc::new(AtomicUsize::new(0));
    let link = site.link(&lab, "jan", Arc::clone(&attempts));
    eventually("ready", || link.can_issue());
    site.cut();
    eventually("not ready after the cut", || !link.can_issue());
    // pledge waits about a second before it connects again.
    let hand = &lab.rig.dialogs.hand;
    hand.looked_again();
    hand.advance(Duration::from_secs(2));
    eventually("ready again", || link.can_issue() && attempts.load(Ordering::SeqCst) >= 2);
}

#[test]
fn a_block_by_an_administrator_reaches_pledge_in_the_standing_and_lifting_it_does_too() {
    let (lab, site, _link) = world();
    let stored = site.rt.block_on(
        site.broker.block_person("jan".into(), p_age::register::Actor::Administrator { uid: 0, account: None }),
    );
    let _ = stored;
    eventually("blocked in pledge", || lab.rig.shared.broker_state.is_blocked());
    site.rt.block_on(site.broker.unblock_person("jan".into())).expect("unblocked");
    eventually("not blocked in pledge", || !lab.rig.shared.broker_state.is_blocked());
}

/// pledge's real connection, held at its `ping` until the test says to go on; a write that fails is counted.
struct HeldAtPing {
    inner: Box<dyn DynTransport>,
    /// The socket under `inner`, to shut its writing side.
    wire: UnixStream,
    at_ping: Sender<()>,
    go: Receiver<()>,
    failed: Arc<AtomicUsize>,
}

impl Transport for HeldAtPing {
    fn binding(&mut self) -> std::io::Result<p_act::broker::Secret32> {
        self.inner.binding()
    }
    fn write_line(&mut self, line: &[u8]) -> std::io::Result<()> {
        if matches!(FromPledge::parse(line.trim_ascii_end()), Ok(FromPledge::Ping)) {
            self.at_ping.send(()).expect("the test listens");
            recv("the test says to go on", &self.go);
            // That the broker's task has ended does not say that its socket is closed (a program another test is
            // starting can hold it a moment longer), so a write could still be taken. This one fails for certain: where
            // the shutdown is refused, the broker's socket is closed already.
            let _ = self.wire.shutdown(Shutdown::Write);
        }
        self.inner.write_line(line).inspect_err(|_| {
            self.failed.fetch_add(1, Ordering::SeqCst);
        })
    }
    fn read_line(&mut self, wait: Duration) -> std::io::Result<Option<Vec<u8>>> {
        self.inner.read_line(wait)
    }
}

/// The same over the real connection and p-age's broker, which says `blocked` and closes while pledge is about to ping.
#[test]
fn a_block_of_the_connection_key_said_before_the_broker_closed_is_kept_though_the_ping_could_not_be_written() {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    let (at_ping, pinging) = mpsc::channel();
    let (go, going) = mpsc::channel();
    let failed: Arc<AtomicUsize> = Arc::default();
    let held = Mutex::new(Some((at_ping, going)));
    let (tls, socket) = (broker_link::client_config(&site.root_pem).expect("client config"), site.socket.clone());
    let count = Arc::clone(&failed);
    let connect = Box::new(move || -> std::io::Result<Box<dyn DynTransport>> {
        let (at_ping, go) = held.lock().expect("held").take().ok_or(std::io::ErrorKind::ConnectionRefused)?;
        let stream = UnixStream::connect(&socket)?;
        let wire = stream.try_clone()?;
        let inner = Box::new(TlsLines::connect(Arc::clone(&tls), "broker.test", stream, HANG_GUARD)?);
        Ok(Box::new(HeldAtPing { inner, wire, at_ping, go, failed: Arc::clone(&count) }))
    });
    let cfg = SessionConfig { person: "jan".into(), site_ca: PublicKey::parse(&lab.material.ca_line()).expect("ca") };
    let link = broker_link::start(&lab.rig.shared, cfg, connect);
    eventually("signed in, with a standing", || link.can_issue());
    lab.rig.dialogs.hand.advance(Duration::from_secs(PING_INTERVAL_SECONDS));
    recv("pledge is about to ping", &pinging);
    let key = lab.rig.shared.key_with_purpose("connection").expect("connection key").fingerprint;
    let by = p_age::register::Actor::Administrator { uid: 0, account: None };
    let _ = site.rt.block_on(site.broker.block_key(key, by));
    eventually("the broker has said it and ended", || {
        let tasks = site.tasks.lock().expect("tasks");
        !tasks.is_empty() && tasks.iter().all(tokio::task::JoinHandle::is_finished)
    });
    go.send(()).expect("pledge waits");
    eventually("the connection is over", || link.status().last_failure.is_some());
    link.stop();
    assert!(failed.load(Ordering::SeqCst) > 0, "no write failed, so nothing was shown");
    assert_eq!(link.status().last_failure.map(|(failure, _)| failure.as_str()), Some("signin-blocked"));
    eventually("the block is kept", || lab.rig.shared.broker_state.is_blocked());
}

#[test]
fn a_withdrawal_is_told_to_the_broker_and_followed_until_the_broker_has_stored_it() {
    let (mut lab, _site, _link) = world();
    let agent = lab.default_agent();
    crate::agents::withdraw(&lab.rig.shared, &agent.id).expect("withdrawn");
    eventually("stored at the broker", || {
        lab.rig.shared.broker_state.withdrawal(&agent.id) == Some(Withdrawal::Stored)
    });
}

#[test]
fn a_broker_whose_certificate_ends_tells_a_connected_pledge_not_ready_once_and_the_connection_stays() {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    let attempts = Arc::new(AtomicUsize::new(0));
    let link = site.link(&lab, "jan", Arc::clone(&attempts));
    eventually("a standing", || link.can_issue());
    assert_eq!(attempts.load(Ordering::SeqCst), 1);
    let state = &lab.rig.shared.broker_state;
    let held = state.certificate_for("confirmed");
    assert!(held.is_some());
    // The broker's own certificate ends (its clock passes the end of it): `not-ready`, once, the connection stays.
    site.clock.0.store(4_200_000_000, Ordering::SeqCst);
    site.rt.block_on(site.broker.sweep());
    // The flag is set before the event is written: wait for the event.
    eventually("not ready", || lab.rig.record().iter().any(|e| e["event"] == "broker-not-ready"));
    assert!(!link.can_issue());
    assert!(link.is_ready(), "still signed in on the same connection");
    assert_eq!(lab.rig.record().iter().filter(|e| e["event"] == "broker-not-ready").count(), 1);
    assert_eq!(state.certificate_for("confirmed"), held, "what pledge holds stays");
    lab.rig.dialogs.push(yes());
    assert_eq!(
        crate::agents::start(&lab.rig.shared, Lab::start_args(&[], None, None, None)).err(),
        Some(crate::control::Code::BrokerUnavailable),
        "nothing is issued without a verified standing"
    );
}

#[test]
fn a_pledge_let_in_by_a_broker_that_cannot_vouch_gets_the_standing_later_without_a_sign_in() {
    let lab = Lab::stage2();
    let site = Site2::new(&lab, &delegation_key(&lab));
    // The broker's clock is before its certificate's start: it lets the pledge in and cannot vouch.
    site.clock.0.store(1_560_000_000, Ordering::SeqCst);
    let attempts = Arc::new(AtomicUsize::new(0));
    let link = site.link(&lab, "jan", Arc::clone(&attempts));
    eventually("signed in without a standing", || lab.rig.record().iter().any(|e| e["event"] == "broker-not-ready"));
    assert!(link.is_ready() && !link.can_issue());
    lab.rig.dialogs.push(yes());
    assert_eq!(
        crate::agents::start(&lab.rig.shared, Lab::start_args(&[], None, None, None)).err(),
        Some(crate::control::Code::BrokerUnavailable)
    );
    // Its certificate becomes valid: the standing comes on the same connection.
    site.clock.0.store(crate::approvals_tests::now(), Ordering::SeqCst);
    site.rt.block_on(site.broker.sweep());
    eventually("the standing", || link.can_issue());
    assert_eq!(attempts.load(Ordering::SeqCst), 1, "no new sign-in");
}
