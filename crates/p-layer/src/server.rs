//! The routes and the listeners. The TCP listener is read-only, `GET` only: the pages `/`, `/threads`, `/irqs`,
//! `/kernel`, their assets under `/assets/`, the records at `/api/{host,threads,irqs,kernel}` and the WebSocket at
//! `/ws`. The view socket serves the same, and the change routes of `crate::changes` for a connection that passed a
//! file descriptor with its first message (`crate::fdpass`). The change socket admits one account and serves
//! `POST /act` (`crate::act`), `POST /unit` and `POST /undo` (`crate::manage`), one request per connection; every other
//! path on it is refused `not_built`.

use std::collections::HashMap;
use std::ffi::OsString;
use std::net::SocketAddr;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::Response;
use axum::{Extension, Router};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, UnixListener, UnixStream};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, watch};

use crate::act::{self, MAX_BODY_BYTES};
use crate::config::{CHANGE_SOCKET_NAME, ChangeAccess};
use crate::engine::Engine;
use crate::fdpass;
use crate::manage::{self, Manage};
use crate::person;
use crate::ui::{self, Part};
use crate::view::{SCHEMA_VERSION, Sampler, ThreadFilter};

/// How long a connection on the view socket may take to send its first bytes.
const FIRST_READ_TIMEOUT: Duration = Duration::from_secs(10);

/// The most connections at once on the view socket, and on the TCP listener; above it a connection is dropped.
pub const MAX_CONNECTIONS: usize = 256;

/// The most connections of one uid at once on the view socket whose first message passed no descriptor (pages, and the
/// WebSocket sessions of a forwarded `player web` among them); above it a connection of that uid is dropped. Not
/// measured yet: the cap of the change socket's one peer.
pub const MAX_CONNECTIONS_PER_UID: usize = 8;

/// The most connections of one uid at once on the view socket whose first message passed a descriptor (the CLI's and
/// the TUI's, which make the changes), counted apart so that what a forwarded port holds does not take their places.
pub const MAX_DESCRIPTOR_CONNECTIONS_PER_UID: usize = 8;

/// The most connections of one uid at once that have not yet sent their first message: they are not yet known to
/// pass a descriptor or not, so they may be of either kind, and live no longer than [`FIRST_READ_TIMEOUT`].
const MAX_FIRST_READS_PER_UID: usize = MAX_CONNECTIONS_PER_UID + MAX_DESCRIPTOR_CONNECTIONS_PER_UID;

/// The open connections of each uid.
#[derive(Clone, Default)]
struct UidCounts(Arc<Mutex<HashMap<u32, usize>>>);

impl UidCounts {
    /// One more connection of `uid`, unless it has `max` already.
    fn take(&self, uid: u32, max: usize) -> Option<UidSlot> {
        let mut counts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let n = counts.entry(uid).or_default();
        if *n >= max {
            return None;
        }
        *n += 1;
        Some(UidSlot { counts: self.clone(), uid })
    }
}

/// One connection of a uid, counted until dropped.
struct UidSlot {
    counts: UidCounts,
    uid: u32,
}

impl Drop for UidSlot {
    fn drop(&mut self) {
        let mut counts = self.counts.0.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = counts.get_mut(&self.uid) {
            *n -= 1;
            if *n == 0 {
                counts.remove(&self.uid);
            }
        }
    }
}

/// A connection's places under the caps, held while it is open; a WebSocket session keeps them past the upgrade.
#[derive(Clone)]
pub(crate) struct Slot {
    _held: Arc<(OwnedSemaphorePermit, Option<UidSlot>)>,
}

impl Slot {
    fn new(permit: OwnedSemaphorePermit, uid: Option<UidSlot>) -> Self {
        Self { _held: Arc::new((permit, uid)) }
    }
}

