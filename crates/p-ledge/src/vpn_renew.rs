//! The renewal of a person's VPN certificate (`adr/vpn-profiles-on-a-mac.md`, "Renewal (P5)";
//! `doc/approval-formats.md`, section 14, "Renewal").
//!
//! At 40 of 60 days of the certificate's life (two thirds of it, whatever its length) `pledge serve` asks the site's
//! signer, `vpn.signer` of the bundle, to renew it with the certificate itself, as step-ca does: `POST /renew` over TLS
//! with the certificate and the VPN key as the client's identity. The signer's own TLS certificate is checked under the
//! bundle's `vpn.client_ca`. The answer passes the checks of every certificate ([`VpnCertificate::check`]) and is kept
//! like the file's: the site's profile is written again, and the person is told on pledge's terminal that a renewed
//! profile waits (`pledge vpn profile` opens it; `pledge status` shows it).
//!
//! What the signer answers is read in one place, [`verdict`]: a renewal it refuses is a state of its own, which pledge
//! says once and does not try again; a signer that cannot be reached is tried again an hour later.

use std::io::{self, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use p_act::Timestamp;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{AlertDescription, ClientConfig, ClientConnection, RootCertStore};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;

use crate::setup_code::wipe;
use crate::shared::Shared;
use crate::vpn::Vpn;
use crate::vpn_certificate::{Held, POINT_BYTES, Refused, VpnCertificate};
use crate::vpn_key::{DIR_NAME, FILE_NAME as KEY_FILE, VpnKey, read};
use crate::vpn_state::{Kept, Site, Via, keep, kept, site_of};
use crate::x509::pem_certificate;

/// How often `pledge serve` looks whether a renewal is due.
pub(crate) const CHECK: Duration = Duration::from_secs(300);
/// A renewal that could not be made, because the signer was not reached or answered with an error, is tried again after
/// this.
const RETRY_SECONDS: i64 = 3600;
/// The signer is asked at this much of the certificate's life: 40 of 60 days.
const RENEW_AT: (i64, i64) = (2, 3);
/// How long the signer may take for a step of the connection, and for all of it.
const WAIT: Duration = Duration::from_secs(30);
const TOTAL: Duration = Duration::from_secs(90);
/// An answer is a certificate chain in JSON, far below this.
const MAX_ANSWER: usize = 64 * 1024;
const MAX_KEY_BYTES: usize = 1024;

/// How a renewal stands. Kept in memory: after a start of `pledge serve` the certificate is tried once more.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) enum State {
    /// Nothing is wrong: either not due yet, or done.
    #[default]
    Waiting,
    /// The last try failed for a reason that may pass; the next is an hour after `at`.
    Retrying { at: i64, why: String, cause: &'static str },
    /// The signer refuses to renew the certificate that starts at `for_start`: the person has to enrol again.
    Refused { for_start: i64, why: String, cause: &'static str },
    /// The signer answered, and what it answered fails a check: not a certificate pledge takes.
    Unusable { for_start: i64, why: String, cause: &'static str },
    /// The certificate that starts at `for_start` has ended: nothing is renewed after the end.
    Expired { for_start: i64 },
}

/// What a renewal has come to, for `pledge status`.
#[derive(Default)]
pub struct Renewal {
    state: Mutex<State>,
}

impl Renewal {
    pub(crate) fn get(&self) -> State {
        self.state.lock().map(|state| state.clone()).unwrap_or_default()
    }

    fn set(&self, state: State) {
        if let Ok(mut held) = self.state.lock() {
            *held = state;
        }
    }
}

/// What `pledge status` says of the renewal of the certificate pledge holds; `null` where it holds none.
#[must_use]
pub(crate) fn status(shared: &Shared) -> Value {
    let Ok(Some(held)) = kept(shared.state_dir()) else { return Value::Null };
    let now = shared.now().unix();
    let (start, end) = (held.not_before.unix(), held.not_after.unix());
    let due = due(start, end);
    let time = |at: i64| Timestamp::from_unix(at).map(|at| at.to_string());
    let (state, why, cause) = match shared.renewal.get() {
        _ if now >= end => ("expired", None, Some("ended")),
        State::Refused { for_start, why, cause } if for_start == start => ("refused", Some(why), Some(cause)),
        State::Unusable { for_start, why, cause } if for_start == start => ("unusable", Some(why), Some(cause)),
        State::Retrying { why, cause, .. } => ("retrying", Some(why), Some(cause)),
        _ if now >= due => ("due", None, Some("not-tried")),
        _ => ("scheduled", None, None),
    };
    json!({"state": state, "cause": cause, "why": why, "due": time(due), "not_after": time(end)})
}

/// The moment a certificate valid from `start` to `end` (unix seconds) is renewed.
fn due(start: i64, end: i64) -> i64 {
    start.saturating_add(end.saturating_sub(start).saturating_mul(RENEW_AT.0) / RENEW_AT.1)
}

/// The stream a renewal talks over. A test hands it a socket of its own.
pub(crate) trait Stream: Read + Write {}
impl<T: Read + Write> Stream for T {}

/// How the signer is reached.
pub(crate) trait Dial {
    /// A stream to `host`, port `port`, with timeouts set.
    ///
    /// # Errors
    ///
    /// Why the signer was not reached.
    fn connect(&self, host: &str, port: u16) -> io::Result<Box<dyn Stream>>;
}

/// TCP, as it is.
pub(crate) struct Net;

impl Dial for Net {
    fn connect(&self, host: &str, port: u16) -> io::Result<Box<dyn Stream>> {
        let mut last = io::Error::new(io::ErrorKind::NotFound, "the name gives no address");
        for address in (host, port).to_socket_addrs()? {
            match TcpStream::connect_timeout(&address, WAIT) {
                Ok(stream) => {
                    stream.set_read_timeout(Some(WAIT))?;
                    stream.set_write_timeout(Some(WAIT))?;
                    return Ok(Box::new(stream));
                }
                Err(e) => last = e,
            }
        }
        Err(last)
    }
}

/// `pledge serve`'s thread: looks every [`CHECK`] whether a renewal is due.
pub(crate) fn run(shared: &Shared) {
    loop {
        std::thread::sleep(CHECK);
        step(shared, &Net);
    }
}

/// What a renewal needs of what pledge holds, read together under the lock a key is made under.
struct Holding {
    site: Site,
    point: [u8; POINT_BYTES],
    /// The VPN key, in PKCS#8. Wiped when the renewal is over.
    key: Vec<u8>,
    kept: Kept,
}

fn holding(shared: &Shared) -> Result<Option<Holding>, String> {
    let _making = shared.lock_making().map_err(|_| "pledge's lock is poisoned".to_owned())?;
    let state = shared.state_dir();
    let Some(site) = site_of(state).map_err(|e| e.to_string())? else { return Ok(None) };
    let Some(held) = kept(state).map_err(|e| e.to_string())? else { return Ok(None) };
    let Some(key) = VpnKey::held(state).map_err(|e| e.to_string())? else { return Ok(None) };
    let point = <[u8; POINT_BYTES]>::try_from(key.point()).map_err(|_| "the VPN key is no P-256 key".to_owned())?;
    if held.key != point {
        return Err("the certificate pledge holds is not for the VPN key pledge holds".into());
    }
    let key = read(&state.join(DIR_NAME).join(KEY_FILE), MAX_KEY_BYTES).map_err(|e| e.to_string())?;
    Ok(Some(Holding { site, point, key, kept: held }))
}

/// One look: renews the certificate if it is due and nothing holds the renewal back, and tells the subscribers if the
/// VPN's state is another than it was.
pub(crate) fn step(shared: &Shared, dial: &dyn Dial) {
    look(shared, dial);
    shared.vpn_changed();
}

fn look(shared: &Shared, dial: &dyn Dial) {
    let now = shared.now().unix();
    let mut held = match holding(shared) {
        Ok(Some(held)) => held,
        Ok(None) => return,
        Err(why) => return later(shared, now, &why, LOCAL),
    };
    renew(shared, dial, &held, now);
    wipe(&mut held.key);
}

fn renew(shared: &Shared, dial: &dyn Dial, held: &Holding, now: i64) {
    let site = &held.site.site;
    let (start, end) = (held.kept.not_before.unix(), held.kept.not_after.unix());
    if now >= end {
        if shared.renewal.get() != (State::Expired { for_start: start }) {
            shared.renewal.set(State::Expired { for_start: start });
            eprintln!(
                "pledge: the VPN certificate of {site} ended on {} and is not renewed after its end. {}",
                held.kept.not_after,
                enrol_again(),
            );
        }
        return;
    }
    if now < due(start, end) {
        return;
    }
    match shared.renewal.get() {
        State::Refused { for_start, .. } | State::Unusable { for_start, .. } if for_start == start => return,
        State::Retrying { at, .. } if now < at.saturating_add(RETRY_SECONDS) => return,
        _ => {}
    }
    match verdict(ask(&held.site.vpn, held, dial, now)) {
        Verdict::Issued([person, intermediate]) => {
            match keep_renewed(shared, &held.point, [&person, &intermediate], held.kept.not_after) {
                Ok(told) => {
                    shared.renewal.set(State::Waiting);
                    for line in told {
                        eprintln!("pledge: {line}");
                    }
                }
                Err(NotKept::Check(refused)) => {
                    let why = format!("what the signer answered is not a certificate pledge takes: {refused}");
                    shared.event("vpn-renewal-refused", json!({"site": site, "why": bounded(&why)}));
                    eprintln!(
                        "pledge: the VPN certificate of {site} is not renewed: {why}. The profile and the certificate pledge \
                         holds stay; tell an administrator. pledge does not try again until it is started again."
                    );
                    shared.renewal.set(State::Unusable {
                        for_start: start,
                        why: bounded(&why),
                        cause: crate::vpn_state::code_of(&refused).as_str(),
                    });
                }
                Err(NotKept::Other(why)) => later(shared, now, &why, LOCAL),
            }
        }
        Verdict::Refused(why, cause) => {
            shared.event("vpn-renewal-refused", json!({"site": site, "why": bounded(&why)}));
            eprintln!(
                "pledge: the signer refuses to renew the VPN certificate of {site} ({why}). {} The profile `{site} VPN` \
                 stays until the certificate ends on {}. pledge does not try again.",
                enrol_again(),
                held.kept.not_after,
            );
            shared.renewal.set(State::Refused { for_start: start, why: bounded(&why), cause });
        }
        Verdict::Later(why, cause) => later(shared, now, &why, cause),
    }
}

/// A renewal that did not work out and may another time: said when the reason is a new one, tried again an hour after.
fn later(shared: &Shared, now: i64, why: &str, cause: &'static str) {
    let why = bounded(why);
    if !matches!(shared.renewal.get(), State::Retrying { why: ref said, .. } if *said == why) {
        eprintln!("pledge: the VPN certificate is not renewed: {why}; trying again in about an hour");
    }
    shared.renewal.set(State::Retrying { at: now, why, cause });
}

fn bounded(text: &str) -> String {
    crate::outside::bounded(text, 300)
}

fn enrol_again() -> &'static str {
    "The person has to enrol again: ask an administrator for a new bundle and one-time code, and run `pledge setup` \
     with them (it keeps the VPN key)."
}

/// Why an answer was not kept.
enum NotKept {
    /// It fails a check of section 14.
    Check(Refused),
    /// Something pledge keeps could not be read or written, or has changed since.
    Other(String),
}

/// Keeps the signer's answer, where it passes the checks, like a certificate of the file, and returns what the person
/// is told.
fn keep_renewed(
    shared: &Shared,
    point: &[u8; POINT_BYTES],
    chain: [&str; 2],
    old_end: Timestamp,
) -> Result<Vec<String>, NotKept> {
    // What was read before the exchange may have changed during it: a certificate taken from a file, a key retired.
    let _making = shared.lock_making().map_err(|_| NotKept::Other("pledge's lock is poisoned".into()))?;
    let state = shared.state_dir();
    let other = |e: &dyn std::fmt::Display| NotKept::Other(e.to_string());
    let site = site_of(state).map_err(|e| other(&e))?.ok_or_else(|| other(&"the VPN was retired meanwhile"))?;
    let key = VpnKey::held(state).map_err(|e| other(&e))?.ok_or_else(|| other(&"the VPN key was retired meanwhile"))?;
    if key.point() != point {
        return Err(other(&"the VPN key changed meanwhile"));
    }
    let start = kept(state).map_err(|e| other(&e))?.filter(|held| held.key == *point).map(|held| held.not_before);
    let held = Held { person: &site.person, vpn: &site.vpn, key: point, start };
    let taken = VpnCertificate::check(chain, &held, shared.now()).map_err(NotKept::Check)?;
    let put = keep(shared, &site, point, &taken, Via::Renewal(old_end)).map_err(|code| other(&code.as_str()))?;
    let name = &site.site;
    let mut told = vec![format!("The VPN certificate of {name} is renewed, and now ends on {}.", taken.not_after)];
    if put.profile.is_some() {
        told.push(format!(
            "The profile `{name} VPN` is written again and waits: run `pledge vpn profile`, which opens it."
        ));
        told.push(format!(
            "Install it in System Settings before the old certificate ends on {old_end}, or the VPN goes down; \
             `pledge status` shows that it waits."
        ));
    } else {
        told.push("Profiles are written on a Mac only.".into());
    }
    Ok(told)
}

/// What the signer answered.
enum Reply {
    /// An HTTP answer.
    Http { status: u16, body: Vec<u8> },
    /// The TLS connection failed.
    Tls(io::Error),
    /// Anything else, with the code of `cause`: not reached, no answer in time, not an HTTP answer.
    Other(String, &'static str),
}

/// What pledge does with it.
enum Verdict {
    /// The renewed certificate and the intermediate, one PEM each.
    Issued([String; 2]),
    /// The signer will not renew this certificate, with the code of the cause. The person has to enrol again.
    Refused(String, &'static str),
    /// Not now; another time may work, with the code of the cause.
    Later(String, &'static str),
}

#[derive(Deserialize)]
struct Issued {
    crt: String,
    ca: String,
}

#[derive(Deserialize)]
struct Said {
    message: Option<String>,
}

/// The one place where the signer's answer is read into what pledge does. step-ca answers a renewal with 201 and
/// `{"crt": ..., "ca": ...}`; for a certificate it will not renew it answers 401 or 403 (revoked, or no longer allowed)
/// or 400, or ends the TLS connection with an alert that names the certificate. Everything else is taken for a fault
/// that may pass.
fn verdict(reply: Reply) -> Verdict {
    match reply {
        Reply::Http { status: 200 | 201, body } => match serde_json::from_slice::<Issued>(&body) {
            Ok(Issued { crt, ca }) => Verdict::Issued([crt, ca]),
            Err(_) => Verdict::Later("the signer's answer is not what a renewal is answered with".into(), UNEXPECTED),
        },
        Reply::Http { status: status @ (400 | 401 | 403), body } => {
            let message = serde_json::from_slice::<Said>(&body).ok().and_then(|said| said.message);
            let message = message.map_or_else(String::new, |message| format!(": {}", bounded(&message)));
            Verdict::Refused(format!("it answered {status}{message}"), "rejected")
        }
        Reply::Http { status, .. } => Verdict::Later(format!("the signer answered {status}"), UNEXPECTED),
        Reply::Tls(e) => match e.get_ref().and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::AlertReceived(
                alert @ (AlertDescription::BadCertificate
                | AlertDescription::UnsupportedCertificate
                | AlertDescription::CertificateRevoked
                | AlertDescription::CertificateExpired
                | AlertDescription::CertificateUnknown
                | AlertDescription::UnknownCA
                | AlertDescription::AccessDenied),
            )) => Verdict::Refused(format!("it does not accept the certificate: {alert:?}"), alert_cause(*alert)),
            _ => Verdict::Later(format!("the TLS connection to the signer failed: {e}"), "tls"),
        },
        Reply::Other(why, cause) => Verdict::Later(why, cause),
    }
}

/// The cause of a renewal that did not work out because of something here: pledge's own files, or the bundle's signer.
const LOCAL: &str = "local";
/// The cause of an answer that is none of the two a renewal is answered with.
const UNEXPECTED: &str = "unexpected-status";

/// The code of the TLS alert with which the signer refuses the certificate.
fn alert_cause(alert: AlertDescription) -> &'static str {
    match alert {
        AlertDescription::CertificateRevoked => "revoked",
        AlertDescription::CertificateExpired => "expired",
        AlertDescription::CertificateUnknown | AlertDescription::UnknownCA => "unknown-certificate",
        AlertDescription::AccessDenied => "rejected",
        _ => "bad-certificate",
    }
}

/// The time rustls checks certificates at: pledge's clock, as it stood when the renewal began.
#[derive(Debug)]
struct At(i64);

impl rustls::time_provider::TimeProvider for At {
    fn current_time(&self) -> Option<UnixTime> {
        u64::try_from(self.0).ok().map(|seconds| UnixTime::since_unix_epoch(Duration::from_secs(seconds)))
    }
}

fn client_config(vpn: &Vpn, held: &Holding, now: i64) -> Result<Arc<ClientConfig>, String> {
    let root = pem_certificate(&vpn.client_ca).ok_or("the VPN's CA does not read as a certificate")?;
    let mut roots = RootCertStore::empty();
    roots.add(root).map_err(|e| e.to_string())?;
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let chain = held.kept.chain.iter().map(|der| CertificateDer::from(der.clone())).collect();
    let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(held.key.clone()));
    let config = ClientConfig::builder_with_details(provider, Arc::new(At(now)))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_root_certificates(roots)
        .with_client_auth_cert(chain, key)
        .map_err(|e| e.to_string())?;
    Ok(Arc::new(config))
}

/// `host`, the port and the authority of a signer's address (`https://<DNS name>[:<port>]`).
fn signer_parts(signer: &str) -> Option<(&str, u16, &str)> {
    let authority = signer.strip_prefix("https://")?;
    match authority.split_once(':') {
        Some((host, port)) => Some((host, port.parse().ok()?, authority)),
        None => Some((authority, 443, authority)),
    }
}

/// Asks the signer to renew the certificate in `held`, over `dial`, with the certificate and the VPN key as the
/// client's identity.
fn ask(vpn: &Vpn, held: &Holding, dial: &dyn Dial, now: i64) -> Reply {
    let Some((host, port, authority)) = signer_parts(&vpn.signer) else {
        return Reply::Other("the bundle's signer is no address pledge can use".into(), LOCAL);
    };
    let config = match client_config(vpn, held, now) {
        Ok(config) => config,
        Err(why) => return Reply::Other(format!("pledge cannot make the connection: {why}"), LOCAL),
    };
    let Ok(name) = ServerName::try_from(host.to_owned()) else {
        return Reply::Other("the bundle's signer is no name a certificate can have".into(), LOCAL);
    };
    let mut wire = match dial.connect(host, port) {
        Ok(wire) => wire,
        Err(e) => return Reply::Other(format!("the signer {host} cannot be reached: {e}"), "unreachable"),
    };
    let mut connection = match ClientConnection::new(config, name) {
        Ok(connection) => connection,
        Err(e) => return Reply::Tls(io::Error::other(e)),
    };
    let mut tls = rustls::Stream::new(&mut connection, &mut wire);
    let request = format!(
        "POST /renew HTTP/1.1\r\nHost: {authority}\r\nUser-Agent: pledge\r\nAccept: application/json\r\n\
         Content-Length: 0\r\nConnection: close\r\n\r\n"
    );
    if let Err(e) = tls.write_all(request.as_bytes()).and_then(|()| tls.flush()) {
        return Reply::Tls(e);
    }
    let end = Instant::now() + TOTAL;
    let mut answer = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        if Instant::now() > end {
            return Reply::Other("the signer did not answer in time".into(), "timed-out");
        }
        match tls.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => answer.extend_from_slice(&chunk[..n]),
            // The signer closed without a TLS close: what came is judged as it stands.
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) => {
                return Reply::Other("the signer did not answer in time".into(), "timed-out");
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Reply::Tls(e),
        }
        if answer.len() > MAX_ANSWER {
            return Reply::Other("the signer's answer is longer than a renewal's".into(), UNEXPECTED);
        }
    }
    match http(&answer) {
        Some((status, body)) => Reply::Http { status, body },
        None => Reply::Other("the signer's answer is not a whole HTTP answer".into(), UNEXPECTED),
    }
}

