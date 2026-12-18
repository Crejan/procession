//! Reading a repository for a connection: `snapshots`, `ls`, `read`, and the way in to `restore`.
//!
//! **Behind the question.** What hands out a repository's contents waits here for the person's yes where this machine
//! needs one (`question`), before the repository is looked at.
//!
//! **Held open.** Opening a repository (connecting, loading its index) is paid once: the daemon keeps it while a
//! connection that has read it is there or a restore job reads from it, shares it between them, and closes it with the
//! last.
//!
//! **Bound to the connection.** Each connection that reads has a thread of its own for it, so that a slow repository
//! holds up neither the connection's other requests nor anybody else's. What is still queued when the connection
//! closes is dropped.
//!
//! **Reopen once.** A snapshot written after the repository was opened is listed and cannot be read with the index
//! loaded then. A read that fails while the repository's index has changed opens it again, asks once more, and
//! reports what that says.

use std::collections::HashSet;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, sync_channel};
use std::time::UNIX_EPOCH;

use base64::Engine as _;
use p_reserve_core::Cause;
use p_reserve_core::Outcome;
use p_reserve_core::engine::{BrowseError, EngineError, Node, Snapshot};
use serde_json::{Value, json};

use super::{Daemon, State, answer_bytes, log};
use crate::repo::{Failure, OpenedEngine};
use crate::serve::proto::{self, Browse, CONTENTS, Code, Request, Topic};
use crate::site::{self, NotTaken, Targets, Without};

/// The reads of one connection that wait for the one that runs.
pub(super) const QUEUED_READS: usize = 32;
/// The most bytes of the records of one page, which leaves a message room for the rest.
const PAGE_BYTES: usize = 768 * 1024;
/// The most bytes of a snapshot's paths, and of its tags, in one record.
const LIST_BYTES: usize = 32 * 1024;

/// What the daemon knows of one target's repository.
#[derive(Default)]
pub(super) struct Held {
    engine: Option<Arc<OpenedEngine>>,
    /// Whether the last try to open it reached it; `None` before there was one.
    reachable: Option<bool>,
    /// The connections that have read it and are still there, and the restore jobs that read from it now.
    readers: HashSet<Reader>,
    /// `open` and `reachable` as subscribers were told them last.
    told: (bool, Option<bool>),
}

/// Who keeps a repository open.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Reader {
    Conn(u64),
    /// A restore job, by its identifier.
    Job(String),
}

impl Reader {
    /// A job is there until it ends and releases; a connection may have closed meanwhile.
    fn is_there(&self, state: &State) -> bool {
        match self {
            Reader::Conn(conn) => state.conns.contains_key(conn),
            Reader::Job(_) => true,
        }
    }
}

