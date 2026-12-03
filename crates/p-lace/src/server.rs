//! The HTTP API (SPEC 11.1) and the entrances to it (SPEC 5): one router that parses a request into an
//! [`crate::api::Request`], learns who is calling in the one way its entrance allows, checks what the credential may
//! do, and runs [`crate::api::execute`]. Nothing here decides anything about reservations.
//!
//! **Entrances.** A request arrives with an [`Entrance`] that the accept loop attached (never the request itself):
//! - `Tcp(peer)`: the web UI and the API. Identity headers count only from a trusted proxy (the TCP peer decides);
//!   `Authorization: Bearer place_...` is a token. Identity headers together with a bearer token are refused.
//! - `Unix{uid, gid}`: the local socket. The kernel's credentials are the identity; identity headers and bearer tokens
//!   are refused here, so one entrance's credentials cannot be presented at another.
//!
//! **Cross-site requests.** Every request that is not a `GET` must carry `Content-Type: application/json` (a body of `{}`
//! will do): a browser cannot send that cross-site without a preflight, which this server never answers. Without this a
//! page on another site could make a proxied browser reserve, release or administer.
//!
//! **Blocking.** The core is synchronous (one SQLite connection behind a lock); every request does its work on a
//! blocking thread.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, PermissionsExt};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Extension, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::{TokioIo, TokioTimer};
use hyper_util::service::TowerToHyperService;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::{TcpListener, UnixListener};
use tokio::sync::{Semaphore, broadcast, watch};

use crate::acts::Delivered;
use crate::api::{
    ApiError, ListFilter, Request, ResourcePatch, SCHEMA_VERSION, StateFilter, Which, event_record, execute,
};
use crate::error::Refusal;
use crate::identity::{LocalAccounts, ProxyError, ProxyTrust, SocketError, socket_actor};
use crate::import::{MAX_IMPORT_BYTES, parse as parse_import};
use crate::model::{Actor, Credential, ResourceDef, Surface};
use crate::ops::Core;
use crate::store::Store;
use crate::token::{Need, Scope, host_actor};

/// Largest body of any request but an import, in bytes.
pub const MAX_BODY_BYTES: usize = 64 * 1024;
/// Most connections served at once on one listener.
pub const MAX_CONNECTIONS: usize = 256;
/// How long the server waits for the adapters' `describe` before it listens.
// ASSUMED (SPEC 7.2: read at start).
const DESCRIBE_WAIT: Duration = Duration::from_secs(5);

/// How a connection reached the server: set by the accept loop, never by the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Entrance {
    /// The TCP listener, with the peer's address.
    Tcp(IpAddr),
    /// The local socket, with the peer's kernel credentials.
    Unix {
        /// The peer's uid.
        uid: u32,
        /// The peer's primary gid.
        gid: u32,
    },
}

/// What the server shares between requests.
pub struct AppState<S: Store> {
    /// The register.
    pub core: Core<S>,
    /// Who may assert identity headers, and under which names.
    pub proxy: ProxyTrust,
    /// The local account database (the socket entrance).
    pub accounts: Box<dyn LocalAccounts + Send + Sync>,
    /// The clock.
    pub clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    /// Told after every change, for the event stream.
    pub changes: broadcast::Sender<()>,
    /// The Prometheus that [`status_refresh`] asks; `None`: nothing asks.
    pub prometheus: Option<Arc<crate::status::Prometheus>>,
}

impl<S: Store> AppState<S> {
    /// A state over `core`.
    pub fn new(
        core: Core<S>,
        proxy: ProxyTrust,
        accounts: Box<dyn LocalAccounts + Send + Sync>,
        clock: Box<dyn Fn() -> Timestamp + Send + Sync>,
    ) -> Self {
        Self { core, proxy, accounts, clock, changes: broadcast::channel(64).0, prometheus: None }
    }

    /// This state, with `prometheus` asked for the status sources (the core's board must be on).
    #[must_use]
    pub fn with_prometheus(mut self, prometheus: Arc<crate::status::Prometheus>) -> Self {
        self.prometheus = Some(prometheus);
        self
    }

    fn now(&self) -> Timestamp {
        (self.clock)()
    }
}

// --- failures and answers -----------------------------------------------------------------------------------------

/// Why a request got no answer of its own: a status, the closed code, words.
#[derive(Debug)]
pub(crate) struct Failure {
    pub(crate) status: StatusCode,
    code: &'static str,
    pub(crate) message: String,
}

fn fail(status: StatusCode, code: &'static str, message: &str) -> Failure {
    Failure { status, code, message: message.to_owned() }
}

fn invalid(message: &str) -> Failure {
    fail(StatusCode::BAD_REQUEST, "invalid", message)
}

impl From<ApiError> for Failure {
    fn from(e: ApiError) -> Self {
        let status = match e.code {
            "invalid" => StatusCode::BAD_REQUEST,
            "not-allowed" => StatusCode::FORBIDDEN,
            "unknown-resource" | "unknown-reservation" | "unknown-person" => StatusCode::NOT_FOUND,
            "held" | "full" | "retired" => StatusCode::CONFLICT,
            "adapter-refused" => StatusCode::UNPROCESSABLE_ENTITY,
            "adapter-failed" => StatusCode::BAD_GATEWAY,
            _ => StatusCode::SERVICE_UNAVAILABLE,
        };
        Failure { status, code: e.code, message: e.message }
    }
}

