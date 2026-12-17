//! `player web`: a browser session. The person opened it as they start an agent (`pledge agents start`, piped into
//! `ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:8080:<socket> host player web`); this process holds the delegated key in memory, serves the daemon's pages
//! on a socket of the person's own, and signs a call for each change a page asks for. What is the page's is the form
//! on each thread and its answer; what a call is, who approves it and what is done with it is the approval system's and
//! the service's (`crate::service`).
//!
//! Two doors only. A view (`GET` of a page or an asset) is the daemon's, read for the person like any local account may
//! read it, and signs nothing. A change (`POST /web/act`) signs only with the secret of this session in the header
//! `X-Player-Session`: the secret is in the fragment of the address `player web` prints, so a page that was not opened
//! with it, another account on the client machine, and a page of another site cannot make this process sign.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use askama::Template;
use axum::Router;
use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::Response;
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use p_act::pact::catalogue::Catalogue;
use p_act::pact::mcp::{Context, call_once};
use p_act::pact::rt::{Random, SystemClock, SystemRandomSource};
use p_act::pact::transport::Transport;
use p_act::pact::{Settings, bundle::Bundle, guard, http::HttpTransport};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::UnixListener;

use crate::server::{Caller, asset, check_request, for_browser, refusal};
use crate::service::{change, manage};
use crate::ui;

/// The header that carries the session's secret.
pub const SESSION_HEADER: &str = "x-player-session";

/// The port of the address `player web` prints, when none is given.
pub const DEFAULT_PORT: u16 = 8080;

/// The most bytes of a change's form.
const MAX_FORM_BYTES: usize = 4096;

/// How long the daemon is given to answer a page.
const DAEMON_TIMEOUT: Duration = Duration::from_secs(10);

/// The most connections served at once.
const MAX_CONNECTIONS: usize = 32;

/// The pages the daemon serves, which a session shows with the controls of [`ui::Part::Session`].
const PAGES: [&str; 6] = ["/", "/units", "/threads", "/irqs", "/kernel", "/changes"];

/// What one session is made of.
pub struct Session {
    ctx: Arc<Context>,
    daemon: PathBuf,
    /// The `host` of the service `player` in the bundle: the one the calls go to.
    host: String,
    secret: String,
}

impl Session {
    /// A session whose calls go to the service `player` of `host` with `ctx`, and whose pages come from the daemon's
    /// socket. The secret is made here, from the system's random source.
    #[must_use]
    pub fn new(ctx: Arc<Context>, daemon: PathBuf, host: String) -> Self {
        let mut bytes = [0u8; 32];
        SystemRandomSource::default().fill(&mut bytes);
        let secret = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Self { ctx, daemon, host, secret }
    }

    /// The address to open: this session's secret is in its fragment, and the page keeps it from there. It names
    /// `127.0.0.1`, the one address the documented forward binds, not `localhost`, which a browser may resolve to
    /// `::1` or to either.
    #[must_use]
    pub fn address(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}/#{}", self.secret)
    }

    /// Whether `given` is this session's secret. The time it takes does not depend on how much of it is right.
    fn holds(&self, given: &str) -> bool {
        let (a, b) = (self.secret.as_bytes(), given.as_bytes());
        a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
    }
}

/// What a form of one thread needs: the thread, and its live values as the view shows them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TuneQuery {
    pid: String,
    tid: String,
    start: String,
    comm: String,
    aff: String,
    nice: String,
    policy: String,
    prio: String,
}

#[derive(Template)]
#[template(path = "tune.html")]
struct Tune<'a> {
    q: &'a TuneQuery,
    /// The policy as the tool takes it (`other 0`, `fifo 10`); `None` for a policy the tools do not set.
    policy_from: Option<String>,
}

#[derive(Template)]
#[template(path = "act_result.html")]
struct ActResult<'a> {
    /// `done` or `no`: the class the page colours it by.
    class: &'static str,
    said: &'a str,
    /// What the service answered, for a done outcome: text, already escaped by the approval system's rules.
    records: &'a [String],
}

/// What a unit's tuning form needs: the unit, and the keys its file sets as the page shows them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct UnitTuneQuery {
    ws: String,
    unit: String,
    tuning: String,
}

#[derive(Template)]
#[template(path = "unit_tune.html")]
struct UnitTune<'a> {
    q: &'a UnitTuneQuery,
}

