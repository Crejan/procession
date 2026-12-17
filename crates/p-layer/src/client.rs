//! One `GET` of the daemon's route over its Unix socket, or one `POST` of an act to its change socket: HTTP/1.0, so the
//! answer is the body up to the close, with the `Host` the daemon accepts. Blocking, bounded in time and size. The CLI's
//! views and the service go through it.

use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::time::Duration;

/// The largest answer read from the daemon, in bytes; for the service, its answer cap applies after it.
pub const MAX_REPLY_BYTES: u64 = 16 * 1024 * 1024;

/// What the daemon answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub body: String,
}

impl Reply {
    /// The check a refusal names (`error.check`), clipped; `-` if there is none.
    #[must_use]
    pub fn check(&self) -> String {
        let check = serde_json::from_str::<serde_json::Value>(&self.body)
            .ok()
            .and_then(|v| v["error"]["check"].as_str().map(str::to_owned))
            .unwrap_or_else(|| "-".into());
        p_ermit::text::escape_clipped(&check, 32).text
    }

    /// The reason a refusal gives (`error.message`), escaped and clipped; empty if there is none.
    #[must_use]
    pub fn message(&self) -> String {
        let message = serde_json::from_str::<serde_json::Value>(&self.body)
            .ok()
            .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
            .unwrap_or_default();
        p_ermit::text::escape_clipped(&message, 512).text
    }
}

/// Why a `get` or a `post` has no reply. The word is the same in both cases: `connect:<kind>`, `write:<kind>`, `read:<kind>`,
/// `too-large`, `not-http`, `cut`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GetError {
    /// No byte of the request was written: the daemon cannot have acted on it.
    NotSent(String),
    /// The request, or a part of it, was written and no complete answer came back: the daemon may have acted.
    NoAnswer(String),
}

impl std::fmt::Display for GetError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (GetError::NotSent(word) | GetError::NoAnswer(word)) = self;
        f.write_str(word)
    }
}

/// `GET path` on the daemon's socket.
///
/// # Errors
/// [`GetError`]: whether any of the request was written, and what went wrong.
pub fn get(socket: &Path, path: &str, timeout: Duration) -> Result<Reply, GetError> {
    exchange(
        socket,
        &format!("GET {path} HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\n\r\n"),
        false,
        timeout,
    )
}

/// `GET path` on the daemon's socket for a page of a browser session: HTML, with the controls the pages of a session have
/// ([`crate::server::SESSION_PAGES_HEADER`]).
///
/// # Errors
/// [`GetError`], as for [`get`].
pub fn get_session_page(socket: &Path, path: &str, timeout: Duration) -> Result<Reply, GetError> {
    exchange(
        socket,
        &format!(
            "GET {path} HTTP/1.0\r\nHost: localhost\r\nAccept: text/html\r\n{}: 1\r\n\r\n",
            crate::server::SESSION_PAGES_HEADER
        ),
        false,
        timeout,
    )
}

/// `POST path` with the JSON `body` on the view socket, as a change: the first message passes a file descriptor
/// (`crate::fdpass`), which is what the daemon accepts a change on.
///
/// # Errors
/// [`GetError`], as for [`get`].
pub fn post_change(socket: &Path, path: &str, body: &str, timeout: Duration) -> Result<Reply, GetError> {
    exchange(socket, &post_request(path, body), true, timeout)
}

fn post_request(path: &str, body: &str) -> String {
    format!(
        "POST {path} HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\nContent-Type: application/json\r\n\
         Content-Length: {}\r\n\r\n{body}",
        body.len()
    )
}

/// `POST path` with the JSON `body` on a daemon's socket (the change socket's `/act`).
///
/// # Errors
/// [`GetError`], as for [`get`].
pub fn post(socket: &Path, path: &str, body: &str, timeout: Duration) -> Result<Reply, GetError> {
    exchange(socket, &post_request(path, body), false, timeout)
}

/// `DELETE path` on the view socket, as a change (the first message passes a file descriptor).
///
/// # Errors
/// [`GetError`], as for [`get`].
pub fn delete_change(socket: &Path, path: &str, timeout: Duration) -> Result<Reply, GetError> {
    let request = format!("DELETE {path} HTTP/1.0\r\nHost: localhost\r\nAccept: application/json\r\n\r\n");
    exchange(socket, &request, true, timeout)
}

/// `request` written whole to `socket`, and the answer read to the close.
fn exchange(socket: &Path, request: &str, pass_descriptor: bool, timeout: Duration) -> Result<Reply, GetError> {
    let not_sent = |e: std::io::Error| GetError::NotSent(format!("connect:{}", e.kind()));
    let mut stream = UnixStream::connect(socket).map_err(not_sent)?;
    stream.set_read_timeout(Some(timeout)).map_err(not_sent)?;
    stream.set_write_timeout(Some(timeout)).map_err(not_sent)?;
    let mut rest = request.as_bytes();
    if pass_descriptor {
        // Any descriptor will do: what counts is that one came with the first bytes.
        let nothing = std::fs::File::open("/dev/null").map_err(|e| GetError::NotSent(format!("open:{}", e.kind())))?;
        let n = crate::fdpass::send_with_fd(&stream, rest, nothing.as_raw_fd())
            .map_err(|e| GetError::NotSent(format!("write:{}", e.kind())))?;
        rest = &rest[n..];
    }
    send(&mut stream, rest)?;
    let mut bytes = Vec::new();
    (&mut stream)
        .take(MAX_REPLY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| GetError::NoAnswer(format!("read:{}", e.kind())))?;
    if bytes.len() as u64 > MAX_REPLY_BYTES {
        return Err(GetError::NoAnswer("too-large".into()));
    }
    parse(&bytes).map_err(GetError::NoAnswer)
}

/// `write_all`, except that a failure after the first byte written is `NoAnswer`.
fn send(out: &mut impl Write, mut request: &[u8]) -> Result<(), GetError> {
    let mut written = false;
    while !request.is_empty() {
        match out.write(request) {
            Ok(0) => return Err(failed(written, std::io::ErrorKind::WriteZero)),
            Ok(n) => {
                written = true;
                request = &request[n..];
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => return Err(failed(written, e.kind())),
        }
    }
    Ok(())
}

fn failed(written: bool, kind: std::io::ErrorKind) -> GetError {
    let word = format!("write:{kind}");
    if written { GetError::NoAnswer(word) } else { GetError::NotSent(word) }
}

fn parse(bytes: &[u8]) -> Result<Reply, String> {
    let split = bytes.windows(4).position(|w| w == b"\r\n\r\n").ok_or("not-http")?;
    let head = std::str::from_utf8(&bytes[..split]).map_err(|_| "not-http")?;
    let body = std::str::from_utf8(&bytes[split + 4..]).map_err(|_| "not-http")?;
    let mut lines = head.split("\r\n");
    let status = lines
        .next()
        .and_then(|line| line.strip_prefix("HTTP/1."))
        .and_then(|rest| rest.split(' ').nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .ok_or("not-http")?;
    for line in lines {
        let Some((name, value)) = line.split_once(':') else { return Err("not-http".into()) };
        if name.eq_ignore_ascii_case("transfer-encoding") {
            return Err("not-http".into());
        }
        if name.eq_ignore_ascii_case("content-length") && value.trim().parse::<usize>().ok() != Some(body.len()) {
            return Err("cut".into());
        }
    }
    Ok(Reply { status, body: body.to_owned() })
}
