//! The messages of the daemon's socket (`doc/socket-protocol.md`): one JSON object per line, read strictly, and the
//! answers, errors and events built from fixed words. Nothing here touches a socket or the daemon's state.

use std::path::PathBuf;

use p_reserve_core::maintenance::Maintenance;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::config::RetentionConfig;

pub const SCHEMA_VERSION: u64 = 1;
/// The longest request, in bytes, `\n` not counted.
pub const MAX_REQUEST: usize = 64 * 1024;
/// The longest answer or event, in bytes, `\n` not counted.
pub const MAX_MESSAGE: usize = 1024 * 1024;
/// The longest identifier a client chooses for a request, in bytes.
pub const MAX_ID: usize = 64;
/// The most records of one page of `snapshots` or `ls`.
pub const MAX_PAGE: u64 = 500;
/// The most bytes one `read` asks for.
pub const MAX_READ: u64 = 64 * 1024;
/// The longest cursor, in bytes: one is what the daemon gave as `next`.
pub const MAX_CURSOR: usize = 128;

/// The closed list of codes of an `error`. The outcomes of a job are named by the job; a request that reads a
/// repository fails with the outcome's name where it is one of `no-repository`, `locked`, `wrong-password`,
/// `timed-out` or `failed`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Code {
    BadRequest,
    Unsupported,
    NotFound,
    Busy,
    TooLarge,
    Refused,
    ShuttingDown,
    /// pledge keeps no target from the site.
    NoBackup,
    NoRepository,
    Locked,
    WrongPassword,
    TimedOut,
    /// The daemon could not read its own ledger, or a repository did not give what was asked.
    Failed,
}

impl Code {
    pub fn name(self) -> &'static str {
        match self {
            Code::BadRequest => "bad-request",
            Code::Unsupported => "unsupported",
            Code::NotFound => "not-found",
            Code::Busy => "busy",
            Code::TooLarge => "too-large",
            Code::Refused => "refused",
            Code::ShuttingDown => "shutting-down",
            Code::NoBackup => "no-backup",
            Code::NoRepository => "no-repository",
            Code::Locked => "locked",
            Code::WrongPassword => "wrong-password",
            Code::TimedOut => "timed-out",
            Code::Failed => "failed",
        }
    }
}

/// What a client asks. A request that this build does not serve is [`Request::Unserved`], not an error of syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Hello {
        client: String,
    },
    Status,
    Health,
    Targets,
    Sources,
    Jobs,
    Job {
        job: String,
    },
    Subscribe {
        topics: Vec<Topic>,
    },
    Unsubscribe {
        subscription: String,
    },
    Attach {
        job: String,
    },
    Cancel {
        job: String,
    },
    Backup {
        source: String,
        target: String,
    },
    Reprovision {
        target: String,
    },
    /// `target.from-site`: take the site's target. It carries no value of a target.
    FromSite,
    /// `prune`, `check` or `verify` of a target: a job.
    Maintain {
        task: Maintenance,
        target: String,
    },
    /// A front end's no to an open question. There is no request that says yes.
    Decline {
        question: String,
    },
    /// A request that reads a repository; it is answered when it has been read.
    Browse(Browse),
    /// A job that writes a part of a snapshot out; it is answered when it is accepted.
    Restore(Restore),
    /// A change of what a Mac backs up: a Mac's request, `unsupported` elsewhere.
    Settings(Change),
    /// A request of the protocol that this daemon does not do (it is not in its `can`): the name, for the log.
    Unserved(&'static str),
}

/// What a front end changes of a Mac's settings. `base` is the `revision` of the part the front end saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    SourcesAdd {
        name: String,
        path: PathBuf,
        base: String,
    },
    SourcesRemove {
        name: String,
        base: String,
    },
    SourcesReset {
        base: String,
    },
    ExcludesSet {
        lines: Vec<String>,
        base: String,
    },
    ExcludesReset {
        base: String,
    },
    /// Seconds, as `settings.schedule` gives them; `idle_for` 0 waits for no quiet moment.
    ScheduleSet {
        every: u64,
        max_age: u64,
        idle_for: u64,
        external_power: bool,
        base: String,
    },
    ScheduleReset {
        base: String,
    },
    RetentionSet {
        rules: RetentionConfig,
        base: String,
    },
    RetentionReset {
        base: String,
    },
}

