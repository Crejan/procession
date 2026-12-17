//! The command line (SPEC 11.3): `clap` definitions, times and durations, a request for [`crate::api::execute`], and
//! the text and JSON of its answer.
//!
//! **Direct mode (interim).** The SPEC has the command line talk to the server's Unix socket or HTTP API; neither
//! exists yet. For now `place` opens the database itself, as the running account: the person is the process's uid
//! (passwd name, NSS groups, root an administrator) and nothing on the command line can name another. The database file
//! is mode 0600 for the server's account, so only that account and root can use this mode. When the API exists the same
//! commands go through it with the same [`crate::api::Request`]s.
//!
//! Exit codes: 0 done, 1 refused or failed (the reason on standard error, or the error record on standard output with
//! `--format json`), 2 usage, 3 `busy` found something reserved, 4 `busy` could not reach the server.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::tz::TimeZone;
use jiff::{Timestamp, civil};
use p_ermit::text;
use serde_json::Value;

use p_lace_adapter::ResultKind;

use crate::acts::AdapterPanel;
use crate::adapters::{Adapters, STATUS_WAIT};
use crate::api::{
    ApiError, ListFilter, Reply, Request, ReservationRecord, ResourcePatch, ResourceRecord, StateFilter, Which, execute,
};
use crate::client::{Client, ClientError};
use crate::config::{Config, DEFAULT_PATH, Dur};
use crate::host::{NoticeHolder, holder_line};
use crate::hostcmd::{self, HostEnv};
use crate::identity::{SystemAccounts, socket_actor};
use crate::import::{MAX_IMPORT_BYTES, parse as parse_import};
use crate::model::{Actor, ResourceDef, Surface, SyncState};
use crate::ops::Core;
use crate::sqlite::SqliteStore;
use crate::token::Scope;

/// How the answer is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Format {
    /// For a person.
    Text,
    /// One JSON record per answer, with `schema_version`.
    Json,
}

/// `place`.
#[derive(Debug, Parser)]
#[command(name = "place", version, about = "Resources and who holds them")]
pub struct Cli {
    /// Settings file (default `/etc/p-lace.toml`; a missing file is the defaults).
    #[arg(long, global = true, value_name = "FILE")]
    pub config: Option<PathBuf>,
    /// The server's socket (default: `server.socket` of the settings).
    #[arg(long, global = true, value_name = "FILE", conflicts_with = "direct")]
    pub socket: Option<PathBuf>,
    /// Open the database yourself instead of asking the server: for the server's account and root only (the file is mode 0600).
    #[arg(long, global = true)]
    pub direct: bool,
    /// The database file for `--direct` (default: `server.database` of the settings).
    #[arg(long, global = true, value_name = "FILE", requires = "direct")]
    pub database: Option<PathBuf>,
    /// How to write the answer.
    #[arg(long, global = true, value_enum, default_value_t = Format::Text)]
    pub format: Format,
    /// What to do.
    #[command(subcommand)]
    pub command: Command,
}

/// When a reservation ends.
#[derive(Debug, Args, Default)]
pub struct Ending {
    /// At this time: `18:00` (today, or tomorrow if past), `2026-11-20T09:00` (local), or with an offset or `Z`.
    #[arg(long, value_name = "TIME", conflicts_with = "duration")]
    pub until: Option<String>,
    /// After this long: `90m`, `3h`, `2d`.
    #[arg(long = "for", value_name = "DURATION")]
    pub duration: Option<String>,
}

/// Whose reservation is meant, when it is not the caller's.
#[derive(Debug, Args)]
pub struct Whose {
    /// An administrator acting on this person's reservation.
    #[arg(long, value_name = "LOGIN")]
    pub holder: Option<String>,
}

/// The commands.
#[derive(Debug, Subcommand)]
pub enum Command {
    /// List resources (retired ones are hidden).
    List {
        /// Only this kind.
        #[arg(long)]
        kind: Option<String>,
        /// Only resources with this label (repeatable).
        #[arg(long = "label", value_name = "K=V", value_parser = key_value)]
        labels: Vec<(String, String)>,
        /// Only free ones.
        #[arg(long, conflicts_with_all = ["mine", "held", "retired"])]
        free: bool,
        /// Only those I hold.
        #[arg(long, conflicts_with_all = ["held", "retired"])]
        mine: bool,
        /// Only held ones.
        #[arg(long, conflicts_with = "retired")]
        held: bool,
        /// Only retired ones.
        #[arg(long)]
        retired: bool,
    },
    /// Show one resource, who holds it and its history.
    Show {
        /// The resource.
        id: String,
        /// How many events of its history.
        #[arg(long, default_value_t = 10)]
        history: usize,
    },
    /// Who holds a resource.
    Who {
        /// The resource.
        id: String,
    },
    /// Reserve a resource (on a host with a `[host]` configuration: this host, through `sudo place host claim`).
    Reserve {
        /// The resource (on a host: this host by default).
        id: Option<String>,
        /// What you do with it.
        #[arg(long, default_value = "")]
        purpose: String,
        #[command(flatten)]
        ending: Ending,
    },
    /// Set, move or remove the end of a reservation.
    Extend {
        /// The resource.
        id: String,
        #[command(flatten)]
        ending: Ending,
        /// Remove the end.
        #[arg(long = "open-ended", conflicts_with_all = ["until", "duration"])]
        open_ended: bool,
        #[command(flatten)]
        whose: Whose,
    },
    /// Release a reservation (someone else's: administrators; on a host: this host's, through `sudo place host unclaim`).
    Release {
        /// The resource (on a host: this host by default).
        id: Option<String>,
        #[command(flatten)]
        whose: Whose,
    },
    /// Share a reservation with persons the server has seen.
    Share {
        /// The resource.
        id: String,
        /// With whom.
        #[arg(required = true)]
        logins: Vec<String>,
        #[command(flatten)]
        whose: Whose,
    },
    /// Stop sharing.
    Unshare {
        /// The resource.
        id: String,
        /// With whom.
        #[arg(required = true)]
        logins: Vec<String>,
        #[command(flatten)]
        whose: Whose,
    },
    /// Make another person the holder.
    #[command(name = "hand-over")]
    HandOver {
        /// The resource.
        id: String,
        /// To whom.
        login: String,
        #[command(flatten)]
        whose: Whose,
    },
    /// Make a reservation for a person who is holding the resource without one (administrators).
    Adopt {
        /// The resource.
        id: String,
        /// The holder.
        login: String,
        /// What they do with it.
        #[arg(long, default_value = "")]
        purpose: String,
        #[command(flatten)]
        ending: Ending,
    },
    /// Edit the note of a resource.
    Note {
        /// The resource.
        id: String,
        /// The note (empty removes it).
        text: String,
    },
    /// Is it reserved? Exit 0 free, 3 reserved, 4 unknown (the server cannot be reached).
    Busy {
        /// The resources.
        ids: Vec<String>,
        /// Also those with this label (repeatable).
        #[arg(long = "label", value_name = "K=V", value_parser = key_value)]
        labels: Vec<(String, String)>,
    },
    /// Import a resource file from provisioning.
    Import {
        /// The file.
        file: PathBuf,
        /// Print the difference and apply nothing.
        #[arg(long)]
        check: bool,
    },
    /// Run an action an adapter offers on a resource.
    Act {
        /// The resource.
        id: String,
        /// The capability.
        capability: String,
        /// The action (quoted if it has spaces).
        action: String,
        /// A parameter (repeatable), typed as the action's schema says.
        #[arg(long = "param", value_name = "K=V", value_parser = key_value)]
        params: Vec<(String, String)>,
    },
    /// Resources of source `ui` (administrators).
    Resource {
        /// What to do.
        #[command(subcommand)]
        command: ResourceCommand,
    },
    /// Tokens for scripts, hosts and yourself.
    Token {
        /// What to do.
        #[command(subcommand)]
        command: TokenCommand,
    },
    /// What runs on a host that has the notice capability: sync, claim, notice, gate, busy, install.
    Host {
        /// What to do.
        #[command(subcommand)]
        command: HostCommand,
        /// Where the copy of the reservation lives (default `/run/place`).
        #[arg(long, global = true, hide = true, value_name = "DIR")]
        state_dir: Option<PathBuf>,
    },
    /// Run the server: the local socket, the HTTP API on `server.listen` (empty: off) and the sweep.
    Serve,
    /// Who the server thinks you are.
    Me,
}