impl IntoResponse for Failure {
    fn into_response(self) -> Response {
        let body = ApiError { code: self.code, message: self.message }.to_json();
        let mut r = (self.status, body.to_string()).into_response();
        base_headers(r.headers_mut());
        if self.status == StatusCode::UNAUTHORIZED {
            r.headers_mut().insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        r
    }
}

struct Answer {
    status: StatusCode,
    body: Value,
    etag: Option<String>,
}

enum Done {
    Answer(Answer),
    Events { since: Option<u64> },
}

fn base_headers(h: &mut HeaderMap) {
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static("default-src 'none'; frame-ancestors 'none'"));
}

// --- parsing a request ----------------------------------------------------------------------------------------------

/// The login and groups a host token names for the reservation it makes or releases.
struct HostAs {
    login: String,
    groups: Vec<String>,
}

/// What a request means, before anybody is asked who is calling.
enum Op {
    Req { request: Box<Request>, need: Option<Need>, host_as: Option<HostAs> },
    Notice(String),
    Version,
    Events { since: Option<u64> },
}

fn req(request: Request) -> Result<Op, Failure> {
    Ok(Op::Req { request: Box::new(request), need: None, host_as: None })
}

fn json_body(body: &[u8]) -> Result<Value, Failure> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(json!({}));
    }
    p_ermit::json::parse_slice(body).map_err(|e| Failure {
        status: StatusCode::BAD_REQUEST,
        code: "invalid",
        message: e.to_string(),
    })
}

fn typed<T: for<'de> Deserialize<'de>>(v: Value) -> Result<T, Failure> {
    serde_json::from_value(v).map_err(|_| invalid("the body has a member that is wrong, unknown or missing"))
}

fn query(q: Option<&str>, allowed: &[&str]) -> Result<Vec<(String, String)>, Failure> {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(q.unwrap_or("")).map_err(|_| invalid("the query string is not valid"))?;
    if pairs.iter().any(|(k, _)| !allowed.contains(&k.as_str())) {
        return Err(invalid("the query string has a parameter that is not known here"));
    }
    Ok(pairs)
}

fn one<'a>(pairs: &'a [(String, String)], key: &str) -> Result<Option<&'a str>, Failure> {
    let mut it = pairs.iter().filter(|(k, _)| k == key);
    let first = it.next().map(|(_, v)| v.as_str());
    if it.next().is_some() {
        return Err(invalid("a query parameter is given twice"));
    }
    Ok(first)
}

fn kv(s: &str) -> Result<(String, String), Failure> {
    s.split_once('=')
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| invalid("a label filter is KEY=VALUE"))
}

/// A path segment, percent-decoded (an action's name has spaces).
fn decoded(segment: &str) -> Result<String, Failure> {
    let mut out = Vec::new();
    let mut bytes = segment.bytes();
    while let Some(b) = bytes.next() {
        if b != b'%' {
            out.push(b);
            continue;
        }
        let hex = [bytes.next(), bytes.next()];
        let value = match hex {
            [Some(h), Some(l)] if h.is_ascii_hexdigit() && l.is_ascii_hexdigit() => {
                std::str::from_utf8(&[h, l]).ok().and_then(|s| u8::from_str_radix(s, 16).ok())
            }
            _ => None,
        };
        out.push(value.ok_or_else(|| invalid("the path is not valid"))?);
    }
    String::from_utf8(out).map_err(|_| invalid("the path is not valid"))
}

