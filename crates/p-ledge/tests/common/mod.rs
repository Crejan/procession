//! Shared by the tests that run the real `pledge` binary.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::ops::{Deref, DerefMut};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use p_ermit::pty::{Options, Session};

#[path = "../../src/testing/short_dir.rs"]
mod short_dir;

pub const PLEDGE: &str = env!("CARGO_BIN_EXE_pledge");

/// The longest a test waits for a process or for what a terminal shows.
pub const PATIENCE: Duration = Duration::from_secs(60);

/// A directory of a test's own, removed when dropped; its path is short enough for pledge's sockets below it.
pub struct Dir(PathBuf);

impl Dir {
    pub fn new(name: &str) -> Self {
        Self(short_dir::make("pl-it", name))
    }
    pub fn join(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A child that is killed and reaped when dropped, so that a test that panics leaves none running. Every child these
/// tests start is one ([`spawn`]).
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
        end("a child of this test", &mut self.0);
    }
}

/// Starts `command`.
pub fn spawn(command: &mut Command) -> Reaped {
    Reaped(command.spawn().unwrap_or_else(|e| panic!("{command:?}: {e}")))
}

pub struct Server {
    pub child: Reaped,
    pub stdin: ChildStdin,
    pub lines: Receiver<String>,
    pub state: PathBuf,
    pub sockets: PathBuf,
    pub _dir: Dir,
}

impl Server {
    pub fn start(name: &str, known_hosts: Option<&Path>) -> Self {
        Self::start_with(name, known_hosts, |_, _| {})
    }

    /// As `start`, after `setup` has put files into the state directory.
    pub fn start_with(name: &str, known_hosts: Option<&Path>, setup: impl FnOnce(&Path, &Dir)) -> Self {
        let (dir, state, sockets, serve) = prepare(name, known_hosts, setup);
        let mut command = Command::new(PLEDGE);
        command.args(&serve);
        Self::run(command, dir, state, sockets)
    }

    /// As `start`, run in a directory in which `sockets` is the relative path of the sockets' directory.
    pub fn start_in(name: &str, sockets: &str) -> Self {
        let (dir, state, _, _) = prepare(name, None, |_, _| {});
        let mut command = Command::new(PLEDGE);
        command.current_dir(&dir.0).args(["serve", "--socket-dir", sockets, "--state-dir"]).arg(&state);
        command.arg("--known-hosts").arg(dir.join("known_hosts"));
        let sockets = dir.join(sockets);
        Self::run(command, dir, state, sockets)
    }