impl Change {
    pub fn name(&self) -> &'static str {
        match self {
            Change::SourcesAdd { .. } => "sources.add",
            Change::SourcesRemove { .. } => "sources.remove",
            Change::SourcesReset { .. } => "sources.reset",
            Change::ExcludesSet { .. } => "excludes.set",
            Change::ExcludesReset { .. } => "excludes.reset",
            Change::ScheduleSet { .. } => "schedule.set",
            Change::ScheduleReset { .. } => "schedule.reset",
            Change::RetentionSet { .. } => "retention.set",
            Change::RetentionReset { .. } => "retention.reset",
        }
    }
}

/// What is asked of a repository. A `path` is the bytes the request's escape form stands for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Browse {
    Snapshots {
        target: String,
        cursor: Option<String>,
        limit: u64,
    },
    Ls {
        target: String,
        snapshot: String,
        path: Vec<u8>,
        cursor: Option<String>,
        limit: u64,
    },
    Read {
        target: String,
        snapshot: String,
        path: Vec<u8>,
        offset: u64,
        length: u64,
    },
    /// `retention.preview`: how many snapshots of the site's target a prune by `rules` would forget and keep. A Mac's
    /// request; it reads the list of snapshots and no contents.
    RetentionPreview {
        rules: RetentionConfig,
    },
}

impl Browse {
    pub fn target(&self) -> &str {
        match self {
            Browse::Snapshots { target, .. } | Browse::Ls { target, .. } | Browse::Read { target, .. } => target,
            Browse::RetentionPreview { .. } => crate::site::NAME,
        }
    }
}

/// What a `restore` asks: `path` of `snapshot` (the bytes the request's escape form stands for), written to
/// `destination`, an absolute path on the daemon's machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restore {
    pub target: String,
    pub snapshot: String,
    pub path: Vec<u8>,
    pub destination: PathBuf,
}

/// The requests whose answer holds a repository's contents, or that write them out, and `check` and `verify`, which
/// read them back (the record `on-a-mac-preserve-takes-no-dump-source-and-check-and-verify-ask`). Where handing out
/// contents needs the person's yes, the daemon serves none of them without it (`daemon::question`). `stat` and `find`
/// are not built; they are named here so that what builds one cannot serve it without the question.
pub const CONTENTS: [&str; 7] = ["ls", "stat", "find", "read", "restore", "check", "verify"];

impl Request {
    /// The request's `type`. No arm for "any other": a new request says here what it is, and so whether the question
    /// stands before it.
    pub fn name(&self) -> &'static str {
        match self {
            Request::Hello { .. } => "hello",
            Request::Status => "status",
            Request::Health => "health",
            Request::Targets => "targets",
            Request::Sources => "sources",
            Request::Jobs => "jobs",
            Request::Job { .. } => "job",
            Request::Subscribe { .. } => "subscribe",
            Request::Unsubscribe { .. } => "unsubscribe",
            Request::Attach { .. } => "attach",
            Request::Cancel { .. } => "cancel",
            Request::Backup { .. } => "backup",
            Request::Reprovision { .. } => "reprovision",
            Request::FromSite => "target.from-site",
            Request::Maintain { task, .. } => task.name(),
            Request::Decline { .. } => "decline",
            Request::Browse(Browse::Snapshots { .. }) => "snapshots",
            Request::Browse(Browse::Ls { .. }) => "ls",
            Request::Browse(Browse::Read { .. }) => "read",
            Request::Browse(Browse::RetentionPreview { .. }) => "retention.preview",
            Request::Restore(_) => "restore",
            Request::Settings(change) => change.name(),
            Request::Unserved(name) => name,
        }
    }
}

/// What a subscription follows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Topic {
    Jobs,
    Health,
    /// Served only by a daemon that keeps a schedule.
    Schedule,
    Targets,
    /// Served only by a daemon that asks for the person's yes.
    Questions,
    /// Served only on a Mac: what is backed up, whoever changed it.
    Settings,
}

impl Topic {
    pub fn name(self) -> &'static str {
        match self {
            Topic::Jobs => "jobs",
            Topic::Health => "health",
            Topic::Schedule => "schedule",
            Topic::Targets => "targets",
            Topic::Questions => "questions",
            Topic::Settings => "settings",
        }
    }
}