/// The fields of a change's form: which act, what it is made on, and the values. A thread's act names the thread, the
/// value it had (`from`) and the one it should have; a unit's names the workspace and the unit.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ActForm {
    tool: String,
    // A thread's act.
    pid: Option<String>,
    tid: Option<String>,
    start: Option<String>,
    comm: Option<String>,
    from: Option<String>,
    /// Affinity and nice of a thread.
    to: Option<String>,
    // A unit's act.
    ws: Option<String>,
    unit: Option<String>,
    /// A debug wrapper.
    preset: Option<String>,
    /// The call of the change to undo.
    id: Option<String>,
    // A thread's policy, and a unit's tuning (the keys it shares with the thread's policy form are the same words).
    policy: Option<String>,
    priority: Option<String>,
    affinity: Option<String>,
    nice: Option<String>,
}

fn fragment(status: StatusCode, body: Result<String, askama::Error>) -> Response {
    let body = body.unwrap_or_else(|_| "<p class=\"result no\">the page could not be written</p>".to_owned());
    let mut r = for_browser("text/html; charset=utf-8", "no-store", body.into());
    *r.status_mut() = status;
    r
}

fn said(class: &'static str, text: &str) -> Response {
    fragment(StatusCode::OK, ActResult { class, said: text, records: &[] }.render())
}

/// The action of the tool a form names.
fn action(tool: &str) -> Option<&'static str> {
    match tool {
        "affinity" => Some("player set affinity"),
        "nice" => Some("player set nice"),
        "policy" => Some("player set policy"),
        "start" => Some("player start"),
        "stop" => Some("player stop"),
        "restart" => Some("player restart"),
        "enable" => Some("player enable"),
        "enable_replace" => Some("player enable replace"),
        "disable" => Some("player disable"),
        "unit_tune" => Some("player tune unit"),
        "debug" => Some("player debug"),
        "debug_clear" => Some("player debug clear"),
        "undo" => Some("player undo"),
        _ => None,
    }
}

fn form_of<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    serde_urlencoded::from_bytes(bytes).ok()
}

impl Session {
    /// The tool of the catalogue for `action` that offers this session's host; the catalogue is asked for again once if
    /// it does not hold it yet.
    fn tool_name(&self, action: &str) -> Option<String> {
        let find = |ctx: &Context| {
            let catalogue = ctx.catalogue.read().ok()?;
            let tool = catalogue.tools.iter().find(|t| t.action == action)?;
            tool.entry(&ctx.services, &self.host).map(|_| tool.name.clone())
        };
        find(&self.ctx).or_else(|| {
            self.ctx.refresh();
            find(&self.ctx)
        })
    }

    /// The parameters of the call a form asks for, by position, or why the form is not one the service takes.
    fn params_of(form: &ActForm) -> Result<Vec<String>, &'static str> {
        let mine = |v: &Option<String>| v.clone().ok_or("the form lacks a value this change needs");
        let empty = |v: &Option<String>| v.clone().unwrap_or_default();
        match form.tool.as_str() {
            "affinity" | "nice" | "policy" => {
                let to = if form.tool == "policy" {
                    match (&form.policy, &form.priority) {
                        // `other` has no priority and the service takes it only as `other 0`; the form prefills the
                        // priority the thread has now, which is what a thread leaving realtime still shows.
                        (Some(policy), _) if policy == "other" => "other 0".to_owned(),
                        (Some(policy), Some(priority)) => format!("{policy} {priority}"),
                        _ => return Err("the policy and its priority are both needed"),
                    }
                } else {
                    mine(&form.to)?
                };
                Ok(vec![
                    mine(&form.pid)?,
                    mine(&form.tid)?,
                    mine(&form.start)?,
                    mine(&form.comm)?,
                    mine(&form.from)?,
                    to,
                ])
            }
            "start" | "stop" | "restart" | "enable" | "enable_replace" | "disable" | "debug_clear" => {
                Ok(vec![mine(&form.ws)?, mine(&form.unit)?])
            }
            "debug" => Ok(vec![mine(&form.ws)?, mine(&form.unit)?, mine(&form.preset)?]),
            "unit_tune" => Ok(vec![
                mine(&form.ws)?,
                mine(&form.unit)?,
                empty(&form.affinity),
                empty(&form.policy),
                empty(&form.priority),
                empty(&form.nice),
            ]),
            "undo" => Ok(form.id.iter().filter(|id| !id.is_empty()).cloned().collect()),
            _ => Err("this change is not one the page makes"),
        }
    }

    /// The call for a change, signed and sent, and how it ended. Blocks until the call is answered or its deadline is
    /// past: the person may be asked.
    fn change(&self, form: &ActForm) -> Response {
        let Some(action) = action(&form.tool) else { return said("no", "this change is not one the page makes") };
        let params = match Self::params_of(form) {
            Ok(params) => params,
            Err(why) => return said("no", why),
        };
        // The same rule the service applies to each position: what does not fit is not signed.
        if change::parse(action, &params).is_none() && manage::parse(action, &params).is_none() {
            return said("no", "a value is not one the change takes");
        }
        let Some(name) = self.tool_name(action) else {
            return said("no", "the service of this host does not offer this change");
        };
        let result = call_once(&self.ctx, &name, &json!({ "host": self.host, "params": params }));
        outcome(&result)
    }
}

