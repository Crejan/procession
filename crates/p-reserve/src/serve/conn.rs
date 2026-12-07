//! One connection: a thread that reads lines and one that writes what the daemon queued for it.
//!
//! Reading is by `p_act::exchange::LineBuffer`, the framing rule the other sockets share: a request of at most 64
//! KiB, a longer line ends the connection. A client may be idle for as long as it likes between lines; one that has
//! begun a line and stops for 30 seconds is dropped, and so is one that does not read its answers for 10.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::{Duration, Instant};

use p_act::exchange::LineBuffer;

use super::daemon::{Daemon, QUEUE, Session, log};
use super::proto::MAX_REQUEST;

/// How often a blocked read looks at whether the daemon is stopping.
const POLL: Duration = Duration::from_secs(1);
/// How long a line may stay unfinished.
const PARTIAL_LIMIT: Duration = Duration::from_secs(30);
/// How long one write may block.
const WRITE_LIMIT: Duration = Duration::from_secs(10);

/// Serve `stream`, whose peer has been admitted and runs `program` as far as that could be read. `Err` only where a
/// thread could not be made; the stream is then closed.
pub fn start(daemon: &Arc<Daemon>, stream: UnixStream, program: Option<String>) -> std::io::Result<Option<()>> {
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(POLL))?;
    stream.set_write_timeout(Some(WRITE_LIMIT))?;
    let (out, queue) = sync_channel(QUEUE);
    let Some(conn) = daemon.register(out, Some(stream.try_clone()?), program) else {
        // At the limit: one line to say so, written without waiting for the client.
        let _ = (&stream).write_all(&super::proto::error(
            None,
            super::proto::Code::Refused,
            Some("too-many-connections"),
            None,
        ));
        return Ok(None);
    };
    let writer = stream.try_clone()?;
    let spawned = std::thread::Builder::new().name("writer".to_owned()).spawn(move || write_all(writer, &queue));
    if let Err(e) = spawned {
        daemon.unregister(conn);
        return Err(e);
    }
    let daemon = Arc::clone(daemon);
    let spawned = std::thread::Builder::new().name("reader".to_owned()).spawn({
        let daemon = Arc::clone(&daemon);
        move || read_lines(&daemon, stream, conn)
    });
    if let Err(e) = spawned {
        daemon.unregister(conn);
        return Err(e);
    }
    Ok(Some(()))
}

fn write_all(mut stream: UnixStream, queue: &Receiver<Vec<u8>>) {
    // The queue ends when the daemon forgets the connection; what was queued before is written first.
    while let Ok(bytes) = queue.recv() {
        if stream.write_all(&bytes).is_err() {
            break;
        }
    }
    let _ = stream.shutdown(std::net::Shutdown::Both);
}

fn read_lines(daemon: &Arc<Daemon>, mut stream: UnixStream, conn: u64) {
    let mut lines = LineBuffer::with_limit(MAX_REQUEST);
    let mut session = Session::default();
    let mut chunk = [0_u8; 4096];
    let mut unfinished: Option<Instant> = None;
    'read: while !daemon.stopping() {
        match stream.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                lines.push(&chunk[..n]);
                loop {
                    match lines.next_line() {
                        Ok(Some(line)) => {
                            daemon.handle_line(conn, &mut session, &line);
                            if session.close {
                                break 'read;
                            }
                        }
                        Ok(None) => break,
                        Err(_) => {
                            daemon.too_large(conn);
                            break 'read;
                        }
                    }
                }
                unfinished = (lines.pending() > 0).then(|| unfinished.unwrap_or_else(Instant::now));
            }
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if unfinished.is_some_and(|since| since.elapsed() > PARTIAL_LIMIT) {
                    log("a client that left a line unfinished was dropped");
                    break;
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => break,
        }
    }
    daemon.unregister(conn);
}