    fn run(mut command: Command, dir: Dir, state: PathBuf, sockets: PathBuf) -> Self {
        let mut child = spawn(command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()));
        let stdin = child.stdin.take().expect("stdin");
        let (sender, lines) = mpsc::channel();
        let stdout = child.stdout.take().expect("stdout");
        let tx = sender.clone();
        thread::spawn(move || {
            BufReader::new(stdout).lines().map_while(Result::ok).for_each(|l| drop(tx.send(format!("out: {l}"))))
        });
        let stderr = child.stderr.take().expect("stderr");
        thread::spawn(move || {
            BufReader::new(stderr).lines().map_while(Result::ok).for_each(|l| drop(sender.send(format!("err: {l}"))))
        });
        if let Err(how) = wait_until_bound(&sockets, || child.try_wait().expect("try_wait")) {
            let _ = child.kill();
            let _ = ended_within(&mut child, PATIENCE);
            thread::sleep(Duration::from_millis(100));
            let written: Vec<String> = lines.try_iter().collect();
            panic!("{how}; it wrote:\n{}", written.join("\n"));
        }
        Self { child, stdin, lines, state, sockets, _dir: dir }
    }

    pub fn agent(&self) -> PathBuf {
        self.sockets.join("agent.sock")
    }

    /// The answers the dialogs will read, in order.
    pub fn answer(&mut self, text: &str) {
        self.stdin.write_all(text.as_bytes()).and_then(|()| self.stdin.flush()).expect("answer");
    }

    /// Waits for a line of the server's output (stdout, stderr) that starts with `prefix`.
    pub fn wait_for(&self, prefix: &str) -> String {
        let deadline = Instant::now() + PATIENCE;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.lines.recv_timeout(left) {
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

    /// `pledge` with `args`, for this server.
    pub fn command(&self, args: &[&str]) -> Command {
        client(&self.state, &self.sockets, args)
    }

    pub fn pledge(&self, args: &[&str]) -> Output {
        run(&mut self.command(args))
    }

    /// `pledge` with `args`, for this server, on a new pseudo-terminal.
    pub fn on_terminal(&self, args: &[&str]) -> Session {
        Session::spawn(Options::new(PLEDGE).args(client_args(&self.state, &self.sockets, args))).expect("pty")
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.pledge(args);
        assert!(out.status.success(), "pledge {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    pub fn history(&self) -> Vec<serde_json::Value> {
        self.ok(&["history", "--format", "json", "--verify"])
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect()
    }

    pub fn with_agent(&self, program: &str) -> Command {
        let mut command = Command::new(program);
        command.env("SSH_AUTH_SOCK", self.agent()).env_remove("SSH_ASKPASS");
        command
    }
}

/// A server dropped by a test that fails says where it stood: a command that did not end says nothing of that itself,
/// and what only another system shows has to be read from the record of one run.
impl Drop for Server {
    fn drop(&mut self) {
        if !thread::panicking() {
            end("pledge serve", &mut self.child);
            return;
        }
        // Whole lines so far. A question still open ends no line: it comes only once the server has ended.
        let before: Vec<String> = self.lines.try_iter().collect();
        end("pledge serve", &mut self.child);
        let deadline = Instant::now() + Duration::from_secs(1);
        let after: Vec<String> =
            std::iter::from_fn(|| self.lines.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok())
                .collect();
        let mut files = Vec::new();
        list_files(&self.state, &self.state, &mut files);
        files.sort();
        eprintln!(
            "pledge serve of this test, whole lines not yet read:\n{}\nwhat came only when it was ended:\n{}\n\
             its state directory (bytes, name):\n{}",
            before.join("\n"),
            after.join("\n"),
            files.join("\n")
        );
    }
}

/// The files below `dir`, each with its length and its path from `root`; nothing of what they hold.
fn list_files(root: &Path, dir: &Path, found: &mut Vec<String>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        match entry.metadata() {
            Ok(meta) if meta.is_dir() => list_files(root, &entry.path(), found),
            Ok(meta) => {
                let name = entry.path().strip_prefix(root).map(|p| p.display().to_string()).unwrap_or_default();
                found.push(format!("{:>8} {name}", meta.len()));
            }
            Err(_) => {}
        }
    }
}

/// `pledge serve` with its standard input, output and error on a pseudo-terminal.
pub struct ServerOnTerminal {
    pub terminal: Session,
    pub state: PathBuf,
    pub sockets: PathBuf,
    _dir: Dir,
}

impl ServerOnTerminal {
    pub fn start(name: &str) -> Self {
        let (dir, state, sockets, serve) = prepare(name, None, |_, _| {});
        let mut terminal = Session::spawn(Options::new(PLEDGE).args(&serve)).expect("start pledge serve on a pty");
        if let Err(how) = wait_until_bound(&sockets, || terminal.wait(Duration::ZERO).ok()) {
            terminal.kill();
            panic!("{how}; it wrote:\n{}", terminal.read_available());
        }
        Self { terminal, state, sockets, _dir: dir }
    }

    /// `pledge` with `args`, for this server.
    pub fn command(&self, args: &[&str]) -> Command {
        client(&self.state, &self.sockets, args)
    }
}

/// A directory with a private state directory (after `setup`), and the arguments of `pledge serve` for it.
fn prepare(
    name: &str,
    known_hosts: Option<&Path>,
    setup: impl FnOnce(&Path, &Dir),
) -> (Dir, PathBuf, PathBuf, Vec<OsString>) {
    let dir = Dir::new(name);
    let (state, sockets) = (dir.join("state"), dir.join("run"));
    fs::create_dir_all(&state).expect("state dir");
    fs::set_permissions(&state, std::os::unix::fs::PermissionsExt::from_mode(0o700)).expect("chmod");
    setup(&state, &dir);
    let known_hosts = known_hosts.map_or_else(|| dir.join("known_hosts"), Path::to_path_buf);
    let serve = vec![
        "serve".into(),
        "--state-dir".into(),
        state.clone().into(),
        "--socket-dir".into(),
        sockets.clone().into(),
        "--known-hosts".into(),
        known_hosts.into(),
    ];
    (dir, state, sockets, serve)
}

/// Waits until `pledge serve` has bound all three sockets: it binds them one after the other, and a command that
/// runs between the first and the last finds "not running". `ended` says whether it has ended meanwhile.
pub fn wait_until_bound(sockets: &Path, mut ended: impl FnMut() -> Option<ExitStatus>) -> Result<(), String> {
    // A guess for a start on a busy machine with a slow disk; a server that has ended is told at once.
    let deadline = Instant::now() + 3 * PATIENCE;
    for socket in ["agent.sock", "control.sock", "service.sock"] {
        while UnixStream::connect(sockets.join(socket)).is_err() {
            if let Some(status) = ended() {
                return Err(format!("pledge serve did not bind {socket}: ended with {status}"));
            }
            if Instant::now() >= deadline {
                return Err(format!("pledge serve did not bind {socket}: still running after {:?}", 3 * PATIENCE));
            }
            thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

fn client(state: &Path, sockets: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(PLEDGE);
    command.args(client_args(state, sockets, args));
    command
}

fn client_args(state: &Path, sockets: &Path, args: &[&str]) -> Vec<OsString> {
    let dirs = [OsString::from("--state-dir"), state.into(), "--socket-dir".into(), sockets.into()];
    args.iter().map(OsString::from).chain(dirs).collect()
}

/// Whether a pseudo-terminal can be opened here. A sandbox may forbid it: the test says SKIPPED, and fails instead
/// under `P_ERMIT_REQUIRE_PTY` (set, not empty, not `0`), as the tests of `p_ermit::pty` do.
pub fn pty_usable() -> bool {
    if p_ermit::pty::available() {
        return true;
    }
    assert!(
        std::env::var_os("P_ERMIT_REQUIRE_PTY").is_none_or(|v| v.is_empty() || v == "0"),
        "P_ERMIT_REQUIRE_PTY is set and this environment does not allow opening a pty"
    );
    eprintln!("SKIPPED: this environment does not allow opening a pseudo-terminal");
    false
}

/// What `child` wrote, once it has ended; it must end within `PATIENCE`. `what` names it in the failure.
pub fn finish(what: &str, child: Reaped) -> Output {
    finish_within(what, child, PATIENCE)
}

/// As [`finish`], with `wait` in place of `PATIENCE`. No wait here is without an end: not for the child, and not for
/// what it wrote, which something it started may hold open.
pub fn finish_within(what: &str, mut child: Reaped, wait: Duration) -> Output {
    let (stdout, stderr) = (collect(child.stdout.take()), collect(child.stderr.take()));
    let Some(status) = ended_within(&mut child, wait) else {
        end(what, &mut child);
        let wrote = [stdout, stderr].map(|pipe| pipe.recv_timeout(Duration::from_secs(1)).unwrap_or_default());
        let wrote = wrote.map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).concat();
        panic!("{what}: still running after {wait:?}; it wrote:\n{wrote}");
    };
    let read = |pipe: Receiver<Vec<u8>>, name: &str| {
        pipe.recv_timeout(PATIENCE)
            .unwrap_or_else(|_| panic!("{what}: ended with {status}, and its {name} is still open after {PATIENCE:?}"))
    };
    Output { status, stdout: read(stdout, "standard output"), stderr: read(stderr, "standard error") }
}

/// Reads `pipe` to its end in a thread.
fn collect<R: Read + Send + 'static>(pipe: Option<R>) -> Receiver<Vec<u8>> {
    let (sender, all) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(mut pipe) = pipe {
            let _ = pipe.read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
    all
}

/// The status of `child` if it ends within `wait`.
pub fn ended_within(child: &mut Child, wait: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + wait;
    loop {
        if let Some(status) = child.try_wait().expect("try_wait") {
            return Some(status);
        }
        if Instant::now() >= deadline {
            return None;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Kills `child` and waits for its end, at most `PATIENCE`: a child that is still there then fails the test (in a test
/// that fails already, it is only said).
pub fn end(what: &str, child: &mut Child) {
    let _ = child.kill();
    if ended_within(child, PATIENCE).is_none() {
        let said = format!("{what}: killed, and still there after {PATIENCE:?}");
        if thread::panicking() {
            eprintln!("{said}");
        } else {
            panic!("{said}");
        }
    }
}

/// Runs `command` to its end, with nothing on standard input; it must end within `PATIENCE`.
pub fn run(command: &mut Command) -> Output {
    run_within(command, PATIENCE)
}

/// As [`run`], with `wait` in place of `PATIENCE`.
pub fn run_within(command: &mut Command, wait: Duration) -> Output {
    let what = format!("{command:?}");
    let child = spawn(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()));
    finish_within(&what, child, wait)
}

pub fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}
