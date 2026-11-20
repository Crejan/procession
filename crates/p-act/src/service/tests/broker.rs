//! The service's side of the broker transport against a **scripted broker**: a TLS 1.3 server (rustls, a test CA) on a Unix
//! socket that says what each test tells it to, so that what a real broker does not produce on demand can be produced: silence,
//! a cut connection, a `pong` and nothing else, a wrong, stale or misdirected clearance, a code nobody knows.
//!
//! Everything here runs in the sandbox: TLS over Unix sockets under `/tmp/claude` (or the system's temporary directory),
//! `ssh-keygen` for the site CA, the approval keys and the broker's key. The one thing that cannot: the TCP path (name
//! resolution, `connect_timeout`, a real listener), which is the last test, **skipped unless a port can be bound**, and
//! failing instead under `PACT_REQUIRE_TCP=1`. The real broker, `p-age`, is exercised in `p-age`'s tests.

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::sync::atomic::AtomicUsize;

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use super::*;
use crate::DocumentHash;
use crate::broker::{FromService, ToService};
use crate::clearance::{Clearance, approval_hash};
use crate::exchange::{Answer, Approved as ApprovedAnswer, ClearanceAnswer, LineBuffer, Submit};
use crate::service::{Approver, BrokerLink, BrokerParts, Timing};
use crate::sign::sign_clearance;

/// The times, scaled so that a test does not wait ninety seconds.
/// The times of the two tests that are about silence itself (3 s, not 90): the only ones that wait for it.
const SHORT: Timing = Timing { silence: Duration::from_secs(3), ..TIMING };

const TIMING: Timing = Timing {
    ping: Duration::from_millis(100),
    // Long enough that a busy machine (a script signs with `ssh-keygen` before it answers) is never taken for a dead broker:
    // the tests of silence itself use `SHORT`.
    silence: Duration::from_secs(60),
    tick: Duration::from_millis(10),
    io: Duration::from_secs(2),
    pause: Duration::from_millis(50),
    window: Duration::from_millis(400),
};

// ---------------------------------------------------------------------------
// The scripted broker
// ---------------------------------------------------------------------------

struct Tls {
    root_pem: String,
    server: Arc<rustls::ServerConfig>,
}

impl Tls {
    /// A test CA and a server certificate for the DNS name `name`.
    fn new(name: &str) -> Tls {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = ca_params.self_signed(&ca_key).unwrap();
        let server_key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(vec![name.to_owned()]).unwrap();
        let server = params.signed_by(&server_key, &Issuer::new(ca_params, &ca_key)).unwrap();
        let chain: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(server.pem().as_bytes()).collect::<Result<_, _>>().unwrap();
        let key = PrivateKeyDer::from_pem_slice(server_key.serialize_pem().as_bytes()).unwrap();
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .unwrap();
        Tls { root_pem: ca.pem(), server: Arc::new(config) }
    }
}

/// What one read on a scripted connection came to.
enum Got {
    Line(String),
    Quiet,
    Closed,
}

/// One connection, seen from the broker's end.
struct Conn {
    tls: rustls::StreamOwned<rustls::ServerConnection, UnixStream>,
    lines: LineBuffer,
    /// How many connections came before this one.
    index: usize,
    seen: Arc<Mutex<Vec<(usize, String)>>>,
}

