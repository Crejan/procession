//! `preserve serve`: the daemon and its socket (`doc/socket-protocol.md`).
//!
//! What it does in this build: `hello` with `can`, `status`, `health`, the listings, `subscribe`, `jobs`, `attach` and
//! `cancel`; the jobs `backup`, `reprovision`, `prune`, `check` and `verify` that the commands of those names also do,
//! kept by one rule (`p_reserve_core::books`); `snapshots`, `ls` and `read` from repositories it holds open; the job
//! `restore`, which writes from them; and the question for the person's yes with `decline`. With a `[schedule]` it
//! starts the backups that are due itself (`p_reserve_core::schedule`), and after one that stored a snapshot what keeps
//! its target's repository in order (`daemon::upkeep`). `stat` and `find` answer `unsupported` and are not in `can`.
//!
//! **Who may connect.** A peer of the daemon's own user and no other (`p_ermit::peer::Policy::OwnUser`), read at
//! accept from the kernel. Nothing rests on a program's code signature. On a Mac the daemon holds what the peer does
//! not, so there `ls`, `read` and `restore`, which hand out a repository's contents, and `check` and `verify`, which
//! read it back, wait for the person's yes, which
//! macOS asks for and nothing on the socket can give (the record `what-widens-on-preserves-socket`, `crate::owner`). No request
//! names a target's values.
//!
//! Exit codes: 0 stopped by a signal, 3 could not start, 4 usage error. A signal ends the daemon at once: the jobs
//! that were running leave their markers, and the next start records them as interrupted.

mod conn;
mod daemon;
mod proto;

use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use p_ermit::peer::{LOG_INTERVAL, Policy, Throttle, accept};
use p_reserve_core::lock::{LockError, Locks};
use p_reserve_core::platform::{HAS_PLATFORM, MacOs};

use crate::config::{Config, default_config};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::owner::Reading;
use crate::repo::HAS_ENGINE;
use crate::site::Targets;
use daemon::{Daemon, Engine, log};

const USAGE: &str = "usage: preserve serve [--config FILE] [--ledger FILE] [--socket-dir DIR]\n";
const SOCKET_NAME: &str = "p-reserve.sock";

struct Options {
    /// `--config`; `None` for the system's default place.
    config: Option<PathBuf>,
    ledger: Option<PathBuf>,
    socket_dir: Option<PathBuf>,
}

fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { config: None, ledger: None, socket_dir: None };
    let mut args = args.iter();
    while let Some(&arg) = args.next() {
        let mut value = |what: &str| args.next().copied().ok_or_else(|| format!("{arg} needs {what}"));
        match arg {
            "--config" => options.config = Some(value("a file")?.into()),
            "--ledger" => options.ledger = Some(value("a file")?.into()),
            "--socket-dir" => options.socket_dir = Some(value("a directory")?.into()),
            other => return Err(format!("unknown argument {}", p_reserve_core::text::shown(other))),
        }
    }
    Ok(options)
}

/// Where the socket lives when `--socket-dir` is not given: a workstation's daemon in the person's own place
/// (`$XDG_RUNTIME_DIR/p-reserve` on Linux, `~/Library/Application Support/p-reserve` on macOS), a host daemon (root)
/// in `/run/p-reserve`.
fn default_socket_dir() -> Result<PathBuf, String> {
    let env = |name: &str| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
    if cfg!(target_os = "macos") {
        let home = env("HOME").ok_or("HOME is not set: give --socket-dir")?;
        return Ok(home.join("Library/Application Support/p-reserve"));
    }
    // SAFETY: `geteuid` has no preconditions.
    if unsafe { libc::geteuid() } == 0 {
        return Ok(PathBuf::from("/run/p-reserve"));
    }
    let runtime = env("XDG_RUNTIME_DIR").ok_or("XDG_RUNTIME_DIR is not set: give --socket-dir")?;
    Ok(runtime.join("p-reserve"))
}

