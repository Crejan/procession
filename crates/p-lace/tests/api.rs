//! The HTTP API in process: the router is called with requests and an entrance attached, as the accept loops attach it.
//! (Binding a TCP port is not possible where these run; the Unix socket is tested in `socket.rs`.)

mod guard;

use guard::HANG_GUARD;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use axum::body::Body;
use axum::extract::Extension;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use jiff::Timestamp;
use p_lace::config::ServerConfig;
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::model::Person;
use p_lace::server::{AppState, Entrance, router};
use p_lace::token::{Scope, generate};
use p_lace::{Core, MemStore, Policy, Store};
use serde_json::{Value, json};
use tower::ServiceExt;

const NOW: i64 = 1_800_000_000;

/// Logins outside the login grammar `[a-z_][a-z0-9_-]{0,31}`; uid 5000 + i is the local account `BAD_LOGINS[i]`.
const BAD_LOGINS: [&str; 14] = [
    "x;reboot",
    "$(id)",
    "-x",
    "a b",
    "j\u{f6}rg",
    "",
    ".",
    "..",
    "Alice",
    "a@b",
    "a.b",
    "1a",
    "a:b",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
];

struct Fake;
impl LocalAccounts for Fake {
    fn login(&self, uid: u32) -> Option<String> {
        match uid {
            0 => Some("root".into()),
            1000 => Some("alice".into()),
            2000 => Some("carol".into()),
            5000..5014 => Some(BAD_LOGINS[(uid - 5000) as usize].into()),
            _ => None,
        }
    }
    fn groups(&self, login: &str, _gid: u32) -> Result<Vec<String>, std::io::Error> {
        match login {
            "alice" => Ok(vec!["users".into()]),
            "carol" => Err(std::io::Error::other("directory down")),
            _ => Ok(vec![]),
        }
    }
}

struct Api {
    state: Arc<AppState<MemStore>>,
    clock: Arc<AtomicI64>,
}

struct Reply {
    status: StatusCode,
    headers: axum::http::HeaderMap,
    body: Value,
}

fn tcp(ip: &str) -> Entrance {
    Entrance::Tcp(ip.parse::<IpAddr>().unwrap())
}
const PROXY: &str = "127.0.0.1";
const DIRECT: &str = "10.0.0.5";

impl Api {
    fn new() -> Api {
        let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
        let clock = Arc::new(AtomicI64::new(NOW));
        let c2 = Arc::clone(&clock);
        let state = AppState::new(
            Core::new(MemStore::new(), policy),
            ProxyTrust::new(&ServerConfig::default()).unwrap(),
            Box::new(Fake),
            Box::new(move || Timestamp::from_second(c2.load(Ordering::SeqCst)).unwrap()),
        );
        Api { state: Arc::new(state), clock }
    }

    fn advance(&self, secs: i64) {
        self.clock.fetch_add(secs, Ordering::SeqCst);
    }

    async fn raw(&self, en: Entrance, method: &str, path: &str, headers: &[(&str, &str)], body: Option<&str>) -> Reply {
        let mut b = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        let req = b.body(Body::from(body.unwrap_or("").to_owned())).unwrap();
        let resp = router(Arc::clone(&self.state)).layer(Extension(en)).oneshot(req).await.unwrap();
        let (parts, body) = resp.into_parts();
        let bytes = body.collect().await.unwrap().to_bytes();
        let body = if bytes.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into_owned()))
        };
        Reply { status: parts.status, headers: parts.headers, body }
    }

    /// A request through the proxy as `login` in `groups`.
    async fn as_(&self, login: &str, groups: &str, method: &str, path: &str, body: Option<Value>) -> Reply {
        let mut h = vec![("Remote-User", login), ("Remote-Groups", groups)];
        if method != "GET" {
            h.push(("Content-Type", "application/json"));
        }
        self.raw(tcp(PROXY), method, path, &h, body.map(|b| b.to_string()).as_deref()).await
    }

    async fn boss(&self, method: &str, path: &str, body: Option<Value>) -> Reply {
        self.as_("boss", "site-admins", method, path, body).await
    }

    /// With a bearer token, from a direct peer.
    async fn token(&self, secret: &str, method: &str, path: &str, body: Option<Value>) -> Reply {
        let auth = format!("Bearer {secret}");
        let mut h = vec![("Authorization", auth.as_str())];
        if method != "GET" {
            h.push(("Content-Type", "application/json"));
        }
        self.raw(tcp(DIRECT), method, path, &h, body.map(|b| b.to_string()).as_deref()).await
    }

    /// A world with ws01 and persons alice, bob, carol (users) and dave (other) seen.
    async fn with_ws01(cap: u32) -> Api {
        let api = Api::new();
        let r = api.boss("POST", "/api/v1/resources", Some(json!({"id": "ws01", "kind": "workstation", "name": "Workstation 01", "reserve_groups": ["users"], "capacity": cap, "capabilities": {"notice": {"mode": "enforce"}}}))).await;
        assert_eq!(r.status, StatusCode::CREATED, "{:?}", r.body);
        for (l, g) in [("alice", "users"), ("bob", "users"), ("carol", "users"), ("dave", "other")] {
            assert_eq!(api.as_(l, g, "GET", "/api/v1/me", None).await.status, StatusCode::OK);
        }
        api
    }
}

const V1: &str = "/api/v1";

fn code(r: &Reply) -> &str {
    r.body["error"]["code"].as_str().unwrap_or("")
}

// --- the routes ----------------------------------------------------------------------------------------------------

