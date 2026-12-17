//! The HTTP transport of `pact` (`crates/p-act/doc/pact.md`, "Toward a service"), on `ureq` 3, blocking: one agent and one
//! connection per call, a thread per waiting call.
//!
//! What it does, and what `ureq`'s defaults would otherwise do and are switched off: only the configured
//! URL; **no redirect** is followed (a redirect is `unavailable`); **no proxy** from the environment; **no
//! `User-Agent`** and **no `Accept-Encoding`**; the headers `Content-Type: application/json`, `Accept:
//! application/json, text/event-stream` and `MCP-Protocol-Version: 2025-06-18`, and no `Origin`. The
//! deadline is not a timeout here: a verb is waited for as long as the service keeps the stream alive. What
//! ends a call is **45 seconds without a byte** (`ureq`'s `timeout_per_read`, which restarts at each read),
//! a connection that ends, a response over the limits, or the model's cancel (`Agent::shutdown`, which
//! closes the connection: the service's cancel).
//!
//! The reading of a response (`read_answer`, `read_sse`, `interpret`) is separate from the sockets and is
//! tested without them.

use super::Service;
use super::transport::{CancelToken, Transport, TransportError};
use serde_json::Value;
use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

/// No byte for this long ends the call: the service sends a comment line at least every 15 seconds.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(45);
/// Making the connection takes at most this long.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// The final JSON-RPC message is at most this long: a verb's answer is capped at 1 MiB of lines, and
/// wrapped in JSON-RPC every `"` is doubled.
pub const MAX_ANSWER_MESSAGE: usize = 4 * 1024 * 1024;
/// The notifications and events of a stream that are not the answer are at most this long together.
pub const MAX_STREAM_EXTRAS: usize = 64 * 1024;
/// The body of an error response is read up to this much.
pub const MAX_ERROR_BODY: usize = 64 * 1024;
/// The head of a response is at most this long.
pub const MAX_RESPONSE_HEAD: usize = 16 * 1024;
/// The protocol revision `pact` speaks to services.
pub const PROTOCOL_VERSION: &str = "2025-06-18";

fn lost(why: impl Into<String>) -> TransportError {
    TransportError::Lost(why.into())
}

/// Read at most `limit` bytes of `r`; `None` if there is more.
fn read_capped(r: impl Read, limit: usize) -> Result<Option<Vec<u8>>, std::io::Error> {
    let mut out = Vec::new();
    r.take(limit as u64 + 1).read_to_end(&mut out)?;
    Ok((out.len() <= limit).then_some(out))
}

/// Whether `value` is the JSON-RPC response (a `result` or an `error`) to the request `id`.
fn is_response_to(value: &Value, id: &Value) -> bool {
    value.is_object() && value.get("id") == Some(id) && (value.get("result").is_some() || value.get("error").is_some())
}

/// A body of `application/json`: the one JSON-RPC response.
fn read_json_answer(body: impl Read, id: &Value) -> Result<Value, TransportError> {
    let bytes = read_capped(body, MAX_ANSWER_MESSAGE)
        .map_err(|e| lost(format!("the body broke off: {e}")))?
        .ok_or_else(|| lost("the answer is over the limit"))?;
    let value: Value = p_ermit::json::parse_slice(&bytes)
        .map_err(|e| lost(format!("the body is not JSON without a repeated key: {e}")))?;
    if is_response_to(&value, id) { Ok(value) } else { Err(lost("the body is not the answer to this request")) }
}

/// A body of `text/event-stream`: comment lines and notifications are ignored, and the first event that
/// is the JSON-RPC response to `id` is the answer. The stream ends with it or without it.
pub(crate) fn read_sse(mut stream: impl BufRead, id: &Value) -> Result<Value, TransportError> {
    let mut data = String::new();
    let mut extras = 0usize;
    let dispatch = |data: &mut String, extras: &mut usize| -> Result<Option<Value>, TransportError> {
        if data.is_empty() {
            return Ok(None);
        }
        let event = std::mem::take(data);
        match p_ermit::json::parse(&event) {
            Ok(v) if is_response_to(&v, id) => Ok(Some(v)),
            // A notification, or something else: ignored, within a budget.
            _ => {
                *extras += event.len();
                if *extras > MAX_STREAM_EXTRAS {
                    Err(lost("the stream sent more than it should besides the answer"))
                } else {
                    Ok(None)
                }
            }
        }
    };
    loop {
        // A line is at most the answer's limit plus its field name.
        let mut line = Vec::new();
        let n = (&mut stream)
            .take(MAX_ANSWER_MESSAGE as u64 + 16)
            .read_until(b'\n', &mut line)
            .map_err(|e| lost(format!("the stream broke off: {e}")))?;
        if n == 0 {
            return match dispatch(&mut data, &mut extras)? {
                Some(v) => Ok(v),
                None => Err(lost("the stream ended without an answer")),
            };
        }
        if !line.ends_with(b"\n") && line.len() > MAX_ANSWER_MESSAGE {
            return Err(lost("a line of the stream is over the limit"));
        }
        let text = String::from_utf8_lossy(line.strip_suffix(b"\n").unwrap_or(&line));
        let text = text.strip_suffix('\r').unwrap_or(&text);
        if text.is_empty() {
            if let Some(v) = dispatch(&mut data, &mut extras)? {
                return Ok(v);
            }
        } else if let Some(field) = text.strip_prefix("data:") {
            if !data.is_empty() {
                data.push('\n');
            }
            data.push_str(field.strip_prefix(' ').unwrap_or(field));
            if data.len() > MAX_ANSWER_MESSAGE {
                return Err(lost("an event of the stream is over the limit"));
            }
        }
        // A comment (`:`) or another field (`event:`, `id:`, `retry:`) is ignored; the read itself kept the connection alive.
    }
}

/// What a response means. `retry_after`: it has that header.
pub(crate) fn interpret(
    status: u16,
    content_type: &str,
    retry_after: bool,
    body: impl Read,
    id: &Value,
) -> Result<Value, TransportError> {
    match status {
        200..=299 => {
            let media = content_type.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
            match media.as_str() {
                "application/json" => read_json_answer(body, id),
                "text/event-stream" => read_sse(BufReader::new(body), id),
                _ => {
                    Err(TransportError::Unavailable(format!("the answer is {status} with an unexpected content type")))
                }
            }
        }
        300..=399 => Err(TransportError::Unavailable("the service redirected; redirects are not followed".into())),
        503 if retry_after => Err(TransportError::TryLater),
        _ => {
            // A JSON-RPC error in the body (the service refuses a call it will not take with `400` and one) is passed on to be
            // mapped; anything else is the transport's.
            let parsed =
                read_capped(body, MAX_ERROR_BODY).ok().flatten().and_then(|b| p_ermit::json::parse_slice(&b).ok());
            match parsed {
                Some(v) if v.get("error").is_some() => Ok(v),
                _ => Err(TransportError::Unavailable(format!("the service answered {status}"))),
            }
        }
    }
}

/// The HTTP transport.
#[derive(Debug, Clone)]
pub struct HttpTransport {
    tls_root: Option<String>,
    /// The site CA's revocation list: `https` services whose certificate it revokes are `unavailable`, nothing sent.
    tls_crl: Option<crate::tls_crl::TlsCrl>,
    idle: Duration,
    connect: Duration,
    /// Tests only: where the bytes go instead of a TCP connection (`testnet`).
    #[cfg(all(test, feature = "pact-tls"))]
    dial: Option<super::testnet::Dial>,
}

impl HttpTransport {
    /// `tls_root`: the PEM certificate that `https` services are verified against.
    #[must_use]
    pub fn new(tls_root: Option<String>) -> HttpTransport {
        HttpTransport {
            tls_root,
            tls_crl: None,
            idle: IDLE_TIMEOUT,
            connect: CONNECT_TIMEOUT,
            #[cfg(all(test, feature = "pact-tls"))]
            dial: None,
        }
    }

    /// The revocation list the certificates of `https` services are checked against (its signature under the root is the
    /// caller's to have checked, as the bundle does). It is used also past its `nextUpdate`.
    #[must_use]
    pub fn with_tls_crl(mut self, list: Option<crate::tls_crl::TlsCrl>) -> HttpTransport {
        self.tls_crl = list;
        self
    }

