//! `pledge setup`, `pledge status` and `pledge --version` of the real program, with a home, sockets and a `PATH` of the
//! test's own: never the person's `claude`, `~/.pact` or `~/.claude`.

mod common;

use std::ffi::OsString;
use std::fs;
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::{PATIENCE, PLEDGE, Server, pty_usable, text};
use p_ermit::pty::{Options, Session};
use p_ledge::control::{Client, ClientError};
use p_ledge::enrolment::Enrolment;
use p_ledge::setup_code::{SetupCode, Tagged};
use serde_json::{Value, json};

const CODE: &str = "TEST-CODE-ONLY-2345";
const PROMPT: &str = "One-time code (it is not shown): ";

/// The example bundle, sealed again so that it is good until 2099 and names a broker where nothing listens.
fn bundle() -> Vec<u8> {
    let envelope: Value = serde_json::from_slice(include_bytes!("../contrib/kim-harbor.pledge")).expect("json");
    let doc = STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64");
    let mut doc: Value = serde_json::from_slice(&doc).expect("json");
    doc["expires"] = "2099-01-01T00:00:00Z".into();
    doc["broker"]["address"] = "127.0.0.1:1".into();
    let doc = doc.to_string();
    let code = SetupCode::parse(CODE).expect("code");
    let mac = code.tag(Tagged::PledgeSetup, doc.as_bytes());
    json!({"doc": STANDARD.encode(&doc), "mac": STANDARD.encode(mac)}).to_string().into_bytes()
}

/// A `pledge serve`, a home, and stand-ins for `claude` and `pact`.
struct Desk {
    server: Server,
    bundle: PathBuf,
}

impl Desk {
    fn new(name: &str) -> Self {
        Self::on(Server::start(name, None))
    }

    fn on(server: Server) -> Self {
        let bundle_file = server._dir.join("kim-harbor.pledge");
        fs::write(&bundle_file, bundle()).expect("bundle");
        for dir in ["home", "bin"] {
            fs::create_dir(server._dir.join(dir)).expect("dir");
        }
        let args = server._dir.join("args");
        for program in ["claude", "pact"] {
            let path = server._dir.join("bin").join(program);
            fs::write(&path, format!("#!/bin/sh\nprintf '%s\\n' {program} \"$@\" > '{}'\n", args.display()))
                .expect("write");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).expect("chmod");
        }
        Self { server, bundle: bundle_file }
    }

    fn args(&self) -> Vec<OsString> {
        vec![
            "setup".into(),
            self.bundle.clone().into(),
            "--state-dir".into(),
            self.server.state.clone().into(),
            "--socket-dir".into(),
            self.server.sockets.clone().into(),
        ]
    }

    /// `pledge setup` on a terminal that echoes what is typed, unless pledge turns that off.
    fn on_terminal(&self) -> Session {
        let options = Options::new(PLEDGE)
            .args(self.args())
            .clear_env()
            .env("PATH", self.server._dir.join("bin"))
            .env("HOME", self.server._dir.join("home"))
            .echo(true);
        Session::spawn(options).expect("pty")
    }

    fn enrolment(&self) -> PathBuf {
        self.server._dir.join("kim-harbor.enrolment")
    }

    /// Everything `pledge serve` wrote up to and including a line with `until`. `wait_for` drops what comes before.
    fn written_until(&self, until: &str) -> String {
        let mut written = String::new();
        while !written.contains(until) {
            let line = self.server.lines.recv_timeout(PATIENCE);
            written += &line.unwrap_or_else(|e| panic!("no {until:?} ({e}) in:\n{written}"));
            written.push('\n');
        }
        written
    }

    /// Nothing was made, and nobody was asked.
    fn untouched(&self) {
        assert!(!self.enrolment().exists() && !self.server._dir.join("args").exists());
        assert!(!self.server.state.join("config.json").exists());
        assert_eq!(self.server.ok(&["keys", "list"]), "");
        while let Ok(line) = self.server.lines.try_recv() {
            assert!(!line.contains("set up pledge"), "{line}");
        }
    }
}