fn state_filter(s: &str) -> Result<StateFilter, Failure> {
    match s {
        "free" => Ok(StateFilter::Free),
        "held" => Ok(StateFilter::Held),
        "mine" => Ok(StateFilter::Mine),
        "retired" => Ok(StateFilter::Retired),
        "drift" => Ok(StateFilter::Drift),
        _ => Err(invalid("state is free, held, mine, retired or drift")),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReserveBody {
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    until: Option<Timestamp>,
    #[serde(default)]
    login: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReleaseBody {
    #[serde(default)]
    login: Option<String>,
    #[serde(default)]
    groups: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AdoptBody {
    login: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    until: Option<Timestamp>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoteBody {
    note: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NoBody {}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TokenBody {
    scope: String,
    #[serde(default)]
    expires: Option<Timestamp>,
}

fn host_as(login: Option<String>, groups: Option<Vec<String>>) -> Result<Option<HostAs>, Failure> {
    match (login, groups) {
        (Some(login), groups) => Ok(Some(HostAs { login, groups: groups.unwrap_or_default() })),
        (None, None) => Ok(None),
        (None, Some(_)) => Err(invalid("groups without a login")),
    }
}

fn uuid(s: &str) -> Result<uuid::Uuid, Failure> {
    uuid::Uuid::parse_str(s)
        .map_err(|_| fail(StatusCode::NOT_FOUND, "unknown-reservation", "reservation: does not exist"))
}

/// `PATCH reservations/<rid>`: exactly one of `until`, `share`, `unshare`, `hand_over`.
fn patch_reservation(rid: uuid::Uuid, body: Value) -> Result<Request, Failure> {
    let Value::Object(o) = body else { return Err(invalid("the body is not an object")) };
    if o.len() != 1 {
        return Err(invalid("give exactly one of until, share, unshare, hand_over"));
    }
    let which = Which::Id(rid);
    let (key, value) = o.into_iter().next().ok_or_else(|| invalid("empty"))?;
    let logins = |v: Value| -> Result<Vec<String>, Failure> {
        serde_json::from_value(v).map_err(|_| invalid("a list of logins is expected"))
    };
    Ok(match key.as_str() {
        "until" => Request::Extend {
            which,
            until: match value {
                Value::Null => None,
                v => Some(serde_json::from_value::<Timestamp>(v).map_err(|_| invalid("until is a time or null"))?),
            },
        },
        "share" => Request::Share { which, logins: logins(value)? },
        "unshare" => Request::Unshare { which, logins: logins(value)? },
        "hand_over" => {
            Request::HandOver { which, to: serde_json::from_value(value).map_err(|_| invalid("hand_over is a login"))? }
        }
        _ => return Err(invalid("give exactly one of until, share, unshare, hand_over")),
    })
}

/// `PATCH resources/<id>`: members to change, or `{"retired": false}` alone to bring it back.
fn patch_resource(id: String, body: Value) -> Result<Request, Failure> {
    if let Some(r) = body.get("retired") {
        if body.as_object().is_some_and(|o| o.len() == 1) && r == &Value::Bool(false) {
            return Ok(Request::ResourceRetire { id, retire: false });
        }
        return Err(invalid("`retired` is accepted only as {\"retired\": false}, alone"));
    }
    Ok(Request::ResourcePatch { id, patch: typed::<ResourcePatch>(body)? })
}

fn parse_route(method: &Method, uri: &Uri, body: &[u8]) -> Result<Op, Failure> {
    let path = uri.path();
    let Some(rest) = path.strip_prefix("/api/v1/") else {
        return Err(fail(StatusCode::NOT_FOUND, "not-found", "no such route"));
    };
    let segs: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
    let q = uri.query();
    let limit_ok = body.len() <= MAX_BODY_BYTES
        || (method == Method::PUT && segs.first() == Some(&"import") && body.len() <= MAX_IMPORT_BYTES);
    if !limit_ok {
        return Err(fail(StatusCode::PAYLOAD_TOO_LARGE, "invalid", "the body is too large"));
    }
    let id = |s: &&str| (*s).to_owned();
    match (method.clone(), segs.as_slice()) {
        (Method::GET, ["version"]) => Ok(Op::Version),
        (Method::GET, ["adapters"]) => req(Request::Adapters),
        (Method::GET, ["me"]) => req(Request::Me),
        (Method::GET, ["events"]) => {
            let p = query(q, &["since"])?;
            let since = one(&p, "since")?
                .map(str::parse::<u64>)
                .transpose()
                .map_err(|_| invalid("since is a sequence number"))?;
            Ok(Op::Events { since })
        }
        (Method::GET, ["resources"]) => {
            let p = query(q, &["kind", "label", "state"])?;
            let labels = p.iter().filter(|(k, _)| k == "label").map(|(_, v)| kv(v)).collect::<Result<Vec<_>, _>>()?;
            req(Request::List(ListFilter {
                kind: one(&p, "kind")?.map(str::to_owned),
                labels,
                state: one(&p, "state")?.map(state_filter).transpose()?,
            }))
        }
        (Method::POST, ["resources"]) => req(Request::ResourceCreate(typed::<ResourceDef>(json_body(body)?)?)),
        (Method::GET, ["resources", r]) => {
            query(q, &[])?;
            req(Request::Get { resource: id(r) })
        }
        (Method::PUT, ["resources", r]) => {
            let def: ResourceDef = typed(json_body(body)?)?;
            if def.id != *r {
                return Err(invalid("the id in the body is not the id in the path"));
            }
            req(Request::ResourceReplace(def))
        }
        (Method::PATCH, ["resources", r]) => req(patch_resource(id(r), json_body(body)?)?),
        (Method::DELETE, ["resources", r]) => req(Request::ResourceRetire { id: id(r), retire: true }),
        (Method::GET, ["resources", r, "history"]) => {
            let p = query(q, &["limit", "before"])?;
            let limit = one(&p, "limit")?
                .map(str::parse::<usize>)
                .transpose()
                .map_err(|_| invalid("limit is a number"))?
                .unwrap_or(50);
            let before = one(&p, "before")?
                .map(str::parse::<u64>)
                .transpose()
                .map_err(|_| invalid("before is a sequence number"))?;
            req(Request::History { resource: id(r), limit, before })
        }
        (Method::GET, ["resources", r, "notice"]) => {
            query(q, &[])?;
            Ok(Op::Notice(id(r)))
        }
        (Method::GET, ["resources", r, "busy"]) => {
            query(q, &[])?;
            Ok(Op::Req {
                request: Box::new(Request::Busy { resources: vec![id(r)], labels: vec![] }),
                need: Some(Need::Busy(id(r))),
                host_as: None,
            })
        }
        (Method::GET, ["busy"]) => {
            let p = query(q, &["resource", "label"])?;
            let resources = p.iter().filter(|(k, _)| k == "resource").map(|(_, v)| v.clone()).collect();
            let labels = p.iter().filter(|(k, _)| k == "label").map(|(_, v)| kv(v)).collect::<Result<Vec<_>, _>>()?;
            req(Request::Busy { resources, labels })
        }
        (Method::POST, ["resources", r, "reservations"]) => {
            let b: ReserveBody = typed(json_body(body)?)?;
            Ok(Op::Req {
                request: Box::new(Request::Reserve { resource: id(r), purpose: b.purpose, until: b.until }),
                need: None,
                host_as: host_as(b.login, b.groups)?,
            })
        }
        (Method::DELETE, ["resources", r, "reservations"]) => {
            // release the caller's own place of this resource (a host has no reservation id to name)
            let b: ReleaseBody = typed(json_body(body)?)?;
            Ok(Op::Req {
                request: Box::new(Request::Release { which: Which::Held { resource: id(r), holder: None } }),
                need: None,
                host_as: host_as(b.login, b.groups)?,
            })
        }
        (Method::POST, ["resources", r, "adopt"]) => {
            let b: AdoptBody = typed(json_body(body)?)?;
            req(Request::Adopt { resource: id(r), login: b.login, purpose: b.purpose, until: b.until })
        }
        (Method::PUT, ["resources", r, "note"]) => {
            req(Request::EditNote { resource: id(r), note: typed::<NoteBody>(json_body(body)?)?.note })
        }
        (Method::POST, ["resources", r, "actions", capability, action]) => req(Request::Act {
            resource: id(r),
            capability: decoded(capability)?,
            action: decoded(action)?,
            params: json_body(body)?,
        }),
        (Method::POST, ["resources", r, "outbox", seq, "retry"]) => {
            let NoBody {} = typed(json_body(body)?)?;
            let seq = seq.parse::<u64>().map_err(|_| invalid("seq is a number"))?;
            req(Request::Retry { resource: id(r), seq })
        }
        (Method::PATCH, ["reservations", rid]) => req(patch_reservation(uuid(rid)?, json_body(body)?)?),
        (Method::DELETE, ["reservations", rid]) => {
            let b: ReleaseBody = typed(json_body(body)?)?;
            Ok(Op::Req {
                request: Box::new(Request::Release { which: Which::Id(uuid(rid)?) }),
                need: None,
                host_as: host_as(b.login, b.groups)?,
            })
        }
        (Method::PUT, ["import", source]) => {
            let p = query(q, &["check"])?;
            let check = match one(&p, "check")? {
                None | Some("false") => false,
                Some("true") => true,
                Some(_) => return Err(invalid("check is true or false")),
            };
            let file = parse_import(body).map_err(|e| Failure::from(ApiError::from(e)))?;
            if file.source != *source {
                return Err(invalid("the source in the file is not the source in the path"));
            }
            req(Request::Import { file, check })
        }
        (Method::GET, ["tokens"]) => req(Request::TokenList),
        (Method::POST, ["tokens"]) => {
            let b: TokenBody = typed(json_body(body)?)?;
            let scope = Scope::parse(&b.scope).map_err(|e| Failure::from(ApiError::from(e)))?;
            req(Request::TokenCreate { scope, expires: b.expires })
        }
        (Method::DELETE, ["tokens", t]) => req(Request::TokenRevoke { id: id(t) }),
        _ => Err(fail(StatusCode::NOT_FOUND, "not-found", "no such route")),
    }
}

// --- who is calling -----------------------------------------------------------------------------------------------

pub(crate) enum Auth {
    Person(Actor),
    Token(crate::token::TokenRecord),
}

fn bearer(headers: &[(String, String)]) -> Result<Option<&str>, Failure> {
    let values: Vec<&str> =
        headers.iter().filter(|(n, _)| n.eq_ignore_ascii_case("authorization")).map(|(_, v)| v.as_str()).collect();
    match values.as_slice() {
        [] => Ok(None),
        [v] => match v.strip_prefix("Bearer ").or_else(|| v.strip_prefix("bearer ")) {
            Some(t) => Ok(Some(t.trim())),
            None => Err(invalid("the Authorization header is not a bearer token")),
        },
        _ => Err(invalid("the Authorization header is given twice")),
    }
}

fn unauthenticated(message: &str) -> Failure {
    fail(StatusCode::UNAUTHORIZED, "unauthenticated", message)
}

pub(crate) fn authenticate<S: Store>(
    st: &AppState<S>,
    en: &Entrance,
    headers: &[(String, String)],
    now: Timestamp,
) -> Result<Auth, Failure> {
    let refs: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (n.as_str(), v.as_str())).collect();
    let bearer = bearer(headers)?;
    match en {
        Entrance::Unix { uid, gid } => {
            if bearer.is_some() || st.proxy.has_identity_header(&refs) {
                return Err(invalid(
                    "credentials of another entrance: the local socket takes the kernel's identity only",
                ));
            }
            let actor = socket_actor(*uid, *gid, st.accounts.as_ref()).map_err(|e| match e {
                SocketError::NoAccount | SocketError::BadLogin => {
                    fail(StatusCode::FORBIDDEN, "not-allowed", "this account is not one the register can carry")
                }
                SocketError::GroupsUnavailable => fail(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "unavailable",
                    "the groups of this account could not be read: try again",
                ),
            })?;
            see(st, &actor, now)?;
            Ok(Auth::Person(actor))
        }
        Entrance::Tcp(peer) => match st.proxy.identify(*peer, &refs) {
            Err(ProxyError::UntrustedPeer) => {
                tracing::warn!("identity headers from a peer that is not a trusted proxy");
                Err(invalid("identity headers from a peer that is not a trusted proxy"))
            }
            Err(ProxyError::Malformed(what)) => Err(Failure {
                status: StatusCode::BAD_REQUEST,
                code: "invalid",
                message: format!("identity header: {what}"),
            }),
            Ok(Some(id)) => {
                if bearer.is_some() {
                    return Err(invalid("a bearer token together with identity headers"));
                }
                let actor = id.actor(Surface::Web);
                st.core.see(&id.login, &id.name, &id.mail, &id.groups, Surface::Web, now).map_err(ApiError::from)?;
                Ok(Auth::Person(actor))
            }
            Ok(None) => match bearer {
                None => Err(unauthenticated("the proxy sent no identity and there is no token")),
                Some(t) => st
                    .core
                    .token_authenticate(t, now)
                    .map_err(ApiError::from)?
                    .map(Auth::Token)
                    .ok_or_else(|| unauthenticated("the token is not valid")),
            },
        },
    }
}

fn see<S: Store>(st: &AppState<S>, actor: &Actor, now: Timestamp) -> Result<(), Failure> {
    st.core.see(&actor.login, "", "", &actor.groups, Surface::Cli, now).map_err(ApiError::from)?;
    Ok(())
}

/// The kind of request, for a token's scope (SPEC 5.3).
fn need_of<S: Store>(
    st: &AppState<S>,
    request: &Request,
    override_: &Option<Need>,
    now: Timestamp,
) -> Result<Need, Failure> {
    if let Some(n) = override_ {
        return Ok(n.clone());
    }
    Ok(match request {
        Request::List(_)
        | Request::Get { .. }
        | Request::Show { .. }
        | Request::Who { .. }
        | Request::History { .. }
        | Request::Me
        | Request::Busy { .. }
        | Request::Adapters => Need::Read,
        Request::Reserve { resource, .. } => Need::Reserve(resource.clone()),
        Request::Release { which } => Need::Release(match which {
            Which::Held { resource, .. } => resource.clone(),
            Which::Id(id) => st.core.reservation_by_id(*id, now).map_err(ApiError::from)?.resource,
        }),
        Request::Extend { .. }
        | Request::Share { .. }
        | Request::Unshare { .. }
        | Request::HandOver { .. }
        | Request::Adopt { .. }
        | Request::EditNote { .. }
        | Request::Act { .. }
        | Request::Retry { .. } => Need::Write,
        Request::ResourceCreate(_)
        | Request::ResourceReplace(_)
        | Request::ResourcePatch { .. }
        | Request::ResourceRetire { .. } => Need::ResourceAdmin,
        Request::Import { .. } => Need::Import,
        Request::TokenCreate { .. } | Request::TokenList | Request::TokenRevoke { .. } => Need::Tokens,
    })
}

fn reader() -> Actor {
    let mut a = Actor::new("read-token", &[], Surface::Api);
    a.credential = Credential::PersonToken;
    a
}

fn is_write(r: &Request) -> bool {
    !matches!(
        r,
        Request::List(_)
            | Request::Get { .. }
            | Request::Show { .. }
            | Request::Who { .. }
            | Request::History { .. }
            | Request::Me
            | Request::Busy { .. }
            | Request::TokenList
            | Request::Adapters
    )
}

fn created(r: &Request) -> bool {
    matches!(
        r,
        Request::Reserve { .. } | Request::Adopt { .. } | Request::ResourceCreate(_) | Request::TokenCreate { .. }
    )
}

/// The whole of a request after parsing, on a blocking thread.
fn process<S: Store>(st: &AppState<S>, en: &Entrance, headers: &[(String, String)], op: Op) -> Result<Done, Failure> {
    let now = st.now();
    let auth = authenticate(st, en, headers, now)?;
    let (need, request, host_as_) = match op {
        Op::Version => {
            return Ok(Done::Answer(Answer {
                status: StatusCode::OK,
                body: json!({"schema_version": SCHEMA_VERSION, "type": "version", "version": env!("CARGO_PKG_VERSION"), "api": 1}),
                etag: None,
            }));
        }
        Op::Events { since } => {
            check_scope(&auth, &Need::Read)?;
            return Ok(Done::Events { since });
        }
        Op::Notice(id) => {
            check_scope(&auth, &Need::Notice(id.clone()))?;
            let body = st.core.notice(&id, now).map_err(ApiError::from)?;
            let etag = body.etag();
            let mut v = serde_json::to_value(&body).unwrap_or(Value::Null);
            if let Value::Object(o) = &mut v {
                o.insert("type".into(), "notice".into());
                o.insert("schema_version".into(), SCHEMA_VERSION.into());
            }
            return Ok(Done::Answer(Answer { status: StatusCode::OK, body: v, etag: Some(etag) }));
        }
        Op::Req { request, need, host_as } => (need_of(st, &request, &need, now)?, *request, host_as),
    };
    check_scope(&auth, &need)?;
    let actor = match (&auth, host_as_) {
        (Auth::Person(a), None) => a.clone(),
        (Auth::Token(rec), None) => match &rec.scope {
            Scope::Read => reader(),
            Scope::Host { .. } if matches!(need, Need::Reserve(_) | Need::Release(_)) => {
                return Err(invalid("a host token must name the login (and groups) it acts for"));
            }
            Scope::Host { .. } => reader(),
            Scope::Person { login } => st
                .core
                .person_token_actor(login, now)
                .map_err(ApiError::from)?
                .ok_or_else(|| unauthenticated("the owner of this token is not known"))?,
        },
        (Auth::Token(rec), Some(h)) => match &rec.scope {
            Scope::Host { resource } => host_actor(resource, &h.login, &h.groups).map_err(ApiError::from)?,
            _ => return Err(invalid("login and groups are for host tokens only")),
        },
        (Auth::Person(_), Some(_)) => return Err(invalid("login and groups are for host tokens only")),
    };
    let status = if created(&request) { StatusCode::CREATED } else { StatusCode::OK };
    let write = is_write(&request);
    let reply = execute(&st.core, &actor, now, request);
    // An action that failed has left an event too.
    if write {
        let _ = st.changes.send(());
    }
    let reply = reply?;
    Ok(Done::Answer(Answer { status, body: reply.to_json(), etag: None }))
}

fn check_scope(auth: &Auth, need: &Need) -> Result<(), Failure> {
    match auth {
        Auth::Token(rec) if !rec.scope.permits(need) => {
            Err(fail(StatusCode::FORBIDDEN, "not-allowed", "this token's scope does not allow this"))
        }
        _ => Ok(()),
    }
}

// --- the handler ----------------------------------------------------------------------------------------------------

pub(crate) fn header_pairs(h: &HeaderMap) -> Vec<(String, String)> {
    h.iter()
        .map(|(n, v)| {
            // A value that is not UTF-8 becomes a control character, which every identity check refuses.
            (
                n.as_str().to_owned(),
                std::str::from_utf8(v.as_bytes()).map_or_else(|_| "\u{0}".to_owned(), str::to_owned),
            )
        })
        .collect()
}

fn json_content_type(h: &HeaderMap) -> bool {
    h.get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.split(';').next().is_some_and(|m| m.trim().eq_ignore_ascii_case("application/json")))
}

async fn dispatch<S: Store + 'static>(
    State(st): State<Arc<AppState<S>>>,
    Extension(en): Extension<Entrance>,
    method: Method,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if method == Method::GET && crate::ui::is_ui_path(uri.path()) {
        return ui_response(st, en, &headers, &uri).await;
    }
    if method != Method::GET && !json_content_type(&headers) {
        return fail(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "invalid",
            "requests that change anything carry Content-Type: application/json",
        )
        .into_response();
    }
    let op = match parse_route(&method, &uri, &body) {
        Ok(op) => op,
        Err(f) => return f.into_response(),
    };
    let if_none_match = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let last_event_id = headers.get("last-event-id").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok());
    let list = header_pairs(&headers);
    let st2 = Arc::clone(&st);
    let done = match tokio::task::spawn_blocking(move || process(&st2, &en, &list, op)).await {
        Ok(Ok(d)) => d,
        Ok(Err(f)) => return f.into_response(),
        Err(_) => return fail(StatusCode::INTERNAL_SERVER_ERROR, "unavailable", "the request failed").into_response(),
    };
    match done {
        Done::Answer(a) => {
            if a.etag.is_some() && a.etag == if_none_match {
                let mut r = StatusCode::NOT_MODIFIED.into_response();
                if let Some(e) = a.etag.as_deref().and_then(|e| HeaderValue::from_str(e).ok()) {
                    r.headers_mut().insert(header::ETAG, e);
                }
                return r;
            }
            let mut r = (a.status, a.body.to_string()).into_response();
            base_headers(r.headers_mut());
            if let Some(e) = a.etag.as_deref().and_then(|e| HeaderValue::from_str(e).ok()) {
                r.headers_mut().insert(header::ETAG, e);
            }
            r
        }
        Done::Events { since } => events(st, since.or(last_event_id)).into_response(),
    }
}

async fn ui_response<S: Store + 'static>(
    st: Arc<AppState<S>>,
    en: Entrance,
    headers: &HeaderMap,
    uri: &Uri,
) -> Response {
    let list = header_pairs(headers);
    let inm = headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()).map(str::to_owned);
    let (path, query) = (uri.path().to_owned(), uri.query().map(str::to_owned));
    let a = match tokio::task::spawn_blocking(move || {
        crate::ui::answer(&st, &en, &list, &path, query.as_deref(), inm.as_deref())
    })
    .await
    {
        Ok(a) => a,
        Err(_) => return fail(StatusCode::INTERNAL_SERVER_ERROR, "unavailable", "the request failed").into_response(),
    };
    let mut r = (a.status, a.body).into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static(a.content_type));
    h.insert(header::CACHE_CONTROL, HeaderValue::from_static(a.cache));
    h.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_static(crate::ui::CSP));
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("same-origin"));
    if let Some(e) = a.etag.as_deref().and_then(|e| HeaderValue::from_str(e).ok()) {
        h.insert(header::ETAG, e);
    }
    r
}