impl Conn {
    fn read(&mut self, wait: Duration) -> Got {
        loop {
            if let Ok(Some(line)) = self.lines.next_line() {
                let line = String::from_utf8_lossy(&line).into_owned();
                self.seen.lock().unwrap().push((self.index, line.clone()));
                return Got::Line(line);
            }
            let _ = self.tls.sock.set_read_timeout(Some(wait));
            let mut chunk = [0_u8; 4096];
            match self.tls.read(&mut chunk) {
                Ok(0) => return Got::Closed,
                Ok(n) => self.lines.push(&chunk[..n]),
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                    return Got::Quiet;
                }
                Err(_) => return Got::Closed,
            }
        }
    }

    /// The service's first line, which is its `submit`.
    fn submit(&mut self) -> Submit {
        let Got::Line(line) = self.read(Duration::from_secs(30)) else { panic!("no submit") };
        match FromService::parse(line.as_bytes()) {
            Ok(FromService::Exchange(message)) => match *message {
                Message::Submit(submit) => submit,
                other => panic!("the first line is not a submit: {other:?}"),
            },
            other => panic!("the first line is not a submit: {other:?}"),
        }
    }

    /// What the broker's side exports from this connection: the same label, no context, the same length as `p-age` derives.
    fn binding(&self) -> [u8; crate::broker::TLS_EXPORTER_LENGTH] {
        let mut out = [0_u8; crate::broker::TLS_EXPORTER_LENGTH];
        self.tls
            .conn
            .export_keying_material(&mut out, crate::broker::TLS_EXPORTER_LABEL, crate::broker::TLS_EXPORTER_CONTEXT)
            .expect("the handshake is complete");
        out
    }

    fn send(&mut self, bytes: &[u8]) {
        let _ = self.tls.write_all(bytes);
        let _ = self.tls.flush();
    }

    /// Answers every `ping` with a `pong` for `how_long`, and returns what was read besides.
    fn pong_for(&mut self, how_long: Duration) {
        let until = Instant::now() + how_long;
        while Instant::now() < until {
            if let Got::Line(line) = self.read(Duration::from_millis(10))
                && line.contains("\"type\":\"ping\"")
            {
                self.send(b"{\"schema_version\":1,\"type\":\"pong\"}\n");
            }
        }
    }

    /// Reads until a line containing `needle` arrives or the connection ends; whether it came.
    fn wait_for(&mut self, needle: &str, within: Duration) -> bool {
        let until = Instant::now() + within;
        while Instant::now() < until {
            match self.read(Duration::from_millis(10)) {
                Got::Line(line) if line.contains(needle) => return true,
                Got::Closed => return false,
                _ => {}
            }
        }
        false
    }
}

type Script = Arc<dyn Fn(&mut Conn) + Send + Sync>;

struct Scripted {
    dir: PathBuf,
    socket: PathBuf,
    stop: Arc<AtomicBool>,
    seen: Arc<Mutex<Vec<(usize, String)>>>,
    connections: Arc<AtomicUsize>,
}

impl Scripted {
    fn start(server: Arc<rustls::ServerConfig>, script: Script) -> Scripted {
        let base = if Path::new("/tmp/claude").is_dir() { PathBuf::from("/tmp/claude") } else { std::env::temp_dir() };
        let dir = base.join(format!("pb{}-{}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst)));
        std::fs::create_dir_all(&dir).unwrap();
        let socket = dir.join("broker.sock");
        let listener = UnixListener::bind(&socket).expect("a socket can be bound here");
        listener.set_nonblocking(true).unwrap();
        let (stop, seen, connections) =
            (Arc::new(AtomicBool::new(false)), Arc::new(Mutex::new(Vec::new())), Arc::new(AtomicUsize::new(0)));
        let (st, sn, cn) = (stop.clone(), seen.clone(), connections.clone());
        std::thread::spawn(move || {
            while !st.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let index = cn.fetch_add(1, Ordering::SeqCst);
                        let (server, script, seen) = (server.clone(), script.clone(), sn.clone());
                        std::thread::spawn(move || {
                            let Ok(conn) = rustls::ServerConnection::new(server) else { return };
                            let mut conn = Conn {
                                tls: rustls::StreamOwned::new(conn, stream),
                                lines: LineBuffer::new(),
                                index,
                                seen,
                            };
                            script(&mut conn);
                        });
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(5)),
                }
            }
        });
        Scripted { dir, socket, stop, seen, connections }
    }

    fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// What the service sent on connection `index`.
    fn lines(&self, index: usize) -> Vec<String> {
        self.seen.lock().unwrap().iter().filter(|(i, _)| *i == index).map(|(_, l)| l.clone()).collect()
    }

    /// As [`Scripted::count`] after waiting up to two seconds for at least `at_least`: the broker's thread reads what the
    /// service wrote a moment after the service has gone on.
    fn count_soon(&self, kind: &str, at_least: usize) -> usize {
        let started = Instant::now();
        while self.count(kind) < at_least && started.elapsed() < Duration::from_secs(15) {
            std::thread::sleep(Duration::from_millis(5));
        }
        self.count(kind)
    }

    /// How many lines of this `type` the service sent, on any connection.
    fn count(&self, kind: &str) -> usize {
        let needle = format!("\"type\":\"{kind}\"");
        self.seen.lock().unwrap().iter().filter(|(_, l)| l.contains(&needle)).count()
    }
}

impl Drop for Scripted {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

// ---------------------------------------------------------------------------
// The site: its CA, the person's approval keys, the broker's key
// ---------------------------------------------------------------------------

#[derive(Clone)]
struct Keys {
    confirmed: PathBuf,
    broker: PathBuf,
    /// A key of the person that the site CA never certified.
    uncertified: PathBuf,
    site_ca_line: String,
    /// **The one clock**: the scripted broker dates a clearance by it and the service reads it (`Service::with_clock`), so
    /// that no real time passes between the two and a boundary (60 s ahead, 60 s behind) is exact on any machine. It is
    /// frozen at the time the rig was made; a test that needs time to pass moves it.
    clock: Arc<std::sync::atomic::AtomicI64>,
}

impl Keys {
    /// What time it is for the site, in seconds.
    fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }
}

