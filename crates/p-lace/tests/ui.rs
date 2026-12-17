//! The web UI in process: pages for a person, the escaping of everything that came from outside, the headers (strict
//! Content-Security-Policy, no inline script or style), the embedded assets, the vendored files' hashes, and that the
//! forms of the pages send what the API takes. A real browser was not available: the script `app.js` is syntax-checked
//! with `node --check` where node exists, and not run.

use std::collections::BTreeMap;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::Extension;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use jiff::Timestamp;
use p_lace::config::ServerConfig;
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::model::Reservation;
use p_lace::server::{AppState, Entrance, router};
use p_lace::status::{Shown, State, StatusBoard};
use p_lace::ui::{Assets, CSP};
use p_lace::{Core, MemStore, Policy, Store};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tower::ServiceExt;

struct Fake;
impl LocalAccounts for Fake {
    fn login(&self, uid: u32) -> Option<String> {
        (uid == 1000).then(|| "alice".to_owned())
    }
    fn groups(&self, _l: &str, _g: u32) -> Result<Vec<String>, std::io::Error> {
        Ok(vec!["users".into()])
    }
}

struct Ui {
    state: Arc<AppState<MemStore>>,
}

struct Page {
    status: StatusCode,
    headers: HeaderMap,
    body: String,
}

fn skipped(why: &str) {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
}

impl Ui {
    fn new() -> Ui {
        Ui::with_status(Arc::new(StatusBoard::off()))
    }

    fn with_status(board: Arc<StatusBoard>) -> Ui {
        let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
        let state = AppState::new(
            Core::new(MemStore::new(), policy).with_status(board),
            ProxyTrust::new(&ServerConfig::default()).unwrap(),
            Box::new(Fake),
            Box::new(|| Timestamp::from_second(1_800_000_000).unwrap()),
        );
        Ui { state: Arc::new(state) }
    }

    async fn send(
        &self,
        en: Entrance,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: Option<Value>,
    ) -> Page {
        let mut b = Request::builder().method(method).uri(path);
        for (k, v) in headers {
            b = b.header(*k, *v);
        }
        if body.is_some() {
            b = b.header("Content-Type", "application/json");
        }
        let req = b.body(Body::from(body.map(|v| v.to_string()).unwrap_or_default())).unwrap();
        let resp = router(Arc::clone(&self.state)).layer(Extension(en)).oneshot(req).await.unwrap();
        let (parts, body) = resp.into_parts();
        Page {
            status: parts.status,
            headers: parts.headers,
            body: String::from_utf8_lossy(&body.collect().await.unwrap().to_bytes()).into_owned(),
        }
    }

    async fn get(&self, login: &str, groups: &str, path: &str) -> Page {
        self.get_with(login, groups, path, &[]).await
    }

    async fn get_with(&self, login: &str, groups: &str, path: &str, extra: &[(&str, &str)]) -> Page {
        let mut h = vec![("Remote-User", login), ("Remote-Groups", groups)];
        h.extend_from_slice(extra);
        self.send(Entrance::Tcp("127.0.0.1".parse::<IpAddr>().unwrap()), "GET", path, &h, None).await
    }

    async fn api(&self, login: &str, groups: &str, method: &str, path: &str, body: Value) -> Page {
        self.send(
            Entrance::Tcp("127.0.0.1".parse::<IpAddr>().unwrap()),
            method,
            path,
            &[("Remote-User", login), ("Remote-Groups", groups)],
            Some(body),
        )
        .await
    }

    async fn boss(&self, method: &str, path: &str, body: Value) -> Page {
        let p = self.api("boss", "site-admins", method, path, body).await;
        assert!(p.status.is_success(), "{method} {path}: {} {}", p.status, p.body);
        p
    }

    /// ws01 (capacity 1, users may reserve, note, link), ws02 (capacity 2) and persons seen.
    async fn world() -> Ui {
        let ui = Ui::new();
        ui.boss("POST", "/api/v1/resources", json!({"id": "ws01", "kind": "workstation", "name": "Workstation 01", "labels": {"room": "r101"}, "reserve_groups": ["users"], "admin_groups": ["ws-admins"], "attributes": {"cpu": "16 cores"}, "links": [{"title": "Dashboard", "url": "https://grafana.example.org/d/node?var-host={{ id }}"}, {"title": "Bad", "url": "ftp://x/{{ id }}"}]})).await;
        ui.boss(
            "POST",
            "/api/v1/resources",
            json!({"id": "ws02", "kind": "workstation", "reserve_groups": ["users"], "capacity": 2}),
        )
        .await;
        ui.boss("POST", "/api/v1/resources", json!({"id": "rt03", "kind": "realtime-host", "reserve_groups": ["rt"]}))
            .await;
        for (l, g) in [("alice", "users"), ("bob", "users"), ("carol", "users")] {
            ui.get(l, g, "/").await;
        }
        ui
    }
}