/// The requests of the protocol page that this daemon does not serve yet.
const UNSERVED: &[&str] = &["stat", "find"];

/// Why a line was refused: the code, a fixed word for the reason, and the request's id where it could be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub id: Option<String>,
    pub code: Code,
    pub reason: &'static str,
}

fn bad(id: &Option<String>, reason: &'static str) -> Refusal {
    Refusal { id: id.clone(), code: Code::BadRequest, reason }
}

/// A line that has been read: the request, and the client's own identifier for it (`hello` may have none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub id: Option<String>,
    pub request: Request,
}

// One struct per request, so that a member nobody named is refused (`deny_unknown_fields`) and a member that is
// needed cannot be left out. `schema_version`, `type` and `id` are in each because serde cannot flatten them in
// beside `deny_unknown_fields`.
macro_rules! shape {
    ($name:ident { $($field:ident : $ty:ty),* }) => {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        #[allow(dead_code)]
        struct $name {
            schema_version: u64,
            #[serde(rename = "type")]
            kind: String,
            id: Option<String>,
            $($field: $ty),*
        }
    };
}

shape!(Bare {});
shape!(HelloArgs { client: String });
shape!(JobArg { job: String });
shape!(SubscriptionArg { subscription: String });
shape!(TopicsArg { topics: Vec<String> });
shape!(BackupArgs { source: String, target: String });
shape!(TargetArg { target: String });
shape!(QuestionArg { question: String });
shape!(SnapshotsArgs { target: String, cursor: Option<String>, limit: Option<u64> });
shape!(LsArgs { target: String, snapshot: String, path: String, cursor: Option<String>, limit: Option<u64> });
shape!(ReadArgs { target: String, snapshot: String, path: String, offset: u64, length: u64 });
shape!(SourceAddArgs { name: String, path: String, base: String });
shape!(SourceRemoveArgs { name: String, base: String });
shape!(BaseArg { base: String });
shape!(LinesArgs { lines: Vec<String>, base: String });
shape!(ScheduleArgs { every: u64, max_age: u64, idle_for: u64, external_power: bool, base: String });
shape!(RulesArgs { rules: RetentionConfig, base: String });
shape!(PreviewArgs { rules: RetentionConfig });
shape!(RestoreArgs { target: String, snapshot: String, paths: Vec<String>, destination: String });

fn typed<T: serde::de::DeserializeOwned>(value: Value, id: &Option<String>) -> Result<T, Refusal> {
    serde_json::from_value(value).map_err(|_| bad(id, "bad-member"))
}

fn short(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_ID
}