impl Keys {
    fn new(base: &Path) -> Keys {
        // Beside the Pki's own keys, which have the same names.
        let dir = &base.join("site");
        std::fs::create_dir_all(dir).unwrap();
        let site = key(dir, "site-ca");
        let certified = |name: &str, principal: &str| {
            let path = key(dir, name);
            keygen(&[
                "-q",
                "-s",
                site.to_str().unwrap(),
                "-I",
                name,
                "-n",
                principal,
                "-V",
                "20200101Z:20990101Z",
                "-O",
                "clear",
                &format!("{}.pub", path.display()),
            ]);
            path
        };
        Keys {
            confirmed: certified("confirmed", "jan:confirmed"),
            broker: certified("broker-key", "broker"),
            uncertified: key(dir, "uncertified"),
            site_ca_line: std::fs::read_to_string(dir.join("site-ca.pub")).unwrap().trim().to_owned(),
            clock: Arc::new(std::sync::atomic::AtomicI64::new(Timestamp::now().unwrap().unix())),
        }
    }
}

/// What a scripted broker says for an `approved`: the defaults are a good approval by the confirmed key and a good, fresh
/// clearance by the broker's key over exactly that request and approval; a test changes one thing.
struct Offer {
    /// The site's time when the offer was made (`Keys::now`).
    now: i64,
    approval: String,
    clearer: Signer,
    /// Seconds from now.
    at: i64,
    request: DocumentHash,
    names: String,
}

impl Offer {
    fn new(keys: &Keys, submit: &Submit) -> Offer {
        let approval = sign_approval(&Signer::certified(&keys.confirmed).unwrap(), submit.request()).unwrap();
        Offer {
            now: keys.now(),
            clearer: Signer::certified(&keys.broker).unwrap(),
            at: 0,
            request: submit.hash(),
            names: approval.clone(),
            approval,
        }
    }

    fn line(&self, submit: &Submit) -> Vec<u8> {
        let at = Timestamp::from_unix(self.now + self.at).unwrap();
        let clearance = Clearance::compose(self.request, approval_hash(&self.names), at).unwrap();
        let sig = sign_clearance(&self.clearer, &clearance).unwrap();
        let approved =
            ApprovedAnswer::new(&self.approval, Some(ClearanceAnswer::new(clearance, &sig).unwrap())).unwrap();
        let answer = Answer { request: submit.hash(), outcome: Answered::Approved(approved) };
        ToService::Exchange(Box::new(Message::Answer(answer))).encode(ClearancePolicy::Required).unwrap()
    }
}

/// An `answer` line written by hand, for what the codec would not write.
fn raw(submit: &Submit, tail: &str) -> Vec<u8> {
    format!("{{\"schema_version\":1,\"type\":\"answer\",\"request\":\"{}\",{tail}}}\n", submit.hash()).into_bytes()
}

fn error(code: &str) -> Vec<u8> {
    format!("{{\"schema_version\":1,\"type\":\"error\",\"error\":\"{code}\"}}\n").into_bytes()
}

const DECLINED: &str = "\"result\":\"declined\"";

// ---------------------------------------------------------------------------
// The rig: the service for the broker, over a Unix socket
// ---------------------------------------------------------------------------

struct BrokerRig {
    keys: Keys,
    pki: Pki,
    broker: Scripted,
    service: Service<Demo>,
    log: Arc<Mutex<Vec<String>>>,
}

