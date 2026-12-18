//! The renewal of the VPN certificate (`adr/vpn-profiles-on-a-mac.md`, "Renewal (P5)") and `pledge vpn profile`. The
//! signer is a real TLS server over a socket pair, with the rig's PKI: it asks for a client certificate, as step-ca's
//! renew endpoint does. The rig's clock starts at the 15th of January 2027 and is set here.

use std::io::Read;
use std::sync::atomic::{AtomicI64, AtomicUsize};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime, pem::PemObject as _};
use rustls::server::WebPkiClientVerifier;
use rustls::{RootCertStore, ServerConfig, ServerConnection};

use super::*;
use crate::testing::guard::HANG_GUARD;
use crate::vpn_renew::{Dial, Stream, step};

/// The 13th of February 2027, 08:00: after 40 of the 60 days of a certificate of the 10th of January to the 1st of
/// March, before its end.
const DUE: i64 = 1_800_000_000 + 29 * 86_400;

#[derive(Debug)]
struct Clock(i64);

impl rustls::time_provider::TimeProvider for Clock {
    fn current_time(&self) -> Option<UnixTime> {
        Some(UnixTime::since_unix_epoch(Duration::from_secs(u64::try_from(self.0).expect("positive"))))
    }
}

/// A request's head, and the certificates the client presented with it.
type Seen = (String, Vec<Vec<u8>>);

/// The signer: a TLS server that answers every connection with the same bytes, and notes what it was asked and by whom.
struct Signer {
    config: Arc<ServerConfig>,
    answer: Vec<u8>,
    down: bool,
    connects: Arc<AtomicUsize>,
    /// The request's head and the certificates the client presented, per connection.
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Signer {
    fn new(pki: &Pki, answer: Vec<u8>) -> Self {
        use rcgen::{CertificateParams, KeyPair, SanType};
        let key = KeyPair::generate().expect("key");
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
        params.subject_alt_names.push(SanType::DnsName("signer.lab.example".try_into().expect("a name")));
        let certificate = params.signed_by(&key, &pki.intermediate).expect("the signer's certificate");
        let mut roots = RootCertStore::empty();
        roots.add(CertificateDer::from_pem_slice(pki.root.as_bytes()).expect("root")).expect("root");
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let verifier = WebPkiClientVerifier::builder_with_provider(Arc::new(roots), Arc::clone(&provider))
            .build()
            .expect("verifier");
        let intermediate = CertificateDer::from_pem_slice(pki.intermediate_pem.as_bytes()).expect("intermediate");
        let config = ServerConfig::builder_with_details(provider, Arc::new(Clock(DUE)))
            .with_safe_default_protocol_versions()
            .expect("versions")
            .with_client_cert_verifier(verifier)
            .with_single_cert(
                vec![certificate.der().clone(), intermediate],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .expect("the signer's key");
        Self { config: Arc::new(config), answer, down: false, connects: Arc::default(), seen: Arc::default() }
    }

    fn connects(&self) -> usize {
        self.connects.load(Ordering::SeqCst)
    }
}

impl Dial for Signer {
    fn connect(&self, host: &str, port: u16) -> std::io::Result<Box<dyn Stream>> {
        assert_eq!((host, port), ("signer.lab.example", 9000));
        self.connects.fetch_add(1, Ordering::SeqCst);
        if self.down {
            return Err(std::io::Error::new(std::io::ErrorKind::ConnectionRefused, "connection refused"));
        }
        let (client, mut server) = UnixStream::pair().expect("pair");
        for end in [&client, &server] {
            end.set_read_timeout(Some(HANG_GUARD)).expect("timeout");
        }
        let (config, answer, seen) = (Arc::clone(&self.config), self.answer.clone(), Arc::clone(&self.seen));
        thread::spawn(move || {
            let mut connection = ServerConnection::new(config).expect("connection");
            let mut tls = rustls::Stream::new(&mut connection, &mut server);
            let mut head = Vec::new();
            let mut chunk = [0_u8; 1024];
            while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                match tls.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => head.extend_from_slice(&chunk[..n]),
                }
            }
            let presented = tls.conn.peer_certificates().map(|all| all.iter().map(|c| c.to_vec()).collect());
            seen.lock()
                .expect("seen")
                .push((String::from_utf8_lossy(&head).into_owned(), presented.unwrap_or_default()));
            if tls.write_all(&answer).and_then(|()| tls.flush()).is_ok() {
                tls.conn.send_close_notify();
                drop(tls.flush());
            }
        });
        Ok(Box::new(client))
    }
}

