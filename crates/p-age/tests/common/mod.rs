//! A site in a temporary directory, with real keys made by `ssh-keygen`, a broker over it, and clients
//! that speak the connections' lines over in-memory streams. Nothing here touches anything outside the
//! directory and nothing prompts.

#![allow(dead_code)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::time::{Duration, SystemTime};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::broker::ConnectionDocument;
use p_act::exchange::{Answer, Approved, ClearancePolicy, Message, Outcome, Submit};
use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::sign::{Namespace, PublicKey, Signer, sign_call, sign_request, signature_to_base64};
use p_act::{Call, CallContent, CallId, Document, DocumentHash, Request, ServiceId, Timestamp};
use p_age::core::Settings;
use p_age::crypto::SshCrypto;
use p_age::log::MemoryLog;
use p_age::net::{Broker, Clock, Lines, Timeouts, serve_connection};
use p_age::testing::{BrokerSetup, PersonSpec, SiteBuilder, write_certificate};
use tempfile::TempDir;
use tokio::io::{AsyncWriteExt, DuplexStream, ReadHalf, WriteHalf, duplex};

pub const VALID: &str = "20200101Z:20990101Z";

/// The one ceiling on a wait in this crate's tests. It judges nothing: it only turns a wait that would never end into a
/// failure that names what was waited for.
pub const HANG_GUARD: Duration = Duration::from_secs(120);

/// `wait`, under the hang guard. The guard runs on a thread of its own: not on tokio's clock, which some tests pause, and
/// not as blocking work of the runtime, which would hold a paused clock still.
pub async fn guarded<T>(what: &str, wait: impl Future<Output = T>) -> T {
    let (done, finished) = mpsc::channel::<()>();
    let (hung, ceiling) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        if finished.recv_timeout(HANG_GUARD) == Err(mpsc::RecvTimeoutError::Timeout) {
            let _ = hung.send(());
        }
    });
    let value = tokio::select! {
        biased;
        value = wait => value,
        _ = ceiling => panic!("waited {HANG_GUARD:?} for {what}"),
    };
    drop(done);
    value
}

/// Look until `holds`: for a state that no message announces and that its writer makes visible in one step. The pause
/// between two looks is real and the task only yields, so a paused clock does not move meanwhile.
pub async fn until(what: &str, mut holds: impl AsyncFnMut() -> bool) {
    guarded(what, async {
        while !holds().await {
            std::thread::sleep(Duration::from_millis(1));
            tokio::task::yield_now().await;
        }
    })
    .await;
}

/// Run `work`, which blocks, on a thread of its own and wait for its end.
pub async fn on_thread<T: Send + 'static>(what: &str, work: impl FnOnce() -> T + Send + 'static) -> T {
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || tx.send(work()).ok());
    guarded(what, rx).await.unwrap_or_else(|_| panic!("{what}: the thread failed"))
}

/// Run a program to its end: its exit status and what it said. One that does not end under the hang guard is killed.
pub fn output(command: &mut Command) -> Output {
    let child = command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let child = child.unwrap_or_else(|e| panic!("{command:?}: {e}"));
    let pid = child.id().to_string();
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || tx.send(child.wait_with_output()));
    match rx.recv_timeout(HANG_GUARD) {
        Ok(out) => out.unwrap(),
        Err(_) => {
            let _ = Command::new("kill").args(["-KILL", &pid]).status();
            panic!("waited {HANG_GUARD:?} for the exit of {command:?}");
        }
    }
}

/// The connections' limits for a test whose subject is none of them: the broker waits as long as the test does.
pub fn patient() -> Timeouts {
    Timeouts {
        line: HANG_GUARD,
        first_line: HANG_GUARD,
        signin: HANG_GUARD,
        silence: HANG_GUARD,
        handshake: HANG_GUARD,
    }
}

/// `ssh-keygen -V` from `from` to `to` seconds around `now`.
fn span(now: i64, from: i64, to: i64) -> String {
    let at = |t: i64| Timestamp::from_unix(t).unwrap().to_string().replace(['-', ':', 'T'], "");
    format!("{}:{}", at(now + from), at(now + to))
}

/// Where the tests make their directories (a Unix socket is bound in one of them).
pub fn socket_base() -> PathBuf {
    p_age::testing::socket_dir()
}

pub struct Keys {
    pub dir: TempDir,
}