/// Why a read has no answer: the code and, where it has one, the fixed word.
pub(super) type Refusal = (Code, Option<&'static str>);

/// A request on a connection's reading queue: its number there, the client's identifier, and what it asks.
pub(super) type Queued = (u64, String, Request);

impl State {
    pub(super) fn target_json(&self, name: &str) -> Value {
        let held = self.targets.get(name);
        let mut target = json!({"name": name, "open": held.is_some_and(|h| h.engine.is_some())});
        if let Some(reachable) = held.and_then(|h| h.reachable) {
            target["reachable"] = json!(reachable);
        }
        target
    }

    /// An event about the target, where what is shown of it has changed.
    fn tell_target(&mut self, name: &str) {
        let Some(held) = self.targets.get_mut(name) else { return };
        let now = (held.engine.is_some(), held.reachable);
        if held.told != now {
            held.told = now;
            let target = self.target_json(name);
            self.emit(Topic::Targets, "target", None, &target);
        }
    }

    /// `reader` is gone: a repository that nobody else reads is closed.
    pub(super) fn release(&mut self, reader: &Reader) {
        let mut closed = Vec::new();
        for (name, held) in &mut self.targets {
            if held.readers.remove(reader) && held.readers.is_empty() {
                held.engine = None;
                closed.push(name.clone());
            }
        }
        for name in closed {
            self.tell_target(&name);
        }
    }
}

impl Daemon {
    /// A request that reads a repository: refused at once where this daemon cannot or may not, else queued for the
    /// connection's reading thread.
    pub(super) fn queue_read(self: &Arc<Self>, conn: u64, id: &str, request: Request) {
        let contents = CONTENTS.contains(&request.name());
        let preview = matches!(request, Request::Browse(Browse::RetentionPreview { .. }));
        if !self.engine || (contents && !self.can.contains(&"browse")) || (preview && !self.can.contains(&"settings")) {
            return self.refuse(conn, Some(id), Code::Unsupported, None);
        }
        let target = match &request {
            Request::Browse(asked) => Some(asked.target()),
            Request::Restore(asked) => Some(asked.target.as_str()),
            Request::Maintain { target, .. } => Some(target.as_str()),
            _ => None,
        };
        if target.is_some_and(|target| self.config().target(target).is_none()) {
            return self.refuse(conn, Some(id), Code::NotFound, None);
        }
        let mut state = self.lock();
        let Some(connection) = state.conns.get_mut(&conn) else { return };
        if connection.reads.is_none() {
            let (queue, reads) = sync_channel(QUEUED_READS);
            let daemon = Arc::clone(self);
            let spawned =
                std::thread::Builder::new().name("reads".to_owned()).spawn(move || daemon.read_for(conn, &reads));
            match spawned {
                Ok(_) => connection.reads = Some(queue),
                Err(e) => log(&format!("a read could not be started: {e}")),
            }
        }
        connection.arrived += 1;
        let arrival = connection.arrived;
        let refused = match &connection.reads {
            None => Some((Code::Failed, None)),
            Some(queue) => queue
                .try_send((arrival, id.to_owned(), request))
                .is_err()
                .then_some((Code::Refused, Some("too-many-requests"))),
        };
        if let Some((code, reason)) = refused {
            state.send(conn, proto::error(Some(id), code, reason, None));
        }
    }

    /// The reading thread of `conn`: one request after another, until the connection is gone.
    fn read_for(self: &Arc<Self>, conn: u64, reads: &Receiver<Queued>) {
        while let Ok((arrival, id, request)) = reads.recv() {
            if !self.lock().conns.contains_key(&conn) {
                break;
            }
            let bytes = match catch_unwind(AssertUnwindSafe(|| self.serve_read(conn, arrival, &id, &request))) {
                Ok(Ok(Some(result))) => answer_bytes(&id, result),
                // answered already
                Ok(Ok(None)) => continue,
                Ok(Err((code, reason))) => proto::error(Some(&id), code, reason, None),
                Err(_) => {
                    log("a read stopped on a fault of the program");
                    proto::error(Some(&id), Code::Failed, None, None)
                }
            };
            self.send(conn, bytes);
        }
    }

    /// One request of the queue: the person's yes first where it hands out contents, then the repository. The result to
    /// answer with, or `None` where the request has been answered (a job answers as it is accepted).
    fn serve_read(
        self: &Arc<Self>,
        conn: u64,
        arrival: u64,
        id: &str,
        request: &Request,
    ) -> Result<Option<Value>, Refusal> {
        if CONTENTS.contains(&request.name()) {
            self.persons_yes(conn, arrival)?;
        }
        match request {
            Request::Browse(asked) => self.answer_read(conn, asked).map(Some),
            Request::Restore(asked) => self.accept_restore(conn, id, asked).map(|()| None),
            Request::Maintain { task, target } => self.request_maintenance(conn, id, *task, target).map(|()| None),
            Request::FromSite => self.take_from_site().map(Some),
            _ => Err((Code::Unsupported, None)),
        }
    }

    /// `target.from-site`. The password just made is in this one answer and nowhere else of the daemon's: not in a
    /// log, an event or a job.
    fn take_from_site(&self) -> Result<Value, Refusal> {
        let Targets::Site(site) = &self.config().from else { return Err((Code::Unsupported, None)) };
        match site.take_from_site() {
            Ok(Some(password)) => Ok(json!({"target": site::NAME, "password": password})),
            Ok(None) => Ok(json!({"target": site::NAME})),
            Err(NotTaken::Without(without)) => {
                log(&format!("target.from-site: {}", without.cause().name()));
                Err((code_without(without), None))
            }
            Err(NotTaken::Own(words)) => {
                log(&format!("target.from-site: {}", p_reserve_core::text::for_log(&words)));
                Err((Code::Failed, None))
            }
        }
    }

    fn answer_read(&self, conn: u64, asked: &Browse) -> Result<Value, Refusal> {
        match asked {
            Browse::Snapshots { target, cursor, limit } => {
                let after = cursor.as_deref().map(snapshot_cursor).transpose()?;
                let snapshots = self.ask_repository(conn, target, |e| e.snapshots().map_err(BrowseError::Failed))?;
                let (records, next) = snapshot_page(snapshots, after, *limit as usize);
                Ok(json!({"target": target, "snapshots": records, "next": next}))
            }
            Browse::RetentionPreview { rules } => {
                if !crate::choices::keeps_within_bounds(rules) {
                    return Err((Code::Refused, Some("out-of-bounds")));
                }
                let policy = rules.policy();
                let limits = p_reserve_core::engine::PruneLimits::default();
                let summary = self.ask_repository(conn, site::NAME, |e| {
                    e.prune(&policy, &limits, true).map_err(BrowseError::Failed)
                })?;
                Ok(json!({"forget": summary.forgotten.len(), "keep": summary.kept}))
            }
            Browse::Ls { target, snapshot, path, cursor, limit } => {
                // A cursor holds the snapshot's full id, so that a page of `latest` is followed by pages of the same
                // snapshot even where a newer one has been stored since.
                let from = cursor.as_deref().map(|c| listing_cursor(c, snapshot)).transpose()?;
                let (nodes, id) = self.ask_repository(conn, target, |e| {
                    let id = match &from {
                        Some((id, _)) => id.clone(),
                        None => e.resolve(snapshot)?,
                    };
                    Ok((e.directory(&id, path)?, id))
                })?;
                let start = from.map_or(0, |(_, offset)| offset).min(nodes.len());
                let entries = page(nodes[start..].iter().map(entry_record), *limit as usize);
                let end = start + entries.len();
                let next = (end < nodes.len()).then(|| format!("{id}.{end}"));
                Ok(json!({"target": target, "snapshot": id, "entries": entries, "next": next}))
            }
            Browse::Read { target, snapshot, path, offset, length } => {
                let (slice, id) = self.ask_repository(conn, target, |e| {
                    let id = e.resolve(snapshot)?;
                    Ok((e.read_at(&id, path, *offset, *length as usize)?, id))
                })?;
                let data = base64::engine::general_purpose::STANDARD.encode(&slice.bytes);
                Ok(json!({"target": target, "snapshot": id, "offset": offset, "size": slice.size, "data": data}))
            }
        }
    }

    /// Ask the held repository; where that fails and its index has changed, open it once more and ask again.
    fn ask_repository<T>(
        &self,
        conn: u64,
        target: &str,
        ask: impl Fn(&OpenedEngine) -> Result<T, BrowseError>,
    ) -> Result<T, Refusal> {
        let refused = |failure: Failure| {
            log(&format!("reading {target}: {}", failure.detail));
            (code_of(&failure), None)
        };
        let reader = Reader::Conn(conn);
        let engine = self.held(&reader, target).map_err(refused)?;
        let mut answered = ask(&*engine);
        if let Err(BrowseError::Failed(first)) = &answered
            && engine.stale()
        {
            log(&format!("reading {target}: {}; its index has changed, so it is opened again", first.detail));
            self.forget(target, &engine);
            drop(engine);
            let engine = self.held(&reader, target).map_err(refused)?;
            answered = ask(&*engine);
        }
        answered.map_err(|e| match e {
            BrowseError::NotFound => (Code::NotFound, None),
            BrowseError::Failed(EngineError { outcome, detail }) => refused(Failure { outcome, detail, cause: None }),
        })
    }

    /// The open repository of `target`, opened here if nobody holds it. The daemon's lock is not held while it is
    /// opened; a second request for the same target waits for the first and shares what it opened.
    pub(super) fn held(&self, reader: &Reader, target: &str) -> Result<Arc<OpenedEngine>, Failure> {
        let opening = self.opening.get(target).ok_or_else(|| crate::repo::plain("no such target"))?;
        let _one = opening.lock().unwrap_or_else(|e| e.into_inner());
        {
            let mut state = self.lock();
            let there = reader.is_there(&state);
            let held = state.targets.entry(target.to_owned()).or_default();
            if let Some(engine) = held.engine.clone() {
                if there {
                    held.readers.insert(reader.clone());
                }
                return Ok(engine);
            }
        }
        let opened = self.runner.open(&self.config(), target);
        let mut state = self.lock();
        // A connection that closed while the repository was opened must not leave it held.
        let there = reader.is_there(&state);
        let held = state.targets.entry(target.to_owned()).or_default();
        match &opened {
            Ok(engine) => {
                held.reachable = Some(true);
                if there {
                    held.engine = Some(Arc::clone(engine));
                    held.readers.insert(reader.clone());
                }
            }
            Err(failure) => match failure.outcome {
                // pledge gave no target: the repository was not looked for.
                _ if failure.cause.is_some() => {}
                // This machine refused before it looked (a password file, a build without an engine).
                Outcome::NotRun => {}
                Outcome::NoRepository | Outcome::WrongPassword => held.reachable = Some(true),
                _ => held.reachable = Some(false),
            },
        }
        state.tell_target(target);
        opened
    }

    /// Stop holding `which`, unless another request has put a newer one in its place.
    pub(super) fn forget(&self, target: &str, which: &Arc<OpenedEngine>) {
        if let Some(held) = self.lock().targets.get_mut(target)
            && held.engine.as_ref().is_some_and(|engine| Arc::ptr_eq(engine, which))
        {
            held.engine = None;
        }
    }
}

/// Why there is no target of the site, as the code of an `error`: `unsupported` while pledge does not admit the daemon.
fn code_without(without: Without) -> Code {
    code_of_cause(without.cause()).unwrap_or(Code::Failed)
}

fn code_of_cause(cause: Cause) -> Option<Code> {
    match cause {
        Cause::NoBackup => Some(Code::NoBackup),
        Cause::Refused => Some(Code::Unsupported),
        _ => None,
    }
}

/// A failure as the code of an `error`; the closed list has no `not-run`, which is `failed` here.
fn code_of(failure: &Failure) -> Code {
    if let Some(code) = failure.cause.and_then(code_of_cause) {
        return code;
    }
    match failure.outcome {
        Outcome::NoRepository => Code::NoRepository,
        Outcome::Locked => Code::Locked,
        Outcome::WrongPassword => Code::WrongPassword,
        Outcome::TimedOut => Code::TimedOut,
        _ => Code::Failed,
    }
}

const BAD_CURSOR: Refusal = (Code::BadRequest, Some("cursor"));

fn full_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The cursor of `ls`: `<full id>.<entries already given>`, for the snapshot the request names.
fn listing_cursor(cursor: &str, snapshot: &str) -> Result<(String, usize), Refusal> {
    let (id, offset) = cursor.split_once('.').ok_or(BAD_CURSOR)?;
    if !full_id(id) || !(snapshot == "latest" || id.starts_with(snapshot)) {
        return Err(BAD_CURSOR);
    }
    Ok((id.to_owned(), offset.parse().map_err(|_| BAD_CURSOR)?))
}

/// The cursor of `snapshots`: `<time in nanoseconds>.<full id>` of the last one given. By time and id, not by count,
/// so that a snapshot stored or forgotten between two pages neither repeats nor hides another.
fn snapshot_cursor(cursor: &str) -> Result<(u128, String), Refusal> {
    let (time, id) = cursor.split_once('.').ok_or(BAD_CURSOR)?;
    if !full_id(id) {
        return Err(BAD_CURSOR);
    }
    Ok((time.parse().map_err(|_| BAD_CURSOR)?, id.to_owned()))
}

fn snapshot_key(snapshot: &Snapshot) -> (u128, String) {
    (snapshot.time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos()), snapshot.id.clone())
}