/// An answer, as HTTP bytes; chunked, as Go's server sends one that is not small.
fn answer(status: &str, body: &str, chunked: bool) -> Vec<u8> {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nConnection: close\r\n");
    if chunked {
        let (first, second) = body.split_at(body.len() / 2);
        format!(
            "{head}Transfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
            first.len(),
            second.len()
        )
        .into_bytes()
    } else {
        format!("{head}Content-Length: {}\r\n\r\n{body}", body.len()).into_bytes()
    }
}

/// What step-ca answers a renewal with: the same key, the same names, new dates (the 12th of February to the 13th of
/// April).
fn renewed(pki: &Pki, key_file: &Path, names: &[&str]) -> String {
    use rcgen::{CertificateParams, KeyPair, SanType};
    let key = KeyPair::try_from(fs::read(key_file).expect("the VPN key").as_slice()).expect("a P-256 key in PKCS#8");
    let mut params = CertificateParams::new(Vec::<String>::new()).expect("params");
    params.not_before = rcgen::date_time_ymd(2027, 2, 12);
    params.not_after = rcgen::date_time_ymd(2027, 4, 13);
    for name in names {
        params.subject_alt_names.push(SanType::Rfc822Name((*name).try_into().expect("a name")));
    }
    let certificate = params.signed_by(&key, &pki.intermediate).expect("certificate");
    json!({"crt": certificate.pem(), "ca": pki.intermediate_pem, "certChain": [certificate.pem(), pki.intermediate_pem]})
        .to_string()
}

/// A pledge set up from a bundle with a VPN on `host`, with a certificate of the 10th of January to the 1st of March,
/// and a clock that `clock` sets.
fn certified_on(host: FakeMac) -> (Rig, Pki, PathBuf, Arc<AtomicI64>) {
    let pki = Pki::new();
    let mut rig = Rig::new([YES]);
    let clock = Arc::new(AtomicI64::new(1_800_000_000));
    {
        let shared = Arc::get_mut(&mut rig.shared).expect("not shared yet");
        shared.host = Box::new(host);
        let clock = Arc::clone(&clock);
        shared.clock = Box::new(move || p_act::Timestamp::from_unix(clock.load(Ordering::SeqCst)).expect("time"));
    }
    let mut bundle = doc();
    bundle["vpn"] = vpn();
    bundle["vpn"]["client_ca"] = pki.root.clone().into();
    bundle["vpn"]["domain"] = "vpn.harbor.example".into();
    assert_eq!(setup(&rig, &seal(&bundle))["result"], "ok");
    stop(&rig);
    let key = rig.dir.path().join("vpn/key.pk8");
    assert_eq!(take(&rig, &pki.file(&key, "harbor", 10, &[ADMINS, USERS]))["result"], "ok");
    (rig, pki, key, clock)
}

fn vpn_status(rig: &Rig) -> Value {
    call(rig, "status", &json!({}))["data"]["vpn"].clone()
}