    /// Tests only: the same transport, its bytes going over `dial` (a Unix socket) under the real TLS layer.
    #[cfg(all(test, feature = "pact-tls"))]
    #[must_use]
    pub(crate) fn with_dial(mut self, dial: super::testnet::Dial) -> HttpTransport {
        self.dial = Some(dial);
        self
    }

    /// Other timeouts, for tests.
    #[must_use]
    pub fn with_timeouts(mut self, idle: Duration, connect: Duration) -> HttpTransport {
        self.idle = idle;
        self.connect = connect;
        self
    }

    fn agent(&self, https: bool) -> Result<ureq::Agent, TransportError> {
        #[allow(unused_mut)]
        let mut config = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent("")
            .accept_encoding("")
            .max_response_header_size(MAX_RESPONSE_HEAD)
            .timeout_connect(Some(self.connect))
            .timeout_per_read(Some(self.idle))
            .https_only(https);
        if https {
            #[cfg(feature = "pact-tls")]
            {
                config = config.tls_config(self.tls_config()?);
            }
            #[cfg(not(feature = "pact-tls"))]
            {
                let _ = &self.tls_root;
                return Err(TransportError::NotSent("this pact was built without TLS (feature pact-tls)".into()));
            }
        }
        #[cfg(feature = "pact-tls")]
        let crl = self.crl_connector(https)?;
        #[cfg(all(test, feature = "pact-tls"))]
        if let Some(dial) = &self.dial {
            return Ok(match crl {
                Some(tls) => ureq::Agent::with_parts(
                    config.build(),
                    super::testnet::connector_with_crl(dial, tls),
                    super::testnet::resolver(),
                ),
                None => {
                    ureq::Agent::with_parts(config.build(), super::testnet::connector(dial), super::testnet::resolver())
                }
            });
        }
        #[cfg(feature = "pact-tls")]
        if let Some(connector) = crl {
            use ureq::unversioned::transport::{Connector as _, TcpConnector};
            return Ok(ureq::Agent::with_parts(
                config.build(),
                TcpConnector::default().chain(connector),
                ureq::unversioned::resolver::DefaultResolver::default(),
            ));
        }
        Ok(ureq::Agent::new_with_config(config.build()))
    }

    /// The TLS layer that checks the list, for a call to an `https` service when the bundle has one. `ureq`'s own TLS layer has
    /// no place for a list (`p_act::https::CrlTlsConnector`).
    #[cfg(feature = "pact-tls")]
    fn crl_connector(&self, https: bool) -> Result<Option<crate::https::CrlTlsConnector>, TransportError> {
        let (true, Some(list), Some(root)) = (https, &self.tls_crl, &self.tls_root) else { return Ok(None) };
        let config = crate::https::client_config_with_crl(root, list.der())
            .map_err(|e| TransportError::NotSent(e.to_string()))?;
        Ok(Some(crate::https::CrlTlsConnector::new(config)))
    }

    #[cfg(feature = "pact-tls")]
    fn tls_config(&self) -> Result<ureq::tls::TlsConfig, TransportError> {
        let root = self
            .tls_root
            .as_deref()
            .ok_or_else(|| TransportError::NotSent("an https service needs a TLS root".into()))?;
        // The one place the https rules are made: TLS 1.3 only, the one root, `ureq` pinned (`p_act::https`).
        crate::https::tls_config(root).map_err(|e| TransportError::NotSent(e.to_string()))
    }
}

/// What an error without a response means. Anything that is not certain is a lost answer: the request may have reached
/// the service.
fn failure(e: &ureq::Error) -> TransportError {
    let text = e.to_string();
    if not_sent(e) {
        TransportError::NotSent(text)
    } else if not_reached(e) {
        TransportError::NotReached(text)
    } else {
        lost(text)
    }
}

/// Which errors mean nothing was sent, without saying that the service could not be reached.
fn not_sent(e: &ureq::Error) -> bool {
    use ureq::Error as E;
    match e {
        E::HostNotFound
        | E::ConnectionFailed
        | E::BadUri(_)
        | E::InvalidProxyUrl
        | E::Tls(_)
        | E::RequireHttpsOnly(_)
        | E::TlsRequired
        | E::ConnectProxyFailed(_)
        | E::Http(_) => true,
        E::Timeout(t) => matches!(t, ureq::Timeout::Resolve),
        E::Io(io) => is_handshake_refusal(io),
        _ => false,
    }
}

/// Which errors mean that no connection came about. `ureq` gives a name that does not resolve no kind of its own, and its
/// connect timeout covers the TLS handshake: the first is not here, and a peer that stalls in the handshake is.
fn not_reached(e: &ureq::Error) -> bool {
    use ureq::Error as E;
    match e {
        E::Timeout(t) => matches!(t, ureq::Timeout::Connect),
        // `ureq` reports a failed connect as a plain I/O error. These kinds can only come from making the connection
        // (a refused or unreachable address, or an environment that does not allow it); a reset, a broken pipe or a
        // timeout can come from a request that was sent, and are a lost answer.
        E::Io(io) => matches!(
            io.kind(),
            std::io::ErrorKind::ConnectionRefused
                | std::io::ErrorKind::HostUnreachable
                | std::io::ErrorKind::NetworkUnreachable
                | std::io::ErrorKind::NetworkDown
                | std::io::ErrorKind::AddrNotAvailable
                | std::io::ErrorKind::PermissionDenied
        ),
        _ => false,
    }
}

/// A TLS handshake that failed because the service's certificate was refused (unknown issuer, not valid for
/// the name, expired) or the peer cannot speak what we do: the request was not sent.
#[cfg(feature = "pact-tls")]
fn is_handshake_refusal(io: &std::io::Error) -> bool {
    io.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()).is_some_and(|e| {
        matches!(
            e,
            rustls::Error::InvalidCertificate(_)
                | rustls::Error::NoCertificatesPresented
                | rustls::Error::PeerIncompatible(_)
                | rustls::Error::UnsupportedNameType
                // A server that speaks only TLS 1.2 (or has nothing in common with our suites) says so with an alert in
                // the handshake, before any request exists.
                | rustls::Error::AlertReceived(
                    rustls::AlertDescription::ProtocolVersion
                        | rustls::AlertDescription::HandshakeFailure
                        | rustls::AlertDescription::InsufficientSecurity
                )
        )
    })
}

#[cfg(not(feature = "pact-tls"))]
fn is_handshake_refusal(_: &std::io::Error) -> bool {
    false
}

