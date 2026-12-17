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
//! ```
//!
//! The acts are changes: S1 A applies as for `crate::changes` (a connection that passed a file descriptor with its
//! first message, no `Origin`), and the caller must be a member of `user_group` or an administrator. The person is the
//! caller, and only the caller's own workspaces are served. The views need neither.
//!
//! A unit is linked into the user's manager (`LinkUnitFiles`) by `start`, `restart` and `enable`, so the workspace
//! stays the source. Its record says `link`: `enabled`, `disabled` (also: not linked at all), or `conflict` (a file of
//! that name that is not the workspace's is in use). `force-enable` replaces a conflicting link, never a file.
//!
//! One line goes to the daemon's stderr for each act, as the engine writes one for a change:
//!
//! ```text
//! player: unit login=<l> uid=<u> ws=<w> unit=<n> verb=<v> result=done|refused:<check>|failed:<cause>
//! ```

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use axum::extract::Request as HttpRequest;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use futures_util::StreamExt;
use p_ermit::spawn::StdioOnly;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use zbus::proxy::CacheProperties;
use zbus::{Connection, OwnedObjectPath, connection, proxy};

use crate::authz::Refusal;
use crate::engine::{self, Engine};
use crate::person;
use crate::server::{AppState, Caller, Passed, json, refusal};
use crate::view::SCHEMA_VERSION;
use crate::workspaces::{self, Home, Problem, Workspace};

/// How long the helper waits for systemd to finish a job.
const JOB_WAIT: Duration = Duration::from_secs(30);

/// How long the daemon lets a helper run before it kills it.
const HELPER_TIMEOUT: Duration = Duration::from_secs(45);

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
            let workspace = workspace_of(&all, &ws)?;
            let dir = workspaces::units_dir(workspace, &host);
            let files = workspaces::unit_files(&dir)?;
            let (name, file) = files.into_iter().find(|(n, _)| *n == unit).ok_or_else(|| {
                Problem::new(
                    "no_such_unit",
                    format!("{} has no unit {}", workspace.name, p_ermit::text::escape_clipped(&unit, 64).text),
                )
            })?;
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
    }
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

/// A route of this module.
pub(crate) enum Route {
    Workspaces,
    Units(String),
    Act { ws: String, unit: String, verb: Verb },
}

