//! The units of a person's workspaces, and their lifecycle, over systemd's user manager.
//!
//! Two halves:
//!
//! - The helper ([`run`], `player unit-helper`): a program that runs as the user whose manager it talks to. It reads
//!   one [`Request`] as JSON on standard input, connects to the user manager on its bus (`/run/user/<uid>/bus`),
//!   and writes one answer as JSON on standard output. Nothing of it needs the daemon.
//! - The routes of the view socket ([`route`], [`serve`]): the daemon reads the caller's uid from the socket and, in a
//!   short-lived child that has dropped to that uid and its groups before it runs a line of the helper, makes the
//!   request. The daemon itself never connects to a user's manager or opens a file in a path the user controls.
//!
//! ```text
//! GET  /api/workspaces
//! GET  /api/units/<ws>
//! POST /api/units/<ws>/<unit>/{start,stop,restart,enable,disable,force-enable}
//! POST /api/units/<ws>/<unit>/tuning    { "affinity"?, "policy"?, "priority"?, "nice"? }
//! POST /api/units/<ws>/<unit>/debug     { "preset": "strace" }      DELETE: takes the wrapper away
//! GET  /api/units/<ws>/<unit>/logs?cursor=
//! POST /api/users/<login>/linger        { "enable": true }          an administrator's act
//! ```
//!
//! The acts are changes: S1 A applies as for `crate::changes` (a connection that passed a file descriptor with its
//! first message, no `Origin`), and the caller must be a member of `user_group` or an administrator. The person is the
//! caller, and only the caller's own workspaces are served. The views (and the logs) need neither.
//!
//! A unit's tuning is written into its workspace file by the helper, as the person; the threads of the unit's cgroup
//! that still carry the file's previous setting get the new one through the engine, one act per thread and knob, by
//! the rules of a thread's own tuning (`crate::changes`). The acts come first: a refusal leaves the file as it was.
//! A debug wrapper is a drop-in in the person's own `~/.config/systemd/user/`, which takes effect at the next start.
//! Lingering is logind's (`SetUserLinger`), asked by the daemon itself on the system bus: it writes in no path a person
//! controls.
//!
//! A unit is linked into the user's manager (`LinkUnitFiles`) by `start`, `restart` and `enable`, so the workspace
//! stays the source. Its record says `link`: `enabled`, `disabled` (also: not linked at all), or `conflict` (a file of
//! that name that is not the workspace's is in use). `force-enable` replaces a conflicting link, never a file.
//!
//! One line goes to the daemon's stderr for each act, as the engine writes one for a change:
//!
//! ```text
//! player: unit [call=<c>] login=<l> uid=<u> ws=<w> unit=<n> verb=<v> result=done|refused:<check>|failed:<cause>
//! ```

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use axum::extract::Request as HttpRequest;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt;
use p_ermit::spawn::StdioOnly;
use p_roc::{CpuSet, Policy, Root, task};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath, connection, proxy};

use crate::authz::Refusal;
use crate::changes;
use crate::engine::{self, Engine};
use crate::person;
use crate::server::{AppState, Caller, Passed, json, refusal};
use crate::unitfile::{self, Tuning as FileTuning, Wrapper};
use crate::view::SCHEMA_VERSION;
use crate::workspaces::{self, Home, Problem, Workspace};

/// How long the helper waits for systemd to finish a job.
const JOB_WAIT: Duration = Duration::from_secs(30);

/// How long the daemon lets a helper run before it kills it.
const HELPER_TIMEOUT: Duration = Duration::from_secs(45);

/// How long a caller waits for the daemon's answer to a unit act or a unit's tuning: the helper's bound and a margin for
/// the daemon's own work before and after it. The one relation between the bounds and the callers: a job is given up
/// at [`JOB_WAIT`] (and answered `job_pending`), a helper that does not end is killed at `HELPER_TIMEOUT`, and the
/// answer of the daemon, whichever of them it is, comes before `ACT_TIMEOUT`. The CLI, the TUI and the service wait
/// this long for an act of a unit (the service: or the call's deadline, if that is sooner); a view, and in the service a thread's act,
/// keep their ten seconds. The callers were raised, the bounds not lowered: a job that systemd needs 30 s for is not
/// failed by a shorter wait, only left unanswered, and the person is told what it is waiting for meanwhile.
pub const ACT_TIMEOUT: Duration = Duration::from_secs(50);

/// The most bytes of a helper's answer.
const MAX_ANSWER_BYTES: u64 = 1 << 20;

/// The most helpers of one uid at once; above it a request is refused `busy`. Not measured yet.
pub const MAX_HELPERS_PER_UID: usize = 2;

/// What a unit act is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Verb {
    Start,
    Stop,
    Restart,
    Enable,
    Disable,
    /// `enable`, replacing a link to another file of that name.
    ForceEnable,
}

impl Verb {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Verb::Start => "start",
            Verb::Stop => "stop",
            Verb::Restart => "restart",
            Verb::Enable => "enable",
            Verb::Disable => "disable",
            Verb::ForceEnable => "force-enable",
        }
    }

    fn parse(word: &str) -> Option<Verb> {
        [Verb::Start, Verb::Stop, Verb::Restart, Verb::Enable, Verb::Disable, Verb::ForceEnable]
            .into_iter()
            .find(|v| v.as_str() == word)
    }
}

/// What the helper is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// The registered workspaces and the names of their units.
    Workspaces,
    /// The units of one workspace with their state.
    Units { ws: String },
    /// A verb on one unit of a workspace.
    Act { ws: String, unit: String, verb: Verb },
    /// The tuning keys the unit's file sets, and the cgroup the unit runs in, if it runs.
    TuneRead { ws: String, unit: String },
    /// Sets the keys of the unit's file in which `to` differs from `from`, if the file still has `from`.
    TuneWrite { ws: String, unit: String, from: FileTuning, to: FileTuning },
    /// Puts `wrapper` in front of the unit's command (a drop-in), or, without one, takes the wrapper away.
    Debug { ws: String, unit: String, wrapper: Option<Wrapper> },
    /// The unit's journal after `cursor`, or its last entries.
    Logs { ws: String, unit: String, cursor: Option<String> },
}

/// What the helper answers: a record, or the problem.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Answer {
    Ok(Value),
    Problem { check: String, message: String },
}

#[proxy(
    interface = "org.freedesktop.systemd1.Manager",
    default_service = "org.freedesktop.systemd1",
    default_path = "/org/freedesktop/systemd1"
)]
trait Manager {
    fn subscribe(&self) -> zbus::Result<()>;
    fn load_unit(&self, name: &str) -> zbus::Result<OwnedObjectPath>;
    fn start_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn stop_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn restart_unit(&self, name: &str, mode: &str) -> zbus::Result<OwnedObjectPath>;
    fn reload(&self) -> zbus::Result<()>;
    fn get_unit_file_state(&self, file: &str) -> zbus::Result<String>;
    fn link_unit_files(
        &self,
        files: &[&str],
        runtime: bool,
        force: bool,
    ) -> zbus::Result<Vec<(String, String, String)>>;
    fn enable_unit_files(
        &self,
        files: &[&str],
        runtime: bool,
        force: bool,
    ) -> zbus::Result<(bool, Vec<(String, String, String)>)>;
    fn disable_unit_files(&self, files: &[&str], runtime: bool) -> zbus::Result<Vec<(String, String, String)>>;
    #[zbus(signal)]
    fn job_removed(&self, id: u32, job: OwnedObjectPath, unit: String, result: String) -> zbus::Result<()>;
}

#[proxy(interface = "org.freedesktop.systemd1.Unit", default_service = "org.freedesktop.systemd1")]
trait SystemdUnit {
    #[zbus(property)]
    fn load_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn active_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn sub_state(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn fragment_path(&self) -> zbus::Result<String>;
    #[zbus(property)]
    fn active_enter_timestamp(&self) -> zbus::Result<u64>;
}

#[proxy(interface = "org.freedesktop.systemd1.Service", default_service = "org.freedesktop.systemd1")]
trait SystemdService {
    #[zbus(property, name = "MainPID")]
    fn main_pid(&self) -> zbus::Result<u32>;
    #[zbus(property, name = "NRestarts")]
    fn n_restarts(&self) -> zbus::Result<u32>;
    #[zbus(property)]
    fn control_group(&self) -> zbus::Result<String>;
}

#[proxy(
    interface = "org.freedesktop.login1.Manager",
    default_service = "org.freedesktop.login1",
    default_path = "/org/freedesktop/login1"
)]
trait Login {
    fn set_user_linger(&self, uid: u32, enable: bool, interactive: bool) -> zbus::Result<()>;
}

