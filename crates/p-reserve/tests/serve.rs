//! `preserve serve` as a process, in a temporary directory of its own: its socket and directory, the conversation the
//! protocol page describes, and (with the engine: `cargo test -p p-reserve --features engine-tests`) the jobs it runs
//! against a real repository. What needs no engine is run without it.

use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Write};
use std::os::unix::fs::{FileTypeExt, PermissionsExt};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;

use p_reserve_core::Pair;
use p_reserve_core::marker::{Job, JobKind, MarkerDir};
use serde_json::{Value, json};

#[path = "../src/guard.rs"]
mod guard;
use guard::{HANG_GUARD, until};

/// The target of the declared pair. A Mac's preserve takes no `[[target]]`: there it is the site's. A `status` or a
/// `health` of a daemon on a Mac asks pledge for the site's limits, on the control socket of the person's own pledge,
/// whose place no environment moves: so on a Mac these tests ask neither (the answers are Linux's here, and a Mac's
/// are tested in process against a model of pledge, in `src/serve/daemon.rs`). The jobs against a repository are not
/// run there either; the site's side is tested in `src/`.
const TARGET: &str = if cfg!(target_os = "macos") { "site" } else { "good" };

fn write_mode(path: &Path, text: &str, mode: u32) {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

struct World {
    _dir: tempfile::TempDir,
    /// The socket's own directory, under `/tmp` and not under the temporary directory of the test: a Unix socket's
    /// path is at most 103 bytes on a Mac, and a Mac's `$TMPDIR` alone is about 50. The Mac's hand script names a
    /// short directory of its run in `PRESERVE_TEST_SHORT_DIR`, and by it knows its own daemons.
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
        let target = if cfg!(target_os = "macos") {
            String::new()
        } else {
            format!(
                "[[target]]\nname = \"good\"\nrepository = \"{}\"\npassword_file = \"{}\"\n\n",
                root.join("repo").display(),
                root.join("good.pw").display(),
            )
        };
        let text = format!(
            "ledger = \"{}\"\n\n[[source]]\nname = \"home\"\npath = \"{}\"\n\n{target}[[pair]]\nsource = \"home\"\ntarget = \"{TARGET}\"\n",
            root.join("state/ledger.prom").display(),
            home.display(),
        );
        let config = root.join("p-reserve.toml");
        write_mode(&config, &text, 0o644);
        let parent = std::env::var_os("PRESERVE_TEST_SHORT_DIR").unwrap_or_else(|| "/tmp".into());
        let short = tempfile::Builder::new().prefix("preserve-serve-test-").tempdir_in(parent).unwrap();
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
        let log = self.root.join(format!("serve-{}.log", std::process::id()));
        let child = self
            .command(&["serve"])
            .args(["--socket-dir", self.socket_dir.to_str().unwrap()])
            .stdout(Stdio::null())
            .stderr(fs::File::create(&log).unwrap())
            .spawn()
            .unwrap();
        let mut daemon = Daemon { child, socket: self.socket() };
        // The daemon says `serving on` once its socket is bound with its mode and SIGTERM is caught.
        until("the daemon saying that it serves", || {
            let said = fs::read_to_string(&log).unwrap();
            if let Some(status) = daemon.child.try_wait().unwrap() {
                panic!("the daemon ended at start: {status}: {said}");
            }
            said.contains("serving on ").then_some(())
        });
        // and answers
        Client::hello(&daemon.socket);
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
        stream.set_read_timeout(Some(HANG_GUARD)).unwrap();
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

    /// The next message; `None` where the connection has ended. A connection that stays open and says nothing is no
    /// end of it.
    fn next(&mut self) -> Option<Value> {
        let mut line = String::new();
        match self.lines.read_line(&mut line) {
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                panic!("neither a message nor the connection's end in {HANG_GUARD:?}")
            }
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
    assert!(can.contains(&"jobs"));
    // contents are handed out freely on Linux and behind the person's yes, with its questions, on a Mac
    let engine = cfg!(feature = "engine-tests");
    for served in ["browse", "restore"] {
        assert_eq!(can.contains(&served), engine && cfg!(any(target_os = "linux", target_os = "macos")), "{served}");
    }
    assert_eq!(can.contains(&"questions"), engine && cfg!(target_os = "macos"));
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
    if !cfg!(target_os = "macos") {
        let status = client.request("status", json!({}));
        assert_eq!(status["type"], "answer", "{status}");
        assert_eq!(status["result"]["health"]["pairs"][0]["source"], "home");
    }
    // requests that are not built, or would name a target, are not served
    for kind in ["stat", "find"] {
        assert_eq!(client.request(kind, json!({}))["code"], "unsupported", "{kind}");
    }
    // `target.from-site` is a Mac's, where asking it here would ask the person's own pledge
    assert_eq!(can.contains(&"target-from-site"), engine && cfg!(target_os = "macos"));
    if !cfg!(target_os = "macos") {
        assert_eq!(client.request("target.from-site", json!({}))["code"], "unsupported");
    }
    // a request longer than 64 KiB ends the connection, after one word of why
    let long = format!(r#"{{"schema_version":1,"type":"status","id":"1","pad":"{}"}}"#, "x".repeat(70_000));
    // the daemon may end the connection while the rest of the line is still being written
    let _ = client.stream.write_all(format!("{long}\n").as_bytes());
    let refused = client.next().expect("too-large");
    assert_eq!(refused["code"], "too-large");
    assert!(client.next().is_none(), "the connection should have ended");
    // another client is served as before
    let mut another = Client::hello(&daemon.socket);
    if !cfg!(target_os = "macos") {
        assert_eq!(another.request("health", json!({}))["type"], "answer");
    }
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
        pairs: vec![Pair::new("home", TARGET)],
        target: None,
        started: std::time::SystemTime::now() - Duration::from_secs(60),
    };
    drop(MarkerDir::new(w.root.join("state/markers")).begin(&job).unwrap());
    assert_eq!(w.markers(), 1);
    let daemon = w.serve();
    assert_eq!(w.markers(), 0);
    // the answer is Linux's here: on a Mac a `health` asks the person's own pledge (see TARGET)
    if !cfg!(target_os = "macos") {
        let health = Client::hello(&daemon.socket).request("health", json!({}))["result"].clone();
        let pair = &health["pairs"][0];
        assert_eq!(pair["last_outcome"], "failed", "{health}");
        assert!(pair["reasons"].as_array().unwrap().contains(&json!("interrupted")), "{health}");
    }
}

#[cfg(all(feature = "engine-tests", not(target_os = "macos")))]
mod with_the_engine {
    use super::*;

    impl Client {
        fn wait_finished(&mut self, job: &str) -> Value {
            until(&format!("the end of job {job}"), || {
                let record = self.request("job", json!({"job": job}))["result"]["job"].clone();
                (record["state"] == "finished").then_some(record)
            })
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

    /// Make the repository and store the tree in it with the one-shot command line, beside whatever daemon runs.
    fn stored(w: &World) {
        for verb in [&["reprovision", "good"][..], &["run"][..]] {
            let out = run_command(w, verb);
            assert!(out.status.success(), "{out:?}");
        }
    }

    /// The names of a listing's entries.
    fn names(reply: &Value) -> Vec<String> {
        let entries = reply["result"]["entries"].as_array().unwrap_or_else(|| panic!("{reply}"));
        entries.iter().map(|e| e["name"].as_str().unwrap().to_owned()).collect()
    }

    /// The directory of the tree inside a snapshot, in the form of a request: its absolute path.
    fn tree(w: &World) -> String {
        w.root.join("home").to_str().unwrap().to_owned()
    }

    #[test]
    fn what_a_snapshot_holds_is_read_from_the_open_repository_and_a_name_is_handed_back_as_it_was_given() {
        let w = World::new();
        // a name with a backslash and one with a line break: both are shown in the escape form
        write_mode(&w.root.join("home/back\\slash"), "b\n", 0o644);
        write_mode(&w.root.join("home/two\nlines"), "t\n", 0o644);
        stored(&w);
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        let listed = client.request("snapshots", json!({"target": "good"}));
        let snapshot = &listed["result"]["snapshots"][0];
        assert_eq!((snapshot["tags"][0].clone(), listed["result"]["next"].clone()), ("home".into(), Value::Null));
        let id = snapshot["id"].as_str().unwrap().to_owned();
        let path = tree(&w);
        let ls = |client: &mut Client, path: &str| {
            client.request("ls", json!({"target": "good", "snapshot": "latest", "path": path}))
        };
        let read = |client: &mut Client, path: String, offset: u64, length: u64| {
            let members = json!({"target": "good", "snapshot": &id[..12], "path": path, "offset": offset,
                "length": length});
            client.request("read", members)
        };
        if !cfg!(target_os = "linux") {
            // contents need the person's yes there: a request would put a prompt on the screen, and answering it is a
            // hand check of the record `what-widens-on-preserves-socket`
            return;
        }
        let here = ls(&mut client, &path);
        assert_eq!(here["result"]["snapshot"], id.as_str(), "{here}");
        assert_eq!(names(&here), ["a.txt", "back\\\\slash", "d", "two\\u{a}lines"]);
        for name in [&names(&here)[1], &names(&here)[3]] {
            assert_eq!(read(&mut client, format!("{path}/{name}"), 0, 9)["result"]["size"], 2, "{name}");
        }
        // "hello\n" from its second byte, three bytes: "ell"
        let piece = read(&mut client, format!("{path}/a.txt"), 1, 3);
        assert_eq!((piece["result"]["data"].clone(), piece["result"]["size"].clone()), ("ZWxs".into(), 6.into()));
        assert_eq!(read(&mut client, format!("{path}/a.txt"), 6, 9)["result"]["data"], "");
        // a piece across the chunks of a larger file is the file's own
        let big = fs::read(w.root.join("home/d/big.bin")).unwrap();
        let piece = read(&mut client, format!("{path}/d/big.bin"), 200_000, 65_536);
        let data = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            piece["result"]["data"].as_str().unwrap(),
        )
        .unwrap();
        assert_eq!(data, big[200_000..265_536]);
        // what is not there is not-found, what is not a request is bad-request, and the connection stays
        assert_eq!(ls(&mut client, &format!("{path}/none"))["code"], "not-found");
        assert_eq!(ls(&mut client, &format!("{path}/a.txt"))["code"], "not-found");
        assert_eq!(read(&mut client, format!("{path}/d"), 0, 1)["code"], "not-found");
        assert_eq!(ls(&mut client, &format!("{path}/../x"))["code"], "bad-request");
        assert_eq!(read(&mut client, format!("{path}/a.txt"), 0, 65_537)["code"], "bad-request");
        let none = client.request("ls", json!({"target": "good", "snapshot": "0000", "path": "/"}));
        assert_eq!(none["code"], "not-found", "{none}");
        assert_eq!(client.request("snapshots", json!({"target": "nope"}))["code"], "not-found");
        let targets = client.request("targets", json!({}))["result"]["targets"].clone();
        assert_eq!(targets, json!([{"name": "good", "open": true, "reachable": true}]));
    }

    #[test]
    fn a_snapshot_stored_after_the_repository_was_opened_is_read_after_one_reopen() {
        let w = World::new();
        stored(&w);
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        let mut ls = || {
            let members = json!({"target": "good", "snapshot": "latest", "path": tree(&w)});
            client.request(if cfg!(target_os = "linux") { "ls" } else { "snapshots" }, members_of(members))
        };
        let before = ls();
        assert_eq!(before["type"], "answer", "{before}");
        // another program stores a new tree while the daemon holds the repository open
        write_mode(&w.root.join("home/new.txt"), "later\n", 0o644);
        let out = run_command(&w, &["run"]);
        assert!(out.status.success(), "{out:?}");
        let after = ls();
        if cfg!(target_os = "linux") {
            assert_eq!(names(&after), ["a.txt", "d", "new.txt"]);
            let log = fs::read_to_string(w.root.join(format!("serve-{}.log", std::process::id()))).unwrap();
            assert_eq!(log.matches("it is opened again").count(), 1, "{log}");
        } else {
            assert_eq!(after["result"]["snapshots"].as_array().map(Vec::len), Some(2), "{after}");
        }
    }

    /// The members of a `snapshots` request among those of an `ls`.
    fn members_of(ls: Value) -> Value {
        if cfg!(target_os = "linux") { ls } else { json!({"target": ls["target"]}) }
    }

    /// Every file under `root` with its contents, by its path below it.
    fn files(root: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
        let mut found = std::collections::BTreeMap::new();
        let mut dirs = vec![root.to_path_buf()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    dirs.push(path);
                } else {
                    found.insert(path.strip_prefix(root).unwrap().to_path_buf(), fs::read(&path).unwrap());
                }
            }
        }
        found
    }

    #[test]
    fn a_restore_asked_over_the_socket_gives_the_files_back_and_never_writes_over_one_that_is_there() {
        let w = World::new();
        // a name that is not UTF-8, handed back in the escape form of the listings
        let odd = std::os::unix::ffi::OsStrExt::from_bytes(b"d/odd\xff");
        let odd: &std::ffi::OsStr = odd;
        let has_odd = fs::write(w.root.join("home").join(odd), "odd\n").is_ok();
        stored(&w);
        if !cfg!(target_os = "linux") {
            // a restore needs the person's yes there: a hand check
            return;
        }
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        let restore = |client: &mut Client, path: String, to: &Path| {
            let members = json!({"target": "good", "snapshot": "latest", "paths": [path],
                "destination": to.to_str().unwrap()});
            client.request("restore", members)
        };
        let done = |client: &mut Client, reply: Value| {
            assert_eq!(reply["result"]["accepted"], true, "{reply}");
            client.wait_finished(reply["result"]["job"].as_str().unwrap())
        };
        // a directory as the contents of a destination that is not there, a file as the destination itself
        let out = w.root.join("out");
        let reply = restore(&mut client, tree(&w), &out);
        let job = done(&mut client, reply);
        assert_eq!((job["kind"].clone(), job["outcome"].clone()), ("restore".into(), "ok".into()), "{job}");
        assert_eq!(files(&out), files(&w.root.join("home")));
        assert_eq!(job["files"].as_u64(), Some(files(&out).len() as u64), "{job}");
        if has_odd {
            let one = w.root.join("one");
            let reply = restore(&mut client, format!("{}/d/odd\\x{{ff}}", tree(&w)), &one);
            assert_eq!(done(&mut client, reply)["outcome"], "ok");
            assert_eq!(fs::read(&one).unwrap(), b"odd\n");
        }
        // what is there is refused and stays as it was: a file, a directory with something in it, a link to nowhere
        write_mode(&w.root.join("mine.txt"), "mine\n", 0o644);
        std::os::unix::fs::symlink(w.root.join("nowhere"), w.root.join("link")).unwrap();
        for (path, to) in [("/a.txt", "mine.txt"), ("", "out"), ("/a.txt", "link")] {
            let reply = restore(&mut client, format!("{}{path}", tree(&w)), &w.root.join(to));
            assert_eq!(
                (reply["code"].clone(), reply["reason"].clone()),
                ("refused".into(), "destination-exists".into()),
                "{to}: {reply}"
            );
        }
        assert_eq!(fs::read(w.root.join("mine.txt")).unwrap(), b"mine\n");
        assert!(!w.root.join("nowhere").exists());
        // a snapshot stored while the daemon holds the repository open for a reader is restored all the same
        let held = client.request("ls", json!({"target": "good", "snapshot": "latest", "path": tree(&w)}));
        assert_eq!(held["type"], "answer", "{held}");
        write_mode(&w.root.join("home/new.txt"), "later\n", 0o644);
        let ran = run_command(&w, &["run"]);
        assert!(ran.status.success(), "{ran:?}");
        let later = w.root.join("later");
        let reply = restore(&mut client, format!("{}/new.txt", tree(&w)), &later);
        assert_eq!(done(&mut client, reply)["outcome"], "ok");
        assert_eq!(fs::read(&later).unwrap(), b"later\n");
        // two jobs for one place: the second looks when the first has ended and writes nothing
        let twice = w.root.join("twice");
        let first = restore(&mut client, format!("{}/a.txt", tree(&w)), &twice);
        let second = restore(&mut client, format!("{}/d", tree(&w)), &twice);
        assert_eq!(done(&mut client, first)["outcome"], "ok");
        if second["type"] == "answer" {
            assert_eq!(done(&mut client, second)["outcome"], "failed");
        } else {
            assert_eq!(second["reason"], "destination-exists", "{second}");
        }
        assert_eq!(fs::read(&twice).unwrap(), b"hello\n");
        // what the snapshot does not have makes a job that fails, and no target of that name is none
        let reply = restore(&mut client, format!("{}/none", tree(&w)), &w.root.join("none"));
        assert_eq!(done(&mut client, reply)["outcome"], "failed");
        assert!(!w.root.join("none").exists());
        let members = json!({"target": "nope", "snapshot": "latest", "paths": ["/"], "destination": "/tmp/x"});
        assert_eq!(client.request("restore", members)["code"], "not-found");
        assert_eq!(w.markers(), 0);
    }

    #[test]
    fn a_wrong_password_and_a_repository_that_is_not_there_are_named() {
        let w = World::new();
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        let absent = client.request("snapshots", json!({"target": "good"}));
        assert_eq!(absent["code"], "no-repository", "{absent}");
        stored(&w);
        write_mode(&w.root.join("good.pw"), "not-the-password\n", 0o600);
        let refused = client.request("snapshots", json!({"target": "good"}));
        assert_eq!(refused["code"], "wrong-password", "{refused}");
        assert!(refused.get("detail").is_none() && refused.get("reason").is_none(), "{refused}");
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
        let job = until("the backup on the list", || {
            let jobs = other.request("jobs", json!({}))["result"]["jobs"].clone();
            let backup = jobs.as_array().unwrap().iter().find(|j| j["kind"] == "backup")?;
            Some(backup["job"].as_str().unwrap().to_owned())
        });
        assert_eq!(other.wait_finished(&job)["outcome"], "ok");
        assert_eq!(run_command(&w, &["health"]).status.code(), Some(0));
    }

    #[test]
    fn a_daemon_with_a_schedule_backs_up_a_due_pair_on_its_own_once_its_target_is_there() {
        let w = World::new();
        let mut text = fs::read_to_string(&w.config).unwrap();
        text.push_str("\n[target.retention]\nkeep_last = 3\n\n[schedule]\nreachable = true\n");
        write_mode(&w.config, &text, 0o644);
        // no repository yet: the run is due, held, and recorded as deferred
        {
            let daemon = w.serve();
            let mut client = Client::hello(&daemon.socket);
            let status = until("the schedule's run held and recorded as deferred", || {
                let status = client.request("status", json!({}))["result"].clone();
                assert!(status["can"].as_array().unwrap().contains(&json!("schedule")), "{status}");
                (status["schedule"]["pairs"][0]["state"] == "deferred").then_some(status)
            });
            assert_eq!(status["schedule"]["pairs"][0]["holds"], json!(["target-unreachable"]), "{status}");
            assert_eq!(status["health"]["pairs"][0]["last_outcome"], "deferred", "{status}");
            assert_eq!(status["jobs"], json!([]), "{status}");
        }
        assert_eq!(run_command(&w, &["reprovision", "good"]).status.code(), Some(0));
        // nothing asks for a backup: the first look of the schedule starts it, and the check, the prune and the restore
        // test of its target follow
        let daemon = w.serve();
        let mut client = Client::hello(&daemon.socket);
        // The schedule says `later` after a look of its own, which may come after the last job has ended.
        let status = until("the four jobs ended and the pair waiting for its next time", || {
            let status = client.request("status", json!({}))["result"].clone();
            let jobs = status["jobs"].as_array().unwrap();
            (jobs.len() == 4
                && jobs.iter().all(|job| job["state"] == "finished")
                && status["schedule"]["pairs"][0]["state"] == "later")
                .then_some(status)
        });
        let jobs = status["jobs"].as_array().unwrap();
        assert_eq!(status["health"]["level"], "ok", "{status}");
        let ends: Vec<_> = jobs.iter().map(|job| (job["kind"].clone(), job["outcome"].clone())).collect();
        assert_eq!(ends, ["backup", "check", "prune", "verify"].map(|kind| (json!(kind), json!("ok"))), "{status}");
        assert_eq!((jobs[1]["errors"].clone(), jobs[2]["kept"].clone()), (json!(0), json!(1)), "{status}");
        assert_eq!(jobs[3]["result"], "verified", "{status}");
        let target = &status["health"]["targets"][0];
        assert_eq!(target["check"]["result"], "ok", "{status}");
        assert_eq!(target["verify"]["result"], "ok", "{status}");
        assert_eq!(w.markers(), 0);
    }
}
