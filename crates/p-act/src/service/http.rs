//! The HTTP transport of a service: `hyper` (HTTP/1, one request per connection) around the MCP
//! layer ([`crate::service::mcp::Mcp`]).
//!
//! What it adds to the layer, and nothing else:
//! - a request is read with a limit (the MCP layer's 64 KiB) and a time limit for its header;
//! - the layer runs on a blocking thread and writes its response a piece at a time into a channel, which
//!   is the response body: the head of a stream goes out when the layer writes it (at acceptance of the
//!   call), and every piece (a keepalive comment) is sent at once, so that a client that reads silence as
//!   a dead connection does not;
//! - **a client that goes away cancels the call**: when `hyper` drops the response body before it ended,
//!   the call's cancel flag is set, and the layer cancels the request at pledge; a failed send does the
//!   same at the next piece.
//!
//! The connection handler is generic over the stream, so it is tested over memory and over a Unix socket;
//! a TCP listener is one more [`Incoming`].

use std::convert::Infallible;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll};
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Limited};
use hyper::body::{Body, Frame, Incoming as RequestBody};
use hyper::server::conn::http1;
use hyper::service::service_fn;
use hyper::{Request, Response, StatusCode};
use hyper_util::rt::{TokioIo, TokioTimer};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::sync::{Semaphore, mpsc, oneshot};

use crate::service::http_tls::{TlsFiles, TlsServer, window_after_handshake};
use crate::service::mcp::{BODY_MAX, HttpRequest, KEEPALIVE, Mcp, ResponseWriter};
use crate::service::{Actions, Service};

/// How long a client has to send a request's head (against a client that holds a connection and sends nothing).
#[doc(hidden)]
pub const HEADER_TIMEOUT: Duration = Duration::from_secs(10);
/// Connections served at once; the next waits to be accepted (against a client that opens connections without end).
/// Fixed: nothing a service says changes it.
#[doc(hidden)]
pub const MAX_CONNECTIONS: usize = 64;
/// How many pieces of a response may wait for a slow reader.
const CHANNEL: usize = 16;

/// The settings of a connection: **fixed for every service**. [`serve`] and [`serve_async`] use [`Limits::default`] and
/// take nothing else, so a service cannot change them; the five that bound a connection (the header time, the number of
/// connections, the pieces waiting, the request body of the MCP layer and its keep-alive interval) are constants of this
/// crate.
///
/// The type is public, hidden from the documentation, **only because p-robe's tests build a connection with short times**;
/// it is not API. If a later service needs the two times, they become a checked constructor, with a keep-alive of 1 to 30
/// seconds and a header time of 1 to 60.
///
/// **Why the keep-alive must stay under 45 seconds:** `pact` ends a call when its stream is silent for 45 seconds (its idle
/// timeout, `crates/p-act/doc/pact.md`, "Toward a service"), and the keep-alive comment is the only thing a stream carries while a call waits
/// for a person's answer; a keep-alive of 45 seconds or more would have `pact` read a live, waiting call as a dead
/// connection and answer the model `unknown`.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Limits {
    /// The interval of the keepalive comments on a stream.
    pub keepalive: Duration,
    pub header_timeout: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self { keepalive: KEEPALIVE, header_timeout: HEADER_TIMEOUT }
    }
}

/// The body of a response: what the blocking thread sends. Dropped before its end, it says the client is gone.
struct ChannelBody {
    receiver: mpsc::Receiver<Bytes>,
    cancel: Arc<AtomicBool>,
    ended: bool,
}

impl Body for ChannelBody {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        match self.receiver.poll_recv(cx) {
            Poll::Ready(Some(bytes)) => Poll::Ready(Some(Ok(Frame::data(bytes)))),
            Poll::Ready(None) => {
                self.ended = true;
                Poll::Ready(None)
            }
            Poll::Pending => Poll::Pending,
        }
    }
}