fn manager_said(e: &zbus::Error) -> Problem {
    let text = match e {
        zbus::Error::MethodError(name, message, _) => {
            format!("{name}: {}", message.as_deref().unwrap_or_default())
        }
        other => other.to_string(),
    };
    Problem::new("systemd", p_ermit::text::escape_clipped(&text, 300).text)
}

/// The user manager of `runtime` (`/run/user/<uid>`): on the user bus there, `/run/user/<uid>/bus`. A manager's own
/// socket (`systemd/private`) is not an option: it names itself as sender by a name that is not a unique one, which
/// zbus refuses to read.
async fn connect(runtime: &Path) -> Result<Connection, Problem> {
    let path = runtime.join("bus");
    let unreachable = |why: String| {
        Problem::new(
            "user_manager",
            format!(
                "no user bus answers at {} ({why}): is the person's session, or lingering, on, and `dbus-user-session` installed?",
                path.display()
            ),
        )
    };
    let address = format!("unix:path={}", path.display());
    connection::Builder::address(address.as_str()).build().await.map_err(|e| unreachable(e.to_string()))
}

/// The manager's view of a unit of a workspace.
struct Linked {
    /// Whether the manager has the workspace's file under this name.
    state: Link,
    /// The file of that name the manager has, if it has one.
    fragment: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    /// No file of that name is known to the manager.
    Unlinked,
    /// The workspace's file.
    Ours,
    /// Another file.
    Conflict,
}

struct Session<'a> {
    connection: Connection,
    manager: ManagerProxy<'a>,
    home: Home,
}

impl Session<'_> {
    async fn unit(&self, name: &str) -> Result<(SystemdUnitProxy<'_>, OwnedObjectPath), Problem> {
        let path = self.manager.load_unit(name).await.map_err(|e| manager_said(&e))?;
        let unit = SystemdUnitProxy::builder(&self.connection)
            .path(path.clone())
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(|e| manager_said(&e))?;
        Ok((unit, path))
    }

    /// Which file of the unit's name the manager has, against `file`.
    async fn linked(&self, name: &str, file: &Path) -> Result<Linked, Problem> {
        let (unit, _) = self.unit(name).await?;
        let fragment = unit.fragment_path().await.map_err(|e| manager_said(&e))?;
        let load = unit.load_state().await.map_err(|e| manager_said(&e))?;
        let state = if fragment.is_empty() || load == "not-found" {
            Link::Unlinked
        } else if std::fs::canonicalize(&fragment).ok() == std::fs::canonicalize(file).ok() {
            Link::Ours
        } else {
            Link::Conflict
        };
        Ok(Linked { state, fragment })
    }

    /// The record of one unit: the workspace's file, its link, its state in the manager.
    async fn record(&self, name: &str, file: &Path) -> Result<Value, Problem> {
        let linked = self.linked(name, file).await?;
        let mut record = json!({ "name": name, "file": file.display().to_string() });
        // What the file says, and the wrapper a drop-in of ours puts in front: not the live threads' values.
        record["tuning"] =
            read_file(file).ok().and_then(|t| unitfile::read_tuning(&t).ok()).map_or(Value::Null, |t| json!(t));
        record["debug"] = std::fs::read_to_string(drop_in_path(&self.home, name))
            .ok()
            .and_then(|t| unitfile::wrapper_of(&t))
            .map_or(Value::Null, Value::from);
        if linked.state == Link::Conflict {
            record["link"] = "conflict".into();
            record["linked"] = false.into();
            record["conflicts_with"] = linked.fragment.into();
            return Ok(record);
        }
        let ours = linked.state == Link::Ours;
        let file_state =
            if ours { self.manager.get_unit_file_state(name).await.unwrap_or_default() } else { String::new() };
        let enabled = file_state == "enabled" || file_state == "enabled-runtime";
        record["link"] = if enabled { "enabled" } else { "disabled" }.into();
        record["linked"] = ours.into();
        // A unit that was running when its link was taken away is still the manager's, and shown as it is.
        let (unit, path) = self.unit(name).await?;
        let said = |e: zbus::Error| manager_said(&e);
        record["active_state"] = unit.active_state().await.map_err(said)?.into();
        record["sub_state"] = unit.sub_state().await.map_err(said)?.into();
        let since = unit.active_enter_timestamp().await.map_err(said)?;
        record["active_since"] = if since == 0 { Value::Null } else { (since / 1_000_000).into() };
        let service = SystemdServiceProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(said)?;
        record["main_pid"] = service.main_pid().await.ok().filter(|p| *p != 0).map_or(Value::Null, Value::from);
        record["restarts"] = service.n_restarts().await.ok().map_or(Value::Null, Value::from);
        Ok(record)
    }

    /// The cgroup the unit's processes are in, `None` where it has none (it does not run) or the manager says nothing.
    async fn cgroup(&self, name: &str) -> Option<String> {
        let (_, path) = self.unit(name).await.ok()?;
        let service = SystemdServiceProxy::builder(&self.connection)
            .path(path)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .ok()?;
        service.control_group().await.ok().filter(|c| !c.is_empty())
    }

    /// Links the workspace's file into the manager where it is not, and reloads the manager. `replace` lets it take
    /// over a link to another file; a file is never replaced.
    async fn ensure_linked(&self, ws: &str, name: &str, file: &Path, replace: bool) -> Result<Vec<String>, Problem> {
        let linked = self.linked(name, file).await?;
        let force = match linked.state {
            Link::Ours => return Ok(Vec::new()),
            Link::Unlinked => false,
            Link::Conflict if !replace => {
                return Err(Problem::new(
                    "unit_conflict",
                    format!(
                        "{name}: another file of that name is in use ({}); `player enable {name} --ws {ws} --replace` \
                         replaces a link, not a file",
                        p_ermit::text::escape_clipped(&linked.fragment, 200).text
                    ),
                ));
            }
            Link::Conflict => {
                let other = Path::new(&linked.fragment);
                let in_home = other.starts_with(&self.home.dir);
                let is_link = std::fs::symlink_metadata(other).is_ok_and(|m| m.file_type().is_symlink());
                if in_home && !is_link {
                    return Err(Problem::new(
                        "unit_conflict_file",
                        format!(
                            "{name}: {} is a file of yours, not a link; move it away first, `--replace` never takes a file",
                            p_ermit::text::escape_clipped(&linked.fragment, 200).text
                        ),
                    ));
                }
                true
            }
        };
        let file = file.to_str().ok_or_else(|| Problem::new("unit_file", "the unit's path is not text"))?;
        let made = self.manager.link_unit_files(&[file], false, force).await.map_err(|e| manager_said(&e))?;
        self.manager.reload().await.map_err(|e| manager_said(&e))?;
        Ok(made.into_iter().map(|(kind, from, to)| change_line(&kind, &from, &to)).collect())
    }

    /// Starts, stops or restarts, and waits for the manager's word on the job.
    async fn job(&self, name: &str, verb: Verb) -> Result<(), Problem> {
        let mut jobs = self.manager.receive_job_removed().await.map_err(|e| manager_said(&e))?;
        let started = match verb {
            Verb::Start => self.manager.start_unit(name, "replace").await,
            Verb::Stop => self.manager.stop_unit(name, "replace").await,
            _ => self.manager.restart_unit(name, "replace").await,
        };
        let job = started.map_err(|e| manager_said(&e))?;
        let waited = tokio::time::timeout(JOB_WAIT, async {
            while let Some(signal) = jobs.next().await {
                let Ok(args) = signal.args() else { continue };
                if args.job.as_str() == job.as_str() {
                    return Some(args.result.to_string());
                }
            }
            None
        })
        .await;
        match waited {
            Ok(Some(result)) if result == "done" => Ok(()),
            Ok(Some(result)) => Err(Problem::new(
                "job_failed",
                format!(
                    "{name}: systemd ended the {} job as {}; `journalctl --user -u {name}` says why",
                    verb.as_str(),
                    p_ermit::text::escape_clipped(&result, 32).text
                ),
            )),
            Ok(None) => Err(Problem::new("systemd", "the manager's job signals ended")),
            Err(_) => Err(Problem::new(
                "job_pending",
                format!(
                    "{name}: systemd has not finished the job after {} s; it goes on, `player status` shows",
                    JOB_WAIT.as_secs()
                ),
            )),
        }
    }
}

fn change_line(kind: &str, from: &str, to: &str) -> String {
    let clip = |s: &str| p_ermit::text::escape_clipped(s, 200).text;
    if to.is_empty() {
        format!("{} {}", clip(kind), clip(from))
    } else {
        format!("{} {} -> {}", clip(kind), clip(from), clip(to))
    }
}

fn lingering(login: &str) -> bool {
    std::path::Path::new("/var/lib/systemd/linger").join(login).exists()
}

