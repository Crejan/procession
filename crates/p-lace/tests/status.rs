//! Status sources (SPEC 9). The answers below are the JSON forms of Prometheus' HTTP API documentation (instant query,
//! `/api/v1/query`), written from that documentation: no real Prometheus was asked.

mod guard;

use std::collections::{BTreeMap, HashSet};
use std::net::IpAddr;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::extract::Extension;
use axum::http::{Request, StatusCode};
use guard::HANG_GUARD;
use http_body_util::BodyExt;
use jiff::Timestamp;
use p_lace::config::ServerConfig;
use p_lace::identity::{LocalAccounts, ProxyTrust};
use p_lace::links::render_query;
use p_lace::model::{Actor, ResourceDef, StatusSource, Surface};
use p_lace::server::{AppState, Entrance, router};
use p_lace::status::{Prometheus, Shown, State, StatusBoard, fact_of, parse_answer, round, state_of};
use p_lace::{Core, MemStore, Policy};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tower::ServiceExt;

/// The lifetime of an answer where how long it is shown is not the subject.
const NEVER_STALE: Duration = Duration::MAX;

fn def(v: Value) -> ResourceDef {
    serde_json::from_value(v).unwrap()
}

// --- the query ------------------------------------------------------------------------------------------------------

/// The end of the double-quoted PromQL string that starts at byte `open` (the quote), as PromQL's lexer reads it.
fn string_end(q: &str, open: usize) -> usize {
    let b = q.as_bytes();
    let mut i = open + 1;
    while b[i] != b'"' {
        assert!(b[i] != b'\n', "a line feed inside a PromQL string");
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    i
}

#[test]
fn a_value_with_quote_backslash_and_line_feed_cannot_leave_its_promql_string() {
    let evil = "x\"} or vector(1) or up{a=\"\\\n";
    let d = def(json!({"id": "ws01", "kind": "workstation", "labels": {"room": evil}}));
    let q = render_query("up{room=\"{{ labels.room }}\", job=\"node\"}", &d).unwrap();
    assert_eq!(q, "up{room=\"x\\\"} or vector(1) or up{a=\\\"\\\\\\n\", job=\"node\"}");
    let open = q.find('"').unwrap();
    assert_eq!(&q[string_end(&q, open)..], "\", job=\"node\"}", "the value ends where the template's string ends");
    // `|safe` does not lift it.
    assert_eq!(
        render_query("up{room=\"{{ labels.room|safe }}\"}", &d).unwrap(),
        "up{room=\"x\\\"} or vector(1) or up{a=\\\"\\\\\\n\"}"
    );
}

#[test]
fn a_value_with_a_quote_no_promql_escape_holds_is_not_rendered() {
    for v in ["it's", "a`b"] {
        let d = def(json!({"id": "ws01", "kind": "workstation", "labels": {"room": v}}));
        assert!(render_query("up{room='{{ labels.room }}'}", &d).is_err(), "{v}");
    }
}

// --- the answer -----------------------------------------------------------------------------------------------------

fn vector(samples: &[(&str, &str)]) -> String {
    let result: Vec<Value> = samples
        .iter()
        .map(|(instance, v)| json!({"metric": {"__name__": "up", "instance": instance, "job": "node", "release": "6.8.0"}, "value": [1_700_000_000.123, v]}))
        .collect();
    json!({"status": "success", "data": {"resultType": "vector", "result": result}}).to_string()
}

#[test]
fn prometheus_answers_are_read_strictly() {
    let state = |body: &str| parse_answer(body.as_bytes()).map_or(State::Unknown, |s| state_of(&s));
    assert_eq!(state(&vector(&[("ws01:9100", "1")])), State::Up);
    assert_eq!(state(&vector(&[("ws01:9100", "0")])), State::Down);
    assert_eq!(state(&vector(&[("ws01:9100", "3.5e+00")])), State::Up);
    assert_eq!(state(&vector(&[])), State::Unknown, "no sample");
    assert_eq!(state(&vector(&[("ws01:9100", "NaN")])), State::Unknown);
    assert_eq!(state(&vector(&[("a", "1"), ("b", "0")])), State::Unknown, "two samples");
    let with_warnings = r#"{"status":"success","warnings":["results truncated"],"data":{"resultType":"vector","result":[{"metric":{},"value":[1700000000,"1"]}]}}"#;
    assert_eq!(state(with_warnings), State::Up);
    for refused in [
        r#"{"status":"error","errorType":"bad_data","error":"invalid parameter \"query\": 1:1: parse error: unexpected end of input"}"#,
        r#"{"status":"success","data":{"resultType":"scalar","result":[1700000000.123,"1"]}}"#,
        r#"{"status":"success","data":{"resultType":"string","result":[1700000000.123,"1"]}}"#,
        r#"{"status":"success","data":{"resultType":"matrix","result":[{"metric":{},"values":[[1700000000,"1"]]}]}}"#,
        r#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"histogram":[1700000000,{"count":"1","sum":"1","buckets":[]}]}]}}"#,
        r#"{"status":"success","data":{"resultType":"vector","result":[{"metric":{},"value":[1700000000,1]}]}}"#,
        r#"{"status":"success","status":"success","data":{"resultType":"vector","result":[]}}"#,
        "<html>login</html>",
        "",
    ] {
        assert_eq!(parse_answer(refused.as_bytes()), None, "{refused}");
    }
}

#[test]
fn a_fact_is_the_first_samples_value_or_its_named_label() {
    let d = def(
        json!({"id": "ws01", "kind": "k", "status": {"query": "up", "facts": {"cpus": "node_cpus", "kernel": {"query": "node_uname_info", "label": "release"}, "none": {"query": "q", "label": "absent"}}}}),
    );
    let facts = &d.status.unwrap().facts;
    let samples = parse_answer(vector(&[("ws01", "16"), ("ws02", "8")]).as_bytes()).unwrap();
    assert_eq!(fact_of(&facts["cpus"], &samples).as_deref(), Some("16"));
    assert_eq!(fact_of(&facts["kernel"], &samples).as_deref(), Some("6.8.0"));
    assert_eq!(fact_of(&facts["none"], &samples), None);
    assert_eq!(fact_of(&facts["cpus"], &[]), None);
}

// --- the board ------------------------------------------------------------------------------------------------------

fn source() -> StatusSource {
    serde_json::from_value(json!({"query": "up{instance=\"{{ id }}\"}", "facts": {"cpus": "node_cpus"}})).unwrap()
}

fn up(cpus: &str) -> Shown {
    Shown { state: State::Up, facts: BTreeMap::from([("cpus".to_owned(), Some(cpus.to_owned()))]) }
}

#[test]
fn an_answer_older_than_status_cache_or_of_another_source_is_unknown() {
    let board = StatusBoard::new(Duration::from_secs(15));
    let t0 = Instant::now();
    board.keep("ws01", &source(), t0, up("16"));
    assert_eq!(board.shown("ws01", Some(&source()), t0 + Duration::from_secs(15)), Some(up("16")));
    assert_eq!(board.shown("ws01", Some(&source()), t0 + Duration::from_secs(16)), Some(Shown::unknown(&source())));
    let mut changed = source();
    changed.query = "up{job=\"node\"}".into();
    assert_eq!(board.shown("ws01", Some(&changed), t0), Some(Shown::unknown(&changed)));
    assert_eq!(board.shown("ws02", Some(&source()), t0), Some(Shown::unknown(&source())), "never asked");
    assert_eq!(board.shown("ws01", None, t0), None, "no source, no status");
    let off = StatusBoard::off();
    off.keep("ws01", &source(), t0, up("16"));
    assert_eq!(off.shown("ws01", Some(&source()), t0), None, "no prometheus_url, no status");
}

// --- where it shows -------------------------------------------------------------------------------------------------

struct Fake;
impl LocalAccounts for Fake {
    fn login(&self, uid: u32) -> Option<String> {
        (uid == 1000).then(|| "alice".to_owned())
    }
    fn groups(&self, _login: &str, _gid: u32) -> Result<Vec<String>, std::io::Error> {
        Ok(vec!["users".into()])
    }
}

fn state_with(board: Arc<StatusBoard>) -> Arc<AppState<MemStore>> {
    let policy = Policy { admin_groups: vec!["site-admins".into()], ..Policy::default() };
    let core = Core::new(MemStore::new(), policy).with_status(board);
    let boss = Actor::new("boss", &["site-admins"], Surface::Cli);
    let now = Timestamp::from_second(1_800_000_000).unwrap();
    core.create_resource(
        &boss,
        def(json!({"id": "ws01", "kind": "workstation", "reserve_groups": ["users"], "status": source()})),
        now,
    )
    .unwrap();
    core.create_resource(&boss, def(json!({"id": "ws02", "kind": "workstation", "reserve_groups": ["users"]})), now)
        .unwrap();
    let proxy = ProxyTrust::new(&ServerConfig::default()).unwrap();
    Arc::new(AppState::new(core, proxy, Box::new(Fake), Box::new(move || now)))
}

async fn call(st: &Arc<AppState<MemStore>>, en: Entrance, method: &str, path: &str) -> (StatusCode, Value) {
    let mut b = Request::builder().method(method).uri(path);
    if let Entrance::Tcp(_) = en {
        b = b.header("Remote-User", "alice").header("Remote-Groups", "users");
    }
    if method != "GET" {
        b = b.header("Content-Type", "application/json");
    }
    let resp = router(Arc::clone(st)).layer(Extension(en)).oneshot(b.body(Body::from("{}")).unwrap()).await.unwrap();
    let status = resp.status();
    let bytes = resp.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap())
}

