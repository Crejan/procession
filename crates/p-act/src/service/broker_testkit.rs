//! A **scripted broker** for the tests of a service's side of the broker transport, in `p-act` and in the crates of services
//! that use it (feature `broker-test-support`; not for a release, not part of the API: `doc(hidden)`).
//!
//! A TLS 1.3 server (`rustls`, a test CA made by `rcgen`) on a Unix socket that says what each test tells it to, so that what a
//! real broker does not produce on demand can be produced: silence, a cut connection, a `pong` and nothing else, a wrong, stale or
//! misdirected clearance, a code nobody knows. And the site around it: its CA, a person's approval keys certified by it, the
//! broker's key certified as `broker`, and **one frozen clock** that the broker dates a clearance by and the service reads
//! (`Service::with_clock`), so that a boundary of the 60 seconds is exact on any machine.
//!
//! What it needs: `ssh-keygen` (the keys and the signatures are real), and a directory where Unix sockets can be bound
//! (`/tmp/claude` if it exists, else the system's temporary directory). Every directory it makes is new, and removed when what
//! made it is dropped. TCP is not used: the TCP path of the transport is not what this exercises.
//!
//! ```ignore
//! let site = Site::new("jan");
//! let broker = ScriptedBroker::start({
//!     let site = site.clone();
//!     move |conn: &mut Conn| {
//!         let submit = conn.submit();
//!         conn.send(&Offer::new(&site, &submit).line(&submit)); // approved, with a good clearance
//!         conn.wait_for("\"type\":\"ack\"");
//!     }
//! });
//! // Build the service with `Settings::broker` and `broker.root_pem()` as its `tls_root`, then
//! //   service.with_broker_link(BrokerLink::with_connector(broker_settings, broker.connector(), Timing { .. })?)
//! //          .with_clock(site.service_clock())
//! ```

use std::io::{Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair};
use rustls::pki_types::pem::PemObject as _;
use rustls::pki_types::{CertificateDer, PrivateKeyDer};

use crate::broker::{FromService, ToService};
use crate::broker_tls::Wire;
use crate::clearance::{Clearance, approval_hash};
use crate::exchange::{
    Answer, Approved as ApprovedAnswer, ClearanceAnswer, ClearancePolicy, LineBuffer, Message, Outcome, Submit,
};
use crate::sign::{Signer, sign_approval, sign_clearance};
use crate::testing::HANG_GUARD;
use crate::{DocumentHash, Timestamp};

static COUNTER: AtomicU64 = AtomicU64::new(1);

/// Where sockets and keys go: `/tmp/claude` if it is there (the sandbox's one place for sockets), else the temporary directory.
fn base_dir() -> PathBuf {
    if Path::new("/tmp/claude").is_dir() { PathBuf::from("/tmp/claude") } else { std::env::temp_dir() }
}