/// The most bytes of a unit file the helper reads.
const MAX_FILE_BYTES: u64 = 1 << 20;

fn read_file(file: &Path) -> Result<String, Problem> {
    let failed = |e: std::io::Error| Problem::new("unit_file", format!("{}: {}", file.display(), e.kind()));
    let mut text = String::new();
    std::fs::File::open(file).map_err(failed)?.take(MAX_FILE_BYTES + 1).read_to_string(&mut text).map_err(failed)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(Problem::new("unit_file", format!("{} is larger than {MAX_FILE_BYTES} bytes", file.display())));
    }
    Ok(text)
}

/// `path` replaced by `text` in one step: a temporary file beside it with `like`'s mode, then a rename.
fn replace_file(path: &Path, text: &str, like: Option<&std::fs::Metadata>) -> Result<(), Problem> {
    let failed = |e: std::io::Error| Problem::new("unit_file", format!("{}: {}", path.display(), e.kind()));
    let dir = path.parent().ok_or_else(|| Problem::new("unit_file", "the file has no directory"))?;
    let name = path.file_name().and_then(std::ffi::OsStr::to_str).unwrap_or("unit");
    let temporary = dir.join(format!(".{name}.p-layer.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(text.as_bytes())?;
        if let Some(like) = like {
            file.set_permissions(like.permissions())?;
        }
        file.sync_all()?;
        std::fs::rename(&temporary, path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed(e));
    }
    Ok(())
}

/// Where the debug drop-in of `unit` is: the person's own user configuration.
fn drop_in_path(home: &Home, unit: &str) -> PathBuf {
    home.dir.join(".config/systemd/user").join(format!("{unit}.d")).join(DROP_IN)
}

/// The drop-in's file name. The `50-` puts it after a unit's own drop-ins, so that its `ExecStart=` is the last.
const DROP_IN: &str = "50-p-layer-debug.conf";

/// The workspace, the unit's name and its file, for a request about one unit.
fn unit_in(all: &[Workspace], host: &str, ws: &str, unit: &str) -> Result<(Workspace, String, PathBuf), Problem> {
    let workspace = workspace_of(all, ws)?;
    let dir = workspaces::units_dir(workspace, host);
    let (name, file) = workspaces::unit_files(&dir)?.into_iter().find(|(n, _)| n == unit).ok_or_else(|| {
        Problem::new(
            "no_such_unit",
            format!("{} has no unit {}", workspace.name, p_ermit::text::escape_clipped(unit, 64).text),
        )
    })?;
    Ok((workspace.clone(), name, file))
}

fn workspace_of<'a>(all: &'a [Workspace], ws: &str) -> Result<&'a Workspace, Problem> {
    all.iter().find(|w| w.name == ws).ok_or_else(|| {
        Problem::new(
            "workspace_unknown",
            format!(
                "no registered workspace {}; `player ws add <dir>` registers one",
                p_ermit::text::escape_clipped(ws, 64).text
            ),
        )
    })
}

async fn handle(request: Request, home: Home, runtime: PathBuf) -> Result<Value, Problem> {
    let all = workspaces::registered(&home.dir)?;
    let host = workspaces::hostname();
    match request {
        Request::Workspaces => {
            let listed: Vec<Value> = all
                .iter()
                .map(|w| {
                    let dir = workspaces::units_dir(w, &host);
                    let (units, problem) = match workspaces::unit_files(&dir) {
                        Ok(files) => (files.into_iter().map(|(n, _)| n).collect::<Vec<_>>(), Value::Null),
                        Err(p) => (Vec::new(), json!({ "check": p.check, "message": p.message })),
                    };
                    json!({ "name": w.name, "dir": w.dir.display().to_string(), "units_dir": dir.display().to_string(),
                            "units": units, "problem": problem })
                })
                .collect();
            Ok(json!({ "schema_version": SCHEMA_VERSION, "lingering": lingering(&home.login), "workspaces": listed }))
        }
        Request::Units { ws } => {
            let workspace = workspace_of(&all, &ws)?;
            let dir = workspaces::units_dir(workspace, &host);
            let files = workspaces::unit_files(&dir)?;
            let session = session(&runtime, home).await?;
            let mut units = Vec::new();
            for (name, file) in files {
                units.push(session.record(&name, &file).await?);
            }
            Ok(
                json!({ "schema_version": SCHEMA_VERSION, "workspace": workspace.name, "units_dir": dir.display().to_string(),
                       "lingering": lingering(&session.home.login), "units": units }),
            )
        }
        Request::Act { ws, unit, verb } => {
            let (workspace, name, file) = unit_in(&all, &host, &ws, &unit)?;
            let session = session(&runtime, home).await?;
            let mut links = Vec::new();
            match verb {
                Verb::Start | Verb::Restart => {
                    links = session.ensure_linked(&workspace.name, &name, &file, false).await?;
                    session.job(&name, verb).await?;
                }
                Verb::Stop => {
                    if !is_running(&session, &name, &file).await? {
                        return Err(Problem::new(
                            "unit_not_running",
                            format!("{name} is not running: nothing to stop"),
                        ));
                    }
                    session.job(&name, verb).await?;
                }
                Verb::Enable | Verb::ForceEnable => {
                    links = session.ensure_linked(&workspace.name, &name, &file, verb == Verb::ForceEnable).await?;
                    let (_, made) = session
                        .manager
                        .enable_unit_files(&[name.as_str()], false, false)
                        .await
                        .map_err(|e| manager_said(&e))?;
                    links.extend(made.into_iter().map(|(k, f, t)| change_line(&k, &f, &t)));
                    session.manager.reload().await.map_err(|e| manager_said(&e))?;
                }
                Verb::Disable => {
                    require_linked(&session, &name, &file).await?;
                    let made = session
                        .manager
                        .disable_unit_files(&[name.as_str()], false)
                        .await
                        .map_err(|e| manager_said(&e))?;
                    links.extend(made.into_iter().map(|(k, f, t)| change_line(&k, &f, &t)));
                    session.manager.reload().await.map_err(|e| manager_said(&e))?;
                }
            }
            let state = session.record(&name, &file).await?;
            Ok(json!({ "schema_version": SCHEMA_VERSION, "result": "done", "workspace": workspace.name, "unit": name,
                       "verb": verb.as_str(), "links": links, "state": state }))
        }
        Request::TuneRead { ws, unit } => {
            let (_, name, file) = unit_in(&all, &host, &ws, &unit)?;
            let text = read_file(&file)?;
            let tuning = unitfile::read_tuning(&text).map_err(|why| Problem::new("unit_file_value", why))?;
            // Without a manager the unit is not running: the file is all there is to read.
            let cgroup = match session(&runtime, home).await {
                Ok(session) => session.cgroup(&name).await,
                Err(_) => None,
            };
            Ok(json!({ "file": tuning, "path": file.display().to_string(), "cgroup": cgroup }))
        }
        Request::TuneWrite { ws, unit, from, to } => {
            let (_, name, file) = unit_in(&all, &host, &ws, &unit)?;
            let target = std::fs::canonicalize(&file)
                .map_err(|e| Problem::new("unit_file", format!("{}: {}", file.display(), e.kind())))?;
            let text = read_file(&target)?;
            let now = unitfile::read_tuning(&text).map_err(|why| Problem::new("unit_file_value", why))?;
            if now != from {
                return Err(Problem::new(
                    "unit_file_moved",
                    format!("{name} changed since it was read; nothing was written"),
                ));
            }
            let written = unitfile::write_tuning(&text, &from, &to).map_err(|why| Problem::new("unit_file", why))?;
            let meta = std::fs::metadata(&target).ok();
            replace_file(&target, &written, meta.as_ref())?;
            let reloaded = reload(&runtime, home, &name, &file).await;
            Ok(json!({ "file": to, "path": target.display().to_string(), "reloaded": reloaded }))
        }
        Request::Debug { ws, unit, wrapper } => {
            let (_, name, file) = unit_in(&all, &host, &ws, &unit)?;
            let path = drop_in_path(&home, &name);
            let ours = std::fs::read_to_string(&path).ok();
            if ours.as_ref().is_some_and(|t| unitfile::wrapper_of(t).is_none()) {
                return Err(Problem::new(
                    "debug_dropin_foreign",
                    format!("{} is not one `player debug` wrote; it is not replaced or removed", path.display()),
                ));
            }
            let Some(wrapper) = wrapper else {
                let removed = ours.is_some() && std::fs::remove_file(&path).is_ok();
                if let Some(dir) = path.parent() {
                    let _ = std::fs::remove_dir(dir);
                }
                let reloaded = removed && reload(&runtime, home, &name, &file).await;
                return Ok(json!({ "wrapper": null, "removed": removed, "reloaded": reloaded }));
            };
            let (prefix, command) =
                unitfile::exec_start(&read_file(&file)?).map_err(|why| Problem::new("exec_start", why))?;
            let tool = unitfile::tool_of(&wrapper.command).to_owned();
            let found = Path::new(&tool).is_file();
            let dir = path.parent().ok_or_else(|| Problem::new("unit_file", "no directory"))?;
            std::fs::create_dir_all(dir)
                .map_err(|e| Problem::new("unit_file", format!("{}: {}", dir.display(), e.kind())))?;
            replace_file(&path, &unitfile::drop_in(&name, &wrapper, &prefix, &command), None)?;
            let reloaded = reload(&runtime, home, &name, &file).await;
            Ok(json!({ "wrapper": wrapper.id, "dropin": path.display().to_string(), "tool": tool,
                       "tool_found": found, "reloaded": reloaded, "takes_effect": "at the next start" }))
        }
        Request::Logs { ws, unit, cursor } => {
            let (_, name, _) = unit_in(&all, &host, &ws, &unit)?;
            journal_of(&name, cursor.as_deref())
        }
    }
}