#[test]
fn at_40_of_60_days_pledge_renews_with_the_certificate_keeps_the_key_and_writes_the_profile_again_and_it_waits() {
    let host = FakeMac::a_mac();
    let (rig, pki, key, clock) = certified_on(host.clone());
    let vpn_dir = rig.dir.path().join("vpn");
    let (key_before, profile_before) =
        (fs::read(&key).expect("key"), fs::read(vpn_dir.join("harbor.mobileconfig")).expect("profile"));
    let held: Value =
        serde_json::from_slice(&fs::read(vpn_dir.join("certificate.json")).expect("certificate")).expect("json");
    let held_der = STANDARD.decode(held["chain"][0].as_str().expect("chain")).expect("base64");
    assert_eq!(vpn_status(&rig)["renewal"]["state"], "scheduled");
    assert_eq!(vpn_status(&rig)["renewal"]["due"], "2027-02-12T08:00:00Z");
    let signer = Signer::new(&pki, answer("201 Created", &renewed(&pki, &key, &[ADMINS, USERS]), true));
    let opens = || host.log().iter().filter(|line| line.starts_with("open ")).count();
    let records = rig.record().len();

    // Not due yet: pledge does not ask.
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 0);

    clock.store(DUE, Ordering::SeqCst);
    assert_eq!(vpn_status(&rig)["renewal"]["state"], "due");
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 1);
    // POST /renew, with the certificate pledge held as the client's identity, over TLS the signer's certificate of which
    // was checked under the VPN's CA.
    let seen = signer.seen.lock().expect("seen").clone();
    let [(head, presented)] = seen.as_slice() else { panic!("{seen:?}") };
    assert!(
        head.starts_with("POST /renew HTTP/1.1\r\n") && head.contains("Host: signer.lab.example:9000\r\n"),
        "{head}"
    );
    assert_eq!(presented.first(), Some(&held_der), "the client presented the certificate it holds");

    // The key is the same, the certificate is the new one, the profile is written again and not opened.
    assert_eq!(fs::read(&key).expect("key"), key_before);
    let now: Value =
        serde_json::from_slice(&fs::read(vpn_dir.join("certificate.json")).expect("certificate")).expect("json");
    assert_eq!(
        (&now["not_before"], &now["not_after"]),
        (&json!("2027-02-12T00:00:00Z"), &json!("2027-04-13T00:00:00Z"))
    );
    assert_ne!(fs::read(vpn_dir.join("harbor.mobileconfig")).expect("profile"), profile_before);
    assert_eq!(opens(), 1, "only the open of the file's certificate: a renewal opens nothing");
    let events: Vec<String> =
        rig.record()[records..].iter().map(|entry| entry["event"].as_str().unwrap_or("").to_owned()).collect();
    assert_eq!(events, ["vpn-certificate-renewed", "vpn-profile-written"]);
    let status = vpn_status(&rig);
    assert_eq!((&status["profile"]["waits"], &status["renewal"]["state"]), (&json!(true), &json!("scheduled")));
    assert_eq!(status["profile"]["certificate_from"], "2027-02-12T00:00:00Z");
    assert_eq!(status["profile"]["old_ends"], "2027-03-01T00:00:00Z", "the date the renewed profile waits until");
    // Done: pledge does not ask again.
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 1);

    // `pledge vpn profile` opens the file, and what status says of a waiting profile ends.
    let reply = call(&rig, "vpn.profile", &json!({}));
    assert_eq!(reply["result"], "ok", "{reply}");
    assert_eq!(
        (&reply["data"]["opened"], &reply["data"]["profile_file"]),
        (&json!(true), &json!(vpn_dir.join("harbor.mobileconfig").to_str()))
    );
    assert_eq!(opens(), 2);
    let handed = vpn_status(&rig);
    assert_eq!((&handed["profile"]["waits"], &handed["profile"]["old_ends"]), (&json!(false), &Value::Null));
}

#[test]
fn a_renewal_the_signer_refuses_changes_nothing_is_said_and_is_not_tried_again() {
    let (rig, pki, _key, clock) = certified_on(FakeMac::a_mac());
    let body = r#"{"status":401,"message":"certificate is revoked"}"#;
    let signer = Signer::new(&pki, answer("401 Unauthorized", body, false));
    let before = files(&rig.dir.path().join("vpn"));
    clock.store(DUE, Ordering::SeqCst);
    let records = rig.record().len();

    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 1);
    assert_eq!(files(&rig.dir.path().join("vpn")), before, "the certificate and the profile stay");
    let record = rig.record();
    assert_eq!(record.len(), records + 1);
    assert_eq!(record[records]["event"], "vpn-renewal-refused");
    assert!(
        record[records]["why"].as_str().is_some_and(|why| why.contains("certificate is revoked")),
        "{}",
        record[records]
    );
    let renewal = vpn_status(&rig)["renewal"].clone();
    assert_eq!(renewal["state"], "refused");
    assert!(renewal["why"].as_str().is_some_and(|why| why.contains("certificate is revoked")), "{renewal}");
    // Not in a loop: not after an hour, not after a day.
    for later in [3_600, 90_000] {
        clock.store(DUE + later, Ordering::SeqCst);
        step(&rig.shared, &signer);
    }
    assert_eq!(signer.connects(), 1);
}