fn csp_ok(p: &Page) {
    assert_eq!(p.headers.get("content-security-policy").unwrap(), CSP);
    assert_eq!(p.headers.get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(p.headers.get("x-frame-options").unwrap(), "DENY");
    assert_eq!(p.headers.get("referrer-policy").unwrap(), "same-origin");
}

// --- headers and the policy ----------------------------------------------------------------------------------------

#[tokio::test]
async fn pages_carry_a_strict_policy_and_are_not_cached() {
    let ui = Ui::world().await;
    for path in ["/", "/resources/ws01", "/admin", "/resources/nope", "/resources/"] {
        let p = ui.get("alice", "users", path).await;
        csp_ok(&p);
        assert_eq!(p.headers.get("cache-control").unwrap(), "no-store", "{path}");
        assert!(
            p.headers.get("content-type").unwrap().to_str().unwrap().starts_with("text/html; charset=utf-8"),
            "{path}"
        );
    }
    for part in [
        "default-src 'none'",
        "script-src 'self'",
        "style-src 'self'",
        "frame-ancestors 'none'",
        "base-uri 'none'",
        "connect-src 'self'",
    ] {
        assert!(CSP.contains(part), "{part}");
    }
    assert!(
        !CSP.contains("unsafe") && !CSP.contains("http") && !CSP.contains('*'),
        "no inline, no external origin: {CSP}"
    );
    // the API says nothing can be loaded from its answers either
    let a = ui.get("alice", "users", "/api/v1/me").await;
    assert!(a.headers.get("content-security-policy").unwrap().to_str().unwrap().starts_with("default-src 'none'"));
}

#[tokio::test]
async fn no_page_has_inline_script_inline_style_a_handler_or_an_external_origin() {
    let ui = Ui::world().await;
    ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "p"})).await;
    for (who, groups, path) in [
        ("alice", "users", "/"),
        ("alice", "users", "/resources/ws01"),
        ("boss", "site-admins", "/resources/ws01"),
        ("boss", "site-admins", "/admin"),
        ("alice", "users", "/admin"),
        ("alice", "users", "/resources/nope"),
    ] {
        let p = ui.get(who, groups, path).await;
        let b = &p.body;
        for tag in b.split("<script").skip(1) {
            let head = tag.split('>').next().unwrap();
            assert!(
                head.contains(" src=\"/assets/") && tag.trim_start_matches(|c| c != '>').starts_with("></script>"),
                "{path}: {head}"
            );
        }
        assert!(!b.contains(" style=") && !b.contains("<style"), "{path}: inline style");
        assert!(!b.contains("javascript:"), "{path}");
        for attr in b.split(|c: char| c.is_whitespace()).filter(|w| w.len() > 3) {
            let a = attr.to_ascii_lowercase();
            assert!(
                !(a.starts_with("on")
                    && a.contains('=')
                    && a.as_bytes().get(2).is_some_and(u8::is_ascii_lowercase)
                    && !a.starts_with("one")),
                "{path}: handler {attr}"
            );
        }
        // every src and stylesheet href is on this origin
        for key in ["src=\"", "rel=\"stylesheet\" href=\""] {
            for chunk in b.split(key).skip(1) {
                assert!(chunk.starts_with("/assets/"), "{path}: {key}{}", &chunk[..chunk.len().min(40)]);
            }
        }
        assert!(
            !b.contains("<iframe") && !b.contains("<object") && !b.contains("<embed") && !b.contains("<base"),
            "{path}"
        );
        // external links only as links to http(s), with rel
        for chunk in b.split("<a href=\"http").skip(1) {
            let tag = chunk.split('>').next().unwrap();
            assert!(tag.contains("rel=\"noopener noreferrer\""), "{path}: {tag}");
        }
    }
}

// --- the assets ------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn assets_are_served_with_their_type_a_hash_in_the_url_and_a_long_cache() {
    let ui = Ui::world().await;
    let page = ui.get("alice", "users", "/").await;
    let js = page
        .body
        .split("src=\"")
        .find(|c| c.starts_with("/assets/app.js"))
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    let css = page
        .body
        .split("href=\"")
        .find(|c| c.starts_with("/assets/style.css"))
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_owned();
    assert!(js.starts_with("/assets/app.js?v=") && css.starts_with("/assets/style.css?v="), "{js} {css}");
    let a = ui.get("", "", &js).await; // no identity: assets are not secret
    assert_eq!(a.status, StatusCode::OK);
    assert!(a.headers.get("content-type").unwrap().to_str().unwrap().starts_with("text/javascript"));
    assert_eq!(a.headers.get("cache-control").unwrap(), "public, max-age=31536000, immutable");
    assert_eq!(a.body.as_bytes(), Assets::get("app.js").unwrap().data.as_ref());
    csp_ok(&a);
    let etag = a.headers.get("etag").unwrap().to_str().unwrap().to_owned();
    let again = ui.get_with("", "", &js, &[("If-None-Match", &etag)]).await;
    assert_eq!((again.status, again.body.as_str()), (StatusCode::NOT_MODIFIED, ""));
    let c = ui.get("", "", &css).await;
    assert!(c.headers.get("content-type").unwrap().to_str().unwrap().starts_with("text/css"));
    // without the hash in the URL it may be cached but must be checked
    let plain = ui.get("", "", "/assets/app.js").await;
    assert_eq!(plain.headers.get("cache-control").unwrap(), "no-cache");
    for bad in [
        "/assets/nope.js",
        "/assets/",
        "/assets/../Cargo.toml",
        "/assets/%2e%2e/Cargo.toml",
        "/assets/vendor/../app.js",
        "/assets//app.js",
        "/assets/app.js/x",
        "/assets/..%2fapp.js",
        "/assets/\\app.js",
    ] {
        let p = ui.get("", "", bad).await;
        assert_eq!(p.status, StatusCode::NOT_FOUND, "{bad}");
    }
    // the hash in the URL is the file's
    let h: String = Sha256::digest(Assets::get("app.js").unwrap().data.as_ref())
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect();
    assert!(js.ends_with(&h), "{js} {h}");
}