impl Keys {
    pub fn new() -> Keys {
        let dir = tempfile::Builder::new().tempdir_in(socket_base()).unwrap();
        std::fs::set_permissions(dir.path(), std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        Keys { dir }
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn keygen(&self, args: &[&str]) {
        // these tests need ssh-keygen
        let out = output(Command::new("ssh-keygen").args(args));
        assert!(out.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    }

    pub fn key(&self, name: &str) -> PathBuf {
        let path = self.path(name);
        self.keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path.to_str().unwrap()]);
        path
    }

    /// A key certified by `ca`, issued as pledge does (`-O clear`, then `options`); the private key's path.
    pub fn certified(&self, name: &str, ca: &Path, principals: &str, validity: &str, options: &[&str]) -> PathBuf {
        let key = self.key(name);
        let pub_file = format!("{}.pub", key.display());
        let mut args =
            vec!["-q", "-s", ca.to_str().unwrap(), "-I", name, "-n", principals, "-V", validity, "-O", "clear"];
        for o in options {
            args.extend(["-O", o]);
        }
        args.push(&pub_file);
        self.keygen(&args);
        key
    }

    pub fn public(&self, key: &Path) -> PublicKey {
        PublicKey::read(&PathBuf::from(format!("{}.pub", key.display()))).unwrap()
    }

    /// The `-cert.pub` line of a certified key.
    pub fn cert_line(&self, key: &Path) -> String {
        std::fs::read_to_string(format!("{}-cert.pub", key.display())).unwrap().trim_end().to_owned()
    }
}

/// A clock that starts at the real time (certificates are checked against the real one) and moves on request.
pub struct TestClock(AtomicI64);

impl TestClock {
    pub fn new() -> Arc<TestClock> {
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap().as_secs();
        Arc::new(TestClock(AtomicI64::new(i64::try_from(now).unwrap())))
    }

    pub fn unix(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }

    pub fn advance(&self, secs: i64) {
        self.0.fetch_add(secs, Ordering::SeqCst);
    }
}

impl Clock for TestClock {
    fn now(&self) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(self.unix()).unwrap())
    }
}

pub struct World {
    pub keys: Keys,
    pub site: p_age::site::Site,
    pub certs_dir: PathBuf,
    pub jan_automatic: PathBuf,
    pub eva_confirmed: PathBuf,
    pub eva_automatic: PathBuf,
    pub site_ca: PathBuf,
    pub broker_key: PathBuf,
    pub host_key: PathBuf,
    pub service: PathBuf,
    pub jan_connection: PathBuf,
    pub eva_connection: PathBuf,
    pub jan_delegation: PathBuf,
    pub eva_delegation: PathBuf,
    pub jan_confirmed: PathBuf,
    pub agent: PathBuf,
    pub clock: Arc<TestClock>,
    pub log: MemoryLog,
    pub broker: Arc<Broker>,
    pub state: PathBuf,
    /// The place of `tls_crl`'s file, for a world made with [`World::with_tls_crl`].
    pub tls_crl: PathBuf,
}

impl World {
    pub fn new() -> World {
        World::with(Settings::default(), patient())
    }

    pub fn with(settings: Settings, timeouts: Timeouts) -> World {
        World::with_crypto(settings, timeouts, |c| c)
    }

    /// A world whose broker started without a valid `directory.json`: nobody is active.
    pub fn without_directory() -> World {
        World::assemble(Settings::default(), patient(), |c| c, false, None)
    }

    /// A world whose broker has the setting `tls_crl`, its file holding `list` (a file that is not there if `None`).
    pub fn with_tls_crl(list: Option<&str>) -> World {
        World::assemble(Settings::default(), patient(), |c| c, true, Some(list))
    }