/// `place host ...`
#[derive(Debug, Subcommand)]
pub enum HostCommand {
    /// Keep the copy of this host's reservation (a service).
    Sync {
        /// Poll once and exit.
        #[arg(long)]
        once: bool,
    },
    /// Reserve this host for the person who ran `sudo` (a helper, not for people to call directly).
    Claim {
        /// The resource (default: this host's).
        id: Option<String>,
        /// What you do with it.
        #[arg(long, default_value = "")]
        purpose: String,
        #[command(flatten)]
        ending: Ending,
    },
    /// Release this host for the person who ran `sudo`.
    Unclaim {
        /// The resource (default: this host's).
        id: Option<String>,
    },
    /// Print who holds this host, for a login (PAM and the desktop).
    Notice {
        /// Show a desktop notification instead.
        #[arg(long)]
        desktop: bool,
    },
    /// The account-phase check: exit 1 to refuse a login while the host is reserved and enforced.
    Gate,
    /// Is this host reserved, from the local copy? Exit 0 free, 3 reserved, 4 unknown.
    Busy {
        /// Treat "unknown" as free.
        #[arg(long = "fail-open")]
        fail_open: bool,
    },
    /// Write the PAM lines, the autostart file, the unit and the tmpfiles line.
    ///
    /// Run `place host uninstall` before the program is removed or replaced by a file that cannot run: while the PAM
    /// lines stand without it, every login on the gated services is refused, root included.
    Install {
        /// Under this directory instead of `/` (for tests and images).
        #[arg(long, default_value = "/")]
        root: PathBuf,
        /// The program the lines name.
        #[arg(long, default_value = hostcmd::DEFAULT_BINARY)]
        binary: String,
    },
    /// Remove exactly what `install` wrote.
    Uninstall {
        /// Under this directory instead of `/`.
        #[arg(long, default_value = "/")]
        root: PathBuf,
    },
}

/// `place token ...`
#[derive(Debug, Subcommand)]
pub enum TokenCommand {
    /// Make a token; its secret is shown once.
    #[command(group(clap::ArgGroup::new("scope").required(true).args(["read", "host", "person"])))]
    Create {
        /// A token that may read everything (administrators).
        #[arg(long)]
        read: bool,
        /// A token for one host, to read its notice and reserve for its users (administrators).
        #[arg(long, value_name = "RESOURCE")]
        host: Option<String>,
        /// A token for yourself.
        #[arg(long)]
        person: bool,
        #[command(flatten)]
        ending: Ending,
    },
    /// List tokens.
    List,
    /// Revoke a token.
    Revoke {
        /// Its id, from `list`.
        id: String,
    },
}

/// The members a resource is defined by on the command line.
#[derive(Debug, Args, Default)]
pub struct Members {
    /// Kind.
    #[arg(long)]
    pub kind: Option<String>,
    /// Display name.
    #[arg(long)]
    pub name: Option<String>,
    /// A label (repeatable).
    #[arg(long = "label", value_name = "K=V", value_parser = key_value)]
    pub labels: Vec<(String, String)>,
    /// A group that may reserve (repeatable; replaces the list).
    #[arg(long = "reserve-group", value_name = "GROUP")]
    pub reserve_groups: Vec<String>,
    /// A group that administers (repeatable; replaces the list).
    #[arg(long = "admin-group", value_name = "GROUP")]
    pub admin_groups: Vec<String>,
    /// How many may hold it at once.
    #[arg(long)]
    pub capacity: Option<u32>,
    /// A capability with its settings as JSON, `notice='{"mode":"warn"}'` (repeatable).
    #[arg(long = "capability", value_name = "NAME=JSON", value_parser = capability)]
    pub capabilities: Vec<(String, Value)>,
}

/// `place resource ...`
#[derive(Debug, Subcommand)]
pub enum ResourceCommand {
    /// Create a resource.
    Add {
        /// Its id.
        id: String,
        #[command(flatten)]
        members: Members,
        /// The whole definition as a JSON file (instead of the members).
        #[arg(long, value_name = "FILE")]
        json: Option<PathBuf>,
    },
    /// Change some members of a resource, or replace its definition.
    Edit {
        /// Its id.
        id: String,
        #[command(flatten)]
        members: Members,
        /// Remove this label (repeatable).
        #[arg(long = "unlabel", value_name = "KEY")]
        unlabel: Vec<String>,
        /// Remove this capability (repeatable).
        #[arg(long = "remove-capability", value_name = "NAME")]
        remove_capability: Vec<String>,
        /// The whole definition as a JSON file (instead of the members).
        #[arg(long, value_name = "FILE")]
        json: Option<PathBuf>,
    },
    /// Retire a resource (it keeps its reservations and takes no new one).
    Retire {
        /// Its id.
        id: String,
        /// Bring it back.
        #[arg(long)]
        undo: bool,
    },
}

fn key_value(s: &str) -> Result<(String, String), String> {
    s.split_once('=')
        .filter(|(k, _)| !k.is_empty())
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .ok_or_else(|| "expected KEY=VALUE".to_owned())
}

fn capability(s: &str) -> Result<(String, Value), String> {
    let (name, json) = s.split_once('=').filter(|(k, _)| !k.is_empty()).ok_or("expected NAME=JSON")?;
    let value = p_ermit::json::parse(json).map_err(|_| "the settings are not valid JSON".to_owned())?;
    if value.is_object() { Ok((name.to_owned(), value)) } else { Err("the settings are not a JSON object".to_owned()) }
}

// --- times ------------------------------------------------------------------------------------------------------

const TIME_HELP: &str = "use 18:00, 2026-11-20T09:00, or a time with an offset or Z";

/// A moment: `18:00` (today in `tz`, tomorrow if that has passed), `2026-11-20T09:00[:SS]` in `tz`, or an RFC 3339 time
/// with an offset or `Z`. A duration is not a moment (`--for` takes those).
///
/// # Errors
/// What is expected, never the text given.
pub fn parse_until(s: &str, now: Timestamp, tz: &TimeZone) -> Result<Timestamp, String> {
    let bad = || format!("not a time: {TIME_HELP}");
    if let Some((h, m)) = s.split_once(':').filter(|_| !s.contains(['T', '-', '+', 'Z'])) {
        let digits = |x: &str| !x.is_empty() && x.len() <= 2 && x.bytes().all(|b| b.is_ascii_digit());
        if !(digits(h) && digits(m)) {
            return Err(bad());
        }
        let (h, m): (i8, i8) = (h.parse().map_err(|_| bad())?, m.parse().map_err(|_| bad())?);
        let clock = civil::Time::new(h, m, 0, 0).map_err(|_| bad())?; // jiff's `Date::at` panics on 25:00
        let today = now.to_zoned(tz.clone()).date();
        let at = |d: civil::Date| d.to_datetime(clock).to_zoned(tz.clone()).map(|z| z.timestamp()).map_err(|_| bad());
        let first = at(today)?;
        return if first > now { Ok(first) } else { at(today.tomorrow().map_err(|_| bad())?) };
    }
    // With an offset or `Z` first: the civil parser would take the clock reading and drop the offset.
    if let Ok(t) = s.parse::<Timestamp>() {
        return Ok(t);
    }
    s.parse::<civil::DateTime>().map_err(|_| bad())?.to_zoned(tz.clone()).map(|z| z.timestamp()).map_err(|_| bad())
}

