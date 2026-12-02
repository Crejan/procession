//! The web UI (SPEC 11.2): server-rendered pages (`askama`), embedded assets (`rust-embed`), no inline script or style,
//! a strict Content-Security-Policy. Everything a page shows comes from [`crate::api::execute`] as the person who is
//! looking, so the page can show nothing they could not ask for. Pages only read; every change is an API call the page's
//! own script sends as JSON (`assets/app.js`), which is what lets the API insist on `Content-Type: application/json`.
//!
//! **Text from outside.** Every string that came from a person, a file or Prometheus goes through `p_ermit::text`
//! (control and bidirectional characters made visible and the text cut) when the view is built, and then through
//! askama's HTML escaping when the page is written: the two rules of the CLI and of HTML, one after the other. Link
//! URLs are `http(s)` (checked by `links`) and carry `rel="noopener noreferrer"`.

use askama::Template;
use axum::http::StatusCode;
use jiff::Timestamp;
use rust_embed::RustEmbed;
use serde_json::json;

use crate::api::{ApiError, ListFilter, Reply, Request, ResourceRecord, StateFilter, execute, shown};
use crate::client::enc;
use crate::server::{AppState, Auth, Entrance, Failure, authenticate};
use crate::status::{MAX_FACT_CHARS, State};
use crate::store::Store;

/// The assets the pages use, compiled into the binary (`assets/`).
#[derive(RustEmbed)]
#[folder = "assets/"]
pub struct Assets;

/// The Content-Security-Policy of every page: only this origin, no inline script or style, no framing.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self'; connect-src 'self'; font-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";

/// What the server sends for a UI path.
pub struct UiAnswer {
    /// Status.
    pub status: StatusCode,
    /// `Content-Type`.
    pub content_type: &'static str,
    /// Body.
    pub body: Vec<u8>,
    /// `Cache-Control`.
    pub cache: &'static str,
    /// An ETag (assets).
    pub etag: Option<String>,
}

fn hex12(bytes: &[u8]) -> String {
    bytes.iter().take(6).map(|b| format!("{b:02x}")).collect()
}

/// `/assets/NAME?v=HASH` for an embedded asset, so that a changed file is a new URL.
fn asset_url(name: &str) -> Option<String> {
    Assets::get(name).map(|f| format!("/assets/{name}?v={}", hex12(&f.metadata.sha256_hash())))
}

/// Links and values every page needs.
pub struct Site {
    login: String,
    admin: bool,
    live: bool,
    css: String,
    js: String,
    htmx: Option<String>,
    sse: Option<String>,
}

impl Site {
    fn new(login: &str, admin: bool, live: bool) -> Self {
        Self {
            login: shown(login, 64),
            admin,
            live,
            css: asset_url("style.css").unwrap_or_default(),
            js: asset_url("app.js").unwrap_or_default(),
            // htmx and its SSE extension are vendored files: present only when the owner has put them in `assets/vendor/`.
            htmx: asset_url("vendor/htmx.min.js"),
            sse: asset_url("vendor/sse.js"),
        }
    }
}

struct TimeV {
    iso: String,
    text: String,
}

fn time_v(t: Timestamp) -> TimeV {
    TimeV { iso: t.to_string(), text: t.strftime("%Y-%m-%d %H:%M UTC").to_string() }
}

struct LinkV {
    title: String,
    url: String,
}

struct HolderV {
    name: String,
    login: String,
    purpose: String,
    since: TimeV,
    until: Option<TimeV>,
}

struct Card {
    href: String,
    name: String,
    kind: String,
    state: String,
    status: Option<&'static str>,
    capacity: u32,
    mine: bool,
    note: String,
    links: Vec<LinkV>,
    holders: Vec<HolderV>,
}

/// A reservation of the viewer that an administrator ended.
struct ReleasedV {
    resource: String,
    by: String,
    at: TimeV,
}

