//! Running a program from an argument vector, bounded in time and in output. No shell.

use std::io::Read;
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// What is kept of a program's stderr, for a log.
const STDERR_CAP: usize = 4096;
/// How long the pipes may stay open after the program has ended (something it started may hold them).
const DRAIN: Duration = Duration::from_secs(2);

/// How a program that was started ended.
#[derive(Debug)]
pub struct Output {
    /// Its exit code; `None` if a signal ended it.
    pub code: Option<i32>,
    pub signal: Option<i32>,
    /// It was killed at the time limit.
    pub timed_out: bool,
    pub stdout: Vec<u8>,
    /// It wrote more than the cap; `stdout` is not the whole.
    pub over: bool,
    pub stderr: Vec<u8>,
}

impl Output {
    /// The start of stderr, made visible and bounded: for a log and nobody else.
    #[must_use]
    pub fn said(&self) -> String {
        let text = String::from_utf8_lossy(&self.stderr);
        p_act::service::text_rule::visible(text.trim_end(), 400).0
    }
}

struct Pipe {
    read: Arc<Mutex<(Vec<u8>, bool)>>,
    ended: Receiver<()>,
}

fn pipe(mut from: impl Read + Send + 'static, cap: usize) -> Pipe {
    let read = Arc::new(Mutex::new((Vec::new(), false)));
    let (sent, ended) = channel();
    let into = Arc::clone(&read);
    std::thread::spawn(move || {
        let mut chunk = [0_u8; 8192];
        // Read to the end also past the cap, so that the program is not stopped by a full pipe.
        while let Ok(n @ 1..) = from.read(&mut chunk) {
            let mut held = into.lock().unwrap_or_else(PoisonError::into_inner);
            let room = cap.saturating_sub(held.0.len()).min(n);
            held.0.extend_from_slice(&chunk[..room]);
            held.1 |= room < n;
        }
        let _ = sent.send(());
    });
    Pipe { read, ended }
}

impl Pipe {
    fn take(self, until: Instant) -> (Vec<u8>, bool) {
        let ended = self.ended.recv_timeout(until.saturating_duration_since(Instant::now())).is_ok();
        let mut held = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        let over = held.1 || !ended;
        (std::mem::take(&mut held.0), over)
    }
}

/// Runs `command` without stdin, kills it (and what is in its process group) after `limit`, and keeps at most `cap`
/// bytes of stdout.
///
/// # Errors
/// It was not started: the one case in which certainly nothing ran.
pub fn bounded(command: &mut Command, limit: Duration, cap: usize) -> std::io::Result<Output> {
    let mut child =
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).process_group(0).spawn()?;
    let stdout = child.stdout.take().map(|s| pipe(s, cap));
    let stderr = child.stderr.take().map(|s| pipe(s, STDERR_CAP));
    let started = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < limit => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                timed_out = true;
                if let Ok(group) = i32::try_from(child.id()) {
                    // SAFETY: a signal to the process group of a child this function started and has not yet waited
                    // for.
                    unsafe { libc::kill(-group, libc::SIGKILL) };
                }
                let _ = child.kill();
                break child.wait().ok();
            }
        }
    };
    let until = Instant::now() + DRAIN;
    let (stdout, over) = stdout.map_or((Vec::new(), true), |p| p.take(until));
    let (stderr, _) = stderr.map_or((Vec::new(), true), |p| p.take(until));
    Ok(Output {
        code: status.and_then(|s| s.code()),
        signal: status.and_then(|s| s.signal()),
        timed_out,
        stdout,
        over,
        stderr,
    })
}
