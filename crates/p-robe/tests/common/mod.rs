//! Shared by the stage-1 runs: the world on disk, the real `pledge serve`, `pact` over
//! this crate's MCP layer in process, and what the model is told.
#![allow(dead_code, unused_imports)]

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_act::exchange::{
    Answer, ClearancePolicy, LineReader, Message, Outcome as Answered, PledgeReason, Refused, Submit, write_message,
};
use p_act::pact::bundle::Bundle;
use p_act::pact::catalogue::Catalogue;
use p_act::pact::mcp::{Context, call_once};
use p_act::pact::rt::{SystemClock, SystemRandomSource};
use p_act::pact::transport::{CancelToken, Transport, TransportError};
use p_act::pact::{Service as PactService, Settings};
use p_act::rating::Rating;
use p_act::sign::{PublicKey, Signer, sign_request, signature_from_base64};
use p_act::{Call, Request, Timestamp};
use p_robe::mcp::{HttpRequest, Mcp};
use p_robe::runner::InProcess;
use p_robe::service::{Service, Settings as ServiceSettings};
use p_robe::store::UsedStore;
use p_robe::{pledge, rate, setup};
use serde_json::{Value, json};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::ops::{Deref, DerefMut};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub const HOST: &str = "a.example";

// ---- the world on disk -----------------------------------------------------------

/// The directory of one run, removed when the guard is dropped (also on failure). Whatever uses it, a child process
/// included, must be gone before the guard is: declare the guard first, so that it drops last.
pub fn dir_for(name: &str) -> crate::scratch::Scratch {
    crate::scratch::for_sockets(&format!("s1-{name}"))
}

/// Writes a file that a program's rules will judge (pledge's `config.json`: no group or other write bit) with
/// mode 0600, created that way: **nothing here leans on the umask**, which is 0002 for an account that has a
/// group of its own name (Debian's default).
pub fn write_private(path: &Path, bytes: &[u8]) {
    use std::os::unix::fs::OpenOptionsExt;
    let _ = fs::remove_file(path);
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).unwrap();
    file.write_all(bytes).unwrap();
    // `mode` is reduced by the umask but never raised: say it again.
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

/// Prints, for every entry of pledge's record that answers or holds a request that reached it on `service.sock`,
/// the peer pledge read (user, process, program), and **asserts** that the peer is there and that its user is
/// the one this test runs as: that pledge read the peer of `service.sock` on this system. A `lost` entry was
/// written at a start, not by a connection, and has none.
pub fn check_peers(history: &[Value]) {
    // SAFETY: `geteuid` has no preconditions.
    let uid = u64::from(unsafe { libc::geteuid() });
    let mut seen = 0;
    for entry in history.iter().filter(|e| (e["type"] == "received" || e["type"] == "request") && e["result"] != "lost")
    {
        let what = format!("{} {} call={}", entry["type"], entry["result"], entry["call"]);
        let peer = &entry["peer"];
        assert!(peer["uid"].is_u64(), "pledge's record has no peer for: {what}\n{entry}");
        assert_eq!(
            peer["uid"].as_u64(),
            Some(uid),
            "the peer's user is not the one this test runs as: {what}\n{entry}"
        );
        eprintln!(
            "peer: {what} uid={} pid={} program={}",
            peer["uid"],
            peer["pid"],
            peer["program"].as_str().unwrap_or("(not readable)")
        );
        seen += 1;
    }
    assert!(seen > 0, "no entry of pledge's record reached it on service.sock");
}