/// A new directory, removed with the value.
fn new_dir(prefix: &str) -> tempfile::TempDir {
    let name = format!("{prefix}{}-{}-", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
    tempfile::Builder::new().prefix(&name).tempdir_in(base_dir()).expect("a directory can be made here")
}

fn keygen(args: &[&str]) {
    let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("these tests need ssh-keygen");
    assert!(out.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn key(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path.to_str().expect("a path")]);
    path
}

// ---------------------------------------------------------------------------
// The scripted broker
// ---------------------------------------------------------------------------

/// A test CA and a server certificate for one DNS name: what the broker presents, and what the service trusts.
pub struct TestTls {
    root_pem: String,
    server: Arc<rustls::ServerConfig>,
}

impl TestTls {
    /// A test CA and a server certificate for the DNS name `name`.
    #[must_use]
    pub fn new(name: &str) -> TestTls {
        let ca_key = KeyPair::generate().expect("a key");
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("params");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let ca = ca_params.self_signed(&ca_key).expect("a root");
        let server_key = KeyPair::generate().expect("a key");
        let params = CertificateParams::new(vec![name.to_owned()]).expect("params");
        let server = params.signed_by(&server_key, &Issuer::new(ca_params, &ca_key)).expect("a certificate");
        let chain: Vec<CertificateDer<'static>> =
            CertificateDer::pem_slice_iter(server.pem().as_bytes()).collect::<Result<_, _>>().expect("a chain");
        let key = PrivateKeyDer::from_pem_slice(server_key.serialize_pem().as_bytes()).expect("a key");
        let config = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .expect("TLS 1.3")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("a server configuration");
        TestTls { root_pem: ca.pem(), server: Arc::new(config) }
    }

    /// The root, PEM: what a service trusts (`tls_root`).
    #[must_use]
    pub fn root_pem(&self) -> &str {
        &self.root_pem
    }

    /// The server's configuration, to hand to [`ScriptedBroker::start_with`].
    #[must_use]
    pub fn server(&self) -> Arc<rustls::ServerConfig> {
        Arc::clone(&self.server)
    }
}

/// What one read on a scripted connection came to.
pub enum Got {
    Line(String),
    Quiet,
    Closed,
}

/// What the service sent, line by line with the connection it came on, and a bell for whoever waits for more.
#[derive(Default)]
struct Seen {
    lines: Mutex<Vec<(usize, String)>>,
    more: Condvar,
}

/// One connection, seen from the broker's end. A script gets it to read the service's lines and to answer.
pub struct Conn {
    tls: rustls::StreamOwned<rustls::ServerConnection, UnixStream>,
    lines: LineBuffer,
    /// How many connections came before this one.
    pub index: usize,
    seen: Arc<Seen>,
}

impl Conn {
    /// The next line from the service, waiting at most about `wait` (every line read is recorded for [`ScriptedBroker::lines`]).
    pub fn read(&mut self, wait: Duration) -> Got {
        loop {
            if let Ok(Some(line)) = self.lines.next_line() {
                let line = String::from_utf8_lossy(&line).into_owned();
                self.seen.lines.lock().expect("lines").push((self.index, line.clone()));
                self.seen.more.notify_all();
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
    ///
    /// # Panics
    /// If it is not one, or none comes.
    pub fn submit(&mut self) -> Submit {
        let Got::Line(line) = self.read(HANG_GUARD) else { panic!("no submit") };
        match FromService::parse(line.as_bytes()) {
            Ok(FromService::Exchange(message)) => match *message {
                Message::Submit(submit) => submit,
                other => panic!("the first line is not a submit: {other:?}"),
            },
            other => panic!("the first line is not a submit: {other:?}"),
        }
    }

    /// What the broker's side exports from this connection: the label, the (no) context and the length that [`crate::broker`]
    /// names, as `p-age` derives it.
    ///
    /// # Panics
    /// Before the handshake is complete.
    #[must_use]
    pub fn binding(&self) -> [u8; crate::broker::TLS_EXPORTER_LENGTH] {
        let mut out = [0_u8; crate::broker::TLS_EXPORTER_LENGTH];
        self.tls
            .conn
            .export_keying_material(&mut out, crate::broker::TLS_EXPORTER_LABEL, crate::broker::TLS_EXPORTER_CONTEXT)
            .expect("the handshake is complete");
        out
    }

    /// Writes `bytes` (a line with its `\n`, or several); a failed write is ignored (the peer may be gone).
    pub fn send(&mut self, bytes: &[u8]) {
        let _ = self.tls.write_all(bytes);
        let _ = self.tls.flush();
    }

    /// Answers every `ping` with a `pong` until the service closes the connection.
    ///
    /// # Panics
    /// If the service neither sends nor closes (the hang guard).
    pub fn pong_until_closed(&mut self) {
        loop {
            match self.read(HANG_GUARD) {
                Got::Line(line) if line.contains("\"type\":\"ping\"") => self.pong(),
                Got::Line(_) => {}
                Got::Quiet => panic!("the service said nothing and did not close"),
                Got::Closed => return,
            }
        }
    }

    /// Sends one `pong`.
    pub fn pong(&mut self) {
        self.send(b"{\"schema_version\":1,\"type\":\"pong\"}\n");
    }

    /// Reads until a line containing `needle` arrives (`true`) or the connection ends (`false`).
    ///
    /// # Panics
    /// If neither happens (the hang guard).
    pub fn wait_for(&mut self, needle: &str) -> bool {
        loop {
            match self.read(HANG_GUARD) {
                Got::Line(line) if line.contains(needle) => return true,
                Got::Closed => return false,
                Got::Line(_) => {}
                Got::Quiet => panic!("no line with {needle}, and the connection stayed open"),
            }
        }
    }

    /// Holds the connection open until the service closes it: a script that has said what it has to say must not be the
    /// one to end the connection while the service is still reading.
    ///
    /// # Panics
    /// If it does not close (the hang guard).
    pub fn until_closed(&mut self) {
        loop {
            match self.read(HANG_GUARD) {
                Got::Closed => return,
                Got::Line(_) => {}
                Got::Quiet => panic!("the service did not close the connection"),
            }
        }
    }
}

/// What a scripted broker does with each connection.
pub type Script = Arc<dyn Fn(&mut Conn) + Send + Sync>;

/// The broker: a TLS 1.3 server on a Unix socket that runs a script on every connection. Its directory is removed when it is
/// dropped, and it stops accepting.
pub struct ScriptedBroker {
    dir: tempfile::TempDir,
    socket: PathBuf,
    root_pem: String,
    stop: Arc<AtomicBool>,
    seen: Arc<Seen>,
    connections: Arc<AtomicUsize>,
}

impl ScriptedBroker {
    /// A broker with a certificate for `broker.test` of a root of its own ([`ScriptedBroker::root_pem`]).
    #[must_use]
    pub fn start(script: impl Fn(&mut Conn) + Send + Sync + 'static) -> ScriptedBroker {
        let tls = TestTls::new("broker.test");
        ScriptedBroker::start_with(tls.server(), tls.root_pem().to_owned(), script)
    }

    /// A broker presenting `server`; `root_pem` is what [`ScriptedBroker::root_pem`] says (a test that has the service trust
    /// another root, or a certificate for another name, builds its own [`TestTls`]).
    ///
    /// # Panics
    /// If a socket cannot be bound here.
    #[must_use]
    pub fn start_with(
        server: Arc<rustls::ServerConfig>,
        root_pem: String,
        script: impl Fn(&mut Conn) + Send + Sync + 'static,
    ) -> ScriptedBroker {
        let script: Script = Arc::new(script);
        let dir = new_dir("pb");
        let socket = dir.path().join("broker.sock");
        let listener = UnixListener::bind(&socket).expect("a socket can be bound here");
        listener.set_nonblocking(true).expect("non-blocking");
        let (stop, seen, connections) =
            (Arc::new(AtomicBool::new(false)), Arc::new(Seen::default()), Arc::new(AtomicUsize::new(0)));
        let (st, sn, cn) = (Arc::clone(&stop), Arc::clone(&seen), Arc::clone(&connections));
        std::thread::spawn(move || {
            while !st.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let index = cn.fetch_add(1, Ordering::SeqCst);
                        let (server, script, seen) = (Arc::clone(&server), Arc::clone(&script), Arc::clone(&sn));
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
        ScriptedBroker { dir, socket, root_pem, stop, seen, connections }
    }

    /// The socket the broker listens on.
    #[must_use]
    pub fn socket(&self) -> &Path {
        &self.socket
    }

    /// The root the service is to trust as `tls_root` (the one the certificate of [`ScriptedBroker::start`] is made by).
    #[must_use]
    pub fn root_pem(&self) -> &str {
        &self.root_pem
    }

    /// How to open a connection to it, for `BrokerLink::with_connector`: dials the socket (the address of the settings is not
    /// used; the name checked is the settings' `server_name`).
    #[must_use]
    pub fn connector(&self) -> Box<dyn Fn() -> std::io::Result<Box<dyn Wire>> + Send + Sync> {
        let socket = self.socket.clone();
        Box::new(move || UnixStream::connect(&socket).map(|stream| Box::new(stream) as Box<dyn Wire>))
    }

    /// How many connections have come.
    #[must_use]
    pub fn connections(&self) -> usize {
        self.connections.load(Ordering::SeqCst)
    }

    /// What the service sent on connection `index`, line by line.
    #[must_use]
    pub fn lines(&self, index: usize) -> Vec<String> {
        self.seen().into_iter().filter(|(i, _)| *i == index).map(|(_, l)| l).collect()
    }

    /// Every line the service sent, with the connection it came on.
    #[must_use]
    pub fn seen(&self) -> Vec<(usize, String)> {
        self.seen.lines.lock().expect("lines").clone()
    }

    /// How many lines of this `type` the service sent, on any connection.
    #[must_use]
    pub fn count(&self, kind: &str) -> usize {
        of_kind(&self.seen.lines.lock().expect("lines"), kind)
    }

    /// As [`ScriptedBroker::count`] once there are at least `at_least`: the broker's thread reads what the service wrote a
    /// moment after the service has gone on.
    ///
    /// # Panics
    /// If they never come (the hang guard).
    #[must_use]
    pub fn count_soon(&self, kind: &str, at_least: usize) -> usize {
        let lines = self.seen.lines.lock().expect("lines");
        let (lines, waited) = self
            .seen
            .more
            .wait_timeout_while(lines, HANG_GUARD, |lines| of_kind(lines, kind) < at_least)
            .expect("lines");
        assert!(!waited.timed_out(), "the service never sent {at_least} line(s) of type {kind}");
        of_kind(&lines, kind)
    }
}

fn of_kind(lines: &[(usize, String)], kind: &str) -> usize {
    let needle = format!("\"type\":\"{kind}\"");
    lines.iter().filter(|(_, l)| l.contains(&needle)).count()
}

impl Drop for ScriptedBroker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        let _ = &self.dir; // removed with the value
    }
}

// ---------------------------------------------------------------------------
// The site: its CA, the person's approval keys, the broker's key, the clock
// ---------------------------------------------------------------------------

/// The site around the broker. `Clone` (the directory and the clock are shared): a script takes a clone.
#[derive(Clone)]
pub struct Site {
    _dir: Arc<tempfile::TempDir>,
    person: String,
    /// The person's confirmed approval key (private; its certificate is beside it as `<path>-cert.pub`).
    pub confirmed: PathBuf,
    /// The person's automatic approval key.
    pub automatic: PathBuf,
    /// The broker's key, certified as `broker`.
    pub broker: PathBuf,
    /// A key of the person that the site CA never certified.
    pub uncertified: PathBuf,
    site_ca_line: String,
    clock: Arc<AtomicI64>,
}

impl Site {
    /// A new site (its directory is removed when the last clone is dropped) for `person`: the site CA, the person's two
    /// approval keys certified as `<person>:confirmed` and `<person>:automatic`, the broker's key certified as `broker`, and a
    /// key nobody certified. The clock is frozen at the time of the call.
    ///
    /// # Panics
    /// If `ssh-keygen` is not there or fails.
    #[must_use]
    pub fn new(person: &str) -> Site {
        let dir = new_dir("site");
        let site_ca = key(dir.path(), "site-ca");
        let certified = |name: &str, principal: &str| {
            let path = key(dir.path(), name);
            keygen(&[
                "-q",
                "-s",
                site_ca.to_str().expect("a path"),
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
        let confirmed = certified("confirmed", &format!("{person}:confirmed"));
        let automatic = certified("automatic", &format!("{person}:automatic"));
        let broker = certified("broker-key", "broker");
        let uncertified = key(dir.path(), "uncertified");
        let site_ca_line =
            std::fs::read_to_string(dir.path().join("site-ca.pub")).expect("the CA's public key").trim().to_owned();
        Site {
            _dir: Arc::new(dir),
            person: person.to_owned(),
            confirmed,
            automatic,
            broker,
            uncertified,
            site_ca_line,
            clock: Arc::new(AtomicI64::new(Timestamp::now().expect("the time").unix())),
        }
    }

    /// The person the approval keys are for.
    #[must_use]
    pub fn person(&self) -> &str {
        &self.person
    }

    /// The site CA's public-key line: a service's `site_ca`.
    #[must_use]
    pub fn site_ca_line(&self) -> &str {
        &self.site_ca_line
    }

    /// What time it is for the site, in seconds: **the one clock** that the scripted broker dates a clearance by and the service
    /// reads ([`Site::service_clock`]). Frozen when the site was made; [`Site::advance`] moves it.
    #[must_use]
    pub fn now(&self) -> i64 {
        self.clock.load(Ordering::SeqCst)
    }

    /// Moves the clock on by `seconds`.
    pub fn advance(&self, seconds: i64) {
        self.clock.fetch_add(seconds, Ordering::SeqCst);
    }

    /// The same clock for `Service::with_clock`.
    #[must_use]
    pub fn service_clock(&self) -> crate::service::Clock {
        let clock = Arc::clone(&self.clock);
        Box::new(move || Timestamp::from_unix(clock.load(Ordering::SeqCst)).expect("a time"))
    }
}

/// What a scripted broker says for an `approved`: the defaults are a good approval by the person's confirmed key and a good,
/// fresh clearance by the broker's key over exactly that request and approval; a test changes one thing.
pub struct Offer {
    /// The site's time when the offer was made ([`Site::now`]).
    pub now: i64,
    /// The approval, the armoured signature.
    pub approval: String,
    /// Who signs the clearance.
    pub clearer: Signer,
    /// The clearance's time, in seconds from `now`.
    pub at: i64,
    /// The request the clearance names.
    pub request: DocumentHash,
    /// The approval the clearance names (the armoured signature it hashes).
    pub names: String,
}

impl Offer {
    /// The good offer for `submit`, approved by the person's confirmed key.
    ///
    /// # Panics
    /// If a signature cannot be made.
    #[must_use]
    pub fn new(site: &Site, submit: &Submit) -> Offer {
        Offer::signed_by(site, submit, &Signer::certified(&site.confirmed).expect("the confirmed key"))
    }

    /// The good offer, approved by the person's automatic key (`approval=automatic`).
    ///
    /// # Panics
    /// If a signature cannot be made.
    #[must_use]
    pub fn automatic(site: &Site, submit: &Submit) -> Offer {
        Offer::signed_by(site, submit, &Signer::certified(&site.automatic).expect("the automatic key"))
    }

    fn signed_by(site: &Site, submit: &Submit, approver: &Signer) -> Offer {
        let approval = sign_approval(approver, submit.request()).expect("an approval");
        Offer {
            now: site.now(),
            clearer: Signer::certified(&site.broker).expect("the broker's key"),
            at: 0,
            request: submit.hash(),
            names: approval.clone(),
            approval,
        }
    }

    /// The `answer` line (`approved`, with `approval`, `clearance` and `clearance_sig`), with its `\n`.
    ///
    /// # Panics
    /// If it cannot be made.
    #[must_use]
    pub fn line(&self, submit: &Submit) -> Vec<u8> {
        let at = Timestamp::from_unix(self.now + self.at).expect("a time");
        let clearance = Clearance::compose(self.request, approval_hash(&self.names), at).expect("a clearance");
        let sig = sign_clearance(&self.clearer, &clearance).expect("a signature");
        let approved =
            ApprovedAnswer::new(&self.approval, Some(ClearanceAnswer::new(clearance, &sig).expect("armoured")))
                .expect("armoured");
        let answer = Answer { request: submit.hash(), outcome: Outcome::Approved(approved) };
        ToService::Exchange(Box::new(Message::Answer(answer))).encode(ClearancePolicy::Required).expect("an answer")
    }
}

/// An `answer` line written by hand, for what the codec would not write: `tail` is the members after `request`, such as
/// `"result":"declined"`.
#[must_use]
pub fn raw_answer(submit: &Submit, tail: &str) -> Vec<u8> {
    format!("{{\"schema_version\":1,\"type\":\"answer\",\"request\":\"{}\",{tail}}}\n", submit.hash()).into_bytes()
}

/// An `error` line with `code`.
#[must_use]
pub fn error_line(code: &str) -> Vec<u8> {
    format!("{{\"schema_version\":1,\"type\":\"error\",\"error\":\"{code}\"}}\n").into_bytes()
}

/// The `tail` of a `declined` answer for [`raw_answer`].
pub const DECLINED: &str = "\"result\":\"declined\"";