/// Asks the manager to read its units again, where it can be reached; whether it did.
async fn reload(runtime: &Path, home: Home, name: &str, file: &Path) -> bool {
    let Ok(session) = session(runtime, home).await else { return false };
    let linked = matches!(session.linked(name, file).await, Ok(Linked { state: Link::Ours, .. }));
    linked && session.manager.reload().await.is_ok()
}

/// The most entries of one page of a journal; the first page is the last of these.
const LOG_PAGE: usize = 200;

/// The journal of a user unit, by `journalctl` run as the person: after `cursor`, or the last [`LOG_PAGE`] entries.
fn journal_of(name: &str, cursor: Option<&str>) -> Result<Value, Problem> {
    let mut command = Command::new("/usr/bin/journalctl");
    command
        .args(["--user", "--no-pager", "--quiet", "--output=json", "--unit", name])
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    match cursor {
        Some(cursor) => command.arg(format!("--after-cursor={cursor}")),
        None => command.arg(format!("--lines={LOG_PAGE}")),
    };
    let mut child =
        command.spawn().map_err(|e| Problem::new("journal", format!("cannot run journalctl: {}", e.kind())))?;
    let mut out = Vec::new();
    if let Some(stdout) = child.stdout.take() {
        // A page is bounded in bytes too: an entry can be large.
        let _ = stdout.take(MAX_ANSWER_BYTES / 2).read_to_end(&mut out);
    }
    let mut why = Vec::new();
    if let Some(stderr) = child.stderr.take() {
        let _ = stderr.take(1024).read_to_end(&mut why);
    }
    let _ = child.kill();
    let status = child.wait().ok();
    let why = String::from_utf8_lossy(&why);
    if why.contains("No journal files were opened") || why.contains("insufficient permissions") {
        return Err(Problem::new(
            "journal_unreadable",
            "the journal is not readable for you: join the group systemd-journal, or keep the journal persistent",
        ));
    }
    let mut entries = Vec::new();
    let mut last = cursor.map(str::to_owned);
    for line in String::from_utf8_lossy(&out).lines().take(LOG_PAGE) {
        let Ok(entry) = serde_json::from_str::<Value>(line) else { continue };
        let message = match &entry["MESSAGE"] {
            Value::String(s) => s.clone(),
            Value::Array(bytes) => {
                String::from_utf8_lossy(&bytes.iter().filter_map(|b| b.as_u64().map(|b| b as u8)).collect::<Vec<u8>>())
                    .into_owned()
            }
            _ => String::new(),
        };
        let micros: Option<u64> = entry["__REALTIME_TIMESTAMP"].as_str().and_then(|t| t.parse().ok());
        let priority: Option<u8> = entry["PRIORITY"].as_str().and_then(|p| p.parse().ok());
        if let Some(c) = entry["__CURSOR"].as_str() {
            last = Some(c.to_owned());
        }
        entries.push(json!({
            "time": micros.map(|m| m / 1_000_000), "priority": priority,
            "pid": entry["_PID"].as_str().and_then(|p| p.parse::<u32>().ok()),
            "message": p_ermit::text::escape_clipped(&message, 4000).text,
        }));
    }
    if status.is_some_and(|s| !s.success()) && entries.is_empty() && !why.trim().is_empty() {
        return Err(Problem::new("journal", p_ermit::text::escape_clipped(why.trim(), 300).text));
    }
    Ok(json!({ "schema_version": SCHEMA_VERSION, "unit": name, "entries": entries, "cursor": last }))
}

/// Whether the manager has the unit under this name, in the workspace's file or as it was when its link was taken
/// away, and it is not inactive.
async fn is_running(session: &Session<'_>, name: &str, file: &Path) -> Result<bool, Problem> {
    let linked = session.linked(name, file).await?;
    if linked.state == Link::Conflict {
        return Err(Problem::new(
            "unit_conflict",
            format!("{name}: the manager has another file of that name, not this workspace's"),
        ));
    }
    let (unit, _) = session.unit(name).await?;
    Ok(unit.active_state().await.map_err(|e| manager_said(&e))? != "inactive")
}

async fn require_linked(session: &Session<'_>, name: &str, file: &Path) -> Result<(), Problem> {
    match session.linked(name, file).await?.state {
        Link::Ours => Ok(()),
        Link::Unlinked => {
            Err(Problem::new("unit_not_linked", format!("{name} is not linked into your manager: nothing to do")))
        }
        Link::Conflict => Err(Problem::new(
            "unit_conflict",
            format!("{name}: the manager has another file of that name, not this workspace's"),
        )),
    }
}

async fn session(runtime: &Path, home: Home) -> Result<Session<'static>, Problem> {
    let connection = connect(runtime).await?;
    let manager = ManagerProxy::builder(&connection)
        .cache_properties(CacheProperties::No)
        .build()
        .await
        .map_err(|e| manager_said(&e))?;
    manager.subscribe().await.map_err(|e| manager_said(&e))?;
    Ok(Session { connection, manager, home })
}

/// Makes `request` as the account this process runs as, against `runtime` (`/run/user/<uid>`).
///
/// # Errors
/// The [`Problem`] that refuses or fails it.
pub fn run(request: Request, runtime: &Path) -> Result<Value, Problem> {
    let home = workspaces::home_of(p_ermit::peer::own_uid())?;
    let runtime = runtime.to_owned();
    zbus::block_on(handle(request, home, runtime))
}

/// `player unit-helper`: one request on standard input, one answer on standard output. Exit 0 where an answer was
/// written, whatever it says; 1 where there was none to write.
#[must_use]
pub fn helper_main() -> ExitCode {
    let mut input = Vec::new();
    if std::io::stdin().take(64 * 1024).read_to_end(&mut input).is_err() {
        return ExitCode::from(1);
    }
    let Ok(request) = serde_json::from_slice::<Request>(&input) else {
        eprintln!("player unit-helper: not a request");
        return ExitCode::from(1);
    };
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(format!("/run/user/{}", p_ermit::peer::own_uid())));
    let answer = match run(request, &runtime) {
        Ok(record) => Answer::Ok(record),
        Err(p) => Answer::Problem { check: p.check.to_owned(), message: p.message },
    };
    let Ok(text) = serde_json::to_string(&answer) else { return ExitCode::from(1) };
    if writeln!(std::io::stdout(), "{text}").is_err() {
        return ExitCode::from(1);
    }
    ExitCode::SUCCESS
}

// The daemon's half.

/// What the routes need: the program to run as the helper, and who has one running.
pub struct Units {
    helper: PathBuf,
    busy: Mutex<HashMap<u32, usize>>,
}

impl Units {
    /// The routes served by running `helper` (this program: `player`) as `unit-helper`.
    #[must_use]
    pub fn new(helper: impl Into<PathBuf>) -> Self {
        Self { helper: helper.into(), busy: Mutex::default() }
    }

    fn take(self: &Arc<Self>, uid: u32) -> Option<Held> {
        let mut busy = self.busy.lock().unwrap_or_else(PoisonError::into_inner);
        let n = busy.entry(uid).or_default();
        if *n >= MAX_HELPERS_PER_UID {
            return None;
        }
        *n += 1;
        Some(Held { units: Arc::clone(self), uid })
    }
}

struct Held {
    units: Arc<Units>,
    uid: u32,
}

impl Drop for Held {
    fn drop(&mut self) {
        let mut busy = self.units.busy.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(n) = busy.get_mut(&self.uid) {
            *n -= 1;
            if *n == 0 {
                busy.remove(&self.uid);
            }
        }
    }
}