struct Feed<S: Store> {
    st: Arc<AppState<S>>,
    rx: broadcast::Receiver<()>,
    last: u64,
    queue: VecDeque<crate::model::Event>,
}

fn events<S: Store + 'static>(
    st: Arc<AppState<S>>,
    since: Option<u64>,
) -> Sse<impl futures_util::Stream<Item = Result<SseEvent, Infallible>>> {
    let rx = st.changes.subscribe();
    let start = since.unwrap_or_else(|| st.core.last_event_seq().unwrap_or(0));
    let feed = Feed { st, rx, last: start, queue: VecDeque::new() };
    let stream = futures_util::stream::unfold(feed, |mut f| async move {
        loop {
            if let Some(e) = f.queue.pop_front() {
                let data = serde_json::to_string(&event_record(&e)).unwrap_or_default();
                return Some((Ok(SseEvent::default().id(e.seq.to_string()).event("change").data(data)), f));
            }
            let (st, last) = (Arc::clone(&f.st), f.last);
            let found = tokio::task::spawn_blocking(move || st.core.events_after(last, 100)).await;
            match found {
                Ok(Ok(evs)) if !evs.is_empty() => {
                    f.last = evs.last().map_or(f.last, |e| e.seq);
                    f.queue.extend(evs);
                    continue;
                }
                Ok(Ok(_)) => {}
                _ => return None,
            }
            if let Ok(Err(broadcast::error::RecvError::Closed)) =
                tokio::time::timeout(Duration::from_secs(30), f.rx.recv()).await
            {
                return None;
            }
        }
    });
    Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15)))
}

