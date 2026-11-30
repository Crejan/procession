//! `player service` as `serve` builds it from a settings file, against a scripted broker (`p_act::service::broker_testkit`:
//! TLS 1.3 on a Unix socket, the site's CA behind every approval and clearance, one frozen clock) and the real daemon code
//! serving a p-roc fixture tree on a real Unix socket. No TCP: the listener with TLS is p-act's and is not run here.
//! Needs `ssh-keygen`, and a directory where Unix sockets can be bound (/tmp/claude, else /tmp or the temporary directory;
//! where a bind is refused with EPERM a test says SKIPPED, and fails when PLAYER_TESTS_STRICT is set).

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use p_act::service::broker_testkit::{Conn, Offer, ScriptedBroker, Site, TestTls};
use p_act::service::outcome::Outcome;
use p_act::service::{Approver, BrokerLink, Handled, Timing, ToolCall};
use p_act::sign::{Signer, sign_call, signature_to_base64};
use p_act::{Call, CallContent, CallId, Document as _, ServiceId, Timestamp};
use p_layer::server::{AppState, bind_unix, serve_unix};
use p_layer::service::settings::Settings;
use p_layer::service::{SERVICE_NAME, Service, run};
use p_layer::view::Sampler;
use p_roc::Root;
use serde_json::Value;

const HOST: &str = "player.test";

const TIMING: Timing = Timing {
    ping: Duration::from_millis(100),
    silence: Duration::from_secs(60),
    tick: Duration::from_millis(10),
    io: Duration::from_secs(2),
    pause: Duration::from_millis(50),
    window: Duration::from_millis(400),
};