impl BrokerRig {
    fn new<S>(script: impl FnOnce(&Keys) -> S) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        BrokerRig::timed(script, TIMING)
    }

    fn timed<S>(script: impl FnOnce(&Keys) -> S, timing: Timing) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        let tls = Tls::new("broker.test");
        BrokerRig::with(script, &tls.root_pem.clone(), tls.server, timing, "broker.test")
    }

    /// `root` is what the service trusts, `server` what the broker presents, `name` what the service checks it for.
    fn with<S>(
        script: impl FnOnce(&Keys) -> S,
        root: &str,
        server: Arc<rustls::ServerConfig>,
        timing: Timing,
        name: &str,
    ) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        let pki = Pki::new();
        let keys = Keys::new(pki.dir.path());
        let broker = Scripted::start(server, Arc::new(script(&keys)));
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        let settings = Settings::broker(BrokerParts {
            host: HOST.into(),
            service_key: pki.service.clone(),
            used_dir: pki.dir.path().join("used"),
            max_waiting: 4,
            address: "broker.test:8443".into(),
            server_name: Some(name.into()),
            tls_root: root.into(),
            site_ca: keys.site_ca_line.clone(),
        })
        .unwrap();
        let Approver::Broker(settled) = settings.approver() else { panic!("broker") };
        let socket = broker.socket.clone();
        let connector =
            Box::new(move || UnixStream::connect(&socket).map(|s| Box::new(s) as Box<dyn crate::broker_tls::Wire>));
        let link = BrokerLink::with_connector(settled, connector, timing).unwrap();
        let service =
            Service::open(&settings, Demo::new(), Box::new(move |line| sink.lock().unwrap().push(line.to_string())))
                .unwrap()
                .with_broker_link(link)
                .with_clock({
                    let clock = Arc::clone(&keys.clock);
                    Box::new(move || Timestamp::from_unix(clock.load(Ordering::SeqCst)).expect("a time"))
                });
        BrokerRig { keys, pki, broker, service, log }
    }

    /// One `do it` call with `seconds` to its deadline: what the agent is told, and the service's log line.
    fn run(&self, seconds: i64) -> (Outcome, String) {
        let call = signed_call_at(&self.pki, "do it", &[], "demo", self.keys.now(), seconds);
        let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
        match self.service.handle(&tool, &AtomicBool::new(false)) {
            Handled::Outcome { outcome, id } => {
                assert_eq!(id, call.4);
                (outcome, self.log.lock().unwrap().last().cloned().unwrap_or_default())
            }
            other => panic!("not an outcome: {other:?}"),
        }
    }
}

/// Whether the log line's `exact` is `want`.
fn exact_is(line: &str, want: &str) -> bool {
    let quoted = crate::service::audit::quote(want);
    line.split_once(" exact=").is_some_and(|(_, rest)| {
        rest.strip_prefix(&quoted).is_some_and(|after| after.is_empty() || after.starts_with(' '))
    })
}

/// Whether the log line's `exact` starts with `prefix` (quoted or not).
fn exact_starts(line: &str, prefix: &str) -> bool {
    line.split_once(" exact=").is_some_and(|(_, rest)| rest.trim_start_matches('\'').starts_with(prefix))
}

fn say(conn: &mut Conn, bytes: &[u8]) {
    conn.send(bytes);
}

// ---------------------------------------------------------------------------
// What an approval and a clearance have to be
// ---------------------------------------------------------------------------

#[test]
fn a_good_approval_and_a_fresh_clearance_are_performed_and_acknowledged_after_one_submit_on_one_connection() {
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            say(conn, &Offer::new(&keys, &submit).line(&submit));
            conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() }, "{line}");
    assert!(exact_is(&line, "ran approval=confirmed"), "{line}");
    assert_eq!((rig.broker.connections(), rig.broker.count("submit"), rig.broker.count_soon("ack", 1)), (1, 1, 1));
    // The ack names the request and nothing else.
    let ack = rig.broker.lines(0).into_iter().find(|l| l.contains("\"type\":\"ack\"")).unwrap();
    assert!(ack.starts_with("{\"schema_version\":1,\"type\":\"ack\",\"request\":\"sha256:"), "{ack}");
}