/// What a tool result says, as a fragment for the page: the outcome and, for a done one, the answer.
fn outcome(result: &Value) -> Response {
    let texts: Vec<String> = result["content"]
        .as_array()
        .map(|items| items.iter().filter_map(|c| c["text"].as_str().map(str::to_owned)).collect())
        .unwrap_or_default();
    let Some(first) = texts.first() else { return said("no", "no answer") };
    let Ok(line) = serde_json::from_str::<Value>(first) else { return said("no", first) };
    let word = line["outcome"].as_str().unwrap_or("unknown");
    let reason = line["reason"].as_str().map(|r| format!(" ({r})")).unwrap_or_default();
    let class = if word == "done" && line["rc"].as_i64().unwrap_or(1) == 0 { "done" } else { "no" };
    let said = format!("{word}{reason}");
    let records = if class == "done" { &texts[1..] } else { &[][..] };
    fragment(StatusCode::OK, ActResult { class, said: &said, records }.render())
}

fn tune_form(query: &str) -> Response {
    let Some(q) = form_of::<TuneQuery>(query.as_bytes()) else {
        return said("no", "the thread to change is not named");
    };
    let policy_from = matches!(q.policy.as_str(), "other" | "fifo" | "rr").then(|| format!("{} {}", q.policy, q.prio));
    fragment(StatusCode::OK, Tune { q: &q, policy_from }.render())
}

fn unit_tune_form(query: &str) -> Response {
    let Some(q) = form_of::<UnitTuneQuery>(query.as_bytes()) else {
        return said("no", "the unit to tune is not named");
    };
    fragment(StatusCode::OK, UnitTune { q: &q }.render())
}

/// A page of the daemon, as the person sees it through this session.
async fn page(session: Arc<Session>, path_and_query: String) -> Response {
    let reply = tokio::task::spawn_blocking(move || {
        crate::client::get_session_page(&session.daemon, &path_and_query, DAEMON_TIMEOUT)
    })
    .await;
    match reply {
        Ok(Ok(reply)) if reply.status == 200 => for_browser("text/html; charset=utf-8", "no-store", reply.body.into()),
        Ok(Ok(reply)) => {
            let status = StatusCode::from_u16(reply.status).ok().filter(|s| s.is_client_error() || s.is_server_error());
            refusal(status.unwrap_or(StatusCode::BAD_GATEWAY), &reply.check(), &reply.message())
        }
        Ok(Err(why)) => refusal(StatusCode::BAD_GATEWAY, "daemon", &format!("the daemon gave no answer ({why})")),
        Err(_) => refusal(StatusCode::INTERNAL_SERVER_ERROR, "daemon", "the reader stopped"),
    }
}

/// The one header `name`, if it is there once and is text.
fn header_text<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    let mut values = headers.get_all(name).iter();
    match (values.next(), values.next()) {
        (Some(value), None) => value.to_str().ok(),
        _ => None,
    }
}

async fn act(session: Arc<Session>, req: Request) -> Response {
    // The secret first: nothing of the body is read, and nothing is signed, for a request that does not hold it.
    if !header_text(req.headers(), SESSION_HEADER).is_some_and(|given| session.holds(given)) {
        return fragment(
            StatusCode::FORBIDDEN,
            ActResult {
                class: "no",
                said: "this page has no session: open the address that `player web` printed",
                records: &[],
            }
            .render(),
        );
    }
    if header_text(req.headers(), "content-type") != Some("application/x-www-form-urlencoded") {
        return refusal(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "a form is expected");
    }
    let Ok(body) = axum::body::to_bytes(req.into_body(), MAX_FORM_BYTES).await else {
        return refusal(StatusCode::PAYLOAD_TOO_LARGE, "body", "the form is too large");
    };
    let Some(form) = form_of::<ActForm>(&body) else {
        return said("no", "the form is not one this page makes");
    };
    match tokio::task::spawn_blocking(move || session.change(&form)).await {
        Ok(response) => response,
        Err(_) => said("no", "the call stopped"),
    }
}