fn skipped<T>(why: &str) -> Option<T> {
    eprintln!("SKIPPED: {why}");
    assert!(std::env::var_os("PLAYER_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
    None
}

/// A new directory with a path short enough for a Unix socket, mode 0700 whatever the umask; removed when dropped.
fn short_dir() -> Option<tempfile::TempDir> {
    let dir = [PathBuf::from("/tmp/claude"), PathBuf::from("/tmp"), std::env::temp_dir()]
        .into_iter()
        .filter(|d| d.is_dir())
        .find_map(|d| {
            tempfile::Builder::new().prefix("ps").tempdir_in(d).ok().filter(|t| t.path().as_os_str().len() <= 80)
        })?;
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    Some(dir)
}

fn put(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
}

/// A host with four CPUs, 2 and 3 isolated.
fn fixture(base: &Path) -> Root {
    let (proc, sys) = (base.join("proc"), base.join("sys"));
    put(&proc.join("cmdline"), "BOOT_IMAGE=/vmlinuz isolcpus=2-3 quiet\n");
    put(&proc.join("loadavg"), "0.42 0.30 0.25 2/345 6789\n");
    put(&proc.join("stat"), "cpu  400 0 0 3600 0 0 0 0 0 0\ncpu0 100 0 0 900 0 0 0 0 0 0\ncpu1 100 0 0 900\n");
    let cpu = sys.join("devices/system/cpu");
    put(&cpu.join("online"), "0-3\n");
    put(&cpu.join("isolated"), "2-3\n");
    for (n, siblings) in [(0, "0-1"), (1, "0-1"), (2, "2-3"), (3, "2-3")] {
        let topo = cpu.join(format!("cpu{n}/topology"));
        put(&topo.join("physical_package_id"), "0\n");
        put(&topo.join("core_id"), &format!("{}\n", n / 2));
        put(&topo.join("thread_siblings_list"), siblings);
    }
    // jan's process (uid 1000, two threads), eva's (uid 2000), and one of a uid with no account.
    for (pid, tid, uid, comm) in [
        (100, 100, 1000, "jan-main"),
        (100, 101, 1000, "jan-worker"),
        (200, 200, 2000, "eva-secret"),
        (300, 300, 3000, "nobody"),
    ] {
        let dir = proc.join(format!("{pid}/task/{tid}"));
        let mut f = vec!["0".to_string(); 50];
        f[0] = "S".into();
        f[36] = "1".into();
        put(&dir.join("stat"), &format!("{tid} ({comm}) {}", f.join(" ")));
        put(
            &dir.join("status"),
            &format!(
                "Tgid:\t{pid}\nPid:\t{tid}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\nGid:\t100\t100\t100\t100\nGroups:\t100\nCpus_allowed_list:\t0-3\nvoluntary_ctxt_switches:\t1\nnonvoluntary_ctxt_switches:\t0\n"
            ),
        );
        put(&proc.join(format!("{pid}/cmdline")), &format!("/bin/{comm}\0--token\0{comm}-arg\0"));
    }
    Root::new(proc, sys, base.join("dev"))
}

/// The account names of the fixture's uids: no account resolves them on the machine that runs the tests.
fn names(uid: u32) -> Option<String> {
    match uid {
        1000 => Some("jan".into()),
        2000 => Some("eva".into()),
        _ => None,
    }
}

/// The daemon's own code on `sock`, on a runtime of its own; stops with the value.
struct Daemon {
    _runtime: tokio::runtime::Runtime,
    _stop: tokio::sync::watch::Sender<bool>,
}

fn daemon(base: &Path, sock: &Path) -> Option<Daemon> {
    let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let root = fixture(&base.join("tree"));
    let listener = match runtime.block_on(async { bind_unix(sock) }) {
        Ok(listener) => listener,
        Err(e) if e.raw_os_error() == Some(1) => return skipped(&format!("cannot bind a Unix socket here: {e}")),
        Err(e) => panic!("bind_unix {}: {e}", sock.display()),
    };
    let state = Arc::new(AppState::new(Sampler::new(root, Duration::from_millis(500)), Duration::from_secs(1)));
    let (stop, rx) = tokio::sync::watch::channel(false);
    runtime.spawn(serve_unix(state, listener, rx));
    Some(Daemon { _runtime: runtime, _stop: stop })
}

fn keygen(args: &[&str]) {
    let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("these tests need ssh-keygen");
    assert!(out.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn key(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path.to_str().unwrap()]);
    path
}

/// The host's SSH host certificate, by a CA of its own, as the site's converge leaves it: readable by everyone.
fn host_certificate(dir: &Path, host_key: &Path) -> PathBuf {
    let ca = key(dir, "ssh-ca");
    let public = format!("{}.pub", host_key.display());
    let names = format!("{HOST},player.home.test");
    keygen(&["-q", "-h", "-s", ca.to_str().unwrap(), "-I", "h", "-n", &names, "-V", "20200101Z:20990101Z", &public]);
    let cert = PathBuf::from(format!("{}-cert.pub", host_key.display()));
    fs::set_permissions(&cert, fs::Permissions::from_mode(0o644)).unwrap();
    cert
}

/// jan's agent: a key certified by jan's delegation key, as pledge issues it.
fn agent(dir: &Path) -> Signer {
    let delegation = key(dir, "jan-delegation");
    let path = key(dir, "agent-jan");
    let public = format!("{}.pub", path.display());
    keygen(&[
        "-q",
        "-s",
        delegation.to_str().unwrap(),
        "-I",
        "jan",
        "-n",
        "jan",
        "-V",
        "20200101Z:20990101Z",
        "-O",
        "clear",
        &public,
    ]);
    Signer::certified(path).unwrap()
}

/// The service as `player service serve` builds it from its settings file, its broker link dialling the scripted broker.
struct Rig {
    site: Site,
    broker: ScriptedBroker,
    service: Service,
    agent: Signer,
    log: Arc<Mutex<Vec<String>>>,
    sock: PathBuf,
    settings: Settings,
    dir: tempfile::TempDir,
}

impl Rig {
    /// `None` where no Unix socket can be bound here.
    fn new(script: impl FnOnce(&Site) -> Box<dyn Fn(&mut Conn) + Send + Sync>) -> Option<Rig> {
        let Some(dir) = short_dir() else { return skipped("cannot make a directory short enough for a Unix socket") };
        let p = dir.path();
        let host_key = key(p, "host");
        p_act::service::setup::run(&host_key, HOST, &p.join("player"), SERVICE_NAME).expect("setup");
        let tls = TestTls::new("broker.test");
        let site = Site::new("jan");
        let broker = ScriptedBroker::start_with(tls.server(), tls.root_pem().to_owned(), script(&site));
        let host_cert = host_certificate(p, &host_key);
        let root = p.join("root.pem");
        let ca = p.join("site-ca.pub");
        put(&root, tls.root_pem());
        put(&ca, &format!("{}\n", site.site_ca_line()));
        let sock = p.join("d.sock");
        let text = serde_json::json!({
            "host": HOST,
            "service_key": p.join("player/service-key"),
            "used_dir": p.join("used"),
            "max_waiting": 4,
            "broker": {"address": "broker.test:8443", "server_name": "broker.test", "tls_root": root, "site_ca": ca},
            "daemon_socket": sock,
            "url": "https://player.test:8444/mcp",
            "host_cert": host_cert,
        })
        .to_string();
        let settings = Settings::parse(&text).unwrap();
        let shared = settings.shared().unwrap();
        let Approver::Broker(settled) = shared.approver() else { panic!("the broker approver") };
        let link = BrokerLink::with_connector(settled, broker.connector(), TIMING).unwrap();
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&log);
        let mut service = run::build(&settings, Box::new(move |line: &str| sink.lock().unwrap().push(line.to_owned())))
            .unwrap()
            .with_broker_link(link)
            .with_clock(site.service_clock());
        service.actions.names = Box::new(names);
        let agent = agent(p);
        Some(Rig { site, broker, service, agent, log, sock, settings, dir })
    }

    /// One call of jan's agent: what the agent is told, and the service's log line for it.
    fn call(&self, action: &str, params: &[&str]) -> (Outcome, String) {
        static COUNTER: AtomicU64 = AtomicU64::new(1);
        let id = format!("{:08x}-0000-4000-8000-{:012x}", std::process::id(), COUNTER.fetch_add(1, Ordering::SeqCst));
        let params: Vec<String> = params.iter().map(ToString::to_string).collect();
        let call = Call::compose(&CallContent {
            id: CallId::parse(&id).unwrap(),
            deadline: Timestamp::from_unix(self.site.now() + 30).unwrap(),
            service: ServiceId { host: HOST.into(), name: SERVICE_NAME.into() },
            action: action.into(),
            params: params.clone(),
            claim: None,
        })
        .unwrap();
        let sig = signature_to_base64(&sign_call(&self.agent, &call).unwrap());
        let bytes = base64::engine::general_purpose::STANDARD.encode(call.as_bytes());
        let name = action.replace(' ', "_");
        let tool = ToolCall { name: &name, params: &params, claim: None, call: &bytes, call_sig: &sig };
        match self.service.handle(&tool, &AtomicBool::new(false)) {
            Handled::Outcome { outcome, id: got } => {
                assert_eq!(got, id);
                (outcome, self.log.lock().unwrap().last().cloned().unwrap_or_default())
            }
            other => panic!("not an outcome: {other:?}"),
        }
    }
}

/// Every submit approved by the person's automatic key, with a fresh clearance.
fn approving(site: &Site) -> Box<dyn Fn(&mut Conn) + Send + Sync> {
    let site = site.clone();
    Box::new(move |conn: &mut Conn| {
        let submit = conn.submit();
        conn.send(&Offer::automatic(&site, &submit).line(&submit));
        conn.wait_for("\"type\":\"ack\"", Duration::from_secs(30));
    })
}

fn record(outcome: &Outcome) -> Value {
    let Outcome::Done { rc: 0, answer } = outcome else { panic!("not done: {outcome:?}") };
    assert_eq!(answer.lines().count(), 1, "one record: {answer}");
    serde_json::from_str(answer.lines().next().unwrap()).unwrap()
}

#[test]
fn a_cleared_call_for_player_host_returns_the_daemons_record_read_from_its_socket() {
    let Some(rig) = Rig::new(approving) else { return };
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    let (outcome, line) = rig.call("player host", &[]);
    let host = record(&outcome);
    assert_eq!(host["schema_version"], 1, "{host}");
    let roles: Vec<&str> = host["cpus"].as_array().unwrap().iter().map(|c| c["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["housekeeping", "housekeeping", "isolated", "isolated"], "{host}");
    assert!(line.contains("outcome=done") && line.contains("approval=automatic"), "{line}");
    assert_eq!((rig.broker.connections(), rig.broker.count("submit")), (1, 1));
}

#[test]
fn an_argument_outside_the_allowed_set_is_refused_before_anybody_is_asked() {
    let Some(rig) = Rig::new(approving) else { return };
    for (action, params) in [
        ("player threads", &["unit=a.service"][..]),
        ("player threads", &["kind=irq", "kind=user"]),
        ("player host", &["kind=irq"]),
    ] {
        let (outcome, line) = rig.call(action, params);
        assert_eq!(outcome, Outcome::Refused(p_act::service::outcome::Why::Invalid), "{action} {params:?}: {line}");
        assert!(line.contains("params-not-accepted"), "{line}");
    }
    assert_eq!(rig.broker.connections(), 0, "the broker was not asked");
}

/// The socket file a daemon that died leaves: bound, never listened on, closed. Not a dropped `UnixListener`: on macOS std
/// sets close-on-exec only after `socket()`, so a child that another test's thread spawns in that window inherits the
/// listener and keeps it listening after the drop. A socket that never listened refuses whoever holds a copy of it.
fn stale_socket(path: &Path) {
    use std::os::unix::ffi::OsStrExt;
    let bytes = path.as_os_str().as_bytes();
    // SAFETY: plain calls on a descriptor of our own; the address is zeroed and filled within its bounds.
    unsafe {
        let fd = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
        assert!(fd >= 0, "socket: {}", std::io::Error::last_os_error());
        let mut address: libc::sockaddr_un = std::mem::zeroed();
        address.sun_family = libc::AF_UNIX as libc::sa_family_t;
        assert!(bytes.len() < address.sun_path.len(), "{} is too long for a socket", path.display());
        for (to, from) in address.sun_path.iter_mut().zip(bytes) {
            *to = *from as libc::c_char;
        }
        let length = std::mem::size_of::<libc::sockaddr_un>() as libc::socklen_t;
        let bound = libc::bind(fd, (&raw const address).cast(), length);
        let error = std::io::Error::last_os_error();
        libc::close(fd);
        assert_eq!(bound, 0, "bind {}: {error}", path.display());
    }
}

#[test]
fn a_call_that_never_reached_the_daemon_is_unavailable_with_the_socket_in_the_log_and_the_service_stays_up() {
    let Some(rig) = Rig::new(approving) else { return };
    let (outcome, line) = rig.call("player host", &[]);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(line.contains(&format!("daemon:{}:connect:", rig.sock.display())), "{line}");
    // A socket file that nobody listens on: refused, not absent.
    stale_socket(&rig.sock);
    let refused = UnixStream::connect(&rig.sock).unwrap_err();
    assert_eq!(refused.kind(), std::io::ErrorKind::ConnectionRefused, "{refused}");
    let (outcome, line) = rig.call("player kernel", &[]);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(line.contains(&format!("daemon:{}:connect:", rig.sock.display())), "{line}");
    // The same service, once the daemon is there.
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    let (outcome, line) = rig.call("player host", &[]);
    assert_eq!(record(&outcome)["schema_version"], 1, "{line}");
}

#[test]
fn a_call_written_to_the_daemon_without_a_complete_answer_failed() {
    let Some(rig) = Rig::new(approving) else { return };
    let listener = match std::os::unix::net::UnixListener::bind(&rig.sock) {
        Ok(listener) => listener,
        Err(e) if e.raw_os_error() == Some(1) => {
            return skipped::<()>(&format!("cannot bind a Unix socket here: {e}")).unwrap_or_default();
        }
        Err(e) => panic!("bind {}: {e}", rig.sock.display()),
    };
    // Reads the whole request, then closes without a byte of answer.
    let daemon = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut reader = std::io::BufReader::new(stream);
        while !request.ends_with(b"\r\n\r\n") {
            let n = std::io::BufRead::read_until(&mut reader, b'\n', &mut request).unwrap();
            assert_ne!(n, 0, "the request ended early: {}", String::from_utf8_lossy(&request));
        }
        String::from_utf8(request).unwrap()
    });
    let (outcome, line) = rig.call("player host", &[]);
    assert!(daemon.join().unwrap().starts_with("GET /api/host HTTP/1.0\r\n"));
    assert_eq!(outcome, Outcome::Failed, "{line}");
    assert!(line.contains(&format!("daemon:{}:not-http", rig.sock.display())), "{line}");
}

#[test]
fn the_threads_view_through_the_service_shows_only_the_persons_own_processes() {
    let Some(rig) = Rig::new(approving) else { return };
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    let (outcome, line) = rig.call("player threads", &[]);
    let Outcome::Done { answer, .. } = &outcome else { panic!("not done: {outcome:?} {line}") };
    let threads = record(&outcome);
    let tids: Vec<u64> = threads["threads"].as_array().unwrap().iter().map(|t| t["tid"].as_u64().unwrap()).collect();
    assert_eq!(tids.len(), 2, "{threads}");
    assert!(tids.contains(&100) && tids.contains(&101), "{threads}");
    assert_eq!(threads["person"], "jan");
    assert_eq!(threads["unreadable"], serde_json::json!([]));
    for other in ["eva", "nobody", "2000", "3000"] {
        assert!(!answer.contains(other), "{other} in {answer}");
    }
    // A filter does not reach past the person: eva's thread by its own name is not there either.
    let (outcome, _) = rig.call("player threads", &["text=eva"]);
    assert_eq!(record(&outcome)["threads"], serde_json::json!([]));
}

/// One canned answer of the change socket to the act it was sent; `None` closes without a byte.
type Canned = fn(&p_layer::act::Request) -> Option<String>;

fn http(status: &str, body: &str) -> Option<String> {
    Some(format!("HTTP/1.0 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()))
}

fn refused(class: &str) -> Option<String> {
    let body =
        serde_json::json!({"schema_version": 1, "error": {"check": "some_check", "class": class, "message": "m"}});
    http("422 Unprocessable Entity", &body.to_string())
}

/// A change socket at `path` that answers one connection per canned answer, in order: it reads the whole act, which
/// must parse as the daemon parses it, and gives back the acts it read.
fn change_socket(path: &Path, answers: Vec<Canned>) -> Option<std::thread::JoinHandle<Vec<p_layer::act::Request>>> {
    let listener = match std::os::unix::net::UnixListener::bind(path) {
        Ok(listener) => listener,
        Err(e) if e.raw_os_error() == Some(1) => return skipped(&format!("cannot bind a Unix socket here: {e}")),
        Err(e) => panic!("bind {}: {e}", path.display()),
    };
    Some(std::thread::spawn(move || {
        answers
            .into_iter()
            .map(|answer| {
                use std::io::{BufRead, Read, Write};
                let (stream, _) = listener.accept().unwrap();
                let mut reader = std::io::BufReader::new(stream);
                let mut length = 0;
                loop {
                    let mut line = String::new();
                    reader.read_line(&mut line).unwrap();
                    if let Some(n) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                        length = n.trim().parse().unwrap();
                    }
                    if line == "\r\n" {
                        break;
                    }
                }
                let mut body = vec![0; length];
                reader.read_exact(&mut body).unwrap();
                let act =
                    p_layer::act::parse(&body).unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&body)));
                if let Some(text) = answer(&act) {
                    reader.get_mut().write_all(text.as_bytes()).unwrap();
                }
                act
            })
            .collect()
    }))
}

