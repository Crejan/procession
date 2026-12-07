//! `preserve serve` as a process, in a temporary directory of its own: its socket and directory, the conversation the
//! protocol page describes, and (with the engine: `cargo test -p p-reserve --features engine-tests`) the jobs it runs
//! against a real repository. What needs no engine is run without it.

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use p_reserve_core::Pair;
use p_reserve_core::marker::{Job, JobKind, MarkerDir};
use serde_json::{Value, json};

const WAIT: Duration = Duration::from_secs(20);

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct World {
    _dir: tempfile::TempDir,
    /// The socket's own directory, under `/tmp` and not under the temporary directory of the test: a Unix socket's
    /// path is at most 103 bytes on a Mac, and a Mac's `$TMPDIR` alone is about 50.
    _short: tempfile::TempDir,
    root: PathBuf,
    config: PathBuf,
    socket_dir: PathBuf,
}

impl World {
    /// A tree `home` of two files, a target `good` (a repository that is not there yet), and the declared pair
    /// `home -> good`.
    fn new() -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        fs::create_dir_all(home.join("d")).unwrap();
        fs::set_permissions(&home, fs::Permissions::from_mode(0o755)).unwrap();
        write_mode(&home.join("a.txt"), "hello\n", 0o644);
        let mut x: u64 = 0x2545_f491_4f6c_dd1d;
        let big: Vec<u8> = (0..300_000)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        fs::write(home.join("d/big.bin"), &big).unwrap();
        write_mode(&root.join("good.pw"), "pw-for-the-serve-test\n", 0o600);
        let text = format!(
            "ledger = \"{}\"\n\n[[source]]\nname = \"home\"\npath = \"{}\"\n\n[[target]]\nname = \"good\"\nrepository = \"{}\"\npassword_file = \"{}\"\n\n[[pair]]\nsource = \"home\"\ntarget = \"good\"\n",
            root.join("state/ledger.prom").display(),
            home.display(),
            root.join("repo").display(),
            root.join("good.pw").display(),
        );
        let config = root.join("p-reserve.toml");
        write_mode(&config, &text, 0o644);
        let short = tempfile::Builder::new().prefix("preserve-serve-test-").tempdir_in("/tmp").unwrap();
        let socket_dir = short.path().join("s");
        World { _dir: dir, _short: short, config, socket_dir, root }
    }

    fn command(&self, verb: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_preserve"));
        command.args(verb).args(["--config", self.config.to_str().unwrap()]);
        command
    }

    fn socket(&self) -> PathBuf {
        self.socket_dir.join("p-reserve.sock")
    }

    fn serve(&self) -> Daemon {
        let log = fs::File::create(self.root.join(format!("serve-{}.log", std::process::id()))).unwrap();
        let child = self
            .command(&["serve"])
            .args(["--socket-dir", self.socket_dir.to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(log)
            .spawn()
            .unwrap();
        let mut daemon = Daemon { child, socket: self.socket() };
        let deadline = Instant::now() + WAIT;
        while UnixStream::connect(&daemon.socket).is_err() {
            if let Some(status) = daemon.child.try_wait().unwrap() {
                panic!("the daemon ended at start: {status}");
            }
            assert!(Instant::now() < deadline, "the daemon did not come up");
            std::thread::sleep(Duration::from_millis(20));
        }
        daemon
    }

    fn markers(&self) -> usize {
        fs::read_dir(self.root.join("state/markers")).map_or(0, Iterator::count)
    }
}

struct Daemon {
    child: Child,
    socket: PathBuf,
}

impl Daemon {
    fn signal(&self, signal: libc::c_int) {
        // SAFETY: `kill` with a pid this test started.
        assert_eq!(unsafe { libc::kill(self.child.id() as libc::pid_t, signal) }, 0);
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

struct Client {
    stream: UnixStream,
    lines: BufReader<UnixStream>,
}

impl Client {
    fn connect(socket: &Path) -> Client {
        let stream = UnixStream::connect(socket).unwrap();
        stream.set_read_timeout(Some(WAIT)).unwrap();
        Client { lines: BufReader::new(stream.try_clone().unwrap()), stream }
    }

    fn hello(socket: &Path) -> Client {
        let mut client = Client::connect(socket);
        let hello = client.ask(r#"{"schema_version":1,"type":"hello","client":"serve-test"}"#);
        assert_eq!(hello["type"], "hello", "{hello}");
        client
    }

    fn send(&mut self, line: &str) {
        self.stream.write_all(line.as_bytes()).unwrap();
        self.stream.write_all(b"\n").unwrap();
    }

    fn next(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.lines.read_line(&mut line) {
            Ok(0) | Err(_) => None,
            Ok(_) => Some(serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))),
        }
    }

    fn ask(&mut self, line: &str) -> Value {
        self.send(line);
        self.next().expect("an answer")
    }

    fn request(&mut self, kind: &str, members: Value) -> Value {
        let mut request = json!({"schema_version": 1, "type": kind, "id": "1"});
        request.as_object_mut().unwrap().extend(members.as_object().unwrap().clone());
        self.ask(&request.to_string())
    }
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn the_socket_and_its_directory_are_private_and_a_live_daemon_is_not_replaced_but_a_dead_ones_socket_is() {
    let w = World::new();
    let first = w.serve();
    assert_eq!(mode(&w.socket_dir), 0o700);
    assert_eq!(mode(&w.socket()), 0o600);
    assert!(fs::symlink_metadata(w.socket()).unwrap().file_type().is_socket());
    // a second daemon on the same directory does not take the socket from the first
    let second = w.command(&["serve"]).args(["--socket-dir", w.socket_dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(second.status.code(), Some(3), "{second:?}");
    assert!(String::from_utf8_lossy(&second.stderr).contains("another daemon answers"));
    Client::hello(&w.socket());
    // killed, it leaves its socket; the next daemon takes the dead one
    drop(first);
    assert!(w.socket().exists());
    let third = w.serve();
    Client::hello(&third.socket);
    // a directory that others can enter is refused, and nothing is bound in it
    drop(third);
    fs::remove_file(w.socket()).unwrap();
    fs::set_permissions(&w.socket_dir, fs::Permissions::from_mode(0o755)).unwrap();
    let refused = w.command(&["serve"]).args(["--socket-dir", w.socket_dir.to_str().unwrap()]).output().unwrap();
    assert_eq!(refused.status.code(), Some(3), "{refused:?}");
    assert!(!w.socket().exists());
}

#[test]
fn a_signal_ends_the_daemon_cleanly_and_removes_its_socket() {
    let w = World::new();
    let mut daemon = w.serve();
    daemon.signal(libc::SIGTERM);
    let status = daemon.child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
    assert!(!w.socket().exists());
}

#[test]
fn the_conversation_follows_the_protocol_page_and_strictness_does_not_cost_the_connection() {
    let w = World::new();
    let daemon = w.serve();
    // a line before hello
    let mut client = Client::connect(&daemon.socket);
    let early = client.ask(r#"{"schema_version":1,"type":"status","id":"1"}"#);
    assert_eq!((early["code"].clone(), early["reason"].clone()), ("bad-request".into(), "hello-first".into()));
    let hello = client.ask(r#"{"schema_version":1,"type":"hello","client":"serve-test"}"#);
    assert_eq!((hello["schema_version"].clone(), hello["type"].clone()), (1.into(), "hello".into()));
    assert_eq!(hello["version"], env!("CARGO_PKG_VERSION"));
    let can: Vec<&str> = hello["can"].as_array().unwrap().iter().map(|c| c.as_str().unwrap()).collect();
    assert_eq!(can.contains(&"backup"), cfg!(feature = "engine-tests"));
    assert!(can.contains(&"jobs") && !can.contains(&"restore") && !can.contains(&"browse"));
    // what the protocol forbids is a bad-request with the request's id, and the connection stays
    for (line, reason) in [
        (r#"{"schema_version":1,"type":"status","id":"7","extra":1}"#, "bad-member"),
        (r#"{"schema_version":1,"type":"nonsense","id":"7"}"#, "unknown-type"),
        (r#"{"schema_version":2,"type":"status","id":"7"}"#, "wrong-version"),
        (r#"{"schema_version":1,"type":"status","id":"7"}{"schema_version":1,"type":"status","id":"8"}"#, "not-json"),
        ("not json at all", "not-json"),
    ] {
        let refused = client.ask(line);
        assert_eq!(
            (refused["type"].clone(), refused["code"].clone(), refused["reason"].clone()),
            ("error".into(), "bad-request".into(), reason.into()),
            "{line}"
        );
    }
    let status = client.request("status", json!({}));
    assert_eq!(status["type"], "answer", "{status}");
    assert_eq!(status["result"]["health"]["pairs"][0]["source"], "home");
    // requests that read a repository's contents or name a target are not served
    for kind in ["ls", "read", "restore", "target.from-site"] {
        assert_eq!(client.request(kind, json!({}))["code"], "unsupported", "{kind}");
    }
    // a request longer than 64 KiB ends the connection, after one word of why
    let long = format!(r#"{{"schema_version":1,"type":"status","id":"1","pad":"{}"}}"#, "x".repeat(70_000));
    client.send(&long);
    let refused = client.next().expect("too-large");
    assert_eq!(refused["code"], "too-large");
    assert!(client.next().is_none(), "the connection should have ended");
    // another client is served as before
    assert_eq!(Client::hello(&daemon.socket).request("health", json!({}))["type"], "answer");
    // a hello of another version is unsupported, then the close
    let mut old = Client::connect(&daemon.socket);
    assert_eq!(old.ask(r#"{"schema_version":9,"type":"hello","client":"old"}"#)["code"], "unsupported");
    assert!(old.next().is_none());
}

#[test]
fn a_job_that_began_and_never_ended_is_recorded_as_interrupted_before_the_daemon_serves() {
    let w = World::new();
    fs::create_dir_all(w.root.join("state")).unwrap();
    let job = Job {
        id: "killed-1".to_owned(),
        kind: JobKind::Backup,
        pairs: vec![Pair::new("home", "good")],
        started: std::time::SystemTime::now() - Duration::from_secs(60),
    };
    drop(MarkerDir::new(w.root.join("state/markers")).begin(&job).unwrap());
    assert_eq!(w.markers(), 1);
    let daemon = w.serve();
    assert_eq!(w.markers(), 0);
    let health = Client::hello(&daemon.socket).request("health", json!({}))["result"].clone();
    let pair = &health["pairs"][0];
    assert_eq!(pair["last_outcome"], "failed", "{health}");
    assert!(pair["reasons"].as_array().unwrap().contains(&json!("interrupted")), "{health}");
}

#[cfg(feature = "engine-tests")]
mod with_the_engine {
    use super::*;

    impl Client {
        fn wait_finished(&mut self, job: &str) -> Value {
            let deadline = Instant::now() + WAIT;
            loop {
                let reply = self.request("job", json!({"job": job}));
                if reply["result"]["job"]["state"] == "finished" {
                    return reply["result"]["job"].clone();
                }
                assert!(Instant::now() < deadline, "{reply}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    fn run_command(w: &World, verb: &[&str]) -> std::process::Output {
        w.command(verb).output().unwrap()
    }

    #[test]
    fn a_backup_asked_over_the_socket_is_a_job_that_stores_the_tree_and_records_the_pair() {
        let w = World::new();
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        // the repository is made by a job too
        let made = client.request("reprovision", json!({"target": "good"}));
        assert_eq!(made["result"]["accepted"], true, "{made}");
        let made = client.wait_finished(made["result"]["job"].as_str().unwrap());
        assert_eq!((made["outcome"].clone(), made["repository"].clone()), ("ok".into(), "initialised".into()));
        let sub = client.request("subscribe", json!({"topics": ["jobs", "health"]}));
        assert_eq!(sub["type"], "answer", "{sub}");
        let asked = client.request("backup", json!({"source": "home", "target": "good"}));
        let job = asked["result"]["job"].as_str().unwrap().to_owned();
        let mut steps = Vec::new();
        let done = loop {
            let event = client.next().expect("events until the job ends");
            assert_eq!(event["type"], "event", "{event}");
            if event["topic"] == "health" {
                steps.push("health".to_owned());
            } else {
                assert_eq!(event["job"]["job"], job.as_str());
                steps.push(event["job"]["state"].as_str().unwrap().to_owned());
                if event["job"]["state"] == "finished" {
                    break event["job"].clone();
                }
            }
        };
        assert_eq!(steps, ["queued", "running", "health", "finished"]);
        assert_eq!(done["outcome"], "ok");
        assert!(done["bytes"].as_u64().unwrap() >= 300_000, "{done}");
        assert_eq!(done["unreadable"], 0);
        // the ledger says so to a program that asks no daemon, the marker is gone, and the snapshot is the tree's
        assert_eq!(run_command(&w, &["health"]).status.code(), Some(0));
        assert_eq!(w.markers(), 0);
        let snapshots = run_command(&w, &["snapshots", "good", "--format", "json"]);
        let listed: Value = serde_json::from_slice(&snapshots.stdout).unwrap();
        assert_eq!(listed["snapshots"][0]["id"], done["snapshot"]);
        assert_eq!(listed["snapshots"][0]["tags"][0], "home");
        // the status the daemon gives now holds the finished job and a number of events it has seen
        let status = client.request("status", json!({}))["result"].clone();
        assert_eq!(status["health"]["level"], "ok");
        assert!(status["seq"].as_u64().unwrap() >= 5);
        assert_eq!(status["jobs"].as_array().unwrap().last().unwrap()["outcome"], "ok");
    }

    #[test]
    fn a_job_goes_on_when_the_client_that_asked_for_it_is_gone() {
        let w = World::new();
        let daemon = w.serve();
        {
            let mut client = Client::hello(&daemon.socket);
            let made = client.request("reprovision", json!({"target": "good"}));
            client.wait_finished(made["result"]["job"].as_str().unwrap());
            let asked = client.request("backup", json!({"source": "home", "target": "good"}));
            assert_eq!(asked["result"]["accepted"], true, "{asked}");
            // the client leaves with the job just accepted
        }
        let mut other = Client::hello(&daemon.socket);
        let deadline = Instant::now() + WAIT;
        let job = loop {
            let jobs = other.request("jobs", json!({}))["result"]["jobs"].clone();
            if let Some(backup) = jobs.as_array().unwrap().iter().find(|j| j["kind"] == "backup") {
                break backup["job"].as_str().unwrap().to_owned();
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(other.wait_finished(&job)["outcome"], "ok");
        assert_eq!(run_command(&w, &["health"]).status.code(), Some(0));
    }

    #[test]
    fn a_daemon_with_a_schedule_backs_up_a_due_pair_on_its_own_once_its_target_is_there() {
        let w = World::new();
        let mut text = fs::read_to_string(&w.config).unwrap();
        text.push_str("\n[schedule]\nreachable = true\n");
        write_mode(&w.config, &text, 0o644);
        // no repository yet: the run is due, held, and recorded as deferred
        {
            let daemon = w.serve();
            let mut client = Client::hello(&daemon.socket);
            let deadline = Instant::now() + WAIT;
            loop {
                let status = client.request("status", json!({}))["result"].clone();
                assert!(status["can"].as_array().unwrap().contains(&json!("schedule")), "{status}");
                if status["schedule"]["pairs"][0]["state"] == "deferred" {
                    assert_eq!(status["schedule"]["pairs"][0]["holds"], json!(["target-unreachable"]), "{status}");
                    assert_eq!(status["health"]["pairs"][0]["last_outcome"], "deferred", "{status}");
                    assert_eq!(status["jobs"], json!([]), "{status}");
                    break;
                }
                assert!(Instant::now() < deadline, "{status}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert_eq!(run_command(&w, &["reprovision", "good"]).status.code(), Some(0));
        // nothing asks for a backup: the first look of the schedule starts it
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        let deadline = Instant::now() + WAIT;
        loop {
            let status = client.request("status", json!({}))["result"].clone();
            if status["schedule"]["pairs"][0]["state"] == "later" {
                assert_eq!(status["health"]["level"], "ok", "{status}");
                assert_eq!(status["jobs"][0]["outcome"], "ok", "{status}");
                break;
            }
            assert!(Instant::now() < deadline, "{status}");
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(w.markers(), 0);
    }
}