/// The route `path` names, if it is one of these. Other paths below `/api/units/` are not built.
pub(crate) fn route(path: &str) -> Option<Route> {
    if path == "/api/workspaces" {
        return Some(Route::Workspaces);
    }
    let rest = path.strip_prefix("/api/units/")?;
    let parts: Vec<&str> = rest.split('/').collect();
    match parts.as_slice() {
        [ws] if workspaces::valid_name(ws) => Some(Route::Units((*ws).to_owned())),
        [ws, unit, verb] if workspaces::valid_name(ws) && workspaces::valid_unit(unit) => {
            Some(Route::Act { ws: (*ws).to_owned(), unit: (*unit).to_owned(), verb: Verb::parse(verb)? })
        }
        _ => None,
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
        .stdio_only();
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
    let (send, receive) = mpsc::channel();
    let mut out = child.stdout.take();
    let mut err = child.stderr.take();
    std::thread::spawn(move || {
        let mut answer = Vec::new();
        if let Some(out) = out.as_mut() {
            let _ = out.take(MAX_ANSWER_BYTES + 1).read_to_end(&mut answer);
        }
        let mut why = Vec::new();
        if let Some(err) = err.as_mut() {
            let _ = err.take(512).read_to_end(&mut why);
        }
        let status = child.wait();
        let _ = send.send((answer, why, status));
    });
    let Ok((answer, why, status)) = receive.recv_timeout(HELPER_TIMEOUT) else {
        // SAFETY: `kill` on the pid of this process's own child, which the waiting thread has not reaped.
        unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
        return Err(format!("the helper took more than {} s and was ended", HELPER_TIMEOUT.as_secs()));
    };
    let ended_well = status.as_ref().is_ok_and(std::process::ExitStatus::success);
    if !ended_well || answer.len() as u64 > MAX_ANSWER_BYTES {
        let why = String::from_utf8_lossy(&why);
        return Err(format!(
            "the helper failed ({}): {}",
            status.map_or_else(|e| e.to_string(), |s| s.to_string()),
            why.trim()
        ));
    }
    serde_json::from_slice(&answer).map_err(|_| "the helper's answer is not one".to_owned())
}

fn problem_status(check: &str) -> StatusCode {
    if check == "user_manager" { StatusCode::SERVICE_UNAVAILABLE } else { StatusCode::UNPROCESSABLE_ENTITY }
}

fn refused(r: Refusal) -> Response {
    let reply = crate::act::refused(r, "refused before acting; nothing changed");
    json(reply.status, reply.body)
}

/// The route served, or the answer that refuses it.
pub(crate) async fn serve(state: Arc<AppState>, route: Route, req: HttpRequest) -> Response {
    let Some(&Caller::Local { uid, .. }) = req.extensions().get::<Caller>() else {
        return refusal(StatusCode::FORBIDDEN, "identity", "this listener has no identity and serves no unit route");
    };
    let (Some(engine), Some(units)) = (state.changes.clone(), state.units.clone()) else {
        return refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built");
    };
    let acts = matches!(route, Route::Act { .. });
    let wanted = if acts { Method::POST } else { Method::GET };
    if req.method() != wanted {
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
    let request = match &route {
        Route::Workspaces => Request::Workspaces,
        Route::Units(ws) => Request::Units { ws: ws.clone() },
        Route::Act { ws, unit, verb } => Request::Act { ws: ws.clone(), unit: unit.clone(), verb: *verb },
    };
    let done = tokio::task::spawn_blocking(move || make(&engine, &units, uid, &request)).await;
    done.unwrap_or_else(|_| {
        let reply = crate::act::failed();
        json(reply.status, reply.body)
    })
}

/// The request made as `uid`, and the journal line for an act.
fn make(engine: &Engine<person::System>, units: &Arc<Units>, uid: u32, request: &Request) -> Response {
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused(r),
    };
    let act = matches!(request, Request::Act { .. });
    if act && let Err(r) = engine.may_manage_units(uid) {
        journal(&login, uid, request, &format!("refused:{}", r.as_str()));
        return refused(r);
    }
    let Some(_held) = units.take(uid) else {
        return refusal(
            StatusCode::SERVICE_UNAVAILABLE,
            "busy",
            "this account has requests of this kind running already",
        );
    };
    let outcome = workspaces::home_of(uid)
        .map_err(|p| p.message)
        .and_then(|home| if home.login == login { Ok(home) } else { Err("the account's name changed".to_owned()) })
        .and_then(|home| spawn(&units.helper, &home, request));
    let (response, result) = match outcome {
        Ok(Answer::Ok(record)) => (json(StatusCode::OK, record.to_string()), "done".to_owned()),
        Ok(Answer::Problem { check, message }) => {
            let ok_check = check.len() <= 32 && check.bytes().all(|b| b.is_ascii_lowercase() || b == b'_');
            let check = if ok_check { check } else { "failed".to_owned() };
            let message = p_ermit::text::escape_clipped(&message, 600).text;
            (refusal(problem_status(&check), &check, &message), format!("refused:{check}"))
        }
        Err(cause) => {
            let reply = crate::act::failed();
            let cause = p_ermit::text::escape_clipped(&cause, 200).text;
            eprintln!("player: unit helper: login={} uid={uid}: {cause}", engine::field(&login));
            (json(reply.status, reply.body), format!("failed:{}", engine::field(&cause)))
        }
    };
    if act {
        journal(&login, uid, request, &result);
    }
    response
}

fn journal(login: &str, uid: u32, request: &Request, result: &str) {
    if let Request::Act { ws, unit, verb } = request {
        eprintln!(
            "player: unit login={} uid={uid} ws={} unit={} verb={} result={}",
            engine::field(login),
            engine::field(ws),
            engine::field(unit),
            verb.as_str(),
            result
        );
    }
}
