//! The web UI (SPEC 11.2): server-rendered pages (`askama`), embedded assets (`rust-embed`), no inline script or style,
//! a strict Content-Security-Policy. Everything a page shows comes from [`crate::api::execute`] as the person who is
//! looking, so the page can show nothing they could not ask for. Pages only read; every change is an API call the page's
//! own script sends as JSON (`assets/app.js`), which is what lets the API insist on `Content-Type: application/json`.
//!
//! **Text from outside.** Every string that came from a person, a file or Prometheus goes through `p_ermit::text`
//! (control and bidirectional characters made visible and the text cut) when the view is built, and then through
//! askama's HTML escaping when the page is written: the two rules of the CLI and of HTML, one after the other. Link
//! URLs are `http(s)` (checked by `links`) and carry `rel="noopener noreferrer"`.

use std::collections::BTreeMap;

use askama::Template;
use axum::http::StatusCode;
use jiff::Timestamp;
use p_lace_adapter::FieldType;
use rust_embed::RustEmbed;
use serde_json::{Value, json};

use crate::acts::AdapterPanel;
use crate::api::{AdapterOut, ApiError, ListFilter, Reply, Request, ResourceRecord, StateFilter, execute, shown};
use crate::client::enc;
use crate::model::SyncState;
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
    drift: bool,
    differs: bool,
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
    /// Asked before a hand-over while something is in use.
    hand_over_confirm: Option<String>,
}

struct FieldV {
    title: String,
    value: String,
    link: Option<String>,
}

struct DriftV {
    who: String,
    /// The body of the adoption, for an administrator while a place is free.
    adopt: Option<String>,
}

/// One input of an action's form.
struct ParamV {
    name: String,
    required: bool,
    widget: &'static str,
    /// Value (as JSON) and shown text.
    choices: Vec<(String, String)>,
}

struct ActionV {
    url: String,
    title: String,
    confirm: Option<String>,
    params: Vec<ParamV>,
    /// A required parameter the register gives no choice for: the action is shown without a button.
    nothing_for: Option<String>,
}

/// A row that waits or differs.
struct SyncV {
    differs: bool,
    since: Option<TimeV>,
    next: Option<TimeV>,
    tries: u32,
    reason: String,
    error: String,
    log: Option<String>,
    retry: Option<String>,
}

struct PanelV {
    name: String,
    broken: bool,
    in_use: &'static str,
    fields: Vec<FieldV>,
    drift: Option<DriftV>,
    actions: Vec<ActionV>,
    sync: Option<SyncV>,
}

fn required_of(schema: &Value) -> Vec<&str> {
    schema["required"].as_array().map(|r| r.iter().filter_map(Value::as_str).collect()).unwrap_or_default()
}

/// A value of a choice: as JSON, which the form sends, and as shown.
fn choice(v: &Value) -> (String, String) {
    (v.to_string(), shown(v.as_str().map_or_else(|| v.to_string(), str::to_owned).as_str(), 200))
}

/// The inputs a schema's properties make (SPEC 7.2): the register's choices (`register`) and enums become choices;
/// what is no single value is typed as JSON. A parameter the register gives no choice for has no input.
fn params_of(schema: &Value, register: &BTreeMap<String, Vec<String>>) -> Vec<ParamV> {
    let required = required_of(schema);
    let mut params: Vec<ParamV> = schema["properties"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(name, _)| register.get(*name).is_none_or(|values| !values.is_empty()))
        .map(|(name, p)| {
            let choices: Vec<(String, String)> = match register.get(name) {
                Some(values) => values.iter().map(|v| choice(&Value::from(v.as_str()))).collect(),
                None => p["enum"].as_array().into_iter().flatten().map(choice).collect(),
            };
            let widget = match (choices.is_empty(), p["type"].as_str(), p["format"].as_str()) {
                (false, ..) => "choice",
                (_, Some("boolean"), _) => "bool",
                (_, Some("integer"), _) => "int",
                (_, Some("number"), _) => "number",
                (_, Some("string"), Some("date-time")) => "time",
                (_, Some("string"), _) => "text",
                _ => "json",
            };
            ParamV { name: name.clone(), required: required.contains(&name.as_str()), widget, choices }
        })
        .collect();
    params.sort_by_key(|p| !p.required);
    params
}

fn panel_v(p: &AdapterPanel, api: &str, admin_here: bool, place_free: bool) -> PanelV {
    PanelV {
        name: shown(&p.capability, 63),
        broken: p.broken,
        in_use: match p.in_use {
            Some(true) => "yes",
            Some(false) => "no",
            None => "unknown",
        },
        fields: p
            .fields
            .iter()
            .map(|f| FieldV {
                title: shown(&f.title, 100),
                value: f.value.as_deref().map_or_else(|| "unknown".to_owned(), |v| shown(v, 400)),
                link: f.value.clone().filter(|_| f.kind == FieldType::Url),
            })
            .collect(),
        drift: p.foreign_holder.as_ref().map(|who| DriftV {
            who: shown(who, 64),
            adopt: (admin_here && place_free)
                .then(|| json!({"login": who, "purpose": "found on the target", "until": null}).to_string()),
        }),
        actions: p
            .actions
            .iter()
            .map(|a| ActionV {
                url: format!("{api}/actions/{}/{}", enc(&p.capability), enc(&a.name)),
                title: shown(&a.title, 100),
                confirm: a.confirm.as_deref().map(|c| shown(c, 500)),
                params: params_of(&a.params, &a.choices),
                nothing_for: required_of(&a.params)
                    .into_iter()
                    .find(|n| a.choices.get(*n).is_some_and(Vec::is_empty))
                    .map(|n| shown(n, 64)),
            })
            .collect(),
        sync: (p.sync.state != SyncState::InStep).then(|| SyncV {
            differs: p.sync.state == SyncState::Differs,
            since: p.sync.since.map(time_v),
            next: p.sync.next_at.map(time_v),
            tries: p.sync.tries,
            reason: shown(p.sync.reason.as_deref().unwrap_or_default(), 600),
            error: shown(&p.sync.error, 600),
            log: p.sync.log.as_deref().map(|l| shown(l, 4000)),
            retry: admin_here.then(|| format!("{api}/adapters/{}/retry", enc(&p.capability))),
        }),
    }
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
    panels: Vec<PanelV>,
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
    adapters: Vec<AdapterV>,
    findings: Vec<FindingV>,
}

