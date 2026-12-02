//! A pseudo-terminal for tests (feature `test-support`, never in a product build): spawn a program on a new pty, type
//! into it and wait for what it shows, the way a person at a terminal would. For the real-binary tests of programs that
//! ask questions only on a terminal (`pledge`'s development-form questions) and for the stage-1 harness.
//!
//! **How a pty is made:** `posix_openpt`, `grantpt`, `unlockpt`, `ptsname_r` (Linux) or `ptsname` behind a lock (macOS,
//! which has no `ptsname_r`), not `openpty`: the same four calls on both systems, no `libutil` to link. The master end is
//! kept here; the slave end becomes the child's standard input, output and (by default) error, **and its controlling
//! terminal in a session of its own** (`setsid`, `TIOCSCTTY` in the child), so `isatty(0)` and `isatty(1)` are true and a
//! hang or a stray `SIGHUP` cannot reach the runner's terminal. What differs between the systems: Linux returns `EIO`
//! from a read of the master when the child side is gone, macOS returns end of file (both are "closed" here); output
//! processing turns `\n` into `\r\n` on both (stripped here by default); `ptsname_r` and the lock as said.
//!
//! **The end of the output:** the slave end stays open here for the life of the session (macOS may discard unread output when
//! the last slave descriptor closes), so the terminal is "closed" when the child has exited and a read finds nothing more,
//! or when the master reports end of file (`EIO` on Linux). `select` is used, not `poll`, which is not reliable on devices on
//! macOS.
//!
//! **What the child starts with:** `SIGPIPE` at its default, an empty signal mask, `FD_CLOEXEC` on every descriptor above
//! 2 (so a program it starts cannot inherit the pty or anything the runner leaked), a window of 80 by 24, echo **off**
//! unless asked for (a typed answer would otherwise match the caller's next pattern).
//!
//! **The end of the child:** macOS keeps a session leader in its exit until the output of its terminal has been read or the
//! terminal is gone, so a wait for the child that does not read never ends there. Every wait here has a deadline and reads
//! what the terminal shows meanwhile (kept for the next read); a kill that has not ended the child by then closes the
//! terminal, which discards the rest, and waits once more.
//!
//! Dropping a [`Session`] kills the child's whole process group and reaps it: a failed test leaves nothing behind.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::fmt;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

/// What to start and how.
#[derive(Debug, Clone)]
pub struct Options {
    program: OsString,
    args: Vec<OsString>,
    env: Vec<(OsString, OsString)>,
    clear_env: bool,
    cwd: Option<PathBuf>,
    stderr_pipe: bool,
    stdout_pipe: bool,
    echo: bool,
    strip_ansi: bool,
}

impl Options {
    /// `program` on a new pty, with the parent's environment.
    pub fn new(program: impl AsRef<OsStr>) -> Options {
        Options {
            program: program.as_ref().to_owned(),
            args: Vec::new(),
            env: Vec::new(),
            clear_env: false,
            cwd: None,
            stderr_pipe: false,
            stdout_pipe: false,
            echo: false,
            strip_ansi: true,
        }
    }

    /// One argument.
    #[must_use]
    pub fn arg(mut self, arg: impl AsRef<OsStr>) -> Options {
        self.args.push(arg.as_ref().to_owned());
        self
    }

    /// Arguments.
    #[must_use]
    pub fn args<I, S>(mut self, args: I) -> Options
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        self.args.extend(args.into_iter().map(|a| a.as_ref().to_owned()));
        self
    }

    /// One environment variable, set for the child (on top of the parent's unless [`Options::clear_env`]).
    #[must_use]
    pub fn env(mut self, key: impl AsRef<OsStr>, value: impl AsRef<OsStr>) -> Options {
        self.env.push((key.as_ref().to_owned(), value.as_ref().to_owned()));
        self
    }

    /// Start from an empty environment: only what [`Options::env`] sets.
    #[must_use]
    pub fn clear_env(mut self) -> Options {
        self.clear_env = true;
        self
    }

    /// The working directory.
    #[must_use]
    pub fn cwd(mut self, dir: impl AsRef<Path>) -> Options {
        self.cwd = Some(dir.as_ref().to_owned());
        self
    }

    /// Standard error on a pipe of its own ([`Session::take_stderr`]) instead of the pty.
    #[must_use]
    pub fn stderr_pipe(mut self) -> Options {
        self.stderr_pipe = true;
        self
    }

    /// Standard output on a pipe of its own ([`Session::take_stdout`]) instead of the pty (standard input and, unless
    /// piped too, standard error stay on it).
    #[must_use]
    pub fn stdout_pipe(mut self) -> Options {
        self.stdout_pipe = true;
        self
    }

    /// The terminal echoes what is typed. Off by default.
    #[must_use]
    pub fn echo(mut self, on: bool) -> Options {
        self.echo = on;
        self
    }

    /// Keep escape sequences and carriage returns in what [`Session::read_until`] returns (the raw bytes are always
    /// available from [`Session::raw`]).
    #[must_use]
    pub fn keep_ansi(mut self) -> Options {
        self.strip_ansi = false;
        self
    }
}