    /// Replace the file of `tls_crl` the way a site's writer does: by rename, so that it is another file.
    pub fn put_tls_crl(&self, text: &str) {
        let tmp = self.keys.path("tls-crl.new");
        std::fs::write(&tmp, text).unwrap();
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o644)).unwrap();
        std::fs::rename(&tmp, &self.tls_crl).unwrap();
    }

    /// As [`World::with`], the broker's signature work wrapped by `wrap` (a test that makes it slow).
    pub fn with_crypto(
        settings: Settings,
        timeouts: Timeouts,
        wrap: impl FnOnce(Arc<dyn p_age::crypto::Crypto>) -> Arc<dyn p_age::crypto::Crypto>,
    ) -> World {
        World::assemble(settings, timeouts, wrap, true, None)
    }

    fn assemble(
        settings: Settings,
        timeouts: Timeouts,
        wrap: impl FnOnce(Arc<dyn p_age::crypto::Crypto>) -> Arc<dyn p_age::crypto::Crypto>,
        directory: bool,
        tls_crl: Option<Option<&str>>,
    ) -> World {
        let keys = Keys::new();
        let clock = TestClock::new();
        let site_ca = keys.key("site-ca");
        let broker_key = keys.certified("broker", &site_ca, "broker", VALID, &[]);
        let host_key = keys.key("host");
        let service = keys.certified("service", &host_key, "probe@a.example", VALID, &[]);
        let (jan_connection, eva_connection) = (keys.key("jan-connection"), keys.key("eva-connection"));
        let (jan_delegation, eva_delegation) = (keys.key("jan-delegation"), keys.key("eva-delegation"));
        let jan_confirmed = keys.certified("jan-confirmed", &site_ca, "jan:confirmed", VALID, &[]);
        let validity = span(clock.unix(), -300, 8 * 3600);
        let agent = keys.certified("agent", &jan_delegation, "jan", &validity, &["extension:groups@procession=ops"]);
        // every approval key is certified by the approvals CA, issued as the signing step does (`-O clear`)
        let jan_automatic = keys.certified("jan-automatic", &site_ca, "jan:automatic", VALID, &[]);
        let eva_confirmed = keys.certified("eva-confirmed", &site_ca, "eva:confirmed", VALID, &[]);
        let eva_automatic = keys.certified("eva-automatic", &site_ca, "eva:automatic", VALID, &[]);
        let line = |k: &Path| keys.public(k).to_string();
        let site = if directory { SiteBuilder::new() } else { SiteBuilder::new().without_directory() }
            .person(
                PersonSpec::new("jan")
                    .keys(&line(&jan_confirmed), &line(&jan_automatic), &line(&jan_delegation), &line(&jan_connection))
                    .groups(&["ops"]),
            )
            .person(
                PersonSpec::new("eva")
                    .keys(&line(&eva_confirmed), &line(&eva_automatic), &line(&eva_delegation), &line(&eva_connection))
                    .groups(&["ops"]),
            )
            .host("a.example", &line(&host_key))
            .build()
            .unwrap();
        let state = keys.path("register.json");
        let certs_dir = keys.path("certificates");
        for (login, purpose, key) in [
            ("jan", "confirmed", &jan_confirmed),
            ("jan", "automatic", &jan_automatic),
            ("eva", "confirmed", &eva_confirmed),
            ("eva", "automatic", &eva_automatic),
        ] {
            write_certificate(&certs_dir, login, purpose, &keys.cert_line(key));
        }
        let tls_crl_path = keys.path("tls-crl.pem");
        let setup = BrokerSetup::new(site.clone(), &broker_key, keys.dir.path());
        let setup = match tls_crl {
            Some(initial) => {
                if let Some(text) = initial {
                    std::fs::write(&tls_crl_path, text).unwrap();
                    std::fs::set_permissions(&tls_crl_path, std::fs::Permissions::from_mode(0o644)).unwrap();
                }
                setup.tls_crl(&tls_crl_path)
            }
            None => setup,
        };
        let started = setup
            .certificates(keys.public(&site_ca), &certs_dir)
            .settings(settings)
            .timeouts(timeouts)
            .clock(clock.clone())
            .crypto(wrap(Arc::new(SshCrypto::new(&broker_key))))
            .start();
        let (log, broker) = (started.log, started.broker);
        World {
            keys,
            site,
            certs_dir,
            jan_automatic,
            eva_confirmed,
            eva_automatic,
            site_ca,
            broker_key,
            host_key,
            service,
            jan_connection,
            eva_connection,
            jan_delegation,
            eva_delegation,
            jan_confirmed,
            agent,
            clock,
            log,
            broker,
            state,
            tls_crl: tls_crl_path,
        }
    }

    pub fn ca(&self) -> PublicKey {
        self.keys.public(&self.site_ca)
    }

    /// A certificate's validity from `from` to `to` seconds from the world's clock, so that it ends where the test's
    /// clock says, however long ago the clock was started.
    pub fn validity(&self, from: i64, to: i64) -> String {
        span(self.clock.unix(), from, to)
    }

    /// The validity of a certificate just issued: from five minutes before the world's clock to eight hours after.
    pub fn recent(&self) -> String {
        self.validity(-300, 8 * 3600)
    }

    /// A signed call under the agent, due `due` seconds from now, number `n`.
    pub fn call(&self, n: u32, due: i64, agent: &Path) -> (Call, String) {
        let content = CallContent {
            id: CallId::parse(&format!("3f2b6c1e-8a57-4d0e-9b1a-5c2e7d9f{n:04x}")).unwrap(),
            deadline: Timestamp::from_unix(self.clock.unix() + due).unwrap(),
            service: ServiceId { host: "a.example".into(), name: "probe".into() },
            action: "rt procs".into(),
            params: vec![format!("pid={n}")],
            claim: None,
        };
        let call = Call::compose(&content).unwrap();
        let sig = sign_call(&Signer::certified(agent).unwrap(), &call).unwrap();
        (call, sig)
    }

    /// The `submit` a service would send for call `n`, signed by `service`.
    pub fn submit(&self, n: u32, due: i64) -> Submit {
        self.submit_with(n, due, &self.agent, &self.service)
    }

    pub fn submit_with(&self, n: u32, due: i64, agent: &Path, service: &Path) -> Submit {
        let (call, call_sig) = self.call(n, due, agent);
        let rating = Rating::new(Exposure::Internal, Damage::None, Disruption::None);
        let request = Request::compose(&call, &call_sig, rating, false).unwrap();
        let sig = sign_request(&Signer::certified(service).unwrap(), &request).unwrap();
        Submit::new(request, &sig).unwrap()
    }
}