/// `config.json` as it names the person and the broker of [`bundle`].
fn configured() -> Vec<u8> {
    let envelope: Value = serde_json::from_slice(&bundle()).expect("json");
    let doc = STANDARD.decode(envelope["doc"].as_str().expect("doc")).expect("base64");
    let doc: Value = serde_json::from_slice(&doc).expect("json");
    let broker = json!({
        "address": doc["broker"]["address"], "server_name": doc["broker"]["server_name"], "site": doc["site"],
        "tls_root": doc["tls_root"], "site_ca": doc["approvals_ca"], "ssh_ca": doc["ssh_ca"],
    });
    json!({"person": doc["person"], "broker": broker}).to_string().into_bytes()
}

#[test]
fn pledge_serves_without_the_broker_link_when_no_connection_key_counts() {
    // `start_with` fails unless all three sockets are bound.
    let mut desk = Desk::on(Server::start_with("no-connection-key", None, |state, _| {
        let config = state.join("config.json");
        fs::write(&config, configured()).expect("config.json");
        fs::set_permissions(&config, fs::Permissions::from_mode(0o600)).expect("chmod");
    }));
    desk.written_until("pledge: a broker is configured and no connection key counts");
    let recorded = desk.server.history().iter().filter(|e| e["event"] == "broker-link-not-started").count();
    assert_eq!(recorded, 1);
    let control = desk.server.sockets.join("control.sock");
    let call = |command: &str, args: Value| Client::connect(&control).expect("connects").call(command, args);
    // A broker that cannot be reached: never a delegation of pledge's own.
    let refused = call("agents.start", json!({}));
    assert!(matches!(&refused, Err(ClientError::Refused(why)) if why == "broker-unavailable"), "{refused:?}");
    // The remedies need a running serve: a key is made and retired, and setup starts the link without a new start.
    desk.server.answer("y\ny\ny\n");
    let key = call("keys.create", json!({"purpose": "connection"})).expect("made");
    call("keys.retire", json!({"fingerprint": key["fingerprint"]})).expect("retired");
    let bundle = STANDARD.encode(fs::read(&desk.bundle).expect("bundle"));
    call("setup", json!({"bundle": bundle, "code": CODE})).expect("set up");
    desk.written_until("pledge: cannot reach the broker");
}

