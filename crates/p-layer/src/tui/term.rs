//! The terminal side of `player tui`: raw mode on the person's own terminal, the keys read from it, the daemon asked for
//! the views once a second over its Unix socket (the CLI's own client, the same routes), and the screen [`super::App`]
//! gives drawn. The terminal is put back as it was when the program ends, by a signal as well, and on a panic.

use std::io::Write;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::Value;

use super::{App, Effect, Key, Method, Tab, answer_lines};
use crate::client;

/// How long the daemon may take for one view; an act waits [`crate::units::ACT_TIMEOUT`].
const TIMEOUT: Duration = Duration::from_secs(10);
/// How often the views are read again.
const TICK: Duration = Duration::from_secs(1);
/// A page of the journal that is this full has more behind it.
const JOURNAL_PAGE: usize = 200;

/// Why the TUI did not run: exit 4 or 3.
#[derive(Debug)]
pub enum RunError {
    Refused(String),
    Failed(String),
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// The terminal in raw mode on the alternate screen; its state is put back when this is dropped.
struct Raw {
    saved: libc::termios,
}

impl Raw {
    fn enter() -> Result<Self, RunError> {
        // SAFETY: `termios` is plain data; `tcgetattr` fills it, and its result is checked.
        let saved = unsafe {
            let mut t = std::mem::zeroed::<libc::termios>();
            if libc::tcgetattr(0, &raw mut t) != 0 {
                return Err(RunError::Failed(format!(
                    "cannot read the terminal's mode: {}",
                    std::io::Error::last_os_error().kind()
                )));
            }
            t
        };
        let mut raw = saved;
        // SAFETY: `raw` is a valid `termios`; the calls change only it, then the terminal of this process.
        unsafe {
            libc::cfmakeraw(&raw mut raw);
            raw.c_cc[libc::VMIN] = 1;
            raw.c_cc[libc::VTIME] = 0;
            if libc::tcsetattr(0, libc::TCSAFLUSH, &raw const raw) != 0 {
                return Err(RunError::Failed(format!(
                    "cannot set the terminal's mode: {}",
                    std::io::Error::last_os_error().kind()
                )));
            }
        }
        let guard = Raw { saved };
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"\x1b[?1049h\x1b[?25l");
        let _ = out.flush();
        Ok(guard)
    }
}

impl Drop for Raw {
    fn drop(&mut self) {
        let mut out = std::io::stdout().lock();
        let _ = out.write_all(b"\x1b[0m\x1b[?25h\x1b[?1049l");
        let _ = out.flush();
        // SAFETY: `saved` is what `tcgetattr` gave.
        unsafe {
            libc::tcsetattr(0, libc::TCSAFLUSH, &raw const self.saved);
        }
    }
}

fn is_tty(fd: libc::c_int) -> bool {
    // SAFETY: `isatty` reads nothing of ours.
    unsafe { libc::isatty(fd) == 1 }
}

/// The terminal's columns and rows.
fn size() -> (usize, usize) {
    // SAFETY: `winsize` is plain data that `ioctl` fills; the result is checked.
    let found = unsafe {
        let mut w = std::mem::zeroed::<libc::winsize>();
        (libc::ioctl(1, libc::TIOCGWINSZ, &raw mut w) == 0 && w.ws_col > 0 && w.ws_row > 0)
            .then_some((usize::from(w.ws_col), usize::from(w.ws_row)))
    };
    found.unwrap_or((80, 24))
}