pub fn submit_line(s: &Submit) -> Vec<u8> {
    Message::Submit(s.clone()).encode(ClearancePolicy::Refused).unwrap()
}

/// The line pledge answers with: approved by `approval`.
pub fn approval_line(hash: DocumentHash, approval: &str) -> Vec<u8> {
    let a = Answer { request: hash, outcome: Outcome::Approved(Approved::new(approval, None).unwrap()) };
    Message::Answer(a).encode(ClearancePolicy::Refused).unwrap()
}

pub fn answer_line(hash: DocumentHash, outcome: Outcome) -> Vec<u8> {
    Message::Answer(Answer { request: hash, outcome }).encode(ClearancePolicy::Refused).unwrap()
}

/// One end of a connection, with what a test needs to say and hear.
pub struct Client {
    pub lines: Lines<ReadHalf<DuplexStream>>,
    pub wr: WriteHalf<DuplexStream>,
}

impl Client {
    fn new(stream: DuplexStream) -> Client {
        let (rd, wr) = tokio::io::split(stream);
        Client { lines: Lines::new(rd, HANG_GUARD), wr }
    }

    pub async fn send(&mut self, line: &[u8]) {
        self.wr.write_all(line).await.unwrap();
        self.wr.flush().await.unwrap();
    }

    pub async fn send_json(&mut self, value: serde_json::Value) {
        let mut line = serde_json::to_vec(&value).unwrap();
        line.push(b'\n');
        self.send(&line).await;
    }

    /// The next line, or `None` when the peer closed.
    pub async fn recv_raw(&mut self) -> Option<Vec<u8>> {
        guarded("a line from the broker", self.lines.read(None)).await.unwrap_or(None)
    }

    pub async fn recv(&mut self) -> serde_json::Value {
        let line = self.recv_raw().await.expect("the peer closed");
        serde_json::from_slice(&line).unwrap()
    }

    /// The `type` of the next line.
    pub async fn recv_type(&mut self) -> String {
        self.recv().await["type"].as_str().unwrap().to_owned()
    }

    /// Nothing more is coming: the peer closed.
    pub async fn expect_closed(&mut self) {
        assert_eq!(self.recv_raw().await, None);
    }
}

pub fn open_service(w: &World) -> Client {
    open_service_on(&w.broker)
}

pub fn open_service_on(broker: &Arc<Broker>) -> Client {
    open_raw_on(broker, BINDING)
}

pub const BINDING: [u8; 32] = [7; 32];

/// A connection to the broker that has not said what it is.
pub fn open_raw_on(broker: &Arc<Broker>, binding: [u8; 32]) -> Client {
    let (a, b) = duplex(1 << 20);
    tokio::spawn(serve_connection(b, binding, Arc::clone(broker)));
    Client::new(a)
}