/// Who a unit act is made for, beyond the uid: the CLI's caller, or an approved call through the service. The service's
/// act is the person's own, within their rows (an account that is an administrator is not one here), and its journal
/// line carries the call's identifier.
#[derive(Clone, Default)]
pub(crate) struct By {
    /// The call's identifier; `None` for the CLI and the TUI.
    pub(crate) call: Option<String>,
}

/// A route of this module.
pub(crate) enum Route {
    Workspaces,
    Units(String),
    Act { ws: String, unit: String, verb: Verb },
    Tuning { ws: String, unit: String },
    Debug { ws: String, unit: String },
    Logs { ws: String, unit: String },
    Linger(String),
}

/// The route `path` names, if it is one of these. Other paths below `/api/units/` are not built.
pub(crate) fn route(path: &str) -> Option<Route> {
    if path == "/api/workspaces" {
        return Some(Route::Workspaces);
    }
    if let Some(rest) = path.strip_prefix("/api/users/") {
        let login = rest.strip_suffix("/linger")?;
        return workspaces::valid_name(login).then(|| Route::Linger(login.to_owned()));
    }
    let rest = path.strip_prefix("/api/units/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [ws] if workspaces::valid_name(ws) => Some(Route::Units((*ws).to_owned())),
        [ws, unit, what] if workspaces::valid_name(ws) && workspaces::valid_unit(unit) => {
            let (ws, unit) = ((*ws).to_owned(), (*unit).to_owned());
            match *what {
                "tuning" => Some(Route::Tuning { ws, unit }),
                "debug" => Some(Route::Debug { ws, unit }),
                "logs" => Some(Route::Logs { ws, unit }),
                verb => Some(Route::Act { ws, unit, verb: Verb::parse(verb)? }),
            }
        }
        _ => None,
    }
}

/// What a helper wrote on standard output (at most [`MAX_ANSWER_BYTES`] and one more byte, which makes it too long) and
/// the first bytes of its standard error, and how it ended; `None` when it has not ended within [`HELPER_TIMEOUT`].
/// The pipes are read here with a deadline and closed on return, so that no thread waits for a child of the helper
/// that holds them, and the answer is the helper's own: its exit, not the end of the pipes, ends the wait.
fn collect(child: &mut std::process::Child) -> Option<(Vec<u8>, Vec<u8>, std::process::ExitStatus)> {
    use std::os::fd::AsRawFd;
    let deadline = Instant::now() + HELPER_TIMEOUT;
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    let (mut answer, mut why) = (Vec::new(), Vec::new());
    // One read of what is there, appended up to `cap` bytes; the rest is read and thrown away so that the helper does
    // not block on a full pipe. False at the end of the pipe or on an error.
    fn take<R: Read>(pipe: &mut R, into: &mut Vec<u8>, cap: usize) -> bool {
        let mut buf = [0u8; 8192];
        match pipe.read(&mut buf) {
            Ok(0) | Err(_) => false,
            Ok(n) => {
                let room = cap.saturating_sub(into.len()).min(n);
                into.extend_from_slice(&buf[..room]);
                true
            }
        }
    }
    let answer_cap = usize::try_from(MAX_ANSWER_BYTES + 1).unwrap_or(usize::MAX);
    let mut exited = None;
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        let wait = if exited.is_some() { Duration::ZERO } else { left.min(Duration::from_millis(50)) };
        let mut fds = [
            libc::pollfd { fd: out.as_ref().map_or(-1, |p| p.as_raw_fd()), events: libc::POLLIN, revents: 0 },
            libc::pollfd { fd: err.as_ref().map_or(-1, |p| p.as_raw_fd()), events: libc::POLLIN, revents: 0 },
        ];
        let millis = libc::c_int::try_from(wait.as_millis()).unwrap_or(50);
        // SAFETY: two valid `pollfd`s, counted as two; a descriptor of -1 is ignored by `poll`.
        let ready = unsafe { libc::poll(fds.as_mut_ptr(), 2, millis) };
        let ready = ready > 0;
        if ready && fds[0].revents != 0 && out.as_mut().is_some_and(|p| !take(p, &mut answer, answer_cap)) {
            out = None;
        }
        if ready && fds[1].revents != 0 && err.as_mut().is_some_and(|p| !take(p, &mut why, 512)) {
            err = None;
        }
        if exited.is_some() && !ready {
            // Gone, and nothing more is waiting in the pipes (a child of it may still hold them open).
            let status = exited?;
            return Some((answer, why, status));
        }
        if exited.is_none() {
            exited = child.try_wait().ok().flatten();
        }
    }
}

/// The supplementary groups of `login` (and `gid`), for the child to take on.
fn group_list(login: &str, gid: u32) -> Result<Vec<libc::gid_t>, Problem> {
    let name = workspaces::c_string(login).ok_or_else(|| Problem::new("account", "the login is not a name"))?;
    let mut size: libc::c_int = 32;
    loop {
        let mut groups: Vec<libc::gid_t> = vec![0; size as usize];
        let mut n = size;
        // SAFETY: `name` is NUL-terminated; `groups` holds `size` entries and `n` says so; the call writes inside them
        // and sets `n` to the number it found.
        let status = unsafe { libc::getgrouplist(name.as_ptr(), gid as _, groups.as_mut_ptr().cast(), &raw mut n) };
        if status >= 0 {
            groups.truncate(n.max(0) as usize);
            return Ok(groups);
        }
        if n <= size || size >= 4096 {
            return Err(Problem::new("account", "the account's groups could not be read"));
        }
        size = n;
    }
}