#[test]
fn a_signer_that_cannot_be_reached_is_tried_again_after_an_hour_and_nothing_is_renewed_after_the_end() {
    let (rig, pki, _key, clock) = certified_on(FakeMac::default());
    let mut signer = Signer::new(&pki, Vec::new());
    signer.down = true;
    let before = files(&rig.dir.path().join("vpn"));

    clock.store(DUE, Ordering::SeqCst);
    step(&rig.shared, &signer);
    assert_eq!(vpn_status(&rig)["renewal"]["state"], "retrying");
    clock.store(DUE + 3_000, Ordering::SeqCst);
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 1, "not within the hour");
    clock.store(DUE + 3_700, Ordering::SeqCst);
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 2);
    assert_eq!(files(&rig.dir.path().join("vpn")), before);

    // After the certificate's end (the 1st of March 2027) pledge does not ask, whatever it is told.
    clock.store(1_800_000_000 + 46 * 86_400, Ordering::SeqCst);
    step(&rig.shared, &signer);
    assert_eq!(signer.connects(), 2);
    assert_eq!(vpn_status(&rig)["renewal"]["state"], "expired");
    // A machine that is no Mac has no profile to open.
    assert_eq!(error(&call(&rig, "vpn.profile", &json!({}))), "no-profile");
}

#[test]
fn every_renewal_state_but_scheduled_has_a_cause_code() {
    let cause = |rig: &Rig| vpn_status(rig)["renewal"]["cause"].clone();
    let (rig, pki, _key, clock) = certified_on(FakeMac::default());
    assert_eq!(cause(&rig), Value::Null, "scheduled");
    clock.store(DUE, Ordering::SeqCst);
    assert_eq!(cause(&rig), "not-tried", "due");
    let mut signer = Signer::new(&pki, Vec::new());
    signer.down = true;
    step(&rig.shared, &signer);
    assert_eq!(cause(&rig), "unreachable", "retrying");
    clock.store(DUE + 3_700, Ordering::SeqCst);
    let broken = Signer::new(&pki, answer("503 Service Unavailable", "", false));
    step(&rig.shared, &broken);
    assert_eq!(cause(&rig), "unexpected-status", "retrying");
    clock.store(DUE + 7_400, Ordering::SeqCst);
    let refuses = Signer::new(&pki, answer("401 Unauthorized", r#"{"message":"revoked"}"#, false));
    step(&rig.shared, &refuses);
    assert_eq!((vpn_status(&rig)["renewal"]["state"].clone(), cause(&rig)), ("refused".into(), "rejected".into()));
    clock.store(1_800_000_000 + 46 * 86_400, Ordering::SeqCst);
    assert_eq!((vpn_status(&rig)["renewal"]["state"].clone(), cause(&rig)), ("expired".into(), "ended".into()));

    // An answer that is no certificate pledge takes says which check it fails, in the codes of `vpn.certificate`.
    let (rig, pki, key2, clock) = certified_on(FakeMac::default());
    clock.store(DUE, Ordering::SeqCst);
    let wrong = Signer::new(&pki, answer("201 Created", &renewed(&pki, &key2, &["kim@mail.example"]), false));
    step(&rig.shared, &wrong);
    assert_eq!(
        (vpn_status(&rig)["renewal"]["state"].clone(), cause(&rig)),
        ("unusable".into(), "bad-vpn-certificate".into())
    );
}

#[test]
fn the_vpn_event_carries_the_whole_vpn_state() {
    let host = FakeMac::a_mac();
    let (rig, pki, key, clock) = certified_on(host);
    let events = rig.shared.bus.subscribe().events;
    let last_vpn = || {
        let mut last = None;
        for event in events.try_iter() {
            assert_eq!(event["type"], "event");
            if event["name"] == "vpn" {
                assert!(event.get("seq").is_none(), "a state's change has no seq: {event}");
                last = Some(event["data"].clone());
            }
        }
        last
    };
    clock.store(DUE, Ordering::SeqCst);
    let mut down = Signer::new(&pki, Vec::new());
    down.down = true;
    step(&rig.shared, &down);
    let told = last_vpn().expect("the renewal's state changed: the event");
    assert_eq!(told, vpn_status(&rig));
    assert_eq!(told["renewal"]["state"], "retrying");
    // Nothing changed: nothing is said.
    step(&rig.shared, &down);
    assert_eq!(last_vpn(), None);

    clock.store(DUE + 3_700, Ordering::SeqCst);
    step(&rig.shared, &Signer::new(&pki, answer("201 Created", &renewed(&pki, &key, &[ADMINS, USERS]), true)));
    let told = last_vpn().expect("renewed");
    assert_eq!(told, vpn_status(&rig));
    assert_eq!(told["profile"]["waits"], true);

    assert_eq!(call(&rig, "vpn.profile", &json!({}))["result"], "ok");
    let told = last_vpn().expect("opened: nothing waits any more");
    assert_eq!(told, vpn_status(&rig));
    assert_eq!(told["profile"]["waits"], false);
}