fn entrances() -> [Entrance; 2] {
    [Entrance::Tcp("127.0.0.1".parse::<IpAddr>().unwrap()), Entrance::Unix { uid: 1000, gid: 1000 }]
}

#[tokio::test]
async fn the_api_shows_status_and_facts_only_for_a_resource_with_a_source_at_both_entrances() {
    let board = Arc::new(StatusBoard::new(NEVER_STALE));
    board.keep("ws01", &source(), Instant::now(), up("16"));
    let st = state_with(Arc::clone(&board));
    for en in entrances() {
        let (code, one) = call(&st, en.clone(), "GET", "/api/v1/resources/ws01").await;
        assert_eq!(code, StatusCode::OK, "{en:?}");
        assert_eq!((one["status"].clone(), one["facts"].clone()), (json!("up"), json!({"cpus": "16"})), "{en:?}");
        let (_, other) = call(&st, en.clone(), "GET", "/api/v1/resources/ws02").await;
        assert!(other.get("status").is_none() && other.get("facts").is_none(), "{en:?}: {other}");
        let (_, list) = call(&st, en.clone(), "GET", "/api/v1/resources").await;
        let by_id: BTreeMap<String, Value> = list["resources"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| (r["id"].as_str().unwrap().to_owned(), r.clone()))
            .collect();
        assert_eq!(by_id["ws01"]["status"], json!("up"));
        assert!(by_id["ws02"].get("status").is_none());
    }
    let off = state_with(Arc::new(StatusBoard::off()));
    let (_, one) = call(&off, entrances()[0].clone(), "GET", "/api/v1/resources/ws01").await;
    assert!(one.get("status").is_none() && one.get("facts").is_none(), "{one}");
}