/// A helper run for `home`'s account, dropped to its uid and groups before it executes anything: what it answered.
fn spawn(helper: &Path, home: &Home, request: &Request) -> Result<Answer, String> {
    let mut command = Command::new(helper);
    command
        .arg("unit-helper")
        .env_clear()
        .env("HOME", &home.dir)
        .env("USER", &home.login)
        .env("LOGNAME", &home.login)
        .env("PATH", "/usr/bin:/bin")
        .env("XDG_RUNTIME_DIR", format!("/run/user/{}", home.uid))
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .stdio_only()
        // Its own group, so that the timeout can end everything the helper started.
        .process_group(0);
    if (p_ermit::peer::own_uid(), p_ermit::peer::own_gid()) != (home.uid, home.gid) {
        let groups = group_list(&home.login, home.gid).map_err(|p| p.message)?;
        let (uid, gid) = (home.uid, home.gid);
        // SAFETY: the closure runs in the forked child before `exec` and calls only `setgroups`, `setgid` and `setuid`,
        // which are async-signal-safe; the group list was read before the fork and the closure allocates nothing.
        unsafe {
            command.pre_exec(move || {
                if libc::setgroups(groups.len() as _, groups.as_ptr()) != 0
                    || libc::setgid(gid as _) != 0
                    || libc::setuid(uid as _) != 0
                {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
    }
    let mut child =
        command.spawn().map_err(|e| format!("cannot start the helper as uid {}: {}", home.uid, e.kind()))?;
    let pid = child.id();
    let body = serde_json::to_vec(request).map_err(|e| e.to_string())?;
    if let Some(mut stdin) = child.stdin.take() {
        // A helper that never reads is ended by the timeout below.
        let _ = stdin.write_all(&body);
    }
    let Some((answer, why, status)) = collect(&mut child) else {
        // The helper's whole group, not only the helper: a child of it that holds the pipes is ended too.
        // SAFETY: `kill` with a negative pid names the process group the helper leads (`process_group(0)` above); a
        // group keeps its id while any member lives, so the number is not another group's while there is one to end.
        unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
        let _ = child.kill();
        let _ = child.wait();
        return Err(format!("the helper took more than {} s and was ended", HELPER_TIMEOUT.as_secs()));
    };
    let ended_well = status.success();
    if !ended_well || answer.len() as u64 > MAX_ANSWER_BYTES {
        let why = String::from_utf8_lossy(&why);
        return Err(format!("the helper failed ({}): {}", status, why.trim()));
    }
    serde_json::from_slice(&answer).map_err(|_| "the helper's answer is not one".to_owned())
}

fn problem_status(check: &str) -> StatusCode {
    if matches!(check, "user_manager" | "logind") {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::UNPROCESSABLE_ENTITY
    }
}

fn refused(r: Refusal) -> Response {
    let reply = crate::act::refused(r, "refused before acting; nothing changed");
    json(reply.status, reply.body)
}

fn bad(why: &str) -> Response {
    refusal(StatusCode::BAD_REQUEST, "malformed", why)
}

/// The response for a problem the helper (or this module) names, and the journal's word for it.
fn problem(check: &str, message: &str) -> (Response, String) {
    let ok_check = check.len() <= 32 && check.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
    let check = if ok_check { check } else { "failed" };
    let message = p_ermit::text::escape_clipped(message, 600).text;
    (refusal(problem_status(check), check, &message), format!("refused:{check}"))
}

/// The route served, or the answer that refuses it.
pub(crate) async fn serve(state: Arc<AppState>, route: Route, req: HttpRequest) -> Response {
    let Some(&Caller::Local { uid, .. }) = req.extensions().get::<Caller>() else {
        return refusal(StatusCode::FORBIDDEN, "identity", "this listener has no identity and serves no unit route");
    };
    let (Some(engine), Some(units)) = (state.changes.clone(), state.units.clone()) else {
        return refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built");
    };
    let acts = matches!(route, Route::Act { .. } | Route::Tuning { .. } | Route::Debug { .. } | Route::Linger(_));
    let allowed: &[Method] = match route {
        Route::Debug { .. } => &[Method::POST, Method::DELETE],
        _ if acts => &[Method::POST],
        _ => &[Method::GET],
    };
    if !allowed.contains(req.method()) {
        return refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "wrong method for this route");
    }
    if acts {
        if req.headers().contains_key(header::ORIGIN) {
            return refusal(StatusCode::FORBIDDEN, "origin", "a change with Origin is refused");
        }
        if !req.extensions().get::<Passed>().is_some_and(|p| p.0) {
            return refusal(
                StatusCode::FORBIDDEN,
                "descriptor",
                "a change is accepted only on a connection that passed a file descriptor with its first message",
            );
        }
    }
    let query = req.uri().query().unwrap_or_default().to_owned();
    let deleting = req.method() == Method::DELETE;
    let request = match &route {
        Route::Workspaces => Request::Workspaces,
        Route::Units(ws) => Request::Units { ws: ws.clone() },
        Route::Act { ws, unit, verb } => Request::Act { ws: ws.clone(), unit: unit.clone(), verb: *verb },
        Route::Logs { ws, unit } => {
            let cursor = match cursor_of(&query) {
                Ok(cursor) => cursor,
                Err(why) => return bad(why),
            };
            Request::Logs { ws: ws.clone(), unit: unit.clone(), cursor }
        }
        Route::Tuning { .. } | Route::Debug { .. } | Route::Linger(_) => {
            let body = if deleting {
                axum::body::Bytes::new()
            } else {
                match changes::json_body(req).await {
                    Ok(body) => body,
                    Err(response) => return *response,
                }
            };
            let manage = crate::manage::Manage { units, wrappers: state.debug_wrappers.clone() };
            return made_with_body(engine, manage, uid, By::default(), route, deleting, &body).await;
        }
    };
    let done = tokio::task::spawn_blocking(move || make(&engine, &units, uid, &By::default(), &request)).await;
    done.unwrap_or_else(|_| {
        let reply = crate::act::failed();
        json(reply.status, reply.body)
    })
}

/// The cursor of a logs query, if it has one: what journalctl gives, which is letters, digits, `=`, `;`, `_` and `-`.
fn cursor_of(query: &str) -> Result<Option<String>, &'static str> {
    let pairs: Vec<(String, String)> =
        serde_urlencoded::from_str(query).map_err(|_| "the query is not key=value pairs")?;
    let mut cursor = None;
    for (key, value) in pairs {
        if key != "cursor" || cursor.is_some() {
            return Err("only one cursor is a parameter of logs");
        }
        let fit = !value.is_empty()
            && value.len() <= 256
            && value.bytes().all(|b| b.is_ascii_alphanumeric() || b"=;_-".contains(&b));
        if !fit {
            return Err("the cursor is what a logs page gave");
        }
        cursor = Some(value);
    }
    Ok(cursor)
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct DebugBody {
    preset: String,
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct LingerBody {
    enable: bool,
}

/// The routes with a body, or a DELETE: the tuning, the debug wrapper and lingering.
pub(crate) async fn made_with_body(
    engine: Arc<Engine<person::System>>,
    manage: crate::manage::Manage,
    uid: u32,
    by: By,
    route: Route,
    deleting: bool,
    body: &[u8],
) -> Response {
    let crate::manage::Manage { units, wrappers } = manage;
    match route {
        Route::Tuning { ws, unit } => {
            let Ok(ask) = serde_json::from_slice::<changes::Tuning>(body) else {
                return bad("the body is not a tuning: affinity, policy, priority and nice only");
            };
            let done =
                tokio::task::spawn_blocking(move || tune_unit(&engine, &units, uid, &by, &ws, &unit, &ask)).await;
            done.unwrap_or_else(|_| {
                let reply = crate::act::failed();
                json(reply.status, reply.body)
            })
        }
        Route::Debug { ws, unit } => {
            let wrapper = if deleting {
                None
            } else {
                let Ok(ask) = serde_json::from_slice::<DebugBody>(body) else {
                    return bad("the body is not a wrapper: preset only");
                };
                match wrapper_named(&wrappers, &ask.preset) {
                    Some(w) => Some(w),
                    None => {
                        let known: Vec<String> = unitfile::PRESETS
                            .iter()
                            .map(|(id, _)| (*id).to_owned())
                            .chain(wrappers.iter().map(|w| w.id.clone()))
                            .collect();
                        let message = match unitfile::removed_preset_reason(&ask.preset) {
                            Some(reason) => format!("{reason}; there are {}", known.join(", ")),
                            None => format!("no such wrapper; there are {}", known.join(", ")),
                        };
                        return refusal(StatusCode::UNPROCESSABLE_ENTITY, "wrapper_unknown", &message);
                    }
                }
            };
            let request = Request::Debug { ws, unit, wrapper };
            let done = tokio::task::spawn_blocking(move || make(&engine, &units, uid, &by, &request)).await;
            done.unwrap_or_else(|_| {
                let reply = crate::act::failed();
                json(reply.status, reply.body)
            })
        }
        Route::Linger(login) => {
            let Ok(ask) = serde_json::from_slice::<LingerBody>(body) else {
                return bad("the body is not a lingering: enable only");
            };
            linger(engine, uid, &login, ask.enable).await
        }
        _ => unreachable!("routes without a body are served by serve"),
    }
}

/// The wrapper `id` names: one of the site's `debug_wrapper` entries, else a preset.
fn wrapper_named(site: &[Wrapper], id: &str) -> Option<Wrapper> {
    site.iter().find(|w| w.id == id).cloned().or_else(|| {
        unitfile::PRESETS
            .iter()
            .find(|(preset, _)| *preset == id)
            .map(|(preset, command)| Wrapper { id: (*preset).to_owned(), command: (*command).to_owned() })
    })
}

/// What the helper answered to `request` for `home`: its record, or the response and the journal's word for it.
fn ask(units: &Units, home: &Home, request: &Request) -> Result<Value, Box<(Response, String)>> {
    match spawn(&units.helper, home, request) {
        Ok(Answer::Ok(record)) => Ok(record),
        Ok(Answer::Problem { check, message }) => Err(Box::new(problem(&check, &message))),
        Err(cause) => {
            let reply = crate::act::failed();
            let cause = p_ermit::text::escape_clipped(&cause, 200).text;
            eprintln!("player: unit helper: login={} uid={}: {cause}", engine::field(&home.login), home.uid);
            Err(Box::new((json(reply.status, reply.body), format!("failed:{}", engine::field(&cause)))))
        }
    }
}

/// The account of `uid` as the engine names it, for the helper.
fn home_for(uid: u32, login: &str) -> Result<Home, String> {
    workspaces::home_of(uid)
        .map_err(|p| p.message)
        .and_then(|home| if home.login == login { Ok(home) } else { Err("the account's name changed".to_owned()) })
}

/// The request made as `uid`, and the journal line for an act.
pub(crate) fn make(
    engine: &Engine<person::System>,
    units: &Arc<Units>,
    uid: u32,
    by: &By,
    request: &Request,
) -> Response {
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused(r),
    };
    let act = act_of(request);
    if let Some((ws, unit, verb)) = &act
        && let Err(r) = may_manage(engine, uid, by)
    {
        journal(&login, uid, by, ws, unit, verb, &format!("refused:{}", r.as_str()));
        return refused(r);
    }
    let Some(_held) = units.take(uid) else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            "this account has requests of this kind running already",
        );
    };
    let outcome = match home_for(uid, &login) {
        Ok(home) => ask(units, &home, request),
        Err(why) => {
            let reply = crate::act::failed();
            eprintln!("player: unit helper: login={} uid={uid}: {}", engine::field(&login), engine::field(&why));
            Err(Box::new((json(reply.status, reply.body), format!("failed:{}", engine::field(&why)))))
        }
    };
    let (response, result) = match outcome {
        Ok(record) => (json(StatusCode::OK, record.to_string()), "done".to_owned()),
        Err(pair) => *pair,
    };
    if let Some((ws, unit, verb)) = &act {
        journal(&login, uid, by, ws, unit, verb, &result);
    }
    response
}

/// Whether `uid` may have its own units managed: by the CLI's rule, an administrator too; through the service, only a
/// member of `user_group`.
fn may_manage(engine: &Engine<person::System>, uid: u32, by: &By) -> Result<(), Refusal> {
    if by.call.is_some() {
        let login = engine.login_of(uid)?;
        return engine.person_uid(&login).map(drop);
    }
    engine.may_manage_units(uid).map(drop)
}

/// What the helper answers to a view `request` (not an act) for the account `uid`, as a record; or why not, in a word
/// of the journal's kind (`refused:user_manager`, `failed:...`). The page of units is made of these.
pub(crate) fn read(
    engine: &Engine<person::System>,
    units: &Arc<Units>,
    uid: u32,
    request: &Request,
) -> Result<Value, String> {
    let login = engine.login_of(uid).map_err(|r| format!("refused:{}", r.as_str()))?;
    let Some(_held) = units.take(uid) else { return Err("refused:busy".to_owned()) };
    let home = home_for(uid, &login).map_err(|why| format!("failed:{}", engine::field(&why)))?;
    ask(units, &home, request).map_err(|pair| pair.1)
}

/// The workspace, the unit and the word of the journal line, for a request that changes something.
fn act_of(request: &Request) -> Option<(String, String, String)> {
    match request {
        Request::Act { ws, unit, verb } => Some((ws.clone(), unit.clone(), verb.as_str().to_owned())),
        Request::Debug { ws, unit, wrapper } => {
            let verb = wrapper.as_ref().map_or_else(|| "debug-clear".to_owned(), |w| format!("debug-{}", w.id));
            Some((ws.clone(), unit.clone(), verb))
        }
        _ => None,
    }
}

fn journal(login: &str, uid: u32, by: &By, ws: &str, unit: &str, verb: &str, result: &str) {
    let call = by.call.as_deref().map_or_else(String::new, |c| format!(" call={}", engine::field(c)));
    eprintln!(
        "player: unit{call} login={} uid={uid} ws={} unit={} verb={} result={}",
        engine::field(login),
        engine::field(ws),
        engine::field(unit),
        engine::field(verb),
        result
    );
}

// The tuning of a unit.

/// The values a unit's tuning keys come to, as the kernel has them: what a thread carries, or is given.
struct Effective {
    cpus: CpuSet,
    policy: Policy,
    priority: u8,
    nice: i32,
}

/// A systemd CPU list (`0-3 6`, `0,1`) as a set.
fn systemd_cpus(list: &str) -> Option<CpuSet> {
    let joined: Vec<&str> = list.split(|c: char| c == ',' || c.is_whitespace()).filter(|t| !t.is_empty()).collect();
    CpuSet::parse_list(&joined.join(",")).ok().filter(|s| !s.is_empty())
}

/// What the file's keys come to: a key it does not set is systemd's default (all online CPUs, `other`, 0, 0).
fn effective(file: &FileTuning, online: &CpuSet) -> Result<Effective, String> {
    let cpus = match &file.affinity {
        Some(list) => systemd_cpus(list).ok_or_else(|| format!("CPUAffinity={list} is not a CPU list"))?,
        None => online.clone(),
    };
    let policy = match &file.policy {
        Some(word) => Policy::from_short(&word.to_ascii_lowercase())
            .filter(|p| matches!(p, Policy::Other | Policy::Fifo | Policy::Rr | Policy::Batch | Policy::Idle))
            .ok_or_else(|| format!("CPUSchedulingPolicy={word} is not one this build reads"))?,
        None => Policy::Other,
    };
    // systemd gives a realtime unit at least priority 1, and no other policy any.
    let priority = if matches!(policy, Policy::Fifo | Policy::Rr) { file.priority.unwrap_or(1).max(1) } else { 0 };
    Ok(Effective { cpus, policy, priority, nice: file.nice.unwrap_or(0) })
}

/// The keys of the file after the tuning `ask` is applied to `file`, or why `ask` is no tuning.
fn merged(file: &FileTuning, ask: &changes::Tuning) -> Result<FileTuning, String> {
    let mut to = file.clone();
    if let Some(list) = &ask.affinity {
        let set = CpuSet::parse_list(list).map_err(|_| "affinity is not a CPU list")?;
        if set.is_empty() {
            return Err("affinity is not a CPU list".into());
        }
        if file.affinity.as_deref().and_then(systemd_cpus) != Some(set.clone()) {
            to.affinity = Some(set.to_string());
        }
    }
    if ask.policy.is_some() || ask.priority.is_some() {
        let policy = match ask.policy.as_deref() {
            Some(word) => Policy::from_short(word).filter(|p| matches!(p, Policy::Other | Policy::Fifo | Policy::Rr)),
            None => match file.policy.as_deref() {
                None => Some(Policy::Other),
                Some(word) => Policy::from_short(&word.to_ascii_lowercase())
                    .filter(|p| matches!(p, Policy::Other | Policy::Fifo | Policy::Rr)),
            },
        }
        .ok_or("policy is other, fifo or rr")?;
        if policy == Policy::Other {
            if ask.priority.is_some() {
                return Err("a priority is for fifo and rr; other has none".into());
            }
            if file.policy.as_deref().is_some_and(|w| w != "other") || ask.policy.is_some() {
                to.policy = Some("other".into());
            }
            to.priority = None;
        } else {
            let priority = ask.priority.or(file.priority).ok_or("a realtime policy needs a priority")?;
            if !(1..=99).contains(&priority) {
                return Err("the priority of fifo and rr is 1 to 99".into());
            }
            to.policy = Some(policy.short());
            to.priority = Some(priority);
        }
    }
    if let Some(nice) = ask.nice {
        if !(-20..=19).contains(&nice) {
            return Err("nice is -20 to 19".into());
        }
        to.nice = Some(nice);
    }
    Ok(to)
}

/// What of the change from `prev` to `next` a thread that is as `facts` takes: each knob it still has as the file had
/// it, and only those. Nothing where it carries none.
fn for_thread(prev: &Effective, next: &Effective, facts: &task::ThreadFacts) -> changes::Tuning {
    let mut tuning = changes::Tuning::default();
    if next.cpus != prev.cpus && facts.cpus == prev.cpus {
        tuning.affinity = Some(next.cpus.to_string());
    }
    let now = (facts.scheduling.policy, facts.scheduling.rt_priority);
    if (next.policy, next.priority) != (prev.policy, prev.priority) && now == (prev.policy, prev.priority) {
        tuning.policy = Some(next.policy.short());
        tuning.priority = matches!(next.policy, Policy::Fifo | Policy::Rr).then_some(next.priority);
    }
    if next.nice != prev.nice && facts.scheduling.nice == prev.nice {
        tuning.nice = Some(next.nice);
    }
    tuning
}

/// The most threads of one unit that one tuning goes over.
const MAX_UNIT_THREADS: usize = 4096;

/// The threads of the processes in a unit's cgroup, as `(tgid, tid)`. The cgroup is what the person's own manager said,
/// so it is taken only where it is below that person's manager.
fn unit_threads(root: &Root, cgroup: &str, uid: u32) -> Result<Vec<(i32, i32)>, String> {
    let below = format!("/user.slice/user-{uid}.slice/user@{uid}.service/");
    let clean = cgroup.len() <= 512
        && cgroup.starts_with(&below)
        && cgroup.split('/').skip(1).all(|part| !part.is_empty() && part != "." && part != "..");
    if !clean {
        return Err("the manager named a cgroup that is not below the person's own manager".into());
    }
    let procs = root.sys.join("fs/cgroup").join(cgroup.trim_start_matches('/')).join("cgroup.procs");
    let text = std::fs::read_to_string(&procs).map_err(|e| format!("{}: {}", procs.display(), e.kind()))?;
    let mut threads = Vec::new();
    for tgid in text.lines().filter_map(|l| l.trim().parse::<i32>().ok()) {
        // A process that ended since is no thread to tune.
        let Ok(tasks) = std::fs::read_dir(root.proc.join(tgid.to_string()).join("task")) else { continue };
        for tid in tasks.filter_map(Result::ok).filter_map(|e| e.file_name().to_str()?.parse::<i32>().ok()) {
            if threads.len() >= MAX_UNIT_THREADS {
                return Err(format!("the unit has more than {MAX_UNIT_THREADS} threads"));
            }
            threads.push((tgid, tid));
        }
    }
    threads.sort_unstable();
    Ok(threads)
}

/// `POST /api/units/<ws>/<unit>/tuning`: gate, then [`tuned`], then the journal line.
fn tune_unit(
    engine: &Engine<person::System>,
    units: &Arc<Units>,
    uid: u32,
    by: &By,
    ws: &str,
    unit: &str,
    ask: &changes::Tuning,
) -> Response {
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused(r),
    };
    if let Err(r) = may_manage(engine, uid, by) {
        journal(&login, uid, by, ws, unit, "tune", &format!("refused:{}", r.as_str()));
        return refused(r);
    }
    let Some(_held) = units.take(uid) else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            "this account has requests of this kind running already",
        );
    };
    let (response, result) = tuned(engine, units, uid, by, &login, ws, unit, ask);
    journal(&login, uid, by, ws, unit, "tune", &result);
    response
}