async fn dispatch(State(session): State<Arc<Session>>, req: Request) -> Response {
    if let Some(refused) = check_request(req.headers()) {
        return refused;
    }
    let path = req.uri().path().to_owned();
    let query = req.uri().query().unwrap_or_default().to_owned();
    match (req.method(), path.as_str()) {
        (&Method::POST, "/web/act") => act(session, req).await,
        (&Method::GET, "/web/tune") => tune_form(&query),
        (&Method::GET, "/web/unit-tune") => unit_tune_form(&query),
        (&Method::GET, p) if PAGES.contains(&p) => {
            page(session, if query.is_empty() { path } else { format!("{path}?{query}") }).await
        }
        (&Method::GET, p) => match p.strip_prefix("/assets/").and_then(ui::asset) {
            Some(file) => asset(file, query.split('&').any(|field| field.starts_with("v="))),
            None => refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built"),
        },
        _ => refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "no such route for this method"),
    }
}

/// The router of a session.
pub fn router(session: Arc<Session>) -> Router {
    Router::new().fallback(dispatch).with_state(session)
}

/// Serves `listener` until `shutdown` completes: only the account that runs this process may connect.
pub async fn serve(listener: UnixListener, session: Arc<Session>, shutdown: impl Future<Output = ()>) {
    let own = p_ermit::peer::own_uid();
    let app = router(session);
    let slots = Arc::new(tokio::sync::Semaphore::new(MAX_CONNECTIONS));
    tokio::pin!(shutdown);
    loop {
        tokio::select! {
            () = &mut shutdown => return,
            accepted = crate::server::accept_local(&listener) => {
                let Ok(Some((stream, Caller::Local { uid, .. }))) = accepted else { continue };
                if uid != own {
                    continue;
                }
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let service = TowerToHyperService::new(app.clone());
                tokio::spawn(async move {
                    let mut http = hyper::server::conn::http1::Builder::new();
                    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
                    let _ = http.serve_connection(TokioIo::new(stream), service).await;
                    drop(permit);
                });
            }
        }
    }
}

/// The socket of a session when none is given: in the person's runtime directory, where only they can make a file.
///
/// # Errors
/// There is no such directory.
pub fn default_socket(uid: u32) -> Result<PathBuf, String> {
    let dir =
        std::env::var_os("XDG_RUNTIME_DIR").map_or_else(|| PathBuf::from(format!("/run/user/{uid}")), PathBuf::from);
    if !dir.is_dir() {
        return Err(format!("{}: no runtime directory; name a socket with --socket", dir.display()));
    }
    Ok(dir.join("player-web.sock"))
}