#[test]
fn what_is_wrong_with_the_approval_or_the_clearance_ends_the_call_unavailable_with_the_exact_reason_and_no_retry() {
    type Change = fn(&Keys, &mut Offer);
    let cases: [(&str, i64, Change, &str); 4] = [
        (
            "signed by the person's key, not the broker's",
            0,
            |keys, o| o.clearer = Signer::certified(&keys.confirmed).unwrap(),
            "approval-invalid:clearance:",
        ),
        (
            "signed by a key nobody certified",
            0,
            |keys, o| o.clearer = Signer::plain(&keys.uncertified),
            "approval-invalid:clearance:",
        ),
        ("for another approval", 0, |_, o| o.names = "another approval".into(), "approval-invalid:clearance:"),
        (
            "for another request",
            0,
            |_, o| o.request = DocumentHash::of(b"another request"),
            "approval-invalid:clearance-for-another-request",
        ),
    ];
    for (what, at, change, exact) in &cases {
        let rig = BrokerRig::new(|keys| {
            let keys = keys.clone();
            let (at, change) = (*at, *change);
            move |conn: &mut Conn| {
                let submit = conn.submit();
                let mut offer = Offer::new(&keys, &submit);
                offer.at = at;
                change(&keys, &mut offer);
                say(conn, &offer.line(&submit));
                conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{what}: {line}");
        assert!(exact_starts(&line, exact), "{what}: wanted {exact}: {line}");
        assert_eq!(
            (rig.broker.connections(), rig.broker.count("submit")),
            (1, 1),
            "{what}: no retry: {line} {:?}",
            rig.broker
                .seen
                .lock()
                .unwrap()
                .iter()
                .map(|(i, l)| format!("{i}:{}", &l[..l.len().min(60)]))
                .collect::<Vec<_>>()
        );
        assert_eq!(rig.broker.count_soon("ack", 1), 1, "{what}: acknowledged before it was verified");
        assert!(rig.service.actions.performed.lock().unwrap().is_empty(), "{what}: nothing was performed");
    }
}

/// The boundaries, **exact**: the scripted broker and the service read one frozen clock (`Keys::clock`), so nothing depends on
/// how fast the machine is. A clearance is good while -60 <= now - at <= 60; 60 s ahead is the tolerated clock difference.
#[test]
fn a_clearance_is_good_from_sixty_seconds_behind_to_sixty_ahead_and_not_a_second_beyond() {
    for (at, accepted) in [
        (-3600, "clearance-stale"),
        (-61, "clearance-stale"),
        (-60, ""),
        (-59, ""),
        (-1, ""),
        (0, ""),
        (1, ""),
        (59, ""),
        (60, ""),
        (61, "clearance-ahead"),
        (3600, "clearance-ahead"),
    ] {
        let rig = BrokerRig::new(|keys| {
            let keys = keys.clone();
            move |conn: &mut Conn| {
                let submit = conn.submit();
                let mut offer = Offer::new(&keys, &submit);
                offer.at = at;
                say(conn, &offer.line(&submit));
                conn.wait_for("\"type\":\"ack\"", Duration::from_secs(30));
            }
        });
        let (outcome, line) = rig.run(30);
        if accepted.is_empty() {
            assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() }, "at {at}: {line}");
        } else {
            assert_eq!(outcome, Outcome::Unavailable, "at {at}: {line}");
            assert!(exact_is(&line, &format!("approval-invalid:{accepted}")), "at {at}: {line}");
        }
    }
}

#[test]
fn an_approval_by_a_key_the_site_did_not_certify_or_certified_for_the_automatic_name_at_the_top_is_not_accepted() {
    // An approval by a key nobody certified, with a clearance that is good for it.
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            let mut offer = Offer::new(&keys, &submit);
            offer.approval = sign_approval(&Signer::plain(&keys.uncertified), submit.request()).unwrap();
            offer.names = offer.approval.clone();
            say(conn, &offer.line(&submit));
            conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "approval-invalid:"), "{line}");
    assert!(rig.service.actions.performed.lock().unwrap().is_empty());
}

#[test]
fn an_approved_answer_without_both_clearance_members_is_unavailable_and_acknowledged() {
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            let approval = Offer::new(&keys, &submit).approval;
            let encoded = base64::engine::general_purpose::STANDARD.encode(approval);
            say(conn, &raw(&submit, &format!("\"result\":\"approved\",\"approval\":\"{encoded}\"")));
            conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_is(&line, "approval-invalid:clearance-missing"), "{line}");
    assert_eq!((rig.broker.connections(), rig.broker.count_soon("ack", 1)), (1, 1));
}

// ---------------------------------------------------------------------------
// What else the broker answers
// ---------------------------------------------------------------------------

#[test]
fn the_brokers_own_answers_map_to_what_an_agent_is_told_and_the_exact_reason_is_the_logs() {
    for (tail, class, exact) in [
        (DECLINED, "declined", "declined"),
        ("\"result\":\"expired\",\"by\":\"broker\"", "expired", "expired-by-broker"),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"not-entitled\"",
            "refused/not-allowed",
            "broker:not-entitled",
        ),
        ("\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"not-ready\"", "unavailable", "broker:not-ready"),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"directory-stale\"",
            "unavailable",
            "broker:directory-stale",
        ),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"too-many-waiting\"",
            "refused/try-later",
            "broker:too-many-waiting",
        ),
        ("\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"never-heard-of-it\"", "", "broker:unknown"),
        ("\"result\":\"refused\",\"by\":\"pledge\",\"reason\":\"ceiling\"", "refused/not-allowed", "pledge:ceiling"),
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let submit = conn.submit();
                say(conn, &raw(&submit, tail));
                conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
            }
        });
        let (outcome, line) = rig.run(30);
        assert!(exact_is(&line, exact), "{tail}: {line}");
        if !class.is_empty() {
            let told =
                outcome.reason().map_or_else(|| outcome.word().to_string(), |r| format!("{}/{r}", outcome.word()));
            assert_eq!(told, class, "{tail}");
        }
        assert_eq!(
            (rig.broker.connections(), rig.broker.count_soon("ack", 1)),
            (1, 1),
            "{tail}: acknowledged, no retry"
        );
    }
}

