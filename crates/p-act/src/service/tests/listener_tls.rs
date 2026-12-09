//! The shared listener's TLS (`service::http_tls`, `HttpSettings::configured`, `accept_loop_tls`): a pair of files read by
//! `rustls`'s own functions, TLS 1.3 only, no client certificate, the files read again, the handshake inside the header window.
//!
//! What runs here: everything over a Unix socket with a test CA (the TLS and HTTP layers are the real ones; only the socket is
//! not TCP), and every start refusal (the pair is read before anything is bound). What only a container can run: the two tests
//! at the end over a real TCP listener (`PACT_REQUIRE_TCP=1` makes a skip a failure).

use std::os::unix::fs::PermissionsExt as _;
use std::sync::atomic::AtomicUsize;
use std::time::SystemTime;

use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, SanType};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

use super::*;
use crate::service::http::{HttpSettings, Limits, accept_loop_tls};
use crate::service::http_tls::{TlsError, TlsFiles, TlsServer};

/// A test CA and what it issued.
struct Authority {
    root_pem: String,
    ca_params: CertificateParams,
    ca_key: KeyPair,
}

/// A certificate and its key, PEM.
struct Pair {
    cert_pem: String,
    key_pem: String,
}

impl Authority {
    fn new() -> Authority {
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.distinguished_name.push(DnType::CommonName, "test root");
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let root_pem = ca_params.clone().self_signed(&ca_key).unwrap().pem();
        Authority { root_pem, ca_params, ca_key }
    }

    /// A host certificate for `svc.test` and 127.0.0.1; `expired` makes it one that ended in 2001.
    fn issue(&self, expired: bool) -> Pair {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(vec!["svc.test".to_owned()]).unwrap();
        params.subject_alt_names.push(SanType::IpAddress(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST)));
        if expired {
            params.not_before = rcgen::date_time_ymd(2000, 1, 1);
            params.not_after = rcgen::date_time_ymd(2001, 1, 1);
        }
        let cert = params.signed_by(&key, &Issuer::new(self.ca_params.clone(), &self.ca_key)).unwrap();
        Pair { cert_pem: cert.pem(), key_pem: key.serialize_pem() }
    }
}

/// The two files of a pair in a directory of its own: the certificate 0644, the key 0600.
struct Files {
    dir: tempfile::TempDir,
}

impl Files {
    fn new(pair: &Pair) -> Files {
        let files = Files { dir: tempfile::tempdir().unwrap() };
        files.write(pair);
        files
    }

    fn cert(&self) -> PathBuf {
        self.dir.path().join("host.crt")
    }

    fn key(&self) -> PathBuf {
        self.dir.path().join("host.key")
    }

    /// Writes beside and renames: a listener that reads meanwhile sees the old file or the new one, never one that is
    /// empty or has the wrong mode.
    fn put(&self, path: &Path, text: &str, mode: u32) {
        let beside = PathBuf::from(format!("{}.beside", path.display()));
        std::fs::write(&beside, text).unwrap();
        std::fs::set_permissions(&beside, std::fs::Permissions::from_mode(mode)).unwrap();
        std::fs::rename(&beside, path).unwrap();
    }

    fn write(&self, pair: &Pair) {
        self.put(&self.cert(), &pair.cert_pem, 0o644);
        self.put(&self.key(), &pair.key_pem, 0o600);
    }

    fn tls(&self) -> TlsFiles {
        HttpSettings::configured("10.1.2.3:8443", Some(&self.cert()), Some(&self.key())).unwrap().tls().unwrap().clone()
    }
}

/// The fixed time a client reads for "now", so that a certificate that has ended can be shown to be served.
#[derive(Debug)]
struct At(UnixTime);

impl rustls::time_provider::TimeProvider for At {
    fn current_time(&self) -> Option<UnixTime> {
        Some(self.0)
    }
}