/// What the helper answers to `TuneRead`.
#[derive(serde::Deserialize)]
struct Reading {
    file: FileTuning,
    cgroup: Option<String>,
}

#[allow(clippy::too_many_arguments)]
fn tuned(
    engine: &Engine<person::System>,
    units: &Arc<Units>,
    uid: u32,
    by: &By,
    login: &str,
    ws: &str,
    unit: &str,
    ask_for: &changes::Tuning,
) -> (Response, String) {
    let failed = |why: &str| {
        let reply = crate::act::failed();
        eprintln!("player: unit tuning: login={} uid={uid}: {}", engine::field(login), engine::field(why));
        (json(reply.status, reply.body), format!("failed:{}", engine::field(why)))
    };
    let home = match home_for(uid, login) {
        Ok(home) => home,
        Err(why) => return failed(&why),
    };
    let read = match ask(units, &home, &Request::TuneRead { ws: ws.to_owned(), unit: unit.to_owned() }) {
        Ok(record) => match serde_json::from_value::<Reading>(record) {
            Ok(read) => read,
            Err(_) => return failed("the helper's answer is not a reading of the unit"),
        },
        Err(pair) => return *pair,
    };
    let to = match merged(&read.file, ask_for) {
        Ok(to) => to,
        Err(why) => return (bad(&why), "refused:malformed".into()),
    };
    let root = engine.root();
    let online = p_roc::cpus::online(root).unwrap_or_default();
    let (prev, next) = match (effective(&read.file, &online), effective(&to, &online)) {
        (Ok(prev), Ok(next)) => (prev, next),
        (Err(why), _) | (_, Err(why)) => return problem("unit_file_value", &why),
    };
    // The threads first: where a rule refuses one, the file is as it was.
    let mut applied: Vec<Value> = Vec::new();
    let mut threads = 0_usize;
    if to != read.file
        && let Some(cgroup) = &read.cgroup
    {
        let list = match unit_threads(root, cgroup, uid) {
            Ok(list) => list,
            Err(why) => return failed(&why),
        };
        for (tgid, tid) in list {
            let Ok(facts) = task::read_thread_facts(root, tgid, tid) else { continue };
            let tuning = for_thread(&prev, &next, &facts);
            if tuning.affinity.is_none() && tuning.policy.is_none() && tuning.nice.is_none() {
                continue;
            }
            threads += 1;
            let reply = changes::tune_facts(engine, uid, &facts, &tuning, by.call.is_some());
            let Ok(mut body) = serde_json::from_str::<Value>(&reply.body) else { return failed("an act's answer") };
            if reply.status == StatusCode::OK {
                applied.extend(body["changes"].as_array().cloned().unwrap_or_default());
                continue;
            }
            applied.extend(body["applied"].as_array().cloned().unwrap_or_default());
            let check = body["error"]["check"].as_str().unwrap_or("failed").to_owned();
            if !applied.is_empty() {
                body["applied"] = applied.into();
            }
            body["error"]["message"] = format!(
                "thread {tid} of {unit}: {}; the unit's file is as it was",
                body["error"]["message"].as_str().unwrap_or_default()
            )
            .into();
            return (json(reply.status, body.to_string()), format!("refused:{check}"));
        }
    }
    let mut written = json!({ "file": to, "reloaded": false });
    if to != read.file {
        let request =
            Request::TuneWrite { ws: ws.to_owned(), unit: unit.to_owned(), from: read.file.clone(), to: to.clone() };
        written = match ask(units, &home, &request) {
            Ok(record) => record,
            Err(pair) => {
                let (response, result) = *pair;
                // What was done to threads is in the engine's record and can be undone.
                if !applied.is_empty() {
                    eprintln!(
                        "player: unit tuning: login={} uid={uid}: the file was not written after {} acts",
                        engine::field(login),
                        applied.len()
                    );
                }
                return (response, result);
            }
        };
    }
    let body = json!({
        "schema_version": SCHEMA_VERSION, "result": "done", "workspace": ws, "unit": unit,
        "file": { "before": read.file, "after": to, "path": written["path"], "written": to != read.file,
                  "reloaded": written["reloaded"] },
        "running": read.cgroup.is_some(), "threads": threads, "changes": applied,
    });
    (json(StatusCode::OK, body.to_string()), "done".into())
}

