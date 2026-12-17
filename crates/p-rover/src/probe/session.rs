//! An armed probe: the lock, the restore of what a dead probe left, the ledger, and the restore on
//! every way out. [`run`] runs one child (recorded right after its spawn, waited for under a
//! wall-clock cap and the signals); [`under_ledger`] runs a body that writes knobs itself.

use std::io::Read;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use p_roc::ledger::{Ledger, LedgerError, Lock, Stop};
use p_roc::sys::{Knobs, SystemKnobs};

use super::{signals, store};
use crate::env::Env;
use crate::report::Report;

/// Longest a run may overstay its duration before it is stopped.
const CAP_GRACE: Duration = Duration::from_secs(10);

/// How long a stopped child gets to end after its first signal.
const GRACE_MS: u64 = 2000;

/// At most this much of a child's output is kept.
const OUTPUT_CAP: u64 = 1 << 20;

/// What a probe touches the host with. The real one holds the system's knobs and the signals of
/// the process; a test brings its own.
pub struct Hands<'a> {
    /// Reads and writes of knobs, start times, signals to a child.
    pub knobs: &'a mut dyn Knobs,
    /// The signal that asked the probe to end, once one came.
    pub signal: &'a dyn Fn() -> Option<i32>,
    /// How long a child may overstay its own duration before it is stopped.
    pub cap_grace: Duration,
}

/// The hands of the real host: the handlers are installed here, so only an armed probe has them.
pub fn with_system<R>(env: &Env, f: impl FnOnce(&mut Hands<'_>) -> R) -> R {
    signals::install();
    let mut knobs = SystemKnobs { root: env.root.clone() };
    f(&mut Hands { knobs: &mut knobs, signal: &signals::pending, cap_grace: CAP_GRACE })
}

/// The child a probe runs.
pub struct ChildSpec<'a> {
    /// Its name in the ledger.
    pub comm: &'static str,
    /// The program, by absolute path.
    pub program: PathBuf,
    /// Its arguments.
    pub args: &'a [String],
    /// How long the child runs by itself; it is stopped when it runs longer than this and the
    /// grace of [`Hands`] (the wall-clock cap).
    pub duration: Duration,
}

/// How the child's run ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ended {
    /// It exited with status 0 by itself.
    Completed,
    /// It exited with another status, or a signal ended it.
    Failed(String),
    /// SIGINT, SIGTERM or SIGHUP asked the probe to end.
    Signal(i32),
    /// It ran past the cap.
    Cap,
    /// The ledger or the spawn failed after something was changed.
    Error(String),
}

/// What an armed run came to.
#[derive(Debug)]
pub struct Run {
    /// The ledger's id.
    pub id: String,
    /// How the child ended.
    pub ended: Ended,
    /// What the child wrote on standard output.
    pub stdout: String,
    /// What the restore left open: false when an entry was skipped or failed.
    pub clean: bool,
}

fn drain(mut r: impl Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut r).take(OUTPUT_CAP).read_to_end(&mut buf);
        let _ = std::io::copy(&mut r, &mut std::io::sink());
        p_roc::text::from_bytes(&buf)
    })
}

fn spawn(spec: &ChildSpec<'_>) -> std::io::Result<Child> {
    let parent = std::process::id();
    let mut cmd = Command::new(&spec.program);
    cmd.args(spec.args)
        .env_clear()
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    // SAFETY: the closure runs between fork and exec and only makes the two system calls of
    // `die_with_parent`; it allocates nothing and takes no lock.
    unsafe {
        cmd.pre_exec(move || p_roc::sys::die_with_parent(parent, libc::SIGKILL));
    }
    cmd.spawn()
}

/// Why an armed probe did not start: a reason the report lists as a refusal. Nothing but the
/// ledger directory and its lock file may have been made.
pub type Refusal = String;