fn snapshot_page(mut all: Vec<Snapshot>, after: Option<(u128, String)>, limit: usize) -> (Vec<Value>, Option<String>) {
    all.sort_by_cached_key(snapshot_key);
    if let Some(after) = &after {
        all.retain(|s| snapshot_key(s) > *after);
    }
    let records = page(all.iter().map(snapshot_record), limit);
    let next = (records.len() < all.len())
        .then(|| records.len().checked_sub(1).map(|last| snapshot_key(&all[last])))
        .flatten()
        .map(|(time, id)| format!("{time}.{id}"));
    (records, next)
}

/// At most `limit` records, and no more than a message holds; always one where there is one.
fn page(records: impl Iterator<Item = Value>, limit: usize) -> Vec<Value> {
    let (mut out, mut bytes) = (Vec::new(), 0);
    for record in records.take(limit) {
        bytes += record.to_string().len() + 1;
        if bytes > PAGE_BYTES && !out.is_empty() {
            break;
        }
        out.push(record);
    }
    out
}

/// The record `preserve ls --format json` writes.
fn entry_record(node: &Node) -> Value {
    serde_json::to_value(crate::repo::node_record(node)).unwrap_or_default()
}

/// The record `preserve snapshots --format json` writes, with the unreadable count and the files and bytes where they
/// are known, and paths and tags cut where a snapshot has more than a page can carry.
fn snapshot_record(snapshot: &Snapshot) -> Value {
    let mut record = serde_json::to_value(crate::repo::snapshot_record(snapshot)).unwrap_or_default();
    if let Some(unreadable) = snapshot.unreadable {
        record["unreadable"] = json!(unreadable);
    }
    for (member, count) in [("files", snapshot.files), ("bytes", snapshot.bytes)] {
        if let Some(count) = count {
            record[member] = json!(count);
        }
    }
    for member in ["paths", "tags"] {
        let Some(list) = record[member].as_array_mut() else { continue };
        let mut bytes = 0;
        let kept = list
            .iter()
            .take_while(|item| {
                bytes += item.to_string().len() + 1;
                bytes <= LIST_BYTES
            })
            .count();
        if kept < list.len() {
            list.truncate(kept);
            record["clipped"] = json!(true);
        }
    }
    record
}