impl Transport for HttpTransport {
    fn post(&self, service: &Service, request: &Value, cancel: &CancelToken) -> Result<Value, TransportError> {
        let https = service.url.starts_with("https://");
        if !https && !service.url.starts_with("http://") {
            return Err(TransportError::NotSent("the url is not http or https".into()));
        }
        let agent = self.agent(https)?;
        // The model's cancel closes the connection, which is the service's cancel; this thread is in a read.
        let closer = agent.clone();
        cancel.on_cancel(move || closer.shutdown());
        if cancel.is_cancelled() {
            return Err(lost("cancelled"));
        }
        let body = super::canon::bytes(request);
        let id = request.get("id").cloned().unwrap_or(Value::Null);
        let mut response = agent
            .post(&service.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header("MCP-Protocol-Version", PROTOCOL_VERSION)
            .send(&body[..])
            .map_err(|e| if cancel.is_cancelled() { lost("cancelled") } else { failure(&e) })?;
        let status = response.status().as_u16();
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let (content_type, retry_after) = (header("content-type").unwrap_or_default(), header("retry-after").is_some());
        let reader = response.body_mut().with_config().limit(u64::MAX).reader();
        interpret(status, &content_type, retry_after, reader, &id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p_ermit::testing::RefusingPort;
    use serde_json::json;
    use std::io::{Cursor, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::mpsc;
    use std::thread;

    use crate::testing::{HANG_GUARD, recv};

    fn id() -> Value {
        json!(7)
    }

    fn answer() -> String {
        json!({"jsonrpc": "2.0", "id": 7, "result": {"content": [{"type": "text", "text": "x"}]}}).to_string()
    }

    // --- reading, without sockets -------------------------------------------------------------

    #[test]
    fn a_json_body_is_the_answer_if_it_is_for_this_request() {
        let r = interpret(200, "application/json", false, Cursor::new(answer()), &id()).unwrap();
        assert_eq!(r["id"], 7);
        for (content_type, ok) in [
            ("application/json; charset=utf-8", true),
            ("APPLICATION/JSON", true),
            ("text/plain", false),
            ("", false),
            ("application/jsonx", false),
        ] {
            let r = interpret(200, content_type, false, Cursor::new(answer()), &id());
            assert_eq!(r.is_ok(), ok, "{content_type}");
            if !ok {
                assert!(matches!(r, Err(TransportError::Unavailable(_))), "{content_type}");
            }
        }
        // Not JSON, an answer for another request, not a response at all, over the limit: the call was sent and nothing usable came.
        let other = json!({"jsonrpc": "2.0", "id": 8, "result": {}}).to_string();
        let notification = json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {}}).to_string();
        for body in ["not json".to_owned(), other, notification, "[]".to_owned(), String::new()] {
            assert!(
                matches!(
                    interpret(200, "application/json", false, Cursor::new(body.clone()), &id()),
                    Err(TransportError::Lost(_))
                ),
                "{body}"
            );
        }
        let at_limit = format!(r#"{{"jsonrpc":"2.0","id":7,"result":"{}"}}"#, "a".repeat(MAX_ANSWER_MESSAGE - 36));
        assert_eq!(at_limit.len(), MAX_ANSWER_MESSAGE);
        assert!(interpret(200, "application/json", false, Cursor::new(at_limit.clone()), &id()).is_ok());
        assert!(matches!(
            interpret(200, "application/json", false, Cursor::new(format!("{at_limit} ")), &id()),
            Err(TransportError::Lost(_))
        ));
        assert!(matches!(
            interpret(200, "application/json", false, Cursor::new(vec![b'x'; 5 * 1024 * 1024]), &id()),
            Err(TransportError::Lost(_))
        ));
    }

    #[test]
    fn a_stream_is_read_until_the_answer() {
        let a = answer();
        let stream = format!(
            ": keepalive\n\n: keepalive\n\nevent: message\ndata: {{\"jsonrpc\":\"2.0\",\"method\":\"notifications/progress\",\"params\":{{}}}}\n\n: keepalive\n\nid: 1\nretry: 100\ndata: {a}\n\n"
        );
        assert_eq!(read_sse(Cursor::new(stream), &id()).unwrap()["id"], 7);
        // CRLF, no space after the colon, an event split over several data lines, the last event without its blank line.
        assert!(read_sse(Cursor::new(format!("data:{a}\r\n\r\n")), &id()).is_ok());
        // Split inside the string `"2.0"`, wherever the members of the object are: a newline there is not JSON.
        let (first, second) = a.split_at(a.find("2.0").unwrap() + 1);
        assert!(
            read_sse(Cursor::new(format!("data: {first}\ndata: {second}\n\n")), &id()).is_err(),
            "joined with a newline, which JSON does not allow inside a token"
        );
        let split = json!({"jsonrpc": "2.0", "id": 7, "result": {"a": 1}});
        let pretty = serde_json::to_string_pretty(&split).unwrap();
        let multi: String = pretty.lines().map(|l| format!("data: {l}\n")).collect();
        assert!(read_sse(Cursor::new(format!("{multi}\n")), &id()).is_ok(), "an event over several data lines");
        assert!(read_sse(Cursor::new(format!("data: {a}")), &id()).is_ok(), "the last event without its blank line");
        // An answer for another request is a notification as far as this call goes; the stream ending is a lost answer.
        let other = json!({"jsonrpc": "2.0", "id": 99, "result": {}});
        assert!(matches!(read_sse(Cursor::new(format!("data: {other}\n\n")), &id()), Err(TransportError::Lost(_))));
        assert!(matches!(read_sse(Cursor::new(""), &id()), Err(TransportError::Lost(_))));
        assert!(matches!(read_sse(Cursor::new(": keepalive\n\n"), &id()), Err(TransportError::Lost(_))));
        assert!(matches!(read_sse(Cursor::new("data: {\"jsonrpc\":"), &id()), Err(TransportError::Lost(_))));
    }

    #[test]
    fn a_stream_has_limits() {
        // More than 64 KiB of things that are not the answer.
        let note = json!({"jsonrpc": "2.0", "method": "notifications/progress", "params": {"m": "x".repeat(1000)}});
        let flood: String = (0..80).map(|_| format!("data: {note}\n\n")).collect();
        assert!(matches!(
            read_sse(Cursor::new(format!("{flood}data: {}\n\n", answer())), &id()),
            Err(TransportError::Lost(_))
        ));
        let few: String = (0..20).map(|_| format!("data: {note}\n\n")).collect();
        assert!(read_sse(Cursor::new(format!("{few}data: {}\n\n", answer())), &id()).is_ok());
        // Keepalive comments are not counted: they are what keeps the stream alive, however many.
        let alive: String = (0..100_000).map(|_| ": keepalive\n\n").collect();
        assert!(read_sse(Cursor::new(format!("{alive}data: {}\n\n", answer())), &id()).is_ok());
        // One event over the answer's limit, a line over it, and an answer just under it.
        assert!(matches!(
            read_sse(Cursor::new(format!("data: {}\n\n", "a".repeat(MAX_ANSWER_MESSAGE + 100))), &id()),
            Err(TransportError::Lost(_))
        ));
        let big = format!(r#"{{"jsonrpc":"2.0","id":7,"result":"{}"}}"#, "a".repeat(MAX_ANSWER_MESSAGE - 100));
        assert!(read_sse(Cursor::new(format!("data: {big}\n\n")), &id()).is_ok());
        // Several events whose data adds up over the limit are one event.
        let lines: String = (0..60).map(|_| format!("data: {}\n", "a".repeat(100_000))).collect();
        assert!(matches!(read_sse(Cursor::new(format!("{lines}\n")), &id()), Err(TransportError::Lost(_))));
    }

    #[test]
    fn a_stream_that_breaks_off_is_a_lost_answer() {
        struct Breaks(Cursor<Vec<u8>>);
        impl Read for Breaks {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                let n = self.0.read(out)?;
                if n == 0 { Err(std::io::ErrorKind::TimedOut.into()) } else { Ok(n) }
            }
        }
        let r = interpret(200, "text/event-stream", false, Breaks(Cursor::new(b": keepalive\n\n".to_vec())), &id());
        assert!(matches!(r, Err(TransportError::Lost(_))));
        let r = interpret(200, "application/json", false, Breaks(Cursor::new(b"{\"jsonrpc\":".to_vec())), &id());
        assert!(matches!(r, Err(TransportError::Lost(_))));
    }

    #[test]
    fn statuses_map_to_the_transport_errors_of_the_document() {
        let rpc_error = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32602, "message": "x"}}).to_string();
        // 3xx: not followed.
        for status in [301, 302, 307, 308] {
            assert!(
                matches!(interpret(status, "", false, Cursor::new(""), &id()), Err(TransportError::Unavailable(_))),
                "{status}"
            );
        }
        // 503 with Retry-After is "try later"; without it, and the other 5xx and 4xx, unavailable.
        assert_eq!(interpret(503, "", true, Cursor::new(""), &id()), Err(TransportError::TryLater));
        for (status, retry) in
            [(503, false), (500, true), (502, false), (404, false), (405, false), (403, false), (429, true)]
        {
            assert!(
                matches!(
                    interpret(status, "text/html", retry, Cursor::new("<html>"), &id()),
                    Err(TransportError::Unavailable(_))
                ),
                "{status}"
            );
        }
        // A JSON-RPC error in the body of a refusal is handed on to be mapped.
        for status in [400, 500] {
            assert_eq!(
                interpret(status, "application/json", false, Cursor::new(rpc_error.clone()), &id()).unwrap()["error"]["code"],
                -32602
            );
        }
        // But not a body that is not an error, nor a huge one.
        assert!(interpret(400, "application/json", false, Cursor::new(answer()), &id()).is_err());
        assert!(
            interpret(
                400,
                "application/json",
                false,
                Cursor::new(format!("{rpc_error}{}", " ".repeat(MAX_ERROR_BODY))),
                &id()
            )
            .is_err()
        );
        // The text of an error is not in what is returned.
        let e = interpret(500, "text/plain", false, Cursor::new("secret internal text"), &id()).unwrap_err();
        assert!(!format!("{e:?}").contains("secret"));
    }

