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
//! `--format json`), 2 usage, 3 `busy` found something reserved.

use std::ffi::OsString;
use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use jiff::tz::TimeZone;
use jiff::{civil, Timestamp};
use p_ermit::text;
use serde_json::Value;

use crate::api::{execute, ApiError, ListFilter, Reply, Request, ResourcePatch, ResourceRecord, ReservationRecord, StateFilter, Which};
use crate::client::{Client, ClientError};
use crate::config::{Config, Dur, DEFAULT_PATH};
use crate::host::{holder_line, NoticeHolder};
use crate::identity::{socket_actor, SystemAccounts};
use crate::import::{parse as parse_import, MAX_IMPORT_BYTES};
use crate::model::{Actor, ResourceDef, Surface};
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
    /// Reserve a resource.
    Reserve {
        /// The resource.
        id: String,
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
    /// Release a reservation (someone else's: administrators).
    Release {
        /// The resource.
        id: String,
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
    /// Is it reserved? Exit 0 free, 3 reserved.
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
    /// Run the server: the local socket, the HTTP API on `server.listen` (empty: off) and the sweep.
    Serve,
    /// Who the server thinks you are.
    Me,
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
    s.split_once('=').filter(|(k, _)| !k.is_empty()).map(|(k, v)| (k.to_owned(), v.to_owned())).ok_or_else(|| "expected KEY=VALUE".to_owned())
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
}

impl Env {
    /// The real clock, the system zone and the running account.
    #[must_use]
    pub fn process() -> Self {
        Self { now: Timestamp::now(), tz: TimeZone::system(), actor: None }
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
    NoticeHolder { login: r.holder.clone(), name: r.holder_name.clone(), purpose: r.purpose.clone(), since: r.since, until: r.until }
}

fn table(rows: &[Vec<String>]) -> String {
    let widths: Vec<usize> = (0..rows.first().map_or(0, Vec::len))
        .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
        .collect();
    let mut out = String::new();
    for r in rows {
        let last = r.len() - 1;
        let line: Vec<String> =
            r.iter().enumerate().map(|(i, cell)| if i == last { cell.clone() } else { format!("{cell:<w$}", w = widths[i]) }).collect();
        out.push_str(line.join("  ").trim_end());
        out.push('\n');
    }
    out
}

fn list_text(resources: &[ResourceRecord]) -> String {
    if resources.is_empty() {
        return String::new();
    }
    let mut rows = vec![vec!["ID".to_owned(), "KIND".into(), "STATE".into(), "HELD BY".into()]];
    for r in resources {
        let held = r.reservations.iter().map(|x| holder_line(&holder_of(x)).replacen("reserved by ", "", 1)).collect::<Vec<_>>().join("; ");
        let mine = if r.mine { " (yours)" } else { "" };
        rows.push(vec![shown(&r.id, 64), shown(&r.kind, 64), format!("{}{mine}", r.state), held]);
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
    line("source", shown(&r.source, 64));
    line("capacity", r.capacity.to_string());
    line("labels", r.labels.iter().map(|(k, v)| format!("{}={}", shown(k, 63), shown(v, 200))).collect::<Vec<_>>().join(", "));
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
            s.push_str(&format!(" [shared with {}]", x.shared_with.iter().map(|l| shown(l, 64)).collect::<Vec<_>>().join(", ")));
        }
        line("held", s);
    }
    if !history.is_empty() {
        out.push_str("history\n");
        for e in history {
            let mut parts = vec![e.seq.to_string(), e.at.to_string(), e.kind.clone(), format!("by {}", shown(&e.by, 64)), e.surface.clone()];
            parts.extend(e.reason.clone());
            parts.extend(e.detail.as_ref().map(|d| shown(d, 200)));
            parts.extend(e.call_id.as_ref().map(|c| format!("call {}", shown(c, 64))));
            out.push_str(&format!("  {}\n", parts.join(" ")));
        }
    }
    out
}

fn show_text_history(history: &[crate::api::EventRecord]) -> String {
    history
        .iter()
        .map(|e| {
            let mut parts = vec![e.seq.to_string(), e.at.to_string(), e.kind.clone(), format!("by {}", shown(&e.by, 64)), e.surface.clone()];
            parts.extend(e.reason.clone());
            parts.extend(e.detail.as_ref().map(|d| shown(d, 200)));
            format!("{}\n", parts.join(" "))
        })
        .collect()
}

fn reservation_text(r: &ReservationRecord) -> String {
    let mut s = format!("{} holds {}: {}", shown(&r.holder, 64), shown(&r.resource, 64), holder_line(&holder_of(r)).replacen("reserved by ", "", 1));
    if !r.shared_with.is_empty() {
        s.push_str(&format!(" [shared with {}]", r.shared_with.iter().map(|l| shown(l, 64)).collect::<Vec<_>>().join(", ")));
    }
    s.push('\n');
    s
}

fn plan_text(p: &crate::import::Plan, check: bool) -> String {
    let mut out = String::new();
    if check {
        out.push_str("check only, nothing was applied\n");
    }
    let list = |label: &str, ids: &[String]| if ids.is_empty() { String::new() } else { format!("{label}: {}\n", ids.iter().map(|i| shown(i, 64)).collect::<Vec<_>>().join(", ")) };
    out.push_str(&list("created", &p.created));
    for c in &p.changed {
        out.push_str(&format!("changed: {} ({})\n", shown(&c.id, 64), c.fields.join(", ")));
    }
    out.push_str(&list("un-retired", &p.unretired));
    out.push_str(&list("retired", &p.retired));
    for d in &p.dropped_links {
        out.push_str(&format!("dropped link: {} {}: {}\n", shown(&d.resource, 64), shown(&d.title, 64), shown(&d.why, 100)));
    }
    out.push_str(&format!("unchanged: {}\n", p.unchanged));
    out
}

/// The text of an answer, and the exit code it carries.
fn render(reply: &Reply, check: bool) -> (u8, String) {
    let ok = |s: String| (0, s);
    match reply {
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
                [one] => if one.held { format!("{}\n", one.line) } else { String::new() },
                many => many.iter().filter(|i| i.held).map(|i| format!("{}: {}\n", shown(&i.resource, 64), i.line)).collect(),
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
            let mut rows = vec![vec!["ID".to_owned(), "SCOPE".into(), "MADE BY".into(), "UNTIL".into(), "GROUPS AS OF".into()]];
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
        Reply::Me { login, groups, admin } => ok(format!(
            "{} (groups: {}){}\n",
            shown(login, 64),
            groups.iter().map(|g| shown(g, 64)).collect::<Vec<_>>().join(", "),
            if *admin { ", administrator" } else { "" }
        )),
    }
}

// --- from the command to a request -------------------------------------------------------------------------------

fn read_limited(path: &PathBuf, what: &str) -> Result<Vec<u8>, String> {
    use std::io::Read;
    let file = std::fs::File::open(path).map_err(|e| format!("{}: cannot open the {what}: {}", path.display(), e.kind()))?;
    let mut bytes = Vec::new();
    file.take(MAX_IMPORT_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| format!("{}: cannot read the {what}: {}", path.display(), e.kind()))?;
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

fn request_of(command: Command, env: &Env) -> Result<(Request, bool), String> {
    let (now, tz) = (env.now, &env.tz);
    let mut check = false;
    let which = |resource: String, w: Whose| Which::Held { resource, holder: w.holder };
    let req = match command {
        Command::List { kind, labels, free, mine, held, retired } => {
            let state = [(free, StateFilter::Free), (mine, StateFilter::Mine), (held, StateFilter::Held), (retired, StateFilter::Retired)]
                .into_iter()
                .find_map(|(on, s)| on.then_some(s));
            Request::List(ListFilter { kind, labels, state })
        }
        Command::Show { id, history } => Request::Show { resource: id, history },
        Command::Who { id } => Request::Who { resource: id },
        Command::Reserve { id, purpose, ending: e } => Request::Reserve { resource: id, purpose, until: ending(&e, now, tz)? },
        Command::Extend { id, ending: e, open_ended, whose } => {
            if !open_ended && e.until.is_none() && e.duration.is_none() {
                return Err("extend needs --until, --for or --open-ended".to_owned());
            }
            Request::Extend { which: which(id, whose), until: ending(&e, now, tz)? }
        }
        Command::Release { id, whose } => Request::Release { which: which(id, whose) },
        Command::Share { id, logins, whose } => Request::Share { which: which(id, whose), logins },
        Command::Unshare { id, logins, whose } => Request::Unshare { which: which(id, whose), logins },
        Command::HandOver { id, login, whose } => Request::HandOver { which: which(id, whose), to: login },
        Command::Adopt { id, login, purpose, ending: e } => Request::Adopt { resource: id, login, purpose, until: ending(&e, now, tz)? },
        Command::Note { id, text } => Request::EditNote { resource: id, note: text },
        Command::Busy { ids, labels } => Request::Busy { resources: ids, labels },
        Command::Import { file, check: c } => {
            check = c;
            let file = parse_import(&read_limited(&file, "import file")?).map_err(|e| e.to_string())?;
            Request::Import { file, check: c }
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
        Command::Serve => return Err("serve is handled before a request is built".to_owned()),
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
        crate::identity::SocketError::GroupsUnavailable => "the groups of this account could not be read: try again".to_owned(),
    })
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
    let cli = match Cli::try_parse_from(args) {
        Ok(c) => c,
        Err(e) => {
            let text = e.to_string();
            return if e.use_stderr() { Outcome { code: 2, stdout: String::new(), stderr: text } } else { Outcome { code: 0, stdout: text, stderr: String::new() } };
        }
    };
    let format = cli.format;
    if matches!(cli.command, Command::Serve) {
        return serve(&cli);
    }
    let (request, check) = match request_of(cli.command, env) {
        Ok(r) => r,
        Err(why) => return fail(2, &why),
    };
    let config = match Config::load(cli.config.as_deref().unwrap_or_else(|| std::path::Path::new(DEFAULT_PATH))) {
        Ok(c) => c,
        Err(e) => return fail(1, &e.to_string()),
    };
    if !cli.direct {
        let socket = cli.socket.unwrap_or_else(|| PathBuf::from(&config.server.socket));
        let request = match request {
            Request::TokenCreate { scope: Scope::Person { .. }, expires } => Request::TokenCreate { scope: Scope::Person { login: String::new() }, expires },
            other => other,
        };
        return match Client::new(&socket).perform(&request) {
            Ok(reply) => {
                let (code, out) = render(&reply, check);
                let stdout = match format {
                    Format::Json => format!("{}\n", reply.to_json()),
                    Format::Text => out,
                };
                Outcome { code, stdout, stderr: String::new() }
            }
            Err(ClientError::Api(e)) => error_outcome(format, &e),
            Err(ClientError::Unreachable(why)) => fail(1, &format!("cannot reach the server: {why} (is `place serve` running? as the server's account or root, `--direct` opens the database itself)")),
        };
    }
    let database = cli.database.unwrap_or_else(|| PathBuf::from(&config.server.database));
    let store = match SqliteStore::open(&database) {
        Ok(s) => s,
        Err(e) => return fail(1, &e.to_string()),
    };
    let core = Core::new(store, config.policy());
    let actor = match actor_of(env) {
        Ok(a) => a,
        Err(why) => return fail(1, &why),
    };
    // The person is known from now on (SPEC 5.4); a name and mail are not known on the command line.
    if let Err(e) = core.see(&actor.login, "", "", &actor.groups, Surface::Cli, env.now) {
        return error_outcome(format, &e.into());
    }
    let request = match request {
        Request::TokenCreate { scope: Scope::Person { .. }, expires } => Request::TokenCreate { scope: Scope::Person { login: actor.login.clone() }, expires },
        other => other,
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

/// `place serve`: open the database (mode 0600 for this account), run the listeners until SIGTERM or Ctrl-C.
fn serve(cli: &Cli) -> Outcome {
    use std::sync::Arc;

    use crate::identity::ProxyTrust;
    use crate::server::{run as run_server, AppState};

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
    let state = Arc::new(AppState::new(Core::new(store, config.policy()), proxy, Box::new(SystemAccounts), Box::new(Timestamp::now)));
    let runtime = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(_) => return fail(1, "cannot start the runtime"),
    };
    let socket = PathBuf::from(&config.server.socket);
    let result = runtime.block_on(async {
        let stop = async {
            let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()).ok();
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
