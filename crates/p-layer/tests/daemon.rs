//! The daemon on a real Unix socket, reading a p-roc fixture tree. (A Unix socket binds in a short directory the daemon
//! accepts, `socket_dir/mod.rs`; where none can be made a test fails. Where a sandbox refuses the bind with EPERM a
//! test says SKIPPED, and fails when PLAYER_TESTS_STRICT is set.)

mod socket_dir;

#[path = "../src/guard.rs"]
mod guard;

use guard::HANG_GUARD;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use p_ermit::probe::{PROBE_ALL, assert_clean_in};
use p_layer::config::Config;
use p_layer::server::{
    AppState, Caller, MAX_CONNECTIONS, MAX_CONNECTIONS_PER_UID, accept_local, bind_unix, check_socket_dir, serve_unix,
};
use p_layer::ui::Assets;
use p_layer::view::{Sampled, Sampler, ThreadFilter};
use p_layer::ws::page_url;
use p_roc::Root;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

const PF_KTHREAD: u32 = 0x0020_0000;

/// Writes `content` at `path`; the directories it makes are 0755 and the file 0644, whatever the umask.
fn put(path: &Path, content: &str) {
    let missing: Vec<&Path> = path.ancestors().skip(1).take_while(|d| !d.exists()).collect();
    for dir in missing.into_iter().rev() {
        fs::create_dir(dir).unwrap();
        fs::set_permissions(dir, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
}

struct Thread<'a> {
    tgid: i32,
    tid: i32,
    comm: &'a str,
    flags: u32,
    policy: u32,
    priority: u32,
    cpus: &'a str,
    ticks: u64,
    switches: u64,
}

fn thread(proc: &Path, t: &Thread) {
    // Fields 3..=52 of stat: field n is f[n - 3].
    let mut f = vec!["0".to_string(); 50];
    f[0] = "S".into();
    f[6] = t.flags.to_string();
    f[11] = t.ticks.to_string();
    f[19] = (7000 + t.tid).to_string();
    f[36] = "1".into();
    f[37] = t.priority.to_string();
    f[38] = t.policy.to_string();
    let dir = proc.join(t.tgid.to_string()).join("task").join(t.tid.to_string());
    put(&dir.join("stat"), &format!("{} ({}) {}", t.tid, t.comm, f.join(" ")));
    let status = format!(
        "Tgid:\t{}\nPid:\t{}\nUid:\t1000\t1000\t1000\t1000\nGid:\t100\t100\t100\t100\nGroups:\t100\nCpus_allowed_list:\t{}\nvoluntary_ctxt_switches:\t{}\nnonvoluntary_ctxt_switches:\t0\n",
        t.tgid, t.tid, t.cpus, t.switches
    );
    put(&dir.join("status"), &status);
}

const RT_LOOP: Thread = Thread {
    tgid: 100,
    tid: 100,
    comm: "rt-loop",
    flags: 0,
    policy: 1,
    priority: 80,
    cpus: "2-3",
    ticks: 100,
    switches: 10,
};

fn interrupts(lan0: u64) -> String {
    format!(
        "           CPU0       CPU1       CPU2       CPU3\n  9:         10          0          0          0   IO-APIC   9-fasteoi   acpi\n125:          0       {lan0}        200          0  IR-PCI-MSIX-0000:04:00.0  0-edge      lan0{PROBE_ALL}\nLOC:       1000       2000       3000       4000   Local timer interrupts\nCAL:          1          2          3          4   Function call interrupts\n"
    )
}

/// A host with four CPUs, 2 and 3 isolated, a realtime process, an IRQ thread, and names that carry the probes.
fn fixture(base: &Path) -> Root {
    let (proc, sys) = (base.join("proc"), base.join("sys"));
    put(&proc.join("cmdline"), &format!("BOOT_IMAGE=/vmlinuz isolcpus=2-3 nohz_full=2-3 quiet note={PROBE_ALL}\n"));
    put(&proc.join("loadavg"), "0.42 0.30 0.25 2/345 6789\n");
    put(&proc.join("stat"), "cpu  400 0 0 3600 0 0 0 0 0 0\ncpu0 100 0 0 900 0 0 0 0 0 0\ncpu1 100 0 0 900\n");
    put(&proc.join("interrupts"), &interrupts(5000));
    put(&proc.join("irq/9/smp_affinity_list"), "0-3\n");
    put(&proc.join("irq/125/smp_affinity_list"), "0-1\n");
    put(&proc.join("irq/125/effective_affinity_list"), "1\n");
    put(&proc.join("sys/kernel/sched_rt_runtime_us"), "950000\n");
    put(&proc.join("sys/kernel/sched_rt_period_us"), "1000000\n");
    thread(&proc, &RT_LOOP);
    thread(&proc, &Thread { tid: 101, comm: "worker", policy: 0, priority: 0, cpus: "0-3", ..RT_LOOP });
    put(&proc.join("100/cmdline"), "/opt/app/rt-loop\0--cycle\0fast\0");
    let kthread = Thread { flags: PF_KTHREAD, cpus: "0-1", ticks: 0, ..RT_LOOP };
    thread(&proc, &Thread { tgid: 50, tid: 50, comm: "irq/125-lan0", priority: 50, ..kthread });
    thread(&proc, &Thread { tgid: 60, tid: 60, comm: "ksoftirqd/0", policy: 0, priority: 0, ..kthread });
    let odd = format!("odd{PROBE_ALL}");
    thread(&proc, &Thread { tgid: 200, tid: 200, comm: &odd, policy: 0, priority: 0, cpus: "0-1", ..RT_LOOP });
    put(&proc.join("200/cmdline"), &format!("/bin/odd\0{PROBE_ALL}\0"));
    thread(&proc, &Thread { tgid: 300, tid: 300, comm: "irqbalance", policy: 0, priority: 0, cpus: "0-1", ..RT_LOOP });
    put(&proc.join("300/comm"), "irqbalance\n");
    let cpu = sys.join("devices/system/cpu");
    put(&cpu.join("online"), "0-3\n");
    put(&cpu.join("isolated"), "2-3\n");
    for (n, siblings) in [(0, "0-1"), (1, "0-1"), (2, "2-3"), (3, "2-3")] {
        let topo = cpu.join(format!("cpu{n}/topology"));
        put(&topo.join("physical_package_id"), "0\n");
        put(&topo.join("core_id"), &format!("{}\n", n / 2));
        put(&topo.join("thread_siblings_list"), siblings);
        put(&cpu.join(format!("cpu{n}/node0/keep")), "");
    }
    Root::new(proc, sys, base.join("dev"))
}

/// `EPERM`, 1 on Linux and macOS.
const EPERM: i32 = 1;

/// `bind_unix`, skipped only where the sandbox refuses the bind with EPERM. The daemon's own refusals are
/// errors without an OS error number, so they and every other error fail the test.
fn bind(sock: &Path) -> Option<UnixListener> {
    match bind_unix(sock) {
        Ok(listener) => Some(listener),
        Err(e) if e.raw_os_error() == Some(EPERM) => skipped(&format!("cannot bind a Unix socket here: {e}")),
        Err(e) => panic!("bind_unix {}: {e}", sock.display()),
    }
}

fn skipped<T>(why: &str) -> Option<T> {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PLAYER_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
    None
}

struct World {
    base: tempfile::TempDir,
    sock: PathBuf,
    state: Arc<AppState>,
    /// How far the sampler's clock has been moved.
    moved: Arc<Mutex<Duration>>,
    stop: watch::Sender<bool>,
}

type Ws = tokio_tungstenite::WebSocketStream<UnixStream>;

impl World {
    async fn start() -> Option<World> {
        let base = socket_dir::make("py");
        let root = fixture(base.path());
        let sock = base.path().join("s");
        let listener = bind(&sock)?;
        let (moved, started) = (Arc::new(Mutex::new(Duration::ZERO)), Instant::now());
        let clock = {
            let moved = Arc::clone(&moved);
            Box::new(move || started + *moved.lock().unwrap())
        };
        let sampler = Sampler::with_clock(root, Duration::from_millis(500), clock);
        let state = Arc::new(AppState::new(sampler, Duration::from_millis(20)));
        let (stop, rx) = watch::channel(false);
        tokio::spawn(serve_unix(Arc::clone(&state), listener, rx));
        Some(World { base, sock, state, moved, stop })
    }

    fn proc(&self) -> PathBuf {
        self.base.path().join("proc")
    }

    /// `player <args> --config <file>`, the file naming this daemon's socket: exit code, stdout, stderr.
    async fn player(&self, args: &[&str]) -> (Option<i32>, String, String) {
        let config = self.base.path().join("p-layer.toml");
        put(&config, &format!("socket = {:?}\n", self.sock.to_str().unwrap()));
        player(args, &config).await
    }

    async fn request(&self, method: &str, path: &str, origin: Option<&str>) -> (StatusCode, String) {
        let (status, _, body) = self.answer(method, path, origin).await;
        (status, body)
    }

    /// A page or an asset: served, with the headers of what a browser renders or runs. Its type and its body.
    async fn fetch(&self, path: &str) -> (String, String) {
        let (status, headers, body) = self.answer("GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        let header = |name: &str| headers.get(name).map(|v| v.to_str().unwrap().to_owned()).unwrap_or_default();
        assert_eq!(header("x-content-type-options"), "nosniff", "{path}");
        assert!(header("content-security-policy").contains("script-src 'self'"), "{path}");
        (header("content-type"), body)
    }

    async fn answer(&self, method: &str, path: &str, origin: Option<&str>) -> (StatusCode, HeaderMap, String) {
        let stream = UnixStream::connect(&self.sock).await.unwrap();
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();
        let conn = tokio::spawn(conn.without_shutdown());
        let mut req = Request::builder().method(method).uri(path).header("host", "localhost:8080");
        if let Some(origin) = origin {
            req = req.header("origin", origin);
        }
        let resp = sender.send_request(req.body(Empty::<Bytes>::new()).unwrap()).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        drop(sender);
        gone(conn.await.unwrap().unwrap().io.into_inner()).await;
        (status, headers, String::from_utf8(body.to_vec()).unwrap())
    }

    /// A request with exactly these headers and nothing a client library adds; a `GET` of `/ws`, with or without a
    /// query, is the WebSocket upgrade. The status, the headers, and the check of a refusal.
    async fn send(&self, method: &str, path: &str, headers: &[(&str, &[u8])]) -> (StatusCode, HeaderMap, Value) {
        let stream = UnixStream::connect(&self.sock).await.unwrap();
        let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.unwrap();
        let conn = tokio::spawn(conn.without_shutdown());
        let mut req = Request::builder().method(method).uri(path);
        for (name, value) in headers {
            req = req.header(*name, *value);
        }
        if method == "GET" && path.split('?').next() == Some("/ws") {
            req = req
                .header("connection", "Upgrade")
                .header("upgrade", "websocket")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
        }
        let resp = sender.send_request(req.body(Empty::<Bytes>::new()).unwrap()).await.unwrap();
        let (status, headers) = (resp.status(), resp.headers().clone());
        let body = resp.into_body().collect().await.unwrap().to_bytes();
        drop(sender);
        gone(conn.await.unwrap().unwrap().io.into_inner()).await;
        if status.is_success() || status == StatusCode::SWITCHING_PROTOCOLS {
            return (status, headers, Value::Null);
        }
        assert_clean_in(path, std::str::from_utf8(&body).unwrap());
        let v: Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(v["schema_version"], 1, "{path}: {v}");
        (status, headers, v["error"]["check"].clone())
    }

    /// A GET of `path` with exactly these `Host` headers, one per entry: the status, and the check of a refusal.
    async fn get_as(&self, path: &str, hosts: &[&str], origin: Option<&str>) -> (StatusCode, Value) {
        let hosts = hosts.iter().map(|host| ("host", host.as_bytes()));
        let headers: Vec<_> = hosts.chain(origin.map(|o| ("origin", o.as_bytes()))).collect();
        let (status, _, check) = self.send("GET", path, &headers).await;
        (status, check)
    }

    async fn get(&self, path: &str) -> Value {
        let (status, body) = self.request("GET", path, None).await;
        assert_eq!(status, StatusCode::OK, "{path}: {body}");
        serde_json::from_str(&body).unwrap()
    }

    async fn refused(&self, method: &str, path: &str, origin: Option<&str>) -> (StatusCode, Value) {
        let (status, body) = self.request(method, path, origin).await;
        let v: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["schema_version"], 1, "{body}");
        (status, v["error"]["check"].clone())
    }

    async fn upgrade(&self, origin: Option<&str>) -> Result<Ws, StatusCode> {
        self.upgrade_at("/ws", origin).await
    }

    /// The connection of a page that shows `topic`, at the URL the page itself would name.
    async fn page(&self, topic: &str) -> Ws {
        let url = page_url(topic).unwrap_or_else(|| panic!("a page does not connect for {topic}"));
        self.upgrade_at(&url, None).await.unwrap()
    }

    async fn upgrade_at(&self, path: &str, origin: Option<&str>) -> Result<Ws, StatusCode> {
        let mut req = format!("ws://localhost:8080{path}").into_client_request().unwrap();
        if let Some(origin) = origin {
            req.headers_mut().insert("origin", origin.parse().unwrap());
        }
        let stream = std::os::unix::net::UnixStream::connect(&self.sock).unwrap();
        stream.set_nonblocking(true).unwrap();
        let kept = UnixStream::from_std(stream.try_clone().unwrap()).unwrap();
        match tokio_tungstenite::client_async(req, UnixStream::from_std(stream).unwrap()).await {
            Ok((ws, _)) => Ok(ws),
            Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
                gone(kept).await;
                Err(resp.status())
            }
            Err(e) => panic!("upgrade: {e}"),
        }
    }
}