/// A pledge's connection: it has said `hello`; the challenge is next.
pub async fn open_pledge_on(broker: &Arc<Broker>, binding: [u8; 32]) -> Client {
    let mut c = open_raw_on(broker, binding);
    c.send_json(serde_json::json!({"schema_version":1,"type":"hello"})).await;
    c
}

pub async fn open_pledge(w: &World) -> Client {
    open_pledge_on(&w.broker, BINDING).await
}

/// A pledge's withdrawal of a delegation that nobody has: it changes nothing, logs nothing and is always answered.
pub fn nobodys_withdrawal() -> serde_json::Value {
    serde_json::json!({"schema_version":1,"type":"withdraw","delegation":NOBODYS})
}

const NOBODYS: &str = "SHA256:ZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZZ";

/// Nothing was queued for this pledge: the next line is the answer to a withdrawal made now. That answer takes the same
/// queue as everything the broker pushes (a `pong` does not: it is written as the `ping` is read), so what had been
/// queued before it would have come first.
pub async fn expect_nothing(pledge: &mut Client) {
    pledge.send_json(nobodys_withdrawal()).await;
    let next = pledge.recv().await;
    assert_eq!((next["type"].as_str(), next["delegation"].as_str()), (Some("withdrawn"), Some(NOBODYS)), "{next}");
}

/// The connection document for the nonce the broker sent (base64, 32 bytes) and the TLS binding.
pub fn connection_doc(person: &str, nonce_b64: &str, binding: [u8; 32]) -> ConnectionDocument {
    let nonce: [u8; 32] = STANDARD.decode(nonce_b64).unwrap().try_into().unwrap();
    ConnectionDocument::compose(person, &nonce, &binding).unwrap()
}

/// The sign-in message for `person`, signed with `key`, for the nonce and binding given.
pub fn signin_message(person: &str, key: &Path, nonce: &str, binding: [u8; 32]) -> serde_json::Value {
    let doc = connection_doc(person, nonce, binding);
    let sig = doc.sign(&Signer::plain(key)).unwrap();
    serde_json::json!({"schema_version":1,"type":"signin","doc":STANDARD.encode(doc.as_bytes()),"doc_sig":signature_to_base64(&sig)})
}

impl Client {
    /// Read the challenge, sign in as `person` with `key`; the nonce.
    pub async fn sign_in(&mut self, person: &str, key: &Path) -> String {
        let challenge = self.recv().await;
        assert_eq!(challenge["type"], "challenge");
        let nonce = challenge["nonce"].as_str().unwrap().to_owned();
        self.send_json(signin_message(person, key, &nonce, BINDING)).await;
        nonce
    }

    /// Sign in and read through `ready` and the standing; the standing's document.
    pub async fn connect_as(&mut self, person: &str, key: &Path) -> serde_json::Value {
        self.sign_in(person, key).await;
        assert_eq!(self.recv_type().await, "ready");
        let notice = self.recv().await;
        assert_eq!(notice["type"], "notice");
        let doc = STANDARD.decode(notice["doc"].as_str().unwrap()).unwrap();
        serde_json::from_slice(&doc).unwrap()
    }
}

/// Verify a signature of the broker's over `doc`, in the way pledge does, with a plain `ssh-keygen`.
pub fn verify_as_broker(w: &World, namespace: Namespace, doc: &[u8], sig_b64: &str) -> bool {
    let dir = tempfile::tempdir().unwrap();
    let (allowed, sig) = (dir.path().join("allowed"), dir.path().join("sig"));
    std::fs::write(&allowed, format!("broker cert-authority,namespaces=\"{}\" {}\n", namespace.as_str(), w.ca()))
        .unwrap();
    std::fs::write(&sig, p_act::sign::signature_from_base64(sig_b64).unwrap()).unwrap();
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-f"])
        .arg(&allowed)
        .args(["-I", "broker", "-n", namespace.as_str(), "-s"])
        .arg(&sig)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), doc).unwrap();
    child.wait().unwrap().success()
}

pub fn hash_of(s: &Submit) -> DocumentHash {
    s.request().hash()
}