/// What every handler works on.
pub struct AppState {
    pub sampler: Sampler,
    /// The time between two snapshots of a subscribed topic.
    pub sample_interval: Duration,
    /// The engine of the change routes (`crate::changes`); without it they are not served.
    pub changes: Option<Arc<Engine<person::System>>>,
    /// The helper of the unit routes (`crate::units`); without it they are not served.
    pub units: Option<Arc<crate::units::Units>>,
    /// The site's debug wrappers (`debug_wrapper` of the configuration), in addition to the presets.
    pub debug_wrappers: Vec<crate::unitfile::Wrapper>,
}

impl AppState {
    /// A state on `sampler`, which should give a reading again for at most half of `sample_interval`.
    #[must_use]
    pub fn new(sampler: Sampler, sample_interval: Duration) -> Self {
        Self { sampler, sample_interval, changes: None, units: None, debug_wrappers: Vec::new() }
    }

    /// This state with the change routes of the view socket served through `engine`.
    #[must_use]
    pub fn with_changes(mut self, engine: Arc<Engine<person::System>>) -> Self {
        self.changes = Some(engine);
        self
    }
}

impl AppState {
    /// This state with the site's debug wrappers offered besides the presets.
    #[must_use]
    pub fn with_debug_wrappers(mut self, wrappers: Vec<crate::unitfile::Wrapper>) -> Self {
        self.debug_wrappers = wrappers;
        self
    }

    /// This state with the unit routes of the view socket served by running `helper` (this program) as the user.
    #[must_use]
    pub fn with_units(mut self, helper: impl Into<std::path::PathBuf>) -> Self {
        self.units = Some(Arc::new(crate::units::Units::new(helper)));
        self
    }
}

/// Whether the connection's first message passed a file descriptor (`crate::fdpass`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Passed(pub bool);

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

impl View {
    /// The id of the element that is the view's live part.
    pub(crate) fn live_id(&self) -> &'static str {
        match self {
            View::Host => "host-live",
            View::Threads(_) => "threads-live",
            View::Irqs => "irqs-live",
            View::Kernel => "kernel-live",
        }
    }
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
        View::Kernel => written(&*state.sampler.kernel()?, shape, ui::kernel),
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
    r.headers_mut().insert(header::X_CONTENT_TYPE_OPTIONS, header::HeaderValue::from_static("nosniff"));
    r
}

pub(crate) fn json(status: StatusCode, body: String) -> Response {
    answer(status, "application/json", "no-store", body.into())
}

/// What a browser renders or runs: a page or an asset, with the headers that bind it to this origin.
pub(crate) fn for_browser(content_type: &'static str, cache: &'static str, body: Body) -> Response {
    let mut r = answer(StatusCode::OK, content_type, cache, body);
    let h = r.headers_mut();
    h.insert(header::CONTENT_SECURITY_POLICY, header::HeaderValue::from_static(ui::CSP));
    h.insert(header::X_FRAME_OPTIONS, header::HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, header::HeaderValue::from_static("same-origin"));
    r
}

/// An embedded asset. Its URL in a page carries the hash of the file (`?v=`), so that answer may be kept for good.
pub(crate) fn asset(file: ui::Asset, versioned: bool) -> Response {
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

/// A `Sec-Fetch-Site` that is present must be one `same-origin` or `none`: a page of another site, or of another
/// port of the same machine, must not time a view. Only a browser sends it.
fn check_fetch_site(headers: &HeaderMap) -> Result<(), &'static str> {
    let mut values = headers.get_all("sec-fetch-site").iter().map(header::HeaderValue::as_bytes);
    match (values.next(), values.next()) {
        (None, _) | (Some(b"same-origin" | b"none"), None) => Ok(()),
        _ => Err("Sec-Fetch-Site is neither same-origin nor none, or there is more than one"),
    }
}

/// The three checks every request passes before its path is looked at: the `Host`, the `Origin` and the
/// `Sec-Fetch-Site`. The refusal to send, if one fails.
pub(crate) fn check_request(headers: &HeaderMap) -> Option<Response> {
    if let Err(why) = check_host(headers) {
        return Some(refusal(StatusCode::FORBIDDEN, "host", why));
    }
    if let Err(why) = check_origin(headers) {
        return Some(refusal(StatusCode::FORBIDDEN, "origin", why));
    }
    check_fetch_site(headers).err().map(|why| refusal(StatusCode::FORBIDDEN, "fetch_site", why))
}