/// The router for `state`. Add the entrance with `.layer(Extension(Entrance))` per connection (the accept loops do).
pub fn router<S: Store + 'static>(state: Arc<AppState<S>>) -> Router {
    Router::new().fallback(dispatch::<S>).layer(DefaultBodyLimit::max(MAX_IMPORT_BYTES + 1)).with_state(state)
}

// --- listeners ----------------------------------------------------------------------------------------------------

async fn serve_connection<IO>(io: IO, app: Router, entrance: Entrance)
where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let service = TowerToHyperService::new(app.layer(Extension(entrance)));
    let mut http = hyper::server::conn::http1::Builder::new();
    http.timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(10));
    let _ = http.serve_connection(TokioIo::new(io), service).await;
}

/// Bind the local socket: its directory is made (0755) if missing, a stale socket file is removed (anything else at
/// that path is an error), and the socket is mode 0666 (every local account may connect; identity is the kernel's).
///
/// # Errors
/// I/O, or something that is not a socket at `path`.
pub fn bind_unix(path: &Path) -> std::io::Result<UnixListener> {
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty() && !d.exists()) {
        std::fs::DirBuilder::new().mode(0o755).create(dir)?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?; // not the umask's business
    }
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_socket() => std::fs::remove_file(path)?,
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("{}: exists and is not a socket", path.display()),
            ));
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o666))?;
    Ok(listener)
}