/// The status and the body of an HTTP/1.1 answer that has come whole.
fn http(answer: &[u8]) -> Option<(u16, Vec<u8>)> {
    let split = answer.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&answer[..split]).ok()?;
    let body = &answer[split + 4..];
    let mut lines = head.split("\r\n");
    let status = lines.next()?;
    let status = status.strip_prefix("HTTP/1.")?.split(' ').nth(1)?.parse::<u16>().ok()?;
    let header = |wanted: &str| {
        lines
            .clone()
            .filter_map(|line| line.split_once(':'))
            .find(|(name, _)| name.trim().eq_ignore_ascii_case(wanted))
            .map(|(_, value)| value.trim().to_owned())
    };
    if header("transfer-encoding").is_some_and(|value| value.to_ascii_lowercase().contains("chunked")) {
        return Some((status, dechunk(body)?));
    }
    match header("content-length") {
        Some(length) => {
            let length = length.parse::<usize>().ok()?;
            (body.len() >= length).then(|| (status, body[..length].to_vec()))
        }
        None => Some((status, body.to_vec())),
    }
}

/// The body of a chunked answer, if every chunk and the last one are there.
fn dechunk(mut rest: &[u8]) -> Option<Vec<u8>> {
    let mut body = Vec::new();
    loop {
        let line_end = rest.windows(2).position(|window| window == b"\r\n")?;
        let size = std::str::from_utf8(&rest[..line_end]).ok()?.split(';').next()?.trim();
        let size = usize::from_str_radix(size, 16).ok()?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            return Some(body);
        }
        if rest.len() < size + 2 {
            return None;
        }
        body.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renewal_is_due_at_40_of_60_days_of_the_certificates_life() {
        let day = 86_400;
        assert_eq!(due(1_000, 1_000 + 60 * day), 1_000 + 40 * day);
        assert_eq!(due(1_000, 1_000), 1_000);
    }

    #[test]
    fn an_answer_is_read_whole_or_not_at_all_with_or_without_chunks() {
        let plain = b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\ncontent-length: 5\r\n\r\nhello";
        assert_eq!(http(plain), Some((201, b"hello".to_vec())));
        let chunked = b"HTTP/1.1 201 Created\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nhel\r\n2\r\nlo\r\n0\r\n\r\n";
        assert_eq!(http(chunked), Some((201, b"hello".to_vec())));
        assert_eq!(http(&plain[..plain.len() - 1]), None, "a body that stops short");
        assert_eq!(http(&chunked[..chunked.len() - 8]), None, "a chunked body without its end");
        assert_eq!(http(b"SSH-2.0-OpenSSH\r\n\r\n"), None);
    }

    #[test]
    fn what_the_signer_answers_is_read_in_one_place_a_refusal_is_not_a_fault_that_passes() {
        let http = |status, body: &str| Reply::Http { status, body: body.as_bytes().to_vec() };
        let crt = r#"{"crt":"A","ca":"B"}"#;
        assert!(matches!(verdict(http(201, crt)), Verdict::Issued([a, b]) if (a.as_str(), b.as_str()) == ("A", "B")));
        for status in [400, 401, 403] {
            let Verdict::Refused(why, "rejected") =
                verdict(http(status, r#"{"status":401,"message":"certificate is revoked"}"#))
            else {
                panic!("{status} is a refusal")
            };
            assert!(why.contains("certificate is revoked") && why.contains(&status.to_string()), "{why}");
        }
        for status in [404, 429, 500, 502, 503] {
            assert!(matches!(verdict(http(status, "")), Verdict::Later(..)), "{status}");
        }
        assert!(matches!(verdict(http(201, "not json")), Verdict::Later(..)));
        let alert = |alert| Reply::Tls(io::Error::new(io::ErrorKind::InvalidData, rustls::Error::AlertReceived(alert)));
        assert!(matches!(verdict(alert(AlertDescription::CertificateRevoked)), Verdict::Refused(_, "revoked")));
        assert!(matches!(verdict(alert(AlertDescription::InternalError)), Verdict::Later(_, "tls")));
        assert!(matches!(verdict(Reply::Other("down".into(), "unreachable")), Verdict::Later(_, "unreachable")));
    }
}