/// `now` plus a duration `<digits>` and one of `s`, `m`, `h`, `d`.
///
/// # Errors
/// What is expected, never the text given.
pub fn parse_for(s: &str, now: Timestamp) -> Result<Timestamp, String> {
    let d = Dur::try_from(s.to_owned()).map_err(|_| "not a duration: use 90m, 3h or 2d".to_owned())?;
    now.checked_add(d.0).map_err(|_| "the duration is out of range".to_owned())
}

fn ending(e: &Ending, now: Timestamp, tz: &TimeZone) -> Result<Option<Timestamp>, String> {
    match (&e.until, &e.duration) {
        (Some(u), _) => parse_until(u, now, tz).map(Some),
        (None, Some(f)) => parse_for(f, now).map(Some),
        (None, None) => Ok(None),
    }
}

// --- the environment ---------------------------------------------------------------------------------------------

/// Where the answer's identity and clock come from. The program uses [`Env::process`]; tests fix them.
#[derive(Debug, Clone)]
pub struct Env {
    /// Now.
    pub now: Timestamp,
    /// The zone of `18:00` and `2026-11-20T09:00`.
    pub tz: TimeZone,
    /// Who is calling: `None` is the running process's account.
    pub actor: Option<Actor>,
    /// What `place host ...` reads from its surroundings.
    pub host: HostEnv,
}

impl Env {
    /// The real clock, the system zone and the running account.
    #[must_use]
    pub fn process() -> Self {
        Self { now: Timestamp::now(), tz: TimeZone::system(), actor: None, host: HostEnv::default() }
    }
}

/// What the program prints and exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Exit code.
    pub code: u8,
    /// For standard output.
    pub stdout: String,
    /// For standard error.
    pub stderr: String,
}

fn fail(code: u8, message: &str) -> Outcome {
    Outcome { code, stdout: String::new(), stderr: format!("place: {message}\n") }
}

// --- text -------------------------------------------------------------------------------------------------------

fn shown(s: &str, max: usize) -> String {
    text::escape_clipped(s, max).text
}

fn holder_of(r: &ReservationRecord) -> NoticeHolder {
    NoticeHolder {
        login: r.holder.clone(),
        name: r.holder_name.clone(),
        purpose: r.purpose.clone(),
        since: r.since,
        until: r.until,
    }
}