impl Drop for ChannelBody {
    fn drop(&mut self) {
        if !self.ended {
            self.cancel.store(true, Ordering::SeqCst);
        }
    }
}

type Head = (u16, Vec<(String, String)>);

/// What the MCP layer writes to, on the blocking thread.
struct ChannelWriter {
    head: Option<oneshot::Sender<Head>>,
    body: mpsc::Sender<Bytes>,
}

fn gone() -> std::io::Error {
    std::io::ErrorKind::BrokenPipe.into()
}

impl ResponseWriter for ChannelWriter {
    fn head(&mut self, status: u16, headers: &[(String, String)]) -> std::io::Result<()> {
        self.head.take().ok_or_else(gone)?.send((status, headers.to_vec())).map_err(|_| gone())
    }

    fn body(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        // Sent at once: a keepalive that waits in a buffer is no keepalive.
        self.body.blocking_send(Bytes::copy_from_slice(bytes)).map_err(|_| gone())
    }
}

fn status_only(status: StatusCode) -> Response<ChannelBody> {
    let (_, receiver) = mpsc::channel(1);
    let mut response = Response::new(ChannelBody { receiver, cancel: Arc::new(AtomicBool::new(false)), ended: true });
    *response.status_mut() = status;
    response
}

async fn handle<A: Actions + 'static>(
    service: Arc<Service<A>>,
    limits: Limits,
    request: Request<RequestBody>,
) -> Result<Response<ChannelBody>, Infallible> {
    let (parts, body) = request.into_parts();
    // One byte more than the layer allows, so that it can say 413 itself.
    let Ok(collected) = Limited::new(body, BODY_MAX + 1).collect().await else {
        return Ok(status_only(StatusCode::PAYLOAD_TOO_LARGE));
    };
    let http = HttpRequest {
        method: parts.method.as_str().to_string(),
        path: parts.uri.path().to_string(),
        headers: parts
            .headers
            .iter()
            .filter_map(|(name, value)| value.to_str().ok().map(|v| (name.as_str().to_string(), v.to_string())))
            .collect(),
        body: collected.to_bytes().to_vec(),
    };
    let (head_tx, head_rx) = oneshot::channel();
    let (body_tx, body_rx) = mpsc::channel(CHANNEL);
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    tokio::task::spawn_blocking(move || {
        let mcp = Mcp::new(&service).with_keepalive(limits.keepalive);
        let mut writer = ChannelWriter { head: Some(head_tx), body: body_tx };
        mcp.serve(&http, &worker_cancel, &mut writer);
        // `writer` is dropped here: the body ends.
    });
    let Ok((status, headers)) = head_rx.await else {
        // The layer wrote nothing: the call was cancelled, or the client is gone.
        return Ok(status_only(StatusCode::INTERNAL_SERVER_ERROR));
    };
    let mut response = Response::new(ChannelBody { receiver: body_rx, cancel, ended: false });
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
    for (name, value) in headers {
        if let (Ok(name), Ok(value)) =
            (hyper::header::HeaderName::from_bytes(name.as_bytes()), hyper::header::HeaderValue::from_str(&value))
        {
            response.headers_mut().append(name, value);
        }
    }
    Ok(response)
}

/// Serves one connection: one request, one response, then it closes.
///
/// # Errors
/// What `hyper` says when the connection breaks or the client sends what is not HTTP.
#[doc(hidden)]
pub async fn serve_connection<Io, A>(io: Io, service: Arc<Service<A>>, limits: Limits) -> Result<(), hyper::Error>
where
    Io: AsyncRead + AsyncWrite + Unpin + Send + 'static,
    A: Actions + 'static,
{
    http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(limits.header_timeout)
        .keep_alive(false)
        .serve_connection(TokioIo::new(io), service_fn(move |request| handle(service.clone(), limits, request)))
        .await
}