/// Read one line. The rules: valid UTF-8 JSON, one object, no key twice anywhere, `schema_version` 1, a `type` this
/// protocol knows, `id` (at most 64 bytes) on every request but `hello`, and no member that the request does not
/// have. A wrong version of `hello` is `unsupported`; everything else wrong is `bad-request`.
pub fn parse(line: &[u8]) -> Result<Line, Refusal> {
    let none = None;
    let value = p_ermit::json::parse_slice(line).map_err(|_| bad(&none, "not-json"))?;
    let Value::Object(object) = &value else { return Err(bad(&none, "not-an-object")) };
    let id = match object.get("id") {
        None => None,
        Some(Value::String(id)) if short(id) => Some(id.clone()),
        Some(_) => return Err(bad(&none, "bad-id")),
    };
    let Some(Value::String(kind)) = object.get("type") else { return Err(bad(&id, "no-type")) };
    let kind = kind.clone();
    match object.get("schema_version") {
        Some(version) if version.as_u64() == Some(SCHEMA_VERSION) => {}
        Some(_) if kind == "hello" => {
            return Err(Refusal { id, code: Code::Unsupported, reason: "wrong-version" });
        }
        _ => return Err(bad(&id, "wrong-version")),
    }
    if kind != "hello" && id.is_none() {
        return Err(bad(&id, "no-id"));
    }
    let request = match kind.as_str() {
        "hello" => {
            let args: HelloArgs = typed(value, &id)?;
            if !short(&args.client) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Hello { client: args.client }
        }
        "status" => bare(value, &id, Request::Status)?,
        "health" => bare(value, &id, Request::Health)?,
        "targets" => bare(value, &id, Request::Targets)?,
        "sources" => bare(value, &id, Request::Sources)?,
        "jobs" => bare(value, &id, Request::Jobs)?,
        "target.from-site" => bare(value, &id, Request::FromSite)?,
        "job" => Request::Job { job: job_arg(value, &id)? },
        "attach" => Request::Attach { job: job_arg(value, &id)? },
        "cancel" => Request::Cancel { job: job_arg(value, &id)? },
        "unsubscribe" => {
            let args: SubscriptionArg = typed(value, &id)?;
            if !short(&args.subscription) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Unsubscribe { subscription: args.subscription }
        }
        "subscribe" => {
            let args: TopicsArg = typed(value, &id)?;
            Request::Subscribe { topics: topics(&args.topics, &id)? }
        }
        "backup" => {
            let args: BackupArgs = typed(value, &id)?;
            if !short(&args.source) || !short(&args.target) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Backup { source: args.source, target: args.target }
        }
        "reprovision" => {
            let args: TargetArg = typed(value, &id)?;
            if !short(&args.target) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Reprovision { target: args.target }
        }
        name @ ("prune" | "check" | "verify") => {
            let task = Maintenance::from_name(name).ok_or_else(|| bad(&id, "unknown-type"))?;
            let args: TargetArg = typed(value, &id)?;
            if !short(&args.target) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Maintain { task, target: args.target }
        }
        "decline" => {
            let args: QuestionArg = typed(value, &id)?;
            if !short(&args.question) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Decline { question: args.question }
        }
        "snapshots" => {
            let args: SnapshotsArgs = typed(value, &id)?;
            if !short(&args.target) {
                return Err(bad(&id, "bad-member"));
            }
            let (cursor, limit) = page(args.cursor, args.limit, &id)?;
            Request::Browse(Browse::Snapshots { target: args.target, cursor, limit })
        }
        "ls" => {
            let args: LsArgs = typed(value, &id)?;
            if !short(&args.target) || !short(&args.snapshot) {
                return Err(bad(&id, "bad-member"));
            }
            let (cursor, limit) = page(args.cursor, args.limit, &id)?;
            let path = inside(&args.path, &id)?;
            Request::Browse(Browse::Ls { target: args.target, snapshot: args.snapshot, path, cursor, limit })
        }
        "read" => {
            let args: ReadArgs = typed(value, &id)?;
            if !short(&args.target) || !short(&args.snapshot) || !(1..=MAX_READ).contains(&args.length) {
                return Err(bad(&id, "bad-member"));
            }
            let path = inside(&args.path, &id)?;
            let (offset, length) = (args.offset, args.length);
            Request::Browse(Browse::Read { target: args.target, snapshot: args.snapshot, path, offset, length })
        }
        "restore" => Request::Restore(restore(typed(value, &id)?, &id)?),
        "sources.add" => {
            let args: SourceAddArgs = typed(value, &id)?;
            if !short(&args.base) {
                return Err(bad(&id, "bad-member"));
            }
            let path = source_path(&args.path).ok_or_else(|| bad(&id, "path"))?;
            if !p_reserve_core::ledger::is_name(&args.name) {
                return Err(bad(&id, "name"));
            }
            Request::Settings(Change::SourcesAdd { name: args.name, path, base: args.base })
        }
        "sources.remove" => {
            let args: SourceRemoveArgs = typed(value, &id)?;
            if !short(&args.base) || !short(&args.name) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Settings(Change::SourcesRemove { name: args.name, base: args.base })
        }
        "sources.reset" => Request::Settings(Change::SourcesReset { base: base_arg(value, &id)? }),
        "excludes.reset" => Request::Settings(Change::ExcludesReset { base: base_arg(value, &id)? }),
        "excludes.set" => {
            let args: LinesArgs = typed(value, &id)?;
            if !short(&args.base) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Settings(Change::ExcludesSet { lines: args.lines, base: args.base })
        }
        "schedule.set" => {
            let args: ScheduleArgs = typed(value, &id)?;
            if !short(&args.base) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Settings(Change::ScheduleSet {
                every: args.every,
                max_age: args.max_age,
                idle_for: args.idle_for,
                external_power: args.external_power,
                base: args.base,
            })
        }
        "schedule.reset" => Request::Settings(Change::ScheduleReset { base: base_arg(value, &id)? }),
        "retention.set" => {
            let args: RulesArgs = typed(value, &id)?;
            if !short(&args.base) {
                return Err(bad(&id, "bad-member"));
            }
            Request::Settings(Change::RetentionSet { rules: args.rules, base: args.base })
        }
        "retention.reset" => Request::Settings(Change::RetentionReset { base: base_arg(value, &id)? }),
        "retention.preview" => {
            let args: PreviewArgs = typed(value, &id)?;
            Request::Browse(Browse::RetentionPreview { rules: args.rules })
        }
        other => match UNSERVED.iter().find(|name| **name == other) {
            Some(name) => Request::Unserved(name),
            None => return Err(bad(&id, "unknown-type")),
        },
    };
    Ok(Line { id, request })
}