/// The header with which `player web` asks for the pages of a browser session (the script and the controls of
/// [`Part::Session`]). Any local account may send it: the controls it adds change nothing by themselves.
pub const SESSION_PAGES_HEADER: &str = "x-player-session-pages";

async fn dispatch(State(state): State<Arc<AppState>>, req: Request) -> Response {
    if let Some(refused) = check_request(req.headers()) {
        return refused;
    }
    let path = req.uri().path().to_owned();
    if let Some(route) = crate::changes::route(&path) {
        return crate::changes::serve(state, route, req).await;
    }
    if let Some(route) = crate::units::route(&path) {
        return crate::units::serve(state, route, req).await;
    }
    if crate::pages::PATHS.contains(&path.as_str()) {
        return crate::pages::serve(state, &path, req).await;
    }
    let query = req.uri().query().unwrap_or_default();
    let file = path.strip_prefix("/assets/").and_then(ui::asset);
    let session = req.headers().contains_key(SESSION_PAGES_HEADER);
    let page = Shape::Html(if session { Part::Session } else { Part::Page });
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

/// Which socket a connection came in on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Served {
    /// The view socket or the TCP listener: hyper's buffer, keep-alive.
    Views,
    /// The change socket: [`MAX_CHANGE_REQUEST_BYTES`] of buffer, one request per connection.
    Change,
}

/// `slot` is released when the connection and any WebSocket session on it end.
async fn serve_connection<IO>(io: IO, app: Router, caller: Caller, slot: Slot, served: Served, passed: Passed)
where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service =
        TowerToHyperService::new(app.layer(Extension(caller)).layer(Extension(slot)).layer(Extension(passed)));
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
    if served == Served::Change {
        http.max_buf_size(MAX_CHANGE_REQUEST_BYTES).keep_alive(false);
    }
    let _ = http.serve_connection(TokioIo::new(io), service).with_upgrades().await;
}

/// The directory of the socket at `path`; `.` for a bare file name.
#[must_use]
pub fn socket_dir(path: &Path) -> &Path {
    path.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."))
}

/// The change socket beside the view socket at `socket`: [`CHANGE_SOCKET_NAME`] in its directory.
#[must_use]
pub fn change_socket_path(socket: &Path) -> PathBuf {
    socket_dir(socket).join(CHANGE_SOCKET_NAME)
}

/// A stale socket file at `path` is removed; anything else there is an error.
fn remove_stale(path: &Path) -> std::io::Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => std::fs::remove_file(path),
        Ok(_) => {
            let what = format!("{}: exists and is not a socket", path.display());
            Err(std::io::Error::new(std::io::ErrorKind::AlreadyExists, what))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Binds the socket: its directory is made (0755) if missing, under ancestors that pass
/// [`check_socket_ancestors`], and must then pass [`check_socket_dir`]. A stale socket file is removed (anything
/// else at that path is an error), and the socket is mode 0666: every local account may connect, the identity is
/// the kernel's.
///
/// # Errors
/// I/O, a directory that fails one of its checks, or something that is not a socket at `path`.
pub fn bind_unix(path: &Path) -> std::io::Result<UnixListener> {
    let (dir, uid) = (socket_dir(path), p_ermit::peer::own_uid());
    if !dir.exists() {
        check_socket_ancestors(dir, uid)?;
        std::fs::DirBuilder::new().mode(0o755).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    }
    check_socket_dir(dir, uid)?;
    remove_stale(path)?;
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// Binds the change socket at `path`, in a directory that passes [`check_socket_dir`] (none is made): a stale
/// socket file is removed, then bind, mode 0600, group `gid`, mode 0660, and a last look at the file. Any
/// difference refuses, and the file is removed.
///
/// # Errors
/// I/O, the directory's checks, something that is not a socket at `path`, or a last look that differs.
pub fn bind_change(path: &Path, gid: u32) -> std::io::Result<UnixListener> {
    check_socket_dir(socket_dir(path), p_ermit::peer::own_uid())?;
    remove_stale(path)?;
    let listener = UnixListener::bind(path)?;
    match give_to_group(path, gid) {
        Ok(()) => Ok(listener),
        Err(e) => {
            drop(listener);
            let _ = std::fs::remove_file(path);
            Err(e)
        }
    }
}

fn give_to_group(path: &Path, gid: u32) -> std::io::Result<()> {
    use p_ermit::socket::GiveError;
    match p_ermit::socket::give_to_group(path, gid, &mut |_| {}) {
        Ok(()) => Ok(()),
        Err(GiveError::Private(e) | GiveError::Group(e) | GiveError::Mode(e) | GiveError::Look(e)) => Err(e),
        Err(GiveError::Differs(seen)) => {
            let what = format!(
                "{}: on the last look not a socket of uid {}, group {gid}, mode 0660 (uid {}, group {}, mode {:04o})",
                path.display(),
                p_ermit::peer::own_uid(),
                seen.uid,
                seen.gid,
                seen.mode
            );
            Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, what))
        }
    }
}

