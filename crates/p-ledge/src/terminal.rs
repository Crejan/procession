//! A secret typed on the terminal: not shown, and from a terminal only.

use std::io::{self, Write as _};
use std::os::fd::RawFd;

use crate::setup_code::wipe;

/// The most that can be typed.
const MAX: usize = 64;

/// Why there is no answer.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum NoAnswer {
    /// Standard input is not a terminal.
    NoTerminal,
    /// Ctrl-C, Ctrl-D, or the terminal went away.
    Stopped,
    /// More than a person types, or not text.
    NotText,
}

/// What was typed; overwritten when it is dropped.
pub(crate) struct Typed {
    bytes: [u8; MAX],
    len: usize,
}

impl Typed {
    /// As if it had been typed, for tests.
    #[cfg(test)]
    pub(crate) fn of(text: &str) -> Self {
        let mut typed = Self { bytes: [0; MAX], len: text.len() };
        typed.bytes[..text.len()].copy_from_slice(text.as_bytes());
        typed
    }

    pub(crate) fn text(&self) -> Result<&str, NoAnswer> {
        std::str::from_utf8(&self.bytes[..self.len]).map_err(|_| NoAnswer::NotText)
    }
}

impl Drop for Typed {
    fn drop(&mut self) {
        wipe(&mut self.bytes);
    }
}

/// The terminal's settings, put back when this is dropped.
struct Quiet {
    fd: RawFd,
    before: libc::termios,
}

impl Quiet {
    /// No echo, and one byte at a time with no signal from the keys, so that Ctrl-C comes as a byte and the settings
    /// are put back before anything ends. What was typed before is thrown away.
    fn new(fd: RawFd) -> Option<Self> {
        // SAFETY: `termios` is plain data that `tcgetattr` fills; both calls only touch what is passed to them.
        let mut before: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        if unsafe { libc::tcgetattr(fd, &raw mut before) } != 0 {
            return None;
        }
        let mut quiet = before;
        quiet.c_lflag &= !(libc::ECHO | libc::ECHONL | libc::ICANON | libc::ISIG);
        quiet.c_cc[libc::VMIN] = 1;
        quiet.c_cc[libc::VTIME] = 0;
        // SAFETY: as above.
        (unsafe { libc::tcsetattr(fd, libc::TCSAFLUSH, &raw const quiet) } == 0).then_some(Self { fd, before })
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        // SAFETY: the settings `tcgetattr` gave for this descriptor.
        unsafe { libc::tcsetattr(self.fd, libc::TCSAFLUSH, &raw const self.before) };
    }
}

/// Asks `prompt` on standard error and reads the answer from standard input, which has to be a terminal.
///
/// # Errors
///
/// [`NoAnswer`].
pub(crate) fn ask_hidden(prompt: &str) -> Result<Typed, NoAnswer> {
    const STDIN: RawFd = 0;
    // SAFETY: isatty only reads the descriptor's type.
    if unsafe { libc::isatty(STDIN) } != 1 {
        return Err(NoAnswer::NoTerminal);
    }
    let quiet = Quiet::new(STDIN).ok_or(NoAnswer::NoTerminal)?;
    let mut err = io::stderr();
    let _ = err.write_all(prompt.as_bytes()).and_then(|()| err.flush());
    let typed = read_line(STDIN);
    drop(quiet);
    let _ = err.write_all(b"\n");
    typed
}

fn read_line(fd: RawFd) -> Result<Typed, NoAnswer> {
    let mut typed = Typed { bytes: [0; MAX], len: 0 };
    loop {
        let mut byte = [0_u8; 1];
        // SAFETY: `byte` is valid for the length given.
        match unsafe { libc::read(fd, byte.as_mut_ptr().cast(), 1) } {
            1 => {}
            -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => continue,
            _ => return Err(NoAnswer::Stopped),
        }
        match byte[0] {
            b'\n' | b'\r' => return Ok(typed),
            // Ctrl-C, Ctrl-D, Ctrl-\, Ctrl-Z.
            0x03 | 0x04 | 0x1c | 0x1a => return Err(NoAnswer::Stopped),
            // Backspace; Ctrl-U, the whole line.
            0x08 | 0x7f => typed.len = typed.len.saturating_sub(1),
            0x15 => typed.len = 0,
            _ if typed.len == MAX => return Err(NoAnswer::NotText),
            other => {
                typed.bytes[typed.len] = other;
                typed.len += 1;
            }
        }
        wipe(&mut byte);
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;
    use std::os::fd::AsRawFd as _;
    use std::os::unix::net::UnixStream;

    use super::*;

    fn typed(bytes: &[u8]) -> Result<String, NoAnswer> {
        let (mut person, terminal) = UnixStream::pair().expect("pair");
        person.write_all(bytes).expect("write");
        drop(person);
        read_line(terminal.as_raw_fd()).and_then(|typed| typed.text().map(str::to_owned))
    }

    #[test]
    fn a_line_is_read_with_the_keys_a_person_corrects_it_with() {
        let most = [b'A'; MAX];
        for (bytes, line) in [
            (&b"ABCD\nEFGH\n"[..], "ABCD"),
            (b"AB\r", "AB"),
            (b"AX\x7fB\x08C\n", "AC"),
            (b"\x7f\x7fA\n", "A"),
            (b"WRONG\x15AB\n", "AB"),
            (&[&most[..], b"\n"].concat(), &"A".repeat(MAX)),
        ] {
            assert_eq!(typed(bytes).as_deref(), Ok(line), "{bytes:?}");
        }
        for (bytes, why) in [
            (&b"AB\x03"[..], NoAnswer::Stopped),
            (b"\x04", NoAnswer::Stopped),
            (b"AB\x1a", NoAnswer::Stopped),
            (b"AB", NoAnswer::Stopped),
            (b"\xff\xfe\n", NoAnswer::NotText),
            (&[&most[..], b"A\n"].concat(), NoAnswer::NotText),
        ] {
            assert_eq!(typed(bytes), Err(why), "{bytes:?}");
        }
    }
}