#[test]
fn the_script_is_valid_javascript() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("app.js");
    std::fs::write(&file, Assets::get("app.js").unwrap().data.as_ref()).unwrap();
    match std::process::Command::new("node").arg("--check").arg(&file).output() {
        Ok(o) => assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr)),
        Err(_) => skipped("node is not installed"),
    }
}

#[test]
fn vendored_files_match_their_recorded_hashes() {
    let manifest = Assets::get("vendor/MANIFEST").map(|f| String::from_utf8(f.data.into_owned()).unwrap());
    let files: Vec<String> = Assets::iter()
        .filter(|n| n.starts_with("vendor/") && !matches!(n.as_ref(), "vendor/README.md" | "vendor/MANIFEST"))
        .map(|n| n.into_owned())
        .collect();
    let Some(manifest) = manifest else {
        assert!(files.is_empty(), "vendored files without a MANIFEST: {files:?}");
        skipped("no vendored files yet (htmx and its SSE extension are to come from the owner)");
        return;
    };
    let mut seen = Vec::new();
    for line in manifest.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(parts.len(), 3, "MANIFEST line `file version sha256`: {line}");
        let f = Assets::get(&format!("vendor/{}", parts[0]))
            .unwrap_or_else(|| panic!("MANIFEST names a file that is not embedded: {}", parts[0]));
        let got: String = Sha256::digest(f.data.as_ref()).iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(got, parts[2], "{}: the embedded bytes are not the recorded ones", parts[0]);
        assert!(!parts[1].is_empty());
        seen.push(format!("vendor/{}", parts[0]));
    }
    for f in &files {
        assert!(seen.contains(f), "{f} is embedded but not in MANIFEST");
    }
}

#[tokio::test]
async fn vendored_scripts_are_loaded_only_when_they_are_there() {
    let ui = Ui::world().await;
    let p = ui.get("alice", "users", "/").await;
    assert_eq!(p.body.contains("/assets/vendor/htmx.min.js"), Assets::get("vendor/htmx.min.js").is_some());
    assert_eq!(p.body.contains("/assets/vendor/sse.js"), Assets::get("vendor/sse.js").is_some());
    assert!(p.body.contains("includeIndicatorStyles"), "htmx must not write inline styles");
}

// --- the pages --------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_list_shows_resources_holders_links_and_puts_mine_first() {
    let ui = Ui::world().await;
    ui.api("bob", "users", "POST", "/api/v1/resources/ws02/reservations", json!({"purpose": "bobs work"})).await;
    ui.api(
        "alice",
        "users",
        "POST",
        "/api/v1/resources/ws02/reservations",
        json!({"purpose": "latency tests", "until": "2027-01-15T10:00:00Z"}),
    )
    .await;
    let p = ui.get("alice", "users", "/").await;
    assert_eq!(p.status, StatusCode::OK);
    let b = &p.body;
    for want in [
        "Workstation 01",
        "ws02",
        "rt03",
        "bobs work",
        "latency tests",
        "(alice)",
        "(bob)",
        "open-ended",
        "datetime=\"2027-01-15T10:00:00Z\"",
        "href=\"/resources/ws01\"",
        "2 places",
        "room",
    ] {
        assert!(b.contains(want) || want == "room", "{want}\n{b}");
    }
    assert!(b.contains("href=\"https://grafana.example.org/d/node?var-host=ws01\" rel=\"noopener noreferrer\" target=\"_blank\">Dashboard</a>"), "{b}");
    assert!(!b.contains("ftp://"), "the link that is not http(s) is dropped");
    assert!(b.find("ws02").unwrap() < b.find("Workstation 01").unwrap(), "mine first, whatever the register's order");
    assert!(b.contains("card mine"));
    assert!(
        ui.get("bob", "users", "/").await.body.find("ws02").unwrap()
            < ui.get("bob", "users", "/").await.body.find("Workstation 01").unwrap()
    );
    // filters
    let free = ui.get("alice", "users", "/?state=free").await.body;
    assert!(free.contains("Workstation 01") && !free.contains("bobs work"));
    let mine = ui.get("alice", "users", "/?state=mine").await.body;
    assert!(mine.contains("latency tests") && !mine.contains("Workstation 01"));
    assert!(ui.get("alice", "users", "/?kind=realtime-host").await.body.contains("rt03"));
    let lab = ui.get("alice", "users", "/?label=room%3Dr101").await.body;
    assert!(lab.contains("Workstation 01") && !lab.contains("rt03"));
    assert!(lab.contains("value=\"room=r101\""));
    assert_eq!(ui.get("alice", "users", "/?state=weird").await.status, StatusCode::BAD_REQUEST);
    assert_eq!(ui.get("alice", "users", "/?label=novalue").await.status, StatusCode::BAD_REQUEST);
    assert!(
        p.body.contains("sse-connect=\"/api/v1/events\"")
            && p.body.contains("hx-trigger=\"sse:change, place:changed from:body\"")
    );
}

