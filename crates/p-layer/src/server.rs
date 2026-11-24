//! The routes and the listeners. Read-only, `GET` only: the pages `/`, `/threads`, `/irqs`, `/kernel`, their
//! assets under `/assets/`, the records at `/api/{host,threads,irqs,kernel}` and the WebSocket at `/ws`.

use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::{Extension, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::{Semaphore, watch};

use crate::ui::{self, Part};
use crate::view::{SCHEMA_VERSION, Sampler, ThreadFilter};

const MAX_CONNECTIONS: usize = 256;

/// What every handler works on.
pub struct AppState {
    pub sampler: Sampler,
    /// The time between two snapshots of a subscribed topic.
    pub sample_interval: Duration,
}

impl AppState {
    /// A state on `sampler`, which should give a reading again for at most half of `sample_interval`.
    #[must_use]
    pub fn new(sampler: Sampler, sample_interval: Duration) -> Self {
        Self { sampler, sample_interval }
    }
}

/// Who is on the other end of a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The Unix socket: the credentials the kernel gave.
    Local { uid: u32, gid: u32 },
    /// The TCP listener: no identity, read-only for good.
    Tcp,
}

/// A view a client can ask for.
#[derive(Clone, Debug)]
pub enum View {
    Host,
    Threads(ThreadFilter),
    Irqs,
    Kernel,
}

/// How a view is written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    /// The typed record.
    Json,
    /// The same record through its template.
    Html(Part),
}

fn written<T: serde::Serialize>(
    record: &T,
    shape: Shape,
    html: impl FnOnce(&T, Part) -> askama::Result<String>,
) -> Result<String, p_roc::Error> {
    let failed = |what: &str, detail: String| p_roc::Error::Parse { what: what.into(), detail };
    match shape {
        Shape::Json => serde_json::to_string(record).map_err(|e| failed("record", e.to_string())),
        Shape::Html(part) => html(record, part).map_err(|e| failed("page", e.to_string())),
    }
}

/// The view, read once, as its JSON record or as HTML. Blocking: it reads `/proc` and `/sys`.
///
/// # Errors
/// What p-roc could not read at all.
pub fn render(state: &AppState, view: &View, shape: Shape) -> Result<String, p_roc::Error> {
    match view {
        View::Host => written(&*state.sampler.host()?, shape, ui::host),
        View::Threads(filter) => {
            written(&filter.apply(&*state.sampler.threads()?), shape, |v, part| ui::threads(v, filter, part))
        }
        View::Irqs => written(&*state.sampler.irqs()?, shape, ui::irqs),
        View::Kernel => written(&state.sampler.kernel()?, shape, ui::kernel),
    }
}

/// [`render`] off the async threads. The error is text fit to be sent.
pub(crate) async fn render_blocking(state: &Arc<AppState>, view: View, shape: Shape) -> Result<String, String> {
    let st = Arc::clone(state);
    match tokio::task::spawn_blocking(move || render(&st, &view, shape)).await {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(e)) => Err(p_ermit::text::escape_clipped(&e.to_string(), 512).text),
        Err(_) => Err("the reader stopped".into()),
    }
}

fn answer(status: StatusCode, content_type: &'static str, cache: &'static str, body: Body) -> Response {
    let mut r = Response::new(body);
    *r.status_mut() = status;
    r.headers_mut().insert(header::CONTENT_TYPE, header::HeaderValue::from_static(content_type));
    r.headers_mut().insert(header::CACHE_CONTROL, header::HeaderValue::from_static(cache));
    r
}

fn json(status: StatusCode, body: String) -> Response {
    answer(status, "application/json", "no-store", body.into())
}

/// What a browser renders or runs: a page or an asset, with the headers that bind it to this origin and its type.
fn for_browser(content_type: &'static str, cache: &'static str, body: Body) -> Response {
    let mut r = answer(StatusCode::OK, content_type, cache, body);
    let h = r.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(ui::CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("same-origin"));
    r
}

/// An embedded asset. Its URL in a page carries the hash of the file (`?v=`), so that answer may be kept for good.
fn asset(file: ui::Asset, versioned: bool) -> Response {
    let cache = if versioned { "public, max-age=31536000, immutable" } else { "no-cache" };
    for_browser(file.content_type, cache, Body::from(file.body.into_owned()))
}

/// An error body: the check that refused the request, and why.
pub(crate) fn refusal(status: StatusCode, check: &str, message: &str) -> Response {
    let body = serde_json::json!({ "schema_version": SCHEMA_VERSION, "error": { "check": check, "message": message } });
    json(status, body.to_string())
}