fn table(rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = (0..rows.first().map_or(0, Vec::len))
        .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
        .collect();
    let mut out = String::new();
    for r in rows {
        let last = r.len() - 1;
        let line: Vec<String> = r
            .iter()
            .enumerate()
            .map(|(i, cell)| if i == last { cell.clone() } else { format!("{cell:<w$}", w = widths[i]) })
            .collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}

fn list_text(resources: &[ResourceRecord]) -> String {
    if resources.is_empty() {
        return String::new();
    }
    let with_status = resources.iter().any(|r| r.status.is_some());
    let mut head = vec!["ID".to_owned(), "KIND".into(), "STATE".into()];
    if with_status {
        head.push("STATUS".into());
    }
    head.push("HELD BY".into());
    let mut rows = vec![head];
    for r in resources {
        let held = r
            .reservations
            .iter()
            .map(|x| holder_line(&holder_of(x)).replacen("reserved by ", "", 1))
            .collect::<Vec<_>>()
            .join("; ");
        let mine = if r.mine { " (yours)" } else { "" };
        let drift = if r.adapters.iter().any(|a| a.foreign_holder.is_some()) { " (drift)" } else { "" };
        let differs = if r.differs() { " (differs)" } else { "" };
        let mut row = vec![shown(&r.id, 64), shown(&r.kind, 64), format!("{}{mine}{drift}{differs}", r.state)];
        if with_status {
            row.push(r.status.map_or("-", crate::status::State::as_str).to_owned());
        }
        row.push(held);
        rows.push(row);
    }
    table(&rows)
}

fn show_text(r: &ResourceRecord, history: &[crate::api::EventRecord]) -> String {
    let mut out = String::new();
    let mut line = |k: &str, v: String| {
        if !v.is_empty() {
            out.push_str(&format!("{k:<16}{v}\n"));
        }
    };
    line("id", shown(&r.id, 64));
    line("name", shown(&r.name, 100));
    line("kind", shown(&r.kind, 64));
    line("state", r.state.to_owned());
    if let Some(s) = r.status {
        line("status", s.as_str().to_owned());
    }
    for (name, value) in r.facts.iter().flatten() {
        let value = value.as_deref().map_or_else(|| "unknown".to_owned(), |v| shown(v, crate::status::MAX_FACT_CHARS));
        line("fact", format!("{}: {value}", shown(name, 63)));
    }
    line("source", shown(&r.source, 64));
    line("capacity", r.capacity.to_string());
    line(
        "labels",
        r.labels.iter().map(|(k, v)| format!("{}={}", shown(k, 63), shown(v, 200))).collect::<Vec<_>>().join(", "),
    );
    line("reserve groups", r.reserve_groups.iter().map(|g| shown(g, 64)).collect::<Vec<_>>().join(", "));
    line("admin groups", r.admin_groups.iter().map(|g| shown(g, 64)).collect::<Vec<_>>().join(", "));
    line("capabilities", r.capabilities.keys().map(|k| shown(k, 64)).collect::<Vec<_>>().join(", "));
    if !r.attributes.is_empty() {
        line("attributes", shown(&serde_json::to_string(&r.attributes).unwrap_or_default(), 400));
    }
    for l in &r.links {
        line("link", format!("{}: {}", shown(&l.title, 100), shown(&l.url, 400)));
    }
    for d in &r.dropped_links {
        line("dropped link", format!("{}: {}", shown(&d.title, 64), shown(&d.why, 100)));
    }
    line("note", shown(&r.note, 200));
    if let Some(t) = r.retired {
        line("retired", t.to_string());
    }
    for x in &r.reservations {
        let mut s = holder_line(&holder_of(x));
        if !x.shared_with.is_empty() {
            s.push_str(&format!(
                " [shared with {}]",
                x.shared_with.iter().map(|l| shown(l, 64)).collect::<Vec<_>>().join(", ")
            ));
        }
        line("held", s);
    }
    out.push_str(&adapters_text(&r.adapters));
    if !history.is_empty() {
        out.push_str("history\n");
        for e in history {
            let mut parts = vec![
                e.seq.to_string(),
                e.at.to_string(),
                e.kind.clone(),
                format!("by {}", shown(&e.by, 64)),
                e.surface.clone(),
            ];
            parts.extend(e.reason.clone());
            parts.extend(e.detail.as_ref().map(|d| shown(d, 200)));
            parts.extend(e.call_id.as_ref().map(|c| format!("call {}", shown(c, 64))));
            out.push_str(&format!("  {}\n", parts.join(" ")));
        }
    }
    out
}

fn adapters_text(panels: &[AdapterPanel]) -> String {
    let mut out = String::new();
    for p in panels {
        let name = shown(&p.capability, 63);
        let mut line = |k: &str, v: String| out.push_str(&format!("{k:<16}{name}: {v}\n"));
        if p.broken {
            line("adapter", "broken".to_owned());
        }
        for f in &p.fields {
            let value = f.value.as_deref().map_or_else(|| "unknown".to_owned(), |v| shown(v, 200));
            line("adapter", format!("{}: {value}", shown(&f.title, 100)));
        }
        if let Some(who) = &p.foreign_holder {
            line("drift", format!("{} holds it without a reservation", shown(who, 64)));
        }
        if !p.actions.is_empty() {
            line("actions", p.actions.iter().map(|a| shown(&a.name, 64)).collect::<Vec<_>>().join(", "));
        }
        let s = &p.sync;
        let time = |t: Option<Timestamp>| t.map_or_else(|| "-".to_owned(), |t| t.to_string());
        match s.state {
            SyncState::InStep => {}
            SyncState::Pending => {
                let mut v = format!("not yet in step since {}", time(s.since));
                if s.tries > 0 {
                    v.push_str(&format!(", {} tries, {}", s.tries, shown(&s.error, 600)));
                }
                line("pending", v);
            }
            SyncState::Differs => {
                let reason = shown(s.reason.as_deref().unwrap_or_default(), 600);
                line("differs", format!("differs from the register since {}: {reason}", time(s.since)));
                line("last call", shown(&s.error, 600));
                line("next try", time(s.next_at));
            }
        }
        if let Some(log) = &s.log {
            line("standard error", shown(log, 4000));
        }
    }
    out
}

fn show_text_history(history: &[crate::api::EventRecord]) -> String {
    history
        .iter()
        .map(|e| {
            let mut parts = vec![
                e.seq.to_string(),
                e.at.to_string(),
                e.kind.clone(),
                format!("by {}", shown(&e.by, 64)),
                e.surface.clone(),
            ];
            parts.extend(e.reason.clone());
            parts.extend(e.detail.as_ref().map(|d| shown(d, 200)));
            format!("{}\n", parts.join(" "))
        })
        .collect()
}

fn admin_release_line(e: &crate::api::EventRecord) -> String {
    format!(
        "your reservation of {} was ended by an administrator ({}) at {}",
        shown(&e.resource, 64),
        shown(&e.by, 64),
        e.at
    )
}

fn reservation_text(r: &ReservationRecord) -> String {
    let mut s = format!(
        "{} holds {}: {}",
        shown(&r.holder, 64),
        shown(&r.resource, 64),
        holder_line(&holder_of(r)).replacen("reserved by ", "", 1)
    );
    if !r.shared_with.is_empty() {
        s.push_str(&format!(
            " [shared with {}]",
            r.shared_with.iter().map(|l| shown(l, 64)).collect::<Vec<_>>().join(", ")
        ));
    }
    s.push('\n');
    s
}

fn plan_text(p: &crate::import::Plan, check: bool) -> String {
    let mut out = String::new();
    if check {
        out.push_str("check only, nothing was applied\n");
    }
    let list = |label: &str, ids: &[String]| {
        if ids.is_empty() {
            String::new()
        } else {
            format!("{label}: {}\n", ids.iter().map(|i| shown(i, 64)).collect::<Vec<_>>().join(", "))
        }
    };
    out.push_str(&list("created", &p.created));
    for c in &p.changed {
        out.push_str(&format!("changed: {} ({})\n", shown(&c.id, 64), c.fields.join(", ")));
    }
    out.push_str(&list("un-retired", &p.unretired));
    out.push_str(&list("retired", &p.retired));
    for d in &p.dropped_links {
        out.push_str(&format!(
            "dropped link: {} {}: {}\n",
            shown(&d.resource, 64),
            shown(&d.title, 64),
            shown(&d.why, 100)
        ));
    }
    out.push_str(&format!("unchanged: {}\n", p.unchanged));
    out
}

/// The text of an answer, and the exit code it carries.
pub(crate) fn render(reply: &Reply, check: bool) -> (u8, String) {
    let ok = |s: String| (0, s);
    match reply {
        // The result is the caller's. A URL was checked when it was read; text is shown as all outside text is.
        Reply::Action { result_kind, result, .. } => ok(match (result_kind, result) {
            (ResultKind::Url | ResultKind::SecretUrl, Some(url)) => format!("{}\n", url.0),
            (_, Some(text)) => format!("{}\n", shown(&text.0, 16 * 1024)),
            (_, None) => "done\n".to_owned(),
        }),
        Reply::Adapters { adapters } => ok(adapters
            .iter()
            .map(|a| {
                format!(
                    "{} {}\n",
                    shown(&a.name, 63),
                    a.broken.as_deref().map_or("described".to_owned(), |b| shown(b, 200))
                )
            })
            .collect()),
        Reply::Resources { resources } => ok(list_text(resources)),
        Reply::Show { resource, history } => ok(show_text(resource, history)),
        Reply::Resource(r) => ok(show_text(r, &[])),
        Reply::History { events, .. } => ok(show_text_history(events)),
        Reply::Who { holders, .. } => ok(if holders.is_empty() {
            "free\n".to_owned()
        } else {
            holders.iter().map(|h| format!("{}\n", holder_line(&holder_of(h)))).collect()
        }),
        Reply::Reservation(r) => ok(reservation_text(r)),
        Reply::Released { resource, reason } => ok(format!("released {} ({reason})\n", shown(resource, 64))),
        Reply::Busy(b) => {
            let out = match b.resources.as_slice() {
                [one] => {
                    if one.held {
                        format!("{}\n", one.line)
                    } else {
                        String::new()
                    }
                }
                many => many
                    .iter()
                    .filter(|i| i.held)
                    .map(|i| format!("{}: {}\n", shown(&i.resource, 64), i.line))
                    .collect(),
            };
            (b.code, out)
        }
        Reply::Plan(p) => ok(plan_text(p, check)),
        Reply::Done { what } => ok(format!("{what}{}\n", if what.ends_with("revoked") { "" } else { " changed" })),
        Reply::Token { id, scope, secret, expires } => ok(format!(
            "token {} ({}){}\n{}\nThis is the only time the secret is shown; it is not kept.\n",
            shown(id, 16),
            shown(scope, 80),
            expires.map_or_else(String::new, |e| format!(", until {e}")),
            shown(secret, 100)
        )),
        Reply::Tokens { tokens } => {
            if tokens.is_empty() {
                return (0, String::new());
            }
            let mut rows =
                vec![vec!["ID".to_owned(), "SCOPE".into(), "MADE BY".into(), "UNTIL".into(), "GROUPS AS OF".into()]];
            for t in tokens {
                rows.push(vec![
                    shown(&t.id, 16),
                    shown(&t.scope, 80),
                    shown(&t.created_by, 64),
                    t.expires.map_or_else(|| "-".to_owned(), |e| e.to_string()),
                    t.groups_as_of.map_or_else(|| "-".to_owned(), |e| e.to_string()),
                ]);
            }
            ok(table(&rows))
        }
        Reply::Me { login, groups, admin, released_by_admin } => ok(format!(
            "{} (groups: {}){}\n{}",
            shown(login, 64),
            groups.iter().map(|g| shown(g, 64)).collect::<Vec<_>>().join(", "),
            if *admin { ", administrator" } else { "" },
            released_by_admin.iter().map(|e| format!("{}\n", admin_release_line(e))).collect::<String>()
        )),
    }
}

// --- from the command to a request -------------------------------------------------------------------------------

fn read_limited(path: &PathBuf, what: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file =
        std::fs::File::open(path).map_err(|e| format!("{}: cannot open the {what}: {}", path.display(), e.kind()))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| format!("{}: cannot read the {what}: {}", path.display(), e.kind()))?;
    if bytes.len() > MAX_IMPORT_BYTES {
        return Err(format!("{}: the {what} is too large", path.display()));
    }
    Ok(bytes)
}