/// Runs `spec` under a ledger. The restore runs whichever way it ends: the child exited, failed,
/// a signal came, the cap passed, or the ledger broke.
///
/// # Errors
/// A refusal: the lock is held, a stale ledger could not be restored, the program is missing.
pub fn run(
    env: &Env,
    hands: &mut Hands<'_>,
    tool: &str,
    spec: &ChildSpec<'_>,
    report: &mut Report,
) -> Result<Run, Refusal> {
    if !spec.program.is_file() {
        return Err(format!("{}: not found", spec.program.display()));
    }
    // Computed before the child exists: an overflow after the spawn would strand a started child.
    let cap = spec.duration.saturating_add(hands.cap_grace);
    let dir = &env.config.probe.ledger_dir;
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|e| format!("ledger directory {}: {e}", dir.display()))?;
    }
    let lock = Lock::take(dir).map_err(|e| match e {
        LedgerError::Busy(_) => "guard lock".to_string(),
        other => format!("lock: {other}"),
    })?;
    store::restore_stale(report, dir, &lock, hands.knobs)?;
    let id = store::new_id(env);
    let mut ledger =
        Ledger::create(&dir.join(&id), &lock, &id, tool, hands.knobs).map_err(|e| format!("ledger: {e}"))?;
    let mut child = match spawn(spec) {
        Ok(c) => c,
        Err(e) => {
            // Nothing was started; the empty ledger is restored so it is not left open.
            let _ = ledger.restore(hands.knobs, false);
            return Err(format!("{}: {e}", spec.program.display()));
        }
    };
    let out = child.stdout.take().map(drain);
    let pid = i32::try_from(child.id()).unwrap_or(0);
    let stop = Stop { signal: libc::SIGTERM, grace_ms: GRACE_MS };
    let mut ended = match ledger.child(pid, spec.comm, stop, hands.knobs) {
        Ok(_) => wait(&mut child, hands, cap),
        Err(e) => Ended::Error(format!("the child could not be recorded: {e}")),
    };
    let clean = match ledger.restore(hands.knobs, false) {
        Ok(r) => store::report_restore(report, &id, &r.handled, hands.knobs),
        Err(e) => {
            ended = Ended::Error(format!("restore: {e}"));
            false
        }
    };
    // The child is stopped by now; reaping it is the parent's. One that still runs is killed.
    if child.try_wait().ok().flatten().is_none() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let stdout = out.and_then(|h| h.join().ok()).unwrap_or_default();
    Ok(Run { id, ended, stdout, clean })
}

/// What [`under_ledger`] left behind.
#[derive(Debug)]
pub struct Held {
    /// The ledger's id.
    pub id: String,
    /// What the restore left open: false when an entry was skipped or failed.
    pub clean: bool,
    /// Why the ledger could not be written during the restore, when it could not.
    pub error: Option<String>,
}

/// Takes the lock, restores what a dead probe left, opens a ledger and runs `body` with it; the
/// restore runs whichever way `body` ends, also when it panics (the panic then goes on). The
/// body's knobs are written through the ledger, which holds each entry on disk before its knob
/// changes.
///
/// # Errors
/// A refusal: the lock is held, a stale ledger could not be restored, the ledger could not be made.
/// Nothing but the ledger directory, its lock file and the restore of a stale ledger was touched.
pub fn under_ledger<R>(
    env: &Env,
    hands: &mut Hands<'_>,
    tool: &str,
    report: &mut Report,
    body: impl FnOnce(&mut Ledger<'_>, &mut Hands<'_>, &mut Report) -> R,
) -> Result<(R, Held), Refusal> {
    let dir = &env.config.probe.ledger_dir;
    {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(dir)
            .map_err(|e| format!("ledger directory {}: {e}", dir.display()))?;
    }
    let lock = Lock::take(dir).map_err(|e| match e {
        LedgerError::Busy(_) => "guard lock".to_string(),
        other => format!("lock: {other}"),
    })?;
    store::restore_stale(report, dir, &lock, hands.knobs)?;
    let id = store::new_id(env);
    let mut ledger =
        Ledger::create(&dir.join(&id), &lock, &id, tool, hands.knobs).map_err(|e| format!("ledger: {e}"))?;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| body(&mut ledger, hands, report)));
    let restored = ledger.restore(hands.knobs, false);
    let (clean, error) = match &restored {
        Ok(r) => (store::report_restore(report, &id, &r.handled, hands.knobs), None),
        Err(e) => (false, Some(format!("restore: {e}"))),
    };
    match outcome {
        Err(panic) => std::panic::resume_unwind(panic),
        Ok(r) => Ok((r, Held { id, clean, error })),
    }
}

/// Waits for the child; a signal or the cap ends the wait with the child still running.
fn wait(child: &mut Child, hands: &Hands<'_>, cap: Duration) -> Ended {
    let begun = Instant::now();
    loop {
        if let Some(sig) = (hands.signal)() {
            return Ended::Signal(sig);
        }
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ended::Completed,
            Ok(Some(s)) => return Ended::Failed(s.to_string()),
            Ok(None) => {}
            Err(e) => return Ended::Error(e.to_string()),
        }
        if begun.elapsed() >= cap {
            return Ended::Cap;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}