#[test]
fn without_a_terminal_setup_is_refused_whatever_stands_in_a_pipe_an_argument_or_a_variable() {
    let desk = Desk::new("setup-no-tty");
    let mut child = common::spawn(
        Command::new(PLEDGE)
            .args(desk.args())
            .env("PLEDGE_CODE", CODE)
            .env("HOME", desk.server._dir.join("home"))
            .env("PATH", desk.server._dir.join("bin"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped()),
    );
    let _ = child.stdin.take().expect("stdin").write_all(format!("{CODE}\n").as_bytes());
    let out = common::finish("pledge setup without a terminal", child);
    assert_eq!(out.status.code(), Some(4), "{}", text(&out));
    assert!(text(&out).contains("no terminal") && !text(&out).contains("2345"), "{}", text(&out));
    // The code where it does not belong is refused, and not repeated.
    let out = desk.server.pledge(&["setup", "kim-harbor.pledge", CODE]);
    assert_eq!(out.status.code(), Some(2), "{}", text(&out));
    assert!(!text(&out).contains(CODE), "{}", text(&out));
    desk.untouched();
}

/// Every file below `dir`, as text.
fn all_text(dir: &Path) -> String {
    let mut found = String::new();
    for entry in fs::read_dir(dir).expect("dir") {
        let path = entry.expect("entry").path();
        if path.is_dir() {
            found += &all_text(&path);
        } else if path.is_file() {
            found += &String::from_utf8_lossy(&fs::read(&path).expect("read"));
        }
    }
    found
}

#[test]
fn the_code_is_in_no_file_and_in_nothing_pledge_serve_writes_and_the_link_starts_without_a_restart() {
    let mut desk = Desk::new("setup-log");
    let bundle = STANDARD.encode(fs::read(&desk.bundle).expect("bundle"));
    let control = desk.server.sockets.join("control.sock");
    let call = |code: &str| {
        Client::connect(&control).expect("connects").call("setup", json!({"bundle": bundle, "code": code}))
    };
    for (code, expected) in [("TEST-CODE-ONLY-2346", "tag-mismatch"), ("TEST-C0DE-ONLY-2345", "bad-code")] {
        let refused = call(code);
        assert!(matches!(&refused, Err(ClientError::Refused(why)) if why == expected), "{refused:?}");
    }
    desk.server.answer("n\ny\n");
    let declined = call(CODE);
    assert!(matches!(&declined, Err(ClientError::Refused(why)) if why == "presence-denied"), "{declined:?}");
    let reply = call(CODE).expect("set up");
    assert!(reply["enrolment"].is_string());
    let written = desk.written_until("pledge: cannot reach the broker");
    assert!(written.contains("set up pledge for kim"), "from before the first question on: {written}");
    let everything = format!("{reply}{written}{}", all_text(&desk.server.state)).to_uppercase();
    for form in ["TEST-CODE", "TESTCODE", "TEST CODE", "ONLY-2345", "TEST-C0DE"] {
        assert!(!everything.contains(form), "{form}");
    }
    let status: Value = serde_json::from_str(&desk.server.ok(&["status", "--format", "json"])).expect("json");
    assert_eq!((status["person"].as_str(), status["site"].as_str()), (Some("kim"), Some("harbor")));
    assert!(desk.server.ok(&["status"]).contains("broker: 127.0.0.1:1 (page.example), not connected"));
    assert!(desk.server.ok(&["history", "--verify"]).contains("setup site=harbor person=kim"));

    // Set up as it is, it answers the bundle again with the keys there are.
    let kept = |desk: &Desk| {
        let config = fs::read(desk.server.state.join("config.json")).expect("config.json");
        (config, desk.server.ok(&["keys", "list"]), all_text(&desk.server.state.join("keys")))
    };
    let before = kept(&desk);
    desk.server.answer("y\n");
    let again = call(CODE).expect("named again");
    assert_eq!(again["again"], true);
    assert_eq!(kept(&desk), before);
    let written = desk.written_until("the administrator enrols them again");
    assert!(written.contains("name the four existing keys of kim to the site harbor again"), "{written}");
    let file = STANDARD.decode(again["enrolment"].as_str().expect("enrolment")).expect("base64");
    let request = Enrolment::open(&file, &SetupCode::parse(CODE).expect("code")).expect("opens");
    assert!(before.1.contains(&request.keys.connection.to_string()), "{}", before.1);
    assert!(desk.server.ok(&["history", "--verify"]).contains("setup-again site=harbor person=kim"));
    let everything = format!("{again}{written}{}", all_text(&desk.server.state)).to_uppercase();
    assert!(!everything.contains("TEST-CODE") && !everything.contains("TESTCODE"));
}

#[test]
fn on_a_terminal_the_code_is_typed_without_echo_and_the_setup_is_made() {
    if !pty_usable() {
        return;
    }
    let mut desk = Desk::new("setup-tty");
    let mut terminal = desk.on_terminal();
    terminal.read_until(PROMPT, PATIENCE).expect("prompt");
    // A slip, taken back with the keys a person has.
    terminal.type_text("WRONG\u{15}TEST-CODE-ONLY-234X\u{7f}5").expect("type");
    terminal.type_line("").expect("type");
    terminal.read_until("within 60 seconds", PATIENCE).expect("asks in pledge serve");
    let question = desk.written_until("set up pledge for kim at the site harbor");
    assert!(question.contains("confirmed, automatic, delegation and connection"), "{question}");
    desk.server.answer("y\n");
    let shown = terminal.read_until("work.sock", PATIENCE).expect("done");
    assert!(shown.contains("pledge is set up for kim at the site harbor."), "{shown}");
    assert!(shown.contains("Registering pact with Claude Code, running: "), "{shown}");
    assert_eq!(terminal.wait(PATIENCE).expect("ends").code(), Some(0));
    let raw = String::from_utf8_lossy(terminal.raw()).into_owned();
    for typed in ["TEST", "CODE-ONLY", "WRONG"] {
        assert!(!raw.contains(typed), "the code is not shown: {raw:?}");
    }
    let file = fs::read(desk.enrolment()).expect("written");
    let request = Enrolment::open(&file, &SetupCode::parse(CODE).expect("code")).expect("opens");
    assert_eq!((request.site.as_str(), request.person.as_str()), ("harbor", "kim"));
    let socket = desk.server._dir.join("home").join(".pact/work.sock");
    assert_eq!(
        fs::read_to_string(desk.server._dir.join("args")).expect("claude ran"),
        format!("claude\nmcp\nadd\n--scope\nuser\napprovals\n--\npact\nstdio\n--socket\n{}\n", socket.display())
    );
    // What the running pledge says now, and nothing of it anywhere in the record or in what pledge serve wrote.
    let status: Value = serde_json::from_str(&desk.server.ok(&["status", "--format", "json"])).expect("json");
    assert_eq!((status["person"].as_str(), status["site"].as_str()), (Some("kim"), Some("harbor")));
    assert!(desk.server.ok(&["status"]).contains("broker: 127.0.0.1:1 (page.example), not connected"));
    let record = fs::read_to_string(desk.server.state.join("record.jsonl")).expect("record");
    let written = format!("{question}{}", desk.server.lines.try_iter().collect::<Vec<_>>().join("\n"));
    assert!(record.contains("\"event\":\"setup\""), "{record}");
    for form in ["TEST-CODE", "TESTCODE", "ONLY-2345"] {
        assert!(!record.contains(form) && !written.contains(form), "{form}");
    }
}

#[test]
fn a_wrong_code_and_ctrl_c_at_the_prompt_make_nothing() {
    if !pty_usable() {
        return;
    }
    let desk = Desk::new("setup-wrong");
    let mut terminal = desk.on_terminal();
    terminal.read_until(PROMPT, PATIENCE).expect("prompt");
    terminal.type_line("TEST-CODE-ONLY-2346").expect("type");
    terminal.read_until("do not belong together", PATIENCE).expect("refused");
    assert_eq!(terminal.wait(PATIENCE).expect("ends").code(), Some(4));
    let mut terminal = desk.on_terminal();
    terminal.read_until(PROMPT, PATIENCE).expect("prompt");
    terminal.type_text("TEST\u{3}").expect("type");
    terminal.read_until("stopped", PATIENCE).expect("stopped");
    assert_eq!(terminal.wait(PATIENCE).expect("ends").code(), Some(4));
    desk.untouched();
}

#[test]
fn status_names_the_socket_pledge_serve_has_whatever_the_command_finds_in_its_environment() {
    let server = Server::start_in("socket", "a run");
    let status = |extra: &[&str]| {
        let out = common::run(
            server
                .command(&[&["status"], extra].concat())
                .env("XDG_RUNTIME_DIR", "/nonexistent/xdg")
                .env("TMPDIR", "/nonexistent/tmp"),
        );
        assert!(out.status.success(), "{}", text(&out));
        String::from_utf8(out.stdout).expect("UTF-8")
    };
    let data: Value = serde_json::from_str(&status(&["--format", "json"])).expect("json");
    let named = PathBuf::from(data["agent_socket"].as_str().expect("the path"));
    assert!(named.is_absolute() && named.ends_with("a run/agent.sock"), "{named:?}");
    assert_eq!(named.canonicalize().expect("it is there"), server.agent().canonicalize().expect("the socket"));
    assert!(status(&[]).contains(&format!("\nSSH agent socket: {}\n", named.display())));
}

#[test]
fn the_version_names_the_commit_and_whether_it_is_a_release() {
    for flag in ["--version", "-V"] {
        let out = common::run(Command::new(PLEDGE).arg(flag));
        let text = String::from_utf8(out.stdout).expect("UTF-8");
        let release = match env!("RELEASE_TAG") {
            "" => "no release".to_owned(),
            tag => format!("release {tag}"),
        };
        let expected = format!("pledge {} ({release}, built from {})\n", env!("CARGO_PKG_VERSION"), env!("BUILT_FROM"));
        assert_eq!(text, expected);
    }
}