/// The most symlinks followed on the way to the socket's directory.
const MAX_LINKS: usize = 40;

/// The names of `path` that a walk takes, without its root and its `.`.
fn steps(path: &Path) -> impl DoubleEndedIterator<Item = OsString> {
    path.components().filter_map(|c| match c {
        Component::Normal(name) => Some(name.to_owned()),
        Component::ParentDir => Some("..".into()),
        _ => None,
    })
}

/// Every directory on the way to `dir`, from `/` down and without `dir` itself: owned by root or `uid`, and not
/// writable by group or others unless sticky. A symlink on the way is owned by one of the two as well, and the way it
/// points is walked alike. So at each step only root and `uid` can replace what is looked at next. Changes nothing.
///
/// # Errors
/// Something on the way cannot be looked at, or fails one of the checks (its path and the check).
pub fn check_socket_ancestors(dir: &Path, uid: u32) -> std::io::Result<()> {
    let refuse = |at: &Path, what: &str| {
        Err(std::io::Error::new(std::io::ErrorKind::PermissionDenied, format!("{}: {what}", at.display())))
    };
    let foreign = |meta: &std::fs::Metadata| {
        let owner = meta.uid();
        (owner != 0 && owner != uid)
            .then(|| format!("is owned by uid {owner}, neither root nor the daemon's uid {uid}"))
    };
    let ancestor = |at: &Path, meta: &std::fs::Metadata| {
        let mode = meta.permissions().mode() & 0o7777;
        let what = if !meta.is_dir() {
            "is not a directory".to_owned()
        } else if let Some(what) = foreign(meta) {
            what
        } else if mode & 0o022 != 0 && mode & 0o1000 == 0 {
            format!("is writable by group or others and not sticky (mode {mode:04o})")
        } else {
            return Ok(());
        };
        refuse(at, &format!("an ancestor of the socket's directory {what}"))
    };
    let mut at = PathBuf::from("/");
    ancestor(&at, &std::fs::symlink_metadata(&at)?)?;
    let mut ahead: Vec<OsString> = steps(&std::path::absolute(dir)?).rev().skip(1).collect();
    let mut links = 0;
    while let Some(step) = ahead.pop() {
        if step == ".." {
            at.pop();
            continue;
        }
        let next = at.join(step);
        let meta = std::fs::symlink_metadata(&next)?;
        if !meta.is_symlink() {
            ancestor(&next, &meta)?;
            at = next;
            continue;
        }
        links += 1;
        if links > MAX_LINKS {
            return refuse(&next, "too many symlinks on the way to the socket's directory");
        }
        if let Some(what) = foreign(&meta) {
            return refuse(&next, &format!("a symlink on the way to the socket's directory {what}"));
        }
        let target = std::fs::read_link(&next)?;
        if target.is_absolute() {
            at = PathBuf::from("/");
        }
        ahead.extend(steps(&target).rev());
    }
    Ok(())
}