/// Whether `value` is the authority of a loopback name: `localhost` (any case), `127.0.0.1` or `[::1]`,
/// alone or with a port.
fn is_loopback_authority(value: &str) -> bool {
    let (name, rest) = match value.strip_prefix("[::1]") {
        Some(rest) => ("[::1]", rest),
        None => value.split_at(value.find(':').unwrap_or(value.len())),
    };
    let port_ok = match rest.strip_prefix(':') {
        Some(port) => port.bytes().all(|b| b.is_ascii_digit()) && port.parse::<u16>().is_ok(),
        None => rest.is_empty(),
    };
    port_ok && (name == "[::1]" || name == "127.0.0.1" || name.eq_ignore_ascii_case("localhost"))
}

/// The one `Host` must be a loopback name: a page whose own name was rebound to this machine is
/// same-origin to itself, and only `Host` tells it from a page opened under a loopback name.
fn check_host(headers: &HeaderMap) -> Result<(), &'static str> {
    let mut hosts = headers.get_all(header::HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return Err("not exactly one Host");
    };
    match host.to_str() {
        Ok(h) if is_loopback_authority(h) => Ok(()),
        _ => Err("Host is not localhost, 127.0.0.1 or [::1]"),
    }
}

/// An `Origin` that is present must name the host of `Host`: a page of another site, open in the same
/// browser, must not reach a forwarded port. A request without `Origin` is not from a browser page.
fn check_origin(headers: &HeaderMap) -> Result<(), &'static str> {
    let mut origins = headers.get_all(header::ORIGIN).iter();
    let Some(origin) = origins.next() else { return Ok(()) };
    let mut hosts = headers.get_all(header::HOST).iter();
    let (Some(host), None, None) = (hosts.next(), hosts.next(), origins.next()) else {
        return Err("Origin without exactly one Host, or more than one Origin");
    };
    let authority = origin.to_str().ok().and_then(|o| o.split_once("://")).map(|(_, a)| a);
    match (authority, host.to_str()) {
        (Some(a), Ok(h)) if !a.is_empty() && a.eq_ignore_ascii_case(h) => Ok(()),
        _ => Err("Origin does not match Host"),
    }
}

async fn dispatch(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if let Err(why) = check_host(req.headers()) {
        return refusal(StatusCode::FORBIDDEN, "host", why);
    }
    if let Err(why) = check_origin(req.headers()) {
        return refusal(StatusCode::FORBIDDEN, "origin", why);
    }
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or_default();
    let file = path.strip_prefix("/assets/").and_then(ui::asset);
    let page = Shape::Html(Part::Page);
    let threads = View::Threads(ThreadFilter::default());
    let (mut view, shape) = match path.as_str() {
        "/ws" => (None, Shape::Json),
        "/api/host" => (Some(View::Host), Shape::Json),
        "/api/threads" => (Some(threads), Shape::Json),
        "/api/irqs" => (Some(View::Irqs), Shape::Json),
        "/api/kernel" => (Some(View::Kernel), Shape::Json),
        "/" => (Some(View::Host), page),
        "/threads" => (Some(threads), page),
        "/irqs" => (Some(View::Irqs), page),
        "/kernel" => (Some(View::Kernel), page),
        _ if file.is_some() => (None, Shape::Json),
        _ => return refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built"),
    };
    if req.method() != Method::GET {
        return refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "only GET is built");
    }
    if let Some(file) = file {
        return asset(file, query.split('&').any(|field| field.starts_with("v=")));
    }
    if let Some(View::Threads(filter)) = &mut view {
        let parsed = if shape == page { ThreadFilter::parse_form(query) } else { ThreadFilter::parse(query) };
        match parsed {
            Ok(f) => *filter = f,
            Err(why) => return refusal(StatusCode::BAD_REQUEST, "filter", &why),
        }
    }
    let Some(view) = view else { return crate::ws::upgrade(state, req) };
    match (render_blocking(&state, view, shape).await, shape) {
        (Ok(body), Shape::Json) => json(StatusCode::OK, body),
        (Ok(body), Shape::Html(_)) => for_browser("text/html; charset=utf-8", "no-store", body.into()),
        (Err(why), _) => refusal(StatusCode::INTERNAL_SERVER_ERROR, "read", &why),
    }
}

/// The router for `state`. The accept loops add the [`Caller`] of each connection.
pub fn router(state: Arc<AppState>) -> Router {
    Router::new().fallback(dispatch).with_state(state)
}