/// Where connections come from: a listener of any kind.
#[doc(hidden)]
pub trait Incoming: Send + Sync + 'static {
    type Io: AsyncRead + AsyncWrite + Unpin + Send + 'static;

    fn accept(&self) -> impl Future<Output = std::io::Result<Self::Io>> + Send;
}

impl Incoming for tokio::net::TcpListener {
    type Io = tokio::net::TcpStream;

    async fn accept(&self) -> std::io::Result<Self::Io> {
        tokio::net::TcpListener::accept(self).await.map(|(stream, _)| stream)
    }
}

impl Incoming for tokio::net::UnixListener {
    type Io = tokio::net::UnixStream;

    async fn accept(&self) -> std::io::Result<Self::Io> {
        tokio::net::UnixListener::accept(self).await.map(|(stream, _)| stream)
    }
}

/// Accepts connections until `shutdown` fires (or its sender is dropped), each on its own task, at most
/// [`MAX_CONNECTIONS`] at once. Plain: see [`accept_loop_tls`] for the same with TLS.
#[doc(hidden)]
pub async fn accept_loop<L: Incoming, A: Actions + 'static>(
    listener: L,
    service: Arc<Service<A>>,
    limits: Limits,
    shutdown: oneshot::Receiver<()>,
) {
    accept_loop_tls(listener, service, limits, shutdown, None).await;
}

/// As [`accept_loop`], and with `tls` every connection first does its TLS handshake **in its own task** (never in the accept
/// loop, so a client that sends no hello holds a connection slot and nothing else), and the handshake counts inside the same
/// header window: what it took is taken from the time left to send the request's head.
#[doc(hidden)]
pub async fn accept_loop_tls<L: Incoming, A: Actions + 'static>(
    listener: L,
    service: Arc<Service<A>>,
    limits: Limits,
    shutdown: oneshot::Receiver<()>,
    tls: Option<Arc<TlsServer>>,
) {
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut shutdown = shutdown;
    loop {
        let Ok(permit) = slots.clone().acquire_owned().await else { return };
        tokio::select! {
            _ = &mut shutdown => return,
            accepted = listener.accept() => match accepted {
                Ok(io) => {
                    let service = service.clone();
                    let acceptor = tls.as_ref().map(|tls| tls.acceptor());
                    tokio::spawn(async move {
                        match acceptor {
                            None => {
                                let _ = serve_connection(io, service, limits).await;
                            }
                            Some(acceptor) => {
                                let started = tokio::time::Instant::now();
                                if let Ok(Ok(stream)) =
                                    tokio::time::timeout(limits.header_timeout, acceptor.accept(io)).await
                                {
                                    let left = window_after_handshake(limits.header_timeout, started.elapsed());
                                    let _ = serve_connection(stream, service, Limits { header_timeout: left, ..limits })
                                        .await;
                                }
                            }
                        }
                        drop(permit);
                    });
                }
                // A failed accept (too many open files, a reset connection) is not the end of the service.
                Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
            },
        }
    }
}

/// What the listener needs: where to listen, and whether it speaks TLS.
///
/// **Without TLS (no `tls_cert` and no `tls_key`): loopback only, with no way to widen it.** An IP literal in `127.0.0.0/8`
/// or `::1` with a port from 1 to 65535. Refused when it is built (a start that names the member `listen` and never the
/// value): a host name (`localhost` too), a missing port, port 0, `0.0.0.0`, `::`, an IPv4 address written as an IPv6 one
/// (`::ffff:127.0.0.1`), and every other address. A service that must be reached from another machine without TLS is reached
/// through something that ends on the same host (an SSH forward, a proxy that ends TLS).
///
/// **With TLS (both `tls_cert` and `tls_key`, absolute paths): any IP literal with a port** may be listened on, still no
/// host name and no port 0. TLS 1.3 only, a host certificate and its key, **no client certificate**: the caller's identity is
/// the signed call and nothing else. See [`crate::service::http_tls`] for what is accepted and how the files are read again.
///
/// And so that nobody reads the reverse: **a peer's address is not trusted for anything**, loopback or not: the listener takes
/// identity only from the signed call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpSettings {
    listen: std::net::SocketAddr,
    tls: Option<TlsFiles>,
}