/// Serve the local socket until `shutdown` turns true. Every connection's peer credentials are read from the kernel.
pub async fn serve_unix<S: Store + 'static>(
    state: Arc<AppState<S>>,
    listener: UnixListener,
    mut shutdown: watch::Receiver<bool>,
) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = listener.accept() => {
                let Ok((stream, _)) = accepted else { continue };
                let Ok(peer) = p_ermit::peer::Peer::read(&stream) else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let app = app.clone();
                tokio::spawn(async move {
                    serve_connection(stream, app, Entrance::Unix { uid: peer.uid(), gid: peer.gid() }).await;
                    drop(permit);
                });
            }
        }
    }
}

/// Serve TCP until `shutdown` turns true.
pub async fn serve_tcp<S: Store + 'static>(
    state: Arc<AppState<S>>,
    listener: TcpListener,
    mut shutdown: watch::Receiver<bool>,
) {
    let app = router(state);
    let slots = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { continue };
                let Ok(permit) = Arc::clone(&slots).try_acquire_owned() else { continue };
                let app = app.clone();
                tokio::spawn(async move {
                    serve_connection(stream, app, Entrance::Tcp(peer.ip())).await;
                    drop(permit);
                });
            }
        }
    }
}

/// Release what has ended every 30 seconds (SPEC 3.2) and tell the event stream.
pub async fn sweep<S: Store + 'static>(state: Arc<AppState<S>>, mut shutdown: watch::Receiver<bool>) {
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tick.tick() => {
                let st = Arc::clone(&state);
                if let Ok(Ok(n)) = tokio::task::spawn_blocking(move || st.core.expire(st.now())).await
                    && n > 0
                {
                    let _ = state.changes.send(());
                }
            }
        }
    }
}