pub fn keygen(args: &[&str]) {
    let out = Command::new("ssh-keygen").args(args).stdin(Stdio::null()).output().expect("ssh-keygen");
    assert!(
        out.status.success(),
        "ssh-keygen {args:?}: {}\n  standard output: {}\n  standard error: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// The commit this test binary was built from, if the build line said (`PROBE_BUILT_FROM=... cargo test`).
pub const BUILT_FROM: Option<&str> = option_env!("PROBE_BUILT_FROM");
// (`build.rs` sets it from git when the build line does not: "unknown" only without git.)

/// Whether a binary built from `built` is the one that was expected (`PROBE_EXPECT_BUILT_FROM`): a run that
/// states what it expects does not go on with another binary, the one left from an earlier build.
///
/// # Errors
/// What differs, in words.
pub fn build_matches(built: Option<&str>, expect: Option<&str>) -> Result<(), String> {
    match (built, expect) {
        (_, None) => Ok(()),
        (Some(built), Some(expect)) if built == expect => Ok(()),
        (built, Some(expect)) => Err(format!(
            "this is a stale test binary: it was built from {}, the checkout is at {expect}",
            built.unwrap_or("an unknown commit (built without PROBE_BUILT_FROM)")
        )),
    }
}

/// Says what this binary was built from, and stops if the run expected another.
pub fn check_build() {
    eprintln!("test binary built from: {}", BUILT_FROM.unwrap_or("unknown (PROBE_BUILT_FROM was not set)"));
    if let Err(why) = build_matches(BUILT_FROM, std::env::var("PROBE_EXPECT_BUILT_FROM").ok().as_deref()) {
        panic!("{why}");
    }
}

/// Which file a program of this workspace is: the one `given` (what the run said in `variable`; the scripts take
/// it from cargo's own output), else `classic` (next to this test's `deps` directory).
///
/// # Errors
/// That the file is not there, in words.
pub fn resolve_binary(given: Option<std::ffi::OsString>, classic: PathBuf, variable: &str) -> Result<PathBuf, String> {
    match given {
        Some(path) => {
            let path = PathBuf::from(path);
            if path.is_file() {
                Ok(path)
            } else {
                Err(format!("{variable} names {}, which is not a file", path.display()))
            }
        }
        None if classic.exists() => Ok(classic),
        None => Err(format!(
            "{} is not there: build it with `cargo build --workspace --features p-robe/test-verbs,p-act/pact-tls`, or name it in {variable}",
            classic.display()
        )),
    }
}

/// A program of this workspace that the test starts, as [`resolve_binary`] finds it.
///
/// Where it is by default: in the directory of `probe` (`CARGO_BIN_EXE_probe`, which cargo gives this test at
/// compile time as the path of the built binary: the profile's directory of the workspace, **whatever layout cargo
/// keeps its test executables in**, and not derived from where this test executable happens to be). A run that
/// copies the test elsewhere (as `a3` does, for another user) names the program in `variable`.
pub fn workspace_binary(variable: &str, name: &str) -> PathBuf {
    let probe = Path::new(env!("CARGO_BIN_EXE_probe"));
    let classic = probe.parent().expect("probe has a directory").join(name);
    // Not named by the run: the one in the profile's directory is **built from this checkout first**, once per test
    // process (cargo does nothing when it is fresh), so that a binary left from an earlier commit is never the one that
    // runs (the owner's machine, and a false `pledge:malformed` from a pledge older than the request's form, were both this).
    if std::env::var_os(variable).is_none() {
        build_fresh(name);
    }
    resolve_binary(std::env::var_os(variable), classic, variable).unwrap_or_else(|why| panic!("{why}"))
}

/// Builds `name` (`pledge` of `p-ledge`, `pact` of `p-act` with its feature) in the profile this test runs in.
fn build_fresh(name: &str) {
    use std::sync::{Mutex, OnceLock};
    static BUILT: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    let built = BUILT.get_or_init(|| Mutex::new(Vec::new()));
    let mut done = built.lock().unwrap();
    if done.iter().any(|n| n == name) {
        return;
    }
    let (package, extra): (&str, &[&str]) = match name {
        "pledge" => ("p-ledge", &[]),
        // With its https client: stage 2 reaches `probe serve` over TLS; plain http is unchanged.
        "pact" => ("p-act", &["--features", "pact-tls"]),
        "page" => ("p-age", &[]),
        other => panic!("no package is known for the program {other}"),
    };
    let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
    let probe = Path::new(env!("CARGO_BIN_EXE_probe"));
    let release = probe.parent().and_then(Path::file_name).is_some_and(|n| n == "release");
    let mut build = Command::new(cargo);
    build
        .args(["build", "-p", package, "--bin", name, "--offline"])
        .args(extra)
        .current_dir(env!("CARGO_MANIFEST_DIR"));
    if release {
        build.arg("--release");
    }
    let status = build.status().unwrap_or_else(|e| panic!("cannot run cargo to build {name}: {e}"));
    assert!(status.success(), "cargo build -p {package} --bin {name} failed");
    done.push(name.to_string());
}

/// `pledge`: `PROBE_PLEDGE_BIN`, or `target/debug/pledge` next to this test's `deps` directory.
pub fn pledge_binary() -> PathBuf {
    workspace_binary("PROBE_PLEDGE_BIN", "pledge")
}

/// `pact`: `PROBE_PACT_BIN`, or the one built beside `probe` (with `pact-tls`).
pub fn pact_binary() -> PathBuf {
    workspace_binary("PROBE_PACT_BIN", "pact")
}

/// `page`: `PROBE_PAGE_BIN`, or the one built beside `probe`.
pub fn page_binary() -> PathBuf {
    workspace_binary("PROBE_PAGE_BIN", "page")
}

/// `pact call TOOL ARGUMENTS < bundle`: the normalised result, as a JSON value.
pub fn pact_call(bundle: &[u8], tool: &str, arguments: &Value) -> Value {
    let mut child = Command::new(pact_binary())
        .args(["call", tool, &arguments.to_string()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start pact: {e}"));
    child.stdin.take().unwrap().write_all(bundle).unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "pact {tool}: {}\n  standard output: {}\n  standard error: {}",
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("not JSON: {}", String::from_utf8_lossy(&out.stdout)))
}

/// `N` different loopback ports nobody holds, for programs that bind them themselves (the settings refuse port 0): bound
/// together and let go. `None`, with SKIPPED said, where no TCP port can be bound; under `PACT_REQUIRE_TCP=1` that fails
/// instead.
pub fn free_ports<const N: usize>() -> Option<[u16; N]> {
    let held: Vec<std::net::TcpListener> = match (0..N).map(|_| std::net::TcpListener::bind("127.0.0.1:0")).collect() {
        Ok(held) => held,
        Err(e) => {
            assert!(
                std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
                "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
            );
            eprintln!("SKIPPED: this environment does not allow binding a TCP port: {e}");
            return None;
        }
    };
    Some(std::array::from_fn(|i| held[i].local_addr().unwrap().port()))
}

/// A child that is killed and reaped when dropped, so that a test that panics leaves none running.
#[derive(Debug)]
pub struct Reaped(Child);

impl Deref for Reaped {
    type Target = Child;
    fn deref(&self) -> &Child {
        &self.0
    }
}

impl DerefMut for Reaped {
    fn deref_mut(&mut self) -> &mut Child {
        &mut self.0
    }
}

impl Drop for Reaped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `command` with standard output and error read line by line (`out: ` and `err: ` before each) into the receiver.
pub fn spawn_reading(command: &mut Command, program: &Path) -> (Reaped, Receiver<String>) {
    let child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("cannot start {}: {e}", program.display()));
    let mut child = Reaped(child);
    let (tx, lines) = mpsc::channel();
    let (out, err) = (child.stdout.take().unwrap(), child.stderr.take().unwrap());
    let tx2 = tx.clone();
    std::thread::spawn(move || {
        BufReader::new(out).lines().map_while(Result::ok).for_each(|l| drop(tx.send(format!("out: {l}"))))
    });
    std::thread::spawn(move || {
        BufReader::new(err).lines().map_while(Result::ok).for_each(|l| drop(tx2.send(format!("err: {l}"))))
    });
    (child, lines)
}

/// Waits (up to 30 seconds) for a line of the program's output that contains `needle` (its readiness line); if it exits
/// or the time passes first, panics with everything it wrote.
pub fn wait_for_line(child: &mut Child, lines: &Receiver<String>, needle: &str, what: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    let mut seen = Vec::new();
    loop {
        if let Ok(line) = lines.recv_timeout(Duration::from_millis(100)) {
            if line.contains(needle) {
                return;
            }
            seen.push(line);
        }
        if child.try_wait().ok().flatten().is_some() || Instant::now() > deadline {
            start_failed_after(child, lines, seen, what);
        }
    }
}

/// Panics with everything a program that did not start said: its exit status (or that it is still running)
/// and every line it wrote to standard output and standard error. A start failure always comes with the
/// program's own words.
pub fn start_failed(child: &mut Child, lines: &Receiver<String>, what: &str) -> ! {
    start_failed_after(child, lines, Vec::new(), what)
}

/// As [`start_failed`], with the lines already read from `lines` (`seen`) put first.
fn start_failed_after(child: &mut Child, lines: &Receiver<String>, seen: Vec<String>, what: &str) -> ! {
    std::thread::sleep(Duration::from_millis(300)); // what it wrote last, and its readers, get a moment
    let status = match child.try_wait() {
        Ok(Some(status)) => format!("exited: {status}"),
        Ok(None) => "still running".to_string(),
        Err(e) => format!("status unknown: {e}"),
    };
    let mut written = seen;
    written.extend(std::iter::from_fn(|| lines.try_recv().ok()));
    panic!(
        "{what}\n  the process: {status}\n  what it wrote ({} lines):\n{}",
        written.len(),
        if written.is_empty() {
            "    (nothing)".to_string()
        } else {
            written.iter().map(|l| format!("    {l}")).collect::<Vec<_>>().join("\n")
        }
    );
}

pub struct Pledge {
    pub child: Reaped,
    pub stdin: ChildStdin,
    pub lines: Receiver<String>,
    pub state: PathBuf,
    pub sockets: PathBuf,
    pub binary: PathBuf,
}

impl Pledge {
    pub fn start(dir: &Path) -> Pledge {
        let host = fs::read_to_string(dir.join("host.pub")).unwrap();
        Pledge::start_with(
            dir,
            &json!({
                "person": "jan",
                "hosts": [{"host": HOST, "key": host.trim()}],
                "services": [{"host": HOST, "name": "probe", "url": std::env::var("PROBE_STAGE1_URL").unwrap_or_else(|_| "http://127.0.0.1:8443/mcp".into())}],
            }),
        )
    }

    /// `pledge serve` with `config` as its `config.json`.
    pub fn start_with(dir: &Path, config: &Value) -> Pledge {
        let (state, sockets) = (dir.join("state"), dir.join("run"));
        fs::create_dir_all(&state).unwrap();
        fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
        write_private(&state.join("config.json"), config.to_string().as_bytes());
        let binary = pledge_binary();
        let (child, stdin, lines) = Pledge::spawn(&binary, dir, &state, &sockets);
        Pledge { child, stdin, lines, state, sockets, binary }
    }

    /// Replaces `config.json`; read at the next start.
    pub fn configure(&self, config: &Value) {
        write_private(&self.state.join("config.json"), config.to_string().as_bytes());
    }

    pub fn spawn(binary: &Path, dir: &Path, state: &Path, sockets: &Path) -> (Reaped, ChildStdin, Receiver<String>) {
        let (mut child, lines) = spawn_reading(
            Command::new(binary)
                .args(["serve", "--state-dir"])
                .arg(state)
                .arg("--socket-dir")
                .arg(sockets)
                .arg("--known-hosts")
                .arg(dir.join("known_hosts"))
                .stdin(Stdio::piped()),
            binary,
        );
        let stdin = child.stdin.take().unwrap();
        // `pledge serve` binds agent.sock, control.sock and service.sock one after another and prints
        // "pledge: serving." only after all three: ready means all three answer (the CLI talks to control.sock,
        // the service to service.sock), not the first one that does.
        let started = Instant::now();
        for socket in ["agent.sock", "control.sock", "service.sock"] {
            while UnixStream::connect(sockets.join(socket)).is_err() {
                // If it has already gone, say so at once, with what it wrote; else after 10 seconds.
                let exited = child.try_wait().ok().flatten();
                if exited.is_some() || started.elapsed() > Duration::from_secs(10) {
                    start_failed(
                        &mut child,
                        &lines,
                        &format!(
                            "pledge serve did not start: {socket} does not answer ({})",
                            sockets.join(socket).display()
                        ),
                    );
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        (child, stdin, lines)
    }

    /// Kills `pledge serve` (no chance to write anything) and starts it again on the same directories.
    pub fn restart(&mut self, dir: &Path) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let (child, stdin, lines) = Pledge::spawn(&self.binary, dir, &self.state, &self.sockets);
        (self.child, self.stdin, self.lines) = (child, stdin, lines);
    }

    /// Forgets the lines printed so far, so that the next `wait_for` waits for a new one.
    pub fn drain(&self) {
        while self.lines.try_recv().is_ok() {}
    }

    /// Waits for a line of pledge's output that starts with `prefix` (a dialog is on screen).
    pub fn wait_for(&self, prefix: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            match self.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
                Ok(line)
                    if line
                        .trim_start_matches("out: ")
                        .trim_start_matches("err: ")
                        .trim_start()
                        .starts_with(prefix) =>
                {
                    return line;
                }
                Ok(_) => {}
                Err(_) => panic!("pledge serve did not print a line starting {prefix:?}"),
            }
        }
    }

    /// The answers the dialogs will read, in order.
    pub fn answer(&mut self, text: &str) {
        self.stdin.write_all(text.as_bytes()).and_then(|()| self.stdin.flush()).unwrap();
    }

    pub fn run(&self, args: &[&str]) -> std::process::Output {
        Command::new(&self.binary)
            .args(args)
            .arg("--state-dir")
            .arg(&self.state)
            .arg("--socket-dir")
            .arg(&self.sockets)
            .output()
            .unwrap()
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.run(args);
        assert!(
            out.status.success(),
            "pledge {args:?}: {}\n  standard output: {}\n  standard error: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// What a list in JSON prints: standard output is one JSON document and nothing else (p-ledge's `SPEC.md`:
    /// the lists in JSON are an object). Anything beside it is said, with the output.
    pub fn document(&self, args: &[&str]) -> Value {
        let out = self.ok(args);
        serde_json::from_str(&out).unwrap_or_else(|e| {
            panic!("pledge {args:?}: standard output is not one JSON document and nothing else ({e}):\n{out}")
        })
    }

    pub fn history(&self) -> Vec<Value> {
        self.ok(&["history", "--format", "json", "--verify"])
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect()
    }

    /// Waits (up to `within`) until the record has an event named `event`; else panics with what pledge wrote.
    pub fn wait_for_event(&self, event: &str, within: Duration) {
        let deadline = Instant::now() + within;
        while !self.history().iter().any(|e| e["event"] == event) {
            if Instant::now() > deadline {
                let written: Vec<String> = std::iter::from_fn(|| self.lines.try_recv().ok()).collect();
                panic!("pledge recorded no {event} in {within:?}; it wrote:\n{}", written.join("\n"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// `pledge agents start` into a file: the bundle's bytes and the delegation's identifier.
    pub fn start_agent(&mut self, dir: &Path, name: &str) -> (Vec<u8>, String) {
        self.answer("y\n");
        let file = dir.join(name);
        self.ok(&["agents", "start", "--groups", "admins", "--output", file.to_str().unwrap()]);
        let listed = self.document(&["agents", "list", "--format", "json"]);
        let id = listed["delegations"].as_array().unwrap().last().unwrap()["delegation"].as_str().unwrap().to_owned();
        (fs::read(file).unwrap(), id)
    }
}

// ---- pact's transport: this crate's MCP layer, in process ---------------------------

pub struct InProcessMcp {
    pub service: Arc<Service>,
    /// What `tools/call` requests were posted, in order.
    pub posted: Mutex<Vec<Value>>,
    /// While set, a `tools/call` is recorded and not sent: the call was signed and goes nowhere.
    pub hold_calls: AtomicBool,
}

impl Transport for InProcessMcp {
    fn post(&self, _: &PactService, request: &Value, cancel: &CancelToken) -> Result<Value, TransportError> {
        if request["method"] == "tools/call" {
            self.posted.lock().unwrap().push(request.clone());
            if self.hold_calls.load(Ordering::SeqCst) {
                return Err(TransportError::NotSent("held by the test".into()));
            }
        }
        let http = HttpRequest {
            method: "POST".into(),
            path: "/mcp".into(),
            headers: vec![
                ("Accept".into(), "application/json, text/event-stream".into()),
                ("Content-Type".into(), "application/json".into()),
                ("MCP-Protocol-Version".into(), "2025-06-18".into()),
            ],
            body: request.to_string().into_bytes(),
        };
        // The model's cancel closes the connection: here, it sets the flag the layer watches.
        let (gone, done) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let watcher = {
            let (cancel, gone, done) = (cancel.clone(), gone.clone(), done.clone());
            std::thread::spawn(move || {
                while !done.load(Ordering::SeqCst) {
                    if cancel.is_cancelled() {
                        gone.store(true, Ordering::SeqCst);
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
            })
        };
        let response = Mcp::new(&self.service).handle(&http, &gone);
        done.store(true, Ordering::SeqCst);
        let _ = watcher.join();
        let content_type = response
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("content-type"))
            .map(|(_, v)| v.clone())
            .unwrap_or_default();
        match response.status {
            200 if content_type.starts_with("text/event-stream") => {
                let text = String::from_utf8_lossy(&response.body).into_owned();
                text.split("\n\n")
                    .filter_map(|event| event.lines().find_map(|l| l.strip_prefix("data: ")))
                    .filter_map(|data| serde_json::from_str::<Value>(data).ok())
                    .find(|message| message["id"] == request["id"])
                    .ok_or_else(|| TransportError::Lost("no response in the stream".into()))
            }
            200 => serde_json::from_slice(&response.body).map_err(|e| TransportError::Lost(e.to_string())),
            503 => Err(TransportError::TryLater),
            status => Err(TransportError::Unavailable(format!("HTTP {status}"))),
        }
    }
}

/// `pact`, with a bundle: its own parser, its catalogue from this service's `tools/list`, its signer.
pub fn pact(bundle: &[u8], transport: &Arc<InProcessMcp>, settings: Settings) -> (Context, Vec<String>) {
    let bundle = Bundle::parse(bundle, Timestamp::now().unwrap()).expect("pact reads the bundle pledge wrote");
    let services = bundle.config.services.clone();
    let (catalogue, dropped) = Catalogue::build(&services, &settings, transport);
    let context = Context::new(
        services,
        catalogue,
        bundle.key,
        settings,
        Box::new(transport.clone()),
        Box::new(SystemClock),
        Box::new(SystemRandomSource::default()),
        Box::new(|_| {}),
    );
    (context, dropped)
}

/// What the model is told: the outcome word, the reason, and the rest of the texts.
#[derive(Debug, PartialEq, Eq)]
pub struct Told {
    pub outcome: String,
    /// The call's identifier, as `pact` names it.
    pub id: Option<String>,
    pub reason: Option<String>,
    pub rc: Option<i64>,
    pub rest: Vec<String>,
}

pub fn told(result: &Value) -> Told {
    let texts: Vec<&str> = result["content"]
        .as_array()
        .unwrap_or_else(|| panic!("no content: {result}"))
        .iter()
        .filter_map(|c| c["text"].as_str())
        .collect();
    let line: Value = serde_json::from_str(texts[0]).unwrap_or_else(|_| panic!("not an outcome line: {result}"));
    Told {
        outcome: line["outcome"].as_str().unwrap().to_owned(),
        id: line["id"].as_str().map(str::to_owned),
        reason: line["reason"].as_str().map(str::to_owned),
        rc: line["rc"].as_i64(),
        // `pact` frames the records in `structuredContent`; the text blocks after the outcome line are only for a
        // service that answers in the older text shape.
        rest: match result["structuredContent"]["records"].as_array() {
            // One block, the records as lines, as the text shape had them.
            Some(records) if !records.is_empty() => {
                vec![records.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")]
            }
            Some(_) => Vec::new(),
            None => texts[1..].iter().map(|t| (*t).to_owned()).collect(),
        },
    }
}

pub fn is(told: &Told, outcome: &str, reason: Option<&str>) -> bool {
    told.outcome == outcome && told.reason.as_deref() == reason
}

/// The request the service would have signed for a posted `tools/call`, rebuilt from its `_meta`.
pub fn request_of(sent: &Value, rating: Rating) -> Request {
    let meta = &sent["params"]["_meta"];
    let call_bytes = STANDARD.decode(meta["procession/call"].as_str().unwrap()).unwrap();
    let call_sig = signature_from_base64(meta["procession/call_sig"].as_str().unwrap()).unwrap();
    let call = Call::parse(call_bytes).unwrap();
    // The row's own mark, as the service signs it.
    let (noun, verb) = call.action().split_once(' ').unwrap();
    let host_text = p_robe::table::find(noun, verb).is_some_and(|row| row.host_text);
    Request::compose(&call, &call_sig, rating, host_text).unwrap()
}

/// Submits `request` on `service.sock` as the service would, and returns pledge's answer.
pub fn submit(pledge: &Pledge, signer: &Signer, request: &Request) -> Answered {
    let mut stream = UnixStream::connect(pledge.sockets.join("service.sock")).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(20))).unwrap();
    let sig = sign_request(signer, request).unwrap();
    write_message(&mut stream, &Message::Submit(Submit::new(request.clone(), &sig).unwrap()), ClearancePolicy::Refused)
        .unwrap();
    match LineReader::new(&stream).read_message(ClearancePolicy::Refused).unwrap().unwrap() {
        Message::Answer(Answer { outcome, .. }) => outcome,
        other => panic!("{other:?}"),
    }
}