/// The socket's directory: its ancestors pass [`check_socket_ancestors`], and it is a real directory (not a symlink),
/// owned by `uid`, not writable by group or others. Nobody but root and `uid` can then change what its path names
/// between this check and the bind. Changes nothing.
///
/// # Errors
/// A directory cannot be looked at, or fails one of the checks (the path and the check).
pub fn check_socket_dir(dir: &Path, uid: u32) -> std::io::Result<()> {
    check_socket_ancestors(dir, uid)?;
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

/// Serves the Unix socket until `shutdown` turns true: at most [`MAX_CONNECTIONS`] connections, and of one uid (root's
/// too) at most [`MAX_CONNECTIONS_PER_UID`] that passed no descriptor and [`MAX_DESCRIPTOR_CONNECTIONS_PER_UID`] that did,
/// counted after the first message tells which; until then [`MAX_FIRST_READS_PER_UID`].
pub async fn serve_unix(state: Arc<AppState>, listener: UnixListener, mut shutdown: watch::Receiver<bool>) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let (reading, plain, passing) = (UidCounts::default(), UidCounts::default(), UidCounts::default());
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = accept_local(&listener) => {
                let Ok(Some((stream, caller))) = accepted else { continue };
                let Caller::Local { uid, .. } = caller else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let Some(unread) = reading.take(uid, MAX_FIRST_READS_PER_UID) else { continue };
                let (app, plain, passing) = (app.clone(), plain.clone(), passing.clone());
                tokio::spawn(async move {
                    // The first bytes, and whether a descriptor came with them: what makes a change acceptable.
                    let first = tokio::time::timeout(FIRST_READ_TIMEOUT, fdpass::read_first(&stream)).await;
                    let Ok(Ok((head, passed))) = first else { return };
                    if head.is_empty() {
                        return;
                    }
                    // The place of its kind, taken only now that the kind is known.
                    let (counts, max) = if passed {
                        (&passing, MAX_DESCRIPTOR_CONNECTIONS_PER_UID)
                    } else {
                        (&plain, MAX_CONNECTIONS_PER_UID)
                    };
                    let Some(own) = counts.take(uid, max) else { return };
                    drop(unread);
                    let slot = Slot::new(permit, Some(own));
                    let io = fdpass::Prefixed::new(head, stream);
                    serve_connection(io, app, caller, slot, Served::Views, Passed(passed)).await;
                });
            }
        }
    }
}

/// The change socket's name in a log line.
const CHANGE_LABEL: &str = "change socket";

/// The most connections of the change socket's one peer at once; above it a connection is dropped.
pub const MAX_CHANGE_CONNECTIONS: usize = 8;

/// The most bytes of a request's head on the change socket.
pub const MAX_CHANGE_REQUEST_BYTES: usize = 64 * 1024;

/// How long the body of `POST /act` may take to arrive once its head is read.
pub const CHANGE_BODY_TIMEOUT: Duration = Duration::from_secs(10);

/// What the change socket serves with: the one account it admits, and the engine of `POST /act`. The engine exists
/// only where the change socket is configured.
pub struct ChangeSocket {
    /// The account admitted and the socket's group.
    pub access: ChangeAccess,
    /// The engine every act runs through.
    pub engine: Arc<Engine<person::System>>,
    /// What the unit acts and the undo need; without it `POST /unit` and `POST /undo` are not built.
    pub manage: Option<Manage>,
}

/// What the change socket's handler works on.
struct ChangeState {
    engine: Arc<Engine<person::System>>,
    manage: Option<Manage>,
    /// The change socket's one throttle, for dropped peers and malformed acts alike.
    throttle: Arc<Mutex<p_ermit::peer::Throttle>>,
}

/// Why a path other than `/act`, `/unit` and `/undo` on the change socket is refused.
const NOT_BUILT: &str = "only POST /act, /unit and /undo are built on the change socket";

/// The value of the one header `name`; `None` when it is absent, repeated or not text.
fn one_header<'a>(headers: &'a HeaderMap, name: &header::HeaderName) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