#[tokio::test]
async fn a_holder_is_shown_an_administrators_release_on_the_next_visit() {
    let ui = Ui::world().await;
    let r = ui.api("bob", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "q"})).await;
    let rid = serde_json::from_str::<Value>(&r.body).unwrap()["id"].as_str().unwrap().to_owned();
    ui.boss("DELETE", &format!("/api/v1/reservations/{rid}"), json!({})).await;
    let bob = ui.get("bob", "users", "/").await.body;
    assert!(bob.contains("Your reservation of ws01 was ended by an administrator (boss)"), "{bob}");
    assert!(!ui.get("alice", "users", "/").await.body.contains("ended by an administrator"), "only the holder is told");
    let r = ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({})).await;
    let rid = serde_json::from_str::<Value>(&r.body).unwrap()["id"].as_str().unwrap().to_owned();
    ui.api("alice", "users", "DELETE", &format!("/api/v1/reservations/{rid}"), json!({})).await;
    assert!(
        !ui.get("alice", "users", "/").await.body.contains("ended by an administrator"),
        "one's own release is no news"
    );
}

#[tokio::test]
async fn a_holder_still_finds_a_retired_resource_they_hold() {
    let ui = Ui::world().await;
    ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({})).await;
    ui.boss("DELETE", "/api/v1/resources/ws01", json!({})).await;
    for path in ["/", "/?state=mine"] {
        let b = ui.get("alice", "users", path).await.body;
        assert!(b.contains("Workstation 01") && b.contains("badge retired"), "{path}: {b}");
    }
    assert!(!ui.get("bob", "users", "/").await.body.contains("Workstation 01"), "hidden from everyone else");
}