fn client(
    root_pem: &str,
    versions: &[&'static rustls::SupportedProtocolVersion],
    at: Option<UnixTime>,
) -> tokio_rustls::TlsConnector {
    use rustls::pki_types::pem::PemObject as _;
    let mut roots = rustls::RootCertStore::empty();
    for cert in CertificateDer::pem_slice_iter(root_pem.as_bytes()) {
        roots.add(cert.unwrap()).unwrap();
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let time = at.map_or_else(
        || Arc::new(rustls::time_provider::DefaultTimeProvider) as Arc<dyn rustls::time_provider::TimeProvider>,
        |at| Arc::new(At(at)),
    );
    let config = rustls::ClientConfig::builder_with_details(provider, time)
        .with_protocol_versions(versions)
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    tokio_rustls::TlsConnector::from(Arc::new(config))
}

const INITIALIZE: &str = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;

fn post(body: &str) -> String {
    format!(
        "POST /mcp HTTP/1.1\r\nHost: svc.test\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

/// A service of the demo actions whose log the test can read.
/// The service, its log, and the rig that keeps the rest of it (the fake pledge) alive.
type DemoService = (Arc<Service<Demo>>, Arc<Mutex<Vec<String>>>, Rig);

fn demo() -> DemoService {
    let mut rig = Rig::new(|_| Plan::Close);
    let log = rig.log.clone();
    let service = Arc::new(std::mem::replace(&mut rig.service, Rig::new(|_| Plan::Close).service));
    (service, log, rig)
}

/// A listener with TLS on a Unix socket, run on `rt`: the path to dial, and what stops it.
struct Listening {
    socket: PathBuf,
    _dir: tempfile::TempDir,
    _stop: tokio::sync::oneshot::Sender<()>,
}

fn listen(rt: &tokio::runtime::Runtime, service: Arc<Service<Demo>>, tls: Arc<TlsServer>, limits: Limits) -> Listening {
    let base = if Path::new("/tmp/claude").is_dir() { PathBuf::from("/tmp/claude") } else { std::env::temp_dir() };
    let dir = tempfile::Builder::new().prefix("ls").tempdir_in(base).unwrap();
    let socket = dir.path().join("s");
    let (stop, shutdown) = tokio::sync::oneshot::channel();
    let listener = {
        let _guard = rt.enter();
        tokio::net::UnixListener::bind(&socket).expect("a socket can be bound here")
    };
    rt.spawn(accept_loop_tls(listener, service, limits, shutdown, Some(tls)));
    Listening { socket, _dir: dir, _stop: stop }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap()
}

/// One request over TLS: what the server answers (until it closes), and the leaf it presented.
async fn ask(connector: &tokio_rustls::TlsConnector, socket: &Path, body: &str) -> std::io::Result<(String, Vec<u8>)> {
    let stream = tokio::net::UnixStream::connect(socket).await?;
    let mut tls = connector.connect(ServerName::try_from("svc.test").unwrap(), stream).await?;
    let leaf =
        tls.get_ref().1.peer_certificates().and_then(|c| c.first()).map(|c| c.as_ref().to_vec()).unwrap_or_default();
    tls.write_all(post(body).as_bytes()).await?;
    let mut reply = String::new();
    let _ = tls.read_to_string(&mut reply).await;
    Ok((reply, leaf))
}

fn tls13() -> [&'static rustls::SupportedProtocolVersion; 1] {
    [&rustls::version::TLS13]
}

// ---------------------------------------------------------------------------
// The settings
// ---------------------------------------------------------------------------

#[test]
fn both_files_or_neither_and_with_them_any_ip_literal_with_a_port() {
    let (cert, key) = (Path::new("/etc/svc/host.crt"), Path::new("/etc/svc/host.key"));
    // Neither: loopback only, as it always was.
    assert!(HttpSettings::configured("127.0.0.1:8765", None, None).unwrap().tls().is_none());
    for bad in ["0.0.0.0:8765", "10.0.0.1:8765", "[::]:8765", "[2001:db8::1]:8765"] {
        let error = HttpSettings::configured(bad, None, None).unwrap_err();
        assert_eq!(error.member(), "listen", "{bad}");
        assert!(error.to_string().contains("loopback only"), "{error}");
    }
    // Both: any IP literal with a port.
    for good in
        ["127.0.0.1:8765", "0.0.0.0:8765", "10.0.0.1:443", "[::]:8765", "[2001:db8::1]:8765", "[::ffff:10.0.0.1]:8765"]
    {
        let settings = HttpSettings::configured(good, Some(cert), Some(key)).unwrap_or_else(|e| panic!("{good}: {e}"));
        assert_eq!(settings.listen().to_string(), good);
        assert_eq!((settings.tls().unwrap().cert(), settings.tls().unwrap().key()), (cert, key));
    }
    // Still no host name, no port 0, no missing port, with or without TLS.
    for bad in ["svc.example:443", "localhost:443", "10.0.0.1", "10.0.0.1:0", "[::]:0", ":443", ""] {
        let error = HttpSettings::configured(bad, Some(cert), Some(key)).unwrap_err();
        assert_eq!(error.member(), "listen", "{bad}");
    }
    // One without the other, and a path that is not absolute: the member is named, never the value.
    let error = HttpSettings::configured("10.0.0.1:443", Some(cert), None).unwrap_err();
    assert_eq!(
        (error.member(), error.to_string()),
        ("tls_key", "tls_key: tls_cert is given and needs it: both or neither".into())
    );
    let error = HttpSettings::configured("10.0.0.1:443", None, Some(key)).unwrap_err();
    assert_eq!(
        (error.member(), error.to_string()),
        ("tls_cert", "tls_cert: tls_key is given and needs it: both or neither".into())
    );
    let error = HttpSettings::configured("10.0.0.1:443", Some(Path::new("secret/host.crt")), Some(key)).unwrap_err();
    assert_eq!((error.member(), error.to_string()), ("tls_cert", "tls_cert: not an absolute path".into()));
    assert!(!error.to_string().contains("secret"));
    let error = HttpSettings::configured("10.0.0.1:443", Some(cert), Some(Path::new("host.key"))).unwrap_err();
    assert_eq!(error.member(), "tls_key");
    // The two members are common ones.
    assert!(crate::service::settings::COMMON_MEMBERS.contains(&"tls_cert"));
    assert!(crate::service::settings::COMMON_MEMBERS.contains(&"tls_key"));
}

// ---------------------------------------------------------------------------
// The start: what `rustls` refuses
// ---------------------------------------------------------------------------

#[test]
fn a_pair_rustls_refuses_is_a_start_that_does_not_happen_and_names_the_member() {
    let authority = Authority::new();
    let good = authority.issue(false);
    let other = authority.issue(false);
    let key_two = format!("{}{}", good.key_pem, other.key_pem);
    type Break = Box<dyn Fn(&Files)>;
    let cases: Vec<(&str, Break, &str, &str)> = vec![
        ("no certificate file", Box::new(|f| std::fs::remove_file(f.cert()).unwrap()), "tls_cert", "cannot be read"),
        ("no key file", Box::new(|f| std::fs::remove_file(f.key()).unwrap()), "tls_key", "cannot be read"),
        ("a key others can read", Box::new(|f| f.put(&f.key(), &f.read_key(), 0o644)), "tls_key", "cannot be read"),
        (
            "a certificate file that is not PEM",
            Box::new(|f| f.put(&f.cert(), "not a certificate", 0o644)),
            "tls_cert",
            "holds no certificate",
        ),
        (
            "a certificate file that is empty",
            Box::new(|f| f.put(&f.cert(), "", 0o644)),
            "tls_cert",
            "holds no certificate",
        ),
        (
            "a damaged certificate block",
            Box::new(|f| f.put(&f.cert(), "-----BEGIN CERTIFICATE-----\n!!!\n-----END CERTIFICATE-----\n", 0o644)),
            "tls_cert",
            "is not a certificate chain",
        ),
        (
            "a key file with no key",
            Box::new(|f| f.put(&f.key(), "nothing here", 0o600)),
            "tls_key",
            "holds no private key",
        ),
        ("two keys", Box::new(move |f| f.put(&f.key(), &key_two, 0o600)), "tls_key", "more than one private key"),
        (
            "another certificate's key",
            Box::new(move |f| f.put(&f.key(), &other.key_pem, 0o600)),
            "tls_key",
            "does not belong",
        ),
    ];
    for (what, spoil, member, rule) in cases {
        let files = Files::new(&good);
        spoil(&files);
        let tls = files.tls();
        let error = TlsServer::load(&tls).unwrap_err();
        assert_eq!(error.member(), member, "{what}: {error}");
        assert!(
            error.to_string().starts_with(&format!("{member}: ")) && error.to_string().contains(rule),
            "{what}: {error}"
        );
        // Neither a file's content nor the key's bytes are in the message.
        assert!(
            !error.to_string().contains("BEGIN") && !error.to_string().contains(&good.key_pem[30..60]),
            "{what}: {error}"
        );
        // And so the listener does not start: the pair is read before anything is bound.
        let (service, _, _rig) = demo();
        let settings = HttpSettings::configured("127.0.0.1:1", Some(&files.cert()), Some(&files.key())).unwrap();
        let started = crate::service::http::serve(&settings, service, |_| panic!("not started: not announced"));
        assert_eq!(started.unwrap_err(), error.to_string(), "{what}");
    }
    // The good pair is accepted.
    assert!(TlsServer::load(&Files::new(&good).tls()).is_ok());
}

impl Files {
    fn read_key(&self) -> String {
        std::fs::read_to_string(self.key()).unwrap()
    }
}

// ---------------------------------------------------------------------------
// Serving
// ---------------------------------------------------------------------------

#[test]
fn the_listener_serves_mcp_over_tls_13_with_no_client_certificate_and_refuses_tls_12_and_another_root() {
    let authority = Authority::new();
    let files = Files::new(&authority.issue(false));
    let tls = Arc::new(TlsServer::load(&files.tls()).unwrap());
    let rt = runtime();
    let (service, _log, _rig) = demo();
    let on = listen(&rt, service, tls, Limits::default());
    rt.block_on(async {
        let (reply, _) = ask(&client(&authority.root_pem, &tls13(), None), &on.socket, INITIALIZE).await.unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        assert!(reply.contains(r#""name":"demo""#), "{reply}");
        // A client that offers only TLS 1.2 has nothing to agree on.
        let tls12 = client(&authority.root_pem, &[&rustls::version::TLS12], None);
        assert!(ask(&tls12, &on.socket, INITIALIZE).await.is_err(), "TLS 1.2 is refused");
        // A client of another root does not trust it (that is the client's judgement, made by the client).
        let other = Authority::new();
        assert!(ask(&client(&other.root_pem, &tls13(), None), &on.socket, INITIALIZE).await.is_err());
        // The server asked for no client certificate: the first client had none and was served.
    });
}

#[test]
fn a_service_started_with_an_expired_certificate_starts_and_serves_and_it_is_the_verifier_that_refuses() {
    let authority = Authority::new();
    let files = Files::new(&authority.issue(true));
    // Starts: nothing here judges dates.
    let tls = Arc::new(TlsServer::load(&files.tls()).expect("an expired certificate is a pair rustls accepts"));
    let rt = runtime();
    let (service, _log, _rig) = demo();
    let on = listen(&rt, service, tls, Limits::default());
    rt.block_on(async {
        // Serves: a client whose clock is in the certificate's time is answered.
        let in_its_time = UnixTime::since_unix_epoch(std::time::Duration::from_secs(978_307_200 - 86_400 * 30)); // 2000-12-02
        let (reply, _) =
            ask(&client(&authority.root_pem, &tls13(), Some(in_its_time)), &on.socket, INITIALIZE).await.unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        // The verifier refuses it with the real clock.
        assert!(ask(&client(&authority.root_pem, &tls13(), None), &on.socket, INITIALIZE).await.is_err());
    });
    assert!(SystemTime::now() > SystemTime::UNIX_EPOCH);
}

/// `pact` against the shared listener: an expired certificate ends `unavailable` (nothing sent), a good one is answered.
#[cfg(feature = "pact-tls")]
#[test]
fn pact_against_the_listener_is_answered_by_a_good_certificate_and_ends_unavailable_on_an_expired_one() {
    use crate::pact::http::HttpTransport;
    use crate::pact::testnet::Dial;
    use crate::pact::transport::{CancelToken, Transport as _, TransportError};

    let rt = runtime();
    let authority = Authority::new();
    for (expired, ok) in [(false, true), (true, false)] {
        let files = Files::new(&authority.issue(expired));
        let tls = Arc::new(TlsServer::load(&files.tls()).unwrap());
        let (service, _log, _rig) = demo();
        let on = listen(&rt, service, tls, Limits::default());
        let socket = on.socket.clone();
        let dial = Dial(Arc::new(move || std::os::unix::net::UnixStream::connect(&socket)));
        let transport = HttpTransport::new(Some(authority.root_pem.clone()))
            .with_timeouts(Duration::from_secs(10), Duration::from_secs(10))
            .with_dial(dial);
        let service =
            crate::pact::Service { host: "a.example".into(), name: "demo".into(), url: "https://svc.test/mcp".into() };
        let request = serde_json::json!({"jsonrpc": "2.0", "id": 1, "method": "tools/list"});
        let result = transport.post(&service, &request, &CancelToken::default());
        if ok {
            assert_eq!(result.unwrap()["result"]["tools"].as_array().map(Vec::len), Some(2));
        } else {
            assert!(matches!(result, Err(TransportError::NotSent(_))), "{result:?}");
        }
    }
}

// ---------------------------------------------------------------------------
// The files are read again
// ---------------------------------------------------------------------------

#[test]
fn a_new_valid_pair_is_used_for_new_connections_and_a_bad_one_is_logged_once_and_the_old_pair_kept() {
    let authority = Authority::new();
    let first = authority.issue(false);
    let files = Files::new(&first);
    let tls = Arc::new(TlsServer::load(&files.tls()).unwrap());
    let rt = runtime();
    let (service, _log, _rig) = demo();
    let on = listen(&rt, service, Arc::clone(&tls), Limits::default());
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let sink = Arc::clone(&lines);
    // Read again every 50 ms here (60 s in production), and no wait before the second reading of a refused pair; the
    // counter says how often a reading was refused.
    let refused_readings = Arc::new(AtomicUsize::new(0));
    rt.spawn({
        let tls = Arc::clone(&tls);
        let counter = Arc::clone(&refused_readings);
        async move {
            let settle = move || {
                counter.fetch_add(1, Ordering::SeqCst);
                std::future::ready(())
            };
            let note = move |line: &str| sink.lock().unwrap().push(line.to_owned());
            tls.keep_fresh_settling(Duration::from_millis(50), settle, note).await
        }
    });
    // A client of its own for every connection: one that kept its session would resume it, and a resumed handshake does not
    // present a certificate again.
    let leaf = |_: bool| {
        let connector = client(&authority.root_pem, &tls13(), None);
        rt.block_on(async { ask(&connector, &on.socket, INITIALIZE).await.unwrap().1 })
    };
    let wait = |what: &str, mut done: Box<dyn FnMut() -> bool>| {
        let started = Instant::now();
        while !done() {
            assert!(started.elapsed() < Duration::from_secs(20), "not within 20 s: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let before = leaf(true);
    // A new valid pair replaces it for new connections.
    let second = authority.issue(false);
    files.write(&second);
    let sink = Arc::clone(&lines);
    wait("the new pair is in use", Box::new(move || sink.lock().unwrap().iter().any(|l| l.contains("a new pair"))));
    let after = leaf(false);
    assert_ne!(before, after, "new connections see the new certificate");
    // A bad one (a key that is not the certificate's) is refused, said once, and the old pair is kept: this is a pair
    // rustls refuses, however many times the files are read while it stays. (The two files of the pair before were renamed
    // one after the other, and here nothing waits before the second reading, so that replacement may have been said too:
    // the count starts from what was said before the bad key.)
    let refused =
        |lines: &Mutex<Vec<String>>| lines.lock().unwrap().iter().filter(|l| l.contains("was refused")).count();
    let before_bad = refused(&lines);
    files.put(&files.key(), &first.key_pem, 0o600);
    let sink = Arc::clone(&lines);
    wait("the refusal is logged", Box::new(move || refused(&sink) > before_bad));
    let read_so_far = refused_readings.load(Ordering::SeqCst);
    let counter = Arc::clone(&refused_readings);
    wait("it is read again, and again", Box::new(move || counter.load(Ordering::SeqCst) >= read_so_far + 3));
    assert_eq!(refused(&lines), before_bad + 1, "said once, not at every reading: {:?}", lines.lock().unwrap());
    assert!(lines.lock().unwrap().iter().any(|l| l.contains("tls_key") && l.contains("the old pair is kept")));
    assert_eq!(leaf(false), after, "the old pair is kept");
    // And a good pair again is used again.
    files.write(&first);
    let sink = Arc::clone(&lines);
    wait(
        "the first pair is back",
        Box::new(move || sink.lock().unwrap().iter().filter(|l| l.contains("a new pair")).count() >= 2),
    );
    assert_eq!(leaf(false), before);
}

#[test]
fn a_pair_caught_between_its_two_writes_is_read_again_and_not_called_refused() {
    let authority = Authority::new();
    let (old, new) = (authority.issue(false), authority.issue(false));
    let files = Arc::new(Files::new(&old));
    let tls = Arc::new(TlsServer::load(&files.tls()).unwrap());
    // The first of the two writes: the certificate is the new pair's, the key still the old one's.
    files.put(&files.cert(), &new.cert_pem, 0o644);
    let rt = runtime();
    let lines: Arc<Mutex<Vec<String>>> = Arc::default();
    let (said, said_rx) = std::sync::mpsc::channel();
    rt.spawn({
        let (tls, files, sink) = (Arc::clone(&tls), Arc::clone(&files), Arc::clone(&lines));
        async move {
            // The second write comes while the listener waits to read again.
            let settle = move || {
                files.put(&files.key(), &new.key_pem, 0o600);
                std::future::ready(())
            };
            let note = move |line: &str| {
                sink.lock().unwrap().push(line.to_owned());
                let _ = said.send(());
            };
            tls.keep_fresh_settling(Duration::from_millis(10), settle, note).await
        }
    });
    said_rx.recv_timeout(Duration::from_secs(20)).expect("the listener says what it did");
    assert_eq!(
        *lines.lock().unwrap(),
        ["tls: the certificate and key on disk are a new pair, now used for new connections"]
    );
    assert_eq!(tls.reload(), Ok(false), "the new pair is the one in use");
}

#[test]
fn reloading_says_whether_the_certificate_changed_and_keeps_the_old_pair_when_the_new_one_is_refused() {
    let authority = Authority::new();
    let (a, b) = (authority.issue(false), authority.issue(false));
    let files = Files::new(&a);
    let tls = TlsServer::load(&files.tls()).unwrap();
    assert_eq!(tls.reload(), Ok(false), "the same pair");
    files.write(&b);
    assert_eq!(tls.reload(), Ok(true), "another certificate");
    files.put(&files.cert(), "garbage", 0o644);
    let error: TlsError = tls.reload().unwrap_err();
    assert_eq!(error.member(), "tls_cert");
    files.write(&b);
    assert_eq!(tls.reload(), Ok(false), "the old pair was kept, so the same again is not a change");
}

// ---------------------------------------------------------------------------
// The handshake is inside the header window
// ---------------------------------------------------------------------------

#[test]
fn a_client_that_sends_no_hello_or_no_request_is_closed_within_the_header_window_and_holds_nothing_else() {
    let authority = Authority::new();
    let files = Files::new(&authority.issue(false));
    let tls = Arc::new(TlsServer::load(&files.tls()).unwrap());
    let rt = runtime();
    let (service, _log, _rig) = demo();
    // A window of 5 s (10 s in production): handshake and head together. A client that is to be served has to get both
    // done inside it, on a busy machine too; nothing can stand for this limit.
    let limits = Limits { header_timeout: Duration::from_secs(5), ..Limits::default() };
    let on = listen(&rt, service, tls, limits);
    rt.block_on(async {
        // No hello at all: the server closes the connection.
        let started = Instant::now();
        let mut silent = tokio::net::UnixStream::connect(&on.socket).await.unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(20), async {
            let mut byte = [0_u8; 1];
            silent.read(&mut byte).await
        })
        .await;
        assert!(matches!(closed, Ok(Ok(0) | Err(_))), "closed, not left open: {closed:?}");
        // Window 5 s: a generous bound (a loaded machine is slow), below the 20 s the wait above allows.
        assert!(
            started.elapsed() < Duration::from_secs(15),
            "closed at the window, not later: {:?}",
            started.elapsed()
        );
        // A handshake that completes and then silence: closed too (the head is what is not sent).
        let stream = tokio::net::UnixStream::connect(&on.socket).await.unwrap();
        let mut tls = client(&authority.root_pem, &tls13(), None)
            .connect(ServerName::try_from("svc.test").unwrap(), stream)
            .await
            .unwrap();
        let closed = tokio::time::timeout(Duration::from_secs(20), async {
            let mut rest = Vec::new();
            tls.read_to_end(&mut rest).await
        })
        .await;
        assert!(closed.is_ok(), "closed within the window, not left open");
        // And the listener still serves: nothing was held but those two connections.
        let (reply, _) = ask(&client(&authority.root_pem, &tls13(), None), &on.socket, INITIALIZE).await.unwrap();
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
    });
}

// ---------------------------------------------------------------------------
// TCP: only where a port can be bound (the owner's container)
// ---------------------------------------------------------------------------

#[test]
fn over_real_tcp_a_listener_with_a_pair_serves_tls_to_an_ip_name_and_plain_http_is_not_served() {
    let Some(port) = free_port() else { return };
    let authority = Authority::new();
    let files = Files::new(&authority.issue(false));
    let settings =
        HttpSettings::configured(&format!("127.0.0.1:{port}"), Some(&files.cert()), Some(&files.key())).unwrap();
    let (service, _log, _rig) = demo();
    let rt = runtime();
    let (up_tx, up_rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = crate::service::http::serve_async(&settings, service, move |address| {
            let _ = up_tx.send(address.to_owned());
        })
        .await;
    });
    assert_eq!(up_rx.recv_timeout(Duration::from_secs(30)).unwrap(), format!("127.0.0.1:{port}"));
    rt.block_on(async {
        let connector = client(&authority.root_pem, &tls13(), None);
        let stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        // The name is the IP the certificate holds.
        let name = ServerName::try_from("127.0.0.1").unwrap();
        let mut tls = connector.connect(name, stream).await.unwrap();
        tls.write_all(post(INITIALIZE).as_bytes()).await.unwrap();
        let mut reply = String::new();
        let _ = tls.read_to_string(&mut reply).await;
        assert!(reply.starts_with("HTTP/1.1 200"), "{reply}");
        // Plain http to the TLS port is not served.
        let mut plain = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        plain.write_all(post(INITIALIZE).as_bytes()).await.unwrap();
        let mut got = String::new();
        let _ = tokio::time::timeout(Duration::from_secs(5), plain.read_to_string(&mut got)).await;
        assert!(!got.starts_with("HTTP/1.1 200"), "{got}");
    });
}