fn def_from_json(path: &PathBuf) -> Result<ResourceDef, String> {
    let bytes = read_limited(path, "definition")?;
    p_ermit::json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn members_into_def(id: &str, m: Members) -> ResourceDef {
    ResourceDef {
        id: id.to_owned(),
        kind: m.kind.unwrap_or_default(),
        name: m.name,
        labels: m.labels.into_iter().collect(),
        attributes: Default::default(),
        links: Vec::new(),
        status: None,
        reserve_groups: m.reserve_groups,
        admin_groups: m.admin_groups,
        capacity: m.capacity.unwrap_or(1),
        capabilities: m.capabilities.into_iter().collect(),
    }
}

const NEEDS_ID: &str = "a resource id is needed (only a host with a [host] configuration has a default)";

fn request_of(command: Command, env: &Env) -> Result<(Request, bool), String> {
    let (now, tz) = (env.now, &env.tz);
    let mut check = false;
    let which = |resource: String, w: Whose| Which::Held { resource, holder: w.holder };
    let req = match command {
        Command::List { kind, labels, free, mine, held, retired } => {
            let state = [
                (free, StateFilter::Free),
                (mine, StateFilter::Mine),
                (held, StateFilter::Held),
                (retired, StateFilter::Retired),
            ]
            .into_iter()
            .find_map(|(on, s)| on.then_some(s));
            Request::List(ListFilter { kind, labels, state })
        }
        Command::Show { id, history } => Request::Show { resource: id, history },
        Command::Who { id } => Request::Who { resource: id },
        Command::Reserve { id, purpose, ending: e } => {
            Request::Reserve { resource: id.ok_or(NEEDS_ID)?, purpose, until: ending(&e, now, tz)? }
        }
        Command::Extend { id, ending: e, open_ended, whose } => {
            if !open_ended && e.until.is_none() && e.duration.is_none() {
                return Err("extend needs --until, --for or --open-ended".to_owned());
            }
            Request::Extend { which: which(id, whose), until: ending(&e, now, tz)? }
        }
        Command::Release { id, whose } => Request::Release { which: which(id.ok_or(NEEDS_ID)?, whose) },
        Command::Share { id, logins, whose } => Request::Share { which: which(id, whose), logins },
        Command::Unshare { id, logins, whose } => Request::Unshare { which: which(id, whose), logins },
        Command::HandOver { id, login, whose } => Request::HandOver { which: which(id, whose), to: login },
        Command::Adopt { id, login, purpose, ending: e } => {
            Request::Adopt { resource: id, login, purpose, until: ending(&e, now, tz)? }
        }
        Command::Note { id, text } => Request::EditNote { resource: id, note: text },
        Command::Busy { ids, labels } => Request::Busy { resources: ids, labels },
        Command::Import { file, check: c } => {
            check = c;
            let file = parse_import(&read_limited(&file, "import file")?).map_err(|e| e.to_string())?;
            Request::Import { file, check: c }
        }
        Command::Act { id, capability, action, params } => {
            let mut strings = serde_json::Map::new();
            for (k, v) in params {
                if strings.insert(k, Value::String(v)).is_some() {
                    return Err("a parameter is given twice".to_owned());
                }
            }
            Request::Act { resource: id, capability, action, params: Value::Object(strings) }
        }
        Command::Resource { command } => match command {
            ResourceCommand::Add { id, members, json } => match json {
                Some(path) => {
                    let def = def_from_json(&path)?;
                    if def.id != id {
                        return Err("the id in the file is not the id given".to_owned());
                    }
                    Request::ResourceCreate(def)
                }
                None => {
                    if members.kind.is_none() {
                        return Err("resource add needs --kind (or --json)".to_owned());
                    }
                    Request::ResourceCreate(members_into_def(&id, members))
                }
            },
            ResourceCommand::Edit { id, members, unlabel, remove_capability, json } => match json {
                Some(path) => {
                    let def = def_from_json(&path)?;
                    if def.id != id {
                        return Err("the id in the file is not the id given".to_owned());
                    }
                    Request::ResourceReplace(def)
                }
                None => Request::ResourcePatch {
                    id,
                    patch: ResourcePatch {
                        kind: members.kind,
                        name: members.name,
                        set_labels: members.labels.into_iter().collect(),
                        unset_labels: unlabel,
                        reserve_groups: (!members.reserve_groups.is_empty()).then_some(members.reserve_groups),
                        admin_groups: (!members.admin_groups.is_empty()).then_some(members.admin_groups),
                        capacity: members.capacity,
                        set_capabilities: members.capabilities.into_iter().collect(),
                        unset_capabilities: remove_capability,
                    },
                },
            },
            ResourceCommand::Retire { id, undo } => Request::ResourceRetire { id, retire: !undo },
        },
        Command::Token { command } => match command {
            TokenCommand::Create { read, host, person, ending: e } => {
                let scope = if read {
                    Scope::Read
                } else if let Some(resource) = host {
                    Scope::Host { resource }
                } else if person {
                    Scope::Person { login: String::new() } // the caller's own: filled in by `run`, which knows the login
                } else {
                    return Err("token create needs --read, --host or --person".to_owned());
                };
                Request::TokenCreate { scope, expires: ending(&e, now, tz)? }
            }
            TokenCommand::List => Request::TokenList,
            TokenCommand::Revoke { id } => Request::TokenRevoke { id },
        },
        Command::Me => Request::Me,
        Command::Serve | Command::Host { .. } => return Err("handled before a request is built".to_owned()),
    };
    Ok((req, check))
}

// --- running ----------------------------------------------------------------------------------------------------

fn actor_of(env: &Env) -> Result<Actor, String> {
    if let Some(a) = &env.actor {
        return Ok(a.clone());
    }
    socket_actor(p_ermit::peer::own_uid(), p_ermit::peer::own_gid(), &SystemAccounts).map_err(|e| match e {
        crate::identity::SocketError::NoAccount => "this account has no login".to_owned(),
        crate::identity::SocketError::BadLogin => "this account's login is not one the register can carry".to_owned(),
        crate::identity::SocketError::GroupsUnavailable => {
            "the groups of this account could not be read: try again".to_owned()
        }
    })
}

/// Whether a command line that does not parse was meant as `host gate` or `host notice`: the first subcommand of
/// `host` named in it, wherever the options stand.
fn names_a_logins_check(words: &[OsString]) -> bool {
    const OF_HOST: [&str; 8] = ["sync", "claim", "unclaim", "notice", "gate", "busy", "install", "uninstall"];
    words
        .iter()
        .skip_while(|w| *w != "host")
        .find(|w| OF_HOST.iter().any(|c| *w == c))
        .is_some_and(|w| w == "gate" || w == "notice")
}

/// The answer of `host busy` as the command's: each text it has is one line.
fn busy_outcome(b: &crate::host::Busy) -> Outcome {
    let line = |s: &str| if s.is_empty() { String::new() } else { format!("{s}\n") };
    Outcome { code: b.code, stdout: line(&b.stdout), stderr: line(&b.stderr) }
}

/// Success with nothing to say.
fn silent() -> Outcome {
    Outcome { code: 0, stdout: String::new(), stderr: String::new() }
}

/// The settings `host gate` decides with. Unlike elsewhere a missing file is not the defaults: a host without one has
/// no sync that keeps its copy, and the gate refuses only when sure.
fn gate_settings(path: &std::path::Path) -> Result<Config, String> {
    if matches!(path.try_exists(), Ok(false)) {
        return Err(format!("{}: does not exist", path.display()));
    }
    Config::load(path).map_err(|e| e.to_string())
}

fn error_outcome(format: Format, e: &ApiError) -> Outcome {
    match format {
        Format::Json => Outcome { code: 1, stdout: format!("{}\n", e.to_json()), stderr: String::new() },
        Format::Text => fail(1, &format!("{}: {}", e.code, e.message)),
    }
}

/// Run `args` (the program's name first) in `env`.
pub fn run<I, T>(args: I, env: &Env) -> Outcome
where
    I: IntoIterator<Item = T>,
    T: Into<OsString> + Clone,
{
    let words: Vec<OsString> = args.into_iter().map(Into::into).collect();
    let cli = match Cli::try_parse_from(&words) {
        Ok(c) => c,
        Err(e) => {
            let text = e.to_string();
            // A PAM line that names the gate or the notice with something this program does not take fails no login.
            if e.use_stderr() && names_a_logins_check(&words) {
                env.host.tell_admin(&format!(
                    "place host: the command line of a login's check is not understood, nothing was checked: {}",
                    text.lines().next().unwrap_or_default()
                ));
                return silent();
            }
            return if e.use_stderr() {
                Outcome { code: 2, stdout: String::new(), stderr: text }
            } else {
                Outcome { code: 0, stdout: text, stderr: String::new() }
            };
        }
    };
    let format = cli.format;
    if matches!(cli.command, Command::Serve) {
        return serve(&cli);
    }
    let path = cli.config.as_deref().unwrap_or_else(|| std::path::Path::new(DEFAULT_PATH));
    // `gate` and `notice` run inside a login (SPEC 8.2): a settings file they cannot use fails none, and what is wrong goes
    // to the system log, because `pam_exec` hands both of their output streams to the person.
    let config = match &cli.command {
        Command::Host { command: HostCommand::Gate, .. } => match gate_settings(path) {
            Ok(c) => c,
            Err(why) => {
                env.host.tell_admin(&format!("place host gate: the login was let in unchecked: {why}"));
                return silent();
            }
        },
        Command::Host { command: HostCommand::Notice { .. }, .. } => Config::load(path).unwrap_or_else(|e| {
            env.host.tell_admin(&format!("place host notice: the default settings are used: {e}"));
            Config::default()
        }),
        // `host busy` answers 0, 3 or 4 (SPEC 8.3): settings it cannot use are one more way of not knowing.
        Command::Host { command: HostCommand::Busy { fail_open }, .. } => match Config::load(path) {
            Ok(c) => c,
            Err(e) => {
                let why = format!(
                    "state of the reservation unknown: the settings cannot be used ({})",
                    shown(&e.to_string(), 600)
                );
                return busy_outcome(&crate::host::busy_unknown(why, *fail_open));
            }
        },
        _ => match Config::load(path) {
            Ok(c) => c,
            Err(e) => return fail(1, &e.to_string()),
        },
    };
    if let Command::Host { command, state_dir } = cli.command {
        let mut host = env.host.clone();
        if state_dir.is_some() {
            host.state_dir = state_dir;
        }
        return host_command(command, &config, &host, env);
    }
    // On a host (a `[host]` configuration), reserve and release go through the sudo helpers, not the register's socket.
    if !config.host.server.is_empty()
        && !cli.direct
        && cli.socket.is_none()
        && matches!(&cli.command, Command::Reserve { .. } | Command::Release { .. })
    {
        return via_sudo(cli.command, env);
    }
    let (request, check) = match request_of(cli.command, env) {
        Ok(r) => r,
        Err(why) => return fail(2, &why),
    };
    if !cli.direct {
        let socket = cli.socket.unwrap_or_else(|| PathBuf::from(&config.server.socket));
        let request = match request {
            Request::TokenCreate { scope: Scope::Person { .. }, expires } => {
                Request::TokenCreate { scope: Scope::Person { login: String::new() }, expires }
            }
            other => other,
        };
        let client = Client::new(&socket);
        let request = match typed_params(request, || client.perform(&Request::Adapters).ok()) {
            Ok(r) => r,
            Err(why) => return fail(2, &why),
        };
        return match client.perform(&request) {
            Ok(reply) => {
                let (code, out) = render(&reply, check);
                let stdout = match format {
                    Format::Json => format!("{}\n", reply.to_json()),
                    Format::Text => out,
                };
                Outcome { code, stdout, stderr: String::new() }
            }
            Err(ClientError::Api(e)) => error_outcome(format, &e),
            // `busy` answers as on a host (SPEC 8.3): a register that cannot be asked is "unknown", not "refused".
            Err(ClientError::Unreachable(why)) => fail(
                if matches!(request, Request::Busy { .. }) { crate::host::EXIT_UNKNOWN } else { 1 },
                &format!(
                    "cannot reach the server: {why} (is `place serve` running? as the server's account or root, `--direct` opens the database itself)"
                ),
            ),
        };
    }
    let database = cli.database.unwrap_or_else(|| PathBuf::from(&config.server.database));
    let store = match SqliteStore::open(&database) {
        Ok(s) => s,
        Err(e) => return fail(1, &e.to_string()),
    };
    // Nothing asks Prometheus here: a resource with a source shows `unknown` when the server has one. The adapters run
    // from here, as this account.
    let adapters = adapters_of(&config);
    adapters.describe_all(STATUS_WAIT);
    let core = Core::new(store, config.policy()).with_status(status_board(&config)).with_adapters(adapters);
    let actor = match actor_of(env) {
        Ok(a) => a,
        Err(why) => return fail(1, &why),
    };
    // The person is known from now on (SPEC 5.4); a name and mail are not known on the command line.
    if let Err(e) = core.see(&actor.login, "", "", &actor.groups, Surface::Cli, env.now) {
        return error_outcome(format, &e.into());
    }
    let request = match request {
        Request::TokenCreate { scope: Scope::Person { .. }, expires } => {
            Request::TokenCreate { scope: Scope::Person { login: actor.login.clone() }, expires }
        }
        other => other,
    };
    let request = match typed_params(request, || execute(&core, &actor, env.now, Request::Adapters).ok()) {
        Ok(r) => r,
        Err(why) => return fail(2, &why),
    };
    match execute(&core, &actor, env.now, request) {
        Ok(reply) => {
            let (code, out) = render(&reply, check);
            let stdout = match format {
                Format::Json => format!("{}\n", reply.to_json()),
                Format::Text => out,
            };
            Outcome { code, stdout, stderr: String::new() }
        }
        Err(e) => error_outcome(format, &e),
    }
}

/// The command line has parameters as strings: those of `act` are typed as the action's schema says, which `adapters`
/// asks for. Without a description they stay strings, and the server's check decides.
fn typed_params(request: Request, adapters: impl FnOnce() -> Option<Reply>) -> Result<Request, String> {
    let Request::Act { resource, capability, action, params } = request else { return Ok(request) };
    let strings: std::collections::BTreeMap<String, String> =
        serde_json::from_value(params).map_err(|_| "the parameters are not K=V".to_owned())?;
    let schema = match adapters() {
        Some(Reply::Adapters { adapters }) => adapters
            .into_iter()
            .find(|a| a.name == capability)
            .and_then(|a| a.describe)
            .and_then(|d| d.action(&action).map(|a| a.params.clone())),
        _ => None,
    };
    let params = p_lace_adapter::params_from_strings(&schema.unwrap_or(Value::Null), &strings);
    Ok(Request::Act { resource, capability, action, params })
}

/// The adapters of `config`, not yet described.
fn adapters_of(config: &Config) -> std::sync::Arc<Adapters> {
    let s = &config.server;
    let cache = s.status_cache.0.unsigned_abs();
    std::sync::Arc::new(Adapters::new(&config.adapters, s.adapter_parallel, s.adapter_retries, cache))
}

/// The status board of `config`: off without `prometheus_url`.
fn status_board(config: &Config) -> std::sync::Arc<crate::status::StatusBoard> {
    std::sync::Arc::new(if config.server.prometheus_url.is_empty() {
        crate::status::StatusBoard::off()
    } else {
        crate::status::StatusBoard::new(config.server.status_cache.0.unsigned_abs())
    })
}

/// The Prometheus client of `config`, `None` without `prometheus_url`.
fn prometheus_of(config: &Config) -> Result<Option<crate::status::Prometheus>, String> {
    let s = &config.server;
    if s.prometheus_url.is_empty() {
        return Ok(None);
    }
    let root = if s.prometheus_tls_root.is_empty() {
        None
    } else {
        Some(crate::hostcmd::read_tls_root(std::path::Path::new(&s.prometheus_tls_root))?)
    };
    crate::status::Prometheus::new(&s.prometheus_url, root.as_deref()).map(Some)
}

/// `place serve`: open the database (mode 0600 for this account), run the listeners until SIGTERM or Ctrl-C.
fn serve(cli: &Cli) -> Outcome {
    use std::sync::Arc;

    use crate::identity::ProxyTrust;
    use crate::server::{AppState, run as run_server};

    let config = match Config::load(cli.config.as_deref().unwrap_or_else(|| std::path::Path::new(DEFAULT_PATH))) {
        Ok(c) => c,
        Err(e) => return fail(1, &e.to_string()),
    };
    let _ = tracing_subscriber::fmt().with_writer(std::io::stderr).try_init();
    let database = cli.database.clone().unwrap_or_else(|| PathBuf::from(&config.server.database));
    let store = match SqliteStore::open(&database) {
        Ok(s) => s,
        Err(e) => return fail(1, &e.to_string()),
    };
    let proxy = match ProxyTrust::new(&config.server) {
        Ok(p) => p,
        Err(e) => return fail(1, &e.to_string()),
    };
    let tcp = if config.server.listen.is_empty() { None } else { config.server.listen.parse().ok() };
    let prometheus = match prometheus_of(&config) {
        Ok(p) => p,
        Err(why) => return fail(1, &why),
    };
    let adapters = adapters_of(&config);
    let core =
        Core::new(store, config.policy()).with_status(status_board(&config)).with_adapters(Arc::clone(&adapters));
    match core.unfit_logins() {
        Ok(unfit) => unfit.lines().iter().for_each(|line| tracing::warn!("{line}")),
        Err(e) => tracing::warn!("stored logins could not be checked against the login rule: {e}"),
    }
    let mut state = AppState::new(core, proxy, Box::new(SystemAccounts), Box::new(Timestamp::now));
    if let Some(p) = prometheus {
        state = state.with_prometheus(Arc::new(p));
    }
    let state = Arc::new(state);
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(_) => return fail(1, "cannot start the runtime"),
    };
    let socket = PathBuf::from(&config.server.socket);
    let path = cli.config.clone().unwrap_or_else(|| PathBuf::from(DEFAULT_PATH));
    let result = runtime.block_on(async {
        // SIGHUP: the adapters of the settings are read and described again; nothing else changes until a restart.
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup()) {
            Ok(mut hup) => {
                tokio::spawn(async move {
                    while hup.recv().await.is_some() {
                        let (path, adapters) = (path.clone(), Arc::clone(&adapters));
                        let _ = tokio::task::spawn_blocking(move || match Config::load(&path) {
                            Ok(c) => {
                                adapters.reload(&c.adapters);
                                adapters.describe_all(STATUS_WAIT);
                            }
                            Err(e) => tracing::warn!("SIGHUP: the adapters are as before: {e}"),
                        })
                        .await;
                    }
                });
            }
            Err(e) => tracing::warn!("SIGHUP cannot be taken: {}", e.kind()),
        }
        // Taken before the server listens: whoever finds it listening may end it.
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
        let stop = async move {
            tokio::select! {
                _ = tokio::signal::ctrl_c() => {}
                _ = async { match term.as_mut() { Some(t) => { t.recv().await; } None => std::future::pending::<()>().await } } => {}
            }
        };
        run_server(state, tcp, Some(&socket), stop).await
    });
    match result {
        Ok(()) => Outcome { code: 0, stdout: String::new(), stderr: String::new() },
        Err(why) => fail(1, &why),
    }
}