impl HttpSettings {
    /// The settings for `listen` (the service's own member, as text such as `127.0.0.1:8765` or `[::1]:8765`), **without TLS**:
    /// loopback only.
    ///
    /// # Errors
    /// `listen: ...` and what rule it breaks, never the value.
    pub fn new(listen: &str) -> Result<HttpSettings, crate::service::SettingsError> {
        HttpSettings::configured(listen, None, None)
    }

    /// The settings for the service's members `listen`, `tls_cert` and `tls_key`: both of the last two or neither, absolute
    /// paths. Neither is [`HttpSettings::new`]; both lets `listen` be any IP literal with a port. The files are read when the
    /// listener starts, not here.
    ///
    /// # Errors
    /// The member that breaks a rule, and the rule, never the value.
    pub fn configured(
        listen: &str,
        tls_cert: Option<&std::path::Path>,
        tls_key: Option<&std::path::Path>,
    ) -> Result<HttpSettings, crate::service::SettingsError> {
        use crate::service::settings::refused;
        let tls = match (tls_cert, tls_key) {
            (None, None) => None,
            (Some(_), None) => return Err(refused("tls_key", "tls_cert is given and needs it: both or neither")),
            (None, Some(_)) => return Err(refused("tls_cert", "tls_key is given and needs it: both or neither")),
            (Some(cert), Some(key)) => {
                if !cert.is_absolute() {
                    return Err(refused("tls_cert", "not an absolute path"));
                }
                if !key.is_absolute() {
                    return Err(refused("tls_key", "not an absolute path"));
                }
                Some(TlsFiles::new(cert.to_path_buf(), key.to_path_buf()))
            }
        };
        let address: std::net::SocketAddr =
            listen.parse().map_err(|_| refused("listen", "not an IP address and a port"))?;
        if address.port() == 0 {
            return Err(refused("listen", "port 0 is not a port to listen on"));
        }
        // `is_loopback` is `127.0.0.0/8` for IPv4 and only `::1` for IPv6: an IPv4-mapped address is not loopback.
        if tls.is_none() && !address.ip().is_loopback() {
            return Err(refused(
                "listen",
                "not a loopback address (127.0.0.0/8 or ::1); a listener without TLS is loopback only",
            ));
        }
        Ok(HttpSettings { listen: address, tls })
    }

    /// The address that will be listened on.
    #[must_use]
    pub fn listen(&self) -> std::net::SocketAddr {
        self.listen
    }

    /// The certificate and key files, if the listener speaks TLS.
    #[must_use]
    pub fn tls(&self) -> Option<&TlsFiles> {
        self.tls.as_ref()
    }
}

/// Listens on the address of `settings` and serves `service` until the future is dropped, **on the runtime it is awaited
/// on**: it makes none of its own, so a service that already has one (a daemon with its own tokio) runs this on it, and
/// the connections' blocking work goes to that runtime's blocking pool. `announce` is called with the address once it is
/// bound, before the first connection is accepted (a service says so on its own terminal).
///
/// # Errors
/// The address cannot be used (`cannot listen on ...`).
pub async fn serve_async<A: Actions + 'static>(
    settings: &HttpSettings,
    service: Arc<Service<A>>,
    announce: impl FnOnce(&str),
) -> Result<(), String> {
    let listen = settings.listen();
    // The pair is read before anything is bound: one `rustls` refuses is a start that does not happen, naming the member.
    let tls = match settings.tls() {
        Some(files) => Some(Arc::new(TlsServer::load(files).map_err(|e| e.to_string())?)),
        None => None,
    };
    let listener =
        tokio::net::TcpListener::bind(listen).await.map_err(|e| format!("cannot listen on {listen}: {e}"))?;
    announce(&listen.to_string());
    // The sender is kept for as long as this future runs: dropping it would stop the loop.
    let (_keep, shutdown) = tokio::sync::oneshot::channel();
    // The files are read again while the loop runs, in the same future: both end together.
    let fresh = async {
        match &tls {
            Some(tls) => tls.keep_fresh(crate::service::http_tls::RELOAD_EVERY, |line| service.note(line)).await,
            None => std::future::pending().await,
        }
    };
    tokio::select! {
        () = accept_loop_tls(listener, service.clone(), Limits::default(), shutdown, tls.clone()) => {}
        () = fresh => {}
    }
    Ok(())
}