async fn serve_connection<IO>(io: IO, app: Router, caller: Caller)
where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = TowerToHyperService::new(app.layer(Extension(caller)));
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
    let _ = http.serve_connection(TokioIo::new(io), service).with_upgrades().await;
}

/// Binds the socket: its directory is made (0755) if missing and must then be a real directory (not a
/// symlink), owned by the uid the daemon runs as and not writable by group or others. A stale socket file
/// is removed (anything else at that path is an error), and the socket is mode 0666: every local account
/// may connect, the identity is the kernel's.
///
/// # Errors
/// I/O, a directory that fails one of its checks, or something that is not a socket at `path`.
pub fn bind_unix(path: &Path) -> std::io::Result<UnixListener> {
    let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    if !dir.exists() {
        std::fs::DirBuilder::new().mode(0o755).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    }
    check_socket_dir(dir, p_ermit::peer::own_uid())?;
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => std::fs::remove_file(path)?,
        Ok(_) => {
            let what = format!("{}: exists and is not a socket", path.display());
            return Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, what));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// The socket's directory: a real directory, owned by `uid`, not writable by group or others. Nobody else
/// can write to such a directory, so it cannot change between this check and the bind. Changes nothing.
///
/// # Errors
/// The directory cannot be looked at, or fails one of the checks (the path and the check).
pub fn check_socket_dir(dir: &Path, uid: u32) -> std::io::Result<()> {
    let meta = std::fs::symlink_metadata(dir)?;
    let refuse = |what: &str| {
        let what = format!("{}: the socket's directory {what}", dir.display());
        Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, what))
    };
    if !meta.file_type().is_dir() {
        return refuse("is not a directory (a symlink is refused)");
    }
    if meta.uid() != uid {
        return refuse(&format!("is owned by uid {}, not by the daemon's uid {uid}", meta.uid()));
    }
    let mode = meta.permissions().mode() & 0o7777;
    if mode & 0o022 != 0 {
        return refuse(&format!("is writable by group or others (mode {mode:04o})"));
    }
    Ok(())
}

/// Accepts one connection and reads who it is from the kernel (`SO_PEERCRED` on Linux). `None` for a
/// connection whose peer cannot be read: it is dropped.
///
/// # Errors
/// The error of `accept`.
pub async fn accept_local(listener: &UnixListener) -> std::io::Result<Option<(UnixStream, Caller)>> {
    let (stream, _) = listener.accept().await?;
    Ok(p_ermit::peer::Peer::read_credentials(&stream)
        .ok()
        .map(|peer| (stream, Caller::Local { uid: peer.uid(), gid: peer.gid() })))
}

/// Serves the Unix socket until `shutdown` turns true.
pub async fn serve_unix(state: Arc<AppState>, listener: UnixListener, mut shutdown: watch::Receiver<bool>) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = accept_local(&listener) => {
                let Ok(Some((stream, caller))) = accepted else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let app = app.clone();
                tokio::spawn(async move {
                    serve_connection(stream, app, caller).await;
                    drop(permit);
                });
            }
        }
    }
}

/// Serves the read-only TCP listener until `shutdown` turns true.
pub async fn serve_tcp(state: Arc<AppState>, listener: TcpListener, mut shutdown: watch::Receiver<bool>) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let app = app.clone();
                tokio::spawn(async move {
                    serve_connection(stream, app, Caller::Tcp).await;
                    drop(permit);
                });
            }
        }
    }
}

/// Everything `player serve` runs, until `stop` completes: the Unix socket, and the TCP listener if
/// `tcp` is given. The socket file is removed at the end.
///
/// # Errors
/// A listener that cannot be bound.
pub async fn run(
    state: Arc<AppState>,
    socket: &Path,
    tcp: Option<SocketAddr>,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    let (tx, rx) = watch::channel(false);
    let unix = bind_unix(socket).map_err(|e| format!("{}: cannot bind the socket: {e}", socket.display()))?;
    let mut tasks = vec![tokio::spawn(serve_unix(Arc::clone(&state), unix, rx.clone()))];
    if let Some(addr) = tcp {
        let listener = TcpListener::bind(addr).await.map_err(|e| format!("cannot listen on {addr}: {e}"))?;
        tasks.push(tokio::spawn(serve_tcp(Arc::clone(&state), listener, rx)));
    }
    stop.await;
    let _ = tx.send(true);
    for t in tasks {
        let _ = t.await;
    }
    let _ = std::fs::remove_file(socket);
    Ok(())
}