/// Ends a connection and waits until the daemon has closed its end. The daemon serves one uid only so many at once,
/// and a connection it has not let go yet counts against the next.
async fn gone(mut stream: UnixStream) {
    // The daemon may have closed first.
    let _ = stream.shutdown().await;
    let closed = async { stream.read_to_end(&mut Vec::new()).await };
    // A reset is a close too.
    let _ = tokio::time::timeout(HANG_GUARD, closed).await.expect("the daemon closes the connection");
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = self.stop.send(true);
    }
}

/// The built `player` with `args` and `--config config`, off the async threads: exit code, stdout, stderr.
async fn player(args: &[&str], config: &Path) -> (Option<i32>, String, String) {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_player"));
    cmd.args(args).arg("--config").arg(config);
    let out = tokio::task::spawn_blocking(move || cmd.output().unwrap()).await.unwrap();
    let text = |b: Vec<u8>| String::from_utf8(b).unwrap();
    (out.status.code(), text(out.stdout), text(out.stderr))
}

async fn say(ws: &mut Ws, msg: Value) {
    ws.send(Message::Text(msg.to_string())).await.unwrap();
}

/// The next text message.
async fn hear_text(ws: &mut Ws) -> String {
    loop {
        if let Message::Text(text) = ws.next().await.expect("the server closed").unwrap() {
            return text;
        }
    }
}