/// [`serve_async`] on a runtime this makes (multi-threaded), until the process ends: **for a service that has no runtime
/// of its own**. A service that has one calls [`serve_async`] on it and must not call this.
///
/// # Errors
/// The runtime cannot be made, or the address cannot be used (`cannot listen on ...`).
pub fn serve<A: Actions + 'static>(
    settings: &HttpSettings,
    service: Arc<Service<A>>,
    announce: impl FnOnce(&str),
) -> Result<(), String> {
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| e.to_string())?;
    runtime.block_on(serve_async(settings, service, announce))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_loopback_ip_literal_with_a_port_is_accepted() {
        for good in
            ["127.0.0.1:8765", "127.0.0.1:1", "127.0.0.1:65535", "127.1.2.3:80", "[::1]:8765", "127.255.255.254:9"]
        {
            let settings = HttpSettings::new(good).unwrap_or_else(|e| panic!("{good}: {e}"));
            assert_eq!(settings.listen().to_string(), good);
        }
        for (bad, why) in [
            ("localhost:8765", "not an IP address and a port"),
            ("example.org:80", "not an IP address and a port"),
            ("127.0.0.1", "not an IP address and a port"),
            ("", "not an IP address and a port"),
            (":8765", "not an IP address and a port"),
            ("127.0.0.1:", "not an IP address and a port"),
            ("127.0.0.1:65536", "not an IP address and a port"),
            ("127.0.0.1:-1", "not an IP address and a port"),
            ("::1:8765", "not an IP address and a port"),
            ("[::1]", "not an IP address and a port"),
            ("127.0.0.1:0", "port 0"),
            ("[::1]:0", "port 0"),
            ("0.0.0.0:8765", "not a loopback"),
            ("[::]:8765", "not a loopback"),
            ("[::ffff:127.0.0.1]:8765", "not a loopback"),
            ("[::ffff:7f00:1]:8765", "not a loopback"),
            ("10.0.0.1:8765", "not a loopback"),
            ("192.168.1.2:8765", "not a loopback"),
            ("8.8.8.8:53", "not a loopback"),
            ("[fe80::1]:8765", "not a loopback"),
            ("[2001:db8::1]:8765", "not a loopback"),
            ("128.0.0.1:8765", "not a loopback"),
            ("126.255.255.255:8765", "not a loopback"),
            ("127.0.0.1:8765 ", "not an IP address and a port"),
            (" 127.0.0.1:8765", "not an IP address and a port"),
            ("127.0.0.1:8765\n", "not an IP address and a port"),
        ] {
            let error = HttpSettings::new(bad).unwrap_err();
            assert_eq!(error.member(), "listen", "{bad:?}");
            assert!(error.to_string().starts_with("listen: ") && error.to_string().contains(why), "{bad:?}: {error}");
            // The value is never in the message.
            assert!(bad.len() < 3 || !error.to_string().contains(bad.trim()), "{bad:?}: {error}");
        }
        let error = HttpSettings::new("secret-host.example:8765").unwrap_err();
        assert!(!error.to_string().contains("secret"), "{error}");
    }
}