#[derive(Template)]
#[template(path = "index.html")]
struct IndexPage {
    site: Site,
    refresh: String,
    kind: String,
    label: String,
    state: String,
    released: Vec<ReleasedV>,
    cards: Vec<Card>,
}

struct ResV {
    id: String,
    api: String,
    name: String,
    kind: String,
    state: String,
    status: Option<&'static str>,
    /// Name and value, `unknown` where the source gave none.
    facts: Vec<(String, String)>,
    retired: bool,
    capacity: u32,
    source: String,
    note: String,
    labels: Vec<(String, String)>,
    attributes: Vec<(String, String)>,
    capabilities: Vec<String>,
    notice: bool,
    reserve_groups: Vec<String>,
    links: Vec<LinkV>,
    dropped: Vec<String>,
    can_retire: bool,
    unretire_json: String,
}

struct SharedV {
    login: String,
    json: String,
}

struct HeldV {
    api: String,
    name: String,
    login: String,
    purpose: String,
    since: TimeV,
    until: Option<TimeV>,
    shared: Vec<SharedV>,
    mine: bool,
    can_manage: bool,
    open_json: String,
    confirm: String,
}

struct EventV {
    seq: u64,
    at: TimeV,
    kind: String,
    by: String,
    surface: String,
    detail: String,
}

#[derive(Template)]
#[template(path = "resource.html")]
struct ResourcePage {
    site: Site,
    refresh: String,
    r: ResV,
    holders: Vec<HeldV>,
    can_reserve: bool,
    history: Vec<EventV>,
}

struct TokenV {
    id: String,
    api: String,
    scope: String,
    created_by: String,
    until: String,
    groups_as_of: String,
}

#[derive(Template)]
#[template(path = "admin.html")]
struct AdminPage {
    site: Site,
    refresh: String,
    person_scope: String,
    tokens: Vec<TokenV>,
}

#[derive(Template)]
#[template(path = "message.html")]
struct MessagePage {
    site: Site,
    title: String,
    text: String,
}

#[derive(Template)]
#[template(path = "nologin.html")]
struct NoLoginPage {
    css: String,
}

fn html(status: StatusCode, page: &impl Template) -> UiAnswer {
    let body = page.render().unwrap_or_else(|_| "page error".to_owned());
    UiAnswer {
        status,
        content_type: "text/html; charset=utf-8",
        body: body.into_bytes(),
        cache: "no-store",
        etag: None,
    }
}

fn message(site: Site, status: StatusCode, title: &str, text: &str) -> UiAnswer {
    html(status, &MessagePage { site, title: title.to_owned(), text: text.to_owned() })
}

fn no_login() -> UiAnswer {
    html(StatusCode::UNAUTHORIZED, &NoLoginPage { css: asset_url("style.css").unwrap_or_default() })
}

fn link_v(title: &str, url: &str) -> LinkV {
    LinkV { title: shown(title, 100), url: url.to_owned() }
}

fn holder_v(r: &crate::api::ReservationRecord) -> HolderV {
    HolderV {
        name: shown(&r.holder_name, 100),
        login: shown(&r.holder, 64),
        purpose: shown(&r.purpose, 200),
        since: time_v(r.since),
        until: r.until.map(time_v),
    }
}

fn card(r: &ResourceRecord) -> Card {
    Card {
        href: format!("/resources/{}", enc(&r.id)),
        name: shown(&r.name, 100),
        kind: shown(&r.kind, 64),
        state: r.state.clone(),
        status: r.status.map(State::as_str),
        capacity: r.capacity,
        mine: r.mine,
        note: shown(&r.note, 200),
        links: r.links.iter().map(|l| link_v(&l.title, &l.url)).collect(),
        holders: r.reservations.iter().map(holder_v).collect(),
    }
}

fn parse_query(q: Option<&str>) -> Vec<(String, String)> {
    serde_urlencoded::from_str(q.unwrap_or("")).unwrap_or_default()
}