#[tokio::test]
async fn reserve_show_extend_share_hand_over_release_through_the_routes() {
    let api = Api::with_ws01(1).await;
    let r = api
        .as_(
            "alice",
            "users",
            "POST",
            "/api/v1/resources/ws01/reservations",
            Some(json!({"purpose": "latency tests", "until": "2027-01-15T10:00:00Z"})),
        )
        .await;
    assert_eq!(
        (r.status, r.body["type"].clone(), r.body["schema_version"].clone()),
        (StatusCode::CREATED, json!("reservation"), json!(1))
    );
    assert_eq!(
        (r.body["holder"].clone(), r.body["purpose"].clone(), r.body["until"].clone()),
        (json!("alice"), json!("latency tests"), json!("2027-01-15T10:00:00Z"))
    );
    let rid = r.body["id"].as_str().unwrap().to_owned();
    let show = api.as_("bob", "users", "GET", "/api/v1/resources/ws01", None).await;
    assert_eq!(
        (show.status, show.body["state"].clone(), show.body["reservations"][0]["id"].clone()),
        (StatusCode::OK, json!("held"), json!(rid))
    );
    let list = api.as_("bob", "users", "GET", "/api/v1/resources?state=held&kind=workstation", None).await;
    assert_eq!(list.body["resources"][0]["id"], json!("ws01"));
    assert_eq!(api.as_("bob", "users", "GET", "/api/v1/resources?state=free", None).await.body["resources"], json!([]));
    let p = format!("{V1}/reservations/{rid}");
    let ext = api.as_("alice", "users", "PATCH", &p, Some(json!({"until": null}))).await;
    assert_eq!((ext.status, ext.body["until"].clone()), (StatusCode::OK, Value::Null));
    let sh = api.as_("alice", "users", "PATCH", &p, Some(json!({"share": ["bob"]}))).await;
    assert_eq!(sh.body["shared_with"], json!(["bob"]));
    let un = api.as_("alice", "users", "PATCH", &p, Some(json!({"unshare": ["bob"]}))).await;
    assert_eq!(un.body["shared_with"], json!([]));
    let ho = api.as_("alice", "users", "PATCH", &p, Some(json!({"hand_over": "bob"}))).await;
    assert_eq!((ho.status, ho.body["holder"].clone()), (StatusCode::OK, json!("bob")));
    assert_eq!(api.as_("alice", "users", "DELETE", &p, Some(json!({}))).await.status, StatusCode::FORBIDDEN);
    let rel = api.as_("bob", "users", "DELETE", &p, Some(json!({}))).await;
    assert_eq!(
        (rel.status, rel.body["type"].clone(), rel.body["reason"].clone()),
        (StatusCode::OK, json!("released"), json!("holder"))
    );
    assert_eq!(api.as_("bob", "users", "DELETE", &p, Some(json!({}))).await.status, StatusCode::NOT_FOUND);
    let h = api.as_("bob", "users", "GET", "/api/v1/resources/ws01/history?limit=3", None).await;
    assert_eq!(
        (h.status, h.body["type"].clone(), h.body["events"].as_array().unwrap().len()),
        (StatusCode::OK, json!("history"), 3)
    );
    let before = h.body["next_before"].as_u64().unwrap();
    let h2 =
        api.as_("bob", "users", "GET", &format!("{V1}/resources/ws01/history?limit=50&before={before}"), None).await;
    assert!(h2.body["events"].as_array().unwrap().iter().all(|e| e["seq"].as_u64().unwrap() < before));
    assert_eq!(h2.body["next_before"], Value::Null);
}