/// Sign `data` in a namespace of the test's choosing, as another document type would.
pub fn raw_sign(key: &Path, namespace: Namespace, data: &[u8]) -> String {
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "sign", "-n", namespace.as_str(), "-f"])
        .arg(key)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    std::io::Write::write_all(&mut child.stdin.take().unwrap(), data).unwrap();
    String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap()
}

/// The fingerprint of a key file's public key, as `ssh-keygen -l` prints it.
pub fn fingerprint(w: &World, key: &Path) -> String {
    w.keys.public(key).fingerprint().to_string()
}

/// The identifier of the agent's delegation.
pub fn agent_fingerprint(w: &World) -> String {
    p_act::sign::agent_certificate(&w.keys.cert_line(&w.agent)).unwrap().delegation.to_string()
}

/// A configuration file that names the world's state directory, for the verbs (which find the socket by it).
pub fn config_file(w: &World) -> PathBuf {
    let dir = w.keys.dir.path().display();
    let text = format!(
        r#"{{"site":"{dir}/site.json","listen":["127.0.0.1:0"],"tls_cert":"{dir}/c.pem","tls_key":"{dir}/k.pem","broker_key":"{dir}/broker","state_dir":"{dir}","site_ca":"{dir}/site-ca.pub","log":"{dir}/log.jsonl"}}"#
    );
    // In the world's own directory: it is removed with the world, also when the test fails.
    let path = w.keys.path("page-config.json");
    std::fs::write(&path, text).unwrap();
    std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
    path
}

/// Bind the administrator's socket in the world's state directory and serve it; the socket's path.
pub fn serve_admin(w: &World) -> PathBuf {
    let listener = p_age::admin::bind(w.keys.dir.path()).unwrap();
    tokio::spawn(p_age::admin::serve(listener, Arc::clone(&w.broker)));
    p_age::admin::socket_path(w.keys.dir.path())
}

/// Run `page <args> --config <config>` as the verbs run: its exit code, what it printed and what it said.
pub async fn page(config: &Path, args: &[&str]) -> (i32, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_page"));
    command.args(args).arg("--config").arg(config);
    tokio::task::spawn_blocking(move || {
        let out = output(&mut command);
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).trim_end().to_owned(),
            String::from_utf8_lossy(&out.stderr).trim_end().to_owned(),
        )
    })
    .await
    .unwrap()
}

/// A gate in the broker's signature work: the check of a request or of a service's entry stands there until the test
/// opens it. Dropping the gate opens it, so a test that fails leaves nothing standing.
pub struct Gate {
    entered: tokio::sync::mpsc::UnboundedReceiver<()>,
    open: Arc<(Mutex<bool>, Condvar)>,
}

impl Gate {
    /// A check has reached the gate.
    pub async fn entered(&mut self) {
        guarded("a check to reach the gate", self.entered.recv()).await.expect("the broker's signature work");
    }

    pub fn open(&self) {
        *self.open.0.lock().unwrap() = true;
        self.open.1.notify_all();
    }
}

impl Drop for Gate {
    fn drop(&mut self) {
        self.open();
    }
}

/// What wraps the broker's signature work for [`World::with_crypto`] in a [`Gate`], and the gate.
pub fn gated() -> (impl FnOnce(Arc<dyn p_age::crypto::Crypto>) -> Arc<dyn p_age::crypto::Crypto>, Gate) {
    let (tx, entered) = tokio::sync::mpsc::unbounded_channel();
    let open: Arc<(Mutex<bool>, Condvar)> = Arc::default();
    let gate = Gate { entered, open: Arc::clone(&open) };
    let wrap = move |inner| Arc::new(GatedCrypto { inner, entered: tx, open }) as Arc<dyn p_age::crypto::Crypto>;
    (wrap, gate)
}

struct GatedCrypto {
    inner: Arc<dyn p_age::crypto::Crypto>,
    entered: tokio::sync::mpsc::UnboundedSender<()>,
    open: Arc<(Mutex<bool>, Condvar)>,
}

impl GatedCrypto {
    fn pass(&self) {
        let _ = self.entered.send(());
        let (open, moved) = &*self.open;
        let (_open, waited) = moved.wait_timeout_while(open.lock().unwrap(), HANG_GUARD, |open| !*open).unwrap();
        assert!(!waited.timed_out(), "waited {HANG_GUARD:?} for the test to open the gate");
    }
}

