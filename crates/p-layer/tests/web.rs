//! `player web`: what makes the session sign. The durable property of the slice:
//! `a_change_from_a_page_needs_the_session_secret`.
//!
//! The delegation is a real one (made with `ssh-keygen`, read by `p_act::pact::bundle` as `pledge agents start` writes it),
//! the session is the library's own on a real socket, and the service is the transport that records what is sent to it
//! and answers a call as the service does.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::pact::bundle::Bundle;
use p_act::pact::catalogue::Catalogue;
use p_act::pact::mcp::Context;
use p_act::pact::rt::{SystemClock, SystemRandomSource};
use p_act::pact::transport::{Memory, Transport};
use p_act::pact::{Service, Settings};
use p_act::service::Actions as _;
use p_act::{Call, Timestamp};
use p_layer::service::PlayerActions;
use p_layer::web::{SESSION_HEADER, Session, bind, serve};
use serde_json::{Value, json};

const HOST: &str = "player.test";

fn keygen(args: &[&str]) {
    let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("these tests need ssh-keygen");
    assert!(out.status.success(), "ssh-keygen {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

/// The bundle `pledge agents start` writes for `person`: the configuration line, the agent's key, its certificate.
fn bundle(dir: &Path, person: &str) -> Vec<u8> {
    let (delegation, agent) = (dir.join("delegation"), dir.join("agent"));
    for key in [&delegation, &agent] {
        keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", key.to_str().unwrap()]);
    }
    let public = format!("{}.pub", agent.display());
    keygen(&[
        "-q",
        "-s",
        delegation.to_str().unwrap(),
        "-I",
        "agent",
        "-n",
        person,
        "-V",
        "20200101Z:20990101Z",
        "-O",
        "clear",
        "-O",
        "extension:groups@procession=admins",
        &public,
    ]);
    let config = format!(
        r#"{{"v":1,"services":[{{"host":"{HOST}","name":"player","url":"http://127.0.0.1:1/"}}],"deadline_seconds":120}}"#
    );
    let key = std::fs::read_to_string(&agent).unwrap();
    let cert = std::fs::read_to_string(format!("{}-cert.pub", agent.display())).unwrap();
    format!("{config}\n{key}{}\n", cert.trim_end()).into_bytes()
}

/// What the service answers to a call: done, for the call it was given.
fn done(request: &Value) -> Value {
    let call =
        Call::parse(STANDARD.decode(request["params"]["_meta"]["procession/call"].as_str().unwrap()).unwrap()).unwrap();
    let first = json!({"type": "outcome", "outcome": "done", "id": call.id().as_str(), "rc": 0}).to_string();
    let record = json!({"schema_version": 1, "result": "done"}).to_string();
    json!({"jsonrpc": "2.0", "id": request["id"], "result": {"content": [{"type": "text", "text": first}, {"type": "text", "text": record}], "isError": false}})
}

struct Rig {
    _dir: tempfile::TempDir,
    _runtime: tokio::runtime::Runtime,
    transport: Arc<Memory>,
    socket: PathBuf,
    secret: String,
    /// What `player web` prints for port 8080.
    address: String,
}

impl Rig {
    fn new() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let bytes = bundle(dir.path(), "alice");
        let key = Bundle::parse(&bytes, Timestamp::now().unwrap()).unwrap().key;
        let services = vec![Service { host: HOST.into(), name: "player".into(), url: "http://127.0.0.1:1/".into() }];
        let listing = PlayerActions::new(dir.path().join("daemon.sock")).listing();
        let transport = Arc::new(Memory::new(move |_, request, _| {
            Ok(if request["method"] == "tools/list" {
                json!({"jsonrpc": "2.0", "id": request["id"], "result": {"tools": listing}})
            } else {
                done(request)
            })
        }));
        let settings = Settings::new(120, Some(1));
        let (catalogue, dropped) = Catalogue::build(&services, &settings, &*transport);
        assert!(dropped.is_empty(), "{dropped:?}");
        let shared: Box<dyn Transport> = Box::new(Arc::clone(&transport));
        let ctx = Context::new(
            services,
            catalogue,
            key,
            settings,
            shared,
            Box::new(SystemClock),
            Box::new(SystemRandomSource::default()),
            Box::new(|_| {}),
        );
        let session = Arc::new(Session::new(Arc::new(ctx), dir.path().join("daemon.sock"), HOST.into()));
        let address = session.address(8080);
        let secret = address.split_once('#').unwrap().1.to_owned();
        let socket = dir.path().join("web.sock");
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = runtime.block_on(async { bind(&socket) }).unwrap();
        runtime.spawn(serve(listener, session, std::future::pending()));
        Rig { _dir: dir, _runtime: runtime, transport, socket, secret, address }
    }

    /// One request on the session's socket as a page of the browser makes it; the status and the body.
    fn request(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        self.request_as("localhost:8080", method, path, headers, body)
    }

    /// [`Rig::request`] of a page whose address names `authority`: its `Host`, and the `Origin` of its own scheme.
    fn request_as(
        &self,
        authority: &str,
        method: &str,
        path: &str,
        headers: &[(&str, &str)],
        body: &str,
    ) -> (u16, String) {
        let mut head = format!("{method} {path} HTTP/1.0\r\nHost: {authority}\r\nOrigin: http://{authority}\r\n");
        for (name, value) in headers {
            head.push_str(&format!("{name}: {value}\r\n"));
        }
        head.push_str(&format!("Content-Length: {}\r\n\r\n{body}", body.len()));
        let mut stream = UnixStream::connect(&self.socket).unwrap();
        stream.write_all(head.as_bytes()).unwrap();
        let mut answer = String::new();
        stream.read_to_string(&mut answer).unwrap();
        let status = answer.split(' ').nth(1).unwrap().parse().unwrap();
        (status, answer.split_once("\r\n\r\n").map_or_else(String::new, |(_, body)| body.to_owned()))
    }

    /// The calls sent to the service so far (the listings are not calls).
    fn calls(&self) -> Vec<Value> {
        self.transport.sent().into_iter().map(|(_, request)| request).filter(|r| r["method"] == "tools/call").collect()
    }
}

const FORM_TYPE: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

/// Each act a page makes: its form, the tool of the service it becomes, and the call's parameters by position.
const ACTS: [(&str, &str, &[&str]); 12] = [
    (
        "tool=nice&pid=4242&tid=4243&start=987654&comm=worker&from=0&to=5",
        "player_set_nice",
        &["4242", "4243", "987654", "worker", "0", "5"],
    ),
    ("tool=start&ws=lab&unit=a.service", "player_start", &["lab", "a.service"]),
    ("tool=stop&ws=lab&unit=a.service", "player_stop", &["lab", "a.service"]),
    ("tool=restart&ws=lab&unit=a.service", "player_restart", &["lab", "a.service"]),
    ("tool=enable&ws=lab&unit=a.service", "player_enable", &["lab", "a.service"]),
    ("tool=enable_replace&ws=lab&unit=a.service", "player_enable_replace", &["lab", "a.service"]),
    ("tool=disable&ws=lab&unit=a.service", "player_disable", &["lab", "a.service"]),
    (
        "tool=unit_tune&ws=lab&unit=a.service&affinity=0-1&policy=&priority=&nice=5",
        "player_tune_unit",
        &["lab", "a.service", "0-1", "", "", "5"],
    ),
    ("tool=debug&ws=lab&unit=a.service&preset=strace", "player_debug", &["lab", "a.service", "strace"]),
    ("tool=debug_clear&ws=lab&unit=a.service", "player_debug_clear", &["lab", "a.service"]),
    ("tool=undo&id=3f1c2a4e", "player_undo", &["3f1c2a4e"]),
    ("tool=undo&id=", "player_undo", &[]),
];

#[test]
fn a_change_from_a_page_needs_the_session_secret() {
    let rig = Rig::new();
    // Without the secret, with another, and with the secret in the one place a page of another site could put it
    // (the address): nothing is signed, whichever act the form asks for.
    for (form, _, _) in ACTS {
        for headers in [
            vec![FORM_TYPE],
            vec![FORM_TYPE, (SESSION_HEADER, "not-the-secret")],
            vec![FORM_TYPE, (SESSION_HEADER, "")],
        ] {
            let (status, _) = rig.request("POST", "/web/act", &headers, form);
            assert_eq!(status, 403, "{form}: {headers:?}");
        }
        let (status, _) = rig.request("POST", &format!("/web/act?{}", rig.secret), &[FORM_TYPE], form);
        assert_eq!(status, 403, "{form}");
        // A page of another site is refused before the secret is looked at.
        let (status, _) = rig.request(
            "POST",
            "/web/act",
            &[FORM_TYPE, (SESSION_HEADER, &rig.secret), ("Sec-Fetch-Site", "cross-site")],
            form,
        );
        assert_eq!(status, 403, "{form}");
    }
    // The daemon's own change routes are not the session's: a change reaches the service only through `/web/act`.
    for path in ["/api/threads/4243/tuning", "/api/units/lab/a.service/start", "/api/changes/3f1c2a4e/revert"] {
        let (status, _) = rig.request("POST", path, &[(SESSION_HEADER, &rig.secret)], "{}");
        assert_eq!(status, 405, "{path}");
    }
    assert!(rig.calls().is_empty(), "nothing was signed: {:?}", rig.calls());

    // With the secret: one call each, for the tool of the act, with the form's values by position.
    for (n, (form, tool, params)) in ACTS.into_iter().enumerate() {
        let (status, body) = rig.request("POST", "/web/act", &[FORM_TYPE, (SESSION_HEADER, &rig.secret)], form);
        assert_eq!(status, 200, "{form}: {body}");
        assert!(body.contains("done"), "{form}: {body}");
        let calls = rig.calls();
        assert_eq!(calls.len(), n + 1, "{form}: {calls:?}");
        assert_eq!(calls[n]["params"]["name"], tool, "{form}");
        assert_eq!(calls[n]["params"]["arguments"]["params"], json!(params), "{form}");
    }
}

#[test]
fn the_address_player_web_prints_names_the_one_loopback_address_the_documented_forward_binds() {
    let rig = Rig::new();
    // The documented forward is `ssh -o ExitOnForwardFailure=yes -L 127.0.0.1:PORT:SOCKET`, so the address is that one.
    let authority = rig.address.strip_prefix("http://127.0.0.1:").expect("the address names 127.0.0.1");
    let authority = format!("127.0.0.1:{}", authority.split_once('/').unwrap().0);
    // A page opened at it sends this Host and this Origin, and the session serves it, a change included.
    let (status, _) = rig.request_as(&authority, "GET", "/assets/session.js", &[], "");
    assert_eq!(status, 200);
    let form = "tool=start&ws=lab&unit=a.service";
    let headers = [FORM_TYPE, (SESSION_HEADER, rig.secret.as_str())];
    let (status, body) = rig.request_as(&authority, "POST", "/web/act", &headers, form);
    assert_eq!(status, 200, "{body}");
}

/// A `player web` process that is ended when the test ends, however it ends.
struct Running(std::process::Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// What a process of the same uid can do to `player web` while it holds the delegated key: the real program, started
/// as `ssh` starts it, with the bundle on standard input. Its core files have size 0 (on Linux read from the process's
/// limits, elsewhere from the program not reporting that it could not set the limit) and, on Linux only, it is not
/// dumpable (a same-uid process may not open its memory; shown only for a user other than root, who opens any
/// process's memory).
#[test]
fn player_web_cannot_be_dumped() {
    use std::io::BufRead as _;
    use std::os::unix::process::CommandExt as _;
    let dir = tempfile::tempdir().unwrap();
    let bytes = bundle(dir.path(), "alice");
    let socket = dir.path().join("web.sock");
    let mut command = Command::new(env!("CARGO_BIN_EXE_player"));
    command.args(["web", "--port", "8080", "--socket"]).arg(&socket);
    let log = dir.path().join("web.err");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(std::fs::File::create(&log).unwrap());
    // The program under test runs under kernel limits: 120 s of CPU and 1 MiB of any file it writes.
    // SAFETY: the closure runs in the forked child before `exec` and calls only `setrlimit`, which is async-signal-safe.
    unsafe {
        command.pre_exec(|| {
            for (resource, value) in [(libc::RLIMIT_CPU, 120), (libc::RLIMIT_FSIZE, 1 << 20)] {
                let limit = libc::rlimit { rlim_cur: value, rlim_max: value };
                if libc::setrlimit(resource, &limit) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    let mut web = Running(command.spawn().expect("player web starts"));
    web.0.stdin.take().unwrap().write_all(&bytes).unwrap();
    // The address is printed after the bundle is read: from here the key is in the process's memory.
    let mut address = String::new();
    std::io::BufReader::new(web.0.stdout.as_mut().unwrap()).read_line(&mut address).unwrap();
    assert!(address.starts_with("http://127.0.0.1:8080/#"), "player web did not start: {address:?}");

    // The program hardens itself before it reads the bundle and reports what it could not do, so by now its log says.
    let said = std::fs::read_to_string(&log).unwrap();
    assert!(
        !said.contains("could not disable core files") && !said.contains("could not make the process not dumpable"),
        "player web could not harden itself: {said}"
    );
    if !cfg!(target_os = "linux") {
        // No /proc: a successful `setrlimit(RLIMIT_CORE, 0)`, which the program would have reported, is what is seen.
        return;
    }
    let pid = web.0.id();
    let limits = std::fs::read_to_string(format!("/proc/{pid}/limits")).unwrap();
    let core = limits.lines().find(|l| l.starts_with("Max core file size")).expect("the limits name core files");
    let fields: Vec<&str> = core.split_whitespace().collect();
    assert_eq!((fields.get(4), fields.get(5)), (Some(&"0"), Some(&"0")), "{core}");
    if p_ermit::peer::own_uid() == 0 {
        eprintln!("player_web_cannot_be_dumped: as root only the core limit was checked");
        return;
    }
    let mem = std::fs::File::open(format!("/proc/{pid}/mem"));
    assert_eq!(
        mem.err().map(|e| e.kind()),
        Some(std::io::ErrorKind::PermissionDenied),
        "a process of the same user can open the memory of player web"
    );
}