#[test]
fn an_answer_with_a_result_nobody_knows_is_no_answer_and_an_answer_for_another_request_is_ignored() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            say(conn, &raw(&submit, "\"result\":\"maybe\""));
            say(
                conn,
                b"{\"schema_version\":1,\"type\":\"answer\",\"request\":\"sha256:0000000000000000000000000000000000000000000000000000000000000000\",\"result\":\"declined\"}\n",
            );
            conn.pong_for(Duration::from_millis(300));
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"", Duration::from_secs(5));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.count_soon("ack", 1), 1, "acknowledged once, for the answer that was one");
    assert!(line.contains("exact=declined"), "{line}");
}

// ---------------------------------------------------------------------------
// The broker's errors
// ---------------------------------------------------------------------------

#[test]
fn the_brokers_error_codes_end_the_call_as_the_designer_settled_and_an_unknown_one_is_never_echoed() {
    for code in [
        "malformed-line",
        "line-too-long",
        "unsupported-version",
        "unknown-type",
        "too-many-open",
        "signin",
        "blocked",
        "superseded",
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let _ = conn.submit();
                say(conn, &error(code));
                conn.read(Duration::from_millis(200));
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{code}");
        assert!(exact_is(&line, &format!("no-route:broker-error-{code}")), "{code}: {line}");
        assert_eq!(rig.broker.connections(), 1, "{code}: no retry");
    }
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("something-new-and-<script>"));
            conn.read(Duration::from_millis(200));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable);
    // The line is not valid (a code is lower-case words): that is the line's fault, said as one; nothing is echoed.
    assert!(!line.contains("script"), "{line}");
    assert!(exact_is(&line, "no-route:broker-line") || exact_is(&line, "no-route:broker-error-unknown"), "{line}");
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("something-new"));
            conn.read(Duration::from_millis(200));
        }
    });
    let (_, line) = rig.run(30);
    assert!(exact_is(&line, "no-route:broker-error-unknown"), "{line}");
}

#[test]
fn busy_on_the_first_attempt_is_try_later_at_once_and_on_a_later_one_a_pause_and_another_attempt() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("busy"));
            conn.read(Duration::from_millis(200));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!((outcome.word(), outcome.reason()), ("refused", Some("try-later")), "{line}");
    assert!(exact_is(&line, "broker-busy"), "{line}");
    assert_eq!(rig.broker.connections(), 1);

    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            match conn.index {
                0 => say(conn, &error("timeout")),
                1 => say(conn, &error("busy")),
                _ => say(conn, &raw(&submit, DECLINED)),
            }
            conn.wait_for("\"type\":\"ack\"", Duration::from_millis(500));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 3);
}

#[test]
fn a_line_that_does_not_parse_is_answered_with_an_error_and_ends_the_call_with_no_retry() {
    for garbage in [
        "not json at all\n",
        "{\"schema_version\":1,\"type\":\"hello\"}\n",
        "{\"schema_version\":1,\"type\":\"pong\",\"extra\":1}\n",
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let _ = conn.submit();
                say(conn, garbage.as_bytes());
                conn.wait_for("\"type\":\"error\"", Duration::from_secs(2));
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{garbage}");
        assert!(exact_is(&line, "no-route:broker-line"), "{garbage}: {line}");
        assert_eq!(rig.broker.count_soon("error", 1), 1, "{garbage}: the service said malformed-line");
        assert!(rig.broker.lines(0).iter().any(|l| l.contains("malformed-line")), "{garbage}");
        assert_eq!(rig.broker.connections(), 1, "{garbage}");
    }
}

// ---------------------------------------------------------------------------
// Keeping the connection, and losing it
// ---------------------------------------------------------------------------

#[test]
fn a_cut_connection_submits_the_same_bytes_again_and_the_answer_to_the_second_is_the_calls() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            if conn.index == 0 {
                return; // closed with no word, the request unanswered
            }
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"", Duration::from_secs(2));
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 2);
    let first = rig.broker.lines(0);
    let second = rig.broker.lines(1);
    assert_eq!(first[0], second[0], "the very same submit line, byte for byte");
    assert_eq!(rig.broker.count("cancel"), 0, "a broken connection is not a cancel");
}