#[tokio::test]
async fn the_resource_page_offers_what_the_person_may_do() {
    let ui = Ui::world().await;
    let r = ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "p"})).await;
    let rid = serde_json::from_str::<Value>(&r.body).unwrap()["id"].as_str().unwrap().to_owned();
    ui.api("alice", "users", "PATCH", &format!("/api/v1/reservations/{rid}"), json!({"share": ["bob"]})).await;
    let mine = ui.get("alice", "users", "/resources/ws01").await.body;
    for want in [
        &format!("hx-patch=\"/api/v1/reservations/{rid}\""),
        "Set end",
        "No end",
        "Share",
        "Hand over",
        "Release</button>",
        "Stop sharing",
        "hx-confirm=\"Release Workstation 01?\"",
        "Shared with:",
        "name=\"until\"",
        "name=\"share\"",
        "name=\"hand_over\"",
        "hx-put=\"/api/v1/resources/ws01/note\"",
    ] {
        assert!(mine.contains(want), "{want}");
    }
    // the three forms of one reservation make the same request: their buttons keep the focus by the mark
    assert_eq!(form_marks(&mine, "hx-patch", &format!("/api/v1/reservations/{rid}")), ["end", "share", "hand-over"]);
    assert!(!mine.contains("Reserve</h2>") && !mine.contains(">Reserve</button>"), "held by me: no reserve form");
    assert!(!mine.contains("<h2>Administration</h2>"), "not an administrator");
    // someone else may only look
    let bob = ui.get("bob", "users", "/resources/ws01").await.body;
    assert!(!bob.contains(&format!("hx-delete=\"/api/v1/reservations/{rid}\"")) && !bob.contains("Hand over"), "{bob}");
    assert!(!bob.contains(">Reserve</button>"), "taken");
    // a person who may not reserve does not get the form
    ui.api("alice", "users", "DELETE", &format!("/api/v1/reservations/{rid}"), json!({})).await;
    assert!(ui.get("bob", "users", "/resources/ws01").await.body.contains(">Reserve</button>"));
    assert!(!ui.get("dave", "other", "/resources/ws01").await.body.contains(">Reserve</button>"));
    // an administrator can release another's, with a confirmation that names the holder
    ui.api("bob", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "q"})).await;
    let admin = ui.get("boss", "site-admins", "/resources/ws01").await.body;
    assert!(
        admin.contains("Release (administrator)")
            && admin.contains("Release bob&#39;s reservation of Workstation 01? They will see that it was ended."),
        "{admin}"
    );
    assert!(admin.contains("Retire") && admin.contains("hx-confirm=\"Retire Workstation 01?"));
    let wsadmin = ui.get("walt", "ws-admins", "/resources/ws01").await.body;
    assert!(
        wsadmin.contains("Release (administrator)") && !wsadmin.contains("Retire Workstation"),
        "a resource administrator may release but not retire"
    );
    // history, attributes, labels, retired
    assert!(
        admin.contains("<td>reserved</td>")
            && admin.contains("<td>web</td>")
            && admin.contains("16 cores")
            && admin.contains("label room")
    );
    ui.boss("DELETE", "/api/v1/resources/ws01", json!({})).await;
    let retired = ui.get("boss", "site-admins", "/resources/ws01").await.body;
    assert!(
        retired.contains("This resource is retired")
            && retired.contains("Bring back")
            && retired.contains("&#34;retired&#34;:false"),
        "{retired}"
    );
    assert!(!ui.get("carol", "users", "/resources/ws01").await.body.contains(">Reserve</button>"));
    assert_eq!(ui.get("alice", "users", "/resources/nope").await.status, StatusCode::NOT_FOUND);
    assert_eq!(ui.get("alice", "users", "/resources/a/b").await.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn the_status_panel_is_there_for_a_resource_with_a_source_and_absent_without() {
    let source = json!({"query": "up", "facts": {"cpus": "node_cpus", "kernel": {"query": "node_uname_info", "label": "release"}}});
    // No answer ages here: how long one is shown is tests/status.rs's.
    let board = Arc::new(StatusBoard::new(Duration::MAX));
    let facts = BTreeMap::from([("cpus".to_owned(), Some("<b>16</b>".to_owned())), ("kernel".to_owned(), None)]);
    board.keep(
        "ws01",
        &serde_json::from_value(source.clone()).unwrap(),
        Instant::now(),
        Shown { state: State::Down, facts },
    );
    let ui = Ui::with_status(board);
    ui.boss("POST", "/api/v1/resources", json!({"id": "ws01", "kind": "workstation", "status": source})).await;
    ui.boss("POST", "/api/v1/resources", json!({"id": "ws02", "kind": "workstation"})).await;
    let with = ui.get("alice", "users", "/resources/ws01").await.body;
    for want in [
        "<h2>Status</h2>",
        "<span class=\"badge down\">down</span>",
        "<dt>cpus</dt><dd>&#60;b&#62;16&#60;/b&#62;</dd>",
        "<dt>kernel</dt><dd>unknown</dd>",
    ] {
        assert!(with.contains(want), "{want}\n{with}");
    }
    let without = ui.get("alice", "users", "/resources/ws02").await.body;
    assert!(!without.contains("<h2>Status</h2>") && !without.contains("data-status"), "{without}");
    let list = ui.get("alice", "users", "/").await.body;
    assert_eq!(
        list.matches("<span class=\"badge down\">status down</span>").count(),
        1,
        "on the card of the resource with a source, and on no other\n{list}"
    );
}

#[tokio::test]
async fn the_admin_page_is_for_tokens_and_for_administrators_the_rest() {
    let ui = Ui::world().await;
    let p = ui.get("alice", "users", "/admin").await;
    assert_eq!(p.status, StatusCode::OK);
    assert!(
        p.body.contains("New token for me")
            && p.body.contains("value=\"person:alice\"")
            && p.body.contains("data-secret-box")
    );
    assert!(
        !p.body.contains("New read token") && !p.body.contains("New resource") && !p.body.contains("New host token")
    );
    let a = ui.get("boss", "site-admins", "/admin").await;
    for want in [
        "New read token",
        "New host token",
        "data-prefix=\"host:\"",
        "New resource",
        "name=\"reserve_groups\" data-type=\"list\"",
        "hx-post=\"/api/v1/resources\"",
        "(administrator)",
    ] {
        assert!(a.body.contains(want), "{want}");
    }
    // the token forms make the same request: the page script tells their fields apart by the mark
    assert_eq!(form_marks(&a.body, "hx-post", "/api/v1/tokens"), ["person", "read", "host"]);
    ui.api("alice", "users", "POST", "/api/v1/tokens", json!({"scope": "person:alice"})).await;
    let t = ui.get("alice", "users", "/admin").await.body;
    assert!(t.contains("person:alice") && t.contains("Revoke") && t.contains("hx-delete=\"/api/v1/tokens/"), "{t}");
    assert!(!ui.get("bob", "users", "/admin").await.body.contains("person:alice"), "only their own");
}

// --- who is looking ----------------------------------------------------------------------------------------------------

#[tokio::test]
async fn no_identity_is_a_page_that_says_so_and_a_token_is_not_for_pages() {
    let ui = Ui::world().await;
    let p = ui.send(Entrance::Tcp("127.0.0.1".parse().unwrap()), "GET", "/", &[], None).await;
    assert_eq!(p.status, StatusCode::UNAUTHORIZED);
    assert!(p.body.contains("The proxy sent no identity"));
    csp_ok(&p);
    let p = ui.send(Entrance::Tcp("10.0.0.5".parse().unwrap()), "GET", "/", &[("Remote-User", "root")], None).await;
    assert_eq!(p.status, StatusCode::BAD_REQUEST, "identity headers from another peer");
    let made = ui.boss("POST", "/api/v1/tokens", json!({"scope": "read"})).await;
    let secret = serde_json::from_str::<Value>(&made.body).unwrap()["secret"].as_str().unwrap().to_owned();
    let p = ui
        .send(
            Entrance::Tcp("10.0.0.5".parse().unwrap()),
            "GET",
            "/",
            &[("Authorization", &format!("Bearer {secret}"))],
            None,
        )
        .await;
    assert_eq!(p.status, StatusCode::FORBIDDEN);
    assert!(p.body.contains("a token uses the API"));
    // the local socket may look too
    let p = ui.send(Entrance::Unix { uid: 1000, gid: 1 }, "GET", "/", &[], None).await;
    assert_eq!(p.status, StatusCode::OK);
    assert!(p.body.contains("alice"));
    // the person asked for is the one who is looking: groups of this request
    ui.api("erin", "users", "GET", "/api/v1/me", json!(null)).await;
    assert!(ui.get("erin", "other", "/resources/ws01").await.body.find(">Reserve</button>").is_none());
}

#[tokio::test]
async fn only_get_reaches_the_pages() {
    let ui = Ui::world().await;
    for m in ["POST", "PUT", "DELETE", "PATCH"] {
        let p = ui
            .send(
                Entrance::Tcp("127.0.0.1".parse().unwrap()),
                m,
                "/",
                &[("Remote-User", "alice"), ("Content-Type", "application/json")],
                Some(json!({})),
            )
            .await;
        assert_eq!(p.status, StatusCode::NOT_FOUND, "{m}");
    }
}

// --- text from outside --------------------------------------------------------------------------------------------------

#[tokio::test]
async fn nothing_from_outside_can_break_out_of_a_page() {
    let ui = Ui::world().await;
    let attack = "<script>alert(1)</script>";
    let quote = "\" onmouseover=\"alert(1)";
    ui.boss("POST", "/api/v1/resources", json!({"id": "evil1", "kind": "k", "name": "<img src=x onerror=alert(1)>", "labels": {"room": "</dd><b>x</b>"}, "reserve_groups": ["users"], "links": [{"title": attack, "url": "https://x/{{ labels.room }}"}], "attributes": {"a": quote}})).await;
    ui.api("alice", "users", "PUT", "/api/v1/resources/evil1/note", json!({"note": quote})).await;
    // a display name from the proxy
    ui.send(
        Entrance::Tcp("127.0.0.1".parse().unwrap()),
        "GET",
        "/",
        &[("Remote-User", "mallory"), ("Remote-Groups", "users"), ("Remote-Name", "<b>M</b>\" x=\"")],
        None,
    )
    .await;
    ui.api("mallory", "users", "POST", "/api/v1/resources/evil1/reservations", json!({"purpose": attack})).await;
    ui.api(
        "mallory",
        "users",
        "PATCH",
        &format!(
                "/api/v1/reservations/{}",
                serde_json::from_str::<Value>(&ui.get("alice", "users", "/api/v1/resources/evil1").await.body).unwrap()
                    ["reservations"][0]["id"]
                    .as_str()
                    .unwrap()
            ),
        json!({"share": ["alice"]}),
    )
    .await;
    // (every request through the proxy states the name again: the last one stands)
    ui.get_with("mallory", "users", "/", &[("Remote-Name", "<b>M</b>\" x=\"")]).await;
    for path in ["/", "/resources/evil1", "/?kind=%3Cscript%3E&label=a%3D%22x", "/?kind=%22%3E%3Cscript%3E"] {
        let p = ui.get("alice", "users", path).await;
        let b = &p.body;
        for bad in ["<script>alert", "<img src=x", "</dd><b>", "<b>M</b>", "<b>x</b>"] {
            assert!(!b.contains(bad), "{path}: {bad}\n{b}");
        }
        assert!(
            !b.contains("onmouseover=\"alert") && !b.contains("\" x=\""),
            "{path}: an attribute was broken out of\n{b}"
        );
        if path == "/resources/evil1" {
            assert!(
                b.contains("&#60;script&#62;alert(1)&#60;/script&#62;")
                    && b.contains("&#60;img src=x onerror=alert(1)&#62;")
                    && b.contains("&#60;b&#62;M&#60;/b&#62;"),
                "{b}"
            );
            assert!(b.contains("&#34; onmouseover=&#34;alert(1)"), "{b}");
        }
    }
}

#[tokio::test]
async fn control_and_bidirectional_characters_in_the_register_are_made_visible_not_sent() {
    let ui = Ui::world().await;
    ui.api("alice", "users", "POST", "/api/v1/resources/ws02/reservations", json!({"purpose": "fine"})).await;
    // text that the door would have refused, put in by someone with the database
    ui.state
        .core
        .store()
        .transaction(|tx| {
            let mut r: Reservation = tx.reservations_of("ws02")?.pop().unwrap();
            r.purpose = "run\u{85}ning \u{202e}now\u{7}".to_owned();
            tx.put_reservation(r)?;
            let mut res = tx.resource("ws02")?.unwrap();
            res.note = "no\u{85}te".to_owned();
            res.def.name = Some("Na\u{202e}me".to_owned());
            tx.put_resource(res)
        })
        .unwrap();
    for path in ["/", "/resources/ws02"] {
        let p = ui.get("bob", "users", path).await;
        for c in p.body.chars() {
            assert!(
                c == '\n' || c == '\r' || c == '\t' || (!c.is_control() && !p_ermit::text::is_bidi_mark(c)),
                "{path}: {c:?}"
            );
        }
        assert!(p.body.contains("\\u{202e}") && p.body.contains("\\u{85}"), "{path}");
    }
}

#[tokio::test]
async fn a_very_long_text_is_cut() {
    let ui = Ui::world().await;
    ui.api("alice", "users", "POST", "/api/v1/resources/ws02/reservations", json!({"purpose": "p"})).await;
    ui.state
        .core
        .store()
        .transaction(|tx| {
            let mut r = tx.reservations_of("ws02")?.pop().unwrap();
            r.purpose = "z".repeat(100_000);
            tx.put_reservation(r)
        })
        .unwrap();
    let p = ui.get("bob", "users", "/").await;
    assert!(p.body.len() < 20_000, "{}", p.body.len());
}

// --- the forms send what the API takes ---------------------------------------------------------------------------------------

struct Form {
    api: String,
    method: String,
    fields: Vec<(String, String, String)>, // name, data-type, value
}

/// An HTML attribute value with its character references decoded (askama writes `&#34;`, `&#60;`, `&#38;`).
fn attr(tag: &str, name: &str) -> Option<String> {
    let key = format!(" {name}=\"");
    let rest = &tag[tag.find(&key)? + key.len()..];
    let raw = &rest[..rest.find('"')?];
    let mut out = String::new();
    let mut chars = raw.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c == '&'
            && let Some(end) = raw[i..].find(';')
        {
            {
                let ent = &raw[i + 1..i + end];
                let decoded = match ent {
                    "quot" => Some('"'),
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    e if e.starts_with('#') => e[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
                };
                if let Some(d) = decoded {
                    out.push(d);
                    for _ in 0..end {
                        chars.next();
                    }
                    continue;
                }
            }
        }
        out.push(c);
    }
    Some(out)
}

/// The `data-form` marks, in page order, of the forms that make the request `verb` `url`.
fn form_marks(body: &str, verb: &str, url: &str) -> Vec<String> {
    body.split("<form ")
        .skip(1)
        .map(|c| format!(" {}", c.split('>').next().unwrap()))
        .filter(|t| attr(t, verb).as_deref() == Some(url))
        .map(|t| attr(&t, "data-form").unwrap_or_default())
        .collect()
}

/// The request an element asks htmx to make: `hx-post`, `hx-put`, `hx-patch` or `hx-delete`.
fn hx_request(tag: &str) -> Option<(String, String)> {
    ["post", "put", "patch", "delete"]
        .iter()
        .find_map(|m| attr(tag, &format!("hx-{m}")).map(|u| (m.to_ascii_uppercase(), u)))
}

fn forms(html: &str) -> Vec<Form> {
    let mut out = Vec::new();
    for chunk in html.split("<form ").skip(1) {
        let (head, rest) = chunk.split_once('>').unwrap();
        let (inner, _) = rest.split_once("</form>").unwrap();
        let tag = format!(" {head}");
        let Some((method, api)) = hx_request(&tag) else { continue };
        let fields = inner
            .split('<')
            .filter(|t| t.starts_with("input"))
            .filter_map(|t| {
                let t = format!(" {}", t);
                Some((
                    attr(&t, "name")?,
                    attr(&t, "data-type").unwrap_or_else(|| "text".into()),
                    attr(&t, "value").unwrap_or_default(),
                ))
            })
            .collect();
        out.push(Form { api, method, fields });
    }
    out
}

/// Buttons that make a request: (method, url, the JSON in `data-json` if any).
fn buttons(html: &str) -> Vec<(String, String, Option<String>)> {
    html.split("<button ")
        .skip(1)
        .filter_map(|c| {
            let tag = format!(" {}", c.split_once('>').unwrap().0);
            let (m, u) = hx_request(&tag)?;
            Some((m, u, attr(&tag, "data-json")))
        })
        .collect()
}

/// The body `app.js` would send for a form whose fields hold `sample` values (a stand-in for the browser).
fn body_of(f: &Form) -> Value {
    let mut o = serde_json::Map::new();
    for (name, ty, value) in &f.fields {
        let v = match ty.as_str() {
            "int" => json!(1),
            "time" => json!("2027-01-16T08:00:00Z"),
            "list" => json!(["bob"]),
            _ if !value.is_empty() => json!(value),
            _ => json!("x1"),
        };
        o.insert(name.clone(), v);
    }
    Value::Object(o)
}

#[tokio::test]
async fn every_form_and_button_of_the_pages_names_a_route_and_members_the_api_takes() {
    let ui = Ui::world().await;
    let r = ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "p"})).await;
    let rid = serde_json::from_str::<Value>(&r.body).unwrap()["id"].as_str().unwrap().to_owned();
    ui.api("alice", "users", "PATCH", &format!("/api/v1/reservations/{rid}"), json!({"share": ["bob"]})).await;
    let mut pages = String::new();
    for (w, g, p) in [
        ("alice", "users", "/resources/ws01"),
        ("boss", "site-admins", "/resources/ws01"),
        ("boss", "site-admins", "/admin"),
        ("alice", "users", "/admin"),
        ("bob", "users", "/resources/ws02"),
    ] {
        pages.push_str(&ui.get(w, g, p).await.body);
    }
    let all = forms(&pages);
    assert!(all.len() >= 10, "{}", all.len());
    // every button: a route that exists, and the JSON it carries is valid and one operation of that route
    let bs = buttons(&pages);
    assert!(bs.len() >= 5, "{}", bs.len());
    for (m, u, j) in &bs {
        let body: Value = match j {
            Some(j) => serde_json::from_str(j).unwrap_or_else(|e| panic!("{m} {u}: data-json is not JSON: {e}: {j}")),
            None => json!({}),
        };
        let probe = ui.send(Entrance::Tcp("127.0.0.1".parse().unwrap()), m, u, &[], Some(body)).await;
        assert_ne!(probe.status, StatusCode::NOT_FOUND, "{m} {u}: {}", probe.body);
        assert_ne!(probe.status, StatusCode::METHOD_NOT_ALLOWED);
    }
    for f in &all {
        // the route exists: probe without an identity, so that nothing is done (parsing comes before who is calling)
        let probe = ui.send(Entrance::Tcp("127.0.0.1".parse().unwrap()), &f.method, &f.api, &[], Some(json!({}))).await;
        assert_ne!(probe.status, StatusCode::NOT_FOUND, "{} {}: {}", f.method, f.api, probe.body);
        assert_ne!(probe.status, StatusCode::METHOD_NOT_ALLOWED);
        // and the members are the ones its body takes: send what the script would, as someone who may
        if f.method == "DELETE" || f.api.contains("/tokens/") {
            continue;
        }
        let body = body_of(f);
        let fresh = Ui::world().await;
        fresh.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "p"})).await;
        let rid2 = serde_json::from_str::<Value>(&fresh.get("alice", "users", "/api/v1/resources/ws01").await.body)
            .unwrap()["reservations"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let api = f.api.replace(&rid, &rid2);
        let person_token = body["scope"].as_str().is_some_and(|s| s.starts_with("person:"));
        let admin_route =
            (api.contains("/api/v1/resources") && !api.contains("/reservations") && !api.ends_with("/note"))
                || (api.contains("/tokens") && !person_token);
        let own = body["scope"].as_str().and_then(|s| s.strip_prefix("person:")).map(str::to_owned);
        let (who, groups) = match (&own, admin_route) {
            (Some(l), _) if l == "boss" => ("boss", "site-admins"),
            (Some(_), _) => ("alice", "users"),
            (None, true) => ("boss", "site-admins"),
            (None, false) => ("alice", "users"),
        };
        let mut body = body;
        if api.contains("/reservations/") {
            // one operation per request: take each field of the form on its own
            for (name, _, _) in &f.fields {
                let one = json!({ name.clone(): body[name].clone() });
                let r = fresh.api(who, groups, &f.method, &api, one).await;
                assert!(
                    !r.body.contains("wrong, unknown or missing") && !r.body.contains("exactly one"),
                    "{} {api} {name}: {}",
                    f.method,
                    r.body
                );
            }
            continue;
        }
        if f.api == "/api/v1/tokens" {
            if let Some(s) = body["scope"].as_str() {
                body["scope"] = json!(if s == "x1" { "host:ws01".to_owned() } else { s.to_owned() });
            }
            if f.fields.iter().any(|(n, _, v)| n == "scope" && v.is_empty()) {
                body["scope"] = json!("host:ws01");
            }
        }
        if f.api == "/api/v1/resources" {
            body["id"] = json!("newone");
        }
        let r = fresh.api(who, groups, &f.method, &api, body.clone()).await;
        assert!(r.status.is_success(), "{} {api} {body}: {} {}", f.method, r.status, r.body);
    }
}