/// The keys in `bytes`. Anything that is not a key the TUI uses (a byte above ASCII, a control sequence it does not
/// know) is dropped.
#[must_use]
pub fn parse_keys(bytes: &[u8]) -> Vec<Key> {
    let mut keys = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        i += 1;
        match b {
            0x03 => keys.push(Key::Interrupt),
            b'\r' | b'\n' => keys.push(Key::Enter),
            b'\t' => keys.push(Key::Tab),
            0x08 | 0x7f => keys.push(Key::Backspace),
            0x1b => match bytes.get(i) {
                Some(b'[') => {
                    i += 1;
                    let start = i;
                    while i < bytes.len() && !(0x40..=0x7e).contains(&bytes[i]) {
                        i += 1;
                    }
                    let Some(&last) = bytes.get(i) else { break };
                    let params = &bytes[start..i];
                    i += 1;
                    let key = match (params, last) {
                        (_, b'A') => Some(Key::Up),
                        (_, b'B') => Some(Key::Down),
                        (_, b'C') => Some(Key::Right),
                        (_, b'D') => Some(Key::Left),
                        (_, b'H') | (b"1" | b"7", b'~') => Some(Key::Home),
                        (_, b'F') | (b"4" | b"8", b'~') => Some(Key::End),
                        (b"5", b'~') => Some(Key::PageUp),
                        (b"6", b'~') => Some(Key::PageDown),
                        _ => None,
                    };
                    keys.extend(key);
                }
                Some(b'O') => {
                    let key = match bytes.get(i + 1) {
                        Some(b'A') => Some(Key::Up),
                        Some(b'B') => Some(Key::Down),
                        Some(b'C') => Some(Key::Right),
                        Some(b'D') => Some(Key::Left),
                        Some(b'H') => Some(Key::Home),
                        Some(b'F') => Some(Key::End),
                        _ => None,
                    };
                    i += 2;
                    keys.extend(key);
                }
                _ => keys.push(Key::Esc),
            },
            0x20..=0x7e => keys.push(Key::Char(char::from(b))),
            _ => {}
        }
    }
    keys
}

/// `GET path` as a record.
fn get(socket: &Path, path: &str) -> Result<Value, String> {
    let reply = client::get(socket, path, TIMEOUT)
        .map_err(|why| format!("cannot read {path} from the daemon ({why}); is `player serve` running?"))?;
    if reply.status != 200 {
        return Err(format!("{path}: refused ({}): {}: {}", reply.status, reply.check(), reply.message()));
    }
    if p_ermit::text::check(&reply.body).is_err() {
        return Err(format!("the answer to {path} is not a record fit to be shown"));
    }
    serde_json::from_str(&reply.body).map_err(|_| format!("the answer to {path} is not a record fit to be shown"))
}

fn units(socket: &Path) -> Result<Vec<Value>, String> {
    let workspaces = get(socket, "/api/workspaces")?;
    let names: Vec<String> = workspaces["workspaces"]
        .as_array()
        .map_or(&[][..], Vec::as_slice)
        .iter()
        .filter_map(|w| w["name"].as_str().map(str::to_owned))
        .collect();
    names.iter().map(|ws| get(socket, &format!("/api/units/{ws}"))).collect()
}

/// Reads again what the screen shows.
fn fetch(app: &mut App, socket: &Path) {
    app.feed_changes(get(socket, "/api/changes"));
    match app.tab() {
        Tab::Host => app.feed(Tab::Host, get(socket, "/api/host")),
        Tab::Threads => {
            let query = serde_urlencoded::to_string([("text", app.filter())]).unwrap_or_default();
            let path =
                if app.filter().is_empty() { "/api/threads".to_owned() } else { format!("/api/threads?{query}") };
            app.feed(Tab::Threads, get(socket, &path));
        }
        Tab::Irqs => app.feed(Tab::Irqs, get(socket, "/api/irqs")),
        Tab::Kernel => app.feed(Tab::Kernel, get(socket, "/api/kernel")),
        Tab::Changes => app.feed(Tab::Changes, get(socket, "/api/changes")),
        Tab::Units => app.feed_units(units(socket)),
        Tab::Logs => {
            for _ in 0..10 {
                let (ws, unit, cursor) = app.journal();
                let mut path = format!("/api/units/{ws}/{unit}/logs");
                if let Some(c) = cursor {
                    path = format!("{path}?{}", serde_urlencoded::to_string([("cursor", c)]).unwrap_or_default());
                }
                let record = get(socket, &path);
                let full =
                    record.as_ref().is_ok_and(|r| r["entries"].as_array().is_some_and(|e| e.len() >= JOURNAL_PAGE));
                app.feed_journal(record);
                if !full {
                    break;
                }
            }
        }
    }
}

/// The act's request on the view socket, as the CLI sends it: the first message passes a descriptor.
fn send(socket: &Path, act: &super::Act) -> Result<(u16, String), String> {
    let reply = match act.method {
        Method::Post => client::post_change(socket, &act.path, &act.body, crate::units::ACT_TIMEOUT),
        Method::Delete => client::delete_change(socket, &act.path, crate::units::ACT_TIMEOUT),
    };
    reply.map(|r| (r.status, r.body)).map_err(|e| e.to_string())
}