fn host_text(reply: &Reply) -> String {
    render(reply, false).1
}

/// `place reserve` / `place release` on a host: run the helper through `sudo -n` (one sudo rule, SPEC 8.4).
fn via_sudo(command: Command, env: &Env) -> Outcome {
    let (verb, id, extra) = match command {
        Command::Reserve { id, purpose, ending: e } => {
            let until = match ending(&e, env.now, &env.tz) {
                Ok(u) => u,
                Err(why) => return fail(2, &why),
            };
            let mut extra = vec!["--purpose".to_owned(), purpose];
            if let Some(u) = until {
                extra.extend(["--until".to_owned(), u.to_string()]);
            }
            ("claim", id, extra)
        }
        Command::Release { id, whose } => {
            if whose.holder.is_some() {
                return fail(2, "--holder is for an administrator through the server, not on a host");
            }
            ("unclaim", id, Vec::new())
        }
        _ => return fail(2, "not a host command"),
    };
    let sudo = env.host.sudo.clone().unwrap_or_else(|| PathBuf::from("sudo"));
    let binary = env.host.var("PLACE_BINARY").unwrap_or_else(|| hostcmd::DEFAULT_BINARY.to_owned());
    let mut args = vec!["-n".to_owned(), binary, "host".to_owned(), verb.to_owned()];
    args.extend(id);
    args.extend(extra);
    match std::process::Command::new(&sudo).args(&args).output() {
        Ok(o) => Outcome {
            code: o.status.code().map_or(1, |c| u8::try_from(c).unwrap_or(1)),
            stdout: String::from_utf8_lossy(&o.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&o.stderr).into_owned(),
        },
        Err(e) => fail(1, &format!("cannot run sudo: {}", e.kind())),
    }
}