/// Why a read did not find its pattern. Both carry what was shown meanwhile (kept for the next call), escaped in the
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadError {
    /// The deadline passed.
    Timeout { shown: String },
    /// The terminal closed (the child ended or closed it) before the pattern came.
    Closed { shown: String },
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (what, shown) = match self {
            ReadError::Timeout { shown } => ("timed out waiting", shown),
            ReadError::Closed { shown } => ("the terminal closed while waiting", shown),
        };
        write!(f, "{what}; shown so far: {}", crate::text::escape_clipped(shown, 400).text)
    }
}

impl std::error::Error for ReadError {}

/// Why a wait for the child did not end in a status.
#[derive(Debug)]
pub enum WaitError {
    /// The deadline passed; the child still runs.
    Timeout,
    Io(io::Error),
}

impl fmt::Display for WaitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WaitError::Timeout => f.write_str("timed out waiting for the child to end"),
            WaitError::Io(e) => write!(f, "waiting for the child failed: {e}"),
        }
    }
}

impl std::error::Error for WaitError {}

/// How long a killed child is given to end while its terminal is read, and once more after the terminal is closed.
const REAP: Duration = Duration::from_secs(5);

/// The pause between two looks at the child.
const STEP: Duration = Duration::from_millis(2);

/// How far through an escape sequence the reader is, across chunks.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Escape {
    None,
    /// After ESC.
    Esc,
    /// In `ESC [ ... <final byte 0x40-0x7e>`.
    Csi,
    /// In `ESC ] ... (BEL or ESC \)`.
    Osc,
    /// In an OSC, after an ESC.
    OscEsc,
}

/// A child on a pseudo-terminal.
pub struct Session {
    child: Child,
    master: Option<OwnedFd>,
    /// The slave end, **kept open here for the life of the session**: macOS may drop output that has not been read when the
    /// last slave descriptor closes, so the end of the output is found from the child's exit (and the read finding nothing
    /// more), not from the slave closing.
    slave: Option<OwnedFd>,
    /// What was shown and not yet returned (processed: escapes and carriage returns removed unless `keep_ansi`).
    text: Vec<u8>,
    raw: Vec<u8>,
    escape: Escape,
    strip: bool,
    closed: bool,
    /// The child has been waited for: its process group id may be anybody's now.
    reaped: bool,
    status: Option<ExitStatus>,
}

fn errno() -> io::Error {
    io::Error::last_os_error()
}

fn cvt(result: libc::c_int) -> io::Result<libc::c_int> {
    if result < 0 { Err(errno()) } else { Ok(result) }
}

/// The name of the slave end. `ptsname` is not thread safe and macOS has no `ptsname_r`: one lock for the call.
fn slave_name(master: RawFd) -> io::Result<CString> {
    #[cfg(target_os = "linux")]
    {
        let mut buffer = [0 as libc::c_char; 256];
        // SAFETY: `buffer` is valid for the length given and `master` is an open master pty.
        cvt(unsafe { libc::ptsname_r(master, buffer.as_mut_ptr(), buffer.len()) })?;
        // SAFETY: `ptsname_r` wrote a NUL-terminated string inside `buffer`.
        Ok(unsafe { CStr::from_ptr(buffer.as_ptr()) }.to_owned())
    }
    #[cfg(not(target_os = "linux"))]
    {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = LOCK.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        // SAFETY: `master` is an open master pty; the returned string is copied before the lock is released.
        let name = unsafe { libc::ptsname(master) };
        if name.is_null() {
            return Err(errno());
        }
        // SAFETY: `ptsname` returned a NUL-terminated string that stays valid until the next call, made under the lock.
        Ok(unsafe { CStr::from_ptr(name) }.to_owned())
    }
}

/// Whether this environment lets a pty be opened at all (a sandbox may forbid `/dev/ptmx`): the tests that need one say
/// SKIPPED where it does not, and fail instead under `P_ERMIT_REQUIRE_PTY=1`.
#[must_use]
pub fn available() -> bool {
    open_pty(false).is_ok()
}