fn draw(app: &mut App) {
    let (width, height) = size();
    let lines = app.render(width, height);
    let mut frame = String::from("\x1b[H");
    for (i, line) in lines.iter().enumerate() {
        if i > 0 {
            frame.push_str("\r\n");
        }
        frame.push_str(line);
        frame.push_str("\x1b[0m\x1b[K");
    }
    frame.push_str("\x1b[J");
    let mut out = std::io::stdout().lock();
    let _ = out.write_all(frame.as_bytes());
    let _ = out.flush();
}

/// Waits for input on standard input for at most `wait`; the bytes read, or `None` at its end.
fn read_input(wait: Duration) -> Option<Vec<u8>> {
    let mut fds = libc::pollfd { fd: 0, events: libc::POLLIN, revents: 0 };
    let millis = libc::c_int::try_from(wait.as_millis()).unwrap_or(1000);
    // SAFETY: one valid `pollfd`, counted as one.
    let ready = unsafe { libc::poll(&raw mut fds, 1, millis) };
    if ready <= 0 {
        return Some(Vec::new());
    }
    let mut buf = [0u8; 256];
    // SAFETY: `buf` is valid for its length.
    let n = unsafe { libc::read(0, buf.as_mut_ptr().cast(), buf.len()) };
    match usize::try_from(n) {
        Ok(0) => None,
        Ok(n) => Some(buf[..n].to_vec()),
        Err(_) => Some(Vec::new()),
    }
}

/// Applies the keys of one read to `app`, and stops at the first key that does something the screen has to show before
/// the next key means anything: one that asks for an [`Effect`] (a request, a refresh, quitting) or moves to another
/// [`super::Stage`] (a form, the confirmation, its second key, an answer). The rest of the read is dropped, not applied
/// to a screen it was not typed at: `x`, `Enter`, `y` pasted or typed during a slow fetch must not send a change whose
/// confirmation the person never saw. The effect, and whether keys were dropped (the caller then draws, and flushes
/// what the terminal has queued).
pub fn apply_keys(app: &mut App, keys: impl IntoIterator<Item = Key>) -> (Effect, bool) {
    for key in keys {
        let before = app.stage();
        let effect = app.key(key);
        if effect != Effect::None || app.stage() != before {
            return (effect, true);
        }
    }
    (Effect::None, false)
}

/// Throws away what the terminal has received and nobody read: keys typed while the program was busy with the daemon
/// were typed at a screen that is gone.
fn flush_input() {
    // SAFETY: `tcflush` takes a descriptor and a queue selector and touches nothing of ours.
    unsafe {
        libc::tcflush(0, libc::TCIFLUSH);
    }
}

/// Runs the TUI against the daemon at `socket` until the person quits.
///
/// # Errors
/// [`RunError::Refused`] without a terminal; [`RunError::Failed`] where the daemon cannot be read at the start or the
/// terminal cannot be set up.
pub fn run(socket: &Path) -> Result<(), RunError> {
    if !is_tty(0) || !is_tty(1) {
        return Err(RunError::Refused("the TUI needs a terminal on standard input and on standard output".into()));
    }
    let mut app = App::new();
    // Before the screen is taken: a daemon that does not answer is an error line, not a blank terminal.
    app.feed(Tab::Host, Ok(get(socket, "/api/host").map_err(RunError::Failed)?));
    for signal in [libc::SIGTERM, libc::SIGHUP] {
        // SAFETY: the handler only stores into an atomic.
        unsafe {
            libc::signal(signal, on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t);
        }
    }
    let _raw = Raw::enter()?;
    let mut last = Instant::now();
    fetch(&mut app, socket);
    loop {
        if STOP.load(Ordering::SeqCst) {
            return Ok(());
        }
        draw(&mut app);
        let wait = if app.live() { TICK.saturating_sub(last.elapsed()) } else { TICK };
        let Some(bytes) = read_input(wait) else { return Ok(()) };
        let (effect, dropped) = apply_keys(&mut app, parse_keys(&bytes));
        let mut busy = false;
        match effect {
            Effect::None => {}
            Effect::Quit => return Ok(()),
            Effect::Refresh => {
                fetch(&mut app, socket);
                last = Instant::now();
                busy = true;
            }
            Effect::Send(act) => {
                draw(&mut app);
                let answer = send(socket, &act);
                app.answered(answer_lines(&act, answer));
                busy = true;
            }
        }
        if app.live() && last.elapsed() >= TICK {
            fetch(&mut app, socket);
            last = Instant::now();
            busy = true;
        }
        if dropped || busy {
            // The screen the rest of the keys are for is drawn first, and only what is typed after it is read.
            draw(&mut app);
            flush_input();
        }
    }
}