/// The address the list refreshes itself from: this page with its filters (a form value, so encoded).
fn refresh_of(kind: &str, label: &str, state: &str) -> String {
    let pairs: Vec<(&str, &str)> =
        [("kind", kind), ("label", label), ("state", state)].into_iter().filter(|(_, v)| !v.is_empty()).collect();
    if pairs.is_empty() {
        "/".to_owned()
    } else {
        format!("/?{}", serde_urlencoded::to_string(&pairs).unwrap_or_default())
    }
}

fn list_page(
    site: Site,
    core_reply: Reply,
    released: &[crate::api::EventRecord],
    kind: &str,
    label: &str,
    state: &str,
) -> UiAnswer {
    let Reply::Resources { resources } = core_reply else {
        return message(site, StatusCode::INTERNAL_SERVER_ERROR, "Error", "unexpected answer");
    };
    let mut cards: Vec<Card> = resources.iter().map(card).collect();
    cards.sort_by_key(|c| !c.mine); // "mine" first; the order of the register otherwise (stable)
    let released = released
        .iter()
        .map(|e| ReleasedV { resource: shown(&e.resource, 64), by: shown(&e.by, 64), at: time_v(e.at) })
        .collect();
    html(
        StatusCode::OK,
        &IndexPage {
            site,
            refresh: refresh_of(kind, label, state),
            kind: shown(kind, 64),
            label: shown(label, 200),
            state: state.to_owned(),
            released,
            cards,
        },
    )
}

fn resource_page(
    site: Site,
    actor: &crate::model::Actor,
    r: &ResourceRecord,
    history: &[crate::api::EventRecord],
    server_admin: bool,
) -> UiAnswer {
    let admin_here = server_admin || actor.groups.iter().any(|g| r.admin_groups.contains(g));
    let api = format!("/api/v1/resources/{}", enc(&r.id));
    let holders: Vec<HeldV> = r
        .reservations
        .iter()
        .map(|x| {
            let mine = x.holder == actor.login;
            HeldV {
                api: format!("/api/v1/reservations/{}", x.id),
                name: shown(&x.holder_name, 100),
                login: shown(&x.holder, 64),
                purpose: shown(&x.purpose, 200),
                since: time_v(x.since),
                until: x.until.map(time_v),
                shared: x
                    .shared_with
                    .iter()
                    .map(|l| SharedV { login: shown(l, 64), json: json!({"unshare": [l]}).to_string() })
                    .collect(),
                mine,
                can_manage: mine || admin_here,
                open_json: json!({"until": null}).to_string(),
                confirm: if mine {
                    format!("Release {}?", shown(&r.name, 100))
                } else {
                    format!(
                        "Release {}'s reservation of {}? They will see that it was ended.",
                        shown(&x.holder, 64),
                        shown(&r.name, 100)
                    )
                },
            }
        })
        .collect();
    let full = r.reservations.len() >= r.capacity as usize;
    let can_reserve = r.retired.is_none()
        && !r.mine
        && !full
        && (admin_here || actor.groups.iter().any(|g| r.reserve_groups.contains(g)));
    let page = ResourcePage {
        site,
        refresh: format!("/resources/{}", enc(&r.id)),
        r: ResV {
            id: shown(&r.id, 64),
            api,
            name: shown(&r.name, 100),
            kind: shown(&r.kind, 64),
            state: r.state.clone(),
            status: r.status.map(State::as_str),
            facts: r
                .facts
                .iter()
                .flatten()
                .map(|(k, v)| {
                    (shown(k, 63), v.as_deref().map_or_else(|| "unknown".to_owned(), |s| shown(s, MAX_FACT_CHARS)))
                })
                .collect(),
            retired: r.retired.is_some(),
            capacity: r.capacity,
            source: shown(&r.source, 64),
            note: shown(&r.note, 200),
            labels: r.labels.iter().map(|(k, v)| (shown(k, 63), shown(v, 200))).collect(),
            attributes: r.attributes.iter().map(|(k, v)| (shown(k, 63), shown(&v.to_string(), 400))).collect(),
            capabilities: r.capabilities.keys().map(|k| shown(k, 64)).collect(),
            notice: r.capabilities.contains_key("notice"),
            reserve_groups: r.reserve_groups.iter().map(|g| shown(g, 64)).collect(),
            links: r.links.iter().map(|l| link_v(&l.title, &l.url)).collect(),
            dropped: r
                .dropped_links
                .iter()
                .map(|d| format!("{}: {}", shown(&d.title, 64), shown(&d.why, 100)))
                .collect(),
            can_retire: server_admin && r.source == "ui",
            unretire_json: json!({"retired": false}).to_string(),
        },
        holders,
        can_reserve,
        history: history
            .iter()
            .rev()
            .map(|e| EventV {
                seq: e.seq,
                at: time_v(e.at),
                kind: shown(&e.kind, 40),
                by: shown(&e.by, 64),
                surface: shown(&e.surface, 16),
                detail: [e.reason.clone(), e.detail.as_ref().map(|d| shown(d, 200))]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" "),
            })
            .collect(),
    };
    html(StatusCode::OK, &page)
}