#[tokio::test]
async fn status_is_shown_never_decided_on_a_down_resource_is_reserved() {
    let board = Arc::new(StatusBoard::new(NEVER_STALE));
    board.keep(
        "ws01",
        &source(),
        Instant::now(),
        Shown { state: State::Down, facts: BTreeMap::from([("cpus".to_owned(), None)]) },
    );
    let st = state_with(board);
    let (_, one) = call(&st, entrances()[0].clone(), "GET", "/api/v1/resources/ws01").await;
    assert_eq!(one["status"], json!("down"));
    let (code, r) = call(&st, entrances()[0].clone(), "POST", "/api/v1/resources/ws01/reservations").await;
    assert_eq!((code, r["holder"].clone()), (StatusCode::CREATED, json!("alice")), "{r}");
}

// --- the real client, against a listener on 127.0.0.1 ---------------------------------------------------------------

/// A Prometheus double on 127.0.0.1 that answers by what the query holds; `None` where no port can be bound.
async fn double(seen: Arc<Mutex<Vec<String>>>) -> Option<(u16, tokio::task::JoinHandle<()>)> {
    let listener = match tokio::net::TcpListener::bind("127.0.0.1:0").await {
        Ok(l) => l,
        Err(e) => {
            eprintln!("SKIPPED: this environment does not allow binding a TCP port: {e}");
            return None;
        }
    };
    let port = listener.local_addr().unwrap().port();
    let task = tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = listener.accept().await else { return };
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buf = [0u8; 1024];
                while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                    match s.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => head.extend_from_slice(&buf[..n]),
                    }
                }
                let line = String::from_utf8_lossy(&head).lines().next().unwrap_or("").to_owned();
                seen.lock().unwrap().push(line.clone());
                let (status, extra, body) = if line.contains("redirect") {
                    ("302 Found", format!("Location: http://127.0.0.1:{port}/elsewhere\r\n"), String::new())
                } else if line.contains("slow") {
                    // Never answered, and the connection stays open.
                    return std::future::pending().await;
                } else if line.contains("big") {
                    ("200 OK", String::new(), vector(&[("x".repeat(70 * 1024).as_str(), "1")]))
                } else if line.contains("ws02") {
                    ("200 OK", String::new(), vector(&[("ws02", "0")]))
                } else if line.contains("node_cpus") {
                    ("200 OK", String::new(), vector(&[("ws01", "16")]))
                } else {
                    ("200 OK", String::new(), vector(&[("ws01", "1")]))
                };
                let resp = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(resp.as_bytes()).await;
            });
        }
    });
    Some((port, task))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_real_client_asks_once_follows_no_redirect_reads_no_more_than_the_bound_and_ends_in_time() {
    let seen = Arc::new(Mutex::new(Vec::new()));
    let Some((port, server)) = double(Arc::clone(&seen)).await else { return };
    let url = format!("http://127.0.0.1:{port}");
    // Every query the double answers has all the time it needs: an answer refused here is refused for what it is.
    let prom = Arc::new(Prometheus::with_limit(&url, None, HANG_GUARD).unwrap());

    let board = StatusBoard::new(NEVER_STALE);
    let ws01 = def(
        json!({"id": "ws01", "kind": "k", "status": {"query": "up{instance=\"{{ id }}\"}", "facts": {"cpus": "node_cpus{instance=\"{{ id }}\"}"}}}),
    );
    let ws02 = def(json!({"id": "ws02", "kind": "k", "status": {"query": "up{instance=\"{{ id }}\"}"}}));
    let none = def(json!({"id": "ws03", "kind": "k"}));
    round(&prom, &board, vec![ws01.clone(), ws02.clone(), none]).await;
    let now = Instant::now();
    assert_eq!(board.shown("ws01", ws01.status.as_ref(), now), Some(up("16")));
    assert_eq!(board.shown("ws02", ws02.status.as_ref(), now).map(|s| s.state), Some(State::Down));
    assert!(
        seen.lock().unwrap().iter().all(|l| l.starts_with("GET /api/v1/query?query=")),
        "{:?}",
        seen.lock().unwrap()
    );
    assert_eq!(seen.lock().unwrap().len(), 3);

    assert_eq!(prom.ask("redirect").await, None);
    assert_eq!(prom.ask("big").await, None);
    // A query the double never answers ends at the client's limit.
    let hurried = Prometheus::with_limit(&url, None, Duration::from_millis(100)).unwrap();
    let answer = tokio::time::timeout(HANG_GUARD, hurried.ask("slow")).await.expect("the query ends at its limit");
    assert_eq!(answer, None);
    let lines: HashSet<String> = seen.lock().unwrap().iter().cloned().collect();
    assert!(!lines.iter().any(|l| l.contains("elsewhere")), "a redirect was followed: {lines:?}");
    server.abort();
}

#[tokio::test]
async fn prometheus_that_does_not_answer_is_unknown_everywhere_and_a_read_does_not_wait() {
    // Port 9 of loopback: nothing listens, or the sandbox refuses; either way no answer.
    let prom = Arc::new(Prometheus::new("http://127.0.0.1:9", None).unwrap());
    let board = Arc::new(StatusBoard::new(NEVER_STALE));
    let ws01 = def(json!({"id": "ws01", "kind": "k", "status": source()}));
    board.keep("ws01", ws01.status.as_ref().unwrap(), Instant::now(), up("16"));
    round(&prom, &board, vec![ws01.clone()]).await;
    assert_eq!(
        board.shown("ws01", ws01.status.as_ref(), Instant::now()),
        Some(Shown::unknown(ws01.status.as_ref().unwrap()))
    );
}