/// Ask Prometheus for every resource with a status source, one round after another, a round at most every half of the
/// board's time (at least a second apart; a round that takes longer is followed by the next at once), until `shutdown`
/// turns true. Reads never wait for it: they show what the board has.
pub async fn status_refresh<S: Store + 'static>(state: Arc<AppState<S>>, mut shutdown: watch::Receiver<bool>) {
    let (Some(prom), Some(ttl)) = (state.prometheus.clone(), state.core.status_board().ttl()) else { return };
    let board = Arc::clone(state.core.status_board());
    let mut tick = tokio::time::interval((ttl / 2).max(Duration::from_secs(1)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            _ = tick.tick() => {}
        }
        let st = Arc::clone(&state);
        let defs = match tokio::task::spawn_blocking(move || st.core.overview(st.now())).await {
            Ok(Ok(views)) => {
                views.into_iter().filter(|v| v.resource.retired.is_none()).map(|v| v.resource.def).collect()
            }
            _ => Vec::new(),
        };
        tokio::select! {
            _ = shutdown.changed() => return,
            () = crate::status::round(&prom, &board, defs) => {}
        }
    }
}

/// Give the adapters the events of the outbox (SPEC 7.3): every resource's oldest row when its time has come, at most
/// `adapter_parallel` calls at once, until `shutdown` turns true. It looks after every change and every second.
pub async fn deliver<S: Store + 'static>(state: Arc<AppState<S>>, mut shutdown: watch::Receiver<bool>) {
    let mut changes = state.changes.subscribe();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut running = tokio::task::JoinSet::new();
    let mut under_way = std::collections::BTreeSet::new();
    loop {
        tokio::select! {
            _ = shutdown.changed() => return,
            Some(done) = running.join_next() => {
                if let Ok((pair, changed)) = done {
                    under_way.remove(&pair);
                    if changed {
                        let _ = state.changes.send(());
                    }
                }
            }
            _ = changes.recv() => {}
            _ = tick.tick() => {}
        }
        let st = Arc::clone(&state);
        let Ok(Ok(due)) = tokio::task::spawn_blocking(move || st.core.deliveries_due(st.now())).await else {
            continue;
        };
        for row in due {
            let pair = (row.adapter.clone(), row.resource.clone());
            if under_way.len() >= state.core.adapters().parallel() || !under_way.insert(pair.clone()) {
                continue;
            }
            let st = Arc::clone(&state);
            running.spawn_blocking(move || {
                let changed = match st.core.deliver(&row, st.now()) {
                    Ok(d) => matches!(d, Delivered::Done | Delivered::Attention | Delivered::Later),
                    Err(e) => {
                        tracing::warn!(error = %e, "an event could not be handled");
                        false
                    }
                };
                (pair, changed)
            });
        }
    }
}