/// `Host` a loopback name, no `Origin`, the path `/act`, `/unit` or `/undo`, `POST`, `Content-Type: application/json` and one
/// `Content-Length` of at most [`MAX_BODY_BYTES`]; otherwise the status, the check and why. Nothing of the body is
/// read.
fn check_act_head(req: &Request) -> Result<(), (StatusCode, &'static str, &'static str)> {
    let headers = req.headers();
    check_host(headers).map_err(|why| (StatusCode::FORBIDDEN, "host", why))?;
    if headers.contains_key(header::ORIGIN) {
        return Err((StatusCode::FORBIDDEN, "origin", "a request with Origin is refused"));
    }
    if req.uri().path() != "/act" && !manage::PATHS.contains(&req.uri().path()) {
        return Err((StatusCode::NOT_FOUND, "not_built", NOT_BUILT));
    }
    if req.method() != Method::POST {
        return Err((StatusCode::METHOD_NOT_ALLOWED, "method", "only POST is built on the change socket"));
    }
    if one_header(headers, &header::CONTENT_TYPE) != Some("application/json") {
        return Err((StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "not application/json"));
    }
    let Some(length) = one_header(headers, &header::CONTENT_LENGTH).and_then(|v| v.parse::<usize>().ok()) else {
        return Err((StatusCode::LENGTH_REQUIRED, "length", "not exactly one Content-Length"));
    };
    if length > MAX_BODY_BYTES {
        return Err((StatusCode::PAYLOAD_TOO_LARGE, "too_large", "the body is over 4096 bytes"));
    }
    Ok(())
}

fn replied(reply: act::Reply) -> Response {
    json(reply.status, reply.body)
}

/// `POST /act`: the head checked, the body read and parsed, then the act on a blocking thread with the real knobs
/// under the engine's root, its journal line on stderr.
async fn change_dispatch(State(state): State<Arc<ChangeState>>, req: Request) -> Response {
    if let Err((status, check, why)) = check_act_head(&req) {
        return refusal(status, check, why);
    }
    let path = req.uri().path().to_owned();
    let malformed = |why: &str| {
        let line = format!("{CHANGE_LABEL}: a malformed act: {}", p_ermit::text::escape_clipped(why, 256).text);
        state.throttle.lock().unwrap_or_else(PoisonError::into_inner).report(&line, &mut |l| eprintln!("{l}"));
        replied(act::malformed())
    };
    let read = axum::body::to_bytes(req.into_body(), MAX_BODY_BYTES);
    let body = match tokio::time::timeout(CHANGE_BODY_TIMEOUT, read).await {
        Ok(Ok(body)) => body,
        Ok(Err(e)) => return malformed(&format!("the body was not read: {e}")),
        Err(_) => return malformed("the body did not arrive in time"),
    };
    let engine = Arc::clone(&state.engine);
    if manage::PATHS.contains(&path.as_str()) {
        let Some(manage) = &state.manage else { return refusal(StatusCode::NOT_FOUND, "not_built", NOT_BUILT) };
        return manage::serve(engine, manage, &path, &body).await;
    }
    let request = match act::parse(&body) {
        Ok(request) => request,
        Err(why) => return malformed(&why.0),
    };
    let call = p_ermit::text::escape_clipped(&request.call_id, 64).text;
    let acted = tokio::task::spawn_blocking(move || {
        let mut knobs = p_roc::sys::SystemKnobs { root: engine.root().clone() };
        engine.act(&request, &mut knobs, &mut |line| eprintln!("{line}"))
    });
    match acted.await {
        Ok(reply) => replied(reply),
        Err(_) => {
            eprintln!("player: act call={call} result=failed:worker_stopped");
            replied(act::failed())
        }
    }
}

/// Serves the change socket until `shutdown` turns true. Only a peer of user `uid` is served; any other is
/// dropped unanswered, with one throttled line on stderr.
pub async fn serve_change(
    listener: UnixListener,
    uid: u32,
    engine: Arc<Engine<person::System>>,
    shutdown: watch::Receiver<bool>,
) {
    serve_change_with(listener, uid, engine, None, shutdown).await;
}