fn host_command(command: HostCommand, config: &Config, host: &HostEnv, env: &Env) -> Outcome {
    let cfg = &config.host;
    let state_dir = host.state_dir();
    let stale = std::time::Duration::from_secs(u64::try_from(cfg.stale_after.0.as_secs()).unwrap_or(900));
    let ok = |s: String| Outcome { code: 0, stdout: s, stderr: String::new() };
    match command {
        HostCommand::Sync { once } => {
            let (resource, api) = match (host.resource(cfg), host.api(cfg)) {
                (Ok(r), Ok(a)) => (r, a),
                (Err(e), _) | (_, Err(e)) => return fail(1, &e),
            };
            let poll = std::time::Duration::from_secs(u64::try_from(cfg.poll.0.as_secs()).unwrap_or(30));
            if once {
                let mut st = hostcmd::SyncState::default();
                return match hostcmd::sync_once(api.as_ref(), &state_dir, &resource, env.now, &mut st) {
                    Ok(_) => ok(String::new()),
                    Err(e) => fail(1, &e.to_string()),
                };
            }
            hostcmd::run_sync(
                api.as_ref(),
                &state_dir,
                &resource,
                poll,
                &Timestamp::now,
                &mut |line| eprintln!("{line}"),
                &mut |d| {
                    std::thread::sleep(d);
                    true
                },
            );
            ok(String::new())
        }
        HostCommand::Claim { id, purpose, ending: e } => {
            let until = match ending(&e, env.now, &env.tz) {
                Ok(u) => u,
                Err(why) => return fail(2, &why),
            };
            let (resource, api) = match (id.map_or_else(|| host.resource(cfg), Ok), host.api(cfg)) {
                (Ok(r), Ok(a)) => (r, a),
                (Err(e), _) | (_, Err(e)) => return fail(1, &e),
            };
            let caller = match hostcmd::caller_from_sudo(
                host.var("SUDO_UID").as_deref(),
                host.var("SUDO_USER").as_deref(),
                host.accounts().as_ref(),
            ) {
                Ok(c) => c,
                Err(why) => return fail(1, &why),
            };
            match hostcmd::claim(api.as_ref(), &cfg.server, &resource, &caller, &purpose, until) {
                Ok(r) => {
                    sync_after(api.as_ref(), &state_dir, &resource, env.now);
                    ok(host_text(&Reply::Reservation(r)))
                }
                Err(hostcmd::ClaimError::Unreachable(m) | hostcmd::ClaimError::Refused(m)) => fail(1, &m),
            }
        }
        HostCommand::Unclaim { id } => {
            let (resource, api) = match (id.map_or_else(|| host.resource(cfg), Ok), host.api(cfg)) {
                (Ok(r), Ok(a)) => (r, a),
                (Err(e), _) | (_, Err(e)) => return fail(1, &e),
            };
            let caller = match hostcmd::caller_from_sudo(
                host.var("SUDO_UID").as_deref(),
                host.var("SUDO_USER").as_deref(),
                host.accounts().as_ref(),
            ) {
                Ok(c) => c,
                Err(why) => return fail(1, &why),
            };
            match hostcmd::unclaim(api.as_ref(), &cfg.server, &resource, &caller) {
                Ok(()) => {
                    sync_after(api.as_ref(), &state_dir, &resource, env.now);
                    ok(format!("released {}\n", shown(&resource, 64)))
                }
                Err(hostcmd::ClaimError::Unreachable(m) | hostcmd::ClaimError::Refused(m)) => fail(1, &m),
            }
        }
        HostCommand::Notice { desktop } => {
            if host.var("PAM_TYPE").is_some_and(|t| t != "open_session") {
                return ok(String::new());
            }
            let login = host
                .var("PAM_USER")
                .filter(|u| !u.is_empty())
                .or_else(|| host.accounts().user(p_ermit::peer::own_uid()).map(|(l, _)| l))
                .unwrap_or_default();
            let Some(text) = hostcmd::run_notice(&state_dir, &login, env.now, stale) else { return ok(String::new()) };
            if desktop {
                // best effort: `notify-send` where there is one (the SPEC names `notify-send`)
                let sent = std::process::Command::new("notify-send")
                    .args(["--app-name=place", "This host is reserved", &text])
                    .status()
                    .is_ok_and(|s| s.success());
                if sent {
                    return ok(String::new());
                }
            }
            ok(format!("{text}\n"))
        }
        HostCommand::Gate => {
            let Some(user) = host.var("PAM_USER").filter(|u| !u.is_empty()) else { return ok(String::new()) };
            match hostcmd::run_gate(&state_dir, &user, host.accounts().as_ref(), env.now, stale) {
                crate::host::Gate::Allow => ok(String::new()),
                crate::host::Gate::Deny(why) => {
                    // The greeter's services show this text through `pam_nologin` (SPEC 8.2); a text that cannot be written
                    // changes nothing about the refusal.
                    if let Err(e) = crate::host::write_refused_text(&state_dir, &why) {
                        host.tell_admin(&format!(
                            "place host gate: the text of the refusal was not written: {}",
                            e.kind()
                        ));
                    }
                    Outcome { code: crate::host::EXIT_REFUSED, stdout: format!("{why}\n"), stderr: String::new() }
                }
            }
        }
        HostCommand::Busy { fail_open } => busy_outcome(&hostcmd::run_busy(&state_dir, env.now, stale, fail_open)),
        HostCommand::Install { root, binary } => match hostcmd::install(&root, cfg, &binary) {
            Ok(r) => ok(r.iter().map(|l| format!("{l}\n")).collect::<String>()
                + "Now: systemctl daemon-reload && systemctl enable --now p-lace-host && systemd-tmpfiles --create\n"),
            Err(e) => fail(1, &e),
        },
        HostCommand::Uninstall { root } => match hostcmd::uninstall(&root, cfg) {
            Ok(r) => ok(r.iter().map(|l| format!("{l}\n")).collect()),
            Err(e) => fail(1, &e),
        },
    }
}