/// Everything `place serve` runs: the TCP listener (if `tcp` is given), the local socket (if `socket` is given), the
/// sweep, the status refresher and the outbox of the adapters, which are described first, until `stop` completes.
///
/// # Errors
/// A listener that cannot be bound.
pub async fn run<S: Store + 'static>(
    state: Arc<AppState<S>>,
    tcp: Option<SocketAddr>,
    socket: Option<&Path>,
    stop: impl Future<Output = ()>,
) -> Result<(), String> {
    let adapters = Arc::clone(state.core.adapters());
    let a = Arc::clone(&adapters);
    // A slow `describe` does not hold the server back for long: it is read when it ends.
    let _ = tokio::task::spawn_blocking(move || a.describe_all(DESCRIBE_WAIT)).await;
    let (tx, rx) = watch::channel(false);
    let mut tasks = Vec::new();
    if let Some(addr) = tcp {
        let listener = TcpListener::bind(addr).await.map_err(|e| format!("cannot listen on {addr}: {}", e.kind()))?;
        tasks.push(tokio::spawn(serve_tcp(Arc::clone(&state), listener, rx.clone())));
    }
    if let Some(path) = socket {
        let listener = bind_unix(path).map_err(|e| format!("{}: cannot bind the socket: {e}", path.display()))?;
        tasks.push(tokio::spawn(serve_unix(Arc::clone(&state), listener, rx.clone())));
    }
    tasks.push(tokio::spawn(status_refresh(Arc::clone(&state), rx.clone())));
    tasks.push(tokio::spawn(deliver(Arc::clone(&state), rx.clone())));
    tasks.push(tokio::spawn(sweep(Arc::clone(&state), rx)));
    stop.await;
    adapters.stop();
    let _ = tx.send(true);
    for t in tasks {
        let _ = t.await;
    }
    if let Some(path) = socket {
        let _ = std::fs::remove_file(path);
    }
    Ok(())
}

impl From<Refusal> for Failure {
    fn from(r: Refusal) -> Self {
        ApiError::from(r).into()
    }
}