/// [`serve_change`], with the unit acts and the undo served too where `manage` is given.
pub async fn serve_change_with(
    listener: UnixListener,
    uid: u32,
    engine: Arc<Engine<person::System>>,
    manage: Option<Manage>,
    mut shutdown: watch::Receiver<bool>,
) {
    use p_ermit::peer::{LOG_INTERVAL, Policy, Throttle};
    let throttle = Arc::new(Mutex::new(Throttle::new("player", LOG_INTERVAL)));
    let state = Arc::new(ChangeState { engine, manage, throttle: Arc::clone(&throttle) });
    let app = Router::new().fallback(change_dispatch).with_state(state);
    let slots = Arc::new(Semaphore::new(MAX_CHANGE_CONNECTIONS));
    let admitted = [uid];
    let policy = Policy::Uids(&admitted);
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let admitted = {
                    let mut log = |line: &str| eprintln!("{line}");
                    let mut throttle = throttle.lock().unwrap_or_else(PoisonError::into_inner);
                    p_ermit::peer::accept(&stream, &policy, CHANGE_LABEL, &mut throttle, &mut log).and_then(|peer| {
                        let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else {
                            let why = format!(
                                "{CHANGE_LABEL}: a connection over the cap of {MAX_CHANGE_CONNECTIONS} was dropped"
                            );
                            throttle.report(&why, &mut log);
                            return None;
                        };
                        Some((peer, permit))
                    })
                };
                let Some((peer, permit)) = admitted else { continue };
                let (app, caller) = (app.clone(), Caller::Local { uid: peer.uid(), gid: peer.gid() });
                let slot = Slot::new(permit, None);
                tokio::spawn(serve_connection(stream, app, caller, slot, Served::Change, Passed(false)));
            }
        }
    }
}

/// Serves the read-only TCP listener until `shutdown` turns true: at most [`MAX_CONNECTIONS`] connections. It has
/// no peer uid, so no cap per uid.
pub async fn serve_tcp(state: Arc<AppState>, listener: TcpListener, mut shutdown: watch::Receiver<bool>) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let slot = Slot::new(permit, None);
                tokio::spawn(serve_connection(stream, app.clone(), Caller::Tcp, slot, Served::Views, Passed(false)));
            }
        }
    }
}

/// Everything `player serve` runs, until `stop` completes: the Unix socket, the change socket if `change` is
/// given (at [`CHANGE_SOCKET_NAME`] beside `socket`), and the TCP listener if `tcp` is given. The socket files
/// are removed at the end.
///
/// # Errors
/// A listener that cannot be bound.
pub async fn run(
    state: Arc<AppState>,
    socket: &Path,
    change: Option<ChangeSocket>,
    tcp: Option<SocketAddr>,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    let (tx, rx) = watch::channel(false);
    let unix = bind_unix(socket).map_err(|e| format!("{}: cannot bind the socket: {e}", socket.display()))?;
    let mut files = vec![socket.to_path_buf()];
    let mut tasks = vec![tokio::spawn(serve_unix(Arc::clone(&state), unix, rx.clone()))];
    let mut result = Ok(());
    if let Some(ChangeSocket { access, engine, manage }) = change {
        let path = change_socket_path(socket);
        match bind_change(&path, access.gid) {
            Ok(listener) => {
                files.push(path);
                tasks.push(tokio::spawn(serve_change_with(listener, access.uid, engine, manage, rx.clone())));
            }
            Err(e) => result = Err(format!("{}: cannot bind the change socket: {e}", path.display())),
        }
    }
    if let (Ok(()), Some(addr)) = (&result, tcp) {
        match TcpListener::bind(addr).await {
            Ok(listener) => tasks.push(tokio::spawn(serve_tcp(Arc::clone(&state), listener, rx))),
            Err(e) => result = Err(format!("cannot listen on {addr}: {e}")),
        }
    }
    if result.is_ok() {
        stop.await;
    }
    let _ = tx.send(true);
    for t in tasks {
        let _ = t.await;
    }
    for file in files {
        let _ = std::fs::remove_file(file);
    }
    result
}
