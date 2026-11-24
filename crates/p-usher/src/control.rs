//! The control socket: one JSON request and one JSON reply per line. The socket is 0600 and owned by
//! the daemon's user, or 0660 and given to `control_group`; the server admits exactly those peers
//! again from `SO_PEERCRED`, so a socket that was briefly open after `bind` gives nobody else a way in.
//! The same binary is the client (`p-usher canary ...`).

use std::collections::BTreeMap;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use p_ermit::peer::{self, Peer};
use serde::{Deserialize, Serialize};

use crate::cpuset::CpuSet;

pub const SOCKET: &str = "/run/p-usher/control.sock";

/// The longest request line read.
const MAX_LINE: u64 = 4096;
const IO_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a connection waits for the daemon's main loop to answer.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "canary", rename_all = "lowercase", deny_unknown_fields)]
pub enum Request {
    Status,
    /// `cpus`: a CPU list, `housekeeping` or `all`.
    Start {
        cpus: String,
    },
    Stop {
        cpus: String,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default)]
    pub watched: String,
    #[serde(default)]
    pub running: String,
    /// Seconds since each running canary last ran.
    #[serde(default)]
    pub staleness: BTreeMap<u32, f64>,
}

impl Reply {
    pub fn status(watched: &CpuSet, running: &CpuSet, staleness: &BTreeMap<u32, Duration>) -> Self {
        Self {
            ok: true,
            error: None,
            watched: watched.to_string(),
            running: running.to_string(),
            staleness: staleness.iter().map(|(c, d)| (*c, millis(*d))).collect(),
        }
    }

    pub fn error(e: impl Into<String>) -> Self {
        Self { ok: false, error: Some(e.into()), ..Self::default() }
    }
}

pub(crate) fn millis(d: Duration) -> f64 {
    (d.as_secs_f64() * 1000.0).round() / 1000.0
}

/// Whether a peer may use the socket: root, the daemon's own user (the socket's owner), or, with
/// `control_group`, a member by primary group or by supplementary groups. `supplementary` is read
/// only when needed; an error from it refuses.
pub fn admits<E>(
    control_gid: Option<u32>,
    (uid, gid): (u32, u32),
    own_uid: u32,
    supplementary: impl FnOnce() -> Result<Vec<u32>, E>,
) -> bool {
    uid == 0
        || uid == own_uid
        || control_gid.is_some_and(|g| gid == g || supplementary().is_ok_and(|groups| groups.contains(&g)))
}

/// Binds `path`: 0600, or 0660 with group `control_gid`, set explicitly after `bind` whatever the
/// umask. A socket file that is there is removed only if nothing answers on it.
pub fn bind(path: &Path, control_gid: Option<u32>) -> Result<UnixListener> {
    if path.exists() {
        if UnixStream::connect(path).is_ok() {
            bail!("{} is in use: is another p-usher running?", path.display());
        }
        std::fs::remove_file(path).with_context(|| format!("removing the old {}", path.display()))?;
    }
    let listener = UnixListener::bind(path).with_context(|| format!("binding {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    if let Some(gid) = control_gid {
        std::os::unix::fs::chown(path, None, Some(gid))
            .with_context(|| format!("giving {} to gid {gid}", path.display()))?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o660))?;
    }
    Ok(listener)
}

/// A request that passed the peer check, for the daemon's main loop.
pub struct Command {
    pub request: Request,
    pub uid: u32,
    pub reply: mpsc::SyncSender<Reply>,
}

/// Serves `listener` on a thread of its own, one connection at a time.
pub fn serve(
    listener: UnixListener,
    control_gid: Option<u32>,
    to_main: mpsc::Sender<Command>,
) -> io::Result<thread::JoinHandle<()>> {
    thread::Builder::new().name("p-usher-control".into()).spawn(move || {
        // Not at the daemon's SCHED_FIFO: a client must never compete with the sentinel.
        let _ = crate::sys::set_normal(0);
        let mut refusals = peer::Throttle::new("control socket", Duration::from_secs(10));
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            if let Err(e) = handle(stream, control_gid, &to_main, &mut refusals) {
                log_warn!("control socket: {}", crate::text::clean_error(&e));
            }
        }
    })
}

fn handle(
    stream: UnixStream,
    control_gid: Option<u32>,
    to_main: &mpsc::Sender<Command>,
    refusals: &mut peer::Throttle,
) -> Result<()> {
    let mut refuse = |why: String| {
        if let Some(line) = refusals.line(Instant::now(), &why) {
            log_warn!("{line}");
        }
        Ok(())
    };
    let peer = match Peer::read_credentials(&stream) {
        Ok(p) => p,
        Err(e) => return refuse(format!("could not read the peer's credentials ({e}): dropped")),
    };
    if !admits(control_gid, (peer.uid(), peer.gid()), peer::own_uid(), || peer::peer_groups(&stream)) {
        return refuse(format!("a connection from user {} was dropped", peer.uid()));
    }
    stream.set_read_timeout(Some(IO_TIMEOUT))?;
    stream.set_write_timeout(Some(IO_TIMEOUT))?;
    let mut line = String::new();
    BufReader::new((&stream).take(MAX_LINE)).read_line(&mut line)?;
    let reply = match serde_json::from_str::<Request>(&line) {
        Err(e) => Reply::error(format!("bad request: {e}")),
        Ok(request) => {
            let (tx, rx) = mpsc::sync_channel(1);
            to_main
                .send(Command { request, uid: peer.uid(), reply: tx })
                .map_err(|_| anyhow!("the daemon is stopping"))?;
            rx.recv_timeout(REPLY_TIMEOUT).unwrap_or_else(|_| Reply::error("the daemon did not answer in time"))
        }
    };
    let mut out = serde_json::to_string(&reply)?;
    out.push('\n');
    (&stream).write_all(out.as_bytes())?;
    Ok(())
}

/// The client: one request, one reply.
pub fn request(path: &Path, req: &Request) -> Result<Reply> {
    let stream = UnixStream::connect(path).with_context(|| format!("connecting to {}", path.display()))?;
    stream.set_read_timeout(Some(REPLY_TIMEOUT + IO_TIMEOUT))?;
    let mut out = serde_json::to_string(req)?;
    out.push('\n');
    (&stream).write_all(out.as_bytes())?;
    let mut line = String::new();
    BufReader::new((&stream).take(1 << 20)).read_line(&mut line)?;
    if line.is_empty() {
        bail!("the daemon closed the connection (not permitted?)");
    }
    Ok(serde_json::from_str(&line)?)
}