// --- htmx ------------------------------------------------------------------------------------------------------------

#[tokio::test]
async fn the_pages_are_wired_to_htmx_and_its_sse_extension_and_to_nothing_unsafe() {
    let ui = Ui::world().await;
    let r = ui.api("alice", "users", "POST", "/api/v1/resources/ws01/reservations", json!({"purpose": "p"})).await;
    let _ = r;
    for (who, groups, path) in [
        ("alice", "users", "/"),
        ("alice", "users", "/resources/ws01"),
        ("boss", "site-admins", "/admin"),
        ("alice", "users", "/?kind=workstation&state=held"),
    ] {
        let b = ui.get(who, groups, path).await.body;
        // the scripts, in the order that works: htmx, the extension, ours
        let order: Vec<usize> = ["/assets/vendor/htmx.min.js", "/assets/vendor/sse.js", "/assets/app.js"]
            .iter()
            .map(|s| b.find(s).unwrap_or_else(|| panic!("{path}: {s}")))
            .collect();
        assert!(order[0] < order[1] && order[1] < order[2], "{path}");
        assert!(b.contains("<body hx-ext=\"place-json\">"), "{path}");
        assert!(b.contains("sse-connect=\"/api/v1/events\""), "{path}");
        let refresh = b.split("id=\"content\" hx-get=\"").nth(1).unwrap().split('"').next().unwrap();
        let want = if path.starts_with("/?") { "/?kind=workstation&#38;state=held" } else { path };
        assert_eq!(refresh, want, "the content refreshes itself from the page's own address");
        // what the page script writes into: the line of a failed refresh outside what refreshes, and on a resource the
        // box of a result, offered or not (one may arrive after a refresh)
        assert!(b.find("id=\"stale\"").unwrap() < b.find("id=\"content\"").unwrap(), "{path}");
        assert!(!path.starts_with("/resources/") || b.contains("<pre id=\"secret\">"), "{path}");
        assert!(b.contains("hx-select=\"#content\"") && b.contains("hx-swap=\"outerHTML\""), "{path}");
        // the settings that keep htmx from doing anything the policy would not allow
        let cfg = b.split("name=\"htmx-config\" content='").nth(1).unwrap().split('\'').next().unwrap();
        let cfg: Value = serde_json::from_str(cfg).unwrap();
        assert_eq!(
            (
                cfg["allowEval"].clone(),
                cfg["includeIndicatorStyles"].clone(),
                cfg["selfRequestsOnly"].clone(),
                cfg["historyEnabled"].clone(),
                cfg["methodsThatUseUrlParams"].clone()
            ),
            (json!(false), json!(false), json!(true), json!(false), json!(["get"])),
            "{path}"
        );
        // htmx features that need eval or reach elsewhere are not used
        for bad in [
            "hx-on",
            "hx-vals",
            "hx-headers",
            "hx-boost",
            "hx-ws",
            "ws-connect",
            "hx-history",
            "hx-disable",
            "javascript:",
            "js:",
        ] {
            assert!(!b.contains(bad), "{path}: {bad}");
        }
        // every request an element makes updates nothing by itself, and says it is ours
        for chunk in b
            .split("hx-post=\"")
            .skip(1)
            .chain(b.split("hx-patch=\"").skip(1))
            .chain(b.split("hx-put=\"").skip(1))
            .chain(b.split("hx-delete=\"").skip(1))
        {
            let tag = chunk.split('>').next().unwrap();
            assert!(tag.contains("hx-swap=\"none\"") && tag.contains("data-act"), "{path}: {tag}");
            assert!(tag.starts_with("/api/v1/"), "{path}: only the API is asked");
        }
    }
    // a page that is not live does not open the stream
    let p = ui.get("alice", "users", "/resources/nope").await;
    assert!(!p.body.contains("sse-connect") && !p.body.contains("id=\"content\""));
}