#[test]
fn the_service_pings_while_it_waits_and_a_broker_that_pongs_is_never_cut() {
    let rig = BrokerRig::timed(
        |_| {
            move |conn: &mut Conn| {
                let submit = conn.submit();
                // Longer than the silence: only the pongs keep the connection.
                conn.pong_for(SHORT.silence + Duration::from_millis(500));
                say(conn, &raw(&submit, DECLINED));
                conn.wait_for("\"type\":\"ack\"", Duration::from_secs(2));
            }
        },
        SHORT,
    );
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 1, "pongs counted as hearing from the broker");
    assert!(rig.broker.count("ping") >= 5, "a ping every {:?}: {}", SHORT.ping, rig.broker.count("ping"));
}

#[test]
fn silence_closes_the_connection_and_the_same_bytes_are_submitted_again() {
    let rig = BrokerRig::timed(
        |_| {
            move |conn: &mut Conn| {
                let submit = conn.submit();
                if conn.index == 0 {
                    // Says nothing at all: no pong, no answer, until the service gives up on this connection.
                    while !matches!(conn.read(Duration::from_millis(50)), Got::Closed) {}
                    return;
                }
                say(conn, &raw(&submit, DECLINED));
                conn.wait_for("\"type\":\"ack\"", Duration::from_secs(2));
            }
        },
        SHORT,
    );
    let started = Instant::now();
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert!(started.elapsed() >= SHORT.silence, "not before the silence: {:?}", started.elapsed());
    assert_eq!(rig.broker.connections(), 2);
    assert_eq!(rig.broker.lines(0)[0], rig.broker.lines(1)[0], "the same bytes");
}

#[test]
fn a_broker_that_only_pongs_until_the_deadline_ends_the_call_expired_at_it() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            conn.pong_for(Duration::from_secs(6));
        }
    });
    // The site's clock is frozen, so the deadline (2 s after it) passes only when the test moves the clock past it: no race
    // between the call's start and a real second.
    let (outcome, line) = std::thread::scope(|scope| {
        scope.spawn(|| {
            let started = Instant::now();
            while rig.broker.count("submit") == 0 {
                assert!(started.elapsed() < Duration::from_secs(30), "the submit never arrived");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(300));
            rig.keys.clock.fetch_add(10, Ordering::SeqCst);
        });
        rig.run(2)
    });
    assert_eq!(outcome.word(), "expired", "{line}");
    assert!(exact_is(&line, "deadline"), "{line}");
    assert_eq!(rig.broker.connections(), 1);
}

#[test]
fn cancel_on_a_live_connection_is_sent_and_the_connection_closed() {
    let cancel = AtomicBool::new(false);
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            conn.wait_for("\"type\":\"cancel\"", Duration::from_secs(5));
        }
    });
    let call = signed_call(&rig.pki, "do it", &[], "demo", 30);
    let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
    let handled = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| rig.service.handle(&tool, &cancel));
        let started = Instant::now();
        while rig.broker.count("submit") == 0 {
            assert!(started.elapsed() < Duration::from_secs(10), "the submit never arrived");
            std::thread::sleep(Duration::from_millis(5));
        }
        cancel.store(true, Ordering::SeqCst);
        waiting.join().unwrap()
    });
    assert!(matches!(handled, Handled::Cancelled), "{handled:?}");
    let started = Instant::now();
    while rig.broker.count("cancel") == 0 && started.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(rig.broker.count_soon("cancel", 1), 1);
}

#[test]
fn a_broker_that_cannot_be_reached_is_tried_for_the_window_and_then_unavailable_with_the_reason() {
    // No server is listening: the socket does not exist.
    let tls = Tls::new("broker.test");
    let rig = BrokerRig::with(|_| |_: &mut Conn| {}, &tls.root_pem, tls.server.clone(), TIMING, "broker.test");
    std::fs::remove_file(&rig.broker.socket).unwrap();
    let started = Instant::now();
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "no-route:broker-connect:connect:"), "{line}");
    assert!(started.elapsed() >= TIMING.window, "tried for the whole window: {:?}", started.elapsed());
    // Not much longer: a generous bound, since a loaded machine oversleeps (the lower bound is the exact one).
    assert!(started.elapsed() < TIMING.window + Duration::from_secs(30), "and not for ever");
}