#[test]
fn each_answer_of_the_change_socket_gives_its_outcome() {
    use p_act::service::outcome::Why;
    let Some(rig) = Rig::new(approving) else { return };
    let nice = ["4242", "4243", "987654", "worker", "0", "5"];
    let (outcome, line) = rig.call("player set nice", &nice);
    assert_eq!(outcome, Outcome::Unavailable, "no change socket: {line}");
    assert!(line.contains(":connect:"), "{line}");

    let done: Canned = |act| {
        let body = serde_json::json!({"schema_version": 1, "result": "done", "call_id": act.call_id, "knob": "nice",
                                      "from": 0, "to": 5, "effective": 5});
        http("200 OK", &body.to_string())
    };
    let cases: Vec<(Canned, Outcome, &str)> = vec![
        (|_| refused("refused/not-allowed"), Outcome::Refused(Why::NotAllowed), "daemon:refused:some_check"),
        (|_| refused("refused/invalid"), Outcome::Refused(Why::Invalid), "daemon:refused:some_check"),
        (|_| refused("unavailable"), Outcome::Unavailable, "daemon:refused:some_check"),
        (|_| refused("refused/try-later"), Outcome::Unavailable, ":status:422:some_check"),
        (
            |_| http("400 Bad Request", r#"{"schema_version":1,"error":{"check":"malformed","message":"m"}}"#),
            Outcome::Unavailable,
            ":status:400:malformed",
        ),
        (
            |_| http("500 Internal Server Error", r#"{"schema_version":1,"error":{"check":"failed","message":"m"}}"#),
            Outcome::Failed,
            ":status:500:failed",
        ),
        (|_| http("200 OK", "not a record"), Outcome::Failed, ":answer:not-done"),
        (|_| None, Outcome::Failed, ":not-http"),
    ];
    let path = p_layer::server::change_socket_path(&rig.sock);
    let answers = std::iter::once(done).chain(cases.iter().map(|c| c.0)).collect();
    let Some(socket) = change_socket(&path, answers) else { return };

    let (outcome, line) = rig.call("player set nice", &nice);
    let record = record(&outcome);
    assert_eq!((record["result"].as_str(), record["effective"].as_i64()), (Some("done"), Some(5)), "{line}");
    for (_, expected, logged) in &cases {
        let (outcome, line) = rig.call("player set nice", &nice);
        assert_eq!(&outcome, expected, "{line}");
        assert!(line.contains(logged), "{logged}: {line}");
    }
    let acts = socket.join().unwrap();
    assert_eq!(acts.len(), cases.len() + 1);
    let first = &acts[0];
    assert_eq!((first.login.as_str(), first.tgid, first.tid, first.start_time), ("jan", 4242, 4243, 987_654));
    assert_eq!(first.comm, "worker");
}

/// The listener's part is the test's (no TCP port can be bound here): what is checked of it is the address asked.
#[test]
fn status_is_ready_only_when_the_daemon_answers_the_broker_settings_load_and_the_listener_accepts() {
    let Some(rig) = Rig::new(approving) else { return };
    let asked = Mutex::new(Vec::new());
    let accepts = |yes: bool| {
        let asked = &asked;
        move |address: std::net::SocketAddr| {
            asked.lock().unwrap().push(address.to_string());
            yes
        }
    };
    let no_daemon = run::readiness(&rig.settings, &accepts(true)).unwrap_err();
    assert!(no_daemon.starts_with("not ready: the daemon at "), "{no_daemon}");
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    let no_listener = run::readiness(&rig.settings, &accepts(false)).unwrap_err();
    assert!(no_listener.starts_with("not ready: nothing accepts on 127.0.0.1:8444"), "{no_listener}");
    assert!(run::readiness(&rig.settings, &accepts(true)).unwrap().contains("ready"));
    let mut broken = rig.settings.clone();
    broken.broker.site_ca = rig.dir.path().join("absent.pub");
    let no_broker = run::readiness(&broken, &accepts(true)).unwrap_err();
    assert!(no_broker.starts_with("not ready: the broker settings: broker.site_ca"), "{no_broker}");
    assert_eq!(*asked.lock().unwrap(), ["127.0.0.1:8444", "127.0.0.1:8444"], "asked only once the rest was ready");
}

/// The way of the service's entry to its broker, as `connect` says it, over the settings `serve` would use.
fn sender(
    settings: &Settings,
    connect: impl Fn() -> std::io::Result<Box<dyn p_act::broker_tls::Wire>> + Send + Sync + 'static,
) -> p_act::service::EntrySender {
    let link = |broker: &p_act::service::Broker| BrokerLink::with_connector(broker, Box::new(connect), TIMING);
    run::entry_sender(settings, Box::new(|_: &str| ()), link).unwrap().expect("the settings name an entry")
}

#[test]
fn a_service_whose_broker_takes_no_entry_serves_all_the_same() {
    let Some(rig) = Rig::new(approving) else { return };
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    // A broker that cannot be reached, and one on which the attempt hangs, on the thread `serve` starts.
    for hang in [Duration::ZERO, Duration::from_secs(600)] {
        let (tell, asked) = std::sync::mpsc::channel();
        let connect = move || {
            let _ = tell.send(());
            std::thread::sleep(hang);
            Err(std::io::ErrorKind::ConnectionRefused.into())
        };
        sender(&rig.settings, connect).start().unwrap();
        asked.recv_timeout(Duration::from_secs(30)).expect("the entry was tried");
        let (outcome, line) = rig.call("player host", &[]);
        assert_eq!(record(&outcome)["schema_version"], 1, "{line}");
    }
}

#[test]
fn status_says_how_entering_ended_and_is_as_ready_as_without() {
    let Some(rig) = Rig::new(approving) else { return };
    let Some(_daemon) = daemon(rig.dir.path(), &rig.sock) else { return };
    let line = |settings: &Settings| run::entry_line(settings);
    assert!(line(&rig.settings).unwrap().contains("not known"), "{:?}", line(&rig.settings));
    let now = Timestamp::now().unwrap();
    sender(&rig.settings, || Err(std::io::ErrorKind::ConnectionRefused.into())).step(now);
    let said = line(&rig.settings).unwrap();
    assert!(said.contains("NOT entered") && said.contains("connect:connection-refused"), "{said}");
    assert!(run::readiness(&rig.settings, &|_| true).is_ok());
    let mut without = rig.settings.clone();
    (without.url, without.host_cert) = (None, None);
    assert_eq!(line(&without), None);
    assert!(run::entrant(&without).unwrap().is_none(), "nothing is sent");
}

#[test]
fn check_says_whether_the_entry_can_be_made() {
    let Some(rig) = Rig::new(approving) else { return };
    let path = rig.dir.path().join("player.json");
    let write = |settings: serde_json::Value| put(&path, &settings.to_string());
    let p = rig.dir.path();
    let settings = serde_json::json!({
        "host": HOST,
        "service_key": p.join("player/service-key"),
        "used_dir": p.join("used"),
        "broker": {"address": "broker.test:8443", "server_name": "broker.test",
                   "tls_root": p.join("root.pem"), "site_ca": p.join("site-ca.pub")},
        "url": "https://player.test:8444/mcp",
        "host_cert": p.join("host-cert.pub"),
    });
    write(settings.clone());
    let lines = run::check(Some(path.clone())).unwrap();
    assert!(lines.iter().any(|l| l.contains("entry in the broker's list can be made")), "{lines:?}");
    let other = key(p, "other-host");
    let mut wrong = settings.clone();
    wrong["host_cert"] = host_certificate_of(p, &other).to_str().unwrap().into();
    write(wrong);
    let error = run::check(Some(path.clone())).unwrap_err();
    assert!(error.contains("by the key host_cert certifies"), "{error}");
    let mut without = settings;
    let members = without.as_object_mut().unwrap();
    for member in ["url", "host_cert"] {
        members.remove(member);
    }
    write(without);
    let lines = run::check(Some(path)).unwrap();
    assert!(lines.iter().any(|l| l.contains("no entry in the broker's list")), "{lines:?}");
}

/// A host certificate for another key than the host's, by the CA that is there.
fn host_certificate_of(dir: &Path, host_key: &Path) -> PathBuf {
    let sub = dir.join("other");
    fs::create_dir(&sub).unwrap();
    host_certificate(&sub, host_key)
}