/// After a claim or release: one sync, so that the notice is right before the command returns. A failing sync is said,
/// not fatal: the register has the change either way.
fn sync_after(api: &dyn hostcmd::HostApi, state_dir: &std::path::Path, resource: &str, now: Timestamp) {
    let mut st = hostcmd::SyncState::default();
    if let Err(e) = hostcmd::sync_once(api, state_dir, resource, now, &mut st) {
        eprintln!("place: done, but the local copy was not refreshed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::MemStore;
    use crate::status::{Shown, State, StatusBoard};

    #[test]
    fn show_and_list_print_status_and_facts_escaped_and_json_carries_them() {
        // No answer ages here: how long one is shown is tests/status.rs's.
        let board = Arc::new(StatusBoard::new(Duration::MAX));
        let core = Core::new(MemStore::new(), crate::Policy::default()).with_status(Arc::clone(&board));
        let root = Actor { is_root: true, ..Actor::new("root", &[], Surface::Cli) };
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        let def: ResourceDef = serde_json::from_value(serde_json::json!({"id": "ws01", "kind": "k", "status": {"query": "up", "facts": {"kernel": {"query": "q", "label": "release"}, "cpus": "c"}}})).unwrap();
        let source = def.status.clone().unwrap();
        core.create_resource(&root, def, now).unwrap();
        let facts =
            BTreeMap::from([("kernel".to_owned(), Some("6.8\u{1b}[31m\nX".to_owned())), ("cpus".to_owned(), None)]);
        board.keep("ws01", &source, Instant::now(), Shown { state: State::Up, facts });

        let show = execute(&core, &root, now, Request::Show { resource: "ws01".into(), history: 0 }).unwrap();
        let text = render(&show, false).1;
        assert!(text.contains("status          up\n"), "{text}");
        assert!(text.contains("fact            cpus: unknown\n"), "{text}");
        let kernel = text.lines().find(|l| l.contains("kernel")).unwrap();
        assert!(!kernel.contains('\u{1b}') && !text.contains("\nX"), "{text:?}");
        let json = show.to_json();
        assert_eq!(
            (json["resource"]["status"].clone(), json["resource"]["facts"]["cpus"].clone()),
            (serde_json::json!("up"), Value::Null)
        );

        let list = execute(&core, &root, now, Request::List(ListFilter::default())).unwrap();
        let text = render(&list, false).1;
        assert!(
            text.starts_with("ID    KIND  STATE  STATUS  HELD BY\n") && text.contains("ws01  k     free   up"),
            "{text}"
        );
    }
}