#[test]
fn a_certificate_that_is_not_the_roots_or_not_for_the_name_is_refused_and_nothing_is_submitted() {
    // The broker presents a certificate of another CA.
    let (ours, theirs) = (Tls::new("broker.test"), Tls::new("broker.test"));
    let rig = BrokerRig::with(
        |_| {
            |c: &mut Conn| {
                let _ = c.read(Duration::from_millis(300));
            }
        },
        &ours.root_pem,
        theirs.server,
        TIMING,
        "broker.test",
    );
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "no-route:broker-connect:tls:certificate"), "{line}");
    assert_eq!(rig.broker.count("submit"), 0, "nothing of the request went to a broker that could not prove itself");
    // The right CA, a certificate for another name.
    let other = Tls::new("someone-else.test");
    let rig = BrokerRig::with(
        |_| {
            |c: &mut Conn| {
                let _ = c.read(Duration::from_millis(300));
            }
        },
        &other.root_pem,
        other.server,
        TIMING,
        "broker.test",
    );
    let (_, line) = rig.run(30);
    assert!(exact_starts(&line, "no-route:broker-connect:tls:certificate"), "{line}");
    assert_eq!(rig.broker.count("submit"), 0);
}

// ---------------------------------------------------------------------------
// TCP: only where a port can be bound
// ---------------------------------------------------------------------------

#[test]
fn the_real_tcp_path_resolves_connects_and_verifies_the_name() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(e) => {
            assert!(
                std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
                "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
            );
            eprintln!("SKIPPED: no TCP port can be bound here ({e})");
            return;
        }
    };
    let port = listener.local_addr().unwrap().port();
    let tls = Tls::new("broker.test");
    let pki = Pki::new();
    // Made once: a second `Keys::new` in the same directory would ask `ssh-keygen` to overwrite the CA's key.
    let keys = Keys::new(pki.dir.path());
    let server = tls.server.clone();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let Ok(conn) = rustls::ServerConnection::new(server) else { return };
        let mut tls = rustls::StreamOwned::new(conn, stream);
        let mut lines = LineBuffer::new();
        let mut chunk = [0_u8; 4096];
        let submit = loop {
            if let Ok(Some(line)) = lines.next_line() {
                break line;
            }
            match tls.read(&mut chunk) {
                Ok(n) if n > 0 => lines.push(&chunk[..n]),
                _ => return,
            }
        };
        let Ok(FromService::Exchange(message)) = FromService::parse(&submit) else { return };
        let Message::Submit(submit) = *message else { return };
        let _ = tls.write_all(&raw(&submit, DECLINED));
        let _ = tls.flush();
        let _ = tls.read(&mut chunk);
    });
    let settings = Settings::broker(BrokerParts {
        host: HOST.into(),
        service_key: pki.service.clone(),
        used_dir: pki.dir.path().join("used"),
        max_waiting: 4,
        address: format!("localhost:{port}"),
        server_name: Some("broker.test".into()),
        tls_root: tls.root_pem.clone(),
        site_ca: keys.site_ca_line.clone(),
    })
    .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    let service =
        Service::open(&settings, Demo::new(), Box::new(move |line| sink.lock().unwrap().push(line.to_string())))
            .unwrap();
    let call = signed_call(&pki, "do it", &[], "demo", 30);
    let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
    match service.handle(&tool, &AtomicBool::new(false)) {
        Handled::Outcome { outcome, .. } => assert_eq!(outcome, Outcome::Declined, "{:?}", log.lock().unwrap()),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------
// What pledge needs of the same TLS client: the binding for its sign-in
// ---------------------------------------------------------------------------

#[test]
fn both_ends_of_one_connection_export_the_same_32_bytes_and_two_connections_export_different_ones() {
    use crate::broker_tls::{TlsLines, Wire, client_config};
    let tls = Tls::new("broker.test");
    let exported = Arc::new(Mutex::new(Vec::new()));
    let sink = exported.clone();
    let broker = Scripted::start(
        tls.server.clone(),
        Arc::new(move |conn: &mut Conn| {
            // Reading drives the handshake; the client sends a line once it is through.
            if matches!(conn.read(Duration::from_secs(5)), Got::Line(_)) {
                sink.lock().unwrap().push(conn.binding());
            }
        }),
    );
    let config = client_config(&tls.root_pem).unwrap();
    let mut client_side = Vec::new();
    for _ in 0..2 {
        let wire: Box<dyn Wire> = Box::new(UnixStream::connect(&broker.socket).unwrap());
        let mut lines = TlsLines::connect(config.clone(), "broker.test", wire, Duration::from_secs(5)).unwrap();
        client_side.push(lines.export_binding().unwrap());
        lines.write_line(b"x\n", Duration::from_secs(5)).unwrap();
        let started = Instant::now();
        while exported.lock().unwrap().len() < client_side.len() {
            assert!(started.elapsed() < Duration::from_secs(5), "the broker's side never exported");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    let server_side = exported.lock().unwrap().clone();
    assert_eq!(client_side, server_side, "one connection, one value at both ends");
    assert_ne!(client_side[0], client_side[1], "two connections, two values");
    assert_ne!(client_side[0], [0_u8; 32], "and it is not nothing");
}