/// Binds the session's socket at `path`: mode 0600, never a socket another `player web` still serves, a stale file
/// removed, anything else there refused.
///
/// # Errors
/// I/O, or what stands at `path`.
pub fn bind(path: &Path) -> std::io::Result<UnixListener> {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => {
            if std::os::unix::net::UnixStream::connect(path).is_ok() {
                return Err(std::io::Error::other(format!("{}: another `player web` serves it", path.display())));
            }
            std::fs::remove_file(path)?;
        }
        Ok(_) => return Err(std::io::Error::other(format!("{}: exists and is not a socket", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    // SAFETY: umask has no preconditions; the old mask is put back below.
    let old = unsafe { libc::umask(0o077) };
    let bound = std::os::unix::net::UnixListener::bind(path);
    // SAFETY: as above.
    unsafe { libc::umask(old) };
    let listener = bound?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    UnixListener::from_std(listener)
}

/// What `player web` is given.
pub struct Options {
    /// The daemon's socket.
    pub daemon: PathBuf,
    /// The session's own socket; `None` for [`default_socket`].
    pub socket: Option<PathBuf>,
    /// The port of the address that is printed: the one the person forwards.
    pub port: u16,
    /// The `host` of the bundle's service `player`; needed where the bundle names more than one.
    pub host: Option<String>,
}

fn log(line: &str) {
    eprintln!("player web: {}", p_ermit::text::escape_clipped(line, 1000).text);
}

/// The service `player` the session calls: the bundle's only one, or the one named.
fn chosen(services: &[p_act::pact::Service], host: Option<&str>) -> Result<String, String> {
    let mut players = services.iter().filter(|s| s.name == crate::service::SERVICE_NAME);
    match (host, players.next(), players.next()) {
        (Some(host), _, _) => services
            .iter()
            .any(|s| s.name == crate::service::SERVICE_NAME && s.host == host)
            .then(|| host.to_owned())
            .ok_or_else(|| "the bundle has no service `player` on that host".to_owned()),
        (None, Some(only), None) => Ok(only.host.clone()),
        (None, None, _) => Err("the bundle has no service `player`".to_owned()),
        (None, Some(_), Some(_)) => {
            Err("the bundle names more than one service `player`: say which with --host".to_owned())
        }
    }
}

/// Whether the other end of standard output has gone: the `ssh` that ran this command has ended, and the session with it.
fn stdout_gone() -> bool {
    let mut fd = libc::pollfd { fd: 1, events: libc::POLLOUT, revents: 0 };
    // SAFETY: one valid pollfd, and a zero timeout.
    let n = unsafe { libc::poll(&raw mut fd, 1, 0) };
    n > 0 && fd.revents & (libc::POLLERR | libc::POLLHUP | libc::POLLNVAL) != 0
}

/// `player web`: reads the bundle from standard input, prints the address, and serves until the session ends: the
/// delegation's certificate runs out, the connection that carried the command ends, or the process is stopped.
///
/// # Errors
/// What cannot be done, in words.
pub fn run(options: &Options) -> Result<(), String> {
    use p_act::pact::rt::Clock as _;
    // Before the bundle is read, as `pact` does: the delegated key and the session's secret are in this process's
    // memory from here on, and a process of the same uid must not read them from `/proc/PID/mem` or a core file.
    p_act::pact::rt::harden().iter().for_each(|w| log(w));
    let now = SystemClock.now();
    let bundle = Bundle::read(guard::bundle_input()?, now).map_err(|e| e.to_string())?;
    let host = chosen(&bundle.config.services, options.host.as_deref())?;
    let settings = Settings::new(bundle.config.deadline_seconds, None);
    let transport: Box<dyn Transport> =
        Box::new(HttpTransport::new(bundle.config.tls_root.clone()).with_tls_crl(bundle.config.tls_crl.clone()));
    let (catalogue, dropped) = Catalogue::build(&bundle.config.services, &settings, &*transport);
    dropped.iter().for_each(|d| log(d));
    let valid_before = bundle.key.valid_before();
    let person = bundle.key.agent().person.clone();
    let ctx = Arc::new(Context::new(
        bundle.config.services,
        catalogue,
        bundle.key,
        settings,
        transport,
        Box::new(SystemClock),
        Box::new(SystemRandomSource::default()),
        Box::new(log),
    ));
    let session = Arc::new(Session::new(ctx, options.daemon.clone(), host));
    let socket = match &options.socket {
        Some(path) => path.clone(),
        None => default_socket(p_ermit::peer::own_uid())?,
    };
    let runtime =
        tokio::runtime::Builder::new_multi_thread().enable_all().build().map_err(|e| format!("cannot start: {e}"))?;
    runtime.block_on(async {
        let listener = bind(&socket).map_err(|e| format!("{}: cannot bind: {e}", socket.display()))?;
        println!("{}", session.address(options.port));
        log(&format!("session of {person} on {}; the address above holds its secret", socket.display()));
        let ended = serve(listener, Arc::clone(&session), ending(valid_before));
        ended.await;
        let _ = std::fs::remove_file(&socket);
        Ok(())
    })
}

/// Completes when the session is over: the certificate ends, the connection that carried the command is gone, or the
/// process is told to stop.
async fn ending(valid_before: u64) {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut term), Ok(mut hup)) = (signal(SignalKind::terminate()), signal(SignalKind::hangup())) else { return };
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _ = term.recv() => return,
            _ = hup.recv() => return,
            _ = tokio::signal::ctrl_c() => return,
            _ = tick.tick() => {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                if now >= valid_before {
                    log("the delegation's certificate has ended");
                    return;
                }
                if stdout_gone() {
                    log("the connection that carried this command has ended");
                    return;
                }
            }
        }
    }
}
