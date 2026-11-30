//! Shared by the tests that run the real `pledge` binary.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, ExitStatus, Output, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use p_ermit::pty::{Options, Session};

pub const PLEDGE: &str = env!("CARGO_BIN_EXE_pledge");

/// The longest a test waits for a process or for what a terminal shows.
pub const PATIENCE: Duration = Duration::from_secs(20);

pub struct Dir(PathBuf);

impl Dir {
    pub fn new(name: &str) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let unique = format!("pl-it-{}-{}-{name}", std::process::id() % 100_000, NEXT.fetch_add(1, Ordering::Relaxed));
        for base in [std::env::temp_dir(), PathBuf::from("/tmp/claude")] {
            let dir = base.join(&unique);
            fs::create_dir_all(&dir).expect("create dir");
            let probe = dir.join("p.sock");
            if UnixListener::bind(&probe).is_ok() {
                let _ = fs::remove_file(&probe);
                return Self(dir);
            }
            let _ = fs::remove_dir_all(&dir);
        }
        panic!("no directory where a Unix socket can be bound");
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

pub struct Server {
    pub child: Child,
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
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start pledge serve");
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
            let _ = child.wait();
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
        let deadline = Instant::now() + Duration::from_secs(20);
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
        self.command(args).output().expect("run pledge")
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

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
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
fn wait_until_bound(sockets: &Path, mut ended: impl FnMut() -> Option<ExitStatus>) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(10);
    for socket in ["agent.sock", "control.sock", "service.sock"] {
        while UnixStream::connect(sockets.join(socket)).is_err() {
            if let Some(status) = ended() {
                return Err(format!("pledge serve did not bind {socket}: ended with {status}"));
            }
            if Instant::now() >= deadline {
                return Err(format!("pledge serve did not bind {socket}: still running after 10 s"));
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

/// What `child` wrote, once it has ended; it must end within `PATIENCE`.
pub fn finish(mut child: Child) -> Output {
    let deadline = Instant::now() + PATIENCE;
    while child.try_wait().expect("try_wait").is_none() {
        if Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().expect("output");
            panic!("still running after {PATIENCE:?}; it wrote:\n{}", text(&output));
        }
        thread::sleep(Duration::from_millis(20));
    }
    child.wait_with_output().expect("output")
}

pub fn run(command: &mut Command) -> Output {
    command.stdin(Stdio::null()).output().expect("run")
}

pub fn text(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}