/// The `cursor` and `limit` of a page; without a `limit` a page is as long as one may be.
fn page(cursor: Option<String>, limit: Option<u64>, id: &Option<String>) -> Result<(Option<String>, u64), Refusal> {
    let limit = limit.unwrap_or(MAX_PAGE);
    if !(1..=MAX_PAGE).contains(&limit) || cursor.as_ref().is_some_and(|c| c.is_empty() || c.len() > MAX_CURSOR) {
        return Err(bad(id, "bad-member"));
    }
    Ok((cursor, limit))
}

/// A path inside a snapshot, in the form the daemon's answers have (`p_ermit::text`), so that a name is handed back
/// as it was given: the bytes it stands for, with no `..` among its names.
fn inside(path: &str, id: &Option<String>) -> Result<Vec<u8>, Refusal> {
    let bytes = p_ermit::text::unescape_bytes(path).ok_or_else(|| bad(id, "bad-member"))?;
    if bytes.split(|b| *b == b'/').any(|name| name == b"..") {
        return Err(bad(id, "bad-member"));
    }
    Ok(bytes)
}

/// One path of a snapshot to one destination, as `preserve restore` does it. The page gives `paths` as a list; how
/// several would lie under one destination is not set, so more than one is `unsupported`.
fn restore(args: RestoreArgs, id: &Option<String>) -> Result<Restore, Refusal> {
    if !short(&args.target) || !short(&args.snapshot) {
        return Err(bad(id, "bad-member"));
    }
    let path = match args.paths.as_slice() {
        [] => return Err(bad(id, "bad-member")),
        [path] => inside(path, id)?,
        _ => return Err(Refusal { id: id.clone(), code: Code::Unsupported, reason: "one-path" }),
    };
    // The escape form, as every path of a request; the engine writes only to a path that is UTF-8.
    let destination = p_ermit::text::unescape_bytes(&args.destination)
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .map(PathBuf::from)
        .filter(|d| d.is_absolute() && !d.components().any(|c| c == std::path::Component::ParentDir))
        .ok_or_else(|| bad(id, "bad-member"))?;
    Ok(Restore { target: args.target, snapshot: args.snapshot, path, destination })
}

/// A source's path in the form the daemon's answers have: absolute, no `..`, and UTF-8 (the choices are kept as JSON).
fn source_path(path: &str) -> Option<PathBuf> {
    let bytes = p_ermit::text::unescape_bytes(path)?;
    let path = PathBuf::from(String::from_utf8(bytes).ok()?);
    (path.is_absolute() && !path.components().any(|c| c == std::path::Component::ParentDir)).then_some(path)
}

fn base_arg(value: Value, id: &Option<String>) -> Result<String, Refusal> {
    let args: BaseArg = typed(value, id)?;
    if short(&args.base) { Ok(args.base) } else { Err(bad(id, "bad-member")) }
}

fn bare(value: Value, id: &Option<String>, request: Request) -> Result<Request, Refusal> {
    typed::<Bare>(value, id)?;
    Ok(request)
}

fn job_arg(value: Value, id: &Option<String>) -> Result<String, Refusal> {
    let args: JobArg = typed(value, id)?;
    if short(&args.job) { Ok(args.job) } else { Err(bad(id, "bad-member")) }
}