/// A new pty: its master end, and the slave end opened.
fn open_pty(echo: bool) -> io::Result<(OwnedFd, OwnedFd)> {
    // SAFETY: `posix_openpt` takes flags only; the descriptor it returns is ours.
    let master = cvt(unsafe { libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY) })?;
    // SAFETY: `master` is a fresh descriptor that nothing else owns.
    let master = unsafe { OwnedFd::from_raw_fd(master) };
    // Close-on-exec at once (and non-blocking: reads and writes are polled here).
    // SAFETY: `fcntl` on a descriptor we own.
    unsafe {
        cvt(libc::fcntl(master.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC))?;
        let flags = cvt(libc::fcntl(master.as_raw_fd(), libc::F_GETFL))?;
        cvt(libc::fcntl(master.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK))?;
    }
    // SAFETY: `master` is an open master pty.
    cvt(unsafe { libc::grantpt(master.as_raw_fd()) })?;
    // SAFETY: as above.
    cvt(unsafe { libc::unlockpt(master.as_raw_fd()) })?;
    let name = slave_name(master.as_raw_fd())?;
    // SAFETY: `name` is a NUL-terminated path; the flags are plain.
    let slave = cvt(unsafe { libc::open(name.as_ptr(), libc::O_RDWR | libc::O_NOCTTY | libc::O_CLOEXEC) })?;
    // SAFETY: `slave` is a fresh descriptor that nothing else owns.
    let slave = unsafe { OwnedFd::from_raw_fd(slave) };
    // SAFETY: `termios` is plain data for which all-zero is valid; `tcgetattr` fills it, `tcsetattr` reads it.
    unsafe {
        let mut termios: libc::termios = std::mem::zeroed();
        cvt(libc::tcgetattr(slave.as_raw_fd(), &raw mut termios))?;
        if !echo {
            termios.c_lflag &= !(libc::ECHO | libc::ECHOE | libc::ECHOK | libc::ECHONL);
        }
        cvt(libc::tcsetattr(slave.as_raw_fd(), libc::TCSANOW, &raw const termios))?;
        let size = libc::winsize { ws_row: 24, ws_col: 80, ws_xpixel: 0, ws_ypixel: 0 };
        cvt(libc::ioctl(slave.as_raw_fd(), libc::TIOCSWINSZ as _, &raw const size))?;
    }
    Ok((master, slave))
}

impl Session {
    /// Start the program on a new pty.
    pub fn spawn(options: Options) -> io::Result<Session> {
        let (master, slave) = open_pty(options.echo)?;
        let mut command = Command::new(&options.program);
        command.args(&options.args);
        if options.clear_env {
            command.env_clear();
        }
        command.envs(options.env.iter().map(|(k, v)| (k, v)));
        if let Some(dir) = &options.cwd {
            command.current_dir(dir);
        }
        let dup = |fd: &OwnedFd| fd.try_clone().map(Stdio::from);
        command.stdin(dup(&slave)?);
        command.stdout(if options.stdout_pipe { Stdio::piped() } else { dup(&slave)? });
        command.stderr(if options.stderr_pipe { Stdio::piped() } else { dup(&slave)? });
        // SAFETY: the closure runs in the forked child before `exec` and uses only async-signal-safe calls (`setsid`,
        // `ioctl`, `signal`, `sigemptyset`, `sigprocmask`, `sysconf`, `fcntl`); it allocates nothing.
        unsafe {
            command.pre_exec(|| {
                // A session of its own, with the pty (already standard input) as its controlling terminal.
                cvt(libc::setsid())?;
                cvt(libc::ioctl(0, libc::TIOCSCTTY as _, 0))?;
                // A known state: SIGPIPE at its default and nothing blocked.
                libc::signal(libc::SIGPIPE, libc::SIG_DFL);
                let mut set: libc::sigset_t = std::mem::zeroed();
                libc::sigemptyset(&raw mut set);
                libc::sigprocmask(libc::SIG_SETMASK, &raw const set, std::ptr::null_mut());
                // Close-on-exec on everything above 2: a program this child starts cannot inherit the pty or a
                // descriptor the runner leaked. (Not closed here: the descriptor `std` reports an `exec` failure on.)
                let max = libc::sysconf(libc::_SC_OPEN_MAX).clamp(256, 65_536);
                for fd in 3..max {
                    libc::fcntl(fd as libc::c_int, libc::F_SETFD, libc::FD_CLOEXEC);
                }
                Ok(())
            });
        }
        let child = command.spawn()?;
        Ok(Session {
            child,
            master: Some(master),
            slave: Some(slave),
            text: Vec::new(),
            raw: Vec::new(),
            escape: Escape::None,
            strip: options.strip_ansi,
            closed: false,
            reaped: false,
            status: None,
        })
    }

    /// The child's process id.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Standard output, if [`Options::stdout_pipe`] was asked for.
    pub fn take_stdout(&mut self) -> Option<std::process::ChildStdout> {
        self.child.stdout.take()
    }