    // --- real sockets (skipped where a port cannot be bound) -----------------------------------

    /// Under `PACT_REQUIRE_TCP=1` not being able to bind a port fails the test; otherwise the test says
    /// `SKIPPED` on standard error and passes, which proves nothing about the socket code.
    fn cannot_bind(e: &std::io::Error) {
        assert!(
            std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
            "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
        );
        eprintln!("SKIPPED: this environment does not allow binding a TCP port: {e}");
    }

    trait Stream: Read + Write + Send {}
    impl<T: Read + Write + Send> Stream for T {}

    #[cfg(feature = "pact-tls")]
    type TlsServer = Option<std::sync::Arc<rustls::ServerConfig>>;
    #[cfg(not(feature = "pact-tls"))]
    type TlsServer = Option<()>;

    #[cfg(feature = "pact-tls")]
    fn wrap(tcp: TcpStream, tls: &TlsServer) -> Box<dyn Stream> {
        match tls {
            None => Box::new(tcp),
            Some(config) => Box::new(rustls::StreamOwned::new(
                rustls::ServerConnection::new(std::sync::Arc::clone(config)).unwrap(),
                tcp,
            )),
        }
    }

    #[cfg(not(feature = "pact-tls"))]
    fn wrap(tcp: TcpStream, _: &TlsServer) -> Box<dyn Stream> {
        Box::new(tcp)
    }

    struct Fake {
        url: String,
        requests: mpsc::Receiver<String>,
        /// One for each connection the server is done with.
        #[cfg_attr(not(feature = "pact-tls"), allow(dead_code))]
        ended: mpsc::Receiver<()>,
        _listener: thread::JoinHandle<()>,
    }

    /// A server that accepts connections, reads one request each, sends the head of it to the test, and
    /// then runs `respond` on the connection. `None` where this environment does not let a port be bound.
    fn fake(respond: impl Fn(&mut dyn Stream) + Send + Sync + 'static) -> Option<Fake> {
        fake_with(None, respond)
    }