/// The topics of a `subscribe`: one to six names, none twice. A daemon that keeps no schedule refuses `schedule`, one
/// that asks nothing refuses `questions`, one that is not a Mac's refuses `settings`.
fn topics(names: &[String], id: &Option<String>) -> Result<Vec<Topic>, Refusal> {
    if names.is_empty() || names.len() > 6 {
        return Err(bad(id, "bad-member"));
    }
    let mut out = Vec::new();
    for name in names {
        let topic = match name.as_str() {
            "jobs" => Topic::Jobs,
            "health" => Topic::Health,
            "schedule" => Topic::Schedule,
            "targets" => Topic::Targets,
            "questions" => Topic::Questions,
            "settings" => Topic::Settings,
            _ => return Err(bad(id, "bad-member")),
        };
        if out.contains(&topic) {
            return Err(bad(id, "bad-member"));
        }
        out.push(topic);
    }
    Ok(out)
}

fn line(mut object: Map<String, Value>) -> Vec<u8> {
    object.insert("schema_version".to_owned(), json!(SCHEMA_VERSION));
    let mut bytes = serde_json::to_vec(&Value::Object(object)).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

fn object(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    pairs.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// The answer to request `id`.
pub fn answer(id: &str, result: Value) -> Vec<u8> {
    line(object(vec![("type", json!("answer")), ("id", json!(id)), ("result", result)]))
}

/// The daemon's `hello`.
pub fn hello(id: Option<&str>, version: &str, can: &[&str]) -> Vec<u8> {
    let mut members = vec![("type", json!("hello")), ("version", json!(version)), ("can", json!(can))];
    if let Some(id) = id {
        members.push(("id", json!(id)));
    }
    line(object(members))
}

/// An `error` in place of an answer. `reason` is a fixed word; `extra` is one more member (the job that holds a
/// repository, for `busy`).
pub fn error(id: Option<&str>, code: Code, reason: Option<&str>, extra: Option<(&str, Value)>) -> Vec<u8> {
    let mut members = vec![("type", json!("error")), ("code", json!(code.name()))];
    if let Some(id) = id {
        members.push(("id", json!(id)));
    }
    if let Some(reason) = reason {
        members.push(("reason", json!(reason)));
    }
    if let Some((key, value)) = extra {
        members.push((key, value));
    }
    line(object(members))
}

/// An event of a subscription: `member` holds the whole changed object.
pub fn event(subscription: &str, seq: u64, topic: Topic, member: &str, value: Value) -> Vec<u8> {
    line(object(vec![
        ("type", json!("event")),
        ("subscription", json!(subscription)),
        ("seq", json!(seq)),
        ("topic", json!(topic.name())),
        (member, value),
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Line, Refusal> {
        parse(text.as_bytes())
    }

    #[test]
    fn a_request_is_read_with_its_id_and_nothing_else_is_taken() {
        let line = read(r#"{"schema_version":1,"type":"backup","id":"7","source":"home","target":"offsite"}"#).unwrap();
        assert_eq!(line.id.as_deref(), Some("7"));
        assert_eq!(line.request, Request::Backup { source: "home".into(), target: "offsite".into() });
    }

    #[test]
    fn what_the_protocol_forbids_is_a_bad_request_with_a_fixed_reason_and_the_id_where_it_is_known() {
        let cases = [
            (r#"{"schema_version":1,"type":"status","id":"1","extra":1}"#, "bad-member", Some("1")),
            (r#"{"schema_version":1,"type":"nonsense","id":"1"}"#, "unknown-type", Some("1")),
            (r#"{"schema_version":2,"type":"status","id":"1"}"#, "wrong-version", Some("1")),
            (r#"{"type":"status","id":"1"}"#, "wrong-version", Some("1")),
            (r#"{"schema_version":1,"type":"status"}"#, "no-id", None),
            (
                r#"{"schema_version":1,"type":"status","id":"1"}{"schema_version":1,"type":"status","id":"2"}"#,
                "not-json",
                None,
            ),
            (r#"{"schema_version":1,"type":"status","id":"1","id":"2"}"#, "not-json", None),
            (r#"[1]"#, "not-an-object", None),
            ("not json", "not-json", None),
            (r#"{"schema_version":1,"type":"status","id":7}"#, "bad-id", None),
            (r#"{"schema_version":1,"type":"job","id":"1"}"#, "bad-member", Some("1")),
            (r#"{"schema_version":1,"type":"subscribe","id":"1","topics":[]}"#, "bad-member", Some("1")),
            (r#"{"schema_version":1,"type":"subscribe","id":"1","topics":["jobs","jobs"]}"#, "bad-member", Some("1")),
        ];
        for (text, reason, id) in cases {
            let refused = read(text).unwrap_err();
            assert_eq!((refused.code, refused.reason, refused.id.as_deref()), (Code::BadRequest, reason, id), "{text}");
        }
        let long = "x".repeat(MAX_ID + 1);
        let refused = read(&format!(r#"{{"schema_version":1,"type":"status","id":"{long}"}}"#)).unwrap_err();
        assert_eq!((refused.code, refused.reason), (Code::BadRequest, "bad-id"));
    }

    #[test]
    fn a_hello_of_another_version_is_unsupported_and_needs_no_id() {
        let refused = read(r#"{"schema_version":9,"type":"hello","client":"x"}"#).unwrap_err();
        assert_eq!((refused.code, refused.reason), (Code::Unsupported, "wrong-version"));
        assert_eq!(read(r#"{"schema_version":1,"type":"hello","client":"x"}"#).unwrap().id, None);
    }

    #[test]
    fn a_request_the_protocol_has_and_this_daemon_does_not_do_is_unserved_never_unknown() {
        for name in UNSERVED {
            let line = read(&format!(r#"{{"schema_version":1,"type":"{name}","id":"1"}}"#)).unwrap();
            assert_eq!(line.request, Request::Unserved(name));
        }
    }

    #[test]
    fn a_path_of_a_request_is_the_escape_form_of_its_bytes_and_never_leaves_the_snapshot() {
        let ls = |path: &str| {
            let line = json!({"schema_version": 1, "type": "ls", "id": "1", "target": "a", "snapshot": "latest",
                "path": path});
            read(&line.to_string()).map(|line| line.request)
        };
        let Ok(Request::Browse(Browse::Ls { path, limit, .. })) = ls(r"/a\\b/\x{ff}\u{a}") else { panic!() };
        assert_eq!((path.as_slice(), limit), (b"/a\\b/\xff\n".as_slice(), MAX_PAGE));
        for bad in [r"/a\b", "/a/../b", "..", r"/\u{2e}\u{2e}/x"] {
            assert_eq!(ls(bad).unwrap_err().reason, "bad-member", "{bad}");
        }
    }

    #[test]
    fn a_restore_names_one_path_of_a_snapshot_and_an_absolute_destination() {
        let restore = |paths: Value, destination: &str| {
            let line = json!({"schema_version": 1, "type": "restore", "id": "1", "target": "a", "snapshot": "latest",
                "paths": paths, "destination": destination});
            read(&line.to_string()).map(|line| line.request)
        };
        let Ok(Request::Restore(asked)) = restore(json!([r"/h/\x{ff}"]), r"/tmp/a\\b") else { panic!() };
        assert_eq!((asked.path.as_slice(), asked.destination.to_str()), (b"/h/\xff".as_slice(), Some(r"/tmp/a\b")));
        for (paths, destination) in [
            (json!([]), "/tmp/out"),
            (json!(["/h/../x"]), "/tmp/out"),
            (json!(["/h"]), "out"),
            (json!(["/h"]), ""),
            (json!(["/h"]), "/tmp/../etc/out"),
            (json!(["/h"]), r"/tmp/\x{ff}"),
            (json!("/h"), "/tmp/out"),
        ] {
            assert_eq!(restore(paths.clone(), destination).unwrap_err().reason, "bad-member", "{paths} {destination}");
        }
        let two = restore(json!(["/h", "/i"]), "/tmp/out").unwrap_err();
        assert_eq!((two.code, two.reason), (Code::Unsupported, "one-path"));
        // no way to ask for an existing file to be replaced
        let line = r#"{"schema_version":1,"type":"restore","id":"1","target":"a","snapshot":"latest","paths":["/h"],"destination":"/tmp/out","overwrite":true}"#;
        assert_eq!(read(line).unwrap_err().reason, "bad-member");
    }

    #[test]
    fn what_goes_out_is_one_line_with_the_version_and_no_free_text() {
        for bytes in [
            answer("1", json!({"x": 1})),
            hello(Some("1"), "0.0.0", &["jobs"]),
            error(Some("1"), Code::Busy, None, Some(("job", json!("j-1")))),
            event("s1", 3, Topic::Jobs, "job", json!({"job": "j-1"})),
        ] {
            assert!(bytes.ends_with(b"\n") && bytes.iter().filter(|b| **b == b'\n').count() == 1);
            let value: Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(value["schema_version"], 1);
        }
    }
}