/// The socket's directory: made 0700 if it is not there; if it is, it must be a directory (not a link) of this user
/// that no one else can enter or write.
pub(crate) fn prepare_dir(dir: &Path) -> Result<(), String> {
    match std::fs::symlink_metadata(dir) {
        Ok(meta) => {
            // SAFETY: `geteuid` has no preconditions.
            let own = unsafe { libc::geteuid() };
            if !meta.is_dir() || meta.uid() != own || meta.permissions().mode() & 0o077 != 0 {
                return Err(format!(
                    "{} must be a directory of this user that no one else can enter (mode 0700)",
                    dir.display()
                ));
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("cannot make {}: {e}", dir.display())),
        Err(e) => Err(format!("cannot look at {}: {e}", dir.display())),
    }
}

/// Bind the socket at `path`, mode 0600, as the one daemon of its directory: the lock `<path>.lock` is taken before
/// the socket is looked at, and is the daemon's while what comes with the listener lives, so that of two that start at
/// once the second refuses. A socket that nobody answers on is a dead daemon's and is replaced; one that answers is
/// another daemon (one that holds no lock), and anything else at that path is left alone.
fn bind(path: &Path) -> Result<(UnixListener, Locks), String> {
    let mut lock = path.as_os_str().to_owned();
    lock.push(".lock");
    let mut only = Locks::default();
    only.take(Path::new(&lock), Duration::ZERO, &format!("preserve serve, pid {}", std::process::id())).map_err(
        |e| match e {
            LockError::Busy { holder, .. } => {
                format!("another daemon answers on {} or is starting there: {holder}", path.display())
            }
            LockError::Unusable { .. } => e.to_string(),
        },
    )?;
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_socket() => {
            if UnixStream::connect(path).is_ok() {
                return Err(format!("another daemon answers on {}", path.display()));
            }
            between();
            std::fs::remove_file(path).map_err(|e| format!("cannot remove the dead socket {}: {e}", path.display()))?;
        }
        Ok(_) => return Err(format!("{} exists and is not a socket", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(format!("cannot look at {}: {e}", path.display())),
    }
    let listener = UnixListener::bind(path).map_err(|e| format!("cannot bind {}: {e}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
        .map_err(|e| format!("cannot set the mode of {}: {e}", path.display()))?;
    Ok((listener, only))
}

#[cfg(test)]
thread_local! {
    /// What a test does once where another daemon may start: between finding the socket dead and removing it.
    static BETWEEN: std::cell::Cell<Option<Box<dyn FnOnce()>>> = const { std::cell::Cell::new(None) };
}

fn between() {
    #[cfg(test)]
    if let Some(meanwhile) = BETWEEN.take() {
        meanwhile();
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

fn catch_signals() {
    for signal in [libc::SIGTERM, libc::SIGINT] {
        // SAFETY: the handler only stores into an atomic, which is async-signal-safe.
        unsafe {
            libc::signal(signal, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
}

/// Run the verb; returns the process exit code.
pub fn run(args: &[&str]) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            eprint!("preserve serve: {message}\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    match serve(&options) {
        Ok(()) => 0,
        Err(message) => {
            eprintln!("preserve serve: {}", p_reserve_core::text::for_log(&message));
            EXIT_FAILED
        }
    }
}

fn serve(options: &Options) -> Result<(), String> {
    let config = Config::for_daemon(options.config.as_deref(), &default_config(), &Targets::of_this_system())?;
    config.declared()?;
    let schedule = config.policy()?;
    if !HAS_PLATFORM && schedule.is_some_and(|s| s.idle_for.is_some() || s.external_power || s.network) {
        // Every run would be held for good: say so now.
        return Err("[schedule] idle_for, external_power and network cannot be read on this system".to_owned());
    }
    // A file of choices that cannot be used ends the start, as a configuration that cannot be used does.
    let choices = crate::choices::Choices::of(&config)?;
    let books = crate::write::open_books(&config, options.ledger.as_deref()).map_err(|f| f.detail)?;
    // Jobs that began and never ended are told before anything is served.
    for found in books.recover().map_err(|e| e.to_string())? {
        log(&format!("a job that began and never ended is recorded as interrupted ({} pair(s))", found.pairs.len()));
    }
    let dir = match &options.socket_dir {
        Some(dir) => dir.clone(),
        None => default_socket_dir()?,
    };
    prepare_dir(&dir)?;
    let path = dir.join(SOCKET_NAME);
    let (listener, _only) = bind(&path)?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    catch_signals();
    let mut daemon = Daemon::new(
        config,
        books,
        Arc::new(Engine { machine: p_reserve_core::snapshot::machine::Machine::system }),
        HAS_ENGINE,
        Reading::of_this_system(),
    )
    .with_choices(choices);
    // the schedule the person's choices come to, not the file's alone
    let schedule = if schedule.is_some() { daemon.config().policy()? } else { None };
    if let Some(policy) = schedule {
        if !HAS_ENGINE {
            log("this build has no repository engine: no schedule is kept");
        }
        daemon = daemon.with_schedule(policy, Arc::new(MacOs));
    }
    let daemon = Arc::new(daemon);
    log(&format!("serving on {}", path.display()));
    let scheduler = Arc::clone(&daemon);
    std::thread::Builder::new()
        .name("schedule".to_owned())
        .spawn(move || scheduler.keep_schedule(&STOP))
        .map_err(|e| format!("cannot start the schedule: {e}"))?;
    let mut throttle = Throttle::new("preserve serve", LOG_INTERVAL);
    while !STOP.load(Ordering::SeqCst) {
        let mut ready = libc::pollfd { fd: listener.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        // SAFETY: `ready` is one valid `pollfd` and the count says so.
        let n = unsafe { libc::poll(&raw mut ready, 1, 200) };
        if n <= 0 {
            continue;
        }
        match listener.accept() {
            Ok((stream, _)) => {
                let admitted = accept(&stream, &Policy::OwnUser, "the socket", &mut throttle, &mut |line| {
                    eprintln!("{line}");
                });
                let Some(peer) = admitted else { continue };
                match conn::start(&daemon, stream, peer.program().map(str::to_owned)) {
                    Ok(Some(())) => {}
                    Ok(None) => log("a connection was refused: too many are open"),
                    Err(e) => log(&format!("a connection could not be served: {e}")),
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
            Err(e) => {
                log(&format!("accept failed: {e}"));
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
    daemon.stop();
    log("stopping");
    let _ = std::fs::remove_file(&path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_daemon_starting_at_once_refuses_and_the_first_keeps_its_socket() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(SOCKET_NAME);
        // A dead daemon's socket: a file at which nothing takes a connection. Not a listener just closed, which a
        // command another test is starting may still hold open.
        drop(std::os::unix::net::UnixDatagram::bind(&path).unwrap());
        let (told, second) = std::sync::mpsc::channel();
        let other = path.clone();
        BETWEEN.set(Some(Box::new(move || told.send(bind(&other)).unwrap())));
        let (first, _only) = bind(&path).unwrap();
        let refused = second.recv().unwrap().map(drop).unwrap_err();
        assert!(refused.contains("another daemon"), "{refused}");
        // the path still leads to the first
        let _client = UnixStream::connect(&path).unwrap();
        first.set_nonblocking(true).unwrap();
        first.accept().unwrap();
    }
}