    fn fake_with(tls: TlsServer, respond: impl Fn(&mut dyn Stream) + Send + Sync + 'static) -> Option<Fake> {
        let listener = match TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => {
                cannot_bind(&e);
                return None;
            }
        };
        let scheme = if tls.is_some() { "https" } else { "http" };
        let url = format!("{scheme}://{}/mcp", listener.local_addr().unwrap());
        let tls = std::sync::Arc::new(tls);
        let (tx, requests) = mpsc::channel();
        let (end, ended) = mpsc::channel();
        let respond = std::sync::Arc::new(respond);
        let handle = thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(tcp) = stream else { break };
                let (tx, respond, tls) = (tx.clone(), std::sync::Arc::clone(&respond), std::sync::Arc::clone(&tls));
                let end = end.clone();
                thread::spawn(move || {
                    serve_connection(wrap(tcp, &tls), &tx, &*respond);
                    let _ = end.send(());
                });
            }
        });
        Some(Fake { url, requests, ended, _listener: handle })
    }

    /// Reads one request from `stream`, sends the head of it to the test, and then runs `respond` on the connection.
    fn serve_connection(
        mut stream: Box<dyn Stream>,
        tx: &mpsc::Sender<String>,
        respond: &(dyn Fn(&mut dyn Stream) + Send + Sync),
    ) {
        let mut head = Vec::new();
        let mut byte = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            if stream.read(&mut byte).unwrap_or(0) == 0 {
                return;
            }
            head.push(byte[0]);
        }
        let text = String::from_utf8_lossy(&head).into_owned();
        let length = text
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase().strip_prefix("content-length:").map(|v| v.trim().parse::<usize>().unwrap_or(0))
            })
            .unwrap_or(0);
        let mut body = vec![0u8; length];
        let _ = stream.read_exact(&mut body);
        let _ = tx.send(format!("{text}{}", String::from_utf8_lossy(&body)));
        respond(&mut *stream);
    }

    fn service(url: &str) -> Service {
        Service { host: "a.example".into(), name: "probe".into(), url: url.into() }
    }

    fn request() -> Value {
        json!({"jsonrpc": "2.0", "id": 7, "method": "tools/call", "params": {"name": "rt_procs"}})
    }

    fn send(s: &mut dyn Stream, text: &str) {
        let _ = s.write_all(text.as_bytes());
        let _ = s.flush();
    }

    /// The transport of the tests that expect something of the peer: its limits are the hang guard.
    fn quick() -> HttpTransport {
        HttpTransport::new(None).with_timeouts(HANG_GUARD, HANG_GUARD)
    }

    #[test]
    fn a_service_answer_with_a_repeated_key_is_a_lost_answer_never_the_first_or_the_last() {
        let id = json!(7);
        for body in [
            r#"{"jsonrpc":"2.0","id":7,"result":{"content":[]},"result":{"content":[1]}}"#,
            r#"{"jsonrpc":"2.0","id":7,"id":8,"result":{}}"#,
            r#"{"jsonrpc":"2.0","id":7,"result":{"structuredContent":{"outcome":"done","outcome":"declined"}}}"#,
            r#"{"jsonrpc":"2.0","id":7,"result":{"tools":[{"name":"a","name":"b"}]}}"#,
        ] {
            let r = read_json_answer(std::io::Cursor::new(body.as_bytes().to_vec()), &id);
            assert!(
                matches!(&r, Err(TransportError::Lost(m)) if m.contains("not JSON") || m.contains("twice")),
                "{body}: {r:?}"
            );
            let sse = format!("data: {body}\n\n");
            let r = read_sse(std::io::Cursor::new(sse.into_bytes()), &id);
            assert!(r.is_err(), "{body}");
        }
        let ok = r#"{"jsonrpc":"2.0","id":7,"result":{"a":{"a":1}}}"#;
        assert!(read_json_answer(std::io::Cursor::new(ok.as_bytes().to_vec()), &id).is_ok());
    }

    #[test]
    fn a_tool_listing_with_a_repeated_key_anywhere_gives_no_tools_from_that_service_and_says_why() {
        use crate::pact::Settings;
        use crate::pact::catalogue::Catalogue;
        let listing = |body: &'static str| {
            fake(move |s| {
                send(
                    s,
                    &format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    ),
                );
            })
        };
        // The first two are good tools; a repeated key deep inside the second makes the whole listing refused.
        let body = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[{"name":"a_one","description":"d"},{"name":"b_two","description":"d","inputSchema":{"type":"object","type":"object"}}]}}"#;
        let Some(f) = listing(body) else { return };
        let (catalogue, log) = Catalogue::build(&[service(&f.url)], &Settings::new(120, None), &quick());
        assert!(catalogue.tools.is_empty(), "no partial catalogue");
        assert!(log.len() == 1 && log[0].contains("twice") && log[0].contains("inputSchema"), "{log:?}");
    }

    #[test]
    fn a_json_answer_over_a_socket_and_what_is_sent() {
        let a = answer();
        let Some(f) = fake(move |s| {
            send(
                s,
                &format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}",
                    a.len()
                ),
            )
        }) else {
            return;
        };
        let r = quick().post(&service(&f.url), &request(), &CancelToken::default()).unwrap();
        assert_eq!(r["id"], 7);
        let head = recv("the request", &f.requests);
        let lower = head.to_ascii_lowercase();
        assert!(head.starts_with("POST /mcp HTTP/1.1\r\n"), "{head}");
        for expected in [
            "content-type: application/json\r\n",
            "accept: application/json, text/event-stream\r\n",
            "mcp-protocol-version: 2025-06-18\r\n",
            "host: 127.0.0.1:",
        ] {
            assert!(lower.contains(expected), "{expected} not in {head}");
        }
        // None of what `ureq` adds by itself.
        for absent in ["user-agent", "accept-encoding", "origin:", "cookie", "proxy-"] {
            assert!(!lower.contains(absent), "{absent} in {head}");
        }
        // The body is written with its members sorted (`canon`), whatever order `serde_json` keeps them in (the guard run turns
        // `preserve_order` on, which makes `request().to_string()` follow insertion order): compare with the same text.
        assert!(head.ends_with(&crate::pact::canon::line(&request())), "{head}");
    }

    #[test]
    fn silence_for_the_idle_timeout_is_a_lost_answer() {
        // The server holds the connection open until the call has ended: only the idle limit can end it.
        let (release, held) = mpsc::channel::<()>();
        let held = std::sync::Mutex::new(held);
        let Some(f) = fake(move |s| {
            send(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: keepalive\n\n");
            let _ = held.lock().unwrap().recv();
        }) else {
            return;
        };
        let impatient = quick().with_timeouts(Duration::from_millis(600), HANG_GUARD);
        let (done, outcome) = mpsc::channel();
        let url = f.url.clone();
        thread::spawn(move || done.send(impatient.post(&service(&url), &request(), &CancelToken::default())));
        let r = recv("the idle limit ends the call", &outcome);
        assert!(matches!(r, Err(TransportError::Lost(_))), "{r:?}");
        drop(release);
    }

    #[test]
    fn a_redirect_is_not_followed_and_statuses_map() {
        let Some(f) = fake(|s| {
            send(
                s,
                "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:1/elsewhere\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
        }) else {
            return;
        };
        let r = quick().post(&service(&f.url), &request(), &CancelToken::default());
        assert!(matches!(r, Err(TransportError::Unavailable(_))), "{r:?}");
        recv("the request", &f.requests);
        assert!(f.requests.try_recv().is_err(), "no second request");

        let Some(f) = fake(|s| {
            send(
                s,
                "HTTP/1.1 503 Service Unavailable\r\nRetry-After: 5\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            )
        }) else {
            return;
        };
        assert_eq!(quick().post(&service(&f.url), &request(), &CancelToken::default()), Err(TransportError::TryLater));
        let Some(f) =
            fake(|s| send(s, "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"))
        else {
            return;
        };
        assert!(matches!(
            quick().post(&service(&f.url), &request(), &CancelToken::default()),
            Err(TransportError::Unavailable(_))
        ));
        let body = json!({"jsonrpc": "2.0", "id": null, "error": {"code": -32602, "message": "x"}}).to_string();
        let Some(f) = fake(move |s| {
            send(
                s,
                &format!(
                    "HTTP/1.1 400 Bad Request\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                ),
            )
        }) else {
            return;
        };
        assert_eq!(
            quick().post(&service(&f.url), &request(), &CancelToken::default()).unwrap()["error"]["code"],
            -32602
        );
    }

    #[test]
    fn a_connection_that_ends_early_is_a_lost_answer() {
        let Some(f) = fake(|s| {
            send(
                s,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 500\r\nConnection: close\r\n\r\n{\"jsonrpc\"",
            )
        }) else {
            return;
        };
        assert!(matches!(
            quick().post(&service(&f.url), &request(), &CancelToken::default()),
            Err(TransportError::Lost(_))
        ));
        let Some(f) = fake(|s| {
            send(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: keepalive\n\n")
        }) else {
            return;
        };
        assert!(matches!(
            quick().post(&service(&f.url), &request(), &CancelToken::default()),
            Err(TransportError::Lost(_))
        ));
        // Accepted and closed without a word: sent, and nothing came back.
        let Some(f) = fake(|_| ()) else { return };
        assert!(matches!(
            quick().post(&service(&f.url), &request(), &CancelToken::default()),
            Err(TransportError::Lost(_))
        ));
    }

    #[test]
    fn nothing_listening_means_not_reached() {
        // The port is the test's until it ends: nobody else can come to listen there.
        let nobody = match RefusingPort::new() {
            Ok(port) => port,
            Err(e) => {
                cannot_bind(&e);
                return;
            }
        };
        let url = format!("http://127.0.0.1:{}/mcp", nobody.port());
        let r = quick().post(&service(&url), &request(), &CancelToken::default());
        assert!(matches!(r, Err(TransportError::NotReached(_))), "{r:?}");
        let r = quick().post(&service("ftp://127.0.0.1/"), &request(), &CancelToken::default());
        assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
    }

    #[test]
    fn a_refused_connection_is_not_reached_even_without_a_server_of_ours() {
        // Port 1 has nobody on it; where the environment forbids even connecting the same words are said.
        let r = quick().post(&service("http://127.0.0.1:1/mcp"), &request(), &CancelToken::default());
        assert!(matches!(r, Err(TransportError::NotReached(_))), "{r:?}");
    }

    #[test]
    fn a_cancel_closes_the_connection_which_is_the_services_cancel() {
        let (closed_tx, closed_rx) = mpsc::channel::<()>();
        let closed_tx = std::sync::Mutex::new(closed_tx);
        let (held_tx, held_rx) = mpsc::channel::<()>();
        let held_tx = std::sync::Mutex::new(held_tx);
        let Some(f) = fake(move |s| {
            send(s, "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n: keepalive\n\n");
            let _ = held_tx.lock().unwrap().send(()); // the call is in progress: now it may be cancelled
            // Hold the call; the client closing is how this service learns of a cancel.
            let mut buf = [0u8; 16];
            while s.read(&mut buf).unwrap_or(0) > 0 {}
            let _ = closed_tx.lock().unwrap().send(());
        }) else {
            return;
        };
        // An idle limit beyond the test's own guard: only the cancel can end the call.
        let transport = HttpTransport::new(None).with_timeouts(HANG_GUARD * 10, HANG_GUARD);
        let cancel = CancelToken::default();
        let c2 = cancel.clone();
        let canceller = thread::spawn(move || {
            // Cancel when the service says it has the call, not after a fixed time.
            recv("the service has the call", &held_rx);
            c2.cancel();
        });
        let (done, outcome) = mpsc::channel();
        let (url, of_this_call, signal) = (f.url.clone(), transport.clone(), cancel.clone());
        thread::spawn(move || done.send(of_this_call.post(&service(&url), &request(), &signal)));
        let r = recv("the cancel ends the call", &outcome);
        assert!(matches!(r, Err(TransportError::Lost(_))), "{r:?}");
        recv("the service sees the connection close", &closed_rx);
        canceller.join().unwrap();
        // Already cancelled: nothing is sent.
        assert!(matches!(transport.post(&service(&f.url), &request(), &cancel), Err(TransportError::Lost(_))));
    }

    #[cfg(not(feature = "pact-tls"))]
    #[test]
    fn https_without_tls_is_not_sent() {
        let r = quick().post(&service("https://a.example/mcp"), &request(), &CancelToken::default());
        assert!(matches!(r, Err(TransportError::NotSent(m)) if m.contains("pact-tls")));
    }

    // --- https, over a fake server with a test CA (feature pact-tls) -------------------------------

    #[cfg(feature = "pact-tls")]
    mod tls {
        use super::*;
        use crate::pact::Settings;
        use crate::pact::bundle::Bundle;
        use crate::pact::catalogue::Catalogue;
        use crate::pact::fixture::Fixture;
        use crate::pact::mcp::Context;
        use crate::pact::rt::{SystemClock, SystemRandomSource};
        use crate::pact::testnet::Dial;
        use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, SanType};
        use rustls_pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
        use std::net::{IpAddr, Ipv4Addr};
        use std::sync::{Arc, Mutex};

        struct Pki {
            root_pem: String,
            cert_pem: String,
            key_pem: String,
        }

        /// A root and a server certificate for the IP address `san` (the server listens on 127.0.0.1).
        fn pki(san: Ipv4Addr) -> Pki {
            let ca_key = KeyPair::generate().unwrap();
            let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
            ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let ca = ca_params.self_signed(&ca_key).unwrap();
            let server_key = KeyPair::generate().unwrap();
            let mut params = CertificateParams::new(Vec::<String>::new()).unwrap();
            params.subject_alt_names.push(SanType::IpAddress(IpAddr::V4(san)));
            let server = params.signed_by(&server_key, &Issuer::new(ca_params, &ca_key)).unwrap();
            Pki { root_pem: ca.pem(), cert_pem: server.pem(), key_pem: server_key.serialize_pem() }
        }

        fn server_config(p: &Pki) -> Arc<rustls::ServerConfig> {
            let chain: Vec<CertificateDer<'static>> =
                CertificateDer::pem_slice_iter(p.cert_pem.as_bytes()).collect::<Result<_, _>>().unwrap();
            let key = PrivateKeyDer::from_pem_slice(p.key_pem.as_bytes()).unwrap();
            Arc::new(
                rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                    .with_protocol_versions(&[&rustls::version::TLS13])
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(chain, key)
                    .unwrap(),
            )
        }

        fn json_ok() -> impl Fn(&mut dyn Stream) + Send + Sync + 'static {
            let a = answer();
            move |s| {
                send(
                    s,
                    &format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{a}",
                        a.len()
                    ),
                )
            }
        }

        fn with_root(root: &str) -> HttpTransport {
            HttpTransport::new(Some(root.to_owned())).with_timeouts(HANG_GUARD, HANG_GUARD)
        }

        #[test]
        fn an_https_answer_from_a_server_the_root_vouches_for() {
            let p = pki(Ipv4Addr::LOCALHOST);
            let Some(f) = fake_with(Some(server_config(&p)), json_ok()) else { return };
            let r = with_root(&p.root_pem).post(&service(&f.url), &request(), &CancelToken::default()).unwrap();
            assert_eq!(r["id"], 7);
            let head = recv("the request", &f.requests).to_ascii_lowercase();
            assert!(
                head.contains("accept: application/json, text/event-stream") && !head.contains("user-agent"),
                "{head}"
            );
        }

        #[test]
        fn a_stream_over_https_with_keepalives() {
            let a = answer();
            let p = pki(Ipv4Addr::LOCALHOST);
            let Some(f) = fake_with(Some(server_config(&p)), move |s| {
                send(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                );
                let chunk = |t: &str| format!("{:x}\r\n{t}\r\n", t.len());
                for _ in 0..3 {
                    send(s, &chunk(": keepalive\n\n"));
                }
                send(s, &chunk(&format!("data: {a}\n\n")));
                send(s, "0\r\n\r\n");
            }) else {
                return;
            };
            assert_eq!(
                with_root(&p.root_pem).post(&service(&f.url), &request(), &CancelToken::default()).unwrap()["id"],
                7
            );
        }

        #[test]
        fn a_certificate_the_root_does_not_vouch_for_is_refused_and_nothing_is_sent() {
            let (server, other) = (pki(Ipv4Addr::LOCALHOST), pki(Ipv4Addr::LOCALHOST));
            let Some(f) = fake_with(Some(server_config(&server)), json_ok()) else { return };
            let r = with_root(&other.root_pem).post(&service(&f.url), &request(), &CancelToken::default());
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            recv("the server is done with the connection", &f.ended);
            assert!(f.requests.try_recv().is_err(), "no request reached the server");
        }

        #[test]
        fn a_certificate_for_another_address_is_refused_and_nothing_is_sent() {
            let p = pki(Ipv4Addr::new(127, 0, 0, 2));
            let Some(f) = fake_with(Some(server_config(&p)), json_ok()) else { return };
            let r = with_root(&p.root_pem).post(&service(&f.url), &request(), &CancelToken::default());
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            recv("the server is done with the connection", &f.ended);
            assert!(f.requests.try_recv().is_err());
        }

        // ---- the name, the chain, the dates and the version, over a Unix socket (see `testnet`): runs where no port can be bound ----

        /// What a certificate chain is to be like.
        #[derive(Clone, Copy, Default)]
        struct Shape {
            /// The server's certificate is issued by an intermediate that the root certified, and the server sends both.
            intermediate: bool,
            /// The server's certificate ended in 2001.
            expired: bool,
        }

        /// A root and a server certificate for the DNS names `names`.
        fn pki_for(names: &[&str], shape: Shape) -> Pki {
            let ca_key = KeyPair::generate().unwrap();
            let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
            ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
            let ca = ca_params.clone().self_signed(&ca_key).unwrap();
            let server_key = KeyPair::generate().unwrap();
            let mut params = CertificateParams::new(names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>()).unwrap();
            if shape.expired {
                params.not_before = rcgen::date_time_ymd(2000, 1, 1);
                params.not_after = rcgen::date_time_ymd(2001, 1, 1);
            }
            if shape.intermediate {
                let inter_key = KeyPair::generate().unwrap();
                let mut inter_params = CertificateParams::new(Vec::<String>::new()).unwrap();
                inter_params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
                let inter = inter_params.clone().signed_by(&inter_key, &Issuer::new(ca_params, &ca_key)).unwrap();
                let server = params.signed_by(&server_key, &Issuer::new(inter_params, &inter_key)).unwrap();
                // The server sends its own certificate and the intermediate; the client has only the root.
                Pki {
                    root_pem: ca.pem(),
                    cert_pem: format!("{}{}", server.pem(), inter.pem()),
                    key_pem: server_key.serialize_pem(),
                }
            } else {
                let server = params.signed_by(&server_key, &Issuer::new(ca_params, &ca_key)).unwrap();
                Pki { root_pem: ca.pem(), cert_pem: server.pem(), key_pem: server_key.serialize_pem() }
            }
        }

        /// The server's TLS configuration for the versions given.
        fn server_config_for(
            p: &Pki,
            versions: &[&'static rustls::SupportedProtocolVersion],
        ) -> Arc<rustls::ServerConfig> {
            let chain: Vec<CertificateDer<'static>> =
                CertificateDer::pem_slice_iter(p.cert_pem.as_bytes()).collect::<Result<_, _>>().unwrap();
            let key = PrivateKeyDer::from_pem_slice(p.key_pem.as_bytes()).unwrap();
            Arc::new(
                rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
                    .with_protocol_versions(versions)
                    .unwrap()
                    .with_no_client_auth()
                    .with_single_cert(chain, key)
                    .unwrap(),
            )
        }

        /// A TLS server on a Unix socket, and the way to dial it.
        struct UnixFake {
            dial: Dial,
            requests: mpsc::Receiver<String>,
            /// How often the client dialled, and one for each of those connections the server is done with.
            dialled: Arc<std::sync::atomic::AtomicUsize>,
            ended: mpsc::Receiver<()>,
            _dir: tempfile::TempDir,
        }

        fn socket_dir() -> tempfile::TempDir {
            let base = if std::path::Path::new("/tmp/claude").is_dir() {
                std::path::PathBuf::from("/tmp/claude")
            } else {
                std::env::temp_dir()
            };
            tempfile::Builder::new().prefix("pk").tempdir_in(base).unwrap()
        }

        fn fake_unix(
            config: Arc<rustls::ServerConfig>,
            respond: impl Fn(&mut dyn Stream) + Send + Sync + 'static,
        ) -> UnixFake {
            let dir = socket_dir();
            let socket = dir.path().join("s");
            let listener = std::os::unix::net::UnixListener::bind(&socket).expect("a socket can be bound here");
            let (tx, requests) = mpsc::channel();
            let (end, ended) = mpsc::channel();
            let respond = Arc::new(respond);
            thread::spawn(move || {
                for stream in listener.incoming() {
                    let Ok(unix) = stream else { break };
                    let (tx, respond, config) = (tx.clone(), Arc::clone(&respond), Arc::clone(&config));
                    let end = end.clone();
                    thread::spawn(move || {
                        let tls = rustls::StreamOwned::new(rustls::ServerConnection::new(config).unwrap(), unix);
                        serve_connection(Box::new(tls), &tx, &*respond);
                        let _ = end.send(());
                    });
                }
            });
            let dialled = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let count = Arc::clone(&dialled);
            let dial = Dial(Arc::new(move || {
                let stream = std::os::unix::net::UnixStream::connect(&socket)?;
                count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                Ok(stream)
            }));
            UnixFake { dial, requests, dialled, ended, _dir: dir }
        }

        /// `post` to `https://<host>/mcp` through the fake, with `root` as the only trust.
        fn post_to(host: &str, root: &str, fake: &UnixFake) -> Result<Value, TransportError> {
            with_root(root).with_dial(fake.dial.clone()).post(
                &service(&format!("https://{host}/mcp")),
                &request(),
                &CancelToken::default(),
            )
        }

        fn nothing_was_sent(fake: &UnixFake) {
            for _ in 0..fake.dialled.load(std::sync::atomic::Ordering::SeqCst) {
                recv("the server is done with the connection", &fake.ended);
            }
            assert!(fake.requests.try_recv().is_err(), "no request reached the server");
        }

        /// A service whose certificate the site CA has revoked is not reached: `unavailable`, nothing sent, with the list
        /// current and with the list past its `nextUpdate` (a late list is used, never a reason to stop). The same server
        /// answers a pact whose list does not name its certificate, and a pact that has no list.
        #[test]
        fn revoked_host_certificate_is_unavailable_to_an_agent() {
            use crate::crl_testkit::{Life, SiteCa};
            use crate::tls_crl::TlsCrl;
            let ca = SiteCa::new();
            let (cert_pem, key_pem) = ca.issue(&["a.host.test"], 41);
            let p = Pki { root_pem: ca.root_pem().to_owned(), cert_pem, key_pem };
            let get = |list: Option<TlsCrl>| {
                let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
                let r = with_root(&p.root_pem).with_tls_crl(list).with_dial(fake.dial.clone()).post(
                    &service("https://a.host.test/mcp"),
                    &request(),
                    &CancelToken::default(),
                );
                (r, fake)
            };
            for life in [Life::Current, Life::Past] {
                let (r, fake) = get(Some(TlsCrl::parse(&ca.crl(5, life, &[40, 41])).unwrap()));
                assert!(matches!(r, Err(TransportError::NotSent(_))), "{life:?}: {r:?}");
                nothing_was_sent(&fake);
            }
            let (r, _) = get(Some(TlsCrl::parse(&ca.crl(5, Life::Current, &[40, 42])).unwrap()));
            assert_eq!(r.unwrap()["id"], 7);
            let (r, _) = get(None);
            assert_eq!(r.unwrap()["id"], 7);
        }

        /// The limit on silence is each read's own and the exchange has none as a whole, so a verb that takes longer than
        /// the limit, with keepalives, is not a lost answer. `ureq`'s timers run on the real clock, which no test can move:
        /// what is looked at is what `ureq` grants every read.
        #[test]
        fn the_idle_limit_is_each_reads_own_and_a_stream_with_keepalives_has_no_limit_as_a_whole() {
            let p = pki_for(&["a.broker.test"], Shape::default());
            let a = answer();
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), move |s| {
                send(
                    s,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n",
                );
                let chunk = |t: &str| format!("{:x}\r\n{t}\r\n", t.len());
                for _ in 0..15 {
                    send(s, &chunk(": keepalive\n\n"));
                }
                send(s, &chunk(&format!("data: {a}\n\n")));
                send(s, "0\r\n\r\n");
            });
            let _ = crate::pact::testnet::reads();
            let r = post_to("a.broker.test", &p.root_pem, &fake).unwrap();
            assert_eq!(r["id"], 7);
            let reads = crate::pact::testnet::reads();
            // The handshake's reads are under the limit on connecting; every one after them is the answer's.
            let answered: Vec<_> = reads.iter().skip_while(|(limited, _)| *limited).collect();
            assert!(!answered.is_empty(), "{reads:?}");
            assert!(answered.iter().all(|read| **read == (false, Some(HANG_GUARD))), "{reads:?}");
        }

        #[test]
        fn a_chain_with_an_intermediate_passes_when_the_root_is_the_only_anchor() {
            let p = pki_for(&["broker.test"], Shape { intermediate: true, ..Shape::default() });
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            assert_eq!(post_to("broker.test", &p.root_pem, &fake).unwrap()["id"], 7);
        }

        #[test]
        fn the_name_in_the_url_is_the_one_verified_not_the_call_service_host() {
            // The call's `service.host` is `a.example` (see `service`); the certificate is for the URL's name and nothing else.
            let p = pki_for(&["broker.test"], Shape::default());
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            assert_eq!(post_to("broker.test", &p.root_pem, &fake).unwrap()["id"], 7);
            let r = post_to("a.example", &p.root_pem, &fake);
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
        }

        #[test]
        fn a_wildcard_name_passes_as_the_standard_has_it_one_label_and_not_the_bare_name() {
            let p = pki_for(&["*.broker.test"], Shape::default());
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            assert_eq!(post_to("a.broker.test", &p.root_pem, &fake).unwrap()["id"], 7);
            while fake.requests.try_recv().is_ok() {}
            for host in ["broker.test", "a.b.broker.test"] {
                let r = post_to(host, &p.root_pem, &fake);
                assert!(matches!(r, Err(TransportError::NotSent(_))), "{host}: {r:?}");
            }
            nothing_was_sent(&fake);
        }

        #[test]
        fn a_name_that_does_not_match_is_refused_and_nothing_is_sent() {
            let p = pki_for(&["other.test"], Shape::default());
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            let r = post_to("broker.test", &p.root_pem, &fake);
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            nothing_was_sent(&fake);
        }

        #[test]
        fn an_expired_certificate_is_refused_and_nothing_is_sent() {
            let p = pki_for(&["broker.test"], Shape { expired: true, ..Shape::default() });
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            let r = post_to("broker.test", &p.root_pem, &fake);
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            nothing_was_sent(&fake);
        }

        #[test]
        fn a_chain_to_another_root_is_refused_and_nothing_is_sent() {
            let (server, other) =
                (pki_for(&["broker.test"], Shape::default()), pki_for(&["broker.test"], Shape::default()));
            let fake = fake_unix(server_config_for(&server, &[&rustls::version::TLS13]), json_ok());
            let r = post_to("broker.test", &other.root_pem, &fake);
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            nothing_was_sent(&fake);
        }

        /// The guard for the TLS 1.3 rule, and what an upgrade of `ureq` must be checked against (see `p_act::https::tls13_only_provider`).
        #[test]
        fn a_server_that_speaks_only_tls12_is_refused() {
            let p = pki_for(&["broker.test"], Shape::default());
            // The same server, TLS 1.2 only, is the one control: it would be served by a client that allowed 1.2.
            let fake = fake_unix(server_config_for(&p, &[&rustls::version::TLS12]), json_ok());
            let r = post_to("broker.test", &p.root_pem, &fake);
            assert!(matches!(r, Err(TransportError::NotSent(_))), "{r:?}");
            nothing_was_sent(&fake);
            // And the 1.3 server of the same certificate is served, so it was the version that was refused.
            let ok = fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), json_ok());
            assert_eq!(post_to("broker.test", &p.root_pem, &ok).unwrap()["id"], 7);
        }

        // ---- what a refresh keeps of a service's tool list: the real client and TLS, over Unix sockets ----

        /// A service's address, behind which a test puts a server or nobody.
        #[derive(Clone)]
        struct Behind(Arc<Mutex<Dial>>);

        impl Behind {
            fn nobody() -> Behind {
                let behind = Behind(Arc::new(Mutex::new(Dial(Arc::new(|| unreachable!())))));
                behind.take_down();
                behind
            }

            fn put(&self, server: &UnixFake) {
                *self.0.lock().unwrap() = server.dial.clone();
            }

            /// Nobody listens: the kernel refuses the connection.
            fn take_down(&self) {
                let dir = socket_dir();
                p_ermit::testing::dead_socket(&dir.path().join("s")).unwrap();
                *self.0.lock().unwrap() =
                    Dial(Arc::new(move || std::os::unix::net::UnixStream::connect(dir.path().join("s"))));
            }

            fn client(&self, root: &str) -> HttpTransport {
                let behind = self.clone();
                with_root(root).with_dial(Dial(Arc::new(move || {
                    let dial = behind.0.lock().unwrap().clone();
                    (dial.0)()
                })))
            }
        }

        /// One client for each service: a [`Dial`] is not told where to.
        struct PerHost(Vec<(String, HttpTransport)>);

        impl Transport for PerHost {
            fn post(&self, s: &Service, request: &Value, cancel: &CancelToken) -> Result<Value, TransportError> {
                self.0.iter().find(|(host, _)| *host == s.host).unwrap().1.post(s, request, cancel)
            }
        }

        /// A session with the service `probe` on each of `hosts`, asked for nothing yet, and what it logs.
        fn session(root: &str, hosts: &[(&str, &Behind)]) -> (Context, Arc<Mutex<Vec<String>>>) {
            let now = "2026-11-11T15:00:00Z".parse().unwrap();
            let bundle = Fixture::new("alice", &[]).bundle(&Fixture::default_config("http://127.0.0.1:1/"));
            let log = Arc::new(Mutex::new(Vec::new()));
            let lines = Arc::clone(&log);
            let context = Context::new(
                hosts
                    .iter()
                    .map(|(h, _)| Service { host: (*h).into(), ..service("https://broker.test/mcp") })
                    .collect(),
                Catalogue::default(),
                Bundle::parse(&bundle, now).unwrap().key,
                Settings::new(120, None),
                Box::new(PerHost(hosts.iter().map(|(h, b)| ((*h).into(), b.client(root))).collect())),
                Box::new(SystemClock),
                Box::new(SystemRandomSource::default()),
                Box::new(move |l| lines.lock().unwrap().push(l.to_owned())),
            );
            (context, log)
        }

        /// Asks the services again: the hosts that `rt_procs` is then offered for, and its description.
        fn refreshed(context: &Context) -> (Vec<String>, String) {
            context.refresh();
            let catalogue = context.catalogue.read().unwrap();
            let Some(tool) = catalogue.find("rt_procs") else { return (vec![], String::new()) };
            (tool.hosts.iter().map(|i| context.services[*i].host.clone()).collect(), tool.description.clone())
        }

        fn replies(head: &str, body: &str) -> impl Fn(&mut dyn Stream) + Send + Sync + use<> {
            let reply = format!("HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            move |s| send(s, &reply)
        }

        const JSON: &str = "200 OK\r\nContent-Type: application/json";

        fn result(result: Value) -> String {
            json!({"jsonrpc": "2.0", "id": 1, "result": result}).to_string()
        }

        fn lists(description: &str) -> String {
            result(json!({"tools": [{
                "name": "rt_procs", "description": description, "_meta": {"procession/host_text": false},
                "inputSchema": {"type": "object", "properties": {"params": {"type": "array", "items": {"type": "string"}}}},
            }]}))
        }

        #[test]
        fn a_service_not_reached_at_a_refresh_keeps_its_last_tool_list_which_counts_like_a_fresh_one() {
            let p = pki_for(&["broker.test"], Shape::default());
            let server = |description: &str| {
                fake_unix(server_config_for(&p, &[&rustls::version::TLS13]), replies(JSON, &lists(description)))
            };
            let (old, new) = (server("old"), server("new"));
            let (a, b) = (Behind::nobody(), Behind::nobody());
            let (context, log) = session(&p.root_pem, &[("a.example", &a), ("b.example", &b)]);
            let offered = |hosts: &[&str], description: &str| {
                assert_eq!(refreshed(&context), (hosts.iter().map(|h| (*h).into()).collect(), description.into()));
                std::mem::take(&mut *log.lock().unwrap()).join("\n")
            };
            a.put(&old);
            let said = offered(&["a.example"], "old");
            assert!(said.contains("probe@b.example: no tool list: NotReached"), "never reached, nothing kept: {said}");
            b.put(&old);
            offered(&["a.example", "b.example"], "old");
            b.take_down();
            for _ in 0..2 {
                let said = offered(&["a.example", "b.example"], "old");
                assert!(said.contains("probe@b.example: no tool list, the last one is kept: NotReached"), "{said}");
            }
            // The kept definition must agree with the fresh one as any other: here the bundle's order decides.
            a.put(&new);
            let said = offered(&["a.example"], "new");
            assert!(said.contains("probe@b.example: left out of tool `rt_procs`"), "{said}");
            a.put(&old);
            offered(&["a.example", "b.example"], "old");
            // All of them down, and then one that lists something else.
            a.take_down();
            offered(&["a.example", "b.example"], "old");
            a.put(&new);
            offered(&["a.example"], "new");
            // Not made in time, and no route.
            for e in [
                ureq::Error::Timeout(ureq::Timeout::Connect),
                ureq::Error::Io(std::io::ErrorKind::HostUnreachable.into()),
                ureq::Error::Io(std::io::ErrorKind::NetworkUnreachable.into()),
            ] {
                assert!(matches!(failure(&e), TransportError::NotReached(_)), "{e:?}");
            }
        }

        #[test]
        fn a_refused_certificate_or_an_answer_that_is_no_tool_list_drops_the_last_one_for_good() {
            let p = pki_for(&["broker.test"], Shape::default());
            let stranger = pki_for(&["broker.test"], Shape::default());
            let tls13 = |p: &Pki| server_config_for(p, &[&rustls::version::TLS13]);
            let answers = |head: &str, body: &str| fake_unix(tls13(&p), replies(head, body));
            let good = answers(JSON, &lists("d"));
            let error = r#"{"jsonrpc":"2.0","id":1,"error":{"code":-32601,"message":"no"}}"#;
            let a = Behind::nobody();
            let (context, log) = session(&p.root_pem, &[("a.example", &a)]);
            for (what, server) in [
                ("a certificate of another root", fake_unix(tls13(&stranger), replies(JSON, &lists("d")))),
                (
                    "TLS 1.2 only",
                    fake_unix(server_config_for(&p, &[&rustls::version::TLS12]), replies(JSON, &lists("d"))),
                ),
                ("no word", fake_unix(tls13(&p), |_| ())),
                ("403", answers("403 Forbidden", "")),
                ("503", answers("503 Service Unavailable", "")),
                ("503 for now", answers("503 Service Unavailable\r\nRetry-After: 5", "")),
                ("a redirect", answers("302 Found\r\nLocation: https://broker.test/elsewhere", "")),
                ("not JSON", answers(JSON, "no")),
                ("an error", answers(JSON, error)),
                ("no list", answers(JSON, &result(json!({})))),
                ("an empty list", answers(JSON, &result(json!({"tools": []})))),
                ("a tool that breaks a rule", answers(JSON, &lists("two\nlines"))),
            ] {
                a.put(&good);
                assert_eq!(refreshed(&context).0, ["a.example"], "{what}");
                a.put(&server);
                assert!(refreshed(&context).0.is_empty(), "{what}: {log:?}");
                a.take_down();
                assert!(refreshed(&context).0.is_empty(), "{what}: what was dropped is not kept afterwards");
            }
            // What does not say for certain that the service was not reached.
            for e in [
                ureq::Error::Timeout(ureq::Timeout::PerRead),
                ureq::Error::HostNotFound,
                ureq::Error::Io(std::io::ErrorKind::ConnectionReset.into()),
                ureq::Error::Io(std::io::ErrorKind::UnexpectedEof.into()),
                ureq::Error::Io(std::io::ErrorKind::Other.into()),
            ] {
                assert!(!matches!(failure(&e), TransportError::NotReached(_)), "{e:?}");
            }
        }

        #[test]
        fn https_needs_a_root_and_a_root_must_be_a_certificate() {
            let p = pki(Ipv4Addr::LOCALHOST);
            let Some(f) = fake_with(Some(server_config(&p)), json_ok()) else { return };
            let none = HttpTransport::new(None).post(&service(&f.url), &request(), &CancelToken::default());
            assert!(matches!(none, Err(TransportError::NotSent(m)) if m.contains("TLS root")));
            let junk = with_root("not a certificate").post(&service(&f.url), &request(), &CancelToken::default());
            assert!(matches!(junk, Err(TransportError::NotSent(_))), "{junk:?}");
        }
    }
}