fn admin_page(site: Site, login: &str, tokens: &[crate::api::TokenOut]) -> UiAnswer {
    let tokens = tokens
        .iter()
        .map(|t| TokenV {
            id: shown(&t.id, 16),
            api: format!("/api/v1/tokens/{}", enc(&t.id)),
            scope: shown(&t.scope, 80),
            created_by: shown(&t.created_by, 64),
            until: t.expires.map_or_else(|| "-".to_owned(), |e| e.to_string()),
            groups_as_of: t.groups_as_of.map_or_else(|| "-".to_owned(), |e| e.to_string()),
        })
        .collect();
    html(
        StatusCode::OK,
        &AdminPage { site, refresh: "/admin".to_owned(), person_scope: format!("person:{login}"), tokens },
    )
}

fn api_error(site: Site, e: &ApiError) -> UiAnswer {
    let status = match e.code {
        "unknown-resource" | "unknown-reservation" | "not-found" => StatusCode::NOT_FOUND,
        "not-allowed" => StatusCode::FORBIDDEN,
        "invalid" => StatusCode::BAD_REQUEST,
        _ => StatusCode::SERVICE_UNAVAILABLE,
    };
    message(site, status, "Not possible", &format!("{}: {}", e.code, shown(&e.message, 200)))
}

fn asset(name: &str, if_none_match: Option<&str>, versioned: bool) -> UiAnswer {
    let Some(f) = Assets::get(name) else {
        return UiAnswer {
            status: StatusCode::NOT_FOUND,
            content_type: "text/plain; charset=utf-8",
            body: b"not found".to_vec(),
            cache: "no-store",
            etag: None,
        };
    };
    let etag = format!("\"{}\"", hex12(&f.metadata.sha256_hash()));
    let content_type = match name.rsplit('.').next() {
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("txt" | "md") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    };
    let cache = if versioned { "public, max-age=31536000, immutable" } else { "no-cache" };
    if if_none_match == Some(etag.as_str()) {
        return UiAnswer { status: StatusCode::NOT_MODIFIED, content_type, body: Vec::new(), cache, etag: Some(etag) };
    }
    UiAnswer { status: StatusCode::OK, content_type, body: f.data.into_owned(), cache, etag: Some(etag) }
}

/// A path under `/assets/` is a file that is compiled in; `vendor/` holds the files that are not ours. A name with `..`,
/// a leading slash, a backslash or a control character is no asset.
fn asset_name(rest: &str) -> Option<&str> {
    let ok = !rest.is_empty()
        && !rest.starts_with('/')
        && rest.split('/').all(|s| !s.is_empty() && s != "." && s != "..")
        && !rest.contains('\\')
        && !rest.chars().any(char::is_control);
    ok.then_some(rest)
}