struct AdapterV {
    name: String,
    broken: Option<String>,
    log: Option<String>,
}

/// Drift, or a resource that differs from the register.
struct FindingV {
    href: String,
    resource: String,
    adapter: String,
    what: String,
}

fn findings_of(resources: &[ResourceRecord]) -> Vec<FindingV> {
    let mut found = Vec::new();
    for r in resources {
        for p in &r.adapters {
            let drift = p.foreign_holder.as_ref().map(|w| format!("drift: {} holds it on the target", shown(w, 64)));
            let differs = (p.sync.state == SyncState::Differs).then(|| {
                format!("differs from the register: {}", shown(p.sync.reason.as_deref().unwrap_or_default(), 200))
            });
            found.extend(drift.into_iter().chain(differs).map(|what| FindingV {
                href: format!("/resources/{}", enc(&r.id)),
                resource: shown(&r.id, 64),
                adapter: shown(&p.capability, 63),
                what,
            }));
        }
    }
    found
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
        drift: r.adapters.iter().any(|a| a.foreign_holder.is_some()),
        differs: r.differs(),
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

/// What a hand-over ends and what it leaves (SPEC 10.2).
fn hand_over_confirm(name: &str, holder: &str, sharees: &[String], warning: &str) -> String {
    let names: Vec<String> = sharees.iter().map(|l| shown(l, 64)).collect();
    let lose =
        if names.is_empty() { String::new() } else { format!(" The sharees lose their share: {}.", names.join(", ")) };
    format!(
        "Hand over {}?{warning} The desktop under {}'s own login ends. A desktop under a shared account of the \
         reservation stays, and the new holder connects into it.{lose}",
        shown(name, 100),
        shown(holder, 64)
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
    let in_use = r.adapters.iter().any(|a| a.in_use == Some(true));
    let warning = if in_use { " It is in use on the target." } else { "" };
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
                    format!("Release {}?{warning}", shown(&r.name, 100))
                } else {
                    format!(
                        "Release {}'s reservation of {}? They will see that it was ended.{warning}",
                        shown(&x.holder, 64),
                        shown(&r.name, 100)
                    )
                },
                hand_over_confirm: in_use.then(|| hand_over_confirm(&r.name, &x.holder, &x.shared_with, warning)),
            }
        })
        .collect();
    let full = r.reservations.len() >= r.capacity as usize;
    let can_reserve = r.retired.is_none()
        && !r.mine
        && !full
        && (admin_here || actor.groups.iter().any(|g| r.reserve_groups.contains(g)));
    let panels: Vec<PanelV> =
        r.adapters.iter().map(|p| panel_v(p, &api, admin_here, !full && r.retired.is_none())).collect();
    let page = ResourcePage {
        site,
        panels,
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

fn admin_page(
    site: Site,
    login: &str,
    tokens: &[crate::api::TokenOut],
    adapters: &[AdapterOut],
    resources: &[ResourceRecord],
) -> UiAnswer {
    let adapters = adapters
        .iter()
        .map(|a| AdapterV {
            name: shown(&a.name, 63),
            broken: a.broken.as_deref().map(|b| shown(b, 400)),
            log: a.log.as_deref().map(|l| shown(l, 4000)),
        })
        .collect();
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
        &AdminPage {
            site,
            refresh: "/admin".to_owned(),
            person_scope: format!("person:{login}"),
            tokens,
            adapters,
            findings: findings_of(resources),
        },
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
                "drift" => Some(StateFilter::Drift),
                "differs" => Some(StateFilter::Differs),
                _ => {
                    return message(
                        site(false),
                        StatusCode::BAD_REQUEST,
                        "Not possible",
                        "state is free, held, mine, retired, drift or differs",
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
            Ok(Reply::Tokens { tokens }) => {
                // The adapters are the server's administrators' to see to.
                let adapters = match admin.then(|| run(Request::Adapters)) {
                    Some(Ok(Reply::Adapters { adapters })) => adapters,
                    _ => Vec::new(),
                };
                let list = |state| match (!adapters.is_empty())
                    .then(|| run(Request::List(ListFilter { state, ..ListFilter::default() })))
                {
                    Some(Ok(Reply::Resources { resources })) => resources,
                    _ => Vec::new(),
                };
                let mut resources = list(None);
                // A retired resource that differs is not in the unfiltered list. That it differs is shown; its drift is
                // not, which is not decided.
                for mut r in list(Some(StateFilter::Differs)) {
                    if resources.iter().all(|listed| listed.id != r.id) {
                        r.adapters.iter_mut().for_each(|p| p.foreign_holder = None);
                        resources.push(r);
                    }
                }
                resources.sort_by(|a, b| a.id.cmp(&b.id));
                admin_page(site(true), &actor.login, &tokens, &adapters, &resources)
            }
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