impl p_age::crypto::Crypto for GatedCrypto {
    fn verify_request(&self, r: &p_act::Request, sig: &str, k: &PublicKey) -> Result<(), p_age::crypto::CryptoError> {
        self.pass();
        self.inner.verify_request(r, sig, k)
    }
    fn verify_call(
        &self,
        c: &p_act::Call,
        sig: &str,
        k: &PublicKey,
    ) -> Result<p_act::sign::Agent, p_age::crypto::CryptoError> {
        self.inner.verify_call(c, sig, k)
    }
    fn verify_service_entry(
        &self,
        e: &p_act::ServiceEntry,
        trust: p_act::HostTrust<'_>,
        now: Timestamp,
    ) -> Result<(), p_act::EntryFault> {
        self.pass();
        self.inner.verify_service_entry(e, trust, now)
    }
    fn verify_connection(
        &self,
        d: &p_act::broker::ConnectionDocument,
        sig: &str,
        k: &PublicKey,
    ) -> Result<(), p_age::crypto::CryptoError> {
        self.inner.verify_connection(d, sig, k)
    }
    fn check_agent_certificate(
        &self,
        l: &str,
        k: &PublicKey,
    ) -> Result<p_act::sign::Agent, p_age::crypto::CryptoError> {
        self.inner.check_agent_certificate(l, k)
    }
    fn check_approval_certificate(
        &self,
        l: &str,
        ca: &PublicKey,
    ) -> Result<p_act::sign::ApprovalCertificate, p_age::crypto::CryptoError> {
        self.inner.check_approval_certificate(l, ca)
    }
    fn broker_certificate_file(&self) -> PathBuf {
        self.inner.broker_certificate_file()
    }
    fn keygen_usable(&self) -> Result<(), String> {
        self.inner.keygen_usable()
    }
    fn check_broker_certificate(
        &self,
        ca: &PublicKey,
        now: SystemTime,
    ) -> Result<p_age::certs::BrokerCertificate, p_age::certs::BrokerCertificateFailure> {
        self.inner.check_broker_certificate(ca, now)
    }
    fn sign_clearance(&self, c: &p_act::Clearance) -> Result<String, p_age::crypto::CryptoError> {
        self.inner.sign_clearance(c)
    }
    fn sign_standing(&self, s: &p_act::broker::Standing) -> Result<String, p_age::crypto::CryptoError> {
        self.inner.sign_standing(s)
    }
}

/// Wait until the broker holds `n` requests (the check of a request that was just sent has finished).
pub async fn wait_held(w: &World, n: usize) {
    until(&format!("the broker to hold {n} requests"), async || w.broker.held_count() == n).await;
}

/// Wait until the log holds `n` entries (what the broker did with a request has been written).
pub async fn wait_logged(w: &World, n: usize) {
    until(&format!("{n} entries in the log"), async || w.log.entries().len() >= n).await;
}

/// Run `body` on a runtime of its own whose clock is paused, and drop `world` (and with it its directory) only after
/// that runtime is shut down, which waits for the broker's blocking work (an `ssh-keygen` run included): also when `body`
/// fails.
pub fn with_directory_outliving_the_broker(world: World, body: impl AsyncFnOnce(&World)) {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().start_paused(true).build().unwrap();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| runtime.block_on(body(&world))));
    drop(runtime);
    drop(world);
    if let Err(panic) = result {
        std::panic::resume_unwind(panic);
    }
}

/// A certificate of the key in `pub_of` (a key file whose `.pub` is certified), issued by `ca` as the signing step
/// does (`-O clear`) with the principals, validity and extra options given: its line. The certificate is made from a
/// copy of the public key, so that the key's own certificate file is not touched.
pub fn issue(w: &World, pub_of: &Path, ca: &Path, principals: &str, validity: &str, options: &[&str]) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let stem = w.keys.path(&format!("issued-{}", N.fetch_add(1, Ordering::SeqCst)));
    std::fs::copy(format!("{}.pub", pub_of.display()), format!("{}.pub", stem.display())).unwrap();
    let mut args =
        vec!["-q", "-s", ca.to_str().unwrap(), "-I", "issued", "-n", principals, "-V", validity, "-O", "clear"];
    for o in options {
        args.extend(["-O", o]);
    }
    let pub_file = format!("{}.pub", stem.display());
    args.push(&pub_file);
    w.keys.keygen(&args);
    w.keys.cert_line(&stem)
}