/// Whether `path` is one the UI answers (so the server hands it over instead of the API).
#[must_use]
pub fn is_ui_path(path: &str) -> bool {
    path == "/"
        || path == "/admin"
        || path == "/resources"
        || path.starts_with("/resources/")
        || path.starts_with("/assets/")
}

/// Answer a `GET` of a UI path, on a blocking thread.
pub fn answer<S: Store>(
    st: &AppState<S>,
    en: &Entrance,
    headers: &[(String, String)],
    path: &str,
    query: Option<&str>,
    if_none_match: Option<&str>,
) -> UiAnswer {
    if let Some(rest) = path.strip_prefix("/assets/") {
        let versioned = parse_query(query).iter().any(|(k, _)| k == "v");
        return match asset_name(rest) {
            Some(name) => asset(name, if_none_match, versioned),
            None => asset("", None, false),
        };
    }
    let now = (st.clock)();
    let actor = match authenticate(st, en, headers, now) {
        Ok(Auth::Person(a)) => a,
        Ok(Auth::Token(_)) => {
            return message(
                Site::new("", false, false),
                StatusCode::FORBIDDEN,
                "Not for tokens",
                "the pages are for people behind the proxy; a token uses the API",
            );
        }
        Err(Failure { status: StatusCode::UNAUTHORIZED, .. }) => return no_login(),
        Err(f) => return message(Site::new("", false, false), f.status, "Refused", &shown(&f.message, 200)),
    };
    let admin = st.core.is_server_admin_actor(&actor);
    let site = |live| Site::new(&actor.login, admin, live);
    let run = |r: Request| execute(&st.core, &actor, now, r);
    match path {
        "/" | "/resources" => {
            let q = parse_query(query);
            let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap_or_default();
            let (kind, label, state) = (get("kind"), get("label"), get("state"));
            let labels = match label.split_once('=') {
                _ if label.is_empty() => vec![],
                Some((k, v)) if !k.is_empty() => vec![(k.to_owned(), v.to_owned())],
                _ => {
                    return message(
                        site(false),
                        StatusCode::BAD_REQUEST,
                        "Not possible",
                        "a label filter is KEY=VALUE",
                    );
                }
            };
            let state_f = match state.as_str() {
                "" => None,
                "free" => Some(StateFilter::Free),
                "held" => Some(StateFilter::Held),
                "mine" => Some(StateFilter::Mine),
                "retired" => Some(StateFilter::Retired),
                _ => {
                    return message(
                        site(false),
                        StatusCode::BAD_REQUEST,
                        "Not possible",
                        "state is free, held, mine or retired",
                    );
                }
            };
            let released = match run(Request::Me) {
                Ok(Reply::Me { released_by_admin, .. }) => released_by_admin,
                Ok(_) => Vec::new(),
                Err(e) => return api_error(site(false), &e),
            };
            match run(Request::List(ListFilter {
                kind: (!kind.is_empty()).then_some(kind.clone()),
                labels,
                state: state_f,
            })) {
                Ok(reply) => list_page(site(true), reply, &released, &kind, &label, &state),
                Err(e) => api_error(site(false), &e),
            }
        }
        "/admin" => match run(Request::TokenList) {
            Ok(Reply::Tokens { tokens }) => admin_page(site(true), &actor.login, &tokens),
            Ok(_) => message(site(false), StatusCode::INTERNAL_SERVER_ERROR, "Error", "unexpected answer"),
            Err(e) => api_error(site(false), &e),
        },
        p => {
            let Some(id) = p.strip_prefix("/resources/").filter(|i| !i.is_empty() && !i.contains('/')) else {
                return message(site(false), StatusCode::NOT_FOUND, "Not found", "there is no such page");
            };
            match run(Request::Show { resource: id.to_owned(), history: 20 }) {
                Ok(Reply::Show { resource, history }) => resource_page(site(true), &actor, &resource, &history, admin),
                Ok(_) => message(site(false), StatusCode::INTERNAL_SERVER_ERROR, "Error", "unexpected answer"),
                Err(e) => api_error(site(false), &e),
            }
        }
    }
}