// Lingering.

fn linger_line(uid: u32, who: &str, target: &str, to: &str, enable: bool, result: &str) {
    eprintln!(
        "player: linger login={} uid={uid} target={} target_uid={to} enable={} result={result}",
        engine::field(who),
        engine::field(target),
        u8::from(enable)
    );
}

/// Who asks and whom it is for: the asker's login and the target's uid, or the answer that refuses. Account lookups,
/// which a slow directory makes slow: run in `spawn_blocking`.
fn linger_parties(
    engine: &Engine<person::System>,
    uid: u32,
    target: &str,
    enable: bool,
) -> Result<(String, u32), Box<Response>> {
    let line = |who: &str, to: &str, result: &str| linger_line(uid, who, target, to, enable, result);
    let login = engine.login_of(uid).map_err(|r| Box::new(refused(r)))?;
    match engine.is_admin(uid) {
        Ok(true) => {}
        Ok(false) => {
            line(&login, "-", "refused:not_admin");
            return Err(Box::new(refused(Refusal::NotAdmin)));
        }
        Err(r) => return Err(Box::new(refused(r))),
    }
    match p_ermit::peer::account_id(target) {
        Ok(Some(id)) => Ok((login, id)),
        Ok(None) => {
            line(&login, "-", "refused:person_unknown");
            Err(Box::new(refused(Refusal::PersonUnknown)))
        }
        Err(_) => Err(Box::new(refused(Refusal::AccountDatabaseUnavailable))),
    }
}

/// `POST /api/users/<login>/linger`: an administrator's act, made by logind.
async fn linger(engine: Arc<Engine<person::System>>, uid: u32, target: &str, enable: bool) -> Response {
    let owned = target.to_owned();
    let parties = tokio::task::spawn_blocking(move || linger_parties(&engine, uid, &owned, enable)).await;
    let (login, target_uid) = match parties {
        Ok(Ok(parties)) => parties,
        Ok(Err(response)) => return *response,
        Err(_) => {
            let reply = crate::act::failed();
            return json(reply.status, reply.body);
        }
    };
    let asked = tokio::time::timeout(JOB_WAIT, async {
        let connection = Connection::system().await?;
        LoginProxy::new(&connection).await?.set_user_linger(target_uid, enable, false).await
    })
    .await;
    let (response, result) = match asked {
        Ok(Ok(())) => {
            let owned = target.to_owned();
            let on = tokio::task::spawn_blocking(move || lingering(&owned)).await.unwrap_or(false);
            let body = json!({ "schema_version": SCHEMA_VERSION, "result": "done", "login": target, "uid": target_uid,
                               "lingering": on });
            (json(StatusCode::OK, body.to_string()), "done".to_owned())
        }
        Ok(Err(e)) => {
            let said = manager_said(&e);
            let check =
                if said.message.contains("AccessDenied") || said.message.contains("InteractiveAuthorizationRequired") {
                    "logind_refused"
                } else {
                    "logind"
                };
            problem(check, &said.message)
        }
        Err(_) => problem("logind", "logind did not answer in time"),
    };
    linger_line(uid, &login, target, &target_uid.to_string(), enable, &result);
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The answer of the daemon to a unit act, `job_pending` included, comes before its caller gives up: a job is given
    /// up at `JOB_WAIT`, a helper that does not end at `HELPER_TIMEOUT`, and the caller waits longer than both.
    #[test]
    fn a_unit_acts_answer_reaches_its_caller() {
        assert!(JOB_WAIT < HELPER_TIMEOUT, "the helper is given time to report a job that is given up");
        assert!(
            HELPER_TIMEOUT + Duration::from_secs(5) <= ACT_TIMEOUT,
            "the caller outlasts the helper and the daemon's work"
        );
        assert!(ACT_TIMEOUT > JOB_WAIT, "the logind wait of linger is answered too");
    }
}