    /// Standard error, if [`Options::stderr_pipe`] was asked for.
    pub fn take_stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.stderr.take()
    }

    /// Everything the terminal showed so far, **raw** (escapes and carriage returns included), including what
    /// [`Session::read_until`] already returned.
    #[must_use]
    pub fn raw(&self) -> &[u8] {
        &self.raw
    }

    fn fd(&self) -> Option<RawFd> {
        self.master.as_ref().map(AsRawFd::as_raw_fd)
    }

    fn feed(&mut self, bytes: &[u8]) {
        self.raw.extend_from_slice(bytes);
        if !self.strip {
            self.text.extend_from_slice(bytes);
            return;
        }
        for &b in bytes {
            self.escape = match (self.escape, b) {
                (Escape::None, 0x1b) => Escape::Esc,
                (Escape::None, b'\r') => Escape::None,
                (Escape::None, _) => {
                    self.text.push(b);
                    Escape::None
                }
                (Escape::Esc, b'[') => Escape::Csi,
                (Escape::Esc, b']') => Escape::Osc,
                (Escape::Esc, _) => Escape::None,
                (Escape::Csi, 0x40..=0x7e) => Escape::None,
                (Escape::Csi, _) => Escape::Csi,
                (Escape::Osc, 0x07) => Escape::None,
                (Escape::Osc, 0x1b) => Escape::OscEsc,
                (Escape::Osc, _) => Escape::Osc,
                (Escape::OscEsc, b'\\') => Escape::None,
                (Escape::OscEsc, _) => Escape::Osc,
            };
        }
    }

    /// The child's status if it has ended (kept), without waiting.
    fn poll(&mut self) -> io::Result<Option<ExitStatus>> {
        if self.status.is_none()
            && let Some(status) = self.child.try_wait()?
        {
            self.status = Some(status);
            self.reaped = true;
        }
        Ok(self.status)
    }

    /// Whether the child has ended (its status is kept).
    fn exited(&mut self) -> bool {
        matches!(self.poll(), Ok(Some(_)))
    }

    /// The child's status if it ends within `deadline`. What its terminal shows meanwhile is read and kept, once even
    /// with a deadline of zero: on macOS the child ends only when that output has been read.
    fn ended_within(&mut self, deadline: Duration) -> io::Result<Option<ExitStatus>> {
        let started = Instant::now();
        loop {
            if let Some(status) = self.poll()? {
                return Ok(Some(status));
            }
            let left = deadline.saturating_sub(started.elapsed());
            let step = left.min(STEP);
            // A closed terminal has nothing to read: only the pause is left.
            if self.closed || self.pump(step).is_err() {
                std::thread::sleep(step);
            }
            if left.is_zero() {
                return self.poll();
            }
        }
    }

    /// Microseconds below a million as a `suseconds_t`: an `i64` on Linux (every `u32` fits), an `i32` on macOS.
    #[cfg(target_os = "linux")]
    fn microseconds(micros: u32) -> libc::suseconds_t {
        libc::suseconds_t::from(micros)
    }
    #[cfg(not(target_os = "linux"))]
    fn microseconds(micros: u32) -> libc::suseconds_t {
        libc::suseconds_t::try_from(micros).unwrap_or(0)
    }

    /// Wait up to `wait` for the master to be readable or writable (`select`, not `poll`: `poll` is not reliable on devices
    /// on macOS).
    fn wait_ready(fd: RawFd, wait: Duration, write: bool) -> io::Result<bool> {
        if usize::try_from(fd).map_or(true, |n| n >= libc::FD_SETSIZE) {
            return Err(io::Error::other("the terminal's descriptor is too large for select"));
        }
        // SAFETY: `fd_set` is plain data; `FD_ZERO` and `FD_SET` write inside it for a descriptor below `FD_SETSIZE`.
        let mut set: libc::fd_set = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        unsafe {
            libc::FD_ZERO(&raw mut set);
            libc::FD_SET(fd, &raw mut set);
        }
        let mut timeout = libc::timeval {
            tv_sec: libc::time_t::try_from(wait.as_secs()).unwrap_or(libc::time_t::MAX),
            tv_usec: Self::microseconds(wait.subsec_micros()),
        };
        let (read, write_set): (*mut libc::fd_set, *mut libc::fd_set) =
            if write { (std::ptr::null_mut(), &raw mut set) } else { (&raw mut set, std::ptr::null_mut()) };
        // SAFETY: one valid set, `fd + 1` its bound, a valid timeout; the unused sets are null.
        let ready = unsafe { libc::select(fd + 1, read, write_set, std::ptr::null_mut(), &raw mut timeout) };
        if ready < 0 {
            let e = errno();
            return if e.kind() == io::ErrorKind::Interrupted { Ok(false) } else { Err(e) };
        }
        Ok(ready > 0)
    }

    /// Read what is there, waiting at most `wait` for the first bytes. Sets `closed` when the child has ended and there is
    /// nothing more to read, or the terminal closed (end of file, or `EIO` on Linux).
    fn pump(&mut self, wait: Duration) -> io::Result<()> {
        let Some(fd) = self.fd() else {
            self.closed = true;
            return Ok(());
        };
        let before = self.raw.len();
        Self::wait_ready(fd, wait, false)?;
        loop {
            let mut buffer = [0_u8; 4096];
            // SAFETY: `buffer` is valid for the length given.
            let n = unsafe { libc::read(fd, buffer.as_mut_ptr().cast(), buffer.len()) };
            if n > 0 {
                self.feed(&buffer[..n as usize]);
                continue;
            }
            if n == 0 {
                self.closed = true;
                return Ok(());
            }
            let e = errno();
            match e.raw_os_error() {
                Some(libc::EAGAIN) => break,
                Some(libc::EINTR) => continue,
                // Linux: the child side is gone. (macOS says end of file, above.)
                Some(libc::EIO) => {
                    self.closed = true;
                    return Ok(());
                }
                _ => return Err(e),
            }
        }
        // We hold the slave open, so the terminal does not end by itself: it ended when the child has and a read finds
        // nothing more (the exit is looked at after the read, so output written just before it is not lost).
        if self.raw.len() == before && self.exited() {
            self.closed = true;
        }
        Ok(())
    }

    fn take(&mut self, end: usize) -> String {
        let rest = self.text.split_off(end);
        let taken = std::mem::replace(&mut self.text, rest);
        String::from_utf8_lossy(&taken).into_owned()
    }

    /// Wait until the terminal has shown `pattern` (a substring) and return everything shown up to and including it;
    /// what came after stays for the next call. A real timeout of `deadline` is inside: [`ReadError::Timeout`] (what was
    /// shown stays too), or [`ReadError::Closed`] if the terminal ended first.
    pub fn read_until(&mut self, pattern: &str, deadline: Duration) -> Result<String, ReadError> {
        let started = Instant::now();
        loop {
            if let Some(at) = find(&self.text, pattern.as_bytes()) {
                return Ok(self.take(at + pattern.len()));
            }
            let shown = || String::from_utf8_lossy(&self.text).into_owned();
            if self.closed {
                return Err(ReadError::Closed { shown: shown() });
            }
            let Some(left) = deadline.checked_sub(started.elapsed()).filter(|d| !d.is_zero()) else {
                return Err(ReadError::Timeout { shown: shown() });
            };
            if self.pump(left.min(Duration::from_millis(200))).is_err() {
                self.closed = true;
            }
        }
    }

    /// Everything shown so far that has not been returned, without waiting.
    pub fn read_available(&mut self) -> String {
        let _ = self.pump(Duration::ZERO);
        let end = self.text.len();
        self.take(end)
    }

    fn write_all(&mut self, bytes: &[u8]) -> io::Result<()> {
        let Some(fd) = self.fd() else {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "the terminal is closed"));
        };
        let mut written = 0;
        let started = Instant::now();
        while written < bytes.len() {
            // SAFETY: the slice is valid for the length given.
            let n = unsafe { libc::write(fd, bytes[written..].as_ptr().cast(), bytes.len() - written) };
            if n >= 0 {
                written += n as usize;
                continue;
            }
            let e = errno();
            match e.raw_os_error() {
                Some(libc::EINTR) => {}
                Some(libc::EAGAIN) => {
                    if started.elapsed() > Duration::from_secs(10) {
                        return Err(io::Error::new(io::ErrorKind::TimedOut, "the terminal does not take input"));
                    }
                    let _ = Self::wait_ready(fd, Duration::from_millis(100), true);
                }
                _ => return Err(e),
            }
        }
        Ok(())
    }

    /// Type `text` and Enter.
    pub fn type_line(&mut self, text: &str) -> io::Result<()> {
        self.write_all(text.as_bytes())?;
        self.write_all(b"\n")
    }

    /// Type `text` without Enter.
    pub fn type_text(&mut self, text: &str) -> io::Result<()> {
        self.write_all(text.as_bytes())
    }

    /// Send end of file (Ctrl-D): the child's read of a line ends with nothing if it is sent at the start of a line (on a
    /// partial line the first one delivers the line, a second is the end).
    pub fn send_eof(&mut self) -> io::Result<()> {
        self.write_all(&[0x04])
    }

    /// Close the terminal's master end: the child's session leader gets `SIGHUP`, and a read of its terminal ends.
    pub fn close_terminal(&mut self) {
        self.master = None;
        self.slave = None;
        self.closed = true;
    }

    /// Wait for the child to end, at most `deadline`. What the terminal shows meanwhile is read and kept for the next
    /// read.
    pub fn wait(&mut self, deadline: Duration) -> Result<ExitStatus, WaitError> {
        match self.ended_within(deadline) {
            Ok(Some(status)) => Ok(status),
            Ok(None) => Err(WaitError::Timeout),
            Err(e) => Err(WaitError::Io(e)),
        }
    }

    /// Kill the child and everything in its process group, and reap it. What it still wrote is read meanwhile; if it has
    /// not ended after [`REAP`], the terminal is closed, which discards the rest, and it is given [`REAP`] once more.
    ///
    /// # Panics
    ///
    /// If the child has not ended by then. In a thread that panics already this is only written to standard error.
    pub fn kill(&mut self) {
        if self.reaped {
            return;
        }
        if let Ok(pid) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: `kill` with the process group of our own child (its own session leader, not yet waited for, so the
            // id is still its own), and a signal number.
            unsafe { libc::kill(-pid, libc::SIGKILL) };
        }
        let _ = self.child.kill();
        // An error says that there is no child to wait for.
        let mut ended = !matches!(self.ended_within(REAP), Ok(None));
        if !ended {
            self.close_terminal();
            ended = !matches!(self.ended_within(REAP), Ok(None));
        }
        // Ended or not, it is not signalled or waited for again.
        self.reaped = true;
        if !ended {
            let what = format!(
                "pty: the killed child {} did not end: waited {REAP:?} with its terminal read, then {REAP:?} more \
                 with it closed",
                self.child.id()
            );
            if std::thread::panicking() {
                eprintln!("{what}");
            } else {
                panic!("{what}");
            }
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.kill();
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    use std::os::unix::process::ExitStatusExt;

    /// A helper for the tests of this module: an exit status as a code.
    fn code(status: ExitStatus) -> Option<i32> {
        status.code().or_else(|| status.signal().map(|s| 128 + s))
    }

    const SECONDS: Duration = Duration::from_secs(10);

    fn sh(script: &str) -> Options {
        Options::new("/bin/sh").arg("-c").arg(script)
    }

    /// Whether the test may run: a sandbox that forbids opening a pty says SKIPPED, and `P_ERMIT_REQUIRE_PTY=1` makes
    /// that a failure.
    fn usable() -> bool {
        if available() {
            return true;
        }
        assert!(
            std::env::var_os("P_ERMIT_REQUIRE_PTY").is_none_or(|v| v.is_empty() || v == "0"),
            "P_ERMIT_REQUIRE_PTY is set and this environment does not allow opening a pty"
        );
        eprintln!("SKIPPED: this environment does not allow opening a pseudo-terminal");
        false
    }

    #[test]
    fn a_child_asks_and_reads_the_typed_answer() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(sh(r#"printf 'Question? '; read a; echo "got:$a"; exit 3"#)).unwrap();
        assert_eq!(s.read_until("Question? ", SECONDS).unwrap(), "Question? ");
        s.type_line("yes please").unwrap();
        assert_eq!(s.read_until("got:yes please\n", SECONDS).unwrap(), "got:yes please\n");
        assert_eq!(code(s.wait(SECONDS).unwrap()), Some(3));
    }

    #[test]
    fn standard_input_output_and_error_are_a_terminal_in_a_session_of_its_own() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(sh(
            r#"[ -t 0 ] && [ -t 1 ] && [ -t 2 ] && echo "tty012"; tty; echo "sid:$(ps -o sess= -p $$ 2>/dev/null | tr -d ' ')""#,
        ))
        .unwrap();
        assert!(s.read_until("tty012\n", SECONDS).is_ok());
        let device = s.read_until("\n", SECONDS).unwrap();
        assert!(device.starts_with("/dev/tty") || device.starts_with("/dev/pts"), "{device:?}");
        // Its own session: the child leads it, so its session id is its own process id, not the runner's.
        let line = s.read_until("\n", SECONDS).unwrap();
        // SAFETY: `getsid(0)` has no preconditions.
        let ours = unsafe { libc::getsid(0) };
        assert!(!line.contains(&format!("sid:{ours}\n")), "{line:?}");
    }

    #[test]
    fn echo_is_off_by_default_and_on_when_asked() {
        if !usable() {
            return;
        }
        // `cat` shows each typed line once; with the terminal echoing it would show it twice.
        let mut off = Session::spawn(Options::new("/bin/cat")).unwrap();
        off.type_line("typed-1").unwrap();
        assert_eq!(off.read_until("typed-1\n", SECONDS).unwrap(), "typed-1\n");
        assert!(matches!(off.read_until("typed-1", Duration::from_millis(400)), Err(ReadError::Timeout { .. })));
        let mut on = Session::spawn(Options::new("/bin/cat").echo(true)).unwrap();
        on.type_line("typed-2").unwrap();
        assert!(on.read_until("typed-2\ntyped-2\n", SECONDS).is_ok(), "the echo, then cat's own");
    }

    #[test]
    fn the_timeout_is_inside_and_what_was_shown_stays() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(sh("printf 'partial'; sleep 30")).unwrap();
        let started = Instant::now();
        let e = s.read_until("never", Duration::from_millis(500)).unwrap_err();
        assert_eq!(e, ReadError::Timeout { shown: "partial".into() });
        assert!(started.elapsed() >= Duration::from_millis(500) && started.elapsed() < Duration::from_secs(5));
        assert!(e.to_string().contains("partial"));
        assert_eq!(s.read_available(), "partial", "kept for the next call");
        assert_eq!(s.read_available(), "");
        assert!(matches!(s.wait(Duration::from_millis(100)), Err(WaitError::Timeout)));
    }

    #[test]
    fn the_rest_after_a_match_is_kept_for_the_next_call_and_raw_has_everything() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(sh(r#"printf '\033[31mred\033[0m one\ntwo\n'"#)).unwrap();
        assert_eq!(s.read_until("one\n", SECONDS).unwrap(), "red one\n", "escapes and carriage returns stripped");
        assert_eq!(s.read_until("two\n", SECONDS).unwrap(), "two\n");
        assert!(s.raw().windows(5).any(|w| w == b"\x1b[31m"), "the raw bytes are kept");
        let mut keep = Session::spawn(sh(r#"printf '\033[1mx\033[0m\n'"#).keep_ansi()).unwrap();
        assert!(keep.read_until("\u{1b}[0m", SECONDS).unwrap().starts_with('\u{1b}'));
    }

    #[test]
    fn end_of_file_and_closing_the_terminal() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(Options::new("/bin/cat")).unwrap();
        s.type_line("a").unwrap();
        assert!(s.read_until("a\n", SECONDS).is_ok());
        s.send_eof().unwrap();
        assert_eq!(code(s.wait(SECONDS).unwrap()), Some(0), "cat ends at end of file");
        let mut closed = Session::spawn(sh("read x; echo after")).unwrap();
        closed.close_terminal();
        assert!(closed.type_line("x").is_err());
        assert!(code(closed.wait(SECONDS).unwrap()).is_some());
        assert!(matches!(closed.read_until("never", Duration::from_millis(100)), Err(ReadError::Closed { .. })));
    }

    #[test]
    fn dropping_kills_and_reaps_the_child_and_its_group() {
        if !usable() {
            return;
        }
        let s = Session::spawn(sh("sleep 100 & sleep 100")).unwrap();
        let pid = libc::pid_t::try_from(s.pid()).unwrap();
        drop(s);
        // SAFETY: signal 0 only asks whether the process, and then its group, exists.
        let (alive, error, group) = unsafe {
            let alive = libc::kill(pid, 0);
            let error = errno().raw_os_error();
            (alive, error, libc::kill(-pid, 0))
        };
        assert_eq!((alive, error), (-1, Some(libc::ESRCH)), "reaped: no such process");
        // The child is ours and is reaped by `drop`. The others in its group (the shell's background `sleep`) are killed
        // by the same signal but are not our children: they are reparented to init, which reaps them when it gets to it,
        // and until then a killed member is a zombie that still counts as being in the group. So the group is waited for,
        // and what must hold in the end is that nothing is alive in it.
        let started = std::time::Instant::now();
        let mut left = group;
        while left == 0 && !only_zombies_in_group(pid) && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(20));
            // SAFETY: signal 0 only asks whether the group exists.
            left = unsafe { libc::kill(-pid, 0) };
        }
        assert!(left == -1 || only_zombies_in_group(pid), "something is alive in its group");
    }

    /// Whether every member of process group `pgid` is a zombie (Linux: `/proc`; elsewhere the answer is `false`, and the
    /// caller waits for the group to be gone).
    fn only_zombies_in_group(pgid: libc::pid_t) -> bool {
        let Ok(entries) = std::fs::read_dir("/proc") else { return false };
        for entry in entries.flatten() {
            let Ok(stat) = std::fs::read_to_string(entry.path().join("stat")) else { continue };
            // `pid (comm) state ppid pgrp ...`: the name may hold anything, so read after the last `)`.
            let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else { continue };
            let mut fields = rest.split_whitespace();
            let (state, _ppid, group) = (fields.next(), fields.next(), fields.next());
            if group.and_then(|g| g.parse::<libc::pid_t>().ok()) == Some(pgid) && state != Some("Z") {
                return false;
            }
        }
        true
    }

    #[test]
    fn nothing_above_descriptor_two_reaches_the_child_or_what_it_starts() {
        if !usable() {
            return;
        }
        // A descriptor the runner leaks on purpose, without close-on-exec.
        let leaked = File::open("/dev/null").unwrap();
        // SAFETY: `fcntl` on a descriptor we own: clear close-on-exec.
        unsafe { libc::fcntl(leaked.as_raw_fd(), libc::F_SETFD, 0) };
        let mut s = Session::spawn(sh(
            r#"for n in 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20; do sh -c "[ -e /dev/fd/$n ] && echo open$n"; done; echo end"#,
        ))
        .unwrap();
        let shown = s.read_until("end\n", SECONDS).unwrap();
        assert!(!shown.contains("open"), "a descriptor above 2 reached a grandchild: {shown:?}");
    }

    #[test]
    fn stdout_and_stderr_can_be_pipes_of_their_own_and_the_environment_and_directory_are_the_callers() {
        use std::io::Read;
        if !usable() {
            return;
        }
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let mut s = Session::spawn(
            sh(r#"echo "out"; echo "err" >&2; echo "$PTY_TEST:$(pwd -P)"; [ -z "$HOME" ] && echo nohome"#)
                .clear_env()
                .env("PTY_TEST", "value")
                .env("PATH", "/usr/bin:/bin")
                .cwd(&dir)
                .stderr_pipe(),
        )
        .unwrap();
        let mut err = String::new();
        s.take_stderr().unwrap().read_to_string(&mut err).unwrap();
        assert_eq!(err, "err\n");
        let shown = s.read_until("nohome\n", SECONDS).unwrap();
        assert_eq!(shown, format!("out\nvalue:{}\nnohome\n", dir.display()));
        let mut piped = Session::spawn(sh("echo to-pipe; [ -t 0 ] && echo stdin-tty").stdout_pipe()).unwrap();
        let mut out = String::new();
        piped.take_stdout().unwrap().read_to_string(&mut out).unwrap();
        assert_eq!(out, "to-pipe\nstdin-tty\n", "standard output on a pipe, standard input still the terminal");
        // Not a program: an error from `spawn`, not a hang.
        assert!(Session::spawn(Options::new("/nonexistent/program")).is_err());
    }

    #[test]
    fn kill_ends_the_child_and_wait_says_how() {
        if !usable() {
            return;
        }
        let mut s = Session::spawn(sh("sleep 100")).unwrap();
        s.kill();
        assert_eq!(s.wait(SECONDS).unwrap().signal(), Some(libc::SIGKILL));
        let mut t = Session::spawn(sh("exit 7")).unwrap();
        assert_eq!(code(t.wait(SECONDS).unwrap()), Some(7));
    }

    /// macOS keeps a session leader in its exit until the output of its terminal is read: a kill and a wait read it.
    #[test]
    fn a_child_whose_output_nobody_read_ends_when_killed_and_when_waited_for() {
        if !usable() {
            return;
        }
        let mut killed = Session::spawn(sh("echo unread; sleep 100")).unwrap();
        // Shown, and not read.
        assert!(Session::wait_ready(killed.fd().unwrap(), SECONDS, false).unwrap());
        killed.kill();
        assert_eq!(killed.status.and_then(|s| s.signal()), Some(libc::SIGKILL), "reaped by the kill");
        let mut ended = Session::spawn(sh("echo unread")).unwrap();
        assert_eq!(code(ended.wait(SECONDS).unwrap()), Some(0), "ends by itself");
        assert_eq!(ended.read_available(), "unread\n", "and what it wrote is kept");
    }

    #[test]
    fn the_escape_reader_works_across_chunks_without_a_terminal() {
        // Feeding bytes the way `pump` does, split anywhere: the same text comes out.
        let all = b"a\x1b[31;1mb\x1b]0;title\x07c\r\nd\x1b]x\x1b\\e\x1bZf";
        let whole = {
            let mut s = bare();
            s.feed(all);
            s.text.clone()
        };
        assert_eq!(whole, b"abc\ndef");
        for cut in 0..=all.len() {
            let mut s = bare();
            s.feed(&all[..cut]);
            s.feed(&all[cut..]);
            assert_eq!(s.text, whole, "cut at {cut}");
        }
    }

    /// A session with nothing behind it, for the parts that need no terminal.
    fn bare() -> Session {
        let child = Command::new("/usr/bin/true").spawn().unwrap();
        Session {
            child,
            master: None,
            slave: None,
            status: None,
            text: Vec::new(),
            raw: Vec::new(),
            escape: Escape::None,
            strip: true,
            closed: true,
            reaped: false,
        }
    }
}