#[tokio::test]
async fn note_adopt_busy_notice_resources_import_version_me_adapters() {
    let api = Api::with_ws01(1).await;
    let n = api.as_("alice", "users", "PUT", "/api/v1/resources/ws01/note", Some(json!({"note": "new driver"}))).await;
    assert_eq!(n.status, StatusCode::OK);
    assert_eq!(api.as_("bob", "users", "GET", "/api/v1/resources/ws01", None).await.body["note"], json!("new driver"));
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/resources/ws01/adopt", Some(json!({"login": "seat"}))).await.status,
        StatusCode::FORBIDDEN
    );
    let a =
        api.boss("POST", "/api/v1/resources/ws01/adopt", Some(json!({"login": "seatuser", "purpose": "found"}))).await;
    assert_eq!((a.status, a.body["holder"].clone()), (StatusCode::CREATED, json!("seatuser")));
    let b = api.as_("bob", "users", "GET", "/api/v1/resources/ws01/busy", None).await;
    assert_eq!(
        (b.body["type"].clone(), b.body["code"].clone(), b.body["resources"][0]["held"].clone()),
        (json!("busy"), json!(3), json!(true))
    );
    let b = api.as_("bob", "users", "GET", "/api/v1/busy?resource=ws01&resource=nope", None).await;
    assert_eq!(b.status, StatusCode::NOT_FOUND);
    let n = api.as_("bob", "users", "GET", "/api/v1/resources/ws01/notice", None).await;
    assert_eq!(
        (n.body["type"].clone(), n.body["mode"].clone(), n.body["holders"][0]["login"].clone()),
        (json!("notice"), json!("enforce"), json!("seatuser"))
    );
    // resources of the ui
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/resources", Some(json!({"id": "x", "kind": "k"}))).await.status,
        StatusCode::FORBIDDEN
    );
    let c = api
        .boss(
            "POST",
            "/api/v1/resources",
            Some(json!({"id": "drill1", "kind": "tool", "reserve_groups": ["workshop"]})),
        )
        .await;
    assert_eq!(c.status, StatusCode::CREATED);
    assert_eq!(
        api.boss("POST", "/api/v1/resources", Some(json!({"id": "drill1", "kind": "tool"}))).await.status,
        StatusCode::BAD_REQUEST
    );
    let p = api
        .boss(
            "PATCH",
            "/api/v1/resources/drill1",
            Some(json!({"name": "Drill", "set_labels": {"room": "w1"}, "capacity": 2})),
        )
        .await;
    assert_eq!(
        (p.status, p.body["name"].clone(), p.body["capacity"].clone(), p.body["labels"]["room"].clone()),
        (StatusCode::OK, json!("Drill"), json!(2), json!("w1"))
    );
    let put = api
        .boss("PUT", "/api/v1/resources/drill1", Some(json!({"id": "drill1", "kind": "tool", "name": "Drill 2"})))
        .await;
    assert_eq!(put.body["name"], json!("Drill 2"));
    assert_eq!(
        api.boss("PUT", "/api/v1/resources/drill1", Some(json!({"id": "other", "kind": "tool"}))).await.status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(api.boss("DELETE", "/api/v1/resources/drill1", Some(json!({}))).await.body["state"], json!("retired"));
    assert_eq!(
        api.boss("PATCH", "/api/v1/resources/drill1", Some(json!({"retired": false}))).await.body["state"],
        json!("free")
    );
    assert_eq!(
        api.boss("PATCH", "/api/v1/resources/drill1", Some(json!({"retired": true}))).await.status,
        StatusCode::BAD_REQUEST
    );
    // import
    let file =
        json!({"schema_version": 1, "source": "provisioning", "resources": [{"id": "a", "kind": "k"}]}).to_string();
    let ck = api
        .raw(
            tcp(PROXY),
            "PUT",
            "/api/v1/import/provisioning?check=true",
            &[("Remote-User", "boss"), ("Remote-Groups", "site-admins"), ("Content-Type", "application/json")],
            Some(&file),
        )
        .await;
    assert_eq!(
        (ck.status, ck.body["type"].clone(), ck.body["created"].clone()),
        (StatusCode::OK, json!("plan"), json!(["a"]))
    );
    assert_eq!(
        api.boss("GET", "/api/v1/resources/a", None).await.status,
        StatusCode::NOT_FOUND,
        "check applied nothing"
    );
    let ap = api
        .raw(
            tcp(PROXY),
            "PUT",
            "/api/v1/import/provisioning",
            &[("Remote-User", "boss"), ("Remote-Groups", "site-admins"), ("Content-Type", "application/json")],
            Some(&file),
        )
        .await;
    assert_eq!(ap.status, StatusCode::OK);
    let wrong = api
        .raw(
            tcp(PROXY),
            "PUT",
            "/api/v1/import/other",
            &[("Remote-User", "boss"), ("Remote-Groups", "site-admins"), ("Content-Type", "application/json")],
            Some(&file),
        )
        .await;
    assert_eq!(wrong.status, StatusCode::BAD_REQUEST);
    // the rest
    let v = api.as_("alice", "users", "GET", "/api/v1/version", None).await;
    assert_eq!((v.body["type"].clone(), v.body["api"].clone()), (json!("version"), json!(1)));
    let me = api.boss("GET", "/api/v1/me", None).await;
    assert_eq!(
        (me.body["login"].clone(), me.body["admin"].clone(), me.body["groups"].clone()),
        (json!("boss"), json!(true), json!(["site-admins"]))
    );
    assert_eq!(api.as_("alice", "users", "GET", "/api/v1/adapters", None).await.body["adapters"], json!([]));
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/resources/ws01/actions/dcv/connect", Some(json!({}))).await.status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(api.as_("alice", "users", "GET", "/api/v1/nonsense", None).await.status, StatusCode::NOT_FOUND);
    assert_eq!(api.as_("alice", "users", "GET", "/other", None).await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn refusals_map_to_statuses_and_the_closed_codes() {
    let api = Api::with_ws01(1).await;
    let reserve = |who: &'static str, g: &'static str| {
        let api = &api;
        async move { api.as_(who, g, "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await }
    };
    assert_eq!(reserve("alice", "users").await.status, StatusCode::CREATED);
    for (who, g, status, c) in
        [("bob", "users", 409, "held"), ("alice", "users", 409, "held"), ("dave", "other", 403, "not-allowed")]
    {
        let r = reserve(who, g).await;
        assert_eq!((r.status.as_u16(), code(&r)), (status, c), "{who}");
        assert_eq!(r.body["type"], json!("error"));
        assert_eq!(r.body["schema_version"], json!(1));
    }
    let r = api.as_("bob", "users", "POST", "/api/v1/resources/nope/reservations", Some(json!({}))).await;
    assert_eq!((r.status.as_u16(), code(&r)), (404, "unknown-resource"));
    let r = api
        .as_(
            "bob",
            "users",
            "POST",
            "/api/v1/resources/ws01/reservations",
            Some(json!({"until": "2020-01-01T00:00:00Z"})),
        )
        .await;
    assert_eq!((r.status.as_u16(), code(&r)), (400, "invalid"));
    api.boss("DELETE", "/api/v1/resources/ws01", Some(json!({}))).await;
    let r = api.as_("bob", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    assert_eq!((r.status.as_u16(), code(&r)), (409, "retired"));
    let r = api
        .as_(
            "bob",
            "users",
            "PATCH",
            &format!("{V1}/reservations/00000000-0000-7000-8000-000000000000"),
            Some(json!({"until": null})),
        )
        .await;
    assert_eq!((r.status.as_u16(), code(&r)), (404, "unknown-reservation"));
    let r =
        api.as_("bob", "users", "PATCH", &format!("{V1}/reservations/not-a-uuid"), Some(json!({"until": null}))).await;
    assert_eq!((r.status.as_u16(), code(&r)), (404, "unknown-reservation"));
}

#[tokio::test]
async fn a_full_resource_is_conflict_full() {
    let api = Api::with_ws01(2).await;
    for who in ["alice", "bob"] {
        assert_eq!(
            api.as_(who, "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await.status,
            StatusCode::CREATED
        );
    }
    let r = api.as_("carol", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    assert_eq!((r.status.as_u16(), code(&r)), (409, "full"));
}

// --- bodies --------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn bodies_are_read_strictly() {
    let api = Api::with_ws01(1).await;
    let post = |body: &'static str| {
        let api = &api;
        async move {
            api.raw(
                tcp(PROXY),
                "POST",
                "/api/v1/resources/ws01/reservations",
                &[("Remote-User", "alice"), ("Remote-Groups", "users"), ("Content-Type", "application/json")],
                Some(body),
            )
            .await
        }
    };
    for bad in [
        r#"{"purpose": "a", "purpose": "b"}"#, // repeated key
        r#"{"purpose": "a", "surprise": 1}"#,  // unknown member
        r#"{"purpose": 1}"#,                   // wrong type
        r#"{"until": "tomorrow"}"#,            // not a time
        r#"{"purpose": "x\u0085y"}"#,          // a C1 control character
        r#"{"purpose": "x\u202ey"}"#,          // a bidirectional mark
        r#"{"purpose": "a"} trailing"#,
        "not json",
        r#"{"login": "x"}"#, // login is for host tokens
        r#"{"groups": ["a"]}"#,
    ] {
        let r = post(bad).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{bad}: {:?}", r.body);
        assert_eq!(code(&r), "invalid");
    }
    assert_eq!(post("").await.status, StatusCode::CREATED, "an empty body is an empty object");
    let big = "x".repeat(70 * 1024);
    let r = api
        .raw(
            tcp(PROXY),
            "POST",
            "/api/v1/resources/ws01/reservations",
            &[("Remote-User", "bob"), ("Remote-Groups", "users"), ("Content-Type", "application/json")],
            Some(&big),
        )
        .await;
    assert_eq!(r.status, StatusCode::PAYLOAD_TOO_LARGE);
    for patch in [
        json!({}),
        json!({"until": null, "share": []}),
        json!({"nonsense": 1}),
        json!({"share": "bob"}),
        json!({"until": 5}),
        json!([1]),
    ] {
        let rid = api.as_("alice", "users", "GET", "/api/v1/resources/ws01", None).await.body["reservations"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let r = api.as_("alice", "users", "PATCH", &format!("{V1}/reservations/{rid}"), Some(patch.clone())).await;
        assert_eq!(r.status, StatusCode::BAD_REQUEST, "{patch}");
    }
    // query strings: unknown or repeated parameters are refused
    for q in [
        "/api/v1/resources?bogus=1",
        "/api/v1/resources?kind=a&kind=b",
        "/api/v1/resources?state=weird",
        "/api/v1/resources?label=novalue",
        "/api/v1/resources/ws01/history?limit=x",
    ] {
        assert_eq!(api.as_("alice", "users", "GET", q, None).await.status, StatusCode::BAD_REQUEST, "{q}");
    }
}

#[tokio::test]
async fn an_import_body_may_be_large_but_not_larger_than_the_import_limit() {
    let api = Api::new();
    let resources: Vec<Value> = (0..2000)
        .map(|i| json!({"id": format!("r{i}"), "kind": "k", "attributes": {"note": "x".repeat(200)}}))
        .collect();
    let file = json!({"schema_version": 1, "source": "p", "resources": resources}).to_string();
    assert!(file.len() > 64 * 1024);
    let r = api
        .raw(
            tcp(PROXY),
            "PUT",
            "/api/v1/import/p",
            &[("Remote-User", "boss"), ("Remote-Groups", "site-admins"), ("Content-Type", "application/json")],
            Some(&file),
        )
        .await;
    assert_eq!((r.status, r.body["created"].as_array().map(Vec::len)), (StatusCode::OK, Some(2000)), "{:?}", r.body);
}

// --- cross-site requests -------------------------------------------------------------------------------------------

#[tokio::test]
async fn anything_that_changes_needs_a_json_content_type() {
    let api = Api::with_ws01(1).await;
    let who = [("Remote-User", "alice"), ("Remote-Groups", "users")];
    for ct in [
        None,
        Some("text/plain"),
        Some("application/x-www-form-urlencoded"),
        Some("multipart/form-data"),
        Some("application/jsonx"),
    ] {
        let mut h = who.to_vec();
        if let Some(ct) = ct {
            h.push(("Content-Type", ct));
        }
        let r = api.raw(tcp(PROXY), "POST", "/api/v1/resources/ws01/reservations", &h, Some("{}")).await;
        assert_eq!((r.status, code(&r)), (StatusCode::UNSUPPORTED_MEDIA_TYPE, "invalid"), "{ct:?}");
        for m in ["DELETE", "PUT", "PATCH"] {
            let r = api.raw(tcp(PROXY), m, "/api/v1/resources/ws01/note", &h, Some("{}")).await;
            assert_eq!(r.status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{m} {ct:?}");
        }
    }
    let mut h = who.to_vec();
    h.push(("Content-Type", "Application/JSON; charset=utf-8"));
    assert_eq!(
        api.raw(tcp(PROXY), "POST", "/api/v1/resources/ws01/reservations", &h, Some("{}")).await.status,
        StatusCode::CREATED
    );
    // and nothing was done by the refused ones
    assert_eq!(
        api.as_("bob", "users", "GET", "/api/v1/resources/ws01", None).await.body["reservations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

// --- identity ------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn no_identity_is_401_and_identity_from_another_peer_is_400() {
    let api = Api::with_ws01(1).await;
    let r = api.raw(tcp(PROXY), "GET", "/api/v1/resources", &[], None).await;
    assert_eq!((r.status, code(&r)), (StatusCode::UNAUTHORIZED, "unauthenticated"));
    assert_eq!(r.headers.get("www-authenticate").unwrap(), "Bearer");
    let r = api.raw(tcp(DIRECT), "GET", "/api/v1/resources", &[], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    for peer in [DIRECT, "192.168.1.1", "::2", "2001:db8::1"] {
        let r = api
            .raw(
                tcp(peer),
                "GET",
                "/api/v1/resources",
                &[("Remote-User", "root"), ("Remote-Groups", "site-admins")],
                None,
            )
            .await;
        assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"), "{peer}");
    }
    // forwarded-for is never read
    let r = api
        .raw(
            tcp(DIRECT),
            "GET",
            "/api/v1/resources",
            &[("X-Forwarded-For", "127.0.0.1"), ("Remote-User", "root")],
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = api.raw(tcp(DIRECT), "GET", "/api/v1/resources", &[("X-Forwarded-For", "127.0.0.1")], None).await;
    assert_eq!(r.status, StatusCode::UNAUTHORIZED);
    for peer in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        assert_eq!(
            api.raw(tcp(peer), "GET", "/api/v1/me", &[("Remote-User", "alice")], None).await.status,
            StatusCode::OK,
            "{peer}"
        );
    }
}

#[tokio::test]
async fn malformed_identity_headers_are_400() {
    let api = Api::with_ws01(1).await;
    for h in [
        vec![("Remote-User", "alice"), ("Remote-User", "bob")],
        vec![("Remote-User", "a b")],
        vec![("Remote-User", "alice"), ("Remote-Name", "x\u{202e}y")],
    ] {
        let r = api.raw(tcp(PROXY), "GET", "/api/v1/me", &h, None).await;
        assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"), "{h:?}");
    }
    // a header value that is not UTF-8
    let mut b = Request::builder().method("GET").uri("/api/v1/me");
    b = b.header("Remote-User", axum::http::HeaderValue::from_bytes(&[b'a', 0xff, b'b']).unwrap());
    let resp = router(Arc::clone(&api.state))
        .layer(Extension(tcp(PROXY)))
        .oneshot(b.body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn the_groups_are_taken_at_each_request() {
    let api = Api::with_ws01(1).await;
    let reserve = |g: &'static str| {
        let api = &api;
        async move { api.as_("erin", g, "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await }
    };
    assert_eq!(reserve("other").await.status, StatusCode::FORBIDDEN);
    assert_eq!(reserve("users").await.status, StatusCode::CREATED);
    api.as_(
        "erin",
        "users",
        "DELETE",
        &format!(
            "{V1}/reservations/{}",
            api.as_("erin", "users", "GET", "/api/v1/resources/ws01", None).await.body["reservations"][0]["id"]
                .as_str()
                .unwrap()
        ),
        Some(json!({})),
    )
    .await;
    assert_eq!(reserve("").await.status, StatusCode::FORBIDDEN, "a login with no groups is a person in no group");
}

#[tokio::test]
async fn a_login_that_does_not_fit_is_refused_at_every_entrance() {
    let api = Api::with_ws01(1).await;
    let host = make_token(&api, "host:ws01").await;
    let rid =
        api.as_("alice", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await.body["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let p = format!("{V1}/reservations/{rid}");
    for (uid, bad) in (5000..).zip(BAD_LOGINS) {
        // identity entrances answer as for any identity they cannot take
        let r = api.raw(tcp(PROXY), "GET", "/api/v1/me", &[("Remote-User", bad)], None).await;
        assert_eq!(
            r.status,
            if bad.is_empty() { StatusCode::UNAUTHORIZED } else { StatusCode::BAD_REQUEST },
            "proxy {bad:?}"
        );
        let r = api.raw(Entrance::Unix { uid, gid: 100 }, "GET", "/api/v1/me", &[], None).await;
        assert_eq!((r.status, code(&r)), (StatusCode::FORBIDDEN, "not-allowed"), "socket {bad:?}");
        // a named login is invalid input
        for r in [
            api.token(
                &host,
                "POST",
                "/api/v1/resources/ws01/reservations",
                Some(json!({"login": bad, "groups": ["users"]})),
            )
            .await,
            api.as_("alice", "users", "PATCH", &p, Some(json!({"share": [bad]}))).await,
            api.as_("alice", "users", "PATCH", &p, Some(json!({"unshare": [bad]}))).await,
            api.as_("alice", "users", "PATCH", &p, Some(json!({"hand_over": bad}))).await,
            api.boss("POST", "/api/v1/resources/ws01/adopt", Some(json!({"login": bad}))).await,
        ] {
            assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"), "{bad:?}: {:?}", r.body);
        }
    }
    // a row stored before the rule can no longer act through its person token
    let (secret, mut rec) =
        generate(Scope::Person { login: "alice".into() }, "alice", Timestamp::from_second(NOW).unwrap(), None).unwrap();
    rec.scope = Scope::Person { login: "x;reboot".into() };
    let old = Person {
        login: "x;reboot".into(),
        name: String::new(),
        mail: String::new(),
        groups: vec!["users".into()],
        groups_at: None,
        last_seen: Timestamp::from_second(NOW).unwrap(),
    };
    api.state
        .core
        .store()
        .transaction(|tx| {
            tx.put_person(old)?;
            tx.put_token(rec)
        })
        .unwrap();
    assert_eq!(api.token(&secret, "GET", "/api/v1/me", None).await.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn an_old_sharee_that_does_not_fit_is_removed_by_name_and_cannot_be_added() {
    let api = Api::with_ws01(1).await;
    let rid =
        api.as_("alice", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await.body["id"]
            .as_str()
            .unwrap()
            .to_owned();
    let p = format!("{V1}/reservations/{rid}");
    // sharees stored before the login rule
    api.state
        .core
        .store()
        .transaction(|tx| {
            let mut r = tx.reservations_of("ws01")?.remove(0);
            r.shared_with = vec!["x;reboot".into(), "bob".into(), "..".into(), "Eve@corp".into(), "e.ve".into()];
            tx.put_reservation(r)
        })
        .unwrap();
    for old in ["x;reboot", "..", "Eve@corp", "e.ve"] {
        let r = api.as_("alice", "users", "PATCH", &p, Some(json!({"share": [old]}))).await;
        assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"), "share {old:?}");
    }
    let r =
        api.as_("alice", "users", "PATCH", &p, Some(json!({"unshare": ["x;reboot", "..", "Eve@corp", "e.ve"]}))).await;
    assert_eq!((r.status, r.body["shared_with"].clone()), (StatusCode::OK, json!(["bob"])), "{:?}", r.body);
    // once gone, it is a login that does not fit like any other
    let r = api.as_("alice", "users", "PATCH", &p, Some(json!({"unshare": ["x;reboot"]}))).await;
    assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"));
}

// --- the local socket ------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_socket_identity_is_the_kernels_and_takes_no_other_credential() {
    let api = Api::with_ws01(1).await;
    let unix = |uid| Entrance::Unix { uid, gid: 100 };
    let me = api.raw(unix(1000), "GET", "/api/v1/me", &[], None).await;
    assert_eq!(
        (me.status, me.body["login"].clone(), me.body["groups"].clone(), me.body["admin"].clone()),
        (StatusCode::OK, json!("alice"), json!(["users"]), json!(false))
    );
    let root = api.raw(unix(0), "GET", "/api/v1/me", &[], None).await;
    assert_eq!((root.body["login"].clone(), root.body["admin"].clone()), (json!("root"), json!(true)));
    // headers and tokens are credentials of other entrances
    let r = api.raw(unix(1000), "GET", "/api/v1/me", &[("Remote-User", "root")], None).await;
    assert_eq!((r.status, code(&r)), (StatusCode::BAD_REQUEST, "invalid"));
    let r = api.raw(unix(1000), "GET", "/api/v1/me", &[("Authorization", "Bearer place_x")], None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    assert_eq!(api.raw(unix(4242), "GET", "/api/v1/me", &[], None).await.status, StatusCode::FORBIDDEN, "no login");
    let r = api.raw(unix(2000), "GET", "/api/v1/me", &[], None).await;
    assert_eq!(
        (r.status, code(&r)),
        (StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
        "a group lookup that fails is not 'no groups'"
    );
    // a person from the socket is known to the register (and asserts groups, like the proxy)
    let r = api
        .raw(
            unix(1000),
            "POST",
            "/api/v1/resources/ws01/reservations",
            &[("Content-Type", "application/json")],
            Some("{}"),
        )
        .await;
    assert_eq!(r.status, StatusCode::CREATED);
    let r = api
        .raw(
            unix(0),
            "DELETE",
            &format!("{V1}/reservations/{}", r.body["id"].as_str().unwrap()),
            &[("Content-Type", "application/json")],
            Some("{}"),
        )
        .await;
    assert_eq!((r.status, r.body["reason"].clone()), (StatusCode::OK, json!("admin")), "root is an administrator");
}

// --- tokens --------------------------------------------------------------------------------------------------------

async fn make_token(api: &Api, scope: &str) -> String {
    let r = api.boss("POST", "/api/v1/tokens", Some(json!({"scope": scope}))).await;
    assert_eq!((r.status, r.body["type"].clone()), (StatusCode::CREATED, json!("token")), "{scope}: {:?}", r.body);
    r.body["secret"].as_str().unwrap().to_owned()
}

#[tokio::test]
async fn token_routes_and_who_may_use_them() {
    let api = Api::with_ws01(1).await;
    let secret = make_token(&api, "read").await;
    assert!(secret.starts_with("place_"));
    let list = api.boss("GET", "/api/v1/tokens", None).await;
    assert_eq!(list.body["tokens"].as_array().unwrap().len(), 1);
    assert!(!list.body.to_string().contains(&secret), "the secret is never listed");
    let id = list.body["tokens"][0]["id"].as_str().unwrap().to_owned();
    // a person makes their own person token, not a read token
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/tokens", Some(json!({"scope": "read"}))).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/tokens", Some(json!({"scope": "person:bob"}))).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api.as_("alice", "users", "POST", "/api/v1/tokens", Some(json!({"scope": "person:alice"}))).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        api.as_("alice", "users", "GET", "/api/v1/tokens", None).await.body["tokens"].as_array().unwrap().len(),
        1,
        "only their own"
    );
    for bad in [
        json!({"scope": "nonsense"}),
        json!({"scope": "host:BAD"}),
        json!({}),
        json!({"scope": "read", "extra": 1}),
        json!({"scope": "read", "expires": "2020-01-01T00:00:00Z"}),
    ] {
        assert_eq!(
            api.boss("POST", "/api/v1/tokens", Some(bad.clone())).await.status,
            StatusCode::BAD_REQUEST,
            "{bad}"
        );
    }
    assert_eq!(
        api.as_("alice", "users", "DELETE", &format!("{V1}/tokens/{id}"), Some(json!({}))).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(api.boss("DELETE", &format!("{V1}/tokens/{id}"), Some(json!({}))).await.status, StatusCode::OK);
    assert_eq!(api.token(&secret, "GET", "/api/v1/resources", None).await.status, StatusCode::UNAUTHORIZED, "revoked");
}

#[tokio::test]
async fn a_read_token_reads_and_nothing_else() {
    let api = Api::with_ws01(1).await;
    let s = make_token(&api, "read").await;
    for p in [
        "/api/v1/resources",
        "/api/v1/resources/ws01",
        "/api/v1/resources/ws01/history",
        "/api/v1/resources/ws01/notice",
        "/api/v1/resources/ws01/busy",
        "/api/v1/busy?resource=ws01",
        "/api/v1/me",
        "/api/v1/version",
    ] {
        assert_eq!(api.token(&s, "GET", p, None).await.status, StatusCode::OK, "{p}");
    }
    for (m, p, b) in [
        ("POST", "/api/v1/resources/ws01/reservations", json!({})),
        ("PUT", "/api/v1/resources/ws01/note", json!({"note": "x"})),
        ("POST", "/api/v1/resources", json!({"id": "x", "kind": "k"})),
        ("GET", "/api/v1/tokens", json!(null)),
        ("POST", "/api/v1/tokens", json!({"scope": "read"})),
    ] {
        let r = api.token(&s, m, p, if b.is_null() { None } else { Some(b) }).await;
        assert_eq!((r.status, code(&r)), (StatusCode::FORBIDDEN, "not-allowed"), "{m} {p}");
    }
    // it is a credential of the TCP entrance only, and not together with identity headers
    assert_eq!(
        api.raw(
            tcp(PROXY),
            "GET",
            "/api/v1/resources",
            &[("Remote-User", "alice"), ("Authorization", &format!("Bearer {s}"))],
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        api.raw(
            Entrance::Unix { uid: 1000, gid: 1 },
            "GET",
            "/api/v1/me",
            &[("Authorization", &format!("Bearer {s}"))],
            None
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn a_host_token_is_for_one_resource_and_names_the_login() {
    let api = Api::with_ws01(1).await;
    api.boss(
        "POST",
        "/api/v1/resources",
        Some(json!({"id": "ws02", "kind": "workstation", "reserve_groups": ["users"], "capabilities": {"notice": {}}})),
    )
    .await;
    let s = make_token(&api, "host:ws01").await;
    assert_eq!(api.token(&s, "GET", "/api/v1/resources/ws01/notice", None).await.status, StatusCode::OK);
    assert_eq!(api.token(&s, "GET", "/api/v1/resources/ws01/busy", None).await.status, StatusCode::OK);
    for p in [
        "/api/v1/resources/ws02/notice",
        "/api/v1/resources/ws02/busy",
        "/api/v1/resources",
        "/api/v1/resources/ws01",
        "/api/v1/me",
        "/api/v1/events",
        "/api/v1/tokens",
    ] {
        let r = api.token(&s, "GET", p, None).await;
        assert_eq!((r.status, code(&r)), (StatusCode::FORBIDDEN, "not-allowed"), "{p}");
    }
    // reserve for the login the request names, with the groups it names
    let none = api.token(&s, "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    assert_eq!((none.status, code(&none)), (StatusCode::BAD_REQUEST, "invalid"), "no login named");
    let wrong_group = api
        .token(&s, "POST", "/api/v1/resources/ws01/reservations", Some(json!({"login": "dave", "groups": ["other"]})))
        .await;
    assert_eq!((wrong_group.status, code(&wrong_group)), (StatusCode::FORBIDDEN, "not-allowed"));
    let ok = api
        .token(
            &s,
            "POST",
            "/api/v1/resources/ws01/reservations",
            Some(json!({"login": "alice", "groups": ["users"], "purpose": "from the host"})),
        )
        .await;
    assert_eq!((ok.status, ok.body["holder"].clone()), (StatusCode::CREATED, json!("alice")));
    let hist = api.boss("GET", "/api/v1/resources/ws01/history", None).await;
    assert!(
        hist.body["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "reserved" && e["surface"] == "host" && e["by"] == "alice")
    );
    let other = api
        .token(&s, "POST", "/api/v1/resources/ws02/reservations", Some(json!({"login": "alice", "groups": ["users"]})))
        .await;
    assert_eq!(other.status, StatusCode::FORBIDDEN, "another resource");
    // naming administrator groups does not make it an administrator
    let rid = ok.body["id"].as_str().unwrap().to_owned();
    let evil = api
        .token(
            &s,
            "DELETE",
            &format!("{V1}/reservations/{rid}"),
            Some(json!({"login": "mallory", "groups": ["site-admins", "users"]})),
        )
        .await;
    assert_eq!((evil.status, code(&evil)), (StatusCode::FORBIDDEN, "not-allowed"), "another person's reservation");
    let own = api
        .token(&s, "DELETE", &format!("{V1}/reservations/{rid}"), Some(json!({"login": "alice", "groups": ["users"]})))
        .await;
    assert_eq!((own.status, own.body["reason"].clone()), (StatusCode::OK, json!("holder")));
    // it cannot release on another resource, and cannot do anything else
    let r2 = api.as_("bob", "users", "POST", "/api/v1/resources/ws02/reservations", Some(json!({}))).await;
    let rid2 = r2.body["id"].as_str().unwrap().to_owned();
    assert_eq!(
        api.token(
            &s,
            "DELETE",
            &format!("{V1}/reservations/{rid2}"),
            Some(json!({"login": "bob", "groups": ["users"]}))
        )
        .await
        .status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api.token(&s, "PATCH", &format!("{V1}/reservations/{rid2}"), Some(json!({"until": null}))).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api.token(&s, "POST", "/api/v1/resources/ws01/adopt", Some(json!({"login": "x"}))).await.status,
        StatusCode::FORBIDDEN
    );
    // login and groups belong to host tokens only
    let r = api
        .as_(
            "alice",
            "users",
            "POST",
            "/api/v1/resources/ws01/reservations",
            Some(json!({"login": "bob", "groups": ["users"]})),
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_person_token_is_the_person_but_never_an_administrator_and_its_groups_age() {
    let api = Api::with_ws01(1).await;
    let made =
        api.as_("alice", "users,site-admins", "POST", "/api/v1/tokens", Some(json!({"scope": "person:alice"}))).await;
    assert_eq!(made.status, StatusCode::CREATED);
    let s = made.body["secret"].as_str().unwrap().to_owned();
    let me = api.token(&s, "GET", "/api/v1/me", None).await;
    assert_eq!(
        (me.body["login"].clone(), me.body["groups"].clone(), me.body["admin"].clone()),
        (json!("alice"), json!(["users", "site-admins"]), json!(false)),
        "the groups of the last visit, but never admin"
    );
    let r = api.token(&s, "POST", "/api/v1/resources/ws01/reservations", Some(json!({"purpose": "by token"}))).await;
    assert_eq!((r.status, r.body["holder"].clone()), (StatusCode::CREATED, json!("alice")));
    let bob = api.as_("bob", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    assert_eq!(bob.status, StatusCode::CONFLICT);
    // no administrator's rights, whatever the groups: it cannot release another's, adopt, or administer resources
    let rid = r.body["id"].as_str().unwrap().to_owned();
    api.token(&s, "DELETE", &format!("{V1}/reservations/{rid}"), Some(json!({}))).await;
    api.as_("bob", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    let bobs = api.as_("bob", "users", "GET", "/api/v1/resources/ws01", None).await.body["reservations"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        api.token(&s, "DELETE", &format!("{V1}/reservations/{bobs}"), Some(json!({}))).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        api.token(&s, "POST", "/api/v1/resources/ws01/adopt", Some(json!({"login": "x"}))).await.status,
        StatusCode::FORBIDDEN
    );
    for (m, p, b) in [
        ("POST", "/api/v1/resources", Some(json!({"id": "n", "kind": "k"}))),
        ("GET", "/api/v1/tokens", None),
        ("POST", "/api/v1/tokens", Some(json!({"scope": "person:alice"}))),
        ("PUT", "/api/v1/import/p", Some(json!({"schema_version": 1, "source": "p", "resources": []}))),
    ] {
        let r = api.token(&s, m, p, b).await;
        assert_eq!((r.status, code(&r)), (StatusCode::FORBIDDEN, "not-allowed"), "{m} {p}");
    }
    // seven days later without a visit through the proxy it acts as a person in no group
    api.advance(7 * 24 * 3600 + 1);
    let me = api.token(&s, "GET", "/api/v1/me", None).await;
    assert_eq!(me.body["groups"], json!([]));
    api.as_("bob", "users", "DELETE", &format!("{V1}/reservations/{bobs}"), Some(json!({}))).await;
    let r = api.token(&s, "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await;
    assert_eq!((r.status, code(&r)), (StatusCode::FORBIDDEN, "not-allowed"), "no group, no reserve");
    // a visit refreshes it
    api.as_("alice", "users", "GET", "/api/v1/me", None).await;
    assert_eq!(
        api.token(&s, "POST", "/api/v1/resources/ws01/reservations", Some(json!({}))).await.status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn bad_tokens_are_401_and_odd_authorization_headers_400() {
    let api = Api::with_ws01(1).await;
    let s = make_token(&api, "read").await;
    for bad in ["place_", "place_00", &format!("{}0", s), &s[..s.len() - 1], "Bearer", ""] {
        let r = api.token(bad, "GET", "/api/v1/resources", None).await;
        assert_eq!((r.status, code(&r)), (StatusCode::UNAUTHORIZED, "unauthenticated"), "{bad:?}");
    }
    let r = api.raw(tcp(DIRECT), "GET", "/api/v1/resources", &[("Authorization", &format!("Basic {s}"))], None).await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    let r = api
        .raw(
            tcp(DIRECT),
            "GET",
            "/api/v1/resources",
            &[("Authorization", &format!("Bearer {s}")), ("Authorization", &format!("Bearer {s}"))],
            None,
        )
        .await;
    assert_eq!(r.status, StatusCode::BAD_REQUEST);
    // an expiry
    let e = api.boss("POST", "/api/v1/tokens", Some(json!({"scope": "read", "expires": "2027-01-15T08:01:00Z"}))).await;
    let es = e.body["secret"].as_str().unwrap().to_owned();
    assert_eq!(api.token(&es, "GET", "/api/v1/resources", None).await.status, StatusCode::OK);
    api.advance(61);
    assert_eq!(api.token(&es, "GET", "/api/v1/resources", None).await.status, StatusCode::UNAUTHORIZED);
}

// --- the notice -----------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_notice_has_an_etag_and_answers_304() {
    let api = Api::with_ws01(1).await;
    let s = make_token(&api, "host:ws01").await;
    let first = api.token(&s, "GET", "/api/v1/resources/ws01/notice", None).await;
    let etag = first.headers.get("etag").unwrap().to_str().unwrap().to_owned();
    assert!(etag.starts_with('"') && etag.ends_with('"'));
    let auth = format!("Bearer {s}");
    let same = api
        .raw(
            tcp(DIRECT),
            "GET",
            "/api/v1/resources/ws01/notice",
            &[("Authorization", &auth), ("If-None-Match", &etag)],
            None,
        )
        .await;
    assert_eq!((same.status, same.body.clone()), (StatusCode::NOT_MODIFIED, Value::Null));
    assert_eq!(same.headers.get("etag").unwrap().to_str().unwrap(), etag);
    api.as_("alice", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({"purpose": "p"}))).await;
    let changed = api
        .raw(
            tcp(DIRECT),
            "GET",
            "/api/v1/resources/ws01/notice",
            &[("Authorization", &auth), ("If-None-Match", &etag)],
            None,
        )
        .await;
    assert_eq!(changed.status, StatusCode::OK);
    assert_ne!(changed.headers.get("etag").unwrap().to_str().unwrap(), etag);
    assert_eq!(changed.body["holders"][0]["login"], json!("alice"));
    assert_eq!(
        api.token(&s, "GET", "/api/v1/resources/nope/notice", None).await.status,
        StatusCode::FORBIDDEN,
        "another resource: the scope, not existence"
    );
    api.boss("POST", "/api/v1/resources", Some(json!({"id": "plain", "kind": "tool"}))).await;
    let s2 = make_token(&api, "host:plain").await;
    assert_eq!(
        api.token(&s2, "GET", "/api/v1/resources/plain/notice", None).await.status,
        StatusCode::BAD_REQUEST,
        "no notice capability"
    );
}

// --- the event stream ------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_event_stream_sends_the_backlog_and_then_what_happens() {
    let api = Api::with_ws01(1).await;
    api.as_("alice", "users", "POST", "/api/v1/resources/ws01/reservations", Some(json!({"purpose": "p"}))).await;
    let req = Request::builder()
        .method("GET")
        .uri("/api/v1/events?since=0")
        .header("Remote-User", "bob")
        .body(Body::empty())
        .unwrap();
    let resp = router(Arc::clone(&api.state)).layer(Extension(tcp(PROXY))).oneshot(req).await.unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    assert!(resp.headers().get("content-type").unwrap().to_str().unwrap().starts_with("text/event-stream"));
    let mut body = resp.into_body();
    let mut text = String::new();
    // read until the backlog (resource created, reserved) is in
    // One guard over the whole wait: the stream's keep-alive frames would renew a limit on each.
    tokio::time::timeout(HANG_GUARD, async {
        while !text.contains("\"kind\":\"reserved\"") {
            let frame = body.frame().await.expect("the stream goes on").unwrap();
            if let Some(d) = frame.data_ref() {
                text.push_str(&String::from_utf8_lossy(d));
            }
        }
    })
    .await
    .expect("the backlog arrives");
    assert!(
        text.contains("event: change") && text.contains("id: 1") && text.contains("\"kind\":\"resource-created\""),
        "{text}"
    );
    // a later change arrives without asking again
    api.as_(
        "alice",
        "users",
        "PATCH",
        &format!(
            "{V1}/reservations/{}",
            api.as_("bob", "users", "GET", "/api/v1/resources/ws01", None).await.body["reservations"][0]["id"]
                .as_str()
                .unwrap()
        ),
        Some(json!({"share": ["bob"]})),
    )
    .await;
    // One guard over the whole wait: the stream's keep-alive frames would renew a limit on each.
    tokio::time::timeout(HANG_GUARD, async {
        while !text.contains("\"kind\":\"shared\"") {
            let frame = body.frame().await.expect("the stream goes on").unwrap();
            if let Some(d) = frame.data_ref() {
                text.push_str(&String::from_utf8_lossy(d));
            }
        }
    })
    .await
    .expect("the later change arrives");
    // a person with a read scope may listen, a host token may not
    let s = make_token(&api, "host:ws01").await;
    assert_eq!(api.token(&s, "GET", "/api/v1/events", None).await.status, StatusCode::FORBIDDEN);
}
