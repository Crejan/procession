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
        let secret = session.address(8080).split_once('#').unwrap().1.to_owned();
        let socket = dir.path().join("web.sock");
        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let listener = runtime.block_on(async { bind(&socket) }).unwrap();
        runtime.spawn(serve(listener, session, std::future::pending()));
        Rig { _dir: dir, _runtime: runtime, transport, socket, secret }
    }

    /// One request on the session's socket as a page of the browser makes it; the status and the body.
    fn request(&self, method: &str, path: &str, headers: &[(&str, &str)], body: &str) -> (u16, String) {
        let mut head = format!("{method} {path} HTTP/1.0\r\nHost: localhost:8080\r\nOrigin: http://localhost:8080\r\n");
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

const FORM: &str = "tool=nice&pid=4242&tid=4243&start=987654&comm=worker&from=0&to=5";
const FORM_TYPE: (&str, &str) = ("Content-Type", "application/x-www-form-urlencoded");

#[test]
fn a_change_from_a_page_needs_the_session_secret() {
    let rig = Rig::new();
    // Without the secret, with another, and with the secret in the one place a page of another site could put it
    // (the address): nothing is signed.
    for headers in
        [vec![FORM_TYPE], vec![FORM_TYPE, (SESSION_HEADER, "not-the-secret")], vec![FORM_TYPE, (SESSION_HEADER, "")]]
    {
        let (status, _) = rig.request("POST", "/web/act", &headers, FORM);
        assert_eq!(status, 403, "{headers:?}");
    }
    let (status, _) = rig.request("POST", &format!("/web/act?{}", rig.secret), &[FORM_TYPE], FORM);
    assert_eq!(status, 403);
    // A page of another site is refused before the secret is looked at.
    let (status, _) = rig.request(
        "POST",
        "/web/act",
        &[FORM_TYPE, (SESSION_HEADER, &rig.secret), ("Sec-Fetch-Site", "cross-site")],
        FORM,
    );
    assert_eq!(status, 403);
    // The daemon's own change routes are not the session's: a change reaches the service only through `/web/act`.
    let (status, _) = rig.request("POST", "/api/threads/4243/tuning", &[(SESSION_HEADER, &rig.secret)], "{}");
    assert_eq!(status, 405);
    assert!(rig.calls().is_empty(), "nothing was signed: {:?}", rig.calls());

    // With the secret: one call, for the tool of the knob, with the form's values by position.
    let (status, body) = rig.request("POST", "/web/act", &[FORM_TYPE, (SESSION_HEADER, &rig.secret)], FORM);
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("done"), "{body}");
    let calls = rig.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert_eq!(calls[0]["params"]["name"], "player_set_nice");
    assert_eq!(calls[0]["params"]["arguments"]["params"], json!(["4242", "4243", "987654", "worker", "0", "5"]));
}