/// The next text message, raw and parsed.
async fn hear(ws: &mut Ws) -> (String, Value) {
    let text = hear_text(ws).await;
    let v = serde_json::from_str(&text).unwrap();
    (text, v)
}

/// `s` as askama writes text into HTML.
fn as_html(s: &str) -> String {
    s.replace('&', "&#38;").replace('<', "&#60;").replace('>', "&#62;").replace('"', "&#34;").replace('\'', "&#39;")
}

fn row<'a>(list: &'a Value, key: &str, id: i64) -> &'a Value {
    list.as_array().unwrap().iter().find(|r| r[key] == id).unwrap_or_else(|| panic!("no row with {key} {id}"))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_foreign_host_name_is_served_nothing() {
    let Some(w) = World::start().await else { return };
    let refused = (StatusCode::FORBIDDEN, json!("host"));
    let rebound = Some("http://evil.example:8080");
    for path in ["/api/host", "/ws", "/", "/threads", "/assets/style.css"] {
        let served = if path == "/ws" { StatusCode::SWITCHING_PROTOCOLS } else { StatusCode::OK };
        for host in ["localhost", "LocalHost:8080", "127.0.0.1", "127.0.0.1:3100", "[::1]", "[::1]:8080"] {
            assert_eq!(w.get_as(path, &[host], None).await.0, served, "{path} as {host}");
        }
        let same = Some("http://localhost:8080");
        assert_eq!(w.get_as(path, &["localhost:8080"], same).await.0, served, "{path} with its own Origin");

        assert_eq!(w.get_as(path, &["evil.example:8080"], None).await, refused, "{path}, foreign");
        assert_eq!(w.get_as(path, &["evil.example:8080"], rebound).await, refused, "{path}, rebound");
        assert_eq!(w.get_as(path, &[], None).await, refused, "{path}, no Host");
        assert_eq!(w.get_as(path, &["localhost", "localhost"], None).await, refused, "{path}, Host twice");
        assert_eq!(w.get_as(path, &["localhost:8080", "evil.example:8080"], rebound).await, refused, "{path}");
        for alike in [
            "",
            "localhost.",
            "localhost.evil.example",
            "evil.localhost",
            "127.0.0.2",
            "0.0.0.0",
            "::1",
            "[::1].evil.example",
            "localhost:",
            "localhost:80a",
            "localhost:8080:evil.example",
            "evil.example@localhost",
        ] {
            assert_eq!(w.get_as(path, &[alike], None).await, refused, "{path} as {alike:?}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_with_a_foreign_origin_is_refused() {
    let Some(w) = World::start().await else { return };
    let foreign = Some("http://evil.example");
    assert_eq!(w.refused("GET", "/api/host", foreign).await, (StatusCode::FORBIDDEN, json!("origin")));
    assert_eq!(w.refused("GET", "/api/host", Some("null")).await, (StatusCode::FORBIDDEN, json!("origin")));
    assert_eq!(w.upgrade(foreign).await.err(), Some(StatusCode::FORBIDDEN));
    assert_eq!(w.request("GET", "/api/host", Some("http://LOCALHOST:8080")).await.0, StatusCode::OK);
    assert!(w.upgrade(Some("http://localhost:8080")).await.is_ok());
    assert!(w.upgrade(None).await.is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_whose_sec_fetch_site_is_neither_same_origin_nor_none_is_refused() {
    let Some(w) = World::start().await else { return };
    let get = async |path: &str, sites: &[&[u8]], origin: Option<&str>| {
        let mut headers: Vec<(&str, &[u8])> = vec![("host", b"localhost:8080")];
        headers.extend(sites.iter().map(|site| ("sec-fetch-site", *site)));
        headers.extend(origin.map(|o| ("origin", o.as_bytes())));
        let (status, _, check) = w.send("GET", path, &headers).await;
        (status, check)
    };
    let refused = (StatusCode::FORBIDDEN, json!("fetch_site"));
    for path in ["/api/threads?text=secret", "/ws", "/", "/assets/style.css"] {
        let served = if path == "/ws" { StatusCode::SWITCHING_PROTOCOLS } else { StatusCode::OK };
        for site in [&b"same-origin"[..], b"none"] {
            assert_eq!(get(path, &[site], None).await.0, served, "{path}, {site:?}");
        }
        for site in [&b"cross-site"[..], b"same-site", b"", b"Same-Origin", b"none, none", b"\xff", b"none\xff"] {
            assert_eq!(get(path, &[site], None).await, refused, "{path}, {site:?}");
        }
        let twice: [[&[u8]; 2]; 3] = [[b"none", b"none"], [b"same-origin", b"cross-site"], [b"cross-site", b"none"]];
        for sites in twice {
            assert_eq!(get(path, &sites, None).await, refused, "{path}, {sites:?}");
        }
        let (own, foreign) = (Some("http://localhost:8080"), Some("http://evil.example"));
        assert_eq!(get(path, &[b"same-site"], own).await, refused, "{path}, with its own Origin");
        assert_eq!(get(path, &[b"cross-site"], foreign).await.1, json!("origin"), "{path}: Origin comes first");
    }
    assert_eq!(get("/absent", &[b"cross-site"], None).await, refused, "a path that is not there");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_preflight_is_answered_and_no_cors_header_is_sent() {
    let Some(w) = World::start().await else { return };
    let cors = |headers: &HeaderMap| headers.keys().any(|k| k.as_str().starts_with("access-control-"));
    let own: [(&str, &[u8]); 2] = [("host", b"localhost:8080"), ("origin", b"http://localhost:8080")];
    let preflight: [(&str, &[u8]); 3] = [own[0], own[1], ("access-control-request-method", b"GET")];
    for path in ["/api/host", "/ws", "/", "/assets/style.css"] {
        let (status, headers, check) = w.send("OPTIONS", path, &preflight).await;
        assert_eq!((status, check, cors(&headers)), (StatusCode::METHOD_NOT_ALLOWED, json!("method"), false), "{path}");
        let (_, headers, _) = w.send("GET", path, &own).await;
        assert!(!cors(&headers), "{path}: {headers:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_answer_forbids_guessing_its_type_refusals_included() {
    let Some(w) = World::start().await else { return };
    let cases = [
        ("GET", "/api/host", Some("http://evil.example"), 403),
        ("GET", "/api/kernel", None, 200),
        ("GET", "/api/threads?kind=daemon", None, 400),
        ("GET", "/ws", None, 400),
        ("GET", "/absent", None, 404),
        ("POST", "/api/host", None, 405),
        ("GET", "/", None, 200),
        ("GET", "/assets/style.css", None, 200),
    ];
    for (method, path, origin, expected) in cases {
        let (status, headers, _) = w.answer(method, path, origin).await;
        let nosniff = headers.get("x-content-type-options").map(|v| v.to_str().unwrap());
        assert_eq!((status.as_u16(), nosniff), (expected, Some("nosniff")), "{method} {path}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_that_is_not_a_get_of_a_built_path_is_refused() {
    let Some(w) = World::start().await else { return };
    assert_eq!(w.refused("POST", "/api/host", None).await, (StatusCode::METHOD_NOT_ALLOWED, json!("method")));
    assert_eq!(w.refused("POST", "/api/irqs/125/affinity", None).await, (StatusCode::NOT_FOUND, json!("path")));
    assert_eq!(w.refused("GET", "/units", None).await, (StatusCode::NOT_FOUND, json!("path")));
    for path in ["/", "/threads", "/assets/style.css"] {
        assert_eq!(w.refused("POST", path, None).await, (StatusCode::METHOD_NOT_ALLOWED, json!("method")), "{path}");
    }
    assert_eq!(fs::read_to_string(w.proc().join("irq/125/smp_affinity_list")).unwrap(), "0-1\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_views_show_what_the_host_holds() {
    let Some(w) = World::start().await else { return };

    let host = w.get("/api/host").await;
    assert_eq!(host["schema_version"], 1);
    assert_eq!(host["cpus"].as_array().unwrap().len(), 4);
    let cpu2 = row(&host["cpus"], "cpu", 2);
    assert_eq!(
        (&cpu2["role"], &cpu2["isolated_by"], &cpu2["siblings"], &cpu2["core"], &cpu2["node"]),
        (&json!("isolated"), &json!(["sysfs_isolated", "isolcpus", "nohz_full"]), &json!("2-3"), &json!(1), &json!(0))
    );
    assert_eq!(row(&host["cpus"], "cpu", 0)["role"], "housekeeping");
    assert_eq!((&host["loadavg"]["one"], &host["loadavg"]["runnable"]), (&json!(0.42), &json!(2)));
    assert_eq!(host["isolation"]["nohz_full"], "2-3");

    let threads = w.get("/api/threads").await;
    assert_eq!(threads["schema_version"], 1);
    let rt = row(&threads["threads"], "tid", 100);
    assert_eq!(
        (&rt["kind"], &rt["policy"], &rt["priority"], &rt["allowed"], &rt["last_cpu"], &rt["cmdline"]),
        (&json!("user"), &json!("fifo"), &json!(80), &json!("2-3"), &json!(1), &json!("/opt/app/rt-loop --cycle fast"))
    );
    assert_eq!(rt["start_time"], 7100, "{rt}");
    let handler = row(&threads["threads"], "tid", 50);
    assert_eq!((&handler["kind"], &handler["cmdline"]), (&json!("irq"), &Value::Null));
    assert!(handler["description"].as_str().unwrap().starts_with("Threaded IRQ handler"));

    let irqs = w.get("/api/irqs").await;
    assert_eq!((&irqs["schema_version"], &irqs["cpus"]), (&json!(1), &json!([0, 1, 2, 3])));
    let lan = row(&irqs["irqs"], "irq", 125);
    assert_eq!(
        (&lan["chip"], &lan["affinity"], &lan["effective"], &lan["counts"], &lan["total"], &lan["thread"]),
        (
            &json!("IR-PCI-MSIX-0000:04:00.0"),
            &json!("0-1"),
            &json!("1"),
            &json!([0, 5000, 200, 0]),
            &json!(5200),
            &json!({ "tid": 50, "policy": "fifo", "priority": 50 })
        )
    );
    let acpi = row(&irqs["irqs"], "irq", 9);
    assert_eq!((&acpi["name"], &acpi["effective"], &acpi["thread"]), (&json!("acpi"), &Value::Null, &Value::Null));
    let named: Vec<&Value> = irqs["named"].as_array().unwrap().iter().map(|r| &r["id"]).collect();
    assert_eq!(named, ["LOC", "CAL"]);

    let kernel = w.get("/api/kernel").await;
    assert_eq!(kernel["schema_version"], 1);
    let params = kernel["parameters"].as_array().unwrap();
    let isolcpus = params.iter().find(|p| p["param"] == "isolcpus").unwrap();
    assert_eq!(isolcpus["value"], "2-3");
    assert!(isolcpus["description"].as_str().unwrap().starts_with("Isolates CPUs"));
    assert_eq!(params.iter().find(|p| p["param"] == "quiet").unwrap()["value"], Value::Null);
    assert_eq!(kernel["rt_throttling"], json!({ "runtime_us": 950_000, "period_us": 1_000_000 }));
    assert_eq!(kernel["irqbalance"], json!({ "running": true, "pids": [300] }));
    assert_eq!(kernel["isolation"]["isolcpus"], "2-3");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn rates_come_from_two_readings_and_a_young_reading_is_given_again() {
    let Some(w) = World::start().await else { return };
    let rate = |v: &Value| (v["cpu_percent"].clone(), v["voluntary_per_s"].clone());
    let first = w.get("/api/threads").await;
    assert_eq!(rate(row(&first["threads"], "tid", 100)), (Value::Null, Value::Null));
    assert_eq!(row(&w.get("/api/irqs").await["irqs"], "irq", 125)["per_s"], Value::Null);
    assert_eq!(row(&w.get("/api/host").await["cpus"], "cpu", 0)["busy_percent"], Value::Null);

    thread(&w.proc(), &Thread { ticks: 150, switches: 30, ..RT_LOOP });
    put(&w.proc().join("interrupts"), &interrupts(5600));
    put(&w.proc().join("stat"), "cpu0 150 0 0 950 0 0 0 0 0 0\ncpu1 100 0 0 900\n");

    // Younger than the sampler keeps a reading: the same reading, no new sample.
    *w.moved.lock().unwrap() = Duration::from_millis(100);
    assert_eq!(w.get("/api/threads").await, first);
    assert_eq!(w.state.sampler.samples_taken(Sampled::Threads), 1);

    *w.moved.lock().unwrap() = Duration::from_secs(1);
    let second = w.get("/api/threads").await;
    let percent = 50.0 * 100.0 / p_roc::sys::clock_ticks() as f64;
    assert_eq!(rate(row(&second["threads"], "tid", 100)), (json!(percent), json!(20.0)));
    assert_eq!(rate(row(&second["threads"], "tid", 101)), (json!(0.0), json!(0.0)));
    assert_eq!(row(&w.get("/api/irqs").await["irqs"], "irq", 125)["per_s"], json!([0.0, 600.0, 0.0, 0.0]));
    let host = w.get("/api/host").await;
    assert_eq!(row(&host["cpus"], "cpu", 0)["busy_percent"], 50.0);
    assert_eq!(row(&host["cpus"], "cpu", 1)["busy_percent"], Value::Null);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_thread_filter_selects_and_refuses_what_it_does_not_know() {
    let Some(w) = World::start().await else { return };
    let tids = |v: Value| -> Vec<i64> {
        v["threads"].as_array().unwrap().iter().map(|t| t["tid"].as_i64().unwrap()).collect()
    };
    assert_eq!(tids(w.get("/api/threads?kind=irq").await), [50]);
    assert_eq!(tids(w.get("/api/threads?cpu=3&policy=fifo").await), [100]);
    assert_eq!(tids(w.get("/api/threads?cpu=3").await), [100, 101]);
    assert_eq!(tids(w.get("/api/threads?text=CYCLE").await), [100, 101]);
    for bad in ["?colour=red", "?kind=daemon", "?policy=fast", "?cpu=two", "?kind=irq&kind=user", "?unit=a.service"] {
        let path = format!("/api/threads{bad}");
        assert_eq!(w.refused("GET", &path, None).await, (StatusCode::BAD_REQUEST, json!("filter")), "{bad}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_subscription_gets_snapshots_and_only_its_view_is_sampled() {
    let Some(w) = World::start().await else { return };
    let mut ws = w.upgrade(None).await.unwrap();
    say(&mut ws, json!({ "v": 1, "type": "ping", "id": "p1" })).await;
    assert_eq!(hear(&mut ws).await.1, json!({ "v": 1, "type": "pong", "id": "p1", "data": {} }));
    assert_eq!(w.state.sampler.samples_taken(Sampled::Irqs), 0);

    let topics = ["irqs", "threads?kind=irq"];
    say(&mut ws, json!({ "v": 1, "type": "subscribe", "data": { "topics": topics, "format": "json" } })).await;
    for _tick in 0..2 {
        let (_, irqs) = hear(&mut ws).await;
        assert_eq!((&irqs["v"], &irqs["type"], &irqs["topic"]), (&json!(1), &json!("snapshot"), &json!("irqs")));
        assert_eq!(
            (&irqs["data"]["schema_version"], &row(&irqs["data"]["irqs"], "irq", 125)["total"]),
            (&json!(1), &json!(5200))
        );
        let (_, threads) = hear(&mut ws).await;
        assert_eq!((&threads["type"], &threads["topic"]), (&json!("snapshot"), &json!("threads?kind=irq")));
        assert_eq!(threads["data"]["threads"].as_array().unwrap().len(), 1);
    }
    assert_eq!(w.state.sampler.samples_taken(Sampled::Host), 0);
    assert_eq!(w.state.sampler.samples_taken(Sampled::Kernel), 0);

    // After the pong that follows an unsubscribe, nothing of those topics is sent: two ticks of another topic pass,
    // and only that one is heard.
    say(&mut ws, json!({ "v": 1, "type": "unsubscribe", "data": { "topics": topics } })).await;
    say(&mut ws, json!({ "v": 1, "type": "ping", "id": "p2" })).await;
    while hear(&mut ws).await.1["type"] != "pong" {}
    say(&mut ws, json!({ "v": 1, "type": "subscribe", "data": { "topics": ["host"], "format": "json" } })).await;
    for _tick in 0..2 {
        assert_eq!(hear(&mut ws).await.1["topic"], "host");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_kernel_topic_sends_the_record_of_its_route_and_connections_share_a_reading() {
    let Some(w) = World::start().await else { return };
    let subscribe = json!({ "v": 1, "type": "subscribe", "data": { "topics": ["kernel"], "format": "json" } });
    for _connection in 0..2 {
        let mut ws = w.upgrade(None).await.unwrap();
        say(&mut ws, subscribe.clone()).await;
        let (_, snapshot) = hear(&mut ws).await;
        assert_eq!((&snapshot["type"], &snapshot["topic"]), (&json!("snapshot"), &json!("kernel")));
        assert_eq!(snapshot["data"], w.get("/api/kernel").await);
    }
    assert_eq!(w.state.sampler.samples_taken(Sampled::Kernel), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_that_cannot_be_served_gets_the_error_envelope() {
    let Some(w) = World::start().await else { return };
    let mut ws = w.upgrade(None).await.unwrap();
    let subscribe = |topics: Value, format: &str| json!({ "v": 1, "type": "subscribe", "id": "s", "data": { "topics": topics, "format": format } });
    let cases = [
        (subscribe(json!(["host"]), "xml"), "format", Some("s"), None),
        (subscribe(json!(["host"]), "html"), "format", Some("s"), None),
        (subscribe(json!(["weather"]), "json"), "topic", Some("s"), Some("weather")),
        (subscribe(json!(["units/lab"]), "json"), "topic", Some("s"), Some("units/lab")),
        (subscribe(json!(["threads?colour=red"]), "json"), "filter", Some("s"), Some("threads?colour=red")),
        (json!({ "v": 2, "type": "ping", "id": "s" }), "envelope", Some("s"), None),
        (json!({ "v": 1, "type": "command", "id": "s" }), "type", Some("s"), None),
        (json!({ "v": 1, "type": "ping", "extra": 1 }), "envelope", None, None),
        (json!("ping"), "envelope", None, None),
    ];
    for (msg, check, id, topic) in cases {
        say(&mut ws, msg.clone()).await;
        let (_, e) = hear(&mut ws).await;
        let (id, topic) = (id.map_or(Value::Null, Value::from), topic.map_or(Value::Null, Value::from));
        assert_eq!(
            (&e["v"], &e["type"], &e["data"]["check"], &e["id"], &e["topic"]),
            (&json!(1), &json!("error"), &json!(check), &id, &topic),
            "{msg}"
        );
        assert!(e["data"]["message"].is_string());
    }
    assert_eq!(w.state.sampler.samples_taken(Sampled::Host), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn no_output_carries_a_control_character_or_a_bidirectional_mark() {
    let Some(w) = World::start().await else { return };
    for path in ["/api/host", "/api/threads", "/api/irqs", "/api/kernel", "/", "/threads", "/irqs", "/kernel"] {
        let (status, body) = w.request("GET", path, None).await;
        assert_eq!(status, StatusCode::OK);
        // A page has line ends, and nothing else of that kind.
        assert_clean_in(path, &body.replace('\n', ""));
    }
    // The probes did reach the output, escaped.
    let (_, threads) = w.request("GET", "/api/threads", None).await;
    assert!(threads.contains("odda\\\\u{85}b") && threads.contains("/bin/odd a\\\\u{85}b"), "{threads}");
    let (_, irqs) = w.request("GET", "/api/irqs", None).await;
    assert!(irqs.contains("\\\\u{202e}"), "{irqs}");
    let (_, kernel) = w.request("GET", "/api/kernel", None).await;
    assert!(kernel.contains("\\\\u{202e}"), "{kernel}");
    let dirty_text = "?text=%C2%9B%E2%80%AE";
    assert_eq!(w.refused("GET", &format!("/threads{dirty_text}"), None).await.1, json!("filter"));
    for (path, origin) in [("/api/threads?text=%C2%9B%E2%80%AE", None), ("/api/host", Some("http://\u{9b}"))] {
        assert_clean_in("an answer to a dirty request", &w.request("GET", path, origin).await.1);
    }

    let mut ws = w.upgrade(None).await.unwrap();
    let dirty = format!("threads?text={PROBE_ALL}");
    for topic in ["threads", "irqs", "kernel"] {
        assert_clean_in(topic, &hear_text(&mut w.page(topic).await).await.replace('\n', ""));
    }
    for msg in [
        json!({ "v": 1, "type": "subscribe", "id": PROBE_ALL, "data": { "topics": ["host"], "format": "json" } }),
        json!({ "v": 1, "type": "subscribe", "data": { "topics": [dirty], "format": "json" } }),
        json!({ "v": 1, "type": PROBE_ALL }),
    ] {
        say(&mut ws, msg).await;
        let (raw, e) = hear(&mut ws).await;
        assert_eq!(e["type"], "error");
        assert_clean_in("an error envelope", &raw);
    }
    say(&mut ws, json!({ "v": 1, "type": "subscribe", "data": { "topics": ["threads", "irqs"], "format": "json" } }))
        .await;
    for _topic in 0..2 {
        let (raw, snapshot) = hear(&mut ws).await;
        assert_eq!(snapshot["type"], "snapshot");
        assert_clean_in("a snapshot", &raw);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_shows_the_records_of_its_json_route() {
    let Some(w) = World::start().await else { return };
    for (page, api, list, name) in [
        ("/threads", "/api/threads", "threads", "comm"),
        ("/irqs", "/api/irqs", "irqs", "name"),
        ("/kernel", "/api/kernel", "parameters", "param"),
    ] {
        let (content_type, body) = w.fetch(page).await;
        assert_eq!(content_type, "text/html; charset=utf-8", "{page}");
        let record = w.get(api).await;
        let rows = record[list].as_array().unwrap();
        assert!(!rows.is_empty(), "{api}");
        for r in rows {
            let shown = format!(">{}<", as_html(r[name].as_str().unwrap()));
            assert!(body.contains(&shown), "{page} lacks {shown}");
        }
    }

    // The form sends its empty fields; the page shows what the filter admits, and the filter.
    let (_, irq) = w.fetch("/threads?text=&kind=irq&policy=&cpu=").await;
    assert!(irq.contains(">irq/125-lan0<") && !irq.contains(">rt-loop<"), "{irq}");
    assert!(irq.contains("<option value=\"irq\" selected>"), "{irq}");

    let host = w.get("/api/host").await;
    let (_, map) = w.fetch("/").await;
    assert!(map.contains("<svg "), "{map}");
    assert_eq!(map.matches("<g class=\"cpu ").count(), host["cpus"].as_array().unwrap().len());
    assert_eq!(map.matches("<g class=\"cpu isolated\">").count(), 2);
    assert!(
        map.contains("<title>CPU 2: isolated (named by sysfs_isolated, isolcpus, nohz_full), core 1, siblings 2-3<")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn text_from_the_host_is_shown_as_text() {
    let Some(w) = World::start().await else { return };
    let hostile = "<img/src=x/onerror=alert(1)>";
    let named = Thread { tgid: 400, tid: 400, comm: "<b>&\"'", policy: 0, priority: 0, cpus: "0-1", ..RT_LOOP };
    thread(&w.proc(), &named);
    put(&w.proc().join("400/cmdline"), &format!("/bin/x\0{hostile}\0"));
    put(&w.proc().join("cmdline"), &format!("quiet note={hostile}\n"));
    put(&w.proc().join("interrupts"), &interrupts(5000).replace("acpi", hostile));

    let api = w.get("/api/threads").await;
    let comm = as_html(row(&api["threads"], "tid", 400)["comm"].as_str().unwrap());
    assert!(comm.starts_with("&#60;b&#62;&#38;"), "{comm}");
    let (_, threads) = w.fetch("/threads?text=%3Cb%3E").await;
    assert!(threads.contains(&format!(">{comm}<")), "{threads}");
    assert!(threads.contains("value=\"&#60;b&#62;\""), "the filter in the form: {threads}");

    let live = hear_text(&mut w.page("threads").await).await;
    let (irqs, kernel) = (w.fetch("/irqs").await.1, w.fetch("/kernel").await.1);
    for (what, html) in [("/threads", &threads), ("the live part", &live), ("/irqs", &irqs), ("/kernel", &kernel)] {
        assert!(!html.contains("<img") && !html.contains("<b>"), "{what}: {html}");
        assert!(html.contains(&as_html(hostile)), "{what}: {html}");
    }
}

/// What the live part `id` starts with on a page's connection.
fn marked(id: &str) -> String {
    format!("<div id=\"{id}\" hx-swap-oob=\"true\">")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_connection_sends_bare_live_parts_and_reads_no_message() {
    let Some(w) = World::start().await else { return };
    let pages = [
        ("host", "/", "host-live"),
        ("irqs", "/irqs", "irqs-live"),
        ("kernel", "/kernel", "kernel-live"),
        ("threads?kind=irq", "/threads?kind=irq", "threads-live"),
    ];
    let query = pages.map(|(topic, _, _)| format!("&topic={}", topic.replace('=', "%3D"))).concat();
    let mut ws = w.upgrade_at(&format!("/ws?format=html{query}"), None).await.unwrap();
    for (_, page, id) in pages {
        let part = hear_text(&mut ws).await;
        assert!(part.starts_with(&marked(id)), "{part}");
        // The same reading, so the page holds this part to the letter.
        let unmarked = part.replacen(" hx-swap-oob=\"true\"", "", 1);
        assert!(w.fetch(page).await.1.contains(&unmarked), "{page} and its live part differ");
    }
    say(&mut ws, json!({ "v": 1, "type": "ping", "id": "p" })).await;
    say(&mut ws, json!({ "v": 1, "type": "unsubscribe", "data": { "topics": ["host", "irqs", "kernel"] } })).await;
    ws.send(Message::Text("<div id=\"host-live\">".into())).await.unwrap();
    ws.send(Message::Binary(vec![0xff])).await.unwrap();
    // The ping of the protocol comes back once the server is past all four; the rest are parts, in their order.
    ws.send(Message::Ping(b"past".to_vec())).await.unwrap();
    let (mut heard, mut past, mut after) = (0, false, 0);
    while after < pages.len() {
        match ws.next().await.expect("the server closed").unwrap() {
            Message::Text(part) => {
                assert!(part.starts_with(&marked(pages[heard % pages.len()].2)), "{part}");
                heard += 1;
                after += usize::from(past);
            }
            Message::Pong(_) => past = true,
            other => panic!("{other:?}"),
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_connection_with_a_refused_format_or_topic_is_not_upgraded() {
    let Some(w) = World::start().await else { return };
    let threads = |n: usize| (0..n).map(|cpu| format!("&topic=threads%3Fcpu%3D{cpu}")).collect::<String>();
    let long = format!("format=html&topic=threads%3Ftext%3D{}", "a".repeat(256));
    let (most, over) = (format!("format=html{}", threads(32)), format!("format=html{}", threads(33)));
    for (query, check) in [
        ("topic=host", "format"),
        ("format=json&topic=host", "format"),
        ("format=xml&topic=host", "format"),
        ("format=html&format=html&topic=host", "format"),
        ("format=html", "topic"),
        ("format=html&topic=weather", "topic"),
        ("format=html&topic=units/lab", "topic"),
        ("format=html&topic=host&topic=weather", "topic"),
        ("format=html&topic=%C2%9B", "topic"),
        ("format=html&topic=threads%3Fcolour%3Dred", "filter"),
        ("format=html&topic=host&id=1", "query"),
        (long.as_str(), "topic"),
        (over.as_str(), "topic"),
    ] {
        let (status, _, refused) = w.send("GET", &format!("/ws?{query}"), &[("host", b"localhost")]).await;
        assert_eq!((status, refused), (StatusCode::BAD_REQUEST, json!(check)), "{query}");
    }
    let (status, ..) = w.send("GET", &format!("/ws?{most}"), &[("host", b"localhost")]).await;
    assert_eq!(status, StatusCode::SWITCHING_PROTOCOLS, "as many topics as a connection may have");
    assert_eq!(w.state.sampler.samples_taken(Sampled::Host), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_connects_for_the_threads_its_filter_admits() {
    let Some(w) = World::start().await else { return };
    let topic = |query: &str| ThreadFilter::parse_form(query).unwrap().topic();
    assert_eq!(topic("text=&kind="), "threads");
    let form = "text=LAN0+%26+%3D%25%C3%A4&kind=irq&policy=fifo&cpu=1";
    assert_eq!(ThreadFilter::parse(topic(form).strip_prefix("threads?").unwrap()), ThreadFilter::parse_form(form));
    let part = hear_text(&mut w.page(&topic("text=lan0&kind=irq")).await).await;
    assert!(part.contains(">irq/125-lan0<") && !part.contains(">rt-loop<"), "{part}");
    assert_eq!(page_url(&topic(&format!("text={}", "a".repeat(256)))), None, "the upgrade refuses such a topic");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_part_that_cannot_be_read_says_so_in_its_place_until_it_can() {
    let Some(w) = World::start().await else { return };
    fs::remove_file(w.proc().join("interrupts")).unwrap();
    let mut ws = w.page("irqs").await;
    let part = hear_text(&mut ws).await;
    assert!(part.starts_with(&marked("irqs-live")) && part.contains("Not readable: "), "{part}");
    // Whole at once: the daemon, which reads at its own pace, never meets it half written.
    let next = w.proc().join("interrupts.next");
    put(&next, &interrupts(5000));
    fs::rename(&next, w.proc().join("interrupts")).unwrap();
    let back = async { while !hear_text(&mut ws).await.contains("IR-PCI-MSIX") {} };
    tokio::time::timeout(HANG_GUARD, back).await.expect("the part comes back");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_page_loads_only_embedded_files_and_each_under_its_type() {
    let Some(w) = World::start().await else { return };
    let (_, page) = w.fetch("/").await;
    let urls: Vec<&str> = page.split('"').filter(|s| s.starts_with("/assets/")).collect();
    for wanted in ["/assets/style.css?v=", "/assets/vendor/htmx.min.js?v="] {
        assert!(urls.iter().any(|u| u.starts_with(wanted)), "{wanted} in {urls:?}");
    }
    for url in urls {
        let (content_type, body) = w.fetch(url).await;
        let wanted = if url.contains(".css") { "text/css; charset=utf-8" } else { "text/javascript; charset=utf-8" };
        assert_eq!(content_type, wanted, "{url}");
        assert!(!body.is_empty(), "{url}");
    }
    // The WebSocket extension is named by a page only once its file is embedded.
    let vendored = Assets::get("vendor/ws.js").is_some();
    assert_eq!(page.contains("ws-connect=\"/ws?format=html&#38;topic=host\""), vendored);
    assert_eq!(page.contains("ws-connect"), vendored);
    assert_eq!(page.contains("/assets/vendor/ws.js"), vendored);
    for path in ["/assets/vendor/MANIFEST", "/assets/absent.css", "/assets/", "/assets/../Cargo.toml"] {
        assert_eq!(w.refused("GET", path, None).await, (StatusCode::NOT_FOUND, json!("path")), "{path}");
    }
}

#[test]
fn vendored_files_are_the_recorded_ones() {
    let manifest = String::from_utf8(Assets::get("vendor/MANIFEST").unwrap().data.into_owned()).unwrap();
    let mut recorded = Vec::new();
    for line in manifest.lines().filter(|l| !l.trim().is_empty() && !l.starts_with('#')) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        assert_eq!(parts.len(), 3, "a MANIFEST line is `file version sha256`: {line}");
        let name = format!("vendor/{}", parts[0]);
        let file = Assets::get(&name).unwrap_or_else(|| panic!("MANIFEST names {name}, which is not embedded"));
        let sha256: String = file.metadata.sha256_hash().iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(sha256, parts[2], "{name}: the embedded bytes are not the recorded ones");
        recorded.push(name);
    }
    for name in Assets::iter().filter(|n| n.starts_with("vendor/") && n != "vendor/MANIFEST") {
        assert!(recorded.iter().any(|r| *r == name), "{name} is embedded but not in MANIFEST");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_peer_of_a_real_socket_is_the_calling_user() {
    let base = socket_dir::make("py");
    let sock = base.path().join("s");
    let Some(listener) = bind(&sock) else { return };
    assert_eq!(fs::metadata(&sock).unwrap().permissions().mode() & 0o777, 0o666);
    let _client = UnixStream::connect(&sock).await.unwrap();
    let (_stream, caller) = accept_local(&listener).await.unwrap().expect("the kernel names the peer");
    assert_eq!(caller, Caller::Local { uid: p_ermit::peer::own_uid(), gid: p_ermit::peer::own_gid() });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_uid_over_its_connection_cap_is_dropped_until_one_of_its_connections_closes() {
    let Some(w) = World::start().await else { return };
    const { assert!(MAX_CONNECTIONS_PER_UID < MAX_CONNECTIONS) };
    // A served session answers a ping; a dropped connection fails the handshake.
    let session = || async {
        let req = "ws://localhost:8080/ws".into_client_request().unwrap();
        let (mut ws, _) =
            tokio_tungstenite::client_async(req, UnixStream::connect(&w.sock).await.unwrap()).await.ok()?;
        say(&mut ws, json!({ "v": 1, "type": "ping", "id": "p" })).await;
        assert_eq!(hear(&mut ws).await.1["type"], "pong");
        Some(ws)
    };
    let mut held = Vec::new();
    for n in 0..MAX_CONNECTIONS_PER_UID {
        held.push(session().await.unwrap_or_else(|| panic!("session {n} under the cap is served")));
    }
    assert!(session().await.is_none(), "a session over the cap of its uid is dropped");
    held.pop().unwrap().close(None).await.unwrap();
    // The daemon says nothing when it has let a connection go: the next one is tried until it is served.
    let served = async {
        while session().await.is_none() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    tokio::time::timeout(HANG_GUARD, served).await.expect("a session is served again after one of the uid's closed");
}

#[tokio::test]
async fn the_socket_directory_is_writable_only_by_the_daemon() {
    let base = socket_dir::make("py");
    let refusal = |dir: &Path| bind_unix(&dir.join("s")).err().map(|e| e.to_string()).unwrap_or_default();
    for (name, mode) in [("g", 0o775), ("o", 0o757)] {
        let dir = base.path().join(name);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
        assert!(refusal(&dir).contains("writable by group or others"), "{mode:o}: {}", refusal(&dir));
        assert!(!dir.join("s").exists());
    }
    let own = base.path().join("own");
    let link = base.path().join("l");
    std::os::unix::fs::symlink(&own, &link).unwrap();
    let made = own.join("new");
    fs::create_dir(&own).unwrap();
    fs::set_permissions(&own, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(refusal(&link).contains("is not a directory"), "{}", refusal(&link));
    if p_ermit::peer::own_uid() != 0 {
        assert!(refusal(Path::new("/")).contains("is owned by uid 0"), "{}", refusal(Path::new("/")));
    }
    let Some(_listener) = bind(&made.join("s")) else { return };
    assert_eq!(fs::metadata(&made).unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(fs::metadata(made.join("s")).unwrap().permissions().mode() & 0o777, 0o666);
}

#[tokio::test]
async fn no_other_account_can_replace_a_directory_on_the_way_to_the_socket() {
    let base = socket_dir::make("py");
    let own = p_ermit::peer::own_uid();
    let make = |name: &str, mode: u32| {
        let dir = base.path().join(name);
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(mode)).unwrap();
    };
    let link = |name: &str, target: &Path| std::os::unix::fs::symlink(target, base.path().join(name)).unwrap();
    let refusal = |name: &str| check_socket_dir(&base.path().join(name), own).err().map(|e| e.to_string());
    for (name, mode) in [("g", 0o775), ("o", 0o757), ("w", 0o777), ("t", 0o1777), ("good", 0o755)] {
        make(name, 0o755);
        make(&format!("{name}/a"), 0o755);
        make(&format!("{name}/a/run"), 0o755);
        fs::set_permissions(base.path().join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    link("to_good", Path::new("good"));
    link("to_w", &base.path().join("w"));
    link("to_to_w", Path::new("./to_w"));
    link("w/to_good", Path::new("../good"));
    link("t/to_good", &base.path().join("good"));
    link("through_w", Path::new("w/../good"));
    link("round", Path::new("round"));
    fs::write(base.path().join("file"), "").unwrap();

    for good in ["good/a/run", "to_good/a/run", "t/a/run", "t/to_good/a/run", "t/../good/./a/run"] {
        assert_eq!(refusal(good), None, "{good}");
    }
    let real = fs::canonicalize(base.path()).unwrap();
    for (bad, named) in [
        ("g/a/run", "g"),
        ("o/a/run", "o"),
        ("w/a/run", "w"),
        ("to_w/a/run", "w"),
        ("to_to_w/a/run", "w"),
        ("w/to_good/a/run", "w"),
        ("through_w/a/run", "w"),
        ("w/../good/a/run", "w"),
    ] {
        let said = refusal(bad).unwrap_or_else(|| panic!("{bad} is admitted"));
        let wanted = format!("{}: an ancestor of the socket's directory is writable", real.join(named).display());
        assert!(said.starts_with(&wanted), "{bad}: {said}");
        assert!(bind_unix(&base.path().join(bad).join("s")).is_err_and(|e| e.to_string() == said), "{bad}");
    }
    assert!(refusal("round/run").unwrap().contains("too many symlinks"));
    assert!(refusal("file/run").unwrap().contains("file: an ancestor of the socket's directory is not a directory"));
    assert!(refusal("t").unwrap().contains("t: the socket's directory is writable by group or others"));
    assert!(bind_unix(&base.path().join("w/new/s")).is_err() && !base.path().join("w/new").exists());

    // Seen by a daemon of another uid, what this account owns is another account's.
    if own != 0 {
        let said = check_socket_dir(&base.path().join("good/a/run"), own + 1).unwrap_err().to_string();
        let wanted = format!("is owned by uid {own}, neither root nor the daemon's uid {}", own + 1);
        assert!(said.contains("an ancestor of the socket's directory") && said.contains(&wanted), "{said}");
    }
}

#[test]
fn a_settings_file_is_read_whole_or_refused() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        path
    };
    let spec = "socket = \"/run/p-layer/p-layer.sock\"\nlisten = \"127.0.0.1:3100\"\nadmin_group = \"wheel\"\nuser_group = \"staff\"\nsample_interval = \"250ms\"\n\n[[debug_wrapper]]\nid = \"ltrace-net\"\ncommand = \"/usr/bin/ltrace -e socket+connect -o {out}\"\n";
    let cfg = Config::load(&file("spec.toml", spec), true).unwrap();
    assert_eq!(
        (cfg.sample_interval, cfg.listen.unwrap().port(), cfg.debug_wrapper.len()),
        (Duration::from_millis(250), 3100, 1)
    );

    let defaults = Config::load(&dir.path().join("absent.toml"), false).unwrap();
    assert_eq!(
        (defaults.socket.to_str(), defaults.listen, defaults.sample_interval),
        (Some("/run/p-layer/p-layer.sock"), None, Duration::from_secs(1))
    );
    assert!(Config::load(&dir.path().join("absent.toml"), true).is_err());

    let long = format!("user_group = {:?}\n", "g".repeat(257));
    for (name, text) in [
        ("public.toml", "listen = \"0.0.0.0:3100\"\n"),
        ("unknown.toml", "colour = \"red\"\n"),
        ("twice.toml", "admin_group = \"a\"\nadmin_group = \"b\"\n"),
        ("zero.toml", "sample_interval = \"0s\"\n"),
        ("priority.toml", "max_user_priority = 90\n"),
        ("space.toml", "user_group = \"real time\"\n"),
        ("tab.toml", "user_group = \"rt\\t\"\n"),
        ("colon.toml", "user_group = \"rt:x\"\n"),
        ("nul.toml", "user_group = \"rt\\u0000\"\n"),
        ("long.toml", long.as_str()),
    ] {
        let e = Config::load(&file(name, text), true).unwrap_err();
        assert!(e.contains(name) && !e.contains("0.0.0.0") && !e.contains("red"), "{e}");
        assert_eq!(text.starts_with("user_group"), e.contains("user_group: not a group name"), "{e}");
    }
    for text in ["", "user_group = \"\"\n", "user_group = \"no-such-group-p-layer\"\n"] {
        Config::load(&file("group.toml", text), true).unwrap();
    }
}

#[test]
fn sample_interval_under_100ms_is_refused_naming_key_value_and_floor() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, text: &str| {
        let path = dir.path().join(name);
        fs::write(&path, text).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        path
    };
    let e = Config::load(&file("fast.toml", "sample_interval = \"99ms\"\n"), true).unwrap_err();
    assert!(e.contains("sample_interval") && e.contains("99ms") && e.contains("100ms"), "{e}");
    let cfg = Config::load(&file("floor.toml", "sample_interval = \"100ms\"\n"), true).unwrap();
    assert_eq!(cfg.sample_interval, Duration::from_millis(100));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn player_format_json_prints_the_record_the_route_serves() {
    let Some(w) = World::start().await else { return };
    for (args, route) in [
        (&["host"][..], "/api/host"),
        (&["threads", "--kind", "irq"][..], "/api/threads?kind=irq"),
        (&["irqs"][..], "/api/irqs"),
        (&["kernel"][..], "/api/kernel"),
    ] {
        let (code, out, err) = w.player(&[args, &["--format", "json"]].concat()).await;
        assert_eq!(code, Some(0), "{args:?}: {err}");
        let printed: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(printed, w.get(route).await, "{args:?}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn player_tables_show_a_hostile_name_without_letting_it_break_a_line() {
    let Some(w) = World::start().await else { return };
    let (code, out, err) = w.player(&["threads"]).await;
    assert_eq!(code, Some(0), "{err}");
    assert_clean_in("player threads", &out.replace('\n', ""));
    let record = w.get("/api/threads").await;
    let rows = record["threads"].as_array().unwrap().len() + record["unreadable"].as_array().unwrap().len();
    assert_eq!(out.lines().count(), 1 + rows, "{out}");
    let escaped = p_ermit::text::escape(PROBE_ALL).text;
    let odd = format!("odd{escaped}");
    let line = out.lines().find(|l| l.contains(&odd)).unwrap_or_else(|| panic!("no row shows {odd}: {out}"));
    assert!(line.ends_with(&format!("/bin/odd {escaped}")), "{line}");
    for view in ["host", "irqs", "kernel"] {
        let (code, out, err) = w.player(&[view]).await;
        assert_eq!(code, Some(0), "{view}: {err}");
        assert_clean_in(view, &out.replace('\n', ""));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn player_refuses_a_filter_the_route_refuses_with_its_message_and_exit_4() {
    let Some(w) = World::start().await else { return };
    for (args, message) in [
        (["--kind", "daemon"], "kind is one of user, kernel"),
        (["--policy", "fast"], "policy is one of other, fifo"),
        (["--cpu", "two"], "cpu is a number"),
        (["--unit", "a.service"], "the unit filter is not built"),
    ] {
        let (code, out, err) = w.player(&[&["threads"][..], &args].concat()).await;
        assert_eq!((code, out.as_str()), (Some(4), ""), "{args:?}: {err}");
        assert!(err.contains("refused /api/threads: filter: ") && err.contains(message), "{args:?}: {err}");
    }
}

#[tokio::test]
async fn player_without_a_daemon_exits_3_naming_the_socket() {
    let base = tempfile::tempdir().unwrap();
    fs::set_permissions(base.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let sock = base.path().join("absent.sock");
    let config = base.path().join("p-layer.toml");
    put(&config, &format!("socket = {:?}\n", sock.to_str().unwrap()));
    for view in ["host", "threads", "irqs", "kernel"] {
        let (code, out, err) = player(&[view], &config).await;
        assert_eq!((code, out.as_str()), (Some(3), ""), "{view}: {err}");
        assert!(err.contains(&sock.display().to_string()) && err.contains("is `player serve` running?"), "{err}");
    }
}
